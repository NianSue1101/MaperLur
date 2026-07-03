use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    process::Command,
    sync::mpsc::{self, Receiver, Sender},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use eframe::egui::{self, Color32, RichText, ScrollArea, Stroke};
use maperlur_core::{
    DesktopLaunchRequest, DeviceInfo, DeviceKind, DeviceSnapshot, DisplayBounds, ProjectConfig,
    RawInputEvent, RawInputEventKind, RawInputMonitorOptions, SeatActivityTracker, SeatConfig,
    SeatInputStats, SeatReadinessIssue, VirtualPointerMap, build_isolation_plan,
    build_runtime_plan, default_config_path, evaluate_project_readiness, launch_on_desktop,
    load_project_config, quick_setup_seat, ready_host_launch_candidates, run_gpu_probe,
    save_project_config, spawn_raw_input_listener,
};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 720.0])
            .with_min_inner_size([900.0, 580.0]),
        ..Default::default()
    };

    eframe::run_native(
        "MaperLur Seat Manager",
        options,
        Box::new(|cc| Ok(Box::new(MaperLurApp::new(cc)))),
    )
}

struct MaperLurApp {
    snapshot: DeviceSnapshot,
    config: ProjectConfig,
    selected_seat: usize,
    config_path: PathBuf,
    status: String,
    input_receiver: Receiver<RawInputEvent>,
    input_listener: Option<JoinHandle<anyhow::Result<()>>>,
    input_status: String,
    recent_input_events: VecDeque<SeatActivity>,
    device_activity: HashMap<String, DeviceActivity>,
    latest_input_device_id: Option<String>,
    virtual_pointers: VirtualPointerMap,
    diagnostics_receiver: Receiver<DiagnosticMessage>,
    diagnostics_sender: Sender<DiagnosticMessage>,
    diagnostics_status: String,
    diagnostics_report: String,
    gpu_probe_running: bool,
    activity_tracker: SeatActivityTracker,
    last_hotplug_rescan: Option<Instant>,
    pending_hotplug_rescan: bool,
}

#[derive(Debug, Clone)]
struct SeatActivity {
    seat_name: String,
    summary: String,
    device_id: String,
    color: Color32,
}

#[derive(Debug, Clone)]
struct DeviceActivity {
    seen_at: Instant,
    summary: String,
}

#[derive(Debug, Clone)]
enum DiagnosticMessage {
    GpuProbeFinished(Result<String, String>),
}

