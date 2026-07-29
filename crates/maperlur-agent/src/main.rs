use std::{path::PathBuf, process::Command, str::FromStr, sync::mpsc, thread, time::Duration};

use anyhow::bail;
use maperlur_core::{
    DesktopLaunchRequest, DisplayBounds, DisplayTopologyChangePlan, HIDHIDE_CONTROL_DEVICE,
    InputRoutingObservationReport, IsolationExperimentLog, IsolationObservation,
    IsolationObservationKind, IsolationObservationOutcome, IsolationPlan, IsolationTrack,
    NativeWorkplaceStageStatus, ProjectConfig, RawInputEvent, RawInputMonitorOptions,
    RdpLoginHostRoute, RdsCapabilityReport, RuntimePlan, SeatProcessLaunchRequest,
    apply_hidhide_session_blacklist, build_aster_readiness_report, build_aster_session_plan,
    build_current_native_workplace_plan, build_display_topology_change_plan,
    build_hidhide_apply_plan, build_hidhide_session_apply_request, build_input_filter_plan,
    build_input_filter_setup_guide, build_input_routing_isolation_observation,
    build_interception_mapping_report, build_isolation_plan, build_rdp_login_plan,
    build_rdp_login_plan_for_route, build_runtime_plan, default_config_path,
    default_experiment_log_dir, default_experiment_log_path, diagnose_rds_capability,
    enumerate_local_windows_users, enumerate_windows_sessions, evaluate_project_readiness,
    launch_on_desktop, launch_rdp_client_on_seat_display, launch_seat_process,
    load_isolation_experiment_log, load_project_config, prepare_aster_two_seats,
    probe_hidhide_control_device, probe_interception_inventory, probe_rdp_target,
    query_display_topology, quick_setup_seat, rdp_login_display_bounds,
    ready_host_launch_candidates, refine_aster_readiness_with_display_topology, run_gpu_probe,
    save_isolation_experiment_log, save_project_config, spawn_raw_input_listener,
    summarize_input_routing_observation, validate_extended_display_topology,
};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("scan") => scan(),
        Some("listen-input") => listen_input(&args[2..]),
        Some("desktop-probe") => desktop_probe(&args[2..]),
        Some("gpu-probe") => gpu_probe(),
        Some("runtime-plan") => runtime_plan(&args[2..]),
        Some("isolation-plan") => isolation_plan(&args[2..]),
        Some("input-filter-plan") | Some("driver-plan") => input_filter_plan(&args[2..]),
        Some("input-filter-guide") => input_filter_guide(&args[2..]),
        Some("input-baseline-check") => input_baseline_check(&args[2..]),
        Some("hidhide-status") => hidhide_status(&args[2..]),
        Some("interception-inventory") => interception_inventory(&args[2..]),
        Some("interception-mapping") => interception_mapping(&args[2..]),
        Some("input-routing-observation") => input_routing_observation(&args[2..]),
        Some("input-filter-apply") => input_filter_apply(&args[2..]),
        Some("native-workplace-plan") => native_workplace_plan(&args[2..]),
        Some("two-seat-plan") | Some("session-plan") | Some("aster-plan") => aster_plan(&args[2..]),
        Some("two-seat-guide") | Some("aster-guide") => aster_guide(&args[2..]),
        Some("sessions") => sessions(&args[2..]),
        Some("users") => users(&args[2..]),
        Some("rds-diagnostics") => rds_diagnostics(&args[2..]),
        Some("rdp-login-plan") => rdp_login(&args[2..], false),
        Some("open-rdp-login") => rdp_login(&args[2..], true),
        Some("experiment-log") => experiment_log(&args[2..]),
        Some("validate-config") => validate_config(&args[2..]),
        Some("quick-setup") => quick_setup(&args[2..]),
        Some("two-seat-setup") | Some("aster-setup") => aster_setup(&args[2..]),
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
            "--dry-run" => {
                dry_run = true;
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
    if !dry_run {
        save_project_config(&config_path, &config)?;
    }

    println!("Config: {}", config_path.display());
    println!(
        "Mode: {}",
        if dry_run {
            "dry-run (not saved)"
        } else {
            "saved"
        }
    );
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
    print_quick_setup_cleanup(&result, "");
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

fn aster_setup(args: &[String]) -> anyhow::Result<()> {
    let mut config_path = default_config_path();
    let mut launch_command = Some("notepad.exe".to_string());
    let mut windows_users = Vec::new();
    let mut dry_run = false;
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--config" => {
                index += 1;
                config_path = PathBuf::from(require_arg(args, index, "--config")?);
            }
            "--user1" => {
                index += 1;
                ensure_windows_user_slot(&mut windows_users, 0);
                windows_users[0] = require_arg(args, index, "--user1")?;
            }
            "--user2" => {
                index += 1;
                ensure_windows_user_slot(&mut windows_users, 1);
                windows_users[1] = require_arg(args, index, "--user2")?;
            }
            "--launch" => {
                index += 1;
                launch_command = Some(require_arg(args, index, "--launch")?);
            }
            "--no-launch" => {
                launch_command = None;
            }
            "--dry-run" => {
                dry_run = true;
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            flag => bail!("unknown aster-setup option '{flag}'"),
        }
        index += 1;
    }

    let mut config = load_project_config(&config_path).unwrap_or_default();
    let snapshot = maperlur_core::scan_devices()?;
    let result = prepare_aster_two_seats(
        &mut config,
        &snapshot,
        launch_command.as_deref(),
        &windows_users,
    )?;
    if !dry_run {
        save_project_config(&config_path, &config)?;
    }

    println!("MaperLur native two-seat setup");
    println!("Config: {}", config_path.display());
    println!(
        "Mode: {}",
        if dry_run {
            "dry-run (not saved)"
        } else {
            "saved"
        }
    );
    println!(
        "Created seats: {}",
        format_optional_list(&result.created_seats)
    );
    println!(
        "Windows users set on seats: {}",
        format_optional_list(&result.windows_users_set)
    );
    println!(
        "Seats missing Windows user: {}",
        format_optional_list(&result.missing_windows_user_seats)
    );
    for quick in &result.quick_setup_results {
        println!("- {}", quick.seat_id);
        println!(
            "  keyboard: {}",
            quick.assigned_keyboard.as_deref().unwrap_or("<none>")
        );
        println!(
            "  mouse: {}",
            quick.assigned_mouse.as_deref().unwrap_or("<none>")
        );
        println!(
            "  display: {}",
            quick.assigned_display.as_deref().unwrap_or("<none>")
        );
        println!(
            "  audio: {}",
            quick.assigned_audio.as_deref().unwrap_or("<none>")
        );
        print_quick_setup_cleanup(quick, "  ");
        println!(
            "  launch command set: {}",
            if quick.launch_command_set {
                "yes"
            } else {
                "no"
            }
        );
    }
    print_post_aster_setup_readiness(&config, &snapshot);
    if dry_run {
        println!(
            "Next: rerun without --dry-run to save, then run `maperlur-agent two-seat-guide --config {}`.",
            config_path.display()
        );
    } else {
        println!(
            "Next: run `maperlur-agent two-seat-guide --config {}`.",
            config_path.display()
        );
    }

    Ok(())
}

fn print_post_aster_setup_readiness(
    config: &ProjectConfig,
    snapshot: &maperlur_core::DeviceSnapshot,
) {
    let plan = build_aster_session_plan(config, snapshot);
    let readiness = build_aster_readiness_report(&plan);
    println!("\nPost-setup native two-seat readiness:");
    println!(
        "- stages: {}/{}",
        readiness.completed_stage_count, readiness.total_stage_count
    );
    println!(
        "- session-host dry-run: {}",
        if readiness.ready_for_session_host_dry_run {
            "yes"
        } else {
            "no"
        }
    );
    println!(
        "- launcher experiment: {}",
        if readiness.ready_for_launcher_experiment {
            "yes"
        } else {
            "no"
        }
    );
    print_recommended_aster_action(&readiness.recommended_next_action);
    if !plan.blockers.is_empty() {
        println!("Remaining blockers:");
        for blocker in &plan.blockers {
            println!("- {blocker}");
        }
    }
}

fn print_quick_setup_cleanup(result: &maperlur_core::QuickSetupResult, indent: &str) {
    if !result.removed_missing_input_devices.is_empty() {
        println!(
            "{indent}Removed missing input devices: {}",
            format_optional_list(&result.removed_missing_input_devices)
        );
    }
    if let Some(display_id) = &result.cleared_missing_display {
        println!("{indent}Cleared missing display: {display_id}");
    }
    if let Some(audio_id) = &result.cleared_missing_audio {
        println!("{indent}Cleared missing audio: {audio_id}");
    }
}

