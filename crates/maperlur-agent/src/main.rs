use std::{path::PathBuf, process::Command, sync::mpsc};

use anyhow::bail;
use maperlur_core::{
    DesktopLaunchRequest, DisplayBounds, ProjectConfig, RawInputEvent, RawInputMonitorOptions,
    SeatProcessLaunchRequest, default_config_path, evaluate_project_readiness, launch_on_desktop,
    launch_seat_process, load_project_config, quick_setup_seat, ready_host_launch_candidates,
    run_gpu_probe, save_project_config, spawn_raw_input_listener,
};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("scan") => scan(),
        Some("listen-input") => listen_input(&args[2..]),
        Some("desktop-probe") => desktop_probe(&args[2..]),
        Some("gpu-probe") => gpu_probe(),
        Some("validate-config") => validate_config(&args[2..]),
        Some("quick-setup") => quick_setup(&args[2..]),
        Some("process-probe") => process_probe(&args[2..]),
        Some("open-hosts") => open_hosts(&args[2..]),
        Some("help") | Some("--help") | Some("-h") | None => {
            print_help();
            Ok(())
        }
        Some(command) => bail!("unknown command '{command}'. Run `maperlur-agent help`."),
    }
}

fn open_hosts(args: &[String]) -> anyhow::Result<()> {
    let mut config_path = default_config_path();
    let mut dry_run = false;
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--config" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    bail!("--config needs a path");
                };
                config_path = PathBuf::from(value);
            }
            "--dry-run" => {
                dry_run = true;
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            flag => bail!("unknown open-hosts option '{flag}'"),
        }
        index += 1;
    }

    let mut config = load_project_config(&config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let candidates = ready_host_launch_candidates(&config, &snapshot);
    if candidates.is_empty() {
        println!("No ready seats to open.");
        return Ok(());
    }

    let host_exe = seat_host_executable()?;
    println!("Host executable: {}", host_exe.display());
    for candidate in &candidates {
        println!("- {} ({})", candidate.seat_name, candidate.seat_id);
        if let Some(bounds) = candidate.display_bounds {
            println!("  display: {}", display_bounds_arg(bounds));
        }
    }

    if dry_run {
        println!("Dry run: not launching hosts.");
        return Ok(());
    }

    for candidate in candidates {
        let mut command = Command::new(&host_exe);
        command
            .arg("--seat")
            .arg(&candidate.seat_id)
            .arg("--config")
            .arg(&config_path);
        if let Some(bounds) = candidate.display_bounds {
            command
                .arg("--display-bounds")
                .arg(display_bounds_arg(bounds));
        }
        command.spawn()?;
    }

    Ok(())
}

fn process_probe(args: &[String]) -> anyhow::Result<()> {
    let mut command_line = "cmd.exe /C exit 0".to_string();
    let mut display_bounds = None;
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--command" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    bail!("--command needs a command line");
                };
                command_line = value.clone();
            }
            "--display-bounds" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    bail!("--display-bounds needs X,Y,W,H");
                };
                display_bounds = Some(parse_display_bounds(value)?);
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            flag => bail!("unknown process-probe option '{flag}'"),
        }
        index += 1;
    }

    let mut process = launch_seat_process(&SeatProcessLaunchRequest {
        command_line,
        seat_id: "probe".to_string(),
        seat_name: "Probe".to_string(),
        display_bounds,
    })?;
    let process_id = process.process_id();
    let exit_code = process.wait_exit_code()?;

    println!("Launched process pid={process_id}");
    println!("Exit code: {exit_code:?}");
    Ok(())
}

fn quick_setup(args: &[String]) -> anyhow::Result<()> {
    let mut config_path = default_config_path();
    let mut seat_selector: Option<String> = None;
    let mut launch_command = Some("notepad.exe".to_string());
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--config" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    bail!("--config needs a path");
                };
                config_path = PathBuf::from(value);
            }
            "--seat" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    bail!("--seat needs a seat id or name");
                };
                seat_selector = Some(value.clone());
            }
            "--launch" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    bail!("--launch needs a command line");
                };
                launch_command = Some(value.clone());
            }
            "--no-launch" => {
                launch_command = None;
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            flag => bail!("unknown quick-setup option '{flag}'"),
        }
        index += 1;
    }

    let mut config = load_project_config(&config_path).unwrap_or_default();
    config.ensure_non_empty();
    let seat_index = match seat_selector.as_deref() {
        Some(selector) => find_seat_index(&config, selector)?,
        None => 0,
    };
    let snapshot = maperlur_core::scan_devices()?;
    let result = quick_setup_seat(
        &mut config,
        &snapshot,
        seat_index,
        launch_command.as_deref(),
    )?;
    save_project_config(&config_path, &config)?;

    println!("Config: {}", config_path.display());
    println!("Seat: {}", result.seat_id);
    println!(
        "Assigned keyboard: {}",
        result.assigned_keyboard.as_deref().unwrap_or("<none>")
    );
    println!(
        "Assigned mouse: {}",
        result.assigned_mouse.as_deref().unwrap_or("<none>")
    );
    println!(
        "Assigned display: {}",
        result.assigned_display.as_deref().unwrap_or("<none>")
    );
    println!(
        "Assigned audio: {}",
        result.assigned_audio.as_deref().unwrap_or("<none>")
    );
    println!(
        "Launch command set: {}",
        if result.launch_command_set {
            "yes"
        } else {
            "no"
        }
    );

    Ok(())
}