impl MaperLurApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_style(&cc.egui_ctx);

        let config_path = default_config_path();
        let mut config = load_project_config(&config_path).unwrap_or_default();
        config.ensure_non_empty();

        let (snapshot, status) = match maperlur_core::scan_devices() {
            Ok(snapshot) => {
                let status = format!(
                    "Ready: {} input devices, {} displays",
                    snapshot.input_devices.len(),
                    snapshot.displays.len()
                );
                (snapshot, status)
            }
            Err(error) => (
                DeviceSnapshot::default(),
                format!("Device scan failed: {error}"),
            ),
        };

        let (input_sender, input_receiver) = mpsc::channel();
        let input_listener =
            spawn_raw_input_listener(input_sender, RawInputMonitorOptions::default());
        let (diagnostics_sender, diagnostics_receiver) = mpsc::channel();

        Self {
            snapshot,
            config,
            selected_seat: 0,
            config_path,
            status,
            input_receiver,
            input_listener: Some(input_listener),
            input_status: "Live input monitor is running".to_string(),
            recent_input_events: VecDeque::with_capacity(64),
            device_activity: HashMap::new(),
            latest_input_device_id: None,
            virtual_pointers: VirtualPointerMap::default(),
            diagnostics_receiver,
            diagnostics_sender,
            diagnostics_status: "Diagnostics ready".to_string(),
            diagnostics_report: String::new(),
            gpu_probe_running: false,
            activity_tracker: SeatActivityTracker::default(),
            last_hotplug_rescan: None,
            pending_hotplug_rescan: false,
        }
    }

    fn refresh_devices(&mut self) {
        match maperlur_core::scan_devices() {
            Ok(snapshot) => {
                self.status = format!(
                    "Refreshed: {} input devices, {} displays",
                    snapshot.input_devices.len(),
                    snapshot.displays.len()
                );
                self.snapshot = snapshot;
            }
            Err(error) => {
                self.status = format!("Device scan failed: {error}");
            }
        }
    }

    fn save(&mut self) {
        match save_project_config(&self.config_path, &self.config) {
            Ok(()) => {
                self.status = format!("Saved {}", self.config_path.display());
            }
            Err(error) => {
                self.status = format!("Save failed: {error}");
            }
        }
    }

    fn quick_setup_selected_seat(&mut self) {
        let seat_name = self
            .config
            .seats
            .get(self.selected_seat)
            .map(|seat| seat.name.clone())
            .unwrap_or_else(|| "selected seat".to_string());

        match quick_setup_seat(
            &mut self.config,
            &self.snapshot,
            self.selected_seat,
            Some("notepad.exe"),
        ) {
            Ok(result) => {
                let summary = quick_setup_summary(&result);
                match save_project_config(&self.config_path, &self.config) {
                    Ok(()) => {
                        self.status = format!("Quick setup saved for {seat_name}: {summary}");
                    }
                    Err(error) => {
                        self.status = format!(
                            "Quick setup applied for {seat_name}, but save failed: {error}"
                        );
                    }
                }
            }
            Err(error) => {
                self.status = format!("Quick setup failed for {seat_name}: {error}");
            }
        }
    }

    fn assign_latest_device_to_selected_seat(&mut self) {
        let Some(device_id) = self.latest_input_device_id.clone() else {
            self.status = "Move a keyboard or mouse first, then use latest.".to_string();
            return;
        };
        let Some(device) = self
            .snapshot
            .input_devices
            .iter()
            .find(|device| device.id == device_id)
            .cloned()
        else {
            self.status = "Latest input device is no longer in the scan list.".to_string();
            return;
        };

        self.config.assign_input_to(self.selected_seat, &device.id);
        self.status = format!(
            "Assigned latest {} to {}",
            device.kind.label().to_lowercase(),
            self.config.seats[self.selected_seat].name
        );
    }

    fn selected_seat_mut(&mut self) -> Option<&mut SeatConfig> {
        self.config.seats.get_mut(self.selected_seat)
    }

    fn open_selected_host(&mut self) {
        let Some(seat) = self.config.seats.get(self.selected_seat) else {
            self.status = "No seat is selected".to_string();
            return;
        };

        let seat_id = seat.id.clone();
        let seat_name = seat.name.clone();
        let display_bounds = self.selected_display_bounds();
        if let Err(error) = save_project_config(&self.config_path, &self.config) {
            self.status = format!("Could not save before opening host: {error}");
            return;
        }

        match self.spawn_host(&seat_id, display_bounds) {
            Ok(()) => {
                self.status = format!("Opened host for {seat_name}");
            }
            Err(error) => {
                self.status = error;
            }
        }
    }

    fn open_ready_hosts(&mut self) {
        let candidates = ready_host_launch_candidates(&self.config, &self.snapshot);
        if candidates.is_empty() {
            self.status = "No ready seats to open".to_string();
            return;
        }

        if let Err(error) = save_project_config(&self.config_path, &self.config) {
            self.status = format!("Could not save before opening hosts: {error}");
            return;
        }

        let mut opened = 0usize;
        let mut failures = Vec::new();
        for candidate in candidates {
            match self.spawn_host(&candidate.seat_id, candidate.display_bounds) {
                Ok(()) => opened += 1,
                Err(error) => failures.push(format!("{}: {error}", candidate.seat_name)),
            }
        }

        if failures.is_empty() {
            self.status = format!("Opened {opened} ready hosts");
        } else {
            self.status = format!("Opened {opened}; failed {}", failures.join("; "));
        }
    }

    fn spawn_host(
        &self,
        seat_id: &str,
        display_bounds: Option<DisplayBounds>,
    ) -> Result<(), String> {
        let Ok(current_exe) = std::env::current_exe() else {
            return Err("Could not locate current executable".to_string());
        };

        let host_exe = current_exe.with_file_name("maperlur-seat-host.exe");
        let mut command = Command::new(&host_exe);
        command
            .arg("--seat")
            .arg(seat_id)
            .arg("--config")
            .arg(&self.config_path);
        if let Some(bounds) = display_bounds {
            command
                .arg("--display-bounds")
                .arg(display_bounds_arg(bounds));
        }

        match command.spawn() {
            Ok(_) => Ok(()),
            Err(error) => Err(format!("Could not open {}: {error}", host_exe.display())),
        }
    }

    fn selected_display_bounds(&self) -> Option<DisplayBounds> {
        let display_id = self
            .config
            .seats
            .get(self.selected_seat)?
            .display_id
            .as_ref()?;
        self.snapshot
            .displays
            .iter()
            .find(|display| &display.id == display_id)
            .and_then(|display| display.display_bounds)
    }

    fn drain_input_events(&mut self) {
        while let Ok(event) = self.input_receiver.try_recv() {
            if matches!(event.kind, RawInputEventKind::DeviceChange { .. }) {
                self.pending_hotplug_rescan = true;
            }
            let (seat_name, color) = self.seat_for_event(&event);
            self.track_device_activity(&event);
            self.apply_event_to_virtual_pointer(&event);
            self.activity_tracker.apply_event(&self.config, &event);
            if self.recent_input_events.len() >= 64 {
                self.recent_input_events.pop_back();
            }
            self.recent_input_events.push_front(SeatActivity {
                seat_name,
                summary: event.summary(),
                device_id: event.device_id,
                color,
            });
        }

        if self
            .input_listener
            .as_ref()
            .is_some_and(|listener| listener.is_finished())
        {
            if let Some(listener) = self.input_listener.take() {
                self.input_status = match listener.join() {
                    Ok(Ok(())) => "Live input monitor stopped".to_string(),
                    Ok(Err(error)) => format!("Live input monitor failed: {error}"),
                    Err(_) => "Live input monitor panicked".to_string(),
                };
            }
        }
    }

    /// Debounced hotplug rescan. When the Raw Input layer reports a device
    /// change, refresh the device snapshot so newly plugged keyboards, mice,
    /// displays, or audio endpoints appear without a manual Refresh click.
    fn handle_hotplug_rescan(&mut self) {
        if !self.pending_hotplug_rescan {
            return;
        }
        let due = self
            .last_hotplug_rescan
            .is_none_or(|instant| instant.elapsed() >= Duration::from_secs(2));
        if !due {
            return;
        }
        self.pending_hotplug_rescan = false;
        self.last_hotplug_rescan = Some(Instant::now());
        self.refresh_devices();
    }

    fn drain_diagnostics(&mut self) {
        while let Ok(message) = self.diagnostics_receiver.try_recv() {
            match message {
                DiagnosticMessage::GpuProbeFinished(Ok(report)) => {
                    self.diagnostics_report = report;
                    self.diagnostics_status = "GPU probe completed".to_string();
                    self.gpu_probe_running = false;
                }
                DiagnosticMessage::GpuProbeFinished(Err(error)) => {
                    self.diagnostics_report = error;
                    self.diagnostics_status = "GPU probe failed".to_string();
                    self.gpu_probe_running = false;
                }
            }
        }
    }

    fn run_desktop_probe(&mut self) {
        let request = DesktopLaunchRequest {
            desktop_name: format!("MaperLurGuiProbe-{}", std::process::id()),
            command_line: "cmd.exe /C exit 0".to_string(),
        };

        match launch_on_desktop(&request) {
            Ok(result) => {
                self.diagnostics_status = format!(
                    "Desktop probe launched pid {} on {}",
                    result.process_id, result.desktop_name
                );
            }
            Err(error) => {
                self.diagnostics_status = format!("Desktop probe failed: {error:#}");
            }
        }
    }

    fn run_gpu_probe(&mut self) {
        if self.gpu_probe_running {
            return;
        }

        self.gpu_probe_running = true;
        self.diagnostics_status = "GPU probe running".to_string();
        let sender = self.diagnostics_sender.clone();
        std::thread::spawn(move || {
            let message = match run_gpu_probe() {
                Ok(report) => DiagnosticMessage::GpuProbeFinished(Ok(report.text)),
                Err(error) => DiagnosticMessage::GpuProbeFinished(Err(format!("{error:#}"))),
            };
            let _ = sender.send(message);
        });
    }

    fn show_runtime_plan(&mut self) {
        let plan = build_runtime_plan(&self.config, &self.snapshot);
        let mut report = format!(
            "{}\nReady seats: {}/{}\n\nComponents:\n",
            plan.phase,
            plan.ready_seat_count(),
            plan.seats.len()
        );
        for component in &plan.components {
            report.push_str(&format!(
                "- {} [{}]\n  {}\n",
                component.name,
                component.status.label(),
                component.detail
            ));
        }
        report.push_str("\nSeats:\n");
        for seat in &plan.seats {
            report.push_str(&format!(
                "- {} ({}) enabled={} ready={} launchable={}\n",
                seat.seat_name, seat.seat_id, seat.enabled, seat.ready, seat.launchable
            ));
            for issue in &seat.issues {
                report.push_str(&format!("  - {issue}\n"));
            }
        }
        self.diagnostics_report = report;
        self.diagnostics_status = "Runtime plan generated".to_string();
    }

    fn show_isolation_plan(&mut self) {
        let plan = build_isolation_plan(&self.config, &self.snapshot);
        let mut report = format!(
            "{}\nReady seats for experiments: {}\n\n",
            plan.phase, plan.ready_seats
        );
        for track in &plan.tracks {
            report.push_str(&format!(
                "- {} [{}]\n  support: {}\n  next: {}\n  risk: {}\n",
                track.track.label(),
                track.status.label(),
                track.current_support,
                track.next_step,
                track.risk
            ));
        }
        self.diagnostics_report = report;
        self.diagnostics_status = "Isolation plan generated".to_string();
    }

    fn ensure_virtual_pointers(&mut self) {
        self.virtual_pointers.sync_seats(&self.config);
        self.activity_tracker.sync_seats(&self.config);
    }

    fn apply_event_to_virtual_pointer(&mut self, event: &RawInputEvent) {
        self.virtual_pointers.apply_event(&self.config, event);
    }

    fn track_device_activity(&mut self, event: &RawInputEvent) {
        if event.device_id.is_empty()
            || matches!(
                event.kind,
                RawInputEventKind::DeviceChange { .. } | RawInputEventKind::Unknown { .. }
            )
        {
            return;
        }

        self.latest_input_device_id = Some(event.device_id.clone());
        self.device_activity.insert(
            event.device_id.clone(),
            DeviceActivity {
                seen_at: Instant::now(),
                summary: event.summary(),
            },
        );
    }

    fn seat_for_event(&self, event: &RawInputEvent) -> (String, Color32) {
        if let Some(seat) = self.config.owner_of_input(&event.device_id) {
            return (seat.name.clone(), parse_color(&seat.color));
        }

        match event.kind {
            RawInputEventKind::DeviceChange { .. } => {
                ("System".to_string(), Color32::from_rgb(102, 112, 133))
            }
            _ => ("Unassigned".to_string(), Color32::from_rgb(102, 112, 133)),
        }
    }
}