fn ensure_windows_user_slot(users: &mut Vec<String>, index: usize) {
    while users.len() <= index {
        users.push(String::new());
    }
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

fn runtime_plan(args: &[String]) -> anyhow::Result<()> {
    let config_path = parse_config_only_args(args, "runtime-plan")?;
    let mut config = load_project_config(&config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let plan = build_runtime_plan(&config, &snapshot);
    print_runtime_plan(&plan);
    Ok(())
}

fn isolation_plan(args: &[String]) -> anyhow::Result<()> {
    let config_path = parse_config_only_args(args, "isolation-plan")?;
    let mut config = load_project_config(&config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let plan = build_isolation_plan(&config, &snapshot);
    print_isolation_plan(&plan);
    Ok(())
}

fn input_filter_plan(args: &[String]) -> anyhow::Result<()> {
    let options = InputFilterPlanOptions::parse(args)?;
    let config_path = options.config_path;
    let mut config = load_project_config(&config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let plan = build_input_filter_plan(&config, &snapshot);
    let document = plan.to_policy_document(&options.backend);

    if options.json || options.output_path.is_some() {
        let data = serde_json::to_string_pretty(&document)?;
        if let Some(output_path) = &options.output_path {
            std::fs::write(output_path, data)?;
            println!("Input filter policy written to {}", output_path.display());
        } else {
            println!("{data}");
        }
        return Ok(());
    }

    println!("Bottom-level input filter plan");
    println!("Config: {}", config_path.display());
    println!("Input-ready seats: {}", plan.input_ready_seat_count);
    println!(
        "Supported backend: {}",
        plan.backend
            .supported_backend_detected
            .as_deref()
            .unwrap_or("<none>")
    );
    println!(
        "MaperLur filter service: {}",
        plan.backend
            .maperlur_filter_service_state
            .as_deref()
            .unwrap_or("<not installed>")
    );
    println!(
        "HidHide service: {}",
        plan.backend
            .hidhide_service_state
            .as_deref()
            .unwrap_or("<not installed>")
    );
    println!(
        "Interception service: {}",
        plan.backend
            .interception_service_state
            .as_deref()
            .unwrap_or("<not installed>")
    );
    if let Some(error) = &plan.backend.probe_error {
        println!("Backend probe error: {error}");
    }
    println!(
        "Policy enforceable: {}",
        if plan.enforceable { "yes" } else { "no" }
    );

    if !plan.seat_policies.is_empty() {
        println!("\nSeat filter policies:");
        for policy in &plan.seat_policies {
            println!(
                "- {} ({}) ready={} keyboards={} mice={} hid={} allowed={}",
                policy.seat_name,
                policy.seat_id,
                if policy.ready_for_filtering {
                    "yes"
                } else {
                    "no"
                },
                policy.keyboard_count,
                policy.mouse_count,
                policy.hid_count,
                format_optional_list(&policy.allowed_device_ids)
            );
            if let Some(issue) = &policy.issue {
                println!("  issue: {issue}");
            }
        }
    }

    println!(
        "\nUnassigned input devices: {}",
        format_optional_list(&plan.unassigned_input_device_ids)
    );
    println!(
        "Conflicting input devices: {}",
        format_optional_list(&plan.conflicting_input_device_ids)
    );
    if !plan.blockers.is_empty() {
        println!("\nBlockers:");
        for blocker in &plan.blockers {
            println!("- {blocker}");
        }
    }
    if !plan.warnings.is_empty() {
        println!("\nWarnings:");
        for warning in &plan.warnings {
            println!("- {warning}");
        }
    }
    println!("\nNext steps:");
    for step in &plan.next_steps {
        println!("- {step}");
    }

    Ok(())
}

fn input_filter_guide(args: &[String]) -> anyhow::Result<()> {
    let options = InputFilterPlanOptions::parse(args)?;
    let config_path = options.config_path;
    let mut config = load_project_config(&config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let guide = build_input_filter_setup_guide(&config, &snapshot, "maperlur-service.exe");

    if options.json || options.output_path.is_some() {
        let data = serde_json::to_string_pretty(&guide)?;
        if let Some(output_path) = &options.output_path {
            std::fs::write(output_path, data)?;
            println!(
                "Input filter setup guide written to {}",
                output_path.display()
            );
        } else {
            println!("{data}");
        }
        return Ok(());
    }

    println!("Bottom-level input isolation setup guide");
    println!("Config: {}", config_path.display());
    println!(
        "Ready to execute short isolation window: {}",
        if guide.ready_to_execute { "yes" } else { "no" }
    );
    println!("Input-ready seats: {}", guide.ready_seat_count);
    println!("Backend: {}", guide.backend.as_deref().unwrap_or("<none>"));
    println!("Translated devices: {}", guide.translated_device_count);
    println!(
        "Skipped devices: {}",
        format_optional_list(&guide.skipped_device_ids)
    );
    if guide.hidhide_install_hint.needed {
        println!("\nHidHide install hint:");
        println!("Service: {}", guide.hidhide_install_hint.service_name);
        println!(
            "Winget: {}",
            guide.hidhide_install_hint.winget_install_command
        );
        println!(
            "Official releases: {}",
            guide.hidhide_install_hint.official_releases_url
        );
        println!("Docs: {}", guide.hidhide_install_hint.developer_docs_url);
        for note in &guide.hidhide_install_hint.notes {
            println!("- {note}");
        }
    }

    println!("\nSetup stages:");
    for stage in &guide.stages {
        println!(
            "- {} {}",
            if stage.ready { "[ready]" } else { "[blocked]" },
            stage.summary
        );
        println!("  {}", stage.detail);
        if let Some(action) = &stage.action {
            println!("  action: {action}");
        }
    }

    if !guide.blockers.is_empty() {
        println!("\nBlockers:");
        for blocker in &guide.blockers {
            println!("- {blocker}");
        }
    }
    if !guide.warnings.is_empty() {
        println!("\nWarnings:");
        for warning in &guide.warnings {
            println!("- {warning}");
        }
    }
    print_recommended_input_action(&guide.recommended_next_action);
    if !guide.next_actions.is_empty() {
        println!("\nNext actions:");
        for action in &guide.next_actions {
            println!("- {action}");
        }
    }

    Ok(())
}

fn input_baseline_check(args: &[String]) -> anyhow::Result<()> {
    let options = InputBaselineCheckOptions::parse(args)?;
    let mut config = load_project_config(&options.config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let guide = build_input_filter_setup_guide(&config, &snapshot, "maperlur-service.exe");
    let observation = match &options.observation_path {
        Some(path) => {
            let data = std::fs::read_to_string(path)?;
            Some(serde_json::from_str::<InputRoutingObservationReport>(
                &data,
            )?)
        }
        None => None,
    };

    if options.json {
        let observation_summary = observation
            .as_ref()
            .map(summarize_input_routing_observation);
        let isolation_observation = observation.as_ref().map(|report| {
            build_input_routing_isolation_observation(
                report,
                options
                    .observation_path
                    .as_ref()
                    .and_then(|path| path.file_name())
                    .and_then(|name| name.to_str())
                    .unwrap_or("input-routing-observation.json"),
            )
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema_version": 1,
                "config_path": options.config_path,
                "observation_path": options.observation_path,
                "guide": guide,
                "observation_summary": observation_summary,
                "isolation_observation": isolation_observation,
            }))?
        );
        return Ok(());
    }

    print_input_baseline_check(&options, &guide, observation.as_ref());
    Ok(())
}

fn hidhide_status(args: &[String]) -> anyhow::Result<()> {
    let options = HidHideStatusOptions::parse(args)?;
    let mut config = load_project_config(&options.config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let plan = build_input_filter_plan(&config, &snapshot);
    let guide = build_input_filter_setup_guide(&config, &snapshot, "maperlur-service.exe");
    let control_probe = probe_hidhide_control_device();

    if options.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema_version": 1,
                "config_path": options.config_path,
                "control_device": HIDHIDE_CONTROL_DEVICE,
                "control_device_probe": control_probe,
                "supported_backend_detected": plan.backend.supported_backend_detected,
                "hidhide_service_state": plan.backend.hidhide_service_state,
                "probe_error": plan.backend.probe_error,
                "install_hint": guide.hidhide_install_hint,
                "ready_to_execute": guide.ready_to_execute,
                "ready_seat_count": guide.ready_seat_count,
                "blockers": guide.blockers,
                "warnings": guide.warnings,
                "next_actions": guide.next_actions,
            }))?
        );
        return Ok(());
    }

    println!("HidHide status");
    println!("Config: {}", options.config_path.display());
    println!("Control device: {HIDHIDE_CONTROL_DEVICE}");
    println!(
        "Control device openable: {}",
        if control_probe.openable { "yes" } else { "no" }
    );
    if let Some(error) = &control_probe.error {
        println!("Control device error: {error}");
    }
    println!(
        "Supported backend detected: {}",
        plan.backend
            .supported_backend_detected
            .as_deref()
            .unwrap_or("<none>")
    );
    println!(
        "HidHide service: {}",
        plan.backend
            .hidhide_service_state
            .as_deref()
            .unwrap_or("<not installed>")
    );
    if let Some(error) = &plan.backend.probe_error {
        println!("Probe error: {error}");
    }
    println!(
        "Install needed: {}",
        if guide.hidhide_install_hint.needed {
            "yes"
        } else {
            "no"
        }
    );
    println!(
        "Ready for short isolation: {}",
        if guide.ready_to_execute { "yes" } else { "no" }
    );
    println!("Input-ready seats: {}", guide.ready_seat_count);

    if guide.hidhide_install_hint.needed {
        println!("\nInstall:");
        println!("{}", guide.hidhide_install_hint.winget_install_command);
        println!(
            "Releases: {}",
            guide.hidhide_install_hint.official_releases_url
        );
        println!("Docs: {}", guide.hidhide_install_hint.developer_docs_url);
        for note in &guide.hidhide_install_hint.notes {
            println!("- {note}");
        }
    }
    if !guide.blockers.is_empty() {
        println!("\nBlockers:");
        for blocker in &guide.blockers {
            println!("- {blocker}");
        }
    }
    if !guide.next_actions.is_empty() {
        println!("\nNext actions:");
        for action in &guide.next_actions {
            println!("- {action}");
        }
    }
    print_recommended_input_action(&guide.recommended_next_action);
    println!(
        "\nHidHide does not provide keyboard/mouse seat isolation. Use this status only for controller/HID research; evaluate Interception or a signed MaperLur KMDF filter for keyboard/mouse work."
    );
    Ok(())
}

fn print_input_baseline_check(
    options: &InputBaselineCheckOptions,
    guide: &maperlur_core::InputFilterSetupGuide,
    observation: Option<&InputRoutingObservationReport>,
) {
    println!("Input isolation baseline check");
    println!("Config: {}", options.config_path.display());
    println!(
        "Ready to execute short isolation window: {}",
        if guide.ready_to_execute { "yes" } else { "no" }
    );
    println!("Input-ready seats: {}", guide.ready_seat_count);
    println!("Backend: {}", guide.backend.as_deref().unwrap_or("<none>"));
    println!("Translated devices: {}", guide.translated_device_count);
    println!(
        "Skipped devices: {}",
        format_optional_list(&guide.skipped_device_ids)
    );

    println!("\nSetup stages:");
    for stage in &guide.stages {
        println!(
            "- {} {}",
            if stage.ready { "[ready]" } else { "[blocked]" },
            stage.summary
        );
        println!("  {}", stage.detail);
        if let Some(action) = &stage.action {
            println!("  action: {action}");
        }
    }
    if !guide.blockers.is_empty() {
        println!("\nPreflight blockers:");
        for blocker in &guide.blockers {
            println!("- {blocker}");
        }
    }
    if !guide.warnings.is_empty() {
        println!("\nPreflight warnings:");
        for warning in &guide.warnings {
            println!("- {warning}");
        }
    }
    if !guide.next_actions.is_empty() {
        println!("\nPreflight next actions:");
        for action in &guide.next_actions {
            println!("- {action}");
        }
    }
    print_recommended_input_action(&guide.recommended_next_action);

    let Some(observation) = observation else {
        println!("\nObservation JSON: <none>");
        println!(
            "Next: run `maperlur-service input-filter-broker --dry-run --observe-ms 5000 --observation-output .\\input-routing-observation.json`, then rerun this command with `--observation .\\input-routing-observation.json`."
        );
        return;
    };

    let summary = summarize_input_routing_observation(observation);
    let isolation_observation = build_input_routing_isolation_observation(
        observation,
        options
            .observation_path
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or("input-routing-observation.json"),
    );

    println!("\nObservation evaluation:");
    println!(
        "Observation JSON: {}",
        options
            .observation_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "<unknown>".to_string())
    );
    println!("Total events: {}", summary.total_events);
    println!("Assigned events: {}", summary.assigned_events);
    println!("Unassigned events: {}", summary.unassigned_events);
    println!("Seats with events: {}", summary.seats_with_events);
    println!(
        "Active seats: {}",
        format_optional_list(&summary.active_seat_ids)
    );
    println!(
        "Experiment outcome: {}",
        isolation_observation.outcome.label()
    );
    if !summary.blockers.is_empty() {
        println!("\nObservation blockers:");
        for blocker in &summary.blockers {
            println!("- {blocker}");
        }
    }
    if !summary.warnings.is_empty() {
        println!("\nObservation warnings:");
        for warning in &summary.warnings {
            println!("- {warning}");
        }
    }
    if !summary.next_actions.is_empty() {
        println!("\nObservation next actions:");
        for action in &summary.next_actions {
            println!("- {action}");
        }
    }
}

