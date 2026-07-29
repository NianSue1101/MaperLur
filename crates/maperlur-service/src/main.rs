use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, anyhow, bail};
use maperlur_core::{
    DisplayBounds, DisplayTopologyRestorePoint, DisplayTopologySnapshot,
    InputRoutingObservationReport, InterceptionStrokeDisposition, IsolationPlan,
    PARSEC_VDD_KEEPALIVE_INTERVAL, ParsecVddController, ProjectConfig, RawInputMonitorOptions,
    RuntimePlan, SeatActivityTracker, SeatInputPacket, SeatInputPipeClient, ServiceEvent,
    ServiceEventType, SessionProcessLaunchRequest, append_service_event,
    apply_extended_display_topology, apply_hidhide_session_blacklist, build_aster_session_plan,
    build_display_topology_change_plan, build_hidhide_apply_plan,
    build_hidhide_session_apply_request, build_input_filter_plan,
    build_input_routing_observation_report, build_interception_loopback_plan,
    build_interception_mapping_report, build_isolation_plan, build_runtime_plan,
    build_seat_input_route_plan, build_session_host_launch_plan,
    capture_display_topology_restore_point, current_process_session_id, default_config_path,
    default_service_event_log_path, execute_interception_dispatch, execute_interception_loopback,
    launch_session_process, load_project_config, load_service_event_log,
    probe_interception_inventory, probe_parsec_vdd, query_display_topology,
    quote_windows_command_arg, ready_host_launch_candidates, restore_database_display_topology,
    restore_display_topology, spawn_raw_input_listener, validate_extended_display_topology,
    validate_session_desktop_target,
};

const DISPLAY_TOPOLOGY_SETTLE_TIMEOUT: Duration = Duration::from_secs(5);
const DISPLAY_TOPOLOGY_SETTLE_INTERVAL: Duration = Duration::from_millis(200);

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("run-once") => run_once(&args[2..]),
        Some("watch") => watch(&args[2..]),
        Some("plan") => plan(&args[2..]),
        Some("export-plan") => export_plan(&args[2..]),
        Some("launch-hosts") => launch_hosts(&args[2..]),
        Some("input-filter-broker") => input_filter_broker(&args[2..]),
        Some("interception-loopback") => interception_loopback(&args[2..]),
        Some("interception-route") => interception_route(&args[2..]),
        Some("parsec-vdd") => parsec_vdd(&args[2..]),
        Some("display-topology") => display_topology(&args[2..]),
        Some("launch-session-hosts") => launch_session_hosts(&args[2..]),
        Some("run-session-launcher-service") => run_session_launcher_service(&args[2..]),
        Some("run-input-router-service") => run_input_router_service(&args[2..]),
        Some("install-session-launcher") => install_session_launcher(&args[2..]),
        Some("install-input-router") => install_input_router(&args[2..]),
        Some("start-session-launcher") => start_session_launcher(&args[2..]),
        Some("start-input-router") => start_input_router(&args[2..]),
        Some("query-session-launcher") => query_session_launcher(&args[2..]),
        Some("query-input-router") => query_input_router(&args[2..]),
        Some("delete-session-launcher") => delete_session_launcher(&args[2..]),
        Some("delete-input-router") => delete_input_router(&args[2..]),
        Some("events") => events(&args[2..]),
        Some("help") | Some("--help") | Some("-h") | None => {
            print_help();
            Ok(())
        }
        Some(command) => bail!("unknown command '{command}'. Run `maperlur-service help`."),
    }
}

fn parsec_vdd(args: &[String]) -> anyhow::Result<()> {
    let options = ParsecVddOptions::parse(args)?;
    let probe = probe_parsec_vdd();
    println!("Parsec VDD probe");
    println!("Adapter: {}", probe.adapter_name);
    println!("Hardware id: {}", probe.hardware_id);
    println!(
        "Control handle: {}",
        if probe.control_handle_opened {
            "open"
        } else {
            "unavailable"
        }
    );
    println!(
        "Driver minor version: {}",
        probe
            .driver_minor_version
            .map(|version| version.to_string())
            .unwrap_or_else(|| "unknown".to_string())
    );
    if let Some(issue) = &probe.issue {
        println!("Issue: {issue}");
    }

    if !options.execute {
        println!("Mode: query only; no virtual display was added.");
        println!("Execute gate: --execute must be paired with --hold or --hold-ms N.");
        return Ok(());
    }

    let mut controller = ParsecVddController::open()?;
    let version = controller.version()?;
    let display_index = controller.add_display()?;
    println!("Added Parsec virtual display index {display_index} (driver minor {version}).");
    println!(
        "Keepalive interval: {} ms; stopping this process removes the display automatically.",
        PARSEC_VDD_KEEPALIVE_INTERVAL.as_millis()
    );

    let started = Instant::now();
    loop {
        controller.update()?;
        if options
            .hold_ms
            .is_some_and(|hold_ms| started.elapsed() >= Duration::from_millis(hold_ms))
        {
            break;
        }
        thread::sleep(PARSEC_VDD_KEEPALIVE_INTERVAL);
    }

    controller.remove_display(display_index)?;
    println!("Removed Parsec virtual display index {display_index}.");
    Ok(())
}

fn display_topology(args: &[String]) -> anyhow::Result<()> {
    let options = DisplayTopologyOptions::parse(args)?;
    let before = query_display_topology()?;
    let validation = validate_extended_display_topology();
    let plan = build_display_topology_change_plan(before, validation);

    match options.action {
        DisplayTopologyAction::Query => {
            let restore_capture = capture_display_topology_restore_point();
            if options.json {
                let mut value = serde_json::to_value(&plan)?;
                let capture_value = match &restore_capture {
                    Ok(restore_point) => serde_json::json!({
                        "captured": true,
                        "active_path_count": restore_point.path_count(),
                        "mode_count": restore_point.mode_count(),
                        "issue": null,
                    }),
                    Err(error) => serde_json::json!({
                        "captured": false,
                        "active_path_count": 0,
                        "mode_count": 0,
                        "issue": error.to_string(),
                    }),
                };
                value
                    .as_object_mut()
                    .expect("display topology plan serializes as an object")
                    .insert("exact_restore_point".to_string(), capture_value);
                println!("{}", serde_json::to_string_pretty(&value)?);
            } else {
                print_display_topology_plan(&plan);
                match restore_capture {
                    Ok(restore_point) => println!(
                        "Exact restore point: captured {} active path(s) and {} mode(s).",
                        restore_point.path_count(),
                        restore_point.mode_count()
                    ),
                    Err(error) => println!("Exact restore point warning: {error}"),
                }
                println!("Mode: query/validate only; display topology was not changed.");
            }
        }
        DisplayTopologyAction::ApplyExtend => {
            if !plan.ready_for_temporary_extend {
                bail!("temporary extend is blocked: {}", plan.blockers.join("; "));
            }
            let restore_point = capture_display_topology_restore_point()
                .context("capture exact active-display restore point before temporary extend")?;
            apply_extended_display_topology()?;
            let after = wait_for_extended_display_topology().map_err(|verification_error| {
                let rollback = rollback_display_topology_after_failed_extend(&restore_point);
                anyhow!(
                    "temporary extend verification failed: {verification_error}; automatic rollback: {rollback}"
                )
            })?;
            print_display_topology_action_result(&options, &plan, &after)?;
        }
        DisplayTopologyAction::RollbackDatabase => {
            restore_database_display_topology()?;
            thread::sleep(Duration::from_millis(750));
            let after = query_display_topology()?;
            print_display_topology_action_result(&options, &plan, &after)?;
        }
    }
    Ok(())
}

fn wait_for_extended_display_topology() -> anyhow::Result<DisplayTopologySnapshot> {
    let started = Instant::now();
    loop {
        match query_display_topology() {
            Ok(snapshot) if snapshot.has_two_non_overlapping_source_rects => return Ok(snapshot),
            Ok(snapshot) => {
                if started.elapsed() >= DISPLAY_TOPOLOGY_SETTLE_TIMEOUT {
                    bail!(
                        "after {} ms Windows still reported {} active target(s) and {} unique active source rectangle(s)",
                        DISPLAY_TOPOLOGY_SETTLE_TIMEOUT.as_millis(),
                        snapshot.active_target_count,
                        snapshot.active_source_rect_count
                    );
                }
            }
            Err(error) => {
                if started.elapsed() >= DISPLAY_TOPOLOGY_SETTLE_TIMEOUT {
                    bail!(
                        "no topology snapshot was available during the {} ms settle window; last query error: {error}",
                        DISPLAY_TOPOLOGY_SETTLE_TIMEOUT.as_millis()
                    );
                }
            }
        }
        thread::sleep(DISPLAY_TOPOLOGY_SETTLE_INTERVAL);
    }
}

fn rollback_display_topology_after_failed_extend(
    restore_point: &DisplayTopologyRestorePoint,
) -> String {
    let exact_summary = format!(
        "supplied-config restore ({} path(s), {} mode(s))",
        restore_point.path_count(),
        restore_point.mode_count()
    );
    attempt_display_topology_rollback(
        || restore_display_topology(restore_point),
        restore_database_display_topology,
        &exact_summary,
    )
}

fn attempt_display_topology_rollback(
    exact_restore: impl FnOnce() -> anyhow::Result<()>,
    database_restore: impl FnOnce() -> anyhow::Result<()>,
    exact_summary: &str,
) -> String {
    match exact_restore() {
        Ok(()) => format!("{exact_summary} succeeded"),
        Err(exact_error) => match database_restore() {
            Ok(()) => {
                format!("{exact_summary} failed ({exact_error}); CCD database fallback succeeded")
            }
            Err(database_error) => format!(
                "{exact_summary} failed ({exact_error}); CCD database fallback also failed ({database_error})"
            ),
        },
    }
}