fn validate_config(args: &[String]) -> anyhow::Result<()> {
    let mut config_path = default_config_path();
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--config" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    bail!("--config needs a path");
                };
                config_path = PathBuf::from(value);
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            flag => bail!("unknown validate-config option '{flag}'"),
        }
        index += 1;
    }

    let mut config = load_project_config(&config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let report = evaluate_project_readiness(&config, &snapshot);

    println!("Config: {}", config_path.display());
    println!(
        "Seats ready: {}/{}",
        report.ready_count(),
        report.seats.len()
    );
    for seat in &report.seats {
        let disabled = seat
            .issues
            .iter()
            .any(|issue| matches!(issue, maperlur_core::SeatReadinessIssue::SeatDisabled));
        let state = if disabled {
            "Disabled"
        } else if seat.ready {
            "Ready"
        } else {
            "Setup needed"
        };
        println!("- {} ({})", seat.seat_name, state);
        for issue in &seat.issues {
            println!("  - {}", issue.label());
        }
    }

    Ok(())
}

fn gpu_probe() -> anyhow::Result<()> {
    let report = run_gpu_probe()?;
    print!("{}", report.text);
    Ok(())
}

fn desktop_probe(args: &[String]) -> anyhow::Result<()> {
    let mut desktop_name = format!("MaperLurProbe-{}", std::process::id());
    let mut command_line = "cmd.exe /C exit 0".to_string();
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--desktop" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    bail!("--desktop needs a name");
                };
                desktop_name = value.clone();
            }
            "--command" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    bail!("--command needs a command line");
                };
                command_line = value.clone();
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            flag => bail!("unknown desktop-probe option '{flag}'"),
        }
        index += 1;
    }

    let result = launch_on_desktop(&DesktopLaunchRequest {
        desktop_name,
        command_line,
    })?;
    println!(
        "Launched pid={} tid={} on desktop={}",
        result.process_id, result.thread_id, result.desktop_name
    );
    Ok(())
}

fn scan() -> anyhow::Result<()> {
    let snapshot = maperlur_core::scan_devices()?;

    println!("Input devices: {}", snapshot.input_devices.len());
    for device in &snapshot.input_devices {
        println!("- [{}] {}", device.kind.label(), device.name);
        if let Some(raw_path) = &device.raw_path {
            println!("  {raw_path}");
        }
    }

    println!("Displays: {}", snapshot.displays.len());
    for display in &snapshot.displays {
        println!("- {}", display.name);
    }

    println!("Audio devices: {}", snapshot.audio_devices.len());
    for audio in &snapshot.audio_devices {
        println!("- [{}] {}", audio.kind.label(), audio.name);
        if let Some(raw_path) = &audio.raw_path {
            println!("  {raw_path}");
        }
    }

    Ok(())
}