fn input_routing_observation(args: &[String]) -> anyhow::Result<()> {
    let options = InputRoutingObservationOptions::parse(args)?;
    let data = std::fs::read_to_string(&options.path)?;
    let report: InputRoutingObservationReport = serde_json::from_str(&data)?;
    let summary = summarize_input_routing_observation(&report);

    if options.json {
        println!("{}", serde_json::to_string_pretty(&summary)?);
        return Ok(());
    }

    println!("Input routing observation");
    println!("Path: {}", options.path.display());
    println!("Total events: {}", summary.total_events);
    println!("Assigned events: {}", summary.assigned_events);
    println!("Unassigned events: {}", summary.unassigned_events);
    println!("Enabled seats: {}", summary.enabled_seat_count);
    println!(
        "Seats with assigned inputs: {}",
        summary.seats_with_assigned_inputs
    );
    println!("Seats with events: {}", summary.seats_with_events);
    println!(
        "Active seats: {}",
        format_optional_list(&summary.active_seat_ids)
    );

    if !report.seats.is_empty() {
        println!("\nSeat observations:");
        for seat in &report.seats {
            println!(
                "- {} ({}) enabled={} inputs={} keyboard={} mouse={} total={}",
                seat.seat_name,
                seat.seat_id,
                seat.enabled,
                seat.assigned_input_device_count,
                seat.keyboard_events,
                seat.mouse_events,
                seat.total_events
            );
        }
    }

    if !summary.blockers.is_empty() {
        println!("\nBlockers:");
        for blocker in &summary.blockers {
            println!("- {blocker}");
        }
    }
    if !summary.warnings.is_empty() {
        println!("\nWarnings:");
        for warning in &summary.warnings {
            println!("- {warning}");
        }
    }
    if !summary.next_actions.is_empty() {
        println!("\nNext actions:");
        for action in &summary.next_actions {
            println!("- {action}");
        }
    }

    Ok(())
}

fn input_filter_apply(args: &[String]) -> anyhow::Result<()> {
    let options = InputFilterApplyOptions::parse(args)?;
    if options.backend != "hidhide" {
        bail!(
            "input-filter-apply currently supports only '--backend hidhide'; got '{}'",
            options.backend
        );
    }

    let mut config = load_project_config(&options.config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let plan = build_input_filter_plan(&config, &snapshot);
    let document = plan.to_policy_document(&options.backend);
    let apply_plan = build_hidhide_apply_plan(&document, options.owner_process.clone());

    if options.json {
        if options.apply {
            let request = build_hidhide_session_apply_request(&apply_plan)?;
            let result = apply_hidhide_session_blacklist(&request)?;
            println!("{}", serde_json::to_string_pretty(&result)?);
        } else {
            println!("{}", serde_json::to_string_pretty(&apply_plan)?);
        }
        return Ok(());
    }

    println!(
        "Input filter apply {}",
        if options.apply { "execute" } else { "dry-run" }
    );
    println!("Config: {}", options.config_path.display());
    println!("Backend: {}", apply_plan.backend);
    println!("Owner process: {}", apply_plan.owner_process);
    println!(
        "Control device: {}",
        apply_plan.control_device.as_deref().unwrap_or("<none>")
    );
    println!(
        "Can apply now: {}",
        if apply_plan.can_apply { "yes" } else { "no" }
    );
    println!("Translated devices: {}", apply_plan.translated_device_count);
    println!(
        "Skipped devices: {}",
        format_optional_list(&apply_plan.skipped_device_ids)
    );

    if !apply_plan.blockers.is_empty() {
        println!("\nBlockers:");
        for blocker in &apply_plan.blockers {
            println!("- {blocker}");
        }
    }
    if !apply_plan.warnings.is_empty() {
        println!("\nWarnings:");
        for warning in &apply_plan.warnings {
            println!("- {warning}");
        }
    }

    println!(
        "\n{} operations:",
        if options.apply { "Planned" } else { "Dry-run" }
    );
    for operation in &apply_plan.operations {
        println!(
            "- {:?}: {}",
            operation.kind,
            operation
                .source_device_id
                .as_deref()
                .map(|source| format!("{} <= {}", operation.target, source))
                .unwrap_or_else(|| operation.target.clone())
        );
        println!("  {}", operation.detail);
    }
    println!("\nNext steps:");
    for step in &apply_plan.next_steps {
        println!("- {step}");
    }

    if options.apply {
        println!("\nApplying HidHide session blacklist...");
        let request = build_hidhide_session_apply_request(&apply_plan)?;
        let result = apply_hidhide_session_blacklist(&request)?;
        println!(
            "Applied {} HidHide session blacklist entr{} through {}.",
            result.applied_device_count,
            if result.applied_device_count == 1 {
                "y"
            } else {
                "ies"
            },
            result.control_device
        );
        hold_hidhide_session_if_requested(&options);
    } else {
        println!(
            "\nDry run only. Pass --apply to execute the HidHide session blacklist IOCTL path."
        );
    }

    Ok(())
}

fn hold_hidhide_session_if_requested(options: &InputFilterApplyOptions) {
    if options.hold {
        println!(
            "Holding HidHide session blacklist entries until this process is stopped. Press Ctrl+C to release them."
        );
        loop {
            thread::sleep(Duration::from_secs(3600));
        }
    }

    if let Some(hold_ms) = options.hold_ms {
        println!("Holding HidHide session blacklist entries for {hold_ms} ms.");
        thread::sleep(Duration::from_millis(hold_ms));
        println!("Hold elapsed; exiting will release HidHide session blacklist entries.");
        return;
    }

    println!(
        "Warning: no --hold or --hold-ms was provided. HidHide session blacklist entries are owned by this process and will be released as soon as it exits."
    );
}

#[derive(Debug, Clone)]
struct InputFilterPlanOptions {
    config_path: PathBuf,
    backend: String,
    json: bool,
    output_path: Option<PathBuf>,
}

impl InputFilterPlanOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut config_path = default_config_path();
        let mut backend = "auto".to_string();
        let mut json = false;
        let mut output_path = None;
        let mut index = 0;

        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--backend" => {
                    index += 1;
                    backend = require_arg(args, index, "--backend")?;
                }
                "--json" => {
                    json = true;
                }
                "--output" => {
                    index += 1;
                    output_path = Some(PathBuf::from(require_arg(args, index, "--output")?));
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown input-filter-plan option '{flag}'"),
            }
            index += 1;
        }

        Ok(Self {
            config_path,
            backend,
            json,
            output_path,
        })
    }
}

#[derive(Debug, Clone)]
struct InputBaselineCheckOptions {
    config_path: PathBuf,
    observation_path: Option<PathBuf>,
    json: bool,
}

impl InputBaselineCheckOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut config_path = default_config_path();
        let mut observation_path = None;
        let mut json = false;
        let mut index = 0;

        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--observation" => {
                    index += 1;
                    observation_path =
                        Some(PathBuf::from(require_arg(args, index, "--observation")?));
                }
                "--json" => {
                    json = true;
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown input-baseline-check option '{flag}'"),
            }
            index += 1;
        }

        Ok(Self {
            config_path,
            observation_path,
            json,
        })
    }
}

#[derive(Debug, Clone)]
struct HidHideStatusOptions {
    config_path: PathBuf,
    json: bool,
}

impl HidHideStatusOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut config_path = default_config_path();
        let mut json = false;
        let mut index = 0;

        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--json" => {
                    json = true;
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown hidhide-status option '{flag}'"),
            }
            index += 1;
        }

        Ok(Self { config_path, json })
    }
}

#[derive(Debug, Clone)]
struct AsterPlanOptions {
    config_path: PathBuf,
    json: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NativeWorkplacePlanOptions {
    config_path: PathBuf,
    json: bool,
    output_path: Option<PathBuf>,
}

impl NativeWorkplacePlanOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut config_path = default_config_path();
        let mut json = false;
        let mut output_path = None;
        let mut index = 0;

        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--json" => json = true,
                "--output" => {
                    index += 1;
                    output_path = Some(PathBuf::from(require_arg(args, index, "--output")?));
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown native-workplace-plan option '{flag}'"),
            }
            index += 1;
        }
        if json && output_path.is_some() {
            bail!("--json and --output cannot be used together");
        }
        Ok(Self {
            config_path,
            json,
            output_path,
        })
    }
}

impl AsterPlanOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut config_path = default_config_path();
        let mut json = false;
        let mut index = 0;

        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--json" => {
                    json = true;
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown aster-plan option '{flag}'"),
            }
            index += 1;
        }

        Ok(Self { config_path, json })
    }
}

#[derive(Debug, Clone)]
struct InputRoutingObservationOptions {
    path: PathBuf,
    json: bool,
}

impl InputRoutingObservationOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut path = None;
        let mut json = false;
        let mut index = 0;

        while index < args.len() {
            match args[index].as_str() {
                "--path" => {
                    index += 1;
                    path = Some(PathBuf::from(require_arg(args, index, "--path")?));
                }
                "--json" => {
                    json = true;
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown input-routing-observation option '{flag}'"),
            }
            index += 1;
        }

        Ok(Self {
            path: path.ok_or_else(|| anyhow::anyhow!("input-routing-observation needs --path"))?,
            json,
        })
    }
}

#[derive(Debug, Clone)]
struct InputFilterApplyOptions {
    config_path: PathBuf,
    backend: String,
    owner_process: String,
    json: bool,
    apply: bool,
    hold: bool,
    hold_ms: Option<u64>,
}

impl InputFilterApplyOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut config_path = default_config_path();
        let mut backend = "hidhide".to_string();
        let mut owner_process = "maperlur-service.exe".to_string();
        let mut json = false;
        let mut apply = false;
        let mut hold = false;
        let mut hold_ms = None;
        let mut index = 0;

        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--backend" => {
                    index += 1;
                    backend = require_arg(args, index, "--backend")?.to_ascii_lowercase();
                }
                "--owner-process" => {
                    index += 1;
                    owner_process = require_arg(args, index, "--owner-process")?;
                }
                "--dry-run" => {}
                "--apply" => {
                    apply = true;
                }
                "--hold" => {
                    hold = true;
                }
                "--hold-ms" => {
                    index += 1;
                    hold_ms = Some(require_arg(args, index, "--hold-ms")?.parse()?);
                }
                "--json" => {
                    json = true;
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown input-filter-apply option '{flag}'"),
            }
            index += 1;
        }

        if hold && hold_ms.is_some() {
            bail!("use only one of --hold or --hold-ms");
        }
        if (hold || hold_ms.is_some()) && !apply {
            bail!("--hold and --hold-ms require --apply");
        }
        if json && (hold || hold_ms.is_some()) {
            bail!("--json cannot be combined with --hold or --hold-ms");
        }

        Ok(Self {
            config_path,
            backend,
            owner_process,
            json,
            apply,
            hold,
            hold_ms,
        })
    }
}