fn print_display_topology_plan(plan: &maperlur_core::DisplayTopologyChangePlan) {
    println!("Windows DisplayConfig topology plan");
    println!("Active targets: {}", plan.snapshot.active_target_count);
    println!(
        "Available targets: {}",
        plan.snapshot.available_target_count
    );
    println!(
        "Active source rectangles: {} (two non-overlapping={})",
        plan.snapshot.active_source_rect_count, plan.snapshot.has_two_non_overlapping_source_rects
    );
    println!(
        "Parsec target: available={} active={}",
        plan.snapshot.parsec_target_available, plan.snapshot.parsec_target_active
    );
    println!(
        "Extend validation: {}",
        if plan.extend_validation.supported {
            "supported"
        } else {
            "blocked"
        }
    );
    println!(
        "Ready for temporary extend: {}",
        plan.ready_for_temporary_extend
    );
    for path in &plan.snapshot.paths {
        println!(
            "- source={} target={} active={} available={} indirect-virtual={} refresh={}",
            path.source_name.as_deref().unwrap_or("<none>"),
            path.target_friendly_name
                .as_deref()
                .or(path.target_device_path.as_deref())
                .unwrap_or("<unnamed>"),
            path.active,
            path.target_available,
            path.indirect_virtual,
            path.refresh_hz
                .map(|value| format!("{value:.2} Hz"))
                .unwrap_or_else(|| "unknown".to_string())
        );
        if let Some(rect) = &path.source_rect {
            println!(
                "  source-rect: {}x{} at {},{}",
                rect.width, rect.height, rect.x, rect.y
            );
        }
    }
    for blocker in &plan.blockers {
        println!("Blocker: {blocker}");
    }
    for warning in &plan.warnings {
        println!("Warning: {warning}");
    }
    println!("Official API: {}", plan.official_source_url);
}

fn print_display_topology_action_result(
    options: &DisplayTopologyOptions,
    plan: &maperlur_core::DisplayTopologyChangePlan,
    after: &maperlur_core::DisplayTopologySnapshot,
) -> anyhow::Result<()> {
    if options.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema_version": 1,
                "action": options.action.label(),
                "before": plan.snapshot,
                "after": after,
                "rollback": "display-topology --rollback-database --confirm-display-change",
            }))?
        );
    } else {
        println!("Display topology action: {}", options.action.label());
        println!(
            "Targets: active {} -> {}, available {} -> {}",
            plan.snapshot.active_target_count,
            after.active_target_count,
            plan.snapshot.available_target_count,
            after.available_target_count
        );
        println!("Rollback: display-topology --rollback-database --confirm-display-change");
    }
    Ok(())
}

fn run_once(args: &[String]) -> anyhow::Result<()> {
    let options = ServiceOptions::parse(args)?;
    let (config, runtime_plan, isolation_plan) = build_plans(&options.config_path)?;
    append_service_event(
        &options.event_log_path,
        ServiceEvent::new(
            ServiceEventType::RunCycle,
            format!(
                "Service cycle: {}/{} ready seats",
                runtime_plan.ready_seat_count(),
                runtime_plan.seats.len()
            ),
            Some(format!("config={}", options.config_path.display())),
            runtime_plan
                .seats
                .iter()
                .filter(|seat| seat.launchable)
                .map(|seat| seat.seat_id.clone())
                .collect(),
        ),
    )?;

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
        append_service_event(
            &options.event_log_path,
            ServiceEvent::new(
                ServiceEventType::PlanExport,
                "Runtime/isolation plan exported",
                Some(output_path.display().to_string()),
                Vec::new(),
            ),
        )?;
    } else {
        println!("{data}");
        append_service_event(
            &options.event_log_path,
            ServiceEvent::new(
                ServiceEventType::PlanExport,
                "Runtime/isolation plan printed",
                None,
                Vec::new(),
            ),
        )?;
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
        append_service_event(
            &options.event_log_path,
            ServiceEvent::new(
                ServiceEventType::HostLaunchSkipped,
                "No ready seats to launch",
                Some(format!("config={}", options.config_path.display())),
                Vec::new(),
            ),
        )?;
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
        append_service_event(
            &options.event_log_path,
            ServiceEvent::new(
                ServiceEventType::HostLaunchDryRun,
                format!("Dry run: {} ready host(s)", candidates.len()),
                Some(host_exe.display().to_string()),
                candidates
                    .iter()
                    .map(|candidate| candidate.seat_id.clone())
                    .collect(),
            ),
        )?;
        return Ok(());
    }

    let mut launched_seats = Vec::new();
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
        launched_seats.push(candidate.seat_id);
    }

    append_service_event(
        &options.event_log_path,
        ServiceEvent::new(
            ServiceEventType::HostLaunchStarted,
            format!("Launched {} host(s)", launched_seats.len()),
            Some(host_exe.display().to_string()),
            launched_seats,
        ),
    )?;

    Ok(())
}

