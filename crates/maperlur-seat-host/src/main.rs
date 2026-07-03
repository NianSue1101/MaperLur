use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    thread::JoinHandle,
    time::Duration,
};

use anyhow::bail;
use eframe::egui::{self, Color32, RichText, Stroke};
use maperlur_core::{
    DesktopLaunchRequest, DisplayBounds, ProjectConfig, RawInputEvent, RawInputMonitorOptions,
    SeatActivityTracker, SeatConfig, SeatInputStats, SeatProcess, SeatProcessLaunchRequest,
    VirtualPointerMap, default_config_path, launch_on_desktop, launch_seat_process,
    load_project_config, spawn_raw_input_listener,
};

fn main() -> anyhow::Result<()> {
    let options = HostOptions::parse(&std::env::args().skip(1).collect::<Vec<_>>())?;
    let config_path = options.config_path.unwrap_or_else(default_config_path);
    let launch_override = options.launch_command.clone();
    let mut config = load_project_config(&config_path).unwrap_or_default();
    config.ensure_non_empty();

    let seat_index = choose_seat(&config, options.seat.as_deref())?;
    let display_bounds = options
        .display_bounds
        .or_else(|| assigned_display_bounds(&config, seat_index).ok().flatten());
    let title = format!("MaperLur Seat Host - {}", config.seats[seat_index].name);
    let native_options = eframe::NativeOptions {
        viewport: seat_viewport(&title, display_bounds),
        ..Default::default()
    };

    eframe::run_native(
        &title,
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(SeatHostApp::new(
                cc,
                config,
                seat_index,
                launch_override,
                display_bounds,
            )))
        }),
    )?;

    Ok(())
}

#[derive(Debug, Clone, Default)]
struct HostOptions {
    seat: Option<String>,
    config_path: Option<PathBuf>,
    launch_command: Option<String>,
    display_bounds: Option<DisplayBounds>,
}

impl HostOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self::default();
        let mut index = 0;

        while index < args.len() {
            match args[index].as_str() {
                "--seat" => {
                    index += 1;
                    let Some(value) = args.get(index) else {
                        bail!("--seat needs a seat id or name");
                    };
                    options.seat = Some(value.clone());
                }
                "--config" => {
                    index += 1;
                    let Some(value) = args.get(index) else {
                        bail!("--config needs a path");
                    };
                    options.config_path = Some(PathBuf::from(value));
                }
                "--launch" => {
                    index += 1;
                    let Some(value) = args.get(index) else {
                        bail!("--launch needs a command");
                    };
                    options.launch_command = Some(value.clone());
                }
                "--display-bounds" => {
                    index += 1;
                    let Some(value) = args.get(index) else {
                        bail!("--display-bounds needs X,Y,W,H");
                    };
                    options.display_bounds = Some(parse_display_bounds(value)?);
                }
                "--help" | "-h" => {
                    println!(
                        "MaperLur seat host\n\nUsage:\n  maperlur-seat-host [--seat seat-1] [--config PATH] [--launch COMMAND] [--display-bounds X,Y,W,H]"
                    );
                    std::process::exit(0);
                }
                flag => bail!("unknown option '{flag}'"),
            }
            index += 1;
        }

        Ok(options)
    }
}

fn parse_display_bounds(value: &str) -> anyhow::Result<DisplayBounds> {
    let parts: Vec<&str> = value.split(',').collect();
    if parts.len() != 4 {
        bail!("--display-bounds must be X,Y,W,H");
    }

    Ok(DisplayBounds {
        x: parts[0].parse()?,
        y: parts[1].parse()?,
        width: parts[2].parse()?,
        height: parts[3].parse()?,
        primary: false,
    })
}

fn assigned_display_bounds(
    config: &ProjectConfig,
    seat_index: usize,
) -> anyhow::Result<Option<DisplayBounds>> {
    let Some(display_id) = config
        .seats
        .get(seat_index)
        .and_then(|seat| seat.display_id.as_ref())
    else {
        return Ok(None);
    };

    let snapshot = maperlur_core::scan_devices()?;
    Ok(snapshot
        .displays
        .iter()
        .find(|display| &display.id == display_id)
        .and_then(|display| display.display_bounds))
}

fn seat_viewport(title: &str, display_bounds: Option<DisplayBounds>) -> egui::ViewportBuilder {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size(host_window_size(display_bounds))
        .with_min_inner_size([560.0, 380.0]);

    if let Some(bounds) = display_bounds {
        viewport =
            viewport.with_position(egui::pos2(bounds.x as f32 + 32.0, bounds.y as f32 + 32.0));
    }

    viewport
}

fn host_window_size(display_bounds: Option<DisplayBounds>) -> [f32; 2] {
    let Some(bounds) = display_bounds else {
        return [760.0, 520.0];
    };

    [
        (bounds.width as f32 - 96.0).clamp(560.0, 1100.0),
        (bounds.height as f32 - 120.0).clamp(380.0, 760.0),
    ]
}

