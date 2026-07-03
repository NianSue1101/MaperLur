use std::{fs, path::PathBuf, process::Command, thread, time::Duration};

use anyhow::bail;
use maperlur_core::{
    DisplayBounds, IsolationPlan, ProjectConfig, RuntimePlan, build_isolation_plan,
    build_runtime_plan, default_config_path, load_project_config, ready_host_launch_candidates,
};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("run-once") => run_once(&args[2..]),
        Some("watch") => watch(&args[2..]),
        Some("plan") => plan(&args[2..]),
        Some("export-plan") => export_plan(&args[2..]),
        Some("launch-hosts") => launch_hosts(&args[2..]),
        Some("help") | Some("--help") | Some("-h") | None => {
            print_help();
            Ok(())
        }
        Some(command) => bail!("unknown command '{command}'. Run `maperlur-service help`."),
    }
}

fn run_once(args: &[String]) -> anyhow::Result<()> {
    let options = ServiceOptions::parse(args)?;
    let (config, runtime_plan, isolation_plan) = build_plans(&options.config_path)?;

    println!("MaperLur service cycle");
    println!("Config seats: {}", config.seats.len());
    print_runtime_plan(&runtime_plan);
    print_isolation_plan(&isolation_plan);
    Ok(())
}

fn watch(args: &[String]) -> anyhow::Result<()> {
    let options = ServiceOptions::parse(args)?;
    loop {
        let (config, runtime_plan, isolation_plan) = build_plans(&options.config_path)?;
        println!("MaperLur service watch tick");
        println!("Config seats: {}", config.seats.len());
        println!(
            "Runtime ready seats: {}/{}",
            runtime_plan.ready_seat_count(),
            runtime_plan.seats.len()
        );
        println!(
            "Isolation actionable: {}",
            if isolation_plan.has_actionable_track() {
                "yes"
            } else {
                "no"
            }
        );
        println!();
        thread::sleep(Duration::from_secs(options.interval_seconds));
    }
}

fn plan(args: &[String]) -> anyhow::Result<()> {
    let options = ServiceOptions::parse(args)?;
    let (_config, runtime_plan, isolation_plan) = build_plans(&options.config_path)?;
    print_runtime_plan(&runtime_plan);
    print_isolation_plan(&isolation_plan);
    Ok(())
}

fn export_plan(args: &[String]) -> anyhow::Result<()> {
    let options = ExportOptions::parse(args)?;
    let (config, runtime_plan, isolation_plan) = build_plans(&options.config_path)?;
    let report = serde_json::json!({
        "schema_version": 1,
        "config_path": options.config_path,
        "seat_count": config.seats.len(),
        "runtime": runtime_plan,
        "isolation": isolation_plan,
    });
    let data = serde_json::to_string_pretty(&report)?;
    if let Some(output_path) = options.output_path {
        if let Some(parent) = output_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&output_path, data)?;
        println!("Plan report written: {}", output_path.display());
    } else {
        println!("{data}");
    }
    Ok(())
}

fn launch_hosts(args: &[String]) -> anyhow::Result<()> {
    let options = LaunchHostsOptions::parse(args)?;
    let mut config = load_project_config(&options.config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let candidates = ready_host_launch_candidates(&config, &snapshot);
    if candidates.is_empty() {
        println!("No ready seats to launch.");
        return Ok(());
    }

    let host_exe = options.host_exe.unwrap_or_else(seat_host_executable);
    println!("Host executable: {}", host_exe.display());
    for candidate in &candidates {
        println!("- {} ({})", candidate.seat_name, candidate.seat_id);
        if let Some(bounds) = candidate.display_bounds {
            println!("  display: {}", display_bounds_arg(bounds));
        }
    }

    if options.dry_run {
        println!("Dry run: not launching hosts.");
        return Ok(());
    }

    for candidate in candidates {
        let mut command = Command::new(&host_exe);
        command
            .arg("--seat")
            .arg(&candidate.seat_id)
            .arg("--config")
            .arg(&options.config_path);
        if let Some(bounds) = candidate.display_bounds {
            command
                .arg("--display-bounds")
                .arg(display_bounds_arg(bounds));
        }
        command.spawn()?;
    }

    Ok(())
}

fn build_plans(config_path: &PathBuf) -> anyhow::Result<(ProjectConfig, RuntimePlan, IsolationPlan)> {
    let mut config = load_project_config(config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let runtime_plan = build_runtime_plan(&config, &snapshot);
    let isolation_plan = build_isolation_plan(&config, &snapshot);
    Ok((config, runtime_plan, isolation_plan))
}

#[derive(Debug, Clone)]
struct ServiceOptions {
    config_path: PathBuf,
    interval_seconds: u64,
}

impl ServiceOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            config_path: default_config_path(),
            interval_seconds: 5,
        };
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    let Some(value) = args.get(index) else {
                        bail!("--config needs a path");
                    };
                    options.config_path = PathBuf::from(value);
                }
                "--interval-seconds" => {
                    index += 1;
                    let Some(value) = args.get(index) else {
                        bail!("--interval-seconds needs a number");
                    };
                    options.interval_seconds = value.parse()?;
                    if options.interval_seconds == 0 {
                        bail!("--interval-seconds must be greater than zero");
                    }
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown service option '{flag}'"),
            }
            index += 1;
        }
        Ok(options)
    }
}