fn listen_input(args: &[String]) -> anyhow::Result<()> {
    let options = ListenOptions::parse(args)?;
    let config_path = options
        .config_path
        .clone()
        .unwrap_or_else(default_config_path);
    let config = match load_project_config(&config_path) {
        Ok(config) => {
            println!("Loaded seat config {}", config_path.display());
            config
        }
        Err(error) => {
            eprintln!(
                "Seat config not loaded from {}: {error}. Events will be unassigned.",
                config_path.display()
            );
            ProjectConfig::default()
        }
    };

    let assignments = seat_assignments(&config);
    let (sender, receiver) = mpsc::channel();
    let handle = spawn_raw_input_listener(
        sender,
        RawInputMonitorOptions {
            duration_ms: options.duration_ms,
            max_events: options.max_events,
        },
    );

    println!("Listening for Raw Input keyboard/mouse events. Press Ctrl+C to stop.");
    for event in receiver {
        print_event(&event, &assignments);
    }

    match handle.join() {
        Ok(result) => result,
        Err(_) => bail!("Raw Input listener thread panicked"),
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ListenOptions {
    pub(crate) duration_ms: Option<u32>,
    pub(crate) max_events: Option<usize>,
    pub(crate) config_path: Option<PathBuf>,
}

impl ListenOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            duration_ms: None,
            max_events: None,
            config_path: None,
        };
        let mut index = 0;

        while index < args.len() {
            match args[index].as_str() {
                "--duration-ms" => {
                    index += 1;
                    let Some(value) = args.get(index) else {
                        bail!("--duration-ms needs a value");
                    };
                    options.duration_ms = Some(value.parse()?);
                }
                "--max-events" => {
                    index += 1;
                    let Some(value) = args.get(index) else {
                        bail!("--max-events needs a value");
                    };
                    options.max_events = Some(value.parse()?);
                }
                "--config" => {
                    index += 1;
                    let Some(value) = args.get(index) else {
                        bail!("--config needs a path");
                    };
                    options.config_path = Some(PathBuf::from(value));
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown listen-input option '{flag}'"),
            }
            index += 1;
        }

        Ok(options)
    }
}

fn print_help() {
    println!(
        "MaperLur agent\n\
\n\
Usage:\n\
  maperlur-agent scan\n\
  maperlur-agent listen-input [--duration-ms N] [--max-events N] [--config PATH]\n\
  maperlur-agent desktop-probe [--desktop NAME] [--command COMMAND]\n\
  maperlur-agent gpu-probe\n\
  maperlur-agent validate-config [--config PATH]\n\
  maperlur-agent quick-setup [--config PATH] [--seat ID_OR_NAME] [--launch COMMAND|--no-launch]\n\
  maperlur-agent process-probe [--command COMMAND] [--display-bounds X,Y,W,H]\n\
  maperlur-agent open-hosts [--config PATH] [--dry-run]\n\
\n\
Commands:\n\
  scan          Print Raw Input devices, displays, and audio devices.\\n\
  listen-input  Observe per-device keyboard and mouse Raw Input events with seat labels.\\n\
  desktop-probe Create a Win32 desktop and launch a short-lived process on it.\\n\
  gpu-probe     Print read-only GPU and Hyper-V GPU partitioning diagnostics.\\n\
  validate-config Check seat readiness against currently detected devices.\\n\
  quick-setup   Fill missing free keyboard, mouse, display, audio, and launch command for a seat.\\n\
  process-probe Verify the seat process launcher with a short-lived command.\n\
  open-hosts    Open one host window for every ready seat.\n\
\n\
Notes:\n\
  listen-input does not suppress normal Windows input delivery yet."
    );
}

fn find_seat_index(config: &ProjectConfig, selector: &str) -> anyhow::Result<usize> {
    config
        .seats
        .iter()
        .position(|seat| seat.id == selector || seat.name == selector)
        .ok_or_else(|| anyhow::anyhow!("seat '{selector}' was not found"))
}

fn parse_display_bounds(value: &str) -> anyhow::Result<DisplayBounds> {
    let parts: Vec<&str> = value.split(',').collect();
    if parts.len() != 4 {
        bail!("display bounds must be X,Y,W,H");
    }

    Ok(DisplayBounds {
        x: parts[0].parse()?,
        y: parts[1].parse()?,
        width: parts[2].parse()?,
        height: parts[3].parse()?,
        primary: false,
    })
}

fn display_bounds_arg(bounds: DisplayBounds) -> String {
    format!(
        "{},{},{},{}",
        bounds.x, bounds.y, bounds.width, bounds.height
    )
}

fn seat_host_executable() -> anyhow::Result<PathBuf> {
    let current_exe = std::env::current_exe()?;
    Ok(current_exe.with_file_name("maperlur-seat-host.exe"))
}

fn seat_assignments(config: &ProjectConfig) -> Vec<(String, String)> {
    config
        .seats
        .iter()
        .flat_map(|seat| {
            seat.input_device_ids
                .iter()
                .map(|device_id| (device_id.clone(), seat.name.clone()))
        })
        .collect()
}

fn print_event(event: &RawInputEvent, assignments: &[(String, String)]) {
    let seat_name = assignments
        .iter()
        .find(|(device_id, _seat_name)| device_id == &event.device_id)
        .map(|(_device_id, seat_name)| seat_name.as_str())
        .unwrap_or("<unassigned>");
    println!(
        "{} seat={} device={}",
        event.summary(),
        seat_name,
        event.device_id
    );
}