fn input_filter_broker(args: &[String]) -> anyhow::Result<()> {
    let options = InputFilterBrokerOptions::parse(args)?;
    if options.backend != "hidhide" {
        bail!(
            "input-filter-broker currently supports only '--backend hidhide'; got '{}'",
            options.backend
        );
    }

    let mut config = load_project_config(&options.config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let plan = build_input_filter_plan(&config, &snapshot);
    let document = plan.to_policy_document(&options.backend);
    let owner = service_executable().display().to_string();
    let apply_plan = build_hidhide_apply_plan(&document, owner);

    println!("MaperLur input filter broker");
    println!("Config: {}", options.config_path.display());
    println!("Backend: {}", apply_plan.backend);
    println!(
        "Can execute: {}",
        if apply_plan.can_apply { "yes" } else { "no" }
    );
    println!("Translated devices: {}", apply_plan.translated_device_count);
    if !apply_plan.skipped_device_ids.is_empty() {
        println!(
            "Skipped devices: {}",
            apply_plan.skipped_device_ids.join(", ")
        );
    }
    if !apply_plan.blockers.is_empty() {
        println!("Blockers:");
        for blocker in &apply_plan.blockers {
            println!("- {blocker}");
        }
    }
    if !apply_plan.warnings.is_empty() {
        println!("Warnings:");
        for warning in &apply_plan.warnings {
            println!("- {warning}");
        }
    }

    if !options.execute {
        println!("Dry run: pass --execute to apply the HidHide session blacklist.");
        let observation = observe_input_routing_if_requested(&options, &config)?;
        write_input_routing_observation_if_requested(&options, observation.as_ref())?;
        append_service_event(
            &options.event_log_path,
            ServiceEvent::new(
                ServiceEventType::RunCycle,
                "Input filter broker dry-run",
                Some(format!(
                    "backend={} translated_devices={}",
                    apply_plan.backend, apply_plan.translated_device_count
                )),
                Vec::new(),
            ),
        )?;
        return Ok(());
    }

    let request = build_hidhide_session_apply_request(&apply_plan)?;
    let result = apply_hidhide_session_blacklist(&request)?;
    println!(
        "Applied {} HidHide session blacklist entries through {}.",
        result.applied_device_count, result.control_device
    );
    append_service_event(
        &options.event_log_path,
        ServiceEvent::new(
            ServiceEventType::RunCycle,
            format!(
                "Input filter broker applied {} HidHide session blacklist entries",
                result.applied_device_count
            ),
            Some(result.control_device),
            Vec::new(),
        ),
    )?;

    let observation = observe_input_routing_if_requested(&options, &config)?;
    write_input_routing_observation_if_requested(&options, observation.as_ref())?;
    hold_input_filter_broker_if_requested(&options);
    Ok(())
}

fn interception_loopback(args: &[String]) -> anyhow::Result<()> {
    let options = InterceptionLoopbackOptions::parse(args)?;
    let mut config = load_project_config(&options.config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let inventory = probe_interception_inventory();
    let mapping = build_interception_mapping_report(&config, &snapshot, &inventory);
    let plan = build_interception_loopback_plan(
        &mapping,
        &options.dll_path,
        options.hold_ms,
        options.recovery_path_confirmed,
    );
    let seat_ids = config
        .seats
        .iter()
        .filter(|seat| seat.enabled)
        .map(|seat| seat.id.clone())
        .collect::<Vec<_>>();

    if options.json {
        println!("{}", serde_json::to_string_pretty(&plan)?);
    } else {
        println!("Interception suppression/reinjection loopback");
        println!("DLL: {}", plan.dll_path.display());
        println!("Hold: {} ms", plan.hold_ms);
        println!("Devices: {:?}", plan.device_numbers);
        println!("Ready to execute: {}", plan.ready_to_execute);
        for blocker in &plan.blockers {
            println!("- blocker: {blocker}");
        }
        for warning in &plan.warnings {
            println!("- warning: {warning}");
        }
        for rollback in &plan.rollback_steps {
            println!("- rollback: {rollback}");
        }
    }

    if !options.execute {
        append_service_event(
            &options.event_log_path,
            ServiceEvent::new(
                ServiceEventType::InterceptionLoopbackDryRun,
                "Interception loopback dry-run",
                Some(format!(
                    "ready={} devices={:?} hold_ms={} dll={}",
                    plan.ready_to_execute,
                    plan.device_numbers,
                    plan.hold_ms,
                    plan.dll_path.display()
                )),
                seat_ids,
            ),
        )?;
        return Ok(());
    }

    if !plan.ready_to_execute {
        bail!(
            "Interception loopback is blocked: {}",
            plan.blockers.join("; ")
        );
    }
    append_service_event(
        &options.event_log_path,
        ServiceEvent::new(
            ServiceEventType::InterceptionLoopbackStarted,
            "Interception loopback started",
            Some(format!(
                "devices={:?} hold_ms={} dll={}",
                plan.device_numbers,
                plan.hold_ms,
                plan.dll_path.display()
            )),
            seat_ids.clone(),
        ),
    )?;

    match execute_interception_loopback(&plan) {
        Ok(result) => {
            append_service_event(
                &options.event_log_path,
                ServiceEvent::new(
                    ServiceEventType::InterceptionLoopbackCompleted,
                    "Interception loopback completed",
                    Some(serde_json::to_string(&result)?),
                    seat_ids,
                ),
            )?;
            println!("{}", serde_json::to_string_pretty(&result)?);
            Ok(())
        }
        Err(error) => {
            let _ = append_service_event(
                &options.event_log_path,
                ServiceEvent::new(
                    ServiceEventType::InterceptionLoopbackFailed,
                    "Interception loopback failed; rollback was attempted by the context guard",
                    Some(error.to_string()),
                    seat_ids,
                ),
            );
            Err(error.into())
        }
    }
}

fn interception_route(args: &[String]) -> anyhow::Result<()> {
    let options = InterceptionLoopbackOptions::parse(args)?;
    let mut config = load_project_config(&options.config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let inventory = probe_interception_inventory();
    let mapping = build_interception_mapping_report(&config, &snapshot, &inventory);
    let aster_plan = build_aster_session_plan(&config, &snapshot);
    let route_plan = build_seat_input_route_plan(&mapping, &aster_plan);
    let loopback_plan = build_interception_loopback_plan(
        &mapping,
        &options.dll_path,
        options.hold_ms,
        options.recovery_path_confirmed,
    );
    let process_session_id = current_process_session_id()?;
    let mut execution_blockers = Vec::new();
    execution_blockers.extend(loopback_plan.blockers.clone());
    execution_blockers.extend(route_plan.blockers.clone());
    if process_session_id != 0 {
        execution_blockers.push(format!(
            "The input router must run as the session-0 service broker; current process session is {process_session_id}."
        ));
    }
    let mut seen_blockers = std::collections::BTreeSet::new();
    execution_blockers.retain(|item| seen_blockers.insert(item.clone()));
    let ready_to_execute = execution_blockers.is_empty();
    let report = serde_json::json!({
        "schema_version": 1,
        "mode": "interception_to_session_sendinput",
        "process_session_id": process_session_id,
        "ready_to_execute": ready_to_execute,
        "interception": loopback_plan,
        "seat_routes": route_plan,
        "blockers": execution_blockers,
    });
    if options.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("Interception -> Windows session input route");
        println!("Session-0 broker: {}", process_session_id == 0);
        println!("Ready to execute: {ready_to_execute}");
        for route in &route_plan.routes {
            println!(
                "- device {} -> {} / {} / session {} / {}",
                route.interception_device_number,
                route.seat_id,
                route.windows_user,
                route.session_id,
                route.pipe_name
            );
        }
        for blocker in &execution_blockers {
            println!("- blocker: {blocker}");
        }
    }
    let seat_ids = route_plan
        .routes
        .iter()
        .map(|route| route.seat_id.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    if !options.execute {
        append_service_event(
            &options.event_log_path,
            ServiceEvent::new(
                ServiceEventType::InterceptionRouteDryRun,
                "Interception session route dry-run",
                Some(serde_json::to_string(&report)?),
                seat_ids,
            ),
        )?;
        return Ok(());
    }
    if !ready_to_execute {
        bail!(
            "Interception session route is blocked: {}",
            execution_blockers.join("; ")
        );
    }

    // Every destination is connected and its server session is verified before
    // Interception installs a non-zero filter. No physical input is suppressed
    // while a seat-host endpoint is missing.
    let mut clients = HashMap::new();
    for route in &route_plan.routes {
        let client = SeatInputPipeClient::connect(&route.pipe_name, route.session_id, 5_000)?;
        clients.insert(route.interception_device_number, client);
    }
    append_service_event(
        &options.event_log_path,
        ServiceEvent::new(
            ServiceEventType::InterceptionRouteStarted,
            "Interception session route started",
            Some(format!(
                "routes={} hold_ms={}",
                route_plan.routes.len(),
                options.hold_ms
            )),
            seat_ids.clone(),
        ),
    )?;

    let mut sequence = 0u64;
    let result = execute_interception_dispatch(&loopback_plan, |device, stroke| {
        sequence = sequence.wrapping_add(1);
        let packet = SeatInputPacket::from_interception_stroke(sequence, device, stroke)
            .map_err(|error| error.to_string())?;
        let client = clients
            .get_mut(&device)
            .ok_or_else(|| format!("no connected seat input endpoint for device {device}"))?;
        client.inject(&packet).map_err(|error| error.to_string())?;
        Ok(InterceptionStrokeDisposition::SuppressAfterDelivery)
    });
    match result {
        Ok(result) => {
            append_service_event(
                &options.event_log_path,
                ServiceEvent::new(
                    ServiceEventType::InterceptionRouteCompleted,
                    "Interception session route completed",
                    Some(serde_json::to_string(&result)?),
                    seat_ids,
                ),
            )?;
            println!("{}", serde_json::to_string_pretty(&result)?);
            Ok(())
        }
        Err(error) => {
            let _ = append_service_event(
                &options.event_log_path,
                ServiceEvent::new(
                    ServiceEventType::InterceptionRouteFailed,
                    "Interception session route failed; context cleanup and fallback reinjection were attempted",
                    Some(error.to_string()),
                    seat_ids,
                ),
            );
            Err(error.into())
        }
    }
}

fn observe_input_routing_if_requested(
    options: &InputFilterBrokerOptions,
    config: &ProjectConfig,
) -> anyhow::Result<Option<InputRoutingObservationReport>> {
    if options.observe_ms.is_none() && options.max_events.is_none() {
        return Ok(None);
    }

    let (sender, receiver) = mpsc::channel();
    let listen_options = RawInputMonitorOptions {
        duration_ms: options.observe_ms,
        max_events: options.max_events,
    };
    let handle = spawn_raw_input_listener(sender, listen_options);
    let mut tracker = SeatActivityTracker::default();
    tracker.sync_seats(config);
    let mut assigned_events = 0u64;
    let mut unassigned_events = 0u64;

    println!(
        "Observing Raw Input routing: duration_ms={} max_events={}",
        options
            .observe_ms
            .map(|value| value.to_string())
            .unwrap_or_else(|| "<none>".to_string()),
        options
            .max_events
            .map(|value| value.to_string())
            .unwrap_or_else(|| "<none>".to_string())
    );

    loop {
        match receiver.recv_timeout(Duration::from_millis(100)) {
            Ok(event) => {
                if tracker.apply_event(config, &event).is_some() {
                    assigned_events += 1;
                } else {
                    unassigned_events += 1;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if handle.is_finished() {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    while let Ok(event) = receiver.try_recv() {
        if tracker.apply_event(config, &event).is_some() {
            assigned_events += 1;
        } else {
            unassigned_events += 1;
        }
    }
    match handle.join() {
        Ok(result) => result?,
        Err(_) => bail!("Raw Input listener thread panicked"),
    }

    println!("Input routing observation:");
    println!("Assigned events: {assigned_events}");
    println!("Unassigned events: {unassigned_events}");
    for seat in &config.seats {
        let stats = tracker.get(&seat.id);
        println!(
            "- {} ({}) keyboard={} mouse={} total={}",
            seat.name,
            seat.id,
            stats.keyboard_events,
            stats.mouse_events,
            stats.total_events()
        );
    }

    Ok(Some(build_input_routing_observation_report(
        config,
        &tracker,
        options.observe_ms,
        options.max_events,
        assigned_events,
        unassigned_events,
    )))
}

fn write_input_routing_observation_if_requested(
    options: &InputFilterBrokerOptions,
    observation: Option<&InputRoutingObservationReport>,
) -> anyhow::Result<()> {
    let Some(output_path) = &options.observation_output_path else {
        return Ok(());
    };
    let Some(observation) = observation else {
        bail!("--observation-output requires --observe-ms or --max-events");
    };
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(output_path, serde_json::to_string_pretty(observation)?)?;
    println!(
        "Input routing observation JSON written: {}",
        output_path.display()
    );
    Ok(())
}

fn hold_input_filter_broker_if_requested(options: &InputFilterBrokerOptions) {
    if options.hold {
        println!("Holding HidHide session blacklist entries until the broker process is stopped.");
        loop {
            thread::sleep(Duration::from_secs(3600));
        }
    }
    if let Some(hold_ms) = options.hold_ms {
        println!("Holding HidHide session blacklist entries for {hold_ms} ms.");
        thread::sleep(Duration::from_millis(hold_ms));
        println!("Hold elapsed; broker is exiting and session blacklist entries will be released.");
        return;
    }
    println!(
        "Warning: no --hold or --hold-ms was provided. HidHide session blacklist entries will be released when this broker exits."
    );
}

fn launch_session_hosts(args: &[String]) -> anyhow::Result<()> {
    let options = LaunchSessionHostsOptions::parse(args)?;
    let mut config = load_project_config(&options.config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let host_exe = options
        .host_exe
        .clone()
        .unwrap_or_else(seat_host_executable);
    let launch_plan = build_session_host_launch_plan(
        &config,
        &snapshot,
        &host_exe,
        &options.config_path,
        &options.desktop,
    );
    let candidates = &launch_plan.candidates;

    if let Some(output_path) = &options.output_path {
        write_session_host_launch_plan(output_path, &launch_plan)?;
        append_service_event(
            &options.event_log_path,
            ServiceEvent::new(
                ServiceEventType::SessionHostLaunchDryRun,
                format!("Exported {} session host candidate(s)", candidates.len()),
                Some(output_path.display().to_string()),
                candidates
                    .iter()
                    .map(|candidate| candidate.seat_id.clone())
                    .collect(),
            ),
        )?;
        println!(
            "Session host launch plan written: {}",
            output_path.display()
        );
        return Ok(());
    }

    if candidates.is_empty() {
        println!("No ready seat/session host candidates.");
        if !launch_plan.blockers.is_empty() {
            println!("Aster blockers:");
            for blocker in &launch_plan.blockers {
                println!("- {blocker}");
            }
        }
        if !launch_plan.warnings.is_empty() {
            println!("Aster warnings:");
            for warning in &launch_plan.warnings {
                println!("- {warning}");
            }
        }
        append_service_event(
            &options.event_log_path,
            ServiceEvent::new(
                ServiceEventType::SessionHostLaunchSkipped,
                "No ready seat/session host candidates",
                Some(format!("config={}", options.config_path.display())),
                Vec::new(),
            ),
        )?;
        if options.execute {
            bail!("no logged-on seat/session host candidates are available for execution");
        }
        return Ok(());
    }

    println!("Session host executable: {}", host_exe.display());
    println!(
        "Interactive execution ready: {}; disconnected process staging ready: {}",
        launch_plan.ready_to_execute, launch_plan.ready_for_disconnected_staging
    );
    for candidate in candidates {
        println!(
            "- {} ({}) user={} session={} state={} station={} interactive-workplace-ready={}",
            candidate.seat_name,
            candidate.seat_id,
            candidate.windows_user,
            candidate.session_id,
            candidate.session_state,
            candidate.station_name.as_deref().unwrap_or("<none>"),
            candidate.interactive_workplace_ready
        );
        println!("  command: {}", candidate.command_line);
        if let Some(bounds) = candidate.display_bounds {
            println!("  display: {}", display_bounds_arg(bounds));
        }
    }

    if !options.execute {
        println!("Dry run: pass --execute to attempt WTS session launch.");
        append_service_event(
            &options.event_log_path,
            ServiceEvent::new(
                ServiceEventType::SessionHostLaunchDryRun,
                format!("Dry run: {} session host candidate(s)", candidates.len()),
                Some(host_exe.display().to_string()),
                candidates
                    .iter()
                    .map(|candidate| candidate.seat_id.clone())
                    .collect(),
            ),
        )?;
        return Ok(());
    }

    let disconnected_staging = !launch_plan.ready_to_execute
        && options.allow_disconnected_staging
        && launch_plan.ready_for_disconnected_staging;
    if !launch_plan.ready_to_execute && !disconnected_staging {
        bail!(
            "session host execution is blocked. For a logged-on disconnected-session process-only test, use --execute --allow-disconnected-staging only when the plan reports ready_for_disconnected_staging=true"
        );
    }
    if disconnected_staging {
        println!(
            "Warning: executing process staging in logged-on disconnected sessions. This does not activate or prove a second visible local workplace."
        );
    }

    let mut launched = Vec::new();
    let mut failures = Vec::new();
    for candidate in candidates {
        let request = SessionProcessLaunchRequest {
            session_id: candidate.session_id,
            command_line: candidate.command_line.clone(),
            desktop: options.desktop.clone(),
        };
        match launch_session_process(&request) {
            Ok(result) => {
                println!(
                    "Launched {} in session {} pid={} tid={} verified_session={} running={}",
                    candidate.seat_id,
                    candidate.session_id,
                    result.process_id,
                    result.thread_id,
                    result.verified_session_id,
                    result.running_after_launch
                );
                launched.push(candidate.seat_id.clone());
            }
            Err(error) => {
                println!(
                    "Failed {} in session {}: {error:#}",
                    candidate.seat_id, candidate.session_id
                );
                failures.push(format!("{}: {error:#}", candidate.seat_id));
            }
        }
    }

    let detail = if failures.is_empty() {
        Some(host_exe.display().to_string())
    } else {
        Some(format!(
            "host={} failures={}",
            host_exe.display(),
            failures.join(" | ")
        ))
    };
    append_service_event(
        &options.event_log_path,
        ServiceEvent::new(
            ServiceEventType::SessionHostLaunchStarted,
            format!(
                "Attempted session launch: {} launched, {} failed",
                launched.len(),
                failures.len()
            ),
            detail,
            launched,
        ),
    )?;

    if !failures.is_empty() {
        bail!("one or more session host launches failed");
    }

    Ok(())
}

fn write_session_host_launch_plan(
    output_path: &std::path::Path,
    plan: &maperlur_core::SessionHostLaunchPlan,
) -> anyhow::Result<()> {
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(output_path, serde_json::to_string_pretty(plan)?)?;
    Ok(())
}

fn install_session_launcher(args: &[String]) -> anyhow::Result<()> {
    let options = InstallSessionLauncherOptions::parse(args)?;
    let bin_path = session_launcher_bin_path(&options);
    let display_name = format!("MaperLur Session Launcher ({})", options.service_name);
    run_sc_command(
        &[
            "create".to_string(),
            options.service_name.clone(),
            "type=".to_string(),
            "own".to_string(),
            "binPath=".to_string(),
            bin_path,
            "start=".to_string(),
            "demand".to_string(),
            "obj=".to_string(),
            "LocalSystem".to_string(),
            "DisplayName=".to_string(),
            display_name,
        ],
        options.dry_run,
    )
}

fn run_session_launcher_service(args: &[String]) -> anyhow::Result<()> {
    let options = RunSessionLauncherServiceOptions::parse(args)?;
    run_session_launcher_service_platform(&options.service_name, options.launch_args)
}

fn install_input_router(args: &[String]) -> anyhow::Result<()> {
    let options = InstallInputRouterOptions::parse(args)?;
    let bin_path = input_router_bin_path(&options);
    run_sc_command(
        &[
            "create".to_string(),
            options.service_name.clone(),
            "type=".to_string(),
            "own".to_string(),
            "binPath=".to_string(),
            bin_path,
            "start=".to_string(),
            "demand".to_string(),
            "obj=".to_string(),
            "LocalSystem".to_string(),
            "DisplayName=".to_string(),
            format!("MaperLur Seat Input Router ({})", options.service_name),
        ],
        options.dry_run,
    )
}

fn run_input_router_service(args: &[String]) -> anyhow::Result<()> {
    let options = RunInputRouterServiceOptions::parse(args)?;
    run_input_router_service_platform(&options.service_name, options.route_args)
}

fn start_session_launcher(args: &[String]) -> anyhow::Result<()> {
    let options = SessionLauncherServiceOptions::parse(
        args,
        "start-session-launcher",
        default_session_launcher_service_name(),
    )?;
    run_sc_command(
        &["start".to_string(), options.service_name],
        options.dry_run,
    )
}

fn query_session_launcher(args: &[String]) -> anyhow::Result<()> {
    let options = SessionLauncherServiceOptions::parse(
        args,
        "query-session-launcher",
        default_session_launcher_service_name(),
    )?;
    run_sc_command(
        &["query".to_string(), options.service_name],
        options.dry_run,
    )
}

fn delete_session_launcher(args: &[String]) -> anyhow::Result<()> {
    let options = SessionLauncherServiceOptions::parse(
        args,
        "delete-session-launcher",
        default_session_launcher_service_name(),
    )?;
    run_sc_command(
        &["delete".to_string(), options.service_name],
        options.dry_run,
    )
}

fn start_input_router(args: &[String]) -> anyhow::Result<()> {
    let options = SessionLauncherServiceOptions::parse(
        args,
        "start-input-router",
        default_input_router_service_name(),
    )?;
    run_sc_command(
        &["start".to_string(), options.service_name],
        options.dry_run,
    )
}

fn query_input_router(args: &[String]) -> anyhow::Result<()> {
    let options = SessionLauncherServiceOptions::parse(
        args,
        "query-input-router",
        default_input_router_service_name(),
    )?;
    run_sc_command(
        &["query".to_string(), options.service_name],
        options.dry_run,
    )
}

fn delete_input_router(args: &[String]) -> anyhow::Result<()> {
    let options = SessionLauncherServiceOptions::parse(
        args,
        "delete-input-router",
        default_input_router_service_name(),
    )?;
    run_sc_command(
        &["delete".to_string(), options.service_name],
        options.dry_run,
    )
}

fn events(args: &[String]) -> anyhow::Result<()> {
    let options = EventOptions::parse(args)?;
    let log = load_service_event_log(&options.event_log_path)?;
    println!("Service events: {}", options.event_log_path.display());
    if log.events.is_empty() {
        println!("No service events recorded.");
        return Ok(());
    }

    let start = log.events.len().saturating_sub(options.limit);
    for event in &log.events[start..] {
        println!(
            "- {} {} {}",
            event.timestamp_unix_ms,
            event.event_type.label(),
            event.summary
        );
        if !event.seat_ids.is_empty() {
            println!("  seats: {}", event.seat_ids.join(","));
        }
        if let Some(detail) = &event.detail {
            println!("  detail: {detail}");
        }
    }

    Ok(())
}

fn build_plans(
    config_path: &PathBuf,
) -> anyhow::Result<(ProjectConfig, RuntimePlan, IsolationPlan)> {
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
    event_log_path: PathBuf,
    interval_seconds: u64,
}

impl ServiceOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            config_path: default_config_path(),
            event_log_path: default_service_event_log_path(),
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
                "--event-log" => {
                    index += 1;
                    options.event_log_path =
                        PathBuf::from(require_arg(args, index, "--event-log")?);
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
    event_log_path: PathBuf,
    output_path: Option<PathBuf>,
}

impl ExportOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            config_path: default_config_path(),
            event_log_path: default_service_event_log_path(),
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
                    options.output_path =
                        Some(PathBuf::from(require_arg(args, index, "--output")?));
                }
                "--event-log" => {
                    index += 1;
                    options.event_log_path =
                        PathBuf::from(require_arg(args, index, "--event-log")?);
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
    event_log_path: PathBuf,
    host_exe: Option<PathBuf>,
}

#[derive(Debug, Clone)]
struct InputFilterBrokerOptions {
    config_path: PathBuf,
    event_log_path: PathBuf,
    backend: String,
    execute: bool,
    hold: bool,
    hold_ms: Option<u64>,
    observe_ms: Option<u32>,
    max_events: Option<usize>,
    observation_output_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsecVddOptions {
    execute: bool,
    hold: bool,
    hold_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DisplayTopologyAction {
    Query,
    ApplyExtend,
    RollbackDatabase,
}

impl DisplayTopologyAction {
    fn label(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::ApplyExtend => "apply-extend",
            Self::RollbackDatabase => "rollback-database",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DisplayTopologyOptions {
    action: DisplayTopologyAction,
    confirmed_display_change: bool,
    json: bool,
}

#[derive(Debug, Clone)]
struct InterceptionLoopbackOptions {
    config_path: PathBuf,
    event_log_path: PathBuf,
    dll_path: PathBuf,
    hold_ms: u32,
    execute: bool,
    recovery_path_confirmed: bool,
    json: bool,
}

#[derive(Debug, Clone)]
struct InstallSessionLauncherOptions {
    service_name: String,
    service_exe: PathBuf,
    config_path: PathBuf,
    event_log_path: PathBuf,
    host_exe: Option<PathBuf>,
    desktop: String,
    allow_disconnected_staging: bool,
    dry_run: bool,
}

#[derive(Debug, Clone)]
struct InstallInputRouterOptions {
    service_name: String,
    service_exe: PathBuf,
    config_path: PathBuf,
    event_log_path: PathBuf,
    dll_path: PathBuf,
    hold_ms: u32,
    dry_run: bool,
}

#[derive(Debug, Clone)]
struct RunSessionLauncherServiceOptions {
    service_name: String,
    launch_args: Vec<String>,
}

#[derive(Debug, Clone)]
struct RunInputRouterServiceOptions {
    service_name: String,
    route_args: Vec<String>,
}

impl RunInputRouterServiceOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut service_name = default_input_router_service_name();
        let mut route_args = vec![
            "--execute".to_string(),
            "--confirm-recovery-input".to_string(),
        ];
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--service-name" => {
                    index += 1;
                    service_name = require_arg(args, index, "--service-name")?;
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                value => route_args.push(value.to_string()),
            }
            index += 1;
        }
        Ok(Self {
            service_name,
            route_args,
        })
    }
}

impl InstallInputRouterOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            service_name: default_input_router_service_name(),
            service_exe: service_executable(),
            config_path: default_config_path(),
            event_log_path: default_service_event_log_path(),
            dll_path: PathBuf::new(),
            hold_ms: 1_000,
            dry_run: false,
        };
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--service-name" => {
                    index += 1;
                    options.service_name = require_arg(args, index, "--service-name")?;
                }
                "--service-exe" => {
                    index += 1;
                    options.service_exe = PathBuf::from(require_arg(args, index, "--service-exe")?);
                }
                "--config" => {
                    index += 1;
                    options.config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--event-log" => {
                    index += 1;
                    options.event_log_path =
                        PathBuf::from(require_arg(args, index, "--event-log")?);
                }
                "--dll" => {
                    index += 1;
                    options.dll_path = PathBuf::from(require_arg(args, index, "--dll")?);
                }
                "--hold-ms" => {
                    index += 1;
                    options.hold_ms = require_arg(args, index, "--hold-ms")?.parse()?;
                }
                "--dry-run" => options.dry_run = true,
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown install-input-router option '{flag}'"),
            }
            index += 1;
        }
        if options.dll_path.as_os_str().is_empty() {
            bail!("install-input-router requires --dll with an absolute interception.dll path");
        }
        if !options.dll_path.is_absolute() {
            bail!("install-input-router --dll must be absolute");
        }
        if !(maperlur_core::INTERCEPTION_LOOPBACK_MIN_HOLD_MS
            ..=maperlur_core::INTERCEPTION_LOOPBACK_MAX_HOLD_MS)
            .contains(&options.hold_ms)
        {
            bail!("install-input-router --hold-ms must be 250..=10000");
        }
        Ok(options)
    }
}

impl RunSessionLauncherServiceOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut service_name = default_session_launcher_service_name();
        let mut launch_args = vec!["--execute".to_string()];
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--service-name" => {
                    index += 1;
                    service_name = require_arg(args, index, "--service-name")?;
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                value => launch_args.push(value.to_string()),
            }
            index += 1;
        }

        Ok(Self {
            service_name,
            launch_args,
        })
    }
}