impl eframe::App for MaperLurApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.drain_input_events();
        self.drain_diagnostics();
        self.handle_hotplug_rescan();
        self.ensure_virtual_pointers();
        ui.ctx().request_repaint_after(Duration::from_millis(100));

        egui::Panel::top("top_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("MaperLur");
                ui.separator();
                if ui.button("Refresh").clicked() {
                    self.refresh_devices();
                }
                if ui.button("Save").clicked() {
                    self.save();
                }
                if ui.button("Open ready hosts").clicked() {
                    self.open_ready_hosts();
                }
                ui.label(RichText::new(&self.status).color(Color32::from_rgb(74, 85, 104)));
            });
        });

        egui::Panel::left("seats")
            .resizable(false)
            .exact_size(240.0)
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.heading("Seats");
                    if ui.button("+").on_hover_text("Add seat").clicked() {
                        self.config.seats.push(self.config.next_seat());
                        self.selected_seat = self.config.seats.len() - 1;
                    }
                });
                ui.add_space(8.0);

                let readiness = evaluate_project_readiness(&self.config, &self.snapshot);
                for (index, seat) in self.config.seats.iter().enumerate() {
                    let selected = self.selected_seat == index;
                    let report = readiness
                        .seats
                        .iter()
                        .find(|report| report.seat_id == seat.id);
                    let ready = report.is_some_and(|report| report.ready);
                    let status = if !seat.enabled {
                        "Disabled"
                    } else if ready {
                        "Ready"
                    } else {
                        "Setup"
                    };
                    let label = format!(
                        "{}  {} inputs  {status}",
                        seat.name,
                        seat.input_device_ids.len()
                    );
                    let text = if seat.enabled {
                        RichText::new(label).strong()
                    } else {
                        RichText::new(label).color(Color32::from_gray(140))
                    };
                    if ui.selectable_label(selected, text).clicked() {
                        self.selected_seat = index;
                    }
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(RichText::new(self.config_path.display().to_string()).small());
                    if self.config.seats.len() > 1 && ui.button("Remove selected").clicked() {
                        self.config.seats.remove(self.selected_seat);
                        self.selected_seat = self
                            .selected_seat
                            .min(self.config.seats.len().saturating_sub(1));
                    }
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            if self.config.seats.is_empty() {
                self.config.ensure_non_empty();
            }
            self.selected_seat = self.selected_seat.min(self.config.seats.len() - 1);

            let seat_id = self.config.seats[self.selected_seat].id.clone();
            let seat_name = self.config.seats[self.selected_seat].name.clone();
            let seat_color = parse_color(&self.config.seats[self.selected_seat].color);

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(ui.cursor().min, egui::vec2(14.0, 28.0)),
                    3.0,
                    seat_color,
                );
                ui.add_space(20.0);
                ui.heading(seat_name);
                ui.label(RichText::new(seat_id).color(Color32::from_gray(110)));
                if ui.button("Quick setup").clicked() {
                    self.quick_setup_selected_seat();
                }
                if ui.button("Open host").clicked() {
                    self.open_selected_host();
                }
            });
            ui.add_space(10.0);

            if let Some(seat) = self.selected_seat_mut() {
                ui.horizontal(|ui| {
                    ui.label("Name");
                    ui.text_edit_singleline(&mut seat.name);
                    ui.label("Color");
                    ui.text_edit_singleline(&mut seat.color);
                });
                ui.horizontal(|ui| {
                    ui.label("Launch");
                    let launch_command = seat.launch_command.get_or_insert_with(String::new);
                    ui.text_edit_singleline(launch_command);
                    if launch_command.trim().is_empty() {
                        seat.launch_command = None;
                    }
                });
                if let Some(seat) = self.selected_seat_mut() {
                    ui.checkbox(&mut seat.enabled, "Enabled");
                    if !seat.enabled {
                        ui.label(
                            RichText::new("Disabled seats are skipped by Open ready hosts")
                                .small()
                                .color(Color32::from_gray(110)),
                        );
                    }
                }
            }

            self.selected_seat_readiness(ui);

            ui.separator();
            ui.columns(3, |columns| {
                columns[0].horizontal(|ui| {
                    ui.heading("Input devices");
                    if ui.button("Use latest").clicked() {
                        self.assign_latest_device_to_selected_seat();
                    }
                });
                columns[0].add_space(6.0);
                ScrollArea::vertical()
                    .id_salt("input_devices")
                    .max_height(500.0)
                    .show(&mut columns[0], |ui| {
                        for device in self.snapshot.input_devices.clone() {
                            self.device_assignment_row(ui, &device);
                        }
                        if self.snapshot.input_devices.is_empty() {
                            empty_state(ui, "No Raw Input devices were reported.");
                        }
                    });

                columns[1].heading("Displays");
                columns[1].add_space(6.0);
                ScrollArea::vertical()
                    .id_salt("display_devices")
                    .max_height(500.0)
                    .show(&mut columns[1], |ui| {
                        let selected_display =
                            self.config.seats[self.selected_seat].display_id.clone();
                        if ui
                            .radio(selected_display.is_none(), "No display assigned")
                            .clicked()
                        {
                            self.config.assign_display_to(self.selected_seat, None);
                        }
                        for display in self.snapshot.displays.clone() {
                            self.display_assignment_row(ui, &display);
                        }
                    });

                columns[2].heading("Audio");
                columns[2].add_space(6.0);
                ScrollArea::vertical()
                    .id_salt("audio_devices")
                    .max_height(500.0)
                    .show(&mut columns[2], |ui| {
                        let selected_audio =
                            self.config.seats[self.selected_seat].audio_device_id.clone();
                        if ui
                            .radio(selected_audio.is_none(), "No audio assigned")
                            .clicked()
                        {
                            self.config.assign_audio_to(self.selected_seat, None);
                        }
                        for audio in self.snapshot.audio_devices.clone() {
                            self.audio_assignment_row(ui, &audio);
                        }
                        if self.snapshot.audio_devices.is_empty() {
                            empty_state(ui, "No audio output devices were reported.");
                        }
                    });
            });

            ui.separator();
            self.diagnostics_view(ui);

            ui.separator();
            ui.heading("Seat sandbox");
            ui.add_space(6.0);
            self.seat_sandbox_view(ui);

            ui.separator();
            ui.horizontal(|ui| {
                ui.heading("Live input");
                ui.label(RichText::new(&self.input_status).color(Color32::from_gray(110)));
            });
            ui.add_space(6.0);
            self.live_input_view(ui);
        });
    }
}