fn choose_seat(config: &ProjectConfig, requested: Option<&str>) -> anyhow::Result<usize> {
    let Some(requested) = requested else {
        return Ok(0);
    };

    config
        .seats
        .iter()
        .position(|seat| seat.id == requested || seat.name == requested)
        .ok_or_else(|| anyhow::anyhow!("seat '{requested}' was not found"))
}

struct SeatHostApp {
    config: ProjectConfig,
    seat_index: usize,
    launch_override: Option<String>,
    display_bounds: Option<DisplayBounds>,
    child_process: Option<SeatProcess>,
    app_status: String,
    input_receiver: Receiver<RawInputEvent>,
    input_listener: Option<JoinHandle<anyhow::Result<()>>>,
    input_status: String,
    pointers: VirtualPointerMap,
    activity: SeatActivityTracker,
    recent_events: VecDeque<String>,
}

impl SeatHostApp {
    fn new(
        _cc: &eframe::CreationContext<'_>,
        config: ProjectConfig,
        seat_index: usize,
        launch_override: Option<String>,
        display_bounds: Option<DisplayBounds>,
    ) -> Self {
        let (sender, input_receiver) = mpsc::channel();
        let input_listener = spawn_raw_input_listener(sender, RawInputMonitorOptions::default());
        let mut pointers = VirtualPointerMap::default();
        pointers.sync_seats(&config);
        let mut activity = SeatActivityTracker::default();
        activity.sync_seats(&config);

        Self {
            config,
            seat_index,
            launch_override,
            display_bounds,
            child_process: None,
            app_status: "No app running".to_string(),
            input_receiver,
            input_listener: Some(input_listener),
            input_status: "Input monitor running".to_string(),
            pointers,
            activity,
            recent_events: VecDeque::with_capacity(32),
        }
    }

    fn seat(&self) -> &SeatConfig {
        &self.config.seats[self.seat_index]
    }

    fn launch_command(&self) -> Option<&str> {
        self.launch_override
            .as_deref()
            .or(self.seat().launch_command.as_deref())
            .map(str::trim)
            .filter(|command| !command.is_empty())
    }

    fn launch_app(&mut self) {
        self.refresh_child_status();
        if self.child_process.is_some() {
            self.app_status = "App is already running".to_string();
            return;
        }

        let Some(command_line) = self.launch_command().map(str::to_string) else {
            self.app_status = "No launch command configured".to_string();
            return;
        };

        let seat_id = self.seat().id.clone();
        let seat_name = self.seat().name.clone();
        match launch_seat_process(&SeatProcessLaunchRequest {
            command_line,
            seat_id,
            seat_name,
            display_bounds: self.display_bounds,
        }) {
            Ok(child) => {
                let process_id = child.process_id();
                self.child_process = Some(child);
                self.app_status = format!("Running pid {process_id}");
            }
            Err(error) => {
                self.app_status = format!("Launch failed: {error}");
            }
        }
    }

    fn launch_desktop_app(&mut self) {
        let Some(command_line) = self.launch_command() else {
            self.app_status = "No launch command configured".to_string();
            return;
        };

        let request = DesktopLaunchRequest {
            desktop_name: format!("MaperLur-{}", self.seat().id),
            command_line: command_line.to_string(),
        };

        match launch_on_desktop(&request) {
            Ok(result) => {
                self.app_status = format!(
                    "Launched pid {} on hidden desktop {}",
                    result.process_id, result.desktop_name
                );
            }
            Err(error) => {
                self.app_status = format!("Desktop launch failed: {error:#}");
            }
        }
    }

    fn stop_app(&mut self) {
        let Some(mut child) = self.child_process.take() else {
            self.app_status = "No app running".to_string();
            return;
        };

        match child.terminate_and_wait() {
            Ok(code) => {
                self.app_status = format!("Stopped app with exit code {code:?}");
            }
            Err(error) => {
                self.app_status = format!("Stop failed: {error}");
            }
        }
    }

    fn refresh_child_status(&mut self) {
        let Some(child) = self.child_process.as_mut() else {
            return;
        };

        match child.try_exit_code() {
            Ok(Some(code)) => {
                self.app_status = format!("App exited with code {code}");
                self.child_process = None;
            }
            Ok(None) => {}
            Err(error) => {
                self.app_status = format!("App status failed: {error}");
                self.child_process = None;
            }
        }
    }

    fn drain_input_events(&mut self) {
        self.refresh_child_status();

        while let Ok(event) = self.input_receiver.try_recv() {
            let before = self.pointers.get(&self.seat().id);
            let changed_seat = self.pointers.apply_event(&self.config, &event);
            self.activity.apply_event(&self.config, &event);
            let after = self.pointers.get(&self.seat().id);

            if changed_seat.as_deref() == Some(&self.seat().id) || before != after {
                if self.recent_events.len() >= 32 {
                    self.recent_events.pop_back();
                }
                self.recent_events.push_front(event.summary());
            }
        }

        if self
            .input_listener
            .as_ref()
            .is_some_and(|listener| listener.is_finished())
        {
            if let Some(listener) = self.input_listener.take() {
                self.input_status = match listener.join() {
                    Ok(Ok(())) => "Input monitor stopped".to_string(),
                    Ok(Err(error)) => format!("Input monitor failed: {error}"),
                    Err(_) => "Input monitor panicked".to_string(),
                };
            }
        }
    }
}