impl InstallSessionLauncherOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            service_name: default_session_launcher_service_name(),
            service_exe: service_executable(),
            config_path: default_config_path(),
            event_log_path: default_service_event_log_path(),
            host_exe: None,
            desktop: "winsta0\\default".to_string(),
            allow_disconnected_staging: false,
            dry_run: false,
        };
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--service-name" => {
                    index += 1;
                    options.service_name = require_arg(args, index, "--service-name")?;
                }
                "--service-exe" => {
                    index += 1;
                    options.service_exe = PathBuf::from(require_arg(args, index, "--service-exe")?);
                }
                "--config" => {
                    index += 1;
                    options.config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--event-log" => {
                    index += 1;
                    options.event_log_path =
                        PathBuf::from(require_arg(args, index, "--event-log")?);
                }
                "--host-exe" => {
                    index += 1;
                    options.host_exe = Some(PathBuf::from(require_arg(args, index, "--host-exe")?));
                }
                "--desktop" => {
                    index += 1;
                    options.desktop = require_arg(args, index, "--desktop")?;
                }
                "--allow-disconnected-staging" => {
                    options.allow_disconnected_staging = true;
                }
                "--dry-run" => {
                    options.dry_run = true;
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown install-session-launcher option '{flag}'"),
            }
            index += 1;
        }
        validate_session_desktop_target(&options.desktop)?;
        Ok(options)
    }
}