fn native_workplace_plan(args: &[String]) -> anyhow::Result<()> {
    let options = NativeWorkplacePlanOptions::parse(args)?;
    let mut config = load_project_config(&options.config_path).unwrap_or_default();
    config.ensure_non_empty();
    let plan = build_current_native_workplace_plan(&config);

    if options.json || options.output_path.is_some() {
        let data = serde_json::to_string_pretty(&plan)?;
        if let Some(path) = &options.output_path {
            std::fs::write(path, data)?;
        } else {
            println!("{data}");
        }
        return Ok(());
    }

    println!("MaperLur native local workplace plan");
    println!("Config: {}", options.config_path.display());
    println!("Route: {}", plan.route);
    println!("Open-source-only: yes");
    println!("Paid/proprietary runtime backend: no");
    println!("Windows Home RDP Host required: no");
    println!(
        "Configured seats/users: {}/{}; logged-on/interactive sessions: {}/{}",
        plan.configured_enabled_seat_count,
        plan.configured_distinct_user_count,
        plan.logged_on_user_session_count,
        plan.interactive_user_session_count
    );
    if let Some(topology) = &plan.display_topology {
        println!(
            "CCD: active targets={}, unique rectangles={}, Parsec available={}, non-overlapping={}",
            topology.active_target_count,
            topology.active_source_rect_count,
            topology.parsec_target_available,
            topology.has_two_non_overlapping_source_rects
        );
    } else if let Some(error) = &plan.display_topology_probe_error {
        println!("CCD probe: blocked ({error})");
    }
    println!(
        "Driver toolchain: SDK={}, kernel headers={}, kernel libs={}, KMDF={}, Inf2Cat={}, SignTool={}, MSBuild={}, scaffold={}, project WDK restored={}, WDK NuGet cached={}, build-ready={}",
        plan.driver_toolchain
            .sdk_version
            .as_deref()
            .unwrap_or("<none>"),
        plan.driver_toolchain.wdk_kernel_headers_present,
        plan.driver_toolchain.wdk_kernel_libraries_present,
        plan.driver_toolchain.kmdf_headers_present,
        plan.driver_toolchain.inf2cat_present,
        plan.driver_toolchain.signtool_present,
        plan.driver_toolchain.msbuild_present,
        plan.driver_toolchain.driver_scaffold_present,
        plan.driver_toolchain.project_wdk_nuget_restored,
        plan.driver_toolchain.official_wdk_nuget_cached,
        plan.driver_toolchain.ready_for_driver_build,
    );
    println!(
        "Readiness: {}/{} stages implemented; native experiment ready={}",
        plan.completed_stage_count,
        plan.stages.len(),
        plan.ready_for_native_workplace_experiment
    );
    println!("\nStages:");
    for stage in &plan.stages {
        let status = match stage.status {
            NativeWorkplaceStageStatus::Implemented => "implemented",
            NativeWorkplaceStageStatus::Prototype => "prototype",
            NativeWorkplaceStageStatus::Missing => "missing",
            NativeWorkplaceStageStatus::Blocked => "blocked",
        };
        println!("- {:?}: {status} — {}", stage.id, stage.summary);
        for blocker in &stage.blockers {
            println!("  blocker: {blocker}");
        }
    }
    println!("\nNext: {}", plan.recommended_next_action);
    Ok(())
}

fn aster_plan(args: &[String]) -> anyhow::Result<()> {
    let options = AsterPlanOptions::parse(args)?;
    let mut config = load_project_config(&options.config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let plan = build_aster_session_plan(&config, &snapshot);
    let (display_topology_change_plan, display_topology_probe_error) =
        match current_display_topology_change_plan() {
            Ok(plan) => (Some(plan), None),
            Err(error) => (None, Some(error.to_string())),
        };
    let mut readiness = build_aster_readiness_report(&plan);
    if let Some(topology_plan) = &display_topology_change_plan {
        refine_aster_readiness_with_display_topology(&mut readiness, topology_plan);
    }

    if options.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema_version": 1,
                "config_path": options.config_path,
                "plan": plan,
                "readiness": readiness,
                "display_topology_change_plan": display_topology_change_plan,
                "display_topology_probe_error": display_topology_probe_error,
            }))?
        );
        return Ok(());
    }

    println!("MaperLur native two-seat session plan");
    println!("Config: {}", options.config_path.display());
    println!(
        "Readiness: {}/{} stages ready",
        readiness.completed_stage_count, readiness.total_stage_count
    );
    println!(
        "Ready for session-host dry-run: {}",
        if readiness.ready_for_session_host_dry_run {
            "yes"
        } else {
            "no"
        }
    );
    println!(
        "Ready for launcher experiment: {}",
        if readiness.ready_for_launcher_experiment {
            "yes"
        } else {
            "no"
        }
    );
    print_recommended_aster_action(&readiness.recommended_next_action);
    if let Some(topology_plan) = &display_topology_change_plan {
        println!(
            "CCD targets: active={}, available={}, non-overlapping rectangles={}, Parsec available={}, temporary extend ready={}",
            topology_plan.snapshot.active_target_count,
            topology_plan.snapshot.available_target_count,
            topology_plan.snapshot.has_two_non_overlapping_source_rects,
            topology_plan.snapshot.parsec_target_available,
            topology_plan.ready_for_temporary_extend
        );
    } else if let Some(error) = &display_topology_probe_error {
        println!("CCD topology probe warning: {error}");
    }
    println!("Displays: {}", plan.display_count);
    if let Some(topology) = &plan.display_topology {
        println!(
            "Usable display rectangles: {}",
            topology.usable_display_count
        );
        println!(
            "Displays without bounds: {}",
            format_optional_list(&topology.displays_without_bounds)
        );
        println!(
            "Displays with invalid bounds: {}",
            format_optional_list(&topology.displays_with_invalid_bounds)
        );
    }
    println!("Ready seats: {}", plan.ready_seat_count);
    println!(
        "Configured Windows users: {}",
        format_optional_list(&plan.configured_windows_users)
    );
    println!(
        "Logged-on users: {}",
        format_optional_list(&plan.logged_on_users)
    );
    println!(
        "Active/connected users: {}",
        format_optional_list(&plan.interactive_users)
    );
    println!(
        "Configured users with sessions: {}",
        format_optional_list(&plan.configured_users_with_sessions)
    );
    println!(
        "Configured users missing sessions: {}",
        format_optional_list(&plan.configured_users_missing_sessions)
    );
    if let Some(access) = &plan.user_login_access
        && (!access.users.is_empty() || access.group_probe_error.is_some())
    {
        println!("Configured user access:");
        if let Some(error) = &access.group_probe_error {
            println!("  group probe error: {error}");
        }
        for user in &access.users {
            println!(
                "- {} local_enabled={} admin={} remote_desktop_user={} can_rdp_logon={}",
                user.configured_user,
                format_optional_bool(user.local_user_enabled),
                format_optional_bool(user.administrator),
                format_optional_bool(user.remote_desktop_user),
                format_optional_bool(user.can_remote_desktop_logon)
            );
            if let Some(issue) = &user.issue {
                println!("  issue: {issue}");
            }
        }
    }
    println!("Session probe: {}", plan.session_probe_source);
    println!(
        "Current user: {}",
        plan.current_user.as_deref().unwrap_or("<unknown>")
    );
    if let Some(report) = &plan.rds_capability {
        println!(
            "RDS preflight: {} (TermService={}, RDP allowed={}, port={}, listener={}, firewall={})",
            if report.can_attempt_session_launch() {
                "ok"
            } else {
                "blocked"
            },
            report.term_service_state.as_deref().unwrap_or("<unknown>"),
            match report.remote_desktop_connections_allowed {
                Some(true) => "yes",
                Some(false) => "no",
                None => "<unknown>",
            },
            report
                .rdp_tcp_port
                .map(|port| port.to_string())
                .as_deref()
                .unwrap_or("<unknown>"),
            match report.rdp_tcp_listener_active {
                Some(true) => "yes",
                Some(false) => "no",
                None => "<unknown>",
            },
            match report.firewall_allows_rdp_tcp {
                Some(true) => "yes",
                Some(false) => "no",
                None => "<unknown>",
            },
        );
    }
    println!(
        "Experiment-ready: {}",
        if plan.can_experiment() { "yes" } else { "no" }
    );

    if !plan.blockers.is_empty() {
        println!("\nBlockers:");
        for blocker in &plan.blockers {
            println!("- {blocker}");
        }
    }
    if !plan.warnings.is_empty() {
        println!("\nWarnings:");
        for warning in &plan.warnings {
            println!("- {warning}");
        }
    }

    println!("\nNext steps:");
    for step in &plan.next_steps {
        println!("- {step}");
    }

    if !plan.windows_sessions.is_empty() {
        println!("\nWindows sessions:");
        for session in &plan.windows_sessions {
            println!(
                "- id={} state={} station={} user={}",
                session.session_id,
                session.state.label(),
                session.station_name.as_deref().unwrap_or("<none>"),
                session.qualified_user().as_deref().unwrap_or("<none>")
            );
        }
    }

    if !plan.seat_session_bindings.is_empty() {
        println!("\nSeat session bindings:");
        for binding in &plan.seat_session_bindings {
            println!(
                "- {} ({}) user={} session={} state={} station={} process-launch-ready={} interactive-workplace-ready={}",
                binding.seat_name,
                binding.seat_id,
                binding
                    .configured_windows_user
                    .as_deref()
                    .unwrap_or("<none>"),
                binding
                    .session_id
                    .map(|id| id.to_string())
                    .as_deref()
                    .unwrap_or("<none>"),
                binding.session_state.as_deref().unwrap_or("<none>"),
                binding.station_name.as_deref().unwrap_or("<none>"),
                if binding.ready_for_process_launch {
                    "yes"
                } else {
                    "no"
                },
                if binding.ready_for_interactive_workplace {
                    "yes"
                } else {
                    "no"
                }
            );
            if let Some(issue) = &binding.issue {
                println!("  issue: {issue}");
            }
        }
    }

    if let Some(topology) = &plan.display_topology
        && !topology.seat_display_bindings.is_empty()
    {
        println!("\nSeat display bindings:");
        for binding in &topology.seat_display_bindings {
            println!(
                "- {} ({}) display={} bounds={} ready={}",
                binding.seat_name,
                binding.seat_id,
                binding.display_id.as_deref().unwrap_or("<none>"),
                binding
                    .display_bounds
                    .map(display_bounds_arg)
                    .as_deref()
                    .unwrap_or("<none>"),
                if binding.ready_for_aster_display {
                    "yes"
                } else {
                    "no"
                }
            );
            if let Some(issue) = &binding.issue {
                println!("  issue: {issue}");
            }
        }
    }

    if let Some(raw) = plan.raw_query_user.as_deref() {
        println!("\nquery user:");
        print!("{raw}");
    }

    Ok(())
}

fn current_display_topology_change_plan() -> anyhow::Result<DisplayTopologyChangePlan> {
    let snapshot = query_display_topology()?;
    Ok(build_display_topology_change_plan(
        snapshot,
        validate_extended_display_topology(),
    ))
}