#[derive(Debug, Clone)]
struct ExportOptions {
    config_path: PathBuf,
    output_path: Option<PathBuf>,
}

impl ExportOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            config_path: default_config_path(),
            output_path: None,
        };
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    options.config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--output" => {
                    index += 1;
                    options.output_path = Some(PathBuf::from(require_arg(args, index, "--output")?));
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown export-plan option '{flag}'"),
            }
            index += 1;
        }
        Ok(options)
    }
}

#[derive(Debug, Clone)]
struct LaunchHostsOptions {
    config_path: PathBuf,
    dry_run: bool,
    host_exe: Option<PathBuf>,
}

impl LaunchHostsOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            config_path: default_config_path(),
            dry_run: false,
            host_exe: None,
        };
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    options.config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--dry-run" => {
                    options.dry_run = true;
                }
                "--host-exe" => {
                    index += 1;
                    options.host_exe = Some(PathBuf::from(require_arg(args, index, "--host-exe")?));
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown launch-hosts option '{flag}'"),
            }
            index += 1;
        }
        Ok(options)
    }
}

fn require_arg(args: &[String], index: usize, flag: &str) -> anyhow::Result<String> {
    args.get(index)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("{flag} needs a value"))
}

fn seat_host_executable() -> PathBuf {
    std::env::current_exe()
        .map(|path| path.with_file_name("maperlur-seat-host.exe"))
        .unwrap_or_else(|_| PathBuf::from("maperlur-seat-host.exe"))
}

fn display_bounds_arg(bounds: DisplayBounds) -> String {
    format!(
        "{},{},{},{}",
        bounds.x, bounds.y, bounds.width, bounds.height
    )
}

fn print_runtime_plan(plan: &RuntimePlan) {
    println!("\n{}", plan.phase);
    println!("Ready seats: {}/{}", plan.ready_seat_count(), plan.seats.len());
    println!("Components:");
    for component in &plan.components {
        println!(
            "- {} [{}]: {}",
            component.name,
            component.status.label(),
            component.detail
        );
    }
    println!("Seats:");
    for seat in &plan.seats {
        println!(
            "- {} ({}) enabled={} ready={} launchable={}",
            seat.seat_name, seat.seat_id, seat.enabled, seat.ready, seat.launchable
        );
        for issue in &seat.issues {
            println!("  - {issue}");
        }
    }
}

fn print_isolation_plan(plan: &IsolationPlan) {
    println!("\n{}", plan.phase);
    println!("Ready seats for experiments: {}", plan.ready_seats);
    for track in &plan.tracks {
        println!("- {} [{}]", track.track.label(), track.status.label());
        println!("  support: {}", track.current_support);
        println!("  next: {}", track.next_step);
        println!("  risk: {}", track.risk);
    }
}

fn print_help() {
    println!(
        "MaperLur service skeleton\n\
\n\
Usage:\n\
  maperlur-service run-once [--config PATH]\n\
  maperlur-service watch [--config PATH] [--interval-seconds N]\n\
  maperlur-service plan [--config PATH]\n\
  maperlur-service export-plan [--config PATH] [--output PATH]\n\
  maperlur-service launch-hosts [--config PATH] [--dry-run] [--host-exe PATH]\n\
\n\
Commands:\n\
  run-once      Load config, scan devices, and print one service cycle.\n\
  watch         Repeat the service planning cycle for development diagnostics.\n\
  plan          Print Phase 2 runtime and Phase 3 isolation plans.\n\
  export-plan   Write the runtime/isolation report as JSON or print it to stdout.\n\
  launch-hosts  Launch one seat-host window for every currently ready seat.\n\
\n\
This is a Phase 2 prototype process, not a Windows SCM-registered service yet."
    );
}