#[derive(Debug, Clone)]
struct SessionLauncherServiceOptions {
    service_name: String,
    dry_run: bool,
}

impl SessionLauncherServiceOptions {
    fn parse(
        args: &[String],
        command_name: &str,
        default_service_name: String,
    ) -> anyhow::Result<Self> {
        let mut options = Self {
            service_name: default_service_name,
            dry_run: false,
        };
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--service-name" => {
                    index += 1;
                    options.service_name = require_arg(args, index, "--service-name")?;
                }
                "--dry-run" => {
                    options.dry_run = true;
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown {command_name} option '{flag}'"),
            }
            index += 1;
        }
        Ok(options)
    }
}

#[derive(Debug, Clone)]
struct LaunchSessionHostsOptions {
    config_path: PathBuf,
    event_log_path: PathBuf,
    host_exe: Option<PathBuf>,
    execute: bool,
    allow_disconnected_staging: bool,
    desktop: String,
    output_path: Option<PathBuf>,
}

impl LaunchSessionHostsOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            config_path: default_config_path(),
            event_log_path: default_service_event_log_path(),
            host_exe: None,
            execute: false,
            allow_disconnected_staging: false,
            desktop: "winsta0\\default".to_string(),
            output_path: None,
        };
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    options.config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--host-exe" => {
                    index += 1;
                    options.host_exe = Some(PathBuf::from(require_arg(args, index, "--host-exe")?));
                }
                "--event-log" => {
                    index += 1;
                    options.event_log_path =
                        PathBuf::from(require_arg(args, index, "--event-log")?);
                }
                "--desktop" => {
                    index += 1;
                    options.desktop = require_arg(args, index, "--desktop")?;
                }
                "--output" => {
                    index += 1;
                    options.output_path =
                        Some(PathBuf::from(require_arg(args, index, "--output")?));
                }
                "--execute" => {
                    options.execute = true;
                }
                "--allow-disconnected-staging" => {
                    options.allow_disconnected_staging = true;
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown launch-session-hosts option '{flag}'"),
            }
            index += 1;
        }
        if options.execute && options.output_path.is_some() {
            bail!("--output exports a dry-run plan and cannot be used with --execute");
        }
        if options.allow_disconnected_staging && !options.execute {
            bail!("--allow-disconnected-staging requires --execute");
        }
        validate_session_desktop_target(&options.desktop)?;
        Ok(options)
    }
}

impl LaunchHostsOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            config_path: default_config_path(),
            dry_run: false,
            event_log_path: default_service_event_log_path(),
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
                "--event-log" => {
                    index += 1;
                    options.event_log_path =
                        PathBuf::from(require_arg(args, index, "--event-log")?);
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

impl InputFilterBrokerOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            config_path: default_config_path(),
            event_log_path: default_service_event_log_path(),
            backend: "hidhide".to_string(),
            execute: false,
            hold: false,
            hold_ms: None,
            observe_ms: None,
            max_events: None,
            observation_output_path: None,
        };
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    options.config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--event-log" => {
                    index += 1;
                    options.event_log_path =
                        PathBuf::from(require_arg(args, index, "--event-log")?);
                }
                "--backend" => {
                    index += 1;
                    options.backend = require_arg(args, index, "--backend")?.to_ascii_lowercase();
                }
                "--execute" => {
                    options.execute = true;
                }
                "--dry-run" => {}
                "--hold" => {
                    options.hold = true;
                }
                "--hold-ms" => {
                    index += 1;
                    options.hold_ms = Some(require_arg(args, index, "--hold-ms")?.parse()?);
                }
                "--observe-ms" => {
                    index += 1;
                    options.observe_ms = Some(require_arg(args, index, "--observe-ms")?.parse()?);
                }
                "--max-events" => {
                    index += 1;
                    options.max_events = Some(require_arg(args, index, "--max-events")?.parse()?);
                }
                "--observation-output" => {
                    index += 1;
                    options.observation_output_path = Some(PathBuf::from(require_arg(
                        args,
                        index,
                        "--observation-output",
                    )?));
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown input-filter-broker option '{flag}'"),
            }
            index += 1;
        }
        if options.hold && options.hold_ms.is_some() {
            bail!("use only one of --hold or --hold-ms");
        }
        if (options.hold || options.hold_ms.is_some()) && !options.execute {
            bail!("--hold and --hold-ms require --execute");
        }
        if options.observe_ms == Some(0) {
            bail!("--observe-ms must be greater than zero");
        }
        if options.max_events == Some(0) {
            bail!("--max-events must be greater than zero");
        }
        Ok(options)
    }
}

