use std::{collections::BTreeSet, process::Command};

use serde::{Deserialize, Serialize};

use crate::{
    DeviceSnapshot, DisplayBounds, DisplayTopologyChangePlan, ProjectConfig, RdsCapabilityReport,
    SeatConfig, WindowsSessionInfo, WindowsUserLoginAccessReport, diagnose_rds_capability,
    enumerate_windows_sessions, evaluate_project_readiness, evaluate_windows_user_login_access,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatSessionBinding {
    pub seat_id: String,
    pub seat_name: String,
    pub configured_windows_user: Option<String>,
    pub session_id: Option<u32>,
    pub matched_user: Option<String>,
    pub session_state: Option<String>,
    pub station_name: Option<String>,
    pub ready_for_process_launch: bool,
    pub ready_for_interactive_workplace: bool,
    pub issue: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatDisplayBinding {
    pub seat_id: String,
    pub seat_name: String,
    pub display_id: Option<String>,
    pub display_bounds: Option<DisplayBounds>,
    pub ready_for_aster_display: bool,
    pub issue: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsterDisplayTopology {
    pub usable_display_count: usize,
    pub displays_without_bounds: Vec<String>,
    pub displays_with_invalid_bounds: Vec<String>,
    pub seat_display_bindings: Vec<SeatDisplayBinding>,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsterSessionPlan {
    pub display_count: usize,
    pub ready_seat_count: usize,
    pub display_topology: Option<AsterDisplayTopology>,
    pub rds_capability: Option<RdsCapabilityReport>,
    pub user_login_access: Option<WindowsUserLoginAccessReport>,
    pub configured_windows_users: Vec<String>,
    pub configured_users_with_sessions: Vec<String>,
    pub configured_users_missing_sessions: Vec<String>,
    pub current_user: Option<String>,
    pub logged_on_users: Vec<String>,
    pub interactive_users: Vec<String>,
    pub windows_sessions: Vec<WindowsSessionInfo>,
    pub seat_session_bindings: Vec<SeatSessionBinding>,
    pub session_probe_source: String,
    pub raw_query_user: Option<String>,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub next_steps: Vec<String>,
}

impl AsterSessionPlan {
    pub fn can_experiment(&self) -> bool {
        self.blockers.is_empty()
    }

    pub fn configured_users_needing_interactive_session(&self) -> Vec<String> {
        let mut users = Vec::new();
        for binding in &self.seat_session_bindings {
            if binding.ready_for_interactive_workplace {
                continue;
            }
            if let Some(user) = binding.configured_windows_user.as_deref() {
                if !user.trim().is_empty()
                    && !users
                        .iter()
                        .any(|existing: &String| existing.eq_ignore_ascii_case(user))
                {
                    users.push(user.to_string());
                }
            }
        }
        users
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AsterReadinessStageId {
    PhysicalDisplays,
    DisplayTopology,
    ReadySeats,
    DistinctWindowsUsers,
    LoggedOnSessions,
    InteractiveSessions,
    SeatSessionBindings,
    RdsPreflight,
    UserLoginAccess,
    SessionHostDryRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsterReadinessStage {
    pub id: AsterReadinessStageId,
    pub ready: bool,
    pub summary: String,
    pub detail: String,
    #[serde(default)]
    pub blockers: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub next_action: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AsterNextActionId {
    SelectSupportedSessionHost,
    ConnectSecondDisplay,
    PrepareDisplayTopology,
    PrepareTwoReadySeats,
    AssignDistinctWindowsUsers,
    LogInSecondWindowsUser,
    ResolveRdsPreflight,
    RunSessionHostDryRun,
    ReadyForLauncherExperiment,
}

pub fn refine_aster_readiness_with_display_topology(
    report: &mut AsterReadinessReport,
    topology_plan: &DisplayTopologyChangePlan,
) {
    if !topology_plan.snapshot.parsec_target_available {
        return;
    }

    let parsec_source = topology_plan
        .snapshot
        .paths
        .iter()
        .find(|path| path.is_parsec_vdd())
        .and_then(|path| path.source_name.as_deref())
        .unwrap_or("Parsec VDD");
    let (detail, next_action, command) = if topology_plan
        .snapshot
        .has_two_non_overlapping_source_rects
    {
        (
            format!(
                "{parsec_source} already provides a second non-overlapping CCD source rectangle. Refresh device discovery and assign the actual source to Seat 2; do not apply extend again."
            ),
            "Run a two-seat setup dry-run to refresh the real display source before saving Seat 2."
                .to_string(),
            "maperlur-agent aster-setup --dry-run".to_string(),
        )
    } else if topology_plan.ready_for_temporary_extend {
        (
                format!(
                    "{parsec_source} is available but does not yet provide a second non-overlapping desktop rectangle. Query/validation is safe in the background; apply extend only after foreground games and capture have stopped."
                ),
                "Run `maperlur-service display-topology --json`; apply a temporary extend only during an operator-approved idle window."
                    .to_string(),
                "maperlur-service display-topology --json".to_string(),
            )
    } else {
        (
            format!(
                "{parsec_source} is available, but the temporary extended-topology plan is blocked: {}",
                topology_plan.blockers.join("; ")
            ),
            "Run `maperlur-service display-topology --json` and resolve its blockers.".to_string(),
            "maperlur-service display-topology --json".to_string(),
        )
    };

    for stage in &mut report.stages {
        if matches!(
            stage.id,
            AsterReadinessStageId::PhysicalDisplays | AsterReadinessStageId::DisplayTopology
        ) && !stage.ready
        {
            if !stage.warnings.iter().any(|warning| warning == &detail) {
                stage.warnings.push(detail.clone());
            }
            stage.next_action = Some(next_action.clone());
        }
    }

    if report
        .recommended_next_action
        .as_ref()
        .is_some_and(|action| action.id == AsterNextActionId::ConnectSecondDisplay)
    {
        report.recommended_next_action = Some(AsterNextAction {
            id: AsterNextActionId::PrepareDisplayTopology,
            title: "Prepare the Parsec extended display".to_string(),
            detail,
            command: Some(command),
        });
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsterNextAction {
    pub id: AsterNextActionId,
    pub title: String,
    pub detail: String,
    #[serde(default)]
    pub command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsterReadinessReport {
    pub ready_for_session_host_dry_run: bool,
    pub ready_for_launcher_experiment: bool,
    pub completed_stage_count: usize,
    pub total_stage_count: usize,
    pub stages: Vec<AsterReadinessStage>,
    pub recommended_next_action: Option<AsterNextAction>,
}

pub fn build_aster_readiness_report(plan: &AsterSessionPlan) -> AsterReadinessReport {
    let display_topology_ready = plan
        .display_topology
        .as_ref()
        .is_some_and(|topology| topology.usable_display_count >= 2 && topology.issues.is_empty());
    let ready_seat_ready = plan.ready_seat_count >= 2;
    let distinct_user_ready = plan.configured_windows_users.len() >= 2;
    let logged_on_ready =
        plan.logged_on_users.len() >= 2 && plan.configured_users_missing_sessions.is_empty();
    let interactive_ready = plan.interactive_users.len() >= 2;
    let seat_session_ready = !plan.seat_session_bindings.is_empty()
        && plan
            .seat_session_bindings
            .iter()
            .filter(|binding| binding.ready_for_interactive_workplace)
            .count()
            >= 2;
    let rdp_alternative_ready = plan
        .rds_capability
        .as_ref()
        .is_none_or(RdsCapabilityReport::can_attempt_session_launch);
    let user_access_ready = plan.user_login_access.as_ref().is_none_or(|report| {
        report
            .users
            .iter()
            .all(|user| user.local_user_enabled != Some(false))
    });
    let ready_for_session_host_dry_run = display_topology_ready
        && ready_seat_ready
        && distinct_user_ready
        && logged_on_ready
        && interactive_ready
        && seat_session_ready;
    let ready_for_launcher_experiment = ready_for_session_host_dry_run && user_access_ready;

    let mut stages = Vec::new();
    stages.push(AsterReadinessStage {
        id: AsterReadinessStageId::PhysicalDisplays,
        ready: plan.display_count >= 2,
        summary: "two physical displays".to_string(),
        detail: format!(
            "{} physical display(s) detected; ASTER-like local seats need at least 2.",
            plan.display_count
        ),
        blockers: (plan.display_count < 2)
            .then(|| "Aster-like mode needs at least two physical displays.".to_string())
            .into_iter()
            .collect(),
        warnings: Vec::new(),
        next_action: (plan.display_count < 2).then(|| {
            "Connect a second monitor and enable extended desktop mode in Windows.".to_string()
        }),
    });

    let (topology_detail, topology_blockers, topology_warnings) =
        display_topology_readiness(plan.display_topology.as_ref());
    stages.push(AsterReadinessStage {
        id: AsterReadinessStageId::DisplayTopology,
        ready: display_topology_ready,
        summary: "two usable non-overlapping display rectangles".to_string(),
        detail: topology_detail,
        blockers: topology_blockers,
        warnings: topology_warnings,
        next_action: (!display_topology_ready).then(|| {
            "Assign different extended-display rectangles to Seat 1 and Seat 2.".to_string()
        }),
    });

    stages.push(AsterReadinessStage {
        id: AsterReadinessStageId::ReadySeats,
        ready: ready_seat_ready,
        summary: "two ready MaperLur seats".to_string(),
        detail: format!(
            "{} ready seat(s) have keyboard, mouse, display, audio, and launch command assignments.",
            plan.ready_seat_count
        ),
        blockers: (!ready_seat_ready)
            .then(|| "Configure at least two ready seats with keyboard, mouse, display, audio, and launch command.".to_string())
            .into_iter()
            .collect(),
        warnings: Vec::new(),
        next_action: (!ready_seat_ready)
            .then(|| "Use Capture 2 seats and assign display/audio/launch command for both seats.".to_string()),
    });

    stages.push(AsterReadinessStage {
        id: AsterReadinessStageId::DistinctWindowsUsers,
        ready: distinct_user_ready,
        summary: "two distinct configured Windows users".to_string(),
        detail: format!(
            "Configured Windows users: {}.",
            format_readiness_list(&plan.configured_windows_users)
        ),
        blockers: (!distinct_user_ready)
            .then(|| "Assign two distinct Windows users to the seats.".to_string())
            .into_iter()
            .collect(),
        warnings: Vec::new(),
        next_action: (!distinct_user_ready).then(|| {
            "Fill the Windows 用户 field for both seats with different accounts.".to_string()
        }),
    });

    stages.push(AsterReadinessStage {
        id: AsterReadinessStageId::LoggedOnSessions,
        ready: logged_on_ready,
        summary: "configured users have logged-on sessions".to_string(),
        detail: format!(
            "Logged-on users: {}; configured users missing sessions: {}.",
            format_readiness_list(&plan.logged_on_users),
            format_readiness_list(&plan.configured_users_missing_sessions)
        ),
        blockers: session_missing_blockers(plan),
        warnings: Vec::new(),
        next_action: (!logged_on_ready).then(|| {
            "Log in the second configured Windows user through a policy-supported session path."
                .to_string()
        }),
    });

    stages.push(AsterReadinessStage {
        id: AsterReadinessStageId::InteractiveSessions,
        ready: interactive_ready,
        summary: "two active or connected user sessions".to_string(),
        detail: format!(
            "Active/connected users from {}: {}.",
            plan.session_probe_source,
            format_readiness_list(&plan.interactive_users)
        ),
        blockers: (!interactive_ready)
            .then(|| {
                "At least two logged-in Windows users must be active or connected sessions."
                    .to_string()
            })
            .into_iter()
            .collect(),
        warnings: Vec::new(),
        next_action: (!interactive_ready).then(|| {
            "Keep both Windows users active/connected before running the session-host dry run."
                .to_string()
        }),
    });

    let unready_bindings: Vec<String> = plan
        .seat_session_bindings
        .iter()
        .filter(|binding| !binding.ready_for_interactive_workplace)
        .map(|binding| binding.seat_name.clone())
        .collect();
    stages.push(AsterReadinessStage {
        id: AsterReadinessStageId::SeatSessionBindings,
        ready: seat_session_ready,
        summary: "seat-to-Windows-session bindings".to_string(),
        detail: format!(
            "{} seat(s) are matched to active/connected Windows sessions.",
            plan.seat_session_bindings
                .iter()
                .filter(|binding| binding.ready_for_interactive_workplace)
                .count()
        ),
        blockers: if unready_bindings.is_empty() {
            Vec::new()
        } else {
            vec![format!(
                "Seats without an active/connected Windows session binding: {}.",
                unready_bindings.join(", ")
            )]
        },
        warnings: Vec::new(),
        next_action: (!seat_session_ready).then(|| {
            "Run sessions/aster-plan again after both configured users are logged in.".to_string()
        }),
    });

    let (rds_detail, rds_blockers, rds_warnings) = rds_readiness(plan.rds_capability.as_ref());
    stages.push(AsterReadinessStage {
        id: AsterReadinessStageId::RdsPreflight,
        ready: rdp_alternative_ready,
        summary: "optional RDP/RDS route preflight".to_string(),
        detail: rds_detail,
        blockers: rds_blockers,
        warnings: rds_warnings,
        next_action: (!rdp_alternative_ready).then(|| {
            plan.rds_capability
                .as_ref()
                .filter(|report| {
                    !report
                        .concurrent_session_host
                        .eligible_for_rdp_concurrent_session_path
                })
                .map(|_| {
                    "Select a supported concurrent-session route: Windows Server RDS, Azure Virtual Desktop multi-session, or separate properly licensed Windows VMs."
                        .to_string()
                })
                .unwrap_or_else(|| {
                    "Run `maperlur-agent rds-diagnostics` and resolve service/policy blockers."
                        .to_string()
                })
        }),
    });

    let (access_detail, access_blockers, access_warnings) =
        user_access_readiness(plan.user_login_access.as_ref());
    stages.push(AsterReadinessStage {
        id: AsterReadinessStageId::UserLoginAccess,
        ready: user_access_ready,
        summary: "configured local account availability".to_string(),
        detail: access_detail,
        blockers: access_blockers,
        warnings: access_warnings,
        next_action: (!user_access_ready).then(|| {
            "Enable the configured local accounts; RDP group membership is required only when the optional RDP route is selected.".to_string()
        }),
    });

    stages.push(AsterReadinessStage {
        id: AsterReadinessStageId::SessionHostDryRun,
        ready: ready_for_session_host_dry_run,
        summary: "service-side session host dry run".to_string(),
        detail: if ready_for_session_host_dry_run {
            "The current plan is ready for `maperlur-service launch-session-hosts` dry-run verification.".to_string()
        } else {
            "The service-side dry run should wait until display, seat, user, and existing-session stages are ready; RDP is only an optional way to create those sessions.".to_string()
        },
        blockers: (!ready_for_session_host_dry_run)
            .then(|| "ASTER prerequisites are not ready for session-host dry run.".to_string())
            .into_iter()
            .collect(),
        warnings: Vec::new(),
        next_action: ready_for_session_host_dry_run
            .then(|| "Run `maperlur-service launch-session-hosts --config <path>` before installing any service.".to_string()),
    });

    let completed_stage_count = stages.iter().filter(|stage| stage.ready).count();
    let total_stage_count = stages.len();
    let recommended_next_action = recommended_aster_next_action(
        plan,
        ready_for_session_host_dry_run,
        ready_for_launcher_experiment,
    );

    AsterReadinessReport {
        ready_for_session_host_dry_run,
        ready_for_launcher_experiment,
        completed_stage_count,
        total_stage_count,
        stages,
        recommended_next_action,
    }
}

pub fn build_aster_session_plan(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
) -> AsterSessionPlan {
    let readiness = evaluate_project_readiness(config, snapshot);
    let configured_windows_users = configured_windows_users(config);
    let current_user = current_windows_user();
    let windows_sessions = enumerate_windows_sessions();
    let seat_session_bindings = seat_session_bindings(config, &windows_sessions);
    let display_topology = build_display_topology(config, snapshot);
    let (logged_on_users, interactive_users, raw_query_user, session_probe_source) =
        if windows_sessions.is_empty() {
            let raw_query_user = query_user_output();
            let logged_on_users = raw_query_user
                .as_deref()
                .map(parse_query_user_users)
                .unwrap_or_default();
            (
                logged_on_users.clone(),
                logged_on_users,
                raw_query_user,
                "query-user-fallback".to_string(),
            )
        } else {
            (
                session_users(&windows_sessions, true),
                session_users(&windows_sessions, false),
                None,
                "wtsapi32".to_string(),
            )
        };

    build_aster_session_plan_from_parts(
        snapshot.displays.len(),
        readiness.ready_count(),
        seat_session_bindings,
        Some(display_topology),
        Some(diagnose_rds_capability()),
        Some(evaluate_windows_user_login_access(
            &configured_windows_users,
        )),
        configured_windows_users,
        current_user,
        logged_on_users,
        interactive_users,
        windows_sessions,
        session_probe_source,
        raw_query_user,
    )
}

pub fn build_aster_session_plan_from_parts(
    display_count: usize,
    ready_seat_count: usize,
    seat_session_bindings: Vec<SeatSessionBinding>,
    display_topology: Option<AsterDisplayTopology>,
    rds_capability: Option<RdsCapabilityReport>,
    user_login_access: Option<WindowsUserLoginAccessReport>,
    configured_windows_users: Vec<String>,
    current_user: Option<String>,
    logged_on_users: Vec<String>,
    interactive_users: Vec<String>,
    windows_sessions: Vec<WindowsSessionInfo>,
    session_probe_source: String,
    raw_query_user: Option<String>,
) -> AsterSessionPlan {
    let configured_users_with_sessions =
        configured_users_with_sessions(&configured_windows_users, &logged_on_users);
    let configured_users_missing_sessions: Vec<String> = configured_windows_users
        .iter()
        .filter(|user| !user_matches_any(user, &logged_on_users))
        .cloned()
        .collect();
    let unbound_seats: Vec<String> = seat_session_bindings
        .iter()
        .filter(|binding| !binding.ready_for_interactive_workplace)
        .map(|binding| binding.seat_name.clone())
        .collect();

    let mut blockers = Vec::new();
    if display_count < 2 {
        blockers.push("Aster-like mode needs at least two physical displays.".to_string());
    }
    if let Some(topology) = &display_topology {
        if topology.usable_display_count < 2 {
            blockers.push(
                "Aster-like mode needs at least two usable extended display rectangles."
                    .to_string(),
            );
        }
        for issue in &topology.issues {
            blockers.push(format!("Display topology blocked: {issue}"));
        }
    }
    if ready_seat_count < 2 {
        blockers.push("Configure at least two ready seats with keyboard, mouse, display, audio, and launch command.".to_string());
    }
    if configured_windows_users.len() < 2 {
        blockers.push("Assign two distinct Windows users to the seats.".to_string());
    }
    if logged_on_users.len() < 2 {
        blockers.push("Log in a second Windows user/session before attempting real multi-user desktop isolation.".to_string());
    }
    if interactive_users.len() < 2 {
        blockers.push(
            "At least two logged-in Windows users must be active or connected sessions."
                .to_string(),
        );
    }
    if !configured_users_missing_sessions.is_empty() {
        blockers.push(format!(
            "Configured Windows users without a matching session: {}.",
            configured_users_missing_sessions.join(", ")
        ));
    }
    if !unbound_seats.is_empty() {
        blockers.push(format!(
            "Seats without an active/connected Windows session binding: {}.",
            unbound_seats.join(", ")
        ));
    }
    let mut warnings = Vec::new();
    if let Some(report) = &rds_capability {
        for blocker in &report.blockers {
            warnings.push(format!("Optional RDP route blocked: {blocker}"));
        }
        for warning in &report.warnings {
            warnings.push(format!("RDS/session warning: {warning}"));
        }
    }
    if let Some(report) = &user_login_access {
        if let Some(error) = &report.group_probe_error {
            warnings.push(format!("Windows user access warning: {error}"));
        }
        for user in &report.users {
            if let Some(issue) = &user.issue {
                warnings.push(format!("Windows user access warning: {issue}"));
            }
        }
    }

    let mut next_steps = vec![
        "Create or choose a second Windows user account.".to_string(),
        "Start that user's local workplace through MaperLur's native multiseat route once implemented; RDS/multi-session or a VM-backed seat remains an optional alternative.".to_string(),
        "Assign each seat a different display, keyboard, mouse, audio endpoint, and Windows user.".to_string(),
        "Use this plan to verify prerequisites before adding privileged service/session launch code.".to_string(),
    ];
    if rds_capability.as_ref().is_some_and(|report| {
        !report
            .concurrent_session_host
            .eligible_for_rdp_concurrent_session_path
    }) {
        next_steps.insert(
            0,
            "The local RDP alternative is unavailable on this host; continue the native local multiseat work or select Windows Server RDS, AVD multi-session, or licensed VMs only if using the RDP/VM alternative."
                .to_string(),
        );
    } else if rds_capability
        .as_ref()
        .is_some_and(|report| !report.blockers.is_empty() || !report.warnings.is_empty())
    {
        next_steps.insert(
            1,
            "Run `maperlur-agent rds-diagnostics` and resolve RDS/session service blockers before attempting LocalSystem session launch.".to_string(),
        );
    }

    AsterSessionPlan {
        display_count,
        ready_seat_count,
        display_topology,
        rds_capability,
        user_login_access,
        configured_windows_users,
        configured_users_with_sessions,
        configured_users_missing_sessions,
        current_user,
        logged_on_users,
        interactive_users,
        windows_sessions,
        seat_session_bindings,
        session_probe_source,
        raw_query_user,
        blockers,
        warnings,
        next_steps,
    }
}

fn display_topology_readiness(
    topology: Option<&AsterDisplayTopology>,
) -> (String, Vec<String>, Vec<String>) {
    let Some(topology) = topology else {
        return (
            "Display topology was not probed.".to_string(),
            Vec::new(),
            vec!["Display topology evidence is missing.".to_string()],
        );
    };

    let mut blockers = Vec::new();
    if topology.usable_display_count < 2 {
        blockers.push(
            "Aster-like mode needs at least two usable extended display rectangles.".to_string(),
        );
    }
    blockers.extend(
        topology
            .issues
            .iter()
            .map(|issue| format!("Display topology blocked: {issue}")),
    );

    let mut warnings = Vec::new();
    if !topology.displays_without_bounds.is_empty() {
        warnings.push(format!(
            "Displays without bounds: {}.",
            topology.displays_without_bounds.join(", ")
        ));
    }
    if !topology.displays_with_invalid_bounds.is_empty() {
        warnings.push(format!(
            "Displays with invalid bounds: {}.",
            topology.displays_with_invalid_bounds.join(", ")
        ));
    }

    (
        format!(
            "{} usable display rectangle(s); {} seat display binding(s).",
            topology.usable_display_count,
            topology.seat_display_bindings.len()
        ),
        blockers,
        warnings,
    )
}

fn session_missing_blockers(plan: &AsterSessionPlan) -> Vec<String> {
    let mut blockers = Vec::new();
    if plan.logged_on_users.len() < 2 {
        blockers.push(
            "Log in a second Windows user/session before attempting real multi-user desktop isolation."
                .to_string(),
        );
    }
    if !plan.configured_users_missing_sessions.is_empty() {
        blockers.push(format!(
            "Configured Windows users without a matching session: {}.",
            plan.configured_users_missing_sessions.join(", ")
        ));
    }
    blockers
}

fn rds_readiness(report: Option<&RdsCapabilityReport>) -> (String, Vec<String>, Vec<String>) {
    let Some(report) = report else {
        return (
            "RDS/session preflight was not probed.".to_string(),
            Vec::new(),
            vec!["RDS/session evidence is missing.".to_string()],
        );
    };

    (
        format!(
            "Host={:?}; {} TermService={}, RDP allowed={}, port={}, listener={}, firewall={}.",
            report.concurrent_session_host.kind,
            report.concurrent_session_host.summary,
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
        ),
        report
            .blockers
            .iter()
            .map(|blocker| format!("RDS/session preflight blocked: {blocker}"))
            .collect(),
        report
            .warnings
            .iter()
            .map(|warning| format!("RDS/session warning: {warning}"))
            .collect(),
    )
}

fn user_access_readiness(
    report: Option<&WindowsUserLoginAccessReport>,
) -> (String, Vec<String>, Vec<String>) {
    let Some(report) = report else {
        return (
            "Configured user login access was not probed.".to_string(),
            Vec::new(),
            vec!["Windows user access evidence is missing.".to_string()],
        );
    };

    let mut blockers = Vec::new();
    let mut warnings = Vec::new();
    if let Some(error) = &report.group_probe_error {
        warnings.push(format!(
            "Optional RDP group membership probe failed: {error}"
        ));
    }
    for user in &report.users {
        if user.local_user_enabled == Some(false) {
            blockers.push(format!(
                "Configured Windows user '{}' is disabled.",
                user.configured_user
            ));
        }
        if user.can_remote_desktop_logon == Some(false) {
            warnings.push(format!(
                "Configured Windows user '{}' is not ready for the optional RDP login route; this does not block native local logon.",
                user.configured_user
            ));
        }
        if let Some(issue) = &user.issue {
            warnings.push(format!("Windows user access warning: {issue}"));
        }
    }

    (
        format!("{} configured user(s) checked.", report.users.len()),
        blockers,
        warnings,
    )
}

fn recommended_aster_next_action(
    plan: &AsterSessionPlan,
    ready_for_session_host_dry_run: bool,
    ready_for_launcher_experiment: bool,
) -> Option<AsterNextAction> {
    if plan.display_count < 2
        || plan.display_topology.as_ref().is_some_and(|topology| {
            topology.usable_display_count < 2 || !topology.issues.is_empty()
        })
    {
        return Some(AsterNextAction {
            id: AsterNextActionId::ConnectSecondDisplay,
            title: "Connect and assign two displays".to_string(),
            detail: "Connect a second monitor, use Windows extended desktop mode, then assign different displays to Seat 1 and Seat 2.".to_string(),
            command: Some("maperlur-agent aster-plan".to_string()),
        });
    }
    if plan.ready_seat_count < 2 {
        return Some(AsterNextAction {
            id: AsterNextActionId::PrepareTwoReadySeats,
            title: "Prepare two ready seats".to_string(),
            detail: "Use Capture 2 seats in the GUI, then assign display, audio, and launch command for both seats.".to_string(),
            command: Some("maperlur-agent aster-setup".to_string()),
        });
    }
    if plan.configured_windows_users.len() < 2 {
        return Some(AsterNextAction {
            id: AsterNextActionId::AssignDistinctWindowsUsers,
            title: "Assign two Windows users".to_string(),
            detail:
                "Fill the Windows 用户 field for both seats with two different Windows accounts."
                    .to_string(),
            command: Some("maperlur-agent users".to_string()),
        });
    }
    if plan.logged_on_users.len() < 2
        || !plan.configured_users_missing_sessions.is_empty()
        || plan.interactive_users.len() < 2
        || plan
            .seat_session_bindings
            .iter()
            .filter(|binding| binding.ready_for_interactive_workplace)
            .count()
            < 2
    {
        return Some(AsterNextAction {
            id: AsterNextActionId::LogInSecondWindowsUser,
            title: "Log in the second Windows user".to_string(),
            detail: "Create a real second Windows workplace/session. The primary target is MaperLur's native local multiseat mechanism, which is not implemented yet; RDS/multi-session or a licensed VM is an optional alternative.".to_string(),
            command: Some("maperlur-agent sessions".to_string()),
        });
    }
    if ready_for_session_host_dry_run && !ready_for_launcher_experiment {
        return Some(AsterNextAction {
            id: AsterNextActionId::RunSessionHostDryRun,
            title: "Run session host dry-run".to_string(),
            detail: "Verify the service-side seat-to-session launch candidates before installing or starting any LocalSystem service.".to_string(),
            command: Some("maperlur-service launch-session-hosts".to_string()),
        });
    }
    if ready_for_launcher_experiment {
        return Some(AsterNextAction {
            id: AsterNextActionId::ReadyForLauncherExperiment,
            title: "Ready for explicit launcher experiment".to_string(),
            detail: "The prerequisites are ready for an explicit LocalSystem session-launch experiment after reviewing the dry-run.".to_string(),
            command: Some("maperlur-service install-session-launcher --dry-run".to_string()),
        });
    }

    None
}

fn format_readiness_list(values: &[String]) -> String {
    if values.is_empty() {
        "<none>".to_string()
    } else {
        values.join(", ")
    }
}

fn configured_windows_users(config: &ProjectConfig) -> Vec<String> {
    let users: BTreeSet<String> = config
        .seats
        .iter()
        .filter(|seat| seat.enabled)
        .filter_map(|seat| seat.windows_user.as_deref())
        .map(str::trim)
        .filter(|user| !user.is_empty())
        .map(str::to_string)
        .collect();
    users.into_iter().collect()
}

fn build_display_topology(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
) -> AsterDisplayTopology {
    let displays_without_bounds: Vec<String> = snapshot
        .displays
        .iter()
        .filter(|display| display.display_bounds.is_none())
        .map(|display| display.name.clone())
        .collect();
    let displays_with_invalid_bounds: Vec<String> = snapshot
        .displays
        .iter()
        .filter_map(|display| {
            let bounds = display.display_bounds?;
            (!bounds_are_usable(bounds)).then(|| display.name.clone())
        })
        .collect();
    let usable_display_count = snapshot
        .displays
        .iter()
        .filter_map(|display| display.display_bounds)
        .filter(|bounds| bounds_are_usable(*bounds))
        .count();

    let mut seat_display_bindings: Vec<SeatDisplayBinding> = config
        .seats
        .iter()
        .filter(|seat| seat.enabled)
        .map(|seat| seat_display_binding(seat, snapshot))
        .collect();

    let mut issues = Vec::new();
    let unready_seats: Vec<String> = seat_display_bindings
        .iter()
        .filter(|binding| !binding.ready_for_aster_display)
        .map(|binding| binding.seat_name.clone())
        .collect();
    if !unready_seats.is_empty() {
        issues.push(format!(
            "Seats without a usable assigned display rectangle: {}.",
            unready_seats.join(", ")
        ));
    }

    for left_index in 0..seat_display_bindings.len() {
        for right_index in (left_index + 1)..seat_display_bindings.len() {
            let left = &seat_display_bindings[left_index];
            let right = &seat_display_bindings[right_index];
            let (Some(left_bounds), Some(right_bounds)) =
                (left.display_bounds, right.display_bounds)
            else {
                continue;
            };
            if bounds_overlap(left_bounds, right_bounds) {
                issues.push(format!(
                    "Seat displays overlap or appear mirrored: {} and {}.",
                    left.seat_name, right.seat_name
                ));
                seat_display_bindings[left_index].ready_for_aster_display = false;
                seat_display_bindings[right_index].ready_for_aster_display = false;
            }
        }
    }

    AsterDisplayTopology {
        usable_display_count,
        displays_without_bounds,
        displays_with_invalid_bounds,
        seat_display_bindings,
        issues,
    }
}

fn seat_display_binding(seat: &SeatConfig, snapshot: &DeviceSnapshot) -> SeatDisplayBinding {
    let Some(display_id) = seat.display_id.as_deref() else {
        return SeatDisplayBinding {
            seat_id: seat.id.clone(),
            seat_name: seat.name.clone(),
            display_id: None,
            display_bounds: None,
            ready_for_aster_display: false,
            issue: Some("Seat has no display assigned.".to_string()),
        };
    };
    let display_id_text = display_id.to_string();

    let Some(display) = snapshot
        .displays
        .iter()
        .find(|display| display.id == display_id)
    else {
        return SeatDisplayBinding {
            seat_id: seat.id.clone(),
            seat_name: seat.name.clone(),
            display_id: Some(display_id_text.clone()),
            display_bounds: None,
            ready_for_aster_display: false,
            issue: Some(format!("Assigned display '{display_id_text}' is missing.")),
        };
    };

    let Some(bounds) = display.display_bounds else {
        return SeatDisplayBinding {
            seat_id: seat.id.clone(),
            seat_name: seat.name.clone(),
            display_id: Some(display_id_text.clone()),
            display_bounds: None,
            ready_for_aster_display: false,
            issue: Some(format!(
                "Assigned display '{display_id_text}' has no bounds."
            )),
        };
    };
    if !bounds_are_usable(bounds) {
        return SeatDisplayBinding {
            seat_id: seat.id.clone(),
            seat_name: seat.name.clone(),
            display_id: Some(display_id_text.clone()),
            display_bounds: Some(bounds),
            ready_for_aster_display: false,
            issue: Some(format!(
                "Assigned display '{display_id_text}' has invalid bounds {}x{}.",
                bounds.width, bounds.height
            )),
        };
    }

    SeatDisplayBinding {
        seat_id: seat.id.clone(),
        seat_name: seat.name.clone(),
        display_id: Some(display_id_text),
        display_bounds: Some(bounds),
        ready_for_aster_display: true,
        issue: None,
    }
}

fn bounds_are_usable(bounds: DisplayBounds) -> bool {
    bounds.width > 0 && bounds.height > 0
}

fn bounds_overlap(left: DisplayBounds, right: DisplayBounds) -> bool {
    let left_right = left.x.saturating_add(left.width);
    let right_right = right.x.saturating_add(right.width);
    let left_bottom = left.y.saturating_add(left.height);
    let right_bottom = right.y.saturating_add(right.height);

    left.x < right_right && right.x < left_right && left.y < right_bottom && right.y < left_bottom
}

fn seat_session_bindings(
    config: &ProjectConfig,
    sessions: &[WindowsSessionInfo],
) -> Vec<SeatSessionBinding> {
    config
        .seats
        .iter()
        .filter(|seat| seat.enabled)
        .map(|seat| seat_session_binding(seat, sessions))
        .collect()
}

fn seat_session_binding(seat: &SeatConfig, sessions: &[WindowsSessionInfo]) -> SeatSessionBinding {
    let configured_windows_user = seat
        .windows_user
        .as_deref()
        .map(str::trim)
        .filter(|user| !user.is_empty())
        .map(str::to_string);
    let Some(configured_user) = configured_windows_user.as_deref() else {
        return SeatSessionBinding {
            seat_id: seat.id.clone(),
            seat_name: seat.name.clone(),
            configured_windows_user,
            session_id: None,
            matched_user: None,
            session_state: None,
            station_name: None,
            ready_for_process_launch: false,
            ready_for_interactive_workplace: false,
            issue: Some("Seat has no Windows user assigned.".to_string()),
        };
    };
    let configured_user_text = configured_user.to_string();

    let matching_session = sessions
        .iter()
        .filter(|session| session.state.is_logged_on())
        .filter(|session| {
            session
                .qualified_user()
                .as_deref()
                .is_some_and(|session_user| users_match(&configured_user_text, session_user))
        })
        .min_by_key(|session| !session.state.is_interactive_candidate());

    match matching_session {
        Some(session) => {
            let ready_for_interactive_workplace = session.state.is_interactive_candidate();
            SeatSessionBinding {
                seat_id: seat.id.clone(),
                seat_name: seat.name.clone(),
                configured_windows_user,
                session_id: Some(session.session_id),
                matched_user: session.qualified_user(),
                session_state: Some(session.state.label().to_string()),
                station_name: session.station_name.clone(),
                ready_for_process_launch: true,
                ready_for_interactive_workplace,
                issue: (!ready_for_interactive_workplace).then(|| {
                    format!(
                        "Windows user is logged on in a {} session. LocalSystem process staging is possible, but this is not an active/connected visible workplace.",
                        session.state.label()
                    )
                }),
            }
        }
        None => SeatSessionBinding {
            seat_id: seat.id.clone(),
            seat_name: seat.name.clone(),
            configured_windows_user,
            session_id: None,
            matched_user: None,
            session_state: None,
            station_name: None,
            ready_for_process_launch: false,
            ready_for_interactive_workplace: false,
            issue: Some(format!(
                "No active/connected Windows session matched {configured_user_text}."
            )),
        },
    }
}

fn session_users(sessions: &[WindowsSessionInfo], include_disconnected: bool) -> Vec<String> {
    let users: BTreeSet<String> = sessions
        .iter()
        .filter(|session| {
            if include_disconnected {
                session.state.is_logged_on()
            } else {
                session.state.is_interactive_candidate()
            }
        })
        .filter_map(WindowsSessionInfo::qualified_user)
        .collect();
    users.into_iter().collect()
}

fn configured_users_with_sessions(configured: &[String], logged_on: &[String]) -> Vec<String> {
    configured
        .iter()
        .filter(|user| user_matches_any(user, logged_on))
        .cloned()
        .collect()
}

fn user_matches_any(configured_user: &str, logged_on: &[String]) -> bool {
    logged_on
        .iter()
        .any(|logged_on_user| users_match(configured_user, logged_on_user))
}

fn users_match(left: &str, right: &str) -> bool {
    let left = left.trim();
    let right = right.trim();
    if left.eq_ignore_ascii_case(right) {
        return true;
    }

    user_leaf(left).eq_ignore_ascii_case(user_leaf(right))
}

fn user_leaf(value: &str) -> &str {
    value
        .rsplit_once('\\')
        .map(|(_, user)| user)
        .unwrap_or(value)
}

fn current_windows_user() -> Option<String> {
    let username = std::env::var("USERNAME").ok()?;
    let domain = std::env::var("USERDOMAIN").ok();
    Some(match domain {
        Some(domain) if !domain.trim().is_empty() => format!("{domain}\\{username}"),
        _ => username,
    })
}

fn query_user_output() -> Option<String> {
    let output = Command::new("cmd")
        .args(["/C", "query user"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).to_string())
}

pub fn parse_query_user_users(value: &str) -> Vec<String> {
    let users: BTreeSet<String> = value
        .lines()
        .skip(1)
        .filter_map(|line| line.split_whitespace().next())
        .map(|user| user.trim_start_matches('>').to_string())
        .filter(|user| !user.is_empty())
        .collect();
    users.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use crate::{
        DeviceInfo, DeviceKind, DeviceSnapshot, DisplayBounds, DisplayPathSnapshot,
        DisplaySourceRect, DisplayTopologySnapshot, DisplayTopologyValidation, ProjectConfig,
        RdsCapabilityReport, WindowsSessionInfo, WindowsSessionState, WindowsUserLoginAccess,
        WindowsUserLoginAccessReport, assess_concurrent_session_host,
        build_display_topology_change_plan,
    };

    use super::{
        AsterNextActionId, SeatSessionBinding, build_aster_readiness_report,
        build_aster_session_plan_from_parts, build_display_topology, parse_query_user_users,
        refine_aster_readiness_with_display_topology, seat_session_bindings, users_match,
    };

    #[test]
    fn query_user_parser_reads_users() {
        let users = parse_query_user_users(
            " USERNAME              SESSIONNAME        ID  STATE   IDLE TIME  LOGON TIME\n\
             >alice                 console             1  Active      none   7/4/2026\n\
              bob                   rdp-tcp#1           2  Active      none   7/4/2026\n",
        );

        assert_eq!(users, vec!["alice".to_string(), "bob".to_string()]);
    }

    #[test]
    fn aster_plan_requires_two_displays_users_and_sessions() {
        let plan = build_aster_session_plan_from_parts(
            1,
            1,
            Vec::new(),
            None,
            None,
            None,
            vec!["alice".to_string()],
            Some("DESKTOP\\alice".to_string()),
            vec!["alice".to_string()],
            vec!["alice".to_string()],
            Vec::new(),
            "test".to_string(),
            None,
        );

        assert!(!plan.can_experiment());
        assert_eq!(plan.blockers.len(), 5);
    }

    #[test]
    fn aster_plan_reports_configured_users_without_sessions() {
        let plan = build_aster_session_plan_from_parts(
            2,
            2,
            Vec::new(),
            None,
            None,
            None,
            vec!["alice".to_string(), "bob".to_string()],
            Some("DESKTOP\\alice".to_string()),
            vec!["DESKTOP\\alice".to_string(), "carol".to_string()],
            vec!["DESKTOP\\alice".to_string(), "carol".to_string()],
            Vec::new(),
            "test".to_string(),
            None,
        );

        assert_eq!(
            plan.configured_users_missing_sessions,
            vec!["bob".to_string()]
        );
        assert!(!plan.can_experiment());
    }

    #[test]
    fn aster_plan_is_experiment_ready_when_prerequisites_exist() {
        let plan = build_aster_session_plan_from_parts(
            2,
            2,
            vec![
                ready_binding("seat-1", "Seat 1", "alice", 1),
                ready_binding("seat-2", "Seat 2", "bob", 2),
            ],
            None,
            None,
            None,
            vec!["alice".to_string(), "bob".to_string()],
            Some("DESKTOP\\alice".to_string()),
            vec!["DESKTOP\\alice".to_string(), "DESKTOP\\bob".to_string()],
            vec!["DESKTOP\\alice".to_string(), "DESKTOP\\bob".to_string()],
            vec![
                WindowsSessionInfo {
                    session_id: 1,
                    user: Some("alice".to_string()),
                    domain: Some("DESKTOP".to_string()),
                    station_name: Some("console".to_string()),
                    state: WindowsSessionState::Active,
                },
                WindowsSessionInfo {
                    session_id: 2,
                    user: Some("bob".to_string()),
                    domain: Some("DESKTOP".to_string()),
                    station_name: Some("rdp-tcp#1".to_string()),
                    state: WindowsSessionState::Active,
                },
            ],
            "test".to_string(),
            None,
        );

        assert!(plan.can_experiment());
    }

    #[test]
    fn aster_readiness_recommends_second_display_first() {
        let plan = build_aster_session_plan_from_parts(
            1,
            0,
            Vec::new(),
            None,
            None,
            None,
            Vec::new(),
            Some("DESKTOP\\alice".to_string()),
            vec!["DESKTOP\\alice".to_string()],
            vec!["DESKTOP\\alice".to_string()],
            Vec::new(),
            "test".to_string(),
            None,
        );

        let report = build_aster_readiness_report(&plan);

        assert!(!report.ready_for_session_host_dry_run);
        assert_eq!(
            report
                .recommended_next_action
                .as_ref()
                .map(|action| action.id),
            Some(AsterNextActionId::ConnectSecondDisplay)
        );
        assert!(report.completed_stage_count < report.total_stage_count);
    }

    #[test]
    fn aster_readiness_recommends_parsec_topology_when_target_is_cloned() {
        let plan = build_aster_session_plan_from_parts(
            1,
            0,
            Vec::new(),
            None,
            None,
            None,
            Vec::new(),
            Some("DESKTOP\\alice".to_string()),
            vec!["DESKTOP\\alice".to_string()],
            vec!["DESKTOP\\alice".to_string()],
            Vec::new(),
            "test".to_string(),
            None,
        );
        let source_rect = Some(DisplaySourceRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        });
        let topology_plan = build_display_topology_change_plan(
            DisplayTopologySnapshot::from_paths(vec![
                DisplayPathSnapshot {
                    source_name: Some(r"\\.\DISPLAY1".to_string()),
                    target_friendly_name: Some("Internal Display".to_string()),
                    target_device_path: None,
                    adapter_low_part: 1,
                    adapter_high_part: 0,
                    source_id: 0,
                    target_id: 0,
                    source_rect: source_rect.clone(),
                    active: true,
                    target_available: true,
                    indirect_virtual: false,
                    refresh_hz: Some(60.0),
                },
                DisplayPathSnapshot {
                    source_name: Some(r"\\.\DISPLAY22".to_string()),
                    target_friendly_name: Some("ParsecVDA".to_string()),
                    target_device_path: Some("DISPLAY#PSCCDD0".to_string()),
                    adapter_low_part: 2,
                    adapter_high_part: 0,
                    source_id: 0,
                    target_id: 256,
                    source_rect,
                    active: true,
                    target_available: true,
                    indirect_virtual: true,
                    refresh_hz: Some(60.0),
                },
            ]),
            DisplayTopologyValidation {
                supported: true,
                win32_error: None,
                issue: None,
            },
        );
        let mut report = build_aster_readiness_report(&plan);

        refine_aster_readiness_with_display_topology(&mut report, &topology_plan);

        let action = report
            .recommended_next_action
            .as_ref()
            .expect("display action");
        assert_eq!(action.id, AsterNextActionId::PrepareDisplayTopology);
        assert_eq!(
            action.command.as_deref(),
            Some("maperlur-service display-topology --json")
        );
        assert!(action.detail.contains(r"\\.\DISPLAY22"));
        assert!(
            report
                .stages
                .iter()
                .find(|stage| stage.id == super::AsterReadinessStageId::DisplayTopology)
                .is_some_and(|stage| !stage.warnings.is_empty())
        );

        let mut extended_paths = topology_plan.snapshot.paths.clone();
        extended_paths
            .iter_mut()
            .find(|path| path.is_parsec_vdd())
            .and_then(|path| path.source_rect.as_mut())
            .expect("Parsec source rectangle")
            .x = 1920;
        let extended_topology_plan = build_display_topology_change_plan(
            DisplayTopologySnapshot::from_paths(extended_paths),
            DisplayTopologyValidation {
                supported: true,
                win32_error: None,
                issue: None,
            },
        );
        let mut extended_report = build_aster_readiness_report(&plan);

        refine_aster_readiness_with_display_topology(&mut extended_report, &extended_topology_plan);

        assert_eq!(
            extended_report
                .recommended_next_action
                .as_ref()
                .and_then(|action| action.command.as_deref()),
            Some("maperlur-agent aster-setup --dry-run")
        );
    }

    #[test]
    fn aster_readiness_does_not_put_rdp_host_before_native_hardware_on_home() {
        let mut rds = rds_report(Vec::new(), Vec::new());
        rds.os_product_name = Some("Windows 10 Home China".to_string());
        rds.edition_id = Some("CoreCountrySpecific".to_string());
        rds.concurrent_session_host = assess_concurrent_session_host(
            rds.os_product_name.as_deref(),
            rds.edition_id.as_deref(),
        );
        rds.blockers
            .push(rds.concurrent_session_host.summary.clone());
        let plan = build_aster_session_plan_from_parts(
            1,
            0,
            Vec::new(),
            None,
            Some(rds),
            None,
            Vec::new(),
            Some("DESKTOP\\alice".to_string()),
            vec!["DESKTOP\\alice".to_string()],
            vec!["DESKTOP\\alice".to_string()],
            Vec::new(),
            "test".to_string(),
            None,
        );

        let report = build_aster_readiness_report(&plan);
        assert_eq!(
            report
                .recommended_next_action
                .as_ref()
                .map(|action| action.id),
            Some(AsterNextActionId::ConnectSecondDisplay)
        );
    }

    #[test]
    fn aster_readiness_allows_launcher_experiment_after_prerequisites() {
        let plan = build_aster_session_plan_from_parts(
            2,
            2,
            vec![
                ready_binding("seat-1", "Seat 1", "alice", 1),
                ready_binding("seat-2", "Seat 2", "bob", 2),
            ],
            Some(build_display_topology(
                &two_seat_display_config("display-1", "display-2"),
                &display_snapshot(vec![
                    display("display-1", bounds(0, 0, 1920, 1080, true)),
                    display("display-2", bounds(1920, 0, 1920, 1080, false)),
                ]),
            )),
            Some(rds_report(Vec::new(), Vec::new())),
            Some(WindowsUserLoginAccessReport {
                users: vec![
                    WindowsUserLoginAccess {
                        configured_user: "alice".to_string(),
                        local_user_enabled: Some(true),
                        administrator: Some(true),
                        remote_desktop_user: Some(false),
                        can_remote_desktop_logon: Some(true),
                        issue: None,
                    },
                    WindowsUserLoginAccess {
                        configured_user: "bob".to_string(),
                        local_user_enabled: Some(true),
                        administrator: Some(false),
                        remote_desktop_user: Some(true),
                        can_remote_desktop_logon: Some(true),
                        issue: None,
                    },
                ],
                group_probe_error: None,
            }),
            vec!["alice".to_string(), "bob".to_string()],
            Some("DESKTOP\\alice".to_string()),
            vec!["DESKTOP\\alice".to_string(), "DESKTOP\\bob".to_string()],
            vec!["DESKTOP\\alice".to_string(), "DESKTOP\\bob".to_string()],
            vec![
                WindowsSessionInfo {
                    session_id: 1,
                    user: Some("alice".to_string()),
                    domain: Some("DESKTOP".to_string()),
                    station_name: Some("console".to_string()),
                    state: WindowsSessionState::Active,
                },
                WindowsSessionInfo {
                    session_id: 2,
                    user: Some("bob".to_string()),
                    domain: Some("DESKTOP".to_string()),
                    station_name: Some("rdp-tcp#1".to_string()),
                    state: WindowsSessionState::Active,
                },
            ],
            "test".to_string(),
            None,
        );

        let report = build_aster_readiness_report(&plan);

        assert!(report.ready_for_session_host_dry_run);
        assert!(report.ready_for_launcher_experiment);
        assert_eq!(report.completed_stage_count, report.total_stage_count);
        assert_eq!(
            report
                .recommended_next_action
                .as_ref()
                .map(|action| action.id),
            Some(AsterNextActionId::ReadyForLauncherExperiment)
        );
    }

    #[test]
    fn aster_plan_blocks_when_a_seat_has_no_session_binding() {
        let plan = build_aster_session_plan_from_parts(
            2,
            2,
            vec![
                ready_binding("seat-1", "Seat 1", "alice", 1),
                missing_binding(),
            ],
            None,
            None,
            None,
            vec!["alice".to_string(), "bob".to_string()],
            Some("DESKTOP\\alice".to_string()),
            vec!["DESKTOP\\alice".to_string(), "DESKTOP\\bob".to_string()],
            vec!["DESKTOP\\alice".to_string(), "DESKTOP\\bob".to_string()],
            Vec::new(),
            "test".to_string(),
            None,
        );

        assert!(!plan.can_experiment());
        assert!(
            plan.blockers
                .iter()
                .any(|blocker| blocker.contains("Seat 2"))
        );
        assert_eq!(
            plan.configured_users_needing_interactive_session(),
            vec!["bob"]
        );
    }

    #[test]
    fn aster_plan_keeps_optional_rdp_blockers_out_of_native_experiment_gate() {
        let plan = build_aster_session_plan_from_parts(
            2,
            2,
            vec![
                ready_binding("seat-1", "Seat 1", "alice", 1),
                ready_binding("seat-2", "Seat 2", "bob", 2),
            ],
            None,
            Some(rds_report(
                vec!["TermService is stopped, not running.".to_string()],
                Vec::new(),
            )),
            None,
            vec!["alice".to_string(), "bob".to_string()],
            Some("DESKTOP\\alice".to_string()),
            vec!["DESKTOP\\alice".to_string(), "DESKTOP\\bob".to_string()],
            vec!["DESKTOP\\alice".to_string(), "DESKTOP\\bob".to_string()],
            Vec::new(),
            "test".to_string(),
            None,
        );

        assert!(plan.can_experiment());
        assert!(plan.rds_capability.is_some());
        assert!(
            plan.warnings
                .iter()
                .any(|item| item.contains("TermService"))
        );
    }

    #[test]
    fn aster_plan_keeps_rds_edition_risk_as_warning() {
        let plan = build_aster_session_plan_from_parts(
            2,
            2,
            vec![
                ready_binding("seat-1", "Seat 1", "alice", 1),
                ready_binding("seat-2", "Seat 2", "bob", 2),
            ],
            None,
            Some(rds_report(
                Vec::new(),
                vec!["Windows edition 'Core' may not support RDP host.".to_string()],
            )),
            None,
            vec!["alice".to_string(), "bob".to_string()],
            Some("DESKTOP\\alice".to_string()),
            vec!["DESKTOP\\alice".to_string(), "DESKTOP\\bob".to_string()],
            vec!["DESKTOP\\alice".to_string(), "DESKTOP\\bob".to_string()],
            Vec::new(),
            "test".to_string(),
            None,
        );

        assert!(plan.can_experiment());
        assert_eq!(plan.warnings.len(), 1);
    }

    #[test]
    fn aster_plan_reports_user_access_warnings() {
        let plan = build_aster_session_plan_from_parts(
            2,
            2,
            vec![
                ready_binding("seat-1", "Seat 1", "alice", 1),
                ready_binding("seat-2", "Seat 2", "bob", 2),
            ],
            None,
            None,
            Some(WindowsUserLoginAccessReport {
                users: vec![WindowsUserLoginAccess {
                    configured_user: "bob".to_string(),
                    local_user_enabled: Some(true),
                    administrator: Some(false),
                    remote_desktop_user: Some(false),
                    can_remote_desktop_logon: Some(false),
                    issue: Some(
                        "Configured Windows user 'bob' is not in Administrators or Remote Desktop Users."
                            .to_string(),
                    ),
                }],
                group_probe_error: None,
            }),
            vec!["alice".to_string(), "bob".to_string()],
            Some("DESKTOP\\alice".to_string()),
            vec!["DESKTOP\\alice".to_string(), "DESKTOP\\bob".to_string()],
            vec!["DESKTOP\\alice".to_string(), "DESKTOP\\bob".to_string()],
            Vec::new(),
            "test".to_string(),
            None,
        );

        assert!(plan.can_experiment());
        assert!(plan.warnings.iter().any(|warning| warning.contains("bob")));
    }

    #[test]
    fn configured_user_matching_accepts_domain_or_leaf_user() {
        assert!(users_match("alice", "DESKTOP\\alice"));
        assert!(users_match("DESKTOP\\bob", "bob"));
        assert!(!users_match("alice", "bob"));
    }

    #[test]
    fn seat_session_binding_matches_active_session_for_configured_user() {
        let mut config = ProjectConfig::default();
        config.seats[0].windows_user = Some("alice".to_string());
        let sessions = vec![WindowsSessionInfo {
            session_id: 7,
            user: Some("alice".to_string()),
            domain: Some("DESKTOP".to_string()),
            station_name: Some("console".to_string()),
            state: WindowsSessionState::Active,
        }];

        let bindings = seat_session_bindings(&config, &sessions);

        assert_eq!(bindings.len(), 1);
        assert_eq!(bindings[0].session_id, Some(7));
        assert!(bindings[0].ready_for_process_launch);
        assert!(bindings[0].ready_for_interactive_workplace);
    }

    #[test]
    fn disconnected_user_is_process_launchable_but_not_an_interactive_workplace() {
        let mut config = ProjectConfig::default();
        config.seats[0].windows_user = Some("alice".to_string());
        let sessions = vec![WindowsSessionInfo {
            session_id: 8,
            user: Some("alice".to_string()),
            domain: Some("DESKTOP".to_string()),
            station_name: Some("console".to_string()),
            state: WindowsSessionState::Disconnected,
        }];

        let bindings = seat_session_bindings(&config, &sessions);

        assert_eq!(bindings[0].session_id, Some(8));
        assert!(bindings[0].ready_for_process_launch);
        assert!(!bindings[0].ready_for_interactive_workplace);
        assert!(
            bindings[0]
                .issue
                .as_deref()
                .is_some_and(|issue| issue.contains("not an active/connected visible workplace"))
        );
    }

    #[test]
    fn display_topology_accepts_two_non_overlapping_assigned_displays() {
        let mut config = two_seat_display_config("display-1", "display-2");
        let snapshot = display_snapshot(vec![
            display("display-1", bounds(0, 0, 1920, 1080, true)),
            display("display-2", bounds(1920, 0, 1920, 1080, false)),
        ]);

        let topology = build_display_topology(&config, &snapshot);

        assert_eq!(topology.usable_display_count, 2);
        assert!(topology.issues.is_empty());
        assert!(
            topology
                .seat_display_bindings
                .iter()
                .all(|binding| binding.ready_for_aster_display)
        );

        config.seats[1].display_id = Some("display-1".to_string());
        let topology = build_display_topology(&config, &snapshot);
        assert!(
            topology
                .issues
                .iter()
                .any(|issue| issue.contains("overlap") || issue.contains("mirrored"))
        );
    }

    #[test]
    fn display_topology_blocks_missing_or_unbounded_displays() {
        let config = two_seat_display_config("display-1", "display-2");
        let snapshot = display_snapshot(vec![
            display("display-1", bounds(0, 0, 1920, 1080, true)),
            DeviceInfo {
                id: "display-2".to_string(),
                name: "Display 2".to_string(),
                kind: DeviceKind::Display,
                raw_path: None,
                display_bounds: None,
            },
        ]);

        let topology = build_display_topology(&config, &snapshot);

        assert_eq!(topology.usable_display_count, 1);
        assert_eq!(
            topology.displays_without_bounds,
            vec!["Display 2".to_string()]
        );
        assert!(topology.issues.iter().any(|issue| issue.contains("Seat 2")));
    }

    fn ready_binding(
        seat_id: &str,
        seat_name: &str,
        windows_user: &str,
        session_id: u32,
    ) -> SeatSessionBinding {
        SeatSessionBinding {
            seat_id: seat_id.to_string(),
            seat_name: seat_name.to_string(),
            configured_windows_user: Some(windows_user.to_string()),
            session_id: Some(session_id),
            matched_user: Some(format!("DESKTOP\\{windows_user}")),
            session_state: Some("active".to_string()),
            station_name: Some("console".to_string()),
            ready_for_process_launch: true,
            ready_for_interactive_workplace: true,
            issue: None,
        }
    }

    fn missing_binding() -> SeatSessionBinding {
        SeatSessionBinding {
            seat_id: "seat-2".to_string(),
            seat_name: "Seat 2".to_string(),
            configured_windows_user: Some("bob".to_string()),
            session_id: None,
            matched_user: None,
            session_state: None,
            station_name: None,
            ready_for_process_launch: false,
            ready_for_interactive_workplace: false,
            issue: Some("No active/connected Windows session matched bob.".to_string()),
        }
    }

    fn rds_report(blockers: Vec<String>, warnings: Vec<String>) -> RdsCapabilityReport {
        RdsCapabilityReport {
            os_product_name: Some("Windows Server Test".to_string()),
            edition_id: Some("ServerStandard".to_string()),
            current_build: Some("26000".to_string()),
            ubr: Some(1),
            term_service_state: Some("running".to_string()),
            term_service_error: None,
            remote_desktop_connections_allowed: Some(true),
            remote_desktop_policy_error: None,
            rdp_tcp_port: Some(3389),
            rdp_tcp_port_error: None,
            rdp_tcp_listener_active: Some(true),
            rdp_tcp_listener_error: None,
            firewall_allows_rdp_tcp: Some(true),
            firewall_rules: Vec::new(),
            firewall_error: None,
            concurrent_session_host: crate::assess_concurrent_session_host(
                Some("Windows Server Test"),
                Some("ServerStandard"),
            ),
            supported_multi_user_routes: Vec::new(),
            blockers,
            warnings,
        }
    }

    fn two_seat_display_config(display_1: &str, display_2: &str) -> ProjectConfig {
        let mut config = ProjectConfig::default();
        config.ensure_non_empty();
        config.seats[0].display_id = Some(display_1.to_string());
        config.seats.push(crate::SeatConfig::new(2));
        config.seats[1].display_id = Some(display_2.to_string());
        config
    }

    fn display_snapshot(displays: Vec<DeviceInfo>) -> DeviceSnapshot {
        DeviceSnapshot {
            input_devices: Vec::new(),
            displays,
            audio_devices: Vec::new(),
        }
    }

    fn display(id: &str, bounds: DisplayBounds) -> DeviceInfo {
        DeviceInfo {
            id: id.to_string(),
            name: id.to_string(),
            kind: DeviceKind::Display,
            raw_path: None,
            display_bounds: Some(bounds),
        }
    }

    fn bounds(x: i32, y: i32, width: i32, height: i32, primary: bool) -> DisplayBounds {
        DisplayBounds {
            x,
            y,
            width,
            height,
            primary,
        }
    }
}