fn aster_guide(args: &[String]) -> anyhow::Result<()> {
    let config_path = parse_config_only_args(args, "aster-guide")?;
    let mut config = load_project_config(&config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let plan = build_aster_session_plan(&config, &snapshot);

    println!("MaperLur 原生双座席体验向导");
    println!("配置文件: {}", config_path.display());
    println!("当前状态:");
    println!("- 显示器: {} / 需要至少 2", plan.display_count);
    if let Some(topology) = &plan.display_topology {
        println!(
            "- 可用显示矩形: {} / 需要至少 2",
            topology.usable_display_count
        );
    }
    println!("- Ready 座位: {} / 需要至少 2", plan.ready_seat_count);
    println!(
        "- 已配置 Windows 用户: {}",
        format_optional_list(&plan.configured_windows_users)
    );
    println!(
        "- 已登录用户会话: {}",
        format_optional_list(&plan.logged_on_users)
    );
    println!(
        "- 可交互用户会话: {}",
        format_optional_list(&plan.interactive_users)
    );
    println!(
        "- 体验就绪: {}",
        if plan.can_experiment() { "是" } else { "否" }
    );
    if let Some(access) = &plan.user_login_access
        && (!access.users.is_empty() || access.group_probe_error.is_some())
    {
        println!("- 已配置用户权限:");
        if let Some(error) = &access.group_probe_error {
            println!("  - 组成员查询失败: {error}");
        }
        for user in &access.users {
            println!(
                "  - {}: 本机启用={} 管理员={} 远程桌面用户={} 可 RDP 登录={}",
                user.configured_user,
                format_optional_bool_zh(user.local_user_enabled),
                format_optional_bool_zh(user.administrator),
                format_optional_bool_zh(user.remote_desktop_user),
                format_optional_bool_zh(user.can_remote_desktop_logon)
            );
            if let Some(issue) = &user.issue {
                println!(
                    "    {}",
                    aster_warning_zh(&format!("Windows user access warning: {issue}"))
                );
            }
        }
    }
    if let Some(report) = &plan.rds_capability {
        println!(
            "- RDS/会话预检: {}，TermService={}，远程桌面={}，端口={}，监听={}，防火墙={}",
            if report.can_attempt_session_launch() {
                "可继续"
            } else {
                "有阻塞"
            },
            report.term_service_state.as_deref().unwrap_or("<unknown>"),
            match report.remote_desktop_connections_allowed {
                Some(true) => "允许",
                Some(false) => "禁用",
                None => "<unknown>",
            },
            report
                .rdp_tcp_port
                .map(|port| port.to_string())
                .as_deref()
                .unwrap_or("<unknown>"),
            match report.rdp_tcp_listener_active {
                Some(true) => "是",
                Some(false) => "否",
                None => "<unknown>",
            },
            match report.firewall_allows_rdp_tcp {
                Some(true) => "允许",
                Some(false) => "未放行",
                None => "<unknown>",
            },
        );
    }

    if !plan.blockers.is_empty() {
        println!("\n当前阻塞项:");
        for blocker in &plan.blockers {
            println!("- {}", aster_blocker_zh(blocker));
        }
    }
    if !plan.warnings.is_empty() {
        println!("\n当前警告:");
        for warning in &plan.warnings {
            println!("- {}", aster_warning_zh(warning));
        }
    }

    println!("\n建议操作顺序:");
    println!("1. 接入第二块显示器，并在 Windows 显示设置里扩展桌面。");
    println!("2. 准备第二套键盘、鼠标、音频输出，并在 MaperLur GUI 中分配到 Seat 2。");
    println!("3. 给两个座位分别填写不同的 Windows 用户，例如 DESKTOP\\alice 和 DESKTOP\\bob。");
    println!(
        "4. 让第二个 Windows 用户产生真实登录会话；当前路线要求是系统策略允许的 RDS/multi-session 或 VM/远程会话路径。"
    );
    println!("5. 反复运行预检，直到没有阻塞项:");
    println!(
        "   cargo run -p maperlur-agent -- two-seat-plan --config \"{}\"",
        config_path.display()
    );
    println!("6. 先做服务侧 dry-run，确认每个座位都匹配到正确用户会话:");
    println!(
        "   cargo run -p maperlur-service -- launch-session-hosts --config \"{}\"",
        config_path.display()
    );
    println!("7. 用管理员 PowerShell 安装一次性 LocalSystem 启动器，先 dry-run:");
    println!(
        "   cargo run -p maperlur-service -- install-session-launcher --dry-run --config \"{}\"",
        config_path.display()
    );
    println!("8. 确认 dry-run 命令无误后安装并启动:");
    println!(
        "   cargo run -p maperlur-service -- install-session-launcher --config \"{}\"",
        config_path.display()
    );
    println!("   cargo run -p maperlur-service -- start-session-launcher");
    println!("9. 查看结果和错误:");
    println!("   cargo run -p maperlur-service -- events");
    println!("   cargo run -p maperlur-service -- query-session-launcher");
    println!("10. 实验结束后删除一次性服务:");
    println!("   cargo run -p maperlur-service -- delete-session-launcher");

    if !plan.seat_session_bindings.is_empty() {
        println!("\n座位到 Windows 会话绑定:");
        for binding in &plan.seat_session_bindings {
            println!(
                "- {}: user={} session={} process-launch-ready={} interactive-workplace-ready={}",
                binding.seat_name,
                binding
                    .configured_windows_user
                    .as_deref()
                    .unwrap_or("<未配置>"),
                binding
                    .session_id
                    .map(|id| id.to_string())
                    .as_deref()
                    .unwrap_or("<未匹配>"),
                if binding.ready_for_process_launch {
                    "是"
                } else {
                    "否"
                },
                if binding.ready_for_interactive_workplace {
                    "是"
                } else {
                    "否"
                }
            );
        }
    }

    Ok(())
}

fn aster_blocker_zh(blocker: &str) -> String {
    if blocker == "Aster-like mode needs at least two physical displays." {
        return "需要至少两块物理显示器。".to_string();
    }
    if blocker == "Aster-like mode needs at least two usable extended display rectangles." {
        return "需要至少两个可用于扩展桌面的显示器矩形。".to_string();
    }
    if let Some(reason) = blocker.strip_prefix("Display topology blocked: ") {
        return format!("显示拓扑阻塞：{reason}");
    }
    if blocker
        == "Configure at least two ready seats with keyboard, mouse, display, audio, and launch command."
    {
        return "需要至少两个 ready 座位，每个座位都要有键盘、鼠标、显示器、音频和启动命令。"
            .to_string();
    }
    if blocker == "Assign two distinct Windows users to the seats." {
        return "需要给两个座位分配不同的 Windows 用户。".to_string();
    }
    if blocker
        == "Log in a second Windows user/session before attempting real multi-user desktop isolation."
    {
        return "需要先让第二个 Windows 用户产生已登录会话。".to_string();
    }
    if blocker == "At least two logged-in Windows users must be active or connected sessions." {
        return "需要至少两个处于 active/connected 状态的 Windows 用户会话。".to_string();
    }
    if let Some(reason) = blocker.strip_prefix("RDS/session preflight blocked: ") {
        return format!("RDS/会话预检阻塞：{reason}");
    }
    if let Some(seats) = blocker
        .strip_prefix("Seats without an active/connected Windows session binding: ")
        .and_then(|value| value.strip_suffix('.'))
    {
        return format!("这些座位还没有匹配到 active/connected Windows 会话：{seats}。");
    }
    if let Some(users) = blocker
        .strip_prefix("Configured Windows users without a matching session: ")
        .and_then(|value| value.strip_suffix('.'))
    {
        return format!("这些已配置 Windows 用户还没有匹配到登录会话：{users}。");
    }
    blocker.to_string()
}

fn aster_warning_zh(warning: &str) -> String {
    if let Some(reason) = warning.strip_prefix("RDS/session warning: ") {
        return format!("RDS/会话预检警告：{reason}");
    }
    if let Some(reason) = warning.strip_prefix("Windows user access warning: ") {
        return format!("Windows 用户权限警告：{reason}");
    }
    warning.to_string()
}

fn format_optional_bool(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "yes",
        Some(false) => "no",
        None => "<unknown>",
    }
}

fn format_optional_bool_zh(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "是",
        Some(false) => "否",
        None => "<unknown>",
    }
}

#[derive(Debug, Clone)]
struct RdpLoginOptions {
    config_path: PathBuf,
    target: String,
    host_route: RdpLoginHostRoute,
    port: Option<u16>,
    windows_user: Option<String>,
    json: bool,
    output_path: Option<PathBuf>,
    rdp_file_path: Option<PathBuf>,
}

impl RdpLoginOptions {
    fn parse(args: &[String], open: bool) -> anyhow::Result<Self> {
        let mut options = Self {
            config_path: default_config_path(),
            target: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "localhost".to_string()),
            host_route: RdpLoginHostRoute::LocalDiagnosedHost,
            port: None,
            windows_user: None,
            json: false,
            output_path: None,
            rdp_file_path: None,
        };
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    options.config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--target" => {
                    index += 1;
                    options.target = require_arg(args, index, "--target")?;
                }
                "--route" => {
                    index += 1;
                    options.host_route =
                        parse_rdp_host_route(&require_arg(args, index, "--route")?)?;
                }
                "--port" => {
                    index += 1;
                    options.port = Some(require_arg(args, index, "--port")?.parse()?);
                }
                "--user" => {
                    index += 1;
                    options.windows_user = Some(require_arg(args, index, "--user")?);
                }
                "--json" => options.json = true,
                "--output" => {
                    index += 1;
                    options.output_path =
                        Some(PathBuf::from(require_arg(args, index, "--output")?));
                }
                "--rdp-file" => {
                    index += 1;
                    options.rdp_file_path =
                        Some(PathBuf::from(require_arg(args, index, "--rdp-file")?));
                }
                "--help" | "-h" => {
                    print_help();
                    return Ok(options);
                }
                flag => bail!("unknown RDP login option '{flag}'"),
            }
            index += 1;
        }
        if options.json && options.output_path.is_some() {
            bail!("--json and --output cannot be used together");
        }
        if open && (options.json || options.output_path.is_some()) {
            bail!("open-rdp-login does not accept --json or --output; use --rdp-file PATH");
        }
        if !open && options.rdp_file_path.is_some() {
            bail!("--rdp-file is only valid with open-rdp-login");
        }
        if options.host_route == RdpLoginHostRoute::LocalDiagnosedHost && options.port.is_some() {
            bail!("--port is only valid with a remote --route");
        }
        Ok(options)
    }
}

fn parse_rdp_host_route(value: &str) -> anyhow::Result<RdpLoginHostRoute> {
    match value.trim().to_ascii_lowercase().as_str() {
        "local" | "local-diagnosed-host" => Ok(RdpLoginHostRoute::LocalDiagnosedHost),
        "windows-server-rds" | "server" => Ok(RdpLoginHostRoute::WindowsServerRds),
        "licensed-vm" | "vm" => Ok(RdpLoginHostRoute::LicensedVirtualMachine),
        "avd" | "azure-virtual-desktop" => Ok(RdpLoginHostRoute::AzureVirtualDesktop),
        _ => bail!(
            "unknown RDP host route '{value}'; expected local, windows-server-rds, licensed-vm, or avd"
        ),
    }
}

fn rdp_login(args: &[String], open: bool) -> anyhow::Result<()> {
    let options = RdpLoginOptions::parse(args, open)?;
    let mut config = load_project_config(&options.config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let aster = build_aster_session_plan(&config, &snapshot);
    let configured_users_needing_session = aster.configured_users_needing_interactive_session();
    let display_bounds = configured_users_needing_session
        .first()
        .and_then(|user| rdp_login_display_bounds(&aster, user));
    let login_users = options
        .windows_user
        .clone()
        .map(|user| vec![user])
        .unwrap_or_else(|| configured_users_needing_session.clone());
    let remote_probe = match options.host_route {
        RdpLoginHostRoute::WindowsServerRds | RdpLoginHostRoute::LicensedVirtualMachine => {
            Some(probe_rdp_target(
                &options.target,
                options.port.unwrap_or(3389),
                Duration::from_millis(1500),
            ))
        }
        _ => None,
    };
    let plan = if options.host_route == RdpLoginHostRoute::LocalDiagnosedHost {
        build_rdp_login_plan(
            &login_users,
            aster.rds_capability.as_ref(),
            &options.target,
            display_bounds,
        )
    } else {
        build_rdp_login_plan_for_route(
            &login_users,
            None,
            &options.target,
            display_bounds,
            options.host_route,
            remote_probe.as_ref(),
        )
    };

    if open {
        if !plan.ready_to_open {
            println!("RDP login is blocked:");
            for blocker in &plan.blockers {
                println!("- {blocker}");
            }
            bail!("RDP login prerequisites are not ready");
        }
        let path = options
            .rdp_file_path
            .unwrap_or_else(|| default_experiment_log_dir().join("second-user-login.rdp"));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(
            &path,
            plan.rdp_file_content
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("RDP plan did not contain file content"))?,
        )?;
        let display_bounds = plan
            .seat_display_bounds
            .ok_or_else(|| anyhow::anyhow!("RDP plan did not contain seat display bounds"))?;
        let launch = launch_rdp_client_on_seat_display(&path, display_bounds)?;
        println!("Opened credential-prompted RDP login for {}.", plan.target);
        println!(
            "mstsc pid={} positioned_on_seat_display={}",
            launch.process_id, launch.positioned_on_seat_display
        );
        println!("RDP file: {}", path.display());
        println!("Password was not stored. After login, rerun `maperlur-agent sessions`.");
        return Ok(());
    }

    if options.json || options.output_path.is_some() {
        let data = serde_json::to_string_pretty(&plan)?;
        if let Some(path) = options.output_path {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, data)?;
            println!("RDP login plan written: {}", path.display());
        } else {
            println!("{data}");
        }
        return Ok(());
    }

    println!("RDP second-user login plan");
    println!("Host route: {:?}", plan.host_route);
    println!("Target: {}", plan.target);
    println!(
        "Windows user: {}",
        plan.windows_user.as_deref().unwrap_or("<none>")
    );
    println!("Ready to open: {}", plan.ready_to_open);
    for blocker in &plan.blockers {
        println!("- blocker: {blocker}");
    }
    for warning in &plan.warnings {
        println!("- warning: {warning}");
    }
    println!("Next: {}", plan.next_action);
    Ok(())
}