impl ParsecVddOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            execute: false,
            hold: false,
            hold_ms: None,
        };
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--execute" => options.execute = true,
                "--dry-run" => {}
                "--hold" => options.hold = true,
                "--hold-ms" => {
                    index += 1;
                    options.hold_ms = Some(require_arg(args, index, "--hold-ms")?.parse()?);
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown parsec-vdd option '{flag}'"),
            }
            index += 1;
        }
        if options.hold && options.hold_ms.is_some() {
            bail!("use only one of --hold or --hold-ms");
        }
        if options.execute && !options.hold && options.hold_ms.is_none() {
            bail!("parsec-vdd --execute requires --hold or --hold-ms N");
        }
        if (options.hold || options.hold_ms.is_some()) && !options.execute {
            bail!("parsec-vdd --hold and --hold-ms require --execute");
        }
        if options.hold_ms == Some(0) {
            bail!("parsec-vdd --hold-ms must be greater than zero");
        }
        Ok(options)
    }
}

impl DisplayTopologyOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            action: DisplayTopologyAction::Query,
            confirmed_display_change: false,
            json: false,
        };
        let mut action_selected = false;
        for argument in args {
            match argument.as_str() {
                "--dry-run" => {}
                "--apply-extend" => {
                    if action_selected {
                        bail!("select only one display-topology action");
                    }
                    options.action = DisplayTopologyAction::ApplyExtend;
                    action_selected = true;
                }
                "--rollback-database" => {
                    if action_selected {
                        bail!("select only one display-topology action");
                    }
                    options.action = DisplayTopologyAction::RollbackDatabase;
                    action_selected = true;
                }
                "--confirm-display-change" => options.confirmed_display_change = true,
                "--json" => options.json = true,
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown display-topology option '{flag}'"),
            }
        }
        if options.action != DisplayTopologyAction::Query && !options.confirmed_display_change {
            bail!("display topology changes require --confirm-display-change");
        }
        if options.action == DisplayTopologyAction::Query && options.confirmed_display_change {
            bail!("--confirm-display-change requires --apply-extend or --rollback-database");
        }
        Ok(options)
    }
}

impl InterceptionLoopbackOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            config_path: default_config_path(),
            event_log_path: default_service_event_log_path(),
            dll_path: PathBuf::new(),
            hold_ms: 1_000,
            execute: false,
            recovery_path_confirmed: false,
            json: false,
        };
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--config" => {
                    index += 1;
                    options.config_path = PathBuf::from(require_arg(args, index, "--config")?);
                }
                "--event-log" => {
                    index += 1;
                    options.event_log_path =
                        PathBuf::from(require_arg(args, index, "--event-log")?);
                }
                "--dll" => {
                    index += 1;
                    options.dll_path = PathBuf::from(require_arg(args, index, "--dll")?);
                }
                "--hold-ms" => {
                    index += 1;
                    options.hold_ms = require_arg(args, index, "--hold-ms")?.parse()?;
                }
                "--execute" => options.execute = true,
                "--dry-run" => options.execute = false,
                "--confirm-recovery-input" => options.recovery_path_confirmed = true,
                "--json" => options.json = true,
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown interception-loopback option '{flag}'"),
            }
            index += 1;
        }
        if options.dll_path.as_os_str().is_empty() {
            bail!("interception-loopback requires --dll with an absolute interception.dll path");
        }
        if options.execute && !options.recovery_path_confirmed {
            bail!("--execute requires --confirm-recovery-input");
        }
        Ok(options)
    }
}

#[derive(Debug, Clone)]
struct EventOptions {
    event_log_path: PathBuf,
    limit: usize,
}

impl EventOptions {
    fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut options = Self {
            event_log_path: default_service_event_log_path(),
            limit: 20,
        };
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--event-log" => {
                    index += 1;
                    options.event_log_path =
                        PathBuf::from(require_arg(args, index, "--event-log")?);
                }
                "--limit" => {
                    index += 1;
                    options.limit = require_arg(args, index, "--limit")?.parse()?;
                    if options.limit == 0 {
                        bail!("--limit must be greater than zero");
                    }
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                flag => bail!("unknown events option '{flag}'"),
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

fn service_executable() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("maperlur-service.exe"))
}

fn default_session_launcher_service_name() -> String {
    "MaperLurSessionLauncher".to_string()
}

fn default_input_router_service_name() -> String {
    "MaperLurSeatInputRouter".to_string()
}

fn session_launcher_bin_path(options: &InstallSessionLauncherOptions) -> String {
    let mut parts = vec![
        quote_windows_arg(&service_path_arg(&options.service_exe)),
        "run-session-launcher-service".to_string(),
        "--service-name".to_string(),
        quote_windows_arg(&options.service_name),
        "--config".to_string(),
        quote_windows_arg(&service_path_arg(&options.config_path)),
        "--event-log".to_string(),
        quote_windows_arg(&service_path_arg(&options.event_log_path)),
        "--desktop".to_string(),
        quote_windows_arg(&options.desktop),
    ];
    if let Some(host_exe) = &options.host_exe {
        parts.push("--host-exe".to_string());
        parts.push(quote_windows_arg(&service_path_arg(host_exe)));
    }
    if options.allow_disconnected_staging {
        parts.push("--allow-disconnected-staging".to_string());
    }
    parts.join(" ")
}

fn input_router_bin_path(options: &InstallInputRouterOptions) -> String {
    [
        quote_windows_arg(&service_path_arg(&options.service_exe)),
        "run-input-router-service".to_string(),
        "--service-name".to_string(),
        quote_windows_arg(&options.service_name),
        "--config".to_string(),
        quote_windows_arg(&service_path_arg(&options.config_path)),
        "--event-log".to_string(),
        quote_windows_arg(&service_path_arg(&options.event_log_path)),
        "--dll".to_string(),
        quote_windows_arg(&service_path_arg(&options.dll_path)),
        "--hold-ms".to_string(),
        options.hold_ms.to_string(),
    ]
    .join(" ")
}

fn service_path_arg(path: &PathBuf) -> String {
    if path.is_absolute() {
        path.display().to_string()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path).display().to_string())
            .unwrap_or_else(|_| path.display().to_string())
    }
}

fn quote_windows_arg(value: &str) -> String {
    quote_windows_command_arg(value)
}

fn run_sc_command(args: &[String], dry_run: bool) -> anyhow::Result<()> {
    println!("sc.exe {}", args.join(" "));
    if dry_run {
        println!("Dry run: not calling sc.exe.");
        return Ok(());
    }

    let output = Command::new("sc.exe").args(args).output()?;
    if !output.stdout.is_empty() {
        print!("{}", String::from_utf8_lossy(&output.stdout));
    }
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    if !output.status.success() {
        bail!("sc.exe exited with {}", output.status);
    }
    Ok(())
}

#[cfg(windows)]
fn run_session_launcher_service_platform(
    service_name: &str,
    launch_args: Vec<String>,
) -> anyhow::Result<()> {
    windows_service_runtime::run(service_name, launch_args, launch_session_hosts)
}

#[cfg(windows)]
fn run_input_router_service_platform(
    service_name: &str,
    route_args: Vec<String>,
) -> anyhow::Result<()> {
    windows_service_runtime::run(service_name, route_args, interception_route)
}

#[cfg(not(windows))]
fn run_session_launcher_service_platform(
    _service_name: &str,
    _launch_args: Vec<String>,
) -> anyhow::Result<()> {
    bail!("Windows service mode is only available on Windows")
}

#[cfg(not(windows))]
fn run_input_router_service_platform(
    _service_name: &str,
    _route_args: Vec<String>,
) -> anyhow::Result<()> {
    bail!("Windows service mode is only available on Windows")
}

fn service_stopped_exit_codes(service_exit_code: u32) -> (u32, u32) {
    const ERROR_SERVICE_SPECIFIC_ERROR: u32 = 1066;
    if service_exit_code == 0 {
        (0, 0)
    } else {
        (ERROR_SERVICE_SPECIFIC_ERROR, service_exit_code)
    }
}

#[cfg(windows)]
mod windows_service_runtime {
    use std::{
        ffi::c_void,
        ptr,
        sync::{
            OnceLock,
            atomic::{AtomicBool, AtomicPtr, Ordering},
        },
    };

    use anyhow::bail;
    use windows_sys::Win32::System::Services::{
        RegisterServiceCtrlHandlerW, SERVICE_ACCEPT_STOP, SERVICE_CONTROL_STOP, SERVICE_RUNNING,
        SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_HANDLE, SERVICE_STOP_PENDING,
        SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
        StartServiceCtrlDispatcherW,
    };

    static SERVICE_NAME: OnceLock<Vec<u16>> = OnceLock::new();
    static LAUNCH_ARGS: OnceLock<Vec<String>> = OnceLock::new();
    static RUNNER: OnceLock<fn(&[String]) -> anyhow::Result<()>> = OnceLock::new();
    static STATUS_HANDLE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
    static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