impl eframe::App for SeatHostApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.drain_input_events();
        ui.ctx().request_repaint_after(Duration::from_millis(60));

        egui::CentralPanel::default().show(ui, |ui| {
            let seat_id = self.seat().id.clone();
            let seat_name = self.seat().name.clone();
            let color = parse_color(&self.seat().color);
            let input_device_count = self.seat().input_device_ids.len();
            ui.horizontal(|ui| {
                ui.heading(&seat_name);
                ui.label(RichText::new(&seat_id).color(Color32::from_gray(110)));
                ui.separator();
                ui.label(RichText::new(&self.input_status).color(Color32::from_gray(110)));
                if let Some(bounds) = self.display_bounds {
                    ui.separator();
                    ui.label(
                        RichText::new(display_bounds_label(bounds)).color(Color32::from_gray(110)),
                    );
                }
            });
            ui.horizontal(|ui| {
                ui.label("Launch");
                ui.label(
                    RichText::new(self.launch_command().unwrap_or("<not configured>"))
                        .monospace()
                        .color(Color32::from_gray(90)),
                );
                if ui.button("Start app").clicked() {
                    self.launch_app();
                }
                if ui.button("Start on desktop").clicked() {
                    self.launch_desktop_app();
                }
                if ui.button("Stop app").clicked() {
                    self.stop_app();
                }
                ui.label(RichText::new(&self.app_status).color(Color32::from_gray(110)));
            });
            ui.add_space(10.0);

            let available = ui.available_size();
            let host_height = (available.y - 120.0).max(220.0);
            let (rect, _response) =
                ui.allocate_exact_size(egui::vec2(available.x, host_height), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 8.0, Color32::from_rgb(247, 249, 252));
            painter.rect_stroke(
                rect,
                8.0,
                Stroke::new(1.0, Color32::from_rgb(220, 226, 235)),
                egui::StrokeKind::Outside,
            );
            painter.text(
                rect.left_top() + egui::vec2(18.0, 16.0),
                egui::Align2::LEFT_TOP,
                format!("{input_device_count} assigned input devices"),
                egui::FontId::proportional(14.0),
                Color32::from_rgb(102, 112, 133),
            );

            let stats: SeatInputStats = self.activity.get(&seat_id);
            let stats_active = stats.is_active_within(Duration::from_secs(2));
            let stats_label = if stats_active {
                format!(
                    "Active · {} keyboard / {} mouse events",
                    stats.keyboard_events, stats.mouse_events
                )
            } else {
                format!(
                    "{} keyboard / {} mouse events",
                    stats.keyboard_events, stats.mouse_events
                )
            };
            let stats_color = if stats_active {
                Color32::from_rgb(39, 174, 96)
            } else {
                Color32::from_rgb(102, 112, 133)
            };
            painter.text(
                rect.left_top() + egui::vec2(18.0, 38.0),
                egui::Align2::LEFT_TOP,
                stats_label,
                egui::FontId::proportional(12.0),
                stats_color,
            );

            let pointer = self.pointers.get(&seat_id);
            let cursor_pos = egui::pos2(
                rect.left() + pointer.x * rect.width(),
                rect.top() + pointer.y * rect.height(),
            );
            let radius = if pointer.active { 12.0 } else { 9.0 };
            painter.circle_filled(cursor_pos, radius + 6.0, Color32::from_white_alpha(200));
            painter.circle_filled(cursor_pos, radius, color);
            painter.circle_stroke(cursor_pos, radius + 1.0, Stroke::new(1.5, Color32::WHITE));

            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Recent").strong());
                for event in self.recent_events.iter().take(3) {
                    ui.label(event);
                }
            });
        });
    }
}

fn parse_color(value: &str) -> Color32 {
    let value = value.trim_start_matches('#');
    if value.len() != 6 {
        return Color32::from_rgb(47, 128, 237);
    }

    let Ok(rgb) = u32::from_str_radix(value, 16) else {
        return Color32::from_rgb(47, 128, 237);
    };

    Color32::from_rgb(
        ((rgb >> 16) & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        (rgb & 0xff) as u8,
    )
}

fn display_bounds_label(bounds: DisplayBounds) -> String {
    format!(
        "display {}x{} at {},{}",
        bounds.width, bounds.height, bounds.x, bounds.y
    )
}

#[cfg(test)]
mod tests {
    use super::parse_display_bounds;

    #[test]
    fn parse_display_bounds_reads_position_and_size() {
        let bounds = parse_display_bounds("-1920,0,1920,1080").unwrap();

        assert_eq!(bounds.x, -1920);
        assert_eq!(bounds.y, 0);
        assert_eq!(bounds.width, 1920);
        assert_eq!(bounds.height, 1080);
    }
}