impl MaperLurApp {
    fn device_assignment_row(&mut self, ui: &mut egui::Ui, device: &DeviceInfo) {
        let owner = self
            .config
            .owner_of_input(&device.id)
            .map(|seat| seat.id.clone());
        let checked = owner.as_deref() == Some(&self.config.seats[self.selected_seat].id);
        let mut next_checked = checked;
        let activity = self.device_activity.get(&device.id).cloned();
        let active = activity
            .as_ref()
            .is_some_and(|activity| activity.seen_at.elapsed() <= Duration::from_secs(2));

        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut next_checked, "");
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&device.name).strong());
                        if active {
                            ui.label(
                                RichText::new("Active")
                                    .small()
                                    .strong()
                                    .color(Color32::from_rgb(39, 174, 96)),
                            );
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(device.kind.label())
                                .small()
                                .color(kind_color(device.kind)),
                        );
                        if let Some(activity) = &activity {
                            ui.label(
                                RichText::new(activity_age_label(activity.seen_at.elapsed()))
                                    .small()
                                    .color(Color32::from_gray(100)),
                            );
                        }
                    });
                    if let Some(raw_path) = &device.raw_path {
                        ui.label(RichText::new(shorten(raw_path, 70)).small().monospace());
                    }
                    if let Some(activity) = &activity {
                        ui.label(
                            RichText::new(shorten(&activity.summary, 90))
                                .small()
                                .color(Color32::from_gray(100)),
                        );
                    }
                    if let Some(owner_id) = &owner {
                        ui.label(RichText::new(format!("Assigned to {owner_id}")).small());
                    }
                });
            });
        });

        if next_checked != checked {
            if next_checked {
                self.config.assign_input_to(self.selected_seat, &device.id);
            } else {
                self.config.unassign_input(&device.id);
            }
        }
    }

    fn display_assignment_row(&mut self, ui: &mut egui::Ui, display: &DeviceInfo) {
        let owner = self
            .config
            .owner_of_display(&display.id)
            .map(|seat| seat.id.clone());
        let checked = owner.as_deref() == Some(&self.config.seats[self.selected_seat].id);

        ui.group(|ui| {
            ui.horizontal(|ui| {
                if ui.radio(checked, "").clicked() {
                    self.config
                        .assign_display_to(self.selected_seat, Some(display.id.clone()));
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(&display.name).strong());
                    if let Some(raw_path) = &display.raw_path {
                        ui.label(RichText::new(raw_path).small().monospace());
                    }
                    if let Some(bounds) = display.display_bounds {
                        ui.label(
                            RichText::new(display_bounds_label(bounds))
                                .small()
                                .color(Color32::from_gray(100)),
                        );
                    }
                    if let Some(owner_id) = owner {
                        ui.label(RichText::new(format!("Assigned to {owner_id}")).small());
                    }
                });
            });
        });
    }

    fn audio_assignment_row(&mut self, ui: &mut egui::Ui, audio: &DeviceInfo) {
        let owner = self
            .config
            .owner_of_audio(&audio.id)
            .map(|seat| seat.id.clone());
        let checked = owner.as_deref() == Some(&self.config.seats[self.selected_seat].id);

        ui.group(|ui| {
            ui.horizontal(|ui| {
                if ui.radio(checked, "").clicked() {
                    self.config
                        .assign_audio_to(self.selected_seat, Some(audio.id.clone()));
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(&audio.name).strong());
                    if let Some(raw_path) = &audio.raw_path {
                        ui.label(RichText::new(raw_path).small().monospace());
                    }
                    if let Some(owner_id) = owner {
                        ui.label(RichText::new(format!("Assigned to {owner_id}")).small());
                    }
                });
            });
        });
    }

    fn live_input_view(&self, ui: &mut egui::Ui) {
        if self.recent_input_events.is_empty() {
            empty_state(
                ui,
                "Move a mouse or press a key to see per-device input activity.",
            );
            return;
        }

        ScrollArea::vertical()
            .id_salt("live_input_events")
            .max_height(160.0)
            .show(ui, |ui| {
                for activity in &self.recent_input_events {
                    ui.horizontal(|ui| {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                ui.cursor().min + egui::vec2(0.0, 4.0),
                                egui::vec2(10.0, 18.0),
                            ),
                            2.0,
                            activity.color,
                        );
                        ui.add_space(16.0);
                        ui.label(RichText::new(&activity.seat_name).strong());
                        ui.label(&activity.summary);
                    });
                    ui.label(
                        RichText::new(shorten(&activity.device_id, 110))
                            .small()
                            .monospace()
                            .color(Color32::from_gray(110)),
                    );
                    ui.add_space(4.0);
                }
            });
    }

    fn selected_seat_readiness(&self, ui: &mut egui::Ui) {
        let readiness = evaluate_project_readiness(&self.config, &self.snapshot);
        let Some(seat_report) = readiness
            .seats
            .iter()
            .find(|report| report.seat_id == self.config.seats[self.selected_seat].id)
        else {
            return;
        };

        let color = if seat_report.ready {
            Color32::from_rgb(39, 174, 96)
        } else {
            Color32::from_rgb(242, 153, 74)
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(if seat_report.ready {
                    "Ready"
                } else {
                    "Setup needed"
                })
                .color(color)
                .strong(),
            );
            if seat_report.issues.is_empty() {
                ui.label("Seat has keyboard, mouse, display, audio, and launch command.");
            } else {
                for issue in &seat_report.issues {
                    ui.label(RichText::new(issue_label(issue)).color(Color32::from_gray(100)));
                }
            }
        });
    }

    fn diagnostics_view(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Diagnostics");
            ui.label(RichText::new(&self.diagnostics_status).color(Color32::from_gray(110)));
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "Input devices: {}",
                self.snapshot.input_devices.len()
            ));
            ui.separator();
            ui.label(format!("Displays: {}", self.snapshot.displays.len()));
            ui.separator();
            ui.label(format!("Audio: {}", self.snapshot.audio_devices.len()));
            ui.separator();
            ui.label(format!("Seats: {}", self.config.seats.len()));
            if ui.button("Runtime plan").clicked() {
                self.show_runtime_plan();
            }
            if ui.button("Isolation plan").clicked() {
                self.show_isolation_plan();
            }
            if ui.button("Desktop probe").clicked() {
                self.run_desktop_probe();
            }
            if ui
                .add_enabled(!self.gpu_probe_running, egui::Button::new("GPU probe"))
                .clicked()
            {
                self.run_gpu_probe();
            }
        });

        if !self.diagnostics_report.is_empty() {
            ScrollArea::vertical()
                .id_salt("diagnostics_report")
                .max_height(140.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(&self.diagnostics_report).monospace().small());
                });
        }
    }

    fn seat_sandbox_view(&self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        let columns = if width > 720.0 { 3 } else { 2 };
        egui::Grid::new("seat_sandbox_grid")
            .num_columns(columns)
            .spacing(egui::vec2(10.0, 10.0))
            .show(ui, |ui| {
                for (index, seat) in self.config.seats.iter().enumerate() {
                    self.seat_sandbox_cell(ui, seat);
                    if (index + 1) % columns == 0 {
                        ui.end_row();
                    }
                }
            });
    }

    fn seat_sandbox_cell(&self, ui: &mut egui::Ui, seat: &SeatConfig) {
        let desired_size = egui::vec2((ui.available_width() / 2.0).clamp(220.0, 360.0), 128.0);
        let (rect, _response) = ui.allocate_exact_size(desired_size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        let color = parse_color(&seat.color);
        let pointer = self.virtual_pointers.get(&seat.id);
        let stats: SeatInputStats = self.activity_tracker.get(&seat.id);
        let active = stats.is_active_within(Duration::from_secs(2));

        painter.rect_filled(rect, 6.0, Color32::from_rgb(247, 249, 252));
        painter.rect_stroke(
            rect,
            6.0,
            Stroke::new(1.0, Color32::from_rgb(220, 226, 235)),
            egui::StrokeKind::Outside,
        );
        painter.text(
            rect.left_top() + egui::vec2(12.0, 10.0),
            egui::Align2::LEFT_TOP,
            &seat.name,
            egui::FontId::proportional(15.0),
            Color32::from_rgb(29, 41, 57),
        );
        let status_text = if !seat.enabled {
            "Disabled".to_string()
        } else if active {
            format!(
                "{} inputs · active ({}k/{}m)",
                seat.input_device_ids.len(),
                stats.keyboard_events,
                stats.mouse_events
            )
        } else {
            format!(
                "{} inputs · {}k/{}m events",
                seat.input_device_ids.len(),
                stats.keyboard_events,
                stats.mouse_events
            )
        };
        let status_color = if active && seat.enabled {
            Color32::from_rgb(39, 174, 96)
        } else {
            Color32::from_rgb(102, 112, 133)
        };
        painter.text(
            rect.left_top() + egui::vec2(12.0, 34.0),
            egui::Align2::LEFT_TOP,
            status_text,
            egui::FontId::proportional(12.0),
            status_color,
        );

        let cursor_pos = egui::pos2(
            rect.left() + pointer.x * rect.width(),
            rect.top() + pointer.y * rect.height(),
        );
        let radius = if pointer.active { 8.0 } else { 6.0 };
        painter.circle_filled(cursor_pos, radius + 4.0, Color32::from_white_alpha(180));
        painter.circle_filled(cursor_pos, radius, color);
        painter.circle_stroke(cursor_pos, radius + 1.0, Stroke::new(1.0, Color32::WHITE));
    }
}