fn sessions(args: &[String]) -> anyhow::Result<()> {
    let output = DiagnosticOutputOptions::parse("sessions", args)?;

    let sessions = enumerate_windows_sessions();
    if output.json || output.output_path.is_some() {
        let document = serde_json::json!({
            "schema_version": 1,
            "sessions": sessions,
        });
        return output.write_json(&document);
    }
    if sessions.is_empty() {
        println!("No Windows sessions were reported by WTS.");
        return Ok(());
    }

    println!("Windows sessions: {}", sessions.len());
    for session in &sessions {
        println!(
            "- id={} state={} station={} user={}",
            session.session_id,
            session.state.label(),
            session.station_name.as_deref().unwrap_or("<none>"),
            session.qualified_user().as_deref().unwrap_or("<none>")
        );
    }

    Ok(())
}

fn interception_inventory(args: &[String]) -> anyhow::Result<()> {
    let output = DiagnosticOutputOptions::parse("interception-inventory", args)?;
    let inventory = probe_interception_inventory();
    if output.json || output.output_path.is_some() {
        return output.write_json(&serde_json::to_value(&inventory)?);
    }

    println!("Interception read-only device inventory");
    println!(
        "Detected: {} ({} control devices)",
        inventory.detected, inventory.detected_control_device_count
    );
    println!(
        "Identified: {} keyboards, {} mice; ready for identity mapping: {}",
        inventory.identified_keyboard_count,
        inventory.identified_mouse_count,
        inventory.ready_for_mapping
    );
    for device in &inventory.devices {
        println!(
            "- device={} kind={:?} control={} hardware_id={} status={}",
            device.device_number,
            device.kind,
            device.control_device,
            device.hardware_id.as_deref().unwrap_or("<none>"),
            if device.query_succeeded {
                "queried"
            } else {
                "failed"
            }
        );
        if let Some(error) = &device.error {
            println!("  error: {error}");
        }
    }
    for warning in &inventory.warnings {
        println!("- warning: {warning}");
    }
    for error in &inventory.errors {
        println!("- error: {error}");
    }
    println!("Source: {}", inventory.source_url);
    Ok(())
}

fn interception_mapping(args: &[String]) -> anyhow::Result<()> {
    let options = InterceptionMappingOptions::parse(args)?;
    let mut config = load_project_config(&options.config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let inventory = probe_interception_inventory();
    let report = build_interception_mapping_report(&config, &snapshot, &inventory);

    if options.output.json || options.output.output_path.is_some() {
        return options.output.write_json(&serde_json::json!({
            "schema_version": 1,
            "inventory": inventory,
            "mapping": report,
        }));
    }

    println!("Interception to Raw Input mapping gate");
    println!(
        "Assigned mapped: {}/{}; ready for isolation experiment: {}",
        report.uniquely_mapped_assigned_input_device_count,
        report.required_assigned_input_device_count,
        report.ready_for_isolation_experiment
    );
    for mapping in &report.mappings {
        println!(
            "- interception={} kind={:?} status={:?} raw={} seats={}",
            mapping.interception_device_number,
            mapping.kind,
            mapping.status,
            mapping
                .matched_raw_input_device_id
                .as_deref()
                .unwrap_or("<none>"),
            if mapping.assigned_seat_ids.is_empty() {
                "<none>".to_string()
            } else {
                mapping.assigned_seat_ids.join(",")
            }
        );
        if mapping.raw_input_candidate_ids.len() > 1 {
            println!(
                "  ambiguous candidates: {}",
                mapping.raw_input_candidate_ids.join(", ")
            );
        }
    }
    for blocker in &report.blockers {
        println!("- blocker: {blocker}");
    }
    for warning in &report.warnings {
        println!("- warning: {warning}");
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InterceptionMappingOptions {
    config_path: PathBuf,
    output: DiagnosticOutputOptions,
}

impl InterceptionMappingOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut config_path = default_config_path();
        let mut output_args = Vec::new();
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--json" => output_args.push("--json".to_string()),
                "--output" => {
                    output_args.push("--output".to_string());
                    index += 1;
                    output_args.push(require_arg(args, index, "--output")?);
                }
                "--help" | "-h" => {
                    print_help();
                    return Ok(Self {
                        config_path,
                        output: DiagnosticOutputOptions::default(),
                    });
                }
                flag => bail!("unknown interception-mapping option '{flag}'"),
            }
            index += 1;
        }
        Ok(Self {
            config_path,
            output: DiagnosticOutputOptions::parse("interception-mapping", &output_args)?,
        })
    }
}

fn users(args: &[String]) -> anyhow::Result<()> {
    if matches!(args.first().map(String::as_str), Some("--help" | "-h")) {
        print_help();
        return Ok(());
    }
    if let Some(flag) = args.first() {
        bail!("unknown users option '{flag}'");
    }

    let users = enumerate_local_windows_users();
    if users.is_empty() {
        println!("No local Windows users were reported.");
        return Ok(());
    }

    println!("Local Windows users: {}", users.len());
    for user in &users {
        println!(
            "- {} ({}) {}",
            user.qualified_name,
            user.name,
            if user.enabled { "enabled" } else { "disabled" }
        );
    }
    println!(
        "Use these qualified names with `two-seat-setup --user1 USER --user2 USER` or in the GUI Windows 用户 field."
    );

    Ok(())
}

fn rds_diagnostics(args: &[String]) -> anyhow::Result<()> {
    let output = DiagnosticOutputOptions::parse("rds-diagnostics", args)?;
    let report = diagnose_rds_capability();
    if output.json || output.output_path.is_some() {
        output.write_json(&serde_json::json!({
            "schema_version": 1,
            "report": report,
        }))?;
    } else {
        print_rds_capability_report(&report);
    }
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct DiagnosticOutputOptions {
    json: bool,
    output_path: Option<PathBuf>,
}

impl DiagnosticOutputOptions {
    fn parse(command: &str, args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self::default();
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--json" => options.json = true,
                "--output" => {
                    index += 1;
                    options.output_path =
                        Some(PathBuf::from(require_arg(args, index, "--output")?));
                }
                "--help" | "-h" => {
                    print_help();
                    return Ok(options);
                }
                flag => bail!("unknown {command} option '{flag}'"),
            }
            index += 1;
        }
        if options.json && options.output_path.is_some() {
            bail!("--json and --output cannot be used together");
        }
        Ok(options)
    }

    fn write_json(&self, value: &serde_json::Value) -> anyhow::Result<()> {
        let data = serde_json::to_string_pretty(value)?;
        if let Some(path) = &self.output_path {
            std::fs::write(path, data)?;
        } else {
            println!("{data}");
        }
        Ok(())
    }
}

fn print_rds_capability_report(report: &RdsCapabilityReport) {
    println!("RDS/session diagnostics");
    println!(
        "Windows: {} edition={} build={} ubr={}",
        report.os_product_name.as_deref().unwrap_or("<unknown>"),
        report.edition_id.as_deref().unwrap_or("<unknown>"),
        report.current_build.as_deref().unwrap_or("<unknown>"),
        report
            .ubr
            .map(|value| value.to_string())
            .as_deref()
            .unwrap_or("<unknown>")
    );
    println!(
        "TermService: {}",
        report.term_service_state.as_deref().unwrap_or("<unknown>")
    );
    if let Some(error) = &report.term_service_error {
        println!("TermService error: {error}");
    }
    println!(
        "Remote Desktop connections allowed: {}",
        match report.remote_desktop_connections_allowed {
            Some(true) => "yes",
            Some(false) => "no",
            None => "<unknown>",
        }
    );
    if let Some(error) = &report.remote_desktop_policy_error {
        println!("Remote Desktop policy error: {error}");
    }
    println!(
        "RDP TCP port: {}",
        report
            .rdp_tcp_port
            .map(|port| port.to_string())
            .as_deref()
            .unwrap_or("<unknown>")
    );
    if let Some(error) = &report.rdp_tcp_port_error {
        println!("RDP TCP port error: {error}");
    }
    println!(
        "RDP TCP listener active: {}",
        match report.rdp_tcp_listener_active {
            Some(true) => "yes",
            Some(false) => "no",
            None => "<unknown>",
        }
    );
    if let Some(error) = &report.rdp_tcp_listener_error {
        println!("RDP TCP listener error: {error}");
    }
    println!(
        "Remote Desktop firewall allows RDP TCP: {}",
        match report.firewall_allows_rdp_tcp {
            Some(true) => "yes",
            Some(false) => "no",
            None => "<unknown>",
        }
    );
    if let Some(error) = &report.firewall_error {
        println!("Remote Desktop firewall error: {error}");
    }
    if !report.firewall_rules.is_empty() {
        println!("Remote Desktop firewall rules:");
        for rule in &report.firewall_rules {
            println!(
                "- {} enabled={} direction={} action={} profile={} protocol={} local_port={}",
                rule.name,
                rule.enabled,
                rule.direction,
                rule.action,
                rule.profile,
                rule.protocol,
                rule.local_port
            );
        }
    }
    println!(
        "Session-launch preflight: {}",
        if report.can_attempt_session_launch() {
            "ok"
        } else {
            "blocked"
        }
    );
    println!(
        "Concurrent-session host: {:?} eligible={} incoming_rdp={:?} concurrent_multi_user={:?}",
        report.concurrent_session_host.kind,
        report
            .concurrent_session_host
            .eligible_for_rdp_concurrent_session_path,
        report.concurrent_session_host.incoming_rdp_host_supported,
        report
            .concurrent_session_host
            .concurrent_multi_user_supported
    );
    println!("- {}", report.concurrent_session_host.summary);
    println!(
        "- official source: {}",
        report.concurrent_session_host.official_source_url
    );
    println!("Supported multi-user routes:");
    for route in &report.supported_multi_user_routes {
        println!(
            "- {:?}: {} current_host_matches={}",
            route.id, route.title, route.current_host_matches
        );
        for requirement in &route.requirements {
            println!("  - {requirement}");
        }
        println!("  - source: {}", route.official_source_url);
    }
    if !report.blockers.is_empty() {
        println!("\nBlockers:");
        for blocker in &report.blockers {
            println!("- {blocker}");
        }
    }
    if !report.warnings.is_empty() {
        println!("\nWarnings:");
        for warning in &report.warnings {
            println!("- {warning}");
        }
    }
}

fn experiment_log(args: &[String]) -> anyhow::Result<()> {
    match args.first().map(String::as_str) {
        Some("new") => experiment_log_new(&args[1..]),
        Some("add") => experiment_log_add(&args[1..]),
        Some("import-input-routing") => experiment_log_import_input_routing(&args[1..]),
        Some("conclude") => experiment_log_conclude(&args[1..]),
        Some("show") => experiment_log_show(&args[1..]),
        Some("help") | Some("--help") | Some("-h") | None => {
            print_help();
            Ok(())
        }
        Some(command) => bail!("unknown experiment-log command '{command}'"),
    }
}