    pub fn run(
        service_name: &str,
        launch_args: Vec<String>,
        runner: fn(&[String]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let mut service_name_wide = wide_null(service_name);
        let _ = SERVICE_NAME.set(service_name_wide.clone());
        let _ = LAUNCH_ARGS.set(launch_args);
        let _ = RUNNER.set(runner);
        STOP_REQUESTED.store(false, Ordering::SeqCst);

        let service_table = [
            SERVICE_TABLE_ENTRYW {
                lpServiceName: service_name_wide.as_mut_ptr(),
                lpServiceProc: Some(service_main),
            },
            SERVICE_TABLE_ENTRYW {
                lpServiceName: ptr::null_mut(),
                lpServiceProc: None,
            },
        ];

        let ok = unsafe { StartServiceCtrlDispatcherW(service_table.as_ptr()) };
        if ok == 0 {
            bail!(
                "StartServiceCtrlDispatcherW failed. Start this command through the Service Control Manager."
            );
        }

        Ok(())
    }

    unsafe extern "system" fn service_main(_argc: u32, _argv: *mut windows_sys::core::PWSTR) {
        let Some(service_name) = SERVICE_NAME.get() else {
            return;
        };
        let handle =
            unsafe { RegisterServiceCtrlHandlerW(service_name.as_ptr(), Some(service_handler)) };
        if handle.is_null() {
            return;
        }
        STATUS_HANDLE.store(handle, Ordering::SeqCst);

        set_status(handle, SERVICE_START_PENDING, 0, 1, 10_000);
        set_status(handle, SERVICE_RUNNING, SERVICE_ACCEPT_STOP, 0, 0);

        let exit_code = if STOP_REQUESTED.load(Ordering::SeqCst) {
            0
        } else {
            match (LAUNCH_ARGS.get(), RUNNER.get()) {
                (Some(args), Some(runner)) => match runner(args) {
                    Ok(()) => 0,
                    Err(error) => {
                        eprintln!("MaperLur one-shot service task failed: {error:#}");
                        1
                    }
                },
                _ => 1,
            }
        };

        set_stopped_status(handle, exit_code);
    }

    unsafe extern "system" fn service_handler(control: u32) {
        if control != SERVICE_CONTROL_STOP {
            return;
        }
        let handle = STATUS_HANDLE.load(Ordering::SeqCst);
        if !handle.is_null() {
            STOP_REQUESTED.store(true, Ordering::SeqCst);
            set_status(handle, SERVICE_STOP_PENDING, 0, 1, 1_000);
        }
    }

    fn set_status(
        handle: SERVICE_STATUS_HANDLE,
        current_state: u32,
        controls_accepted: u32,
        checkpoint: u32,
        wait_hint: u32,
    ) {
        set_status_with_exit(
            handle,
            current_state,
            controls_accepted,
            checkpoint,
            wait_hint,
            0,
            0,
        );
    }

    fn set_stopped_status(handle: SERVICE_STATUS_HANDLE, service_exit_code: u32) {
        let (win32_exit_code, service_exit_code) =
            super::service_stopped_exit_codes(service_exit_code);
        set_status_with_exit(
            handle,
            SERVICE_STOPPED,
            0,
            0,
            0,
            win32_exit_code,
            service_exit_code,
        );
    }

    fn set_status_with_exit(
        handle: SERVICE_STATUS_HANDLE,
        current_state: u32,
        controls_accepted: u32,
        checkpoint: u32,
        wait_hint: u32,
        win32_exit_code: u32,
        service_exit_code: u32,
    ) {
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: current_state,
            dwControlsAccepted: controls_accepted,
            dwWin32ExitCode: win32_exit_code,
            dwServiceSpecificExitCode: service_exit_code,
            dwCheckPoint: checkpoint,
            dwWaitHint: wait_hint,
        };
        unsafe {
            SetServiceStatus(handle, &status);
        }
    }

    fn wide_null(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

fn display_bounds_arg(bounds: DisplayBounds) -> String {
    format!(
        "{},{},{},{}",
        bounds.x, bounds.y, bounds.width, bounds.height
    )
}

fn print_runtime_plan(plan: &RuntimePlan) {
    println!("\n{}", plan.phase);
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
  maperlur-service input-filter-broker [--config PATH] [--backend hidhide] [--dry-run|--execute] [--hold|--hold-ms N] [--observe-ms N] [--max-events N] [--observation-output PATH]\n\
  maperlur-service interception-loopback --dll ABSOLUTE_PATH [--config PATH] [--hold-ms N] [--dry-run|--execute --confirm-recovery-input] [--json]\n\
  maperlur-service interception-route --dll ABSOLUTE_PATH [--config PATH] [--hold-ms N] [--dry-run|--execute --confirm-recovery-input] [--json]\n\
  maperlur-service parsec-vdd [--dry-run|--execute (--hold|--hold-ms N)]\n\
  maperlur-service display-topology [--json|--apply-extend --confirm-display-change|--rollback-database --confirm-display-change]\n\
  maperlur-service launch-session-hosts [--config PATH] [--host-exe PATH] [--output PATH|--execute [--allow-disconnected-staging]]\n\
  maperlur-service run-session-launcher-service --service-name NAME [launch-session-hosts options]\n\
  maperlur-service run-input-router-service --service-name NAME --dll ABSOLUTE_PATH [interception-route options]\n\
  maperlur-service install-session-launcher [--dry-run] [--service-name NAME] [--config PATH] [--event-log PATH] [--host-exe PATH] [--desktop DESKTOP] [--allow-disconnected-staging]\n\
  maperlur-service install-input-router --dll ABSOLUTE_PATH [--dry-run] [--service-name NAME] [--config PATH] [--event-log PATH] [--hold-ms N]\n\
  maperlur-service start-session-launcher [--dry-run] [--service-name NAME]\n\
  maperlur-service start-input-router [--dry-run] [--service-name NAME]\n\
  maperlur-service query-session-launcher [--dry-run] [--service-name NAME]\n\
  maperlur-service query-input-router [--dry-run] [--service-name NAME]\n\
  maperlur-service delete-session-launcher [--dry-run] [--service-name NAME]\n\
  maperlur-service delete-input-router [--dry-run] [--service-name NAME]\n\
  maperlur-service events [--event-log PATH] [--limit N]\n\
\n\
Commands:\n\
  run-once      Load config, scan devices, and print one service cycle.\n\
  watch         Repeat the service planning cycle for development diagnostics.\n\
  plan          Print Phase 2 runtime and Phase 3 isolation plans.\n\
  export-plan   Write the runtime/isolation report as JSON or print it to stdout.\n\
  launch-hosts  Launch one seat-host window for every currently ready seat.\n\
  input-filter-broker  Dry-run or execute the HidHide input filter owner process, optionally observing Raw Input routing and writing structured observation JSON.\n\
  interception-loopback  Briefly suppress and immediately reinject mapped Interception keyboard/mouse strokes; execution requires an explicitly confirmed independent recovery input.\n\
  interception-route  From the session-0 service, route mapped strokes to seat-host pipes and suppress originals only after target-session SendInput acknowledgement.\n\
  parsec-vdd     Query the installed Parsec VDD or explicitly add a virtual display while this process keeps it alive.\n\
  display-topology  Query all Windows CCD paths and validate extend without mutation; apply/rollback require explicit confirmation.\n\
  launch-session-hosts  Dry-run/export a versioned JSON plan or explicitly attempt seat-host launch in matched Windows sessions.\n\
  run-session-launcher-service  Windows SCM entry point for one-shot session host launch.\n\
  run-input-router-service  Windows SCM entry point for a short session-0 Interception routing experiment.\n\
  install-session-launcher  Install an on-demand LocalSystem SCM service for session launch experiments.\n\
  install-input-router  Install an on-demand LocalSystem input router with an absolute Interception DLL and bounded hold.\n\
  start-session-launcher    Start the on-demand session launcher service once.\n\
  query-session-launcher    Query the on-demand session launcher service.\n\
  delete-session-launcher   Delete the on-demand session launcher service.\n\
  start/query/delete-input-router  Manage the separate on-demand seat input router service.\n\
  events        Print recent service event log entries.\n\
\n\
The session launcher and input router services are separate explicit one-shot experiments. Both report SCM status; neither installs a driver or silently changes Windows policy."
    );
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, path::PathBuf};

    use super::{
        DisplayTopologyAction, DisplayTopologyOptions, InputFilterBrokerOptions,
        InstallInputRouterOptions, InstallSessionLauncherOptions, InterceptionLoopbackOptions,
        LaunchSessionHostsOptions, ParsecVddOptions, RunInputRouterServiceOptions,
        attempt_display_topology_rollback, default_input_router_service_name,
        input_router_bin_path, quote_windows_arg, service_stopped_exit_codes,
        session_launcher_bin_path,
    };

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn quote_windows_arg_wraps_paths_with_spaces() {
        assert_eq!(
            quote_windows_arg("C:\\Program Files\\MaperLur\\maperlur-service.exe"),
            "\"C:\\Program Files\\MaperLur\\maperlur-service.exe\""
        );
    }

    #[test]
    fn service_stopped_status_uses_service_specific_error_contract() {
        assert_eq!(service_stopped_exit_codes(0), (0, 0));
        assert_eq!(service_stopped_exit_codes(7), (1066, 7));
    }

    #[test]
    fn interception_loopback_parse_is_dry_run_by_default_and_gates_execution() {
        let dry_run = InterceptionLoopbackOptions::parse(&args(&[
            "--dll",
            "C:\\Interception\\interception.dll",
            "--hold-ms",
            "750",
            "--json",
        ]))
        .expect("dry-run options");
        assert!(!dry_run.execute);
        assert_eq!(dry_run.hold_ms, 750);
        assert!(dry_run.json);

        assert!(
            InterceptionLoopbackOptions::parse(&args(&[
                "--dll",
                "C:\\Interception\\interception.dll",
                "--execute",
            ]))
            .is_err()
        );
        assert!(
            InterceptionLoopbackOptions::parse(&args(&[
                "--dll",
                "C:\\Interception\\interception.dll",
                "--execute",
                "--confirm-recovery-input",
            ]))
            .expect("explicit execution gate")
            .execute
        );
    }