fn apply_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::light();
    visuals.widgets.active.bg_fill = Color32::from_rgb(45, 128, 237);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(232, 240, 252);
    visuals.window_stroke = Stroke::new(1.0, Color32::from_rgb(220, 226, 235));
    ctx.set_visuals(visuals);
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

fn kind_color(kind: DeviceKind) -> Color32 {
    match kind {
        DeviceKind::Keyboard => Color32::from_rgb(45, 128, 237),
        DeviceKind::Mouse => Color32::from_rgb(39, 174, 96),
        DeviceKind::Hid => Color32::from_rgb(242, 153, 74),
        DeviceKind::Display => Color32::from_rgb(155, 81, 224),
        DeviceKind::Audio => Color32::from_rgb(0, 168, 168),
        DeviceKind::Unknown => Color32::from_rgb(102, 112, 133),
    }
}

fn shorten(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }

    let tail: String = value
        .chars()
        .rev()
        .take(max_chars.saturating_sub(3))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("...{tail}")
}

fn activity_age_label(elapsed: Duration) -> String {
    if elapsed <= Duration::from_millis(900) {
        "just now".to_string()
    } else if elapsed <= Duration::from_secs(59) {
        format!("{}s ago", elapsed.as_secs())
    } else {
        format!("{}m ago", elapsed.as_secs() / 60)
    }
}