fn experiment_log_new(args: &[String]) -> anyhow::Result<()> {
    let mut track = IsolationTrack::UserModeInputRouter;
    let mut seat_ids = Vec::new();
    let mut output_path: Option<PathBuf> = None;
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--track" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    bail!("--track needs a value");
                };
                track = IsolationTrack::from_str(value)?;
            }
            "--seats" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    bail!("--seats needs a comma-separated list");
                };
                seat_ids = split_csv(value);
            }
            "--path" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    bail!("--path needs a file path");
                };
                output_path = Some(PathBuf::from(value));
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            flag => bail!("unknown experiment-log new option '{flag}'"),
        }
        index += 1;
    }

    let log = IsolationExperimentLog::new(track, seat_ids);
    let path = output_path.unwrap_or_else(|| default_experiment_log_path(&log));
    save_isolation_experiment_log(&path, &log)?;
    println!("Experiment log created: {}", path.display());
    println!("Track: {}", log.track.label());
    println!("Seats: {}", format_seats(&log.seat_ids));
    Ok(())
}

fn experiment_log_add(args: &[String]) -> anyhow::Result<()> {
    let mut path: Option<PathBuf> = None;
    let mut kind = IsolationObservationKind::InputRouting;
    let mut outcome = IsolationObservationOutcome::Unknown;
    let mut seat_id: Option<String> = None;
    let mut summary: Option<String> = None;
    let mut expected: Option<String> = None;
    let mut actual: Option<String> = None;
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--path" => {
                index += 1;
                path = Some(PathBuf::from(require_arg(args, index, "--path")?));
            }
            "--kind" => {
                index += 1;
                kind = IsolationObservationKind::from_str(&require_arg(args, index, "--kind")?)?;
            }
            "--outcome" => {
                index += 1;
                outcome =
                    IsolationObservationOutcome::from_str(&require_arg(args, index, "--outcome")?)?;
            }
            "--seat" => {
                index += 1;
                seat_id = Some(require_arg(args, index, "--seat")?);
            }
            "--summary" => {
                index += 1;
                summary = Some(require_arg(args, index, "--summary")?);
            }
            "--expected" => {
                index += 1;
                expected = Some(require_arg(args, index, "--expected")?);
            }
            "--actual" => {
                index += 1;
                actual = Some(require_arg(args, index, "--actual")?);
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            flag => bail!("unknown experiment-log add option '{flag}'"),
        }
        index += 1;
    }

    let path = path.ok_or_else(|| anyhow::anyhow!("experiment-log add needs --path"))?;
    let mut log = load_isolation_experiment_log(&path)?;
    log.record(IsolationObservation {
        kind,
        outcome,
        seat_id,
        summary: summary.ok_or_else(|| anyhow::anyhow!("experiment-log add needs --summary"))?,
        expected: expected.ok_or_else(|| anyhow::anyhow!("experiment-log add needs --expected"))?,
        actual: actual.ok_or_else(|| anyhow::anyhow!("experiment-log add needs --actual"))?,
    });
    save_isolation_experiment_log(&path, &log)?;
    println!("Observation added: {}", path.display());
    println!("Total observations: {}", log.observations.len());
    println!("Failed observations: {}", log.failed_observation_count());
    Ok(())
}

fn experiment_log_import_input_routing(args: &[String]) -> anyhow::Result<()> {
    let mut log_path: Option<PathBuf> = None;
    let mut observation_path: Option<PathBuf> = None;
    let mut create = false;
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--path" => {
                index += 1;
                log_path = Some(PathBuf::from(require_arg(args, index, "--path")?));
            }
            "--observation" => {
                index += 1;
                observation_path = Some(PathBuf::from(require_arg(args, index, "--observation")?));
            }
            "--create" => {
                create = true;
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            flag => bail!("unknown experiment-log import-input-routing option '{flag}'"),
        }
        index += 1;
    }

    let observation_path = observation_path.ok_or_else(|| {
        anyhow::anyhow!("experiment-log import-input-routing needs --observation")
    })?;
    let observation_data = std::fs::read_to_string(&observation_path)?;
    let report: InputRoutingObservationReport = serde_json::from_str(&observation_data)?;
    let observation = build_input_routing_isolation_observation(
        &report,
        observation_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("input-routing-observation.json"),
    );
    let log_path = log_path.unwrap_or_else(|| {
        default_experiment_log_path(&IsolationExperimentLog::new(
            IsolationTrack::NativeHidFilter,
            report
                .seats
                .iter()
                .filter(|seat| seat.enabled)
                .map(|seat| seat.seat_id.clone())
                .collect(),
        ))
    });
    let mut log = match load_isolation_experiment_log(&log_path) {
        Ok(log) => log,
        Err(_) if create => IsolationExperimentLog::new(
            IsolationTrack::NativeHidFilter,
            report
                .seats
                .iter()
                .filter(|seat| seat.enabled)
                .map(|seat| seat.seat_id.clone())
                .collect(),
        ),
        Err(error) => {
            bail!(
                "failed to load experiment log {}: {error}. Pass --create to create it.",
                log_path.display()
            );
        }
    };
    let outcome = observation.outcome;
    log.record(observation);
    save_isolation_experiment_log(&log_path, &log)?;

    println!("Input routing observation imported: {}", log_path.display());
    println!("Observation JSON: {}", observation_path.display());
    println!("Outcome: {}", outcome.label());
    println!("Total observations: {}", log.observations.len());
    println!("Failed observations: {}", log.failed_observation_count());
    Ok(())
}

fn experiment_log_conclude(args: &[String]) -> anyhow::Result<()> {
    let mut path: Option<PathBuf> = None;
    let mut text: Option<String> = None;
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--path" => {
                index += 1;
                path = Some(PathBuf::from(require_arg(args, index, "--path")?));
            }
            "--text" => {
                index += 1;
                text = Some(require_arg(args, index, "--text")?);
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            flag => bail!("unknown experiment-log conclude option '{flag}'"),
        }
        index += 1;
    }

    let path = path.ok_or_else(|| anyhow::anyhow!("experiment-log conclude needs --path"))?;
    let mut log = load_isolation_experiment_log(&path)?;
    log.set_conclusion(
        text.ok_or_else(|| anyhow::anyhow!("experiment-log conclude needs --text"))?,
    );
    save_isolation_experiment_log(&path, &log)?;
    println!("Conclusion saved: {}", path.display());
    Ok(())
}

fn experiment_log_show(args: &[String]) -> anyhow::Result<()> {
    let mut path: Option<PathBuf> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--path" => {
                index += 1;
                path = Some(PathBuf::from(require_arg(args, index, "--path")?));
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            flag => bail!("unknown experiment-log show option '{flag}'"),
        }
        index += 1;
    }

    let path = path.ok_or_else(|| anyhow::anyhow!("experiment-log show needs --path"))?;
    let log = load_isolation_experiment_log(&path)?;
    println!("Experiment log: {}", path.display());
    println!("Track: {} ({})", log.track.label(), log.track.as_str());
    println!("Seats: {}", format_seats(&log.seat_ids));
    println!("Observations: {}", log.observations.len());
    println!("Failed observations: {}", log.failed_observation_count());
    for (index, observation) in log.observations.iter().enumerate() {
        println!(
            "{}. {} [{}]{}",
            index + 1,
            observation.kind.label(),
            observation.outcome.label(),
            observation
                .seat_id
                .as_deref()
                .map(|seat| format!(" seat={seat}"))
                .unwrap_or_default()
        );
        println!("   summary: {}", observation.summary);
        println!("   expected: {}", observation.expected);
        println!("   actual: {}", observation.actual);
    }
    if let Some(conclusion) = &log.conclusion {
        println!("Conclusion: {conclusion}");
    }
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
  maperlur-agent runtime-plan [--config PATH]\n\
  maperlur-agent isolation-plan [--config PATH]\n\
  maperlur-agent input-filter-plan [--config PATH] [--backend auto|hidhide|interception|maperlur] [--json|--output PATH]\n\
  maperlur-agent input-filter-guide [--config PATH] [--json|--output PATH]\n\
  maperlur-agent input-baseline-check [--config PATH] [--observation PATH] [--json]\n\
  maperlur-agent hidhide-status [--config PATH] [--json]\n\
  maperlur-agent interception-inventory [--json|--output PATH]\n\
  maperlur-agent interception-mapping [--config PATH] [--json|--output PATH]\n\
  maperlur-agent input-routing-observation --path PATH [--json]\n\
  maperlur-agent input-filter-apply [--config PATH] [--backend hidhide] [--owner-process PATH] [--dry-run|--apply] [--hold|--hold-ms N] [--json]\n\
  maperlur-agent native-workplace-plan [--config PATH] [--json|--output PATH]\n\
  maperlur-agent experiment-log new --track TRACK [--seats A,B] [--path PATH]\n\
  maperlur-agent experiment-log add --path PATH --kind KIND --outcome OUTCOME --summary TEXT --expected TEXT --actual TEXT [--seat SEAT]\n\
  maperlur-agent experiment-log import-input-routing [--path PATH] --observation PATH [--create]\n\
  maperlur-agent experiment-log conclude --path PATH --text TEXT\n\
  maperlur-agent experiment-log show --path PATH\n\
  maperlur-agent validate-config [--config PATH]\n\
  maperlur-agent quick-setup [--config PATH] [--seat ID_OR_NAME] [--launch COMMAND|--no-launch] [--dry-run]\n\
  maperlur-agent two-seat-setup [--config PATH] [--user1 USER] [--user2 USER] [--launch COMMAND|--no-launch] [--dry-run]\n\
  maperlur-agent two-seat-plan [--config PATH] [--json]\n\
  maperlur-agent two-seat-guide [--config PATH]\n\
  maperlur-agent sessions [--json|--output PATH]\n\
  maperlur-agent users\n\
  maperlur-agent rds-diagnostics [--json|--output PATH]\n\
  maperlur-agent rdp-login-plan [--config PATH] [--target HOST] [--route local|windows-server-rds|licensed-vm|avd] [--port N] [--user USER] [--json|--output PATH]\n\
  maperlur-agent open-rdp-login [--config PATH] [--target HOST] [--route local|windows-server-rds|licensed-vm|avd] [--port N] [--user USER] [--rdp-file PATH]\n\
  maperlur-agent process-probe [--command COMMAND] [--display-bounds X,Y,W,H]\n\
  maperlur-agent open-hosts [--config PATH] [--dry-run]\n\