    #[test]
    fn session_launcher_bin_path_runs_execute_command() {
        let options = InstallSessionLauncherOptions {
            service_name: "Test".to_string(),
            service_exe: PathBuf::from("C:\\MaperLur\\maperlur-service.exe"),
            config_path: PathBuf::from("C:\\MaperLur\\seats.json"),
            event_log_path: PathBuf::from("C:\\MaperLur\\events.json"),
            host_exe: Some(PathBuf::from("C:\\MaperLur\\maperlur-seat-host.exe")),
            desktop: "winsta0\\default".to_string(),
            allow_disconnected_staging: true,
            dry_run: true,
        };

        let bin_path = session_launcher_bin_path(&options);

        assert!(bin_path.contains("run-session-launcher-service"));
        assert!(bin_path.contains("--service-name"));
        assert!(bin_path.contains("Test"));
        assert!(bin_path.contains("--host-exe"));
        assert!(bin_path.contains("maperlur-seat-host.exe"));
        assert!(bin_path.contains("--allow-disconnected-staging"));
    }

    #[test]
    fn session_launcher_bin_path_expands_relative_paths() {
        let options = InstallSessionLauncherOptions {
            service_name: "Test".to_string(),
            service_exe: PathBuf::from("maperlur-service.exe"),
            config_path: PathBuf::from("seats.json"),
            event_log_path: PathBuf::from("events.json"),
            host_exe: None,
            desktop: "winsta0\\default".to_string(),
            allow_disconnected_staging: false,
            dry_run: true,
        };

        let bin_path = session_launcher_bin_path(&options);

        assert!(bin_path.contains(&std::env::current_dir().unwrap().display().to_string()));
    }

    #[test]
    fn install_input_router_requires_absolute_dll_and_bounded_hold() {
        assert!(InstallInputRouterOptions::parse(&args(&["--dll", "interception.dll"])).is_err());
        assert!(
            InstallInputRouterOptions::parse(&args(&[
                "--dll",
                "C:\\Interception\\interception.dll",
                "--hold-ms",
                "249",
            ]))
            .is_err()
        );
        let options = InstallInputRouterOptions::parse(&args(&[
            "--dll",
            "C:\\Interception\\interception.dll",
            "--hold-ms",
            "750",
            "--dry-run",
        ]))
        .expect("bounded input router service options");
        assert_eq!(options.hold_ms, 750);
        assert!(options.dry_run);
    }

    #[test]
    fn input_router_bin_path_preserves_safety_arguments() {
        let options = InstallInputRouterOptions {
            service_name: "Test Input Router".to_string(),
            service_exe: PathBuf::from("C:\\Program Files\\MaperLur\\maperlur-service.exe"),
            config_path: PathBuf::from("C:\\MaperLur\\seats.json"),
            event_log_path: PathBuf::from("C:\\MaperLur\\events.json"),
            dll_path: PathBuf::from("C:\\Interception\\interception.dll"),
            hold_ms: 750,
            dry_run: true,
        };

        let bin_path = input_router_bin_path(&options);

        assert!(bin_path.contains("run-input-router-service"));
        assert!(bin_path.contains("\"C:\\Program Files\\MaperLur\\maperlur-service.exe\""));
        assert!(bin_path.contains("--dll C:\\Interception\\interception.dll"));
        assert!(bin_path.contains("--hold-ms 750"));
        assert!(bin_path.contains("--service-name \"Test Input Router\""));
    }

    #[test]
    fn input_router_service_forces_execute_and_recovery_confirmation() {
        let options = RunInputRouterServiceOptions::parse(&args(&[
            "--service-name",
            "RouterTest",
            "--dll",
            "C:\\Interception\\interception.dll",
            "--hold-ms",
            "500",
        ]))
        .expect("service route options");

        assert_eq!(options.service_name, "RouterTest");
        assert_eq!(options.route_args[0], "--execute");
        assert_eq!(options.route_args[1], "--confirm-recovery-input");
        assert!(
            options
                .route_args
                .windows(2)
                .any(|pair| pair == ["--hold-ms", "500"])
        );
    }

    #[test]
    fn input_router_has_a_separate_default_service_name() {
        assert_eq!(
            default_input_router_service_name(),
            "MaperLurSeatInputRouter"
        );
    }

    #[test]
    fn launch_session_hosts_parse_accepts_dry_run_output() {
        let options = LaunchSessionHostsOptions::parse(&args(&[
            "--output",
            "C:\\MaperLur\\session-plan.json",
        ]))
        .expect("output options");

        assert!(!options.execute);
        assert_eq!(
            options.output_path,
            Some(PathBuf::from("C:\\MaperLur\\session-plan.json"))
        );
    }

    #[test]
    fn launch_session_hosts_parse_rejects_execute_with_output() {
        let error = LaunchSessionHostsOptions::parse(&args(&[
            "--execute",
            "--output",
            "C:\\MaperLur\\session-plan.json",
        ]))
        .expect_err("execute and output conflict");

        assert!(error.to_string().contains("cannot be used with --execute"));
    }

    #[test]
    fn disconnected_session_staging_requires_an_explicit_execute_pair() {
        let error = LaunchSessionHostsOptions::parse(&args(&["--allow-disconnected-staging"]))
            .expect_err("staging without execute");
        assert!(error.to_string().contains("requires --execute"));

        let options =
            LaunchSessionHostsOptions::parse(&args(&["--execute", "--allow-disconnected-staging"]))
                .expect("explicit disconnected staging");
        assert!(options.execute);
        assert!(options.allow_disconnected_staging);
    }

    #[test]
    fn session_launcher_options_reject_implicit_desktop_before_execution() {
        let launch_error = LaunchSessionHostsOptions::parse(&args(&["--desktop", "default"]))
            .expect_err("implicit launch desktop");
        assert!(launch_error.to_string().contains("WINDOW_STATION\\DESKTOP"));

        let install_error =
            InstallSessionLauncherOptions::parse(&args(&["--dry-run", "--desktop", "default"]))
                .expect_err("implicit installed desktop");
        assert!(
            install_error
                .to_string()
                .contains("WINDOW_STATION\\DESKTOP")
        );
    }

    #[test]
    fn input_filter_broker_parse_accepts_execute_hold_ms() {
        let options = InputFilterBrokerOptions::parse(&args(&[
            "--execute",
            "--hold-ms",
            "500",
            "--observe-ms",
            "250",
            "--max-events",
            "3",
            "--observation-output",
            "C:\\MaperLur\\observation.json",
        ]))
        .expect("options");

        assert!(options.execute);
        assert_eq!(options.hold_ms, Some(500));
        assert_eq!(options.observe_ms, Some(250));
        assert_eq!(options.max_events, Some(3));
        assert_eq!(
            options.observation_output_path,
            Some(PathBuf::from("C:\\MaperLur\\observation.json"))
        );
        assert_eq!(options.backend, "hidhide");
    }

    #[test]
    fn input_filter_broker_parse_rejects_hold_without_execute() {
        let error =
            InputFilterBrokerOptions::parse(&args(&["--hold"])).expect_err("hold requires execute");

        assert!(error.to_string().contains("require --execute"));
    }

    #[test]
    fn input_filter_broker_parse_rejects_zero_observe_ms() {
        let error = InputFilterBrokerOptions::parse(&args(&["--observe-ms", "0"]))
            .expect_err("zero observe");

        assert!(error.to_string().contains("--observe-ms"));
    }

    #[test]
    fn parsec_vdd_parse_is_read_only_by_default_and_gates_hold() {
        let query = ParsecVddOptions::parse(&args(&[])).expect("query-only options");
        assert!(!query.execute);

        let error =
            ParsecVddOptions::parse(&args(&["--hold"])).expect_err("hold must require execute");
        assert!(error.to_string().contains("require --execute"));

        let execute = ParsecVddOptions::parse(&args(&["--execute", "--hold-ms", "1000"]))
            .expect("bounded execution");
        assert!(execute.execute);
        assert_eq!(execute.hold_ms, Some(1000));
    }

    #[test]
    fn display_topology_parse_requires_explicit_confirmation_for_mutation() {
        let query = DisplayTopologyOptions::parse(&args(&["--json"]))
            .expect("query and validation are read-only");
        assert_eq!(query.action, DisplayTopologyAction::Query);
        assert!(query.json);

        let error = DisplayTopologyOptions::parse(&args(&["--apply-extend"]))
            .expect_err("apply requires confirmation");
        assert!(error.to_string().contains("--confirm-display-change"));

        let apply =
            DisplayTopologyOptions::parse(&args(&["--apply-extend", "--confirm-display-change"]))
                .expect("confirmed temporary extend");
        assert_eq!(apply.action, DisplayTopologyAction::ApplyExtend);

        let conflict = DisplayTopologyOptions::parse(&args(&[
            "--apply-extend",
            "--rollback-database",
            "--confirm-display-change",
        ]))
        .expect_err("conflicting mutation actions");
        assert!(conflict.to_string().contains("only one"));
    }

    #[test]
    fn display_topology_rollback_prefers_exact_restore() {
        let database_called = Cell::new(false);
        let result = attempt_display_topology_rollback(
            || Ok(()),
            || {
                database_called.set(true);
                Ok(())
            },
            "exact restore",
        );

        assert_eq!(result, "exact restore succeeded");
        assert!(!database_called.get());
    }

    #[test]
    fn display_topology_rollback_falls_back_to_database() {
        let result = attempt_display_topology_rollback(
            || Err(anyhow::anyhow!("supplied config rejected")),
            || Ok(()),
            "exact restore",
        );

        assert!(result.contains("supplied config rejected"));
        assert!(result.contains("database fallback succeeded"));
    }

    #[test]
    fn display_topology_rollback_reports_both_failures() {
        let result = attempt_display_topology_rollback(
            || Err(anyhow::anyhow!("exact failed")),
            || Err(anyhow::anyhow!("database failed")),
            "exact restore",
        );

        assert!(result.contains("exact failed"));
        assert!(result.contains("database fallback also failed"));
    }
}