fn display_bounds_arg(bounds: DisplayBounds) -> String {
    format!(
        "{},{},{},{}",
        bounds.x, bounds.y, bounds.width, bounds.height
    )
}

fn display_bounds_label(bounds: DisplayBounds) -> String {
    let primary = if bounds.primary { " primary" } else { "" };
    format!(
        "{}x{} at {},{}{}",
        bounds.width, bounds.height, bounds.x, bounds.y, primary
    )
}

fn empty_state(ui: &mut egui::Ui, text: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(text).color(Color32::from_gray(110)));
}

fn quick_setup_summary(result: &maperlur_core::QuickSetupResult) -> String {
    let mut parts = Vec::new();
    if let Some(device_id) = &result.assigned_keyboard {
        parts.push(format!("keyboard {device_id}"));
    }
    if let Some(device_id) = &result.assigned_mouse {
        parts.push(format!("mouse {device_id}"));
    }
    if let Some(display_id) = &result.assigned_display {
        parts.push(format!("display {display_id}"));
    }
    if let Some(audio_id) = &result.assigned_audio {
        parts.push(format!("audio {audio_id}"));
    }
    if result.launch_command_set {
        parts.push("launch command".to_string());
    }

    if parts.is_empty() {
        "no free missing items found".to_string()
    } else {
        parts.join(", ")
    }
}

fn issue_label(issue: &SeatReadinessIssue) -> String {
    issue.label()
}