\n\
Commands:\n\
  scan          Print Raw Input devices, displays, and audio devices.\\n\
  listen-input  Observe per-device keyboard and mouse Raw Input events with seat labels.\\n\
  desktop-probe Create a Win32 desktop and launch a short-lived process on it.\\n\
  gpu-probe     Print read-only GPU and Hyper-V GPU partitioning diagnostics.\\n\
  runtime-plan  Print the Phase 2 service/runtime implementation plan.\\n\
  isolation-plan Print the Phase 3 isolation experiment plan.\\n\
  input-filter-plan Print bottom-level HID/input filter policy and backend readiness.\\n\
  input-filter-guide Print the step-by-step readiness guide for real keyboard/mouse isolation.\\n\
  input-baseline-check Print the input isolation preflight and optional observation verdict.\\n\
  hidhide-status Print read-only HidHide detection, install hint, and recheck steps.\\n\
  interception-inventory Read Interception keyboard/mouse hardware IDs without setting filters or events.\\n\
  interception-mapping Match Interception identities to configured Raw Input devices with ambiguity blockers.\\n\
  input-routing-observation Evaluate saved service input-routing observation JSON.\\n\
  input-filter-apply Print or explicitly execute the HidHide session-blacklist backend plan.\\n\
  native-workplace-plan Print the read-only, open-source MaperLur local-workplace ABI/toolchain/readiness plan.\\n\
  experiment-log Create, append, import input-routing JSON, conclude, and inspect Phase 3 experiment logs.\\n\
  validate-config Check seat readiness against currently detected devices.\\n\
  quick-setup   Fill missing free keyboard, mouse, display, audio, and launch command for a seat; use --dry-run to preview.\\n\
  two-seat-setup Prepare two enabled seats and optionally assign two Windows users; use --dry-run to preview without saving.\\n\
  two-seat-plan Check dual-display, dual-seat, and dual-Windows-user session prerequisites.\\n\
  two-seat-guide Print a Chinese checklist for the open MaperLur native two-user path.\\n\
  sessions      List Windows sessions reported by WTS; optionally export structured JSON.\\n\
  users         List local Windows users for seat Windows 用户 fields.\\n\
  rds-diagnostics  Print read-only RDS/session service and policy diagnostics; optionally export structured JSON.\\n\
  rdp-login-plan Build a credential-free second-user RDP login plan without changing RDS settings.\\n\
  open-rdp-login Explicitly write the safe .rdp file and open mstsc credential prompt when preflight is ready.\\n\
  process-probe Verify the seat process launcher with a short-lived command.\n\
  open-hosts    Open one host window for every ready seat.\n\
\n\
Notes:\n\
  listen-input does not suppress normal Windows input delivery yet."
    );
}

fn require_arg(args: &[String], index: usize, flag: &str) -> anyhow::Result<String> {
    args.get(index)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("{flag} needs a value"))
}

fn split_csv(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn format_seats(seat_ids: &[String]) -> String {
    if seat_ids.is_empty() {
        "<none>".to_string()
    } else {
        seat_ids.join(", ")
    }
}

fn format_optional_list(values: &[String]) -> String {
    if values.is_empty() {
        "<none>".to_string()
    } else {
        values.join(", ")
    }
}

fn print_recommended_input_action(action: &Option<maperlur_core::InputFilterNextAction>) {
    let Some(action) = action else {
        return;
    };
    println!("\nRecommended next action:");
    println!("- {} ({:?})", action.title, action.id);
    println!("  {}", action.detail);
    if let Some(command) = &action.command {
        println!("  command: {command}");
    }
}

fn print_recommended_aster_action(action: &Option<maperlur_core::AsterNextAction>) {
    let Some(action) = action else {
        return;
    };
    println!("Recommended next action:");
    println!("- {} ({:?})", action.title, action.id);
    println!("  {}", action.detail);
    if let Some(command) = &action.command {
        println!("  command: {command}");
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AsterPlanOptions, DiagnosticOutputOptions, HidHideStatusOptions, InputBaselineCheckOptions,
        InputFilterApplyOptions, InputRoutingObservationOptions, InterceptionMappingOptions,
        NativeWorkplacePlanOptions, RdpLoginOptions,
    };
    use maperlur_core::RdpLoginHostRoute;
    use std::path::PathBuf;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn input_filter_apply_parse_accepts_apply_hold_ms() {
        let options = InputFilterApplyOptions::parse(&args(&[
            "--backend",
            "hidhide",
            "--apply",
            "--hold-ms",
            "250",
        ]))
        .expect("options");

        assert!(options.apply);
        assert!(!options.hold);
        assert_eq!(options.hold_ms, Some(250));
    }

    #[test]
    fn interception_mapping_parse_accepts_config_and_output() {
        let options = InterceptionMappingOptions::parse(&args(&[
            "--config",
            ".\\two-seat.json",
            "--output",
            ".\\mapping.json",
        ]))
        .expect("options");

        assert_eq!(options.config_path, PathBuf::from(".\\two-seat.json"));
        assert_eq!(
            options.output.output_path,
            Some(PathBuf::from(".\\mapping.json"))
        );
    }

    #[test]
    fn input_filter_apply_parse_rejects_hold_without_apply() {
        let error =
            InputFilterApplyOptions::parse(&args(&["--hold"])).expect_err("hold requires apply");

        assert!(error.to_string().contains("require --apply"));
    }

    #[test]
    fn input_filter_apply_parse_rejects_json_hold() {
        let error = InputFilterApplyOptions::parse(&args(&["--apply", "--hold", "--json"]))
            .expect_err("json cannot hold");

        assert!(error.to_string().contains("--json cannot be combined"));
    }

    #[test]
    fn input_routing_observation_parse_accepts_path_and_json() {
        let options = InputRoutingObservationOptions::parse(&args(&[
            "--path",
            ".\\input-routing-observation.json",
            "--json",
        ]))
        .expect("options");

        assert_eq!(
            options.path,
            std::path::PathBuf::from(".\\input-routing-observation.json")
        );
        assert!(options.json);
    }

    #[test]
    fn input_routing_observation_parse_requires_path() {
        let error =
            InputRoutingObservationOptions::parse(&args(&["--json"])).expect_err("path required");

        assert!(error.to_string().contains("needs --path"));
    }

    #[test]
    fn input_baseline_check_parse_accepts_config_observation_and_json() {
        let options = InputBaselineCheckOptions::parse(&args(&[
            "--config",
            ".\\seats.json",
            "--observation",
            ".\\input-routing-observation.json",
            "--json",
        ]))
        .expect("options");

        assert_eq!(
            options.config_path,
            std::path::PathBuf::from(".\\seats.json")
        );
        assert_eq!(
            options.observation_path,
            Some(std::path::PathBuf::from(
                ".\\input-routing-observation.json"
            ))
        );
        assert!(options.json);
    }

    #[test]
    fn input_baseline_check_parse_rejects_unknown_option() {
        let error =
            InputBaselineCheckOptions::parse(&args(&["--observe"])).expect_err("unknown option");

        assert!(
            error
                .to_string()
                .contains("unknown input-baseline-check option")
        );
    }

    #[test]
    fn hidhide_status_parse_accepts_config_and_json() {
        let options = HidHideStatusOptions::parse(&args(&["--config", ".\\seats.json", "--json"]))
            .expect("options");

        assert_eq!(
            options.config_path,
            std::path::PathBuf::from(".\\seats.json")
        );
        assert!(options.json);
    }

    #[test]
    fn hidhide_status_parse_rejects_unknown_option() {
        let error = HidHideStatusOptions::parse(&args(&["--install"])).expect_err("unknown option");

        assert!(error.to_string().contains("unknown hidhide-status option"));
    }

    #[test]
    fn aster_plan_parse_accepts_config_and_json() {
        let options = AsterPlanOptions::parse(&args(&["--config", ".\\seats.json", "--json"]))
            .expect("options");

        assert_eq!(
            options.config_path,
            std::path::PathBuf::from(".\\seats.json")
        );
        assert!(options.json);
    }

    #[test]
    fn aster_plan_parse_rejects_unknown_option() {
        let error = AsterPlanOptions::parse(&args(&["--install"])).expect_err("unknown option");

        assert!(error.to_string().contains("unknown aster-plan option"));
    }

    #[test]
    fn native_workplace_plan_parse_accepts_config_and_output() {
        let options = NativeWorkplacePlanOptions::parse(&args(&[
            "--config",
            ".\\seats.json",
            "--output",
            ".\\native-workplace.json",
        ]))
        .expect("options");

        assert_eq!(
            options.config_path,
            std::path::PathBuf::from(".\\seats.json")
        );
        assert_eq!(
            options.output_path,
            Some(std::path::PathBuf::from(".\\native-workplace.json"))
        );
        assert!(!options.json);
    }

    #[test]
    fn native_workplace_plan_parse_rejects_json_and_output() {
        let error = NativeWorkplacePlanOptions::parse(&args(&[
            "--json",
            "--output",
            ".\\native-workplace.json",
        ]))
        .expect_err("conflicting output modes");

        assert!(error.to_string().contains("cannot be used together"));
    }

    #[test]
    fn diagnostic_output_parse_accepts_json_or_output() {
        let json =
            DiagnosticOutputOptions::parse("sessions", &args(&["--json"])).expect("json options");
        assert!(json.json);
        assert_eq!(json.output_path, None);

        let output =
            DiagnosticOutputOptions::parse("rds-diagnostics", &args(&["--output", ".\\rds.json"]))
                .expect("output options");
        assert!(!output.json);
        assert_eq!(output.output_path, Some(PathBuf::from(".\\rds.json")));
    }

    #[test]
    fn diagnostic_output_parse_rejects_conflicting_or_unknown_options() {
        let conflict = DiagnosticOutputOptions::parse(
            "sessions",
            &args(&["--json", "--output", ".\\sessions.json"]),
        )
        .expect_err("conflicting output options");
        assert!(conflict.to_string().contains("cannot be used together"));

        let unknown = DiagnosticOutputOptions::parse("sessions", &args(&["--config"]))
            .expect_err("unknown option");
        assert!(unknown.to_string().contains("unknown sessions option"));
    }

    #[test]
    fn rdp_login_parse_separates_plan_and_open_outputs() {
        let plan = RdpLoginOptions::parse(
            &args(&["--target", "server", "--output", ".\\rdp-plan.json"]),
            false,
        )
        .expect("plan options");
        assert_eq!(plan.target, "server");
        assert_eq!(plan.output_path, Some(PathBuf::from(".\\rdp-plan.json")));

        let open = RdpLoginOptions::parse(
            &args(&["--target", "server", "--rdp-file", ".\\login.rdp"]),
            true,
        )
        .expect("open options");
        assert_eq!(open.rdp_file_path, Some(PathBuf::from(".\\login.rdp")));
    }

    #[test]
    fn rdp_login_parse_accepts_explicit_remote_route_user_and_port() {
        let options = RdpLoginOptions::parse(
            &args(&[
                "--target",
                "server.example",
                "--route",
                "windows-server-rds",
                "--port",
                "3390",
                "--user",
                "SERVER\\bob",
                "--json",
            ]),
            false,
        )
        .expect("remote options");

        assert_eq!(options.host_route, RdpLoginHostRoute::WindowsServerRds);
        assert_eq!(options.port, Some(3390));
        assert_eq!(options.windows_user.as_deref(), Some("SERVER\\bob"));
        assert!(options.json);
    }

    #[test]
    fn rdp_login_parse_rejects_unsafe_output_mode_mix() {
        assert!(RdpLoginOptions::parse(&args(&["--json"]), true).is_err());
        assert!(RdpLoginOptions::parse(&args(&["--rdp-file", ".\\login.rdp"]), false).is_err());
        assert!(RdpLoginOptions::parse(&args(&["--port", "3390"]), false).is_err());
    }
}

fn parse_config_only_args(args: &[String], command_name: &str) -> anyhow::Result<PathBuf> {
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
            flag => bail!("unknown {command_name} option '{flag}'"),
        }
        index += 1;
    }
    Ok(config_path)
}

fn print_runtime_plan(plan: &RuntimePlan) {
    println!("{}", plan.phase);
    println!(
        "Ready seats: {}/{}",
        plan.ready_seat_count(),
        plan.seats.len()
    );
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
    println!("{}", plan.phase);
    println!("Ready seats for experiments: {}", plan.ready_seats);
    for track in &plan.tracks {
        println!("- {} [{}]", track.track.label(), track.status.label());
        println!("  support: {}", track.current_support);
        println!("  next: {}", track.next_step);
        println!("  risk: {}", track.risk);
    }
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
