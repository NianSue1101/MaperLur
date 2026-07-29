use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{
    DeviceSnapshot, DisplayBounds, ProjectConfig, build_aster_session_plan,
    ready_host_launch_candidates, seat_input_pipe_name,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionHostLaunchCandidate {
    pub seat_id: String,
    pub seat_name: String,
    pub windows_user: String,
    pub session_id: u32,
    pub station_name: Option<String>,
    pub session_state: String,
    pub interactive_workplace_ready: bool,
    pub display_bounds: Option<DisplayBounds>,
    pub input_pipe_name: String,
    pub command_line: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionHostLaunchPlan {
    pub schema_version: u32,
    pub mode: String,
    pub config_path: String,
    pub host_executable: String,
    pub desktop: String,
    pub ready_to_execute: bool,
    pub ready_for_disconnected_staging: bool,
    pub candidates: Vec<SessionHostLaunchCandidate>,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn build_session_host_launch_plan(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
    host_exe: &Path,
    config_path: &Path,
    desktop: &str,
) -> SessionHostLaunchPlan {
    let aster_plan = build_aster_session_plan(config, snapshot);
    let candidates = ready_session_host_launch_candidates(config, snapshot, host_exe, config_path);
    let ready_for_disconnected_staging = candidates_ready_for_disconnected_staging(&candidates);
    let ready_to_execute = !candidates.is_empty() && aster_plan.can_experiment();
    let mut warnings = aster_plan.warnings;
    if candidates
        .iter()
        .any(|candidate| !candidate.interactive_workplace_ready)
    {
        warnings.push(
            "One or more candidates are logged-on but disconnected. They may be used only by the explicit process-staging experiment and do not prove a visible local workplace."
                .to_string(),
        );
    }
    SessionHostLaunchPlan {
        schema_version: 3,
        mode: "dry_run".to_string(),
        config_path: config_path.display().to_string(),
        host_executable: host_exe.display().to_string(),
        desktop: desktop.to_string(),
        ready_to_execute,
        ready_for_disconnected_staging,
        candidates,
        blockers: aster_plan.blockers,
        warnings,
    }
}

fn candidates_ready_for_disconnected_staging(candidates: &[SessionHostLaunchCandidate]) -> bool {
    let distinct_sessions = candidates
        .iter()
        .map(|candidate| candidate.session_id)
        .collect::<std::collections::BTreeSet<_>>();
    let distinct_users = candidates
        .iter()
        .map(|candidate| candidate.windows_user.to_ascii_lowercase())
        .collect::<std::collections::BTreeSet<_>>();
    candidates.len() >= 2
        && distinct_sessions.len() >= 2
        && distinct_users.len() >= 2
        && candidates
            .iter()
            .any(|candidate| !candidate.interactive_workplace_ready)
}

pub fn ready_session_host_launch_candidates(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
    host_exe: &Path,
    config_path: &Path,
) -> Vec<SessionHostLaunchCandidate> {
    let aster_plan = build_aster_session_plan(config, snapshot);
    let ready_hosts = ready_host_launch_candidates(config, snapshot);
    ready_hosts
        .into_iter()
        .filter_map(|host| {
            let binding = aster_plan
                .seat_session_bindings
                .iter()
                .find(|binding| binding.seat_id == host.seat_id)?;
            let session_id = binding.session_id?;
            if !binding.ready_for_process_launch {
                return None;
            }

            Some(SessionHostLaunchCandidate {
                seat_id: host.seat_id.clone(),
                seat_name: host.seat_name.clone(),
                windows_user: binding.matched_user.clone().unwrap_or_else(|| {
                    binding
                        .configured_windows_user
                        .clone()
                        .unwrap_or_else(|| "<unknown>".to_string())
                }),
                session_id,
                station_name: binding.station_name.clone(),
                session_state: binding
                    .session_state
                    .clone()
                    .unwrap_or_else(|| "unknown".to_string()),
                interactive_workplace_ready: binding.ready_for_interactive_workplace,
                display_bounds: host.display_bounds,
                input_pipe_name: seat_input_pipe_name(&host.seat_id, session_id).ok()?,
                command_line: seat_host_command_line(
                    host_exe,
                    config_path,
                    &host.seat_id,
                    session_id,
                    host.display_bounds,
                ),
            })
        })
        .collect()
}

fn seat_host_command_line(
    host_exe: &Path,
    config_path: &Path,
    seat_id: &str,
    session_id: u32,
    display_bounds: Option<DisplayBounds>,
) -> String {
    let input_pipe_name = seat_input_pipe_name(seat_id, session_id)
        .expect("validated seat id must produce an input pipe name");
    let mut parts = vec![
        quote_windows_command_arg(&host_exe.display().to_string()),
        "--seat".to_string(),
        quote_windows_command_arg(seat_id),
        "--config".to_string(),
        quote_windows_command_arg(&config_path.display().to_string()),
        "--input-pipe".to_string(),
        quote_windows_command_arg(&input_pipe_name),
    ];
    if let Some(bounds) = display_bounds {
        parts.push("--display-bounds".to_string());
        parts.push(quote_windows_command_arg(&display_bounds_arg(bounds)));
    }
    parts.join(" ")
}

pub fn quote_windows_command_arg(value: &str) -> String {
    if !value.is_empty() && !value.contains(char::is_whitespace) && !value.contains('"') {
        return value.to_string();
    }

    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    let mut backslashes = 0usize;
    for character in value.chars() {
        if character == '\\' {
            backslashes += 1;
            continue;
        }
        if character == '"' {
            quoted.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
            quoted.push('"');
        } else {
            quoted.extend(std::iter::repeat_n('\\', backslashes));
            quoted.push(character);
        }
        backslashes = 0;
    }
    quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
    quoted.push('"');
    quoted
}

fn display_bounds_arg(bounds: DisplayBounds) -> String {
    format!(
        "{},{},{},{}",
        bounds.x, bounds.y, bounds.width, bounds.height
    )
}

#[cfg(test)]
mod tests {
    use super::{
        SessionHostLaunchCandidate, SessionHostLaunchPlan,
        candidates_ready_for_disconnected_staging, quote_windows_command_arg,
    };

    #[test]
    fn quote_arg_wraps_paths_with_spaces() {
        assert_eq!(
            quote_windows_command_arg("C:\\Program Files\\host.exe"),
            "\"C:\\Program Files\\host.exe\""
        );
    }

    #[test]
    fn quote_arg_leaves_simple_args_plain() {
        assert_eq!(quote_windows_command_arg("--seat"), "--seat");
    }

    #[test]
    fn quote_arg_escapes_quotes_and_trailing_backslashes() {
        assert_eq!(quote_windows_command_arg(""), "\"\"");
        assert_eq!(
            quote_windows_command_arg("say \\\"hello\\\""),
            "\"say \\\\\\\"hello\\\\\\\"\""
        );
        assert_eq!(
            quote_windows_command_arg("C:\\path with space\\"),
            "\"C:\\path with space\\\\\""
        );
    }

    #[test]
    fn session_host_launch_plan_serializes_versioned_contract() {
        let plan = SessionHostLaunchPlan {
            schema_version: 3,
            mode: "dry_run".to_string(),
            config_path: "C:\\MaperLur\\seats.json".to_string(),
            host_executable: "C:\\MaperLur\\maperlur-seat-host.exe".to_string(),
            desktop: "winsta0\\default".to_string(),
            ready_to_execute: true,
            ready_for_disconnected_staging: false,
            candidates: vec![SessionHostLaunchCandidate {
                seat_id: "seat-1".to_string(),
                seat_name: "Seat 1".to_string(),
                windows_user: "DESKTOP\\alice".to_string(),
                session_id: 2,
                station_name: Some("RDP-Tcp#1".to_string()),
                session_state: "active".to_string(),
                interactive_workplace_ready: true,
                display_bounds: None,
                input_pipe_name: r"\\.\pipe\MaperLur.SeatInput.seat-1.session-2".to_string(),
                command_line: "maperlur-seat-host.exe --seat seat-1".to_string(),
            }],
            blockers: Vec::new(),
            warnings: vec!["experimental".to_string()],
        };

        let value = serde_json::to_value(plan).expect("serialize launch plan");
        assert_eq!(value["schema_version"], 3);
        assert_eq!(value["mode"], "dry_run");
        assert_eq!(value["candidates"][0]["session_id"], 2);
        assert_eq!(value["desktop"], "winsta0\\default");
    }

    #[test]
    fn disconnected_staging_requires_two_users_sessions_and_one_noninteractive_candidate() {
        let candidate =
            |user: &str, session_id: u32, interactive: bool| SessionHostLaunchCandidate {
                seat_id: format!("seat-{session_id}"),
                seat_name: format!("Seat {session_id}"),
                windows_user: user.to_string(),
                session_id,
                station_name: Some("Console".to_string()),
                session_state: if interactive {
                    "active"
                } else {
                    "disconnected"
                }
                .to_string(),
                interactive_workplace_ready: interactive,
                display_bounds: None,
                input_pipe_name: format!(r"\\.\pipe\seat-{session_id}"),
                command_line: "host.exe".to_string(),
            };
        assert!(candidates_ready_for_disconnected_staging(&[
            candidate("alice", 1, true),
            candidate("bob", 2, false),
        ]));
        assert!(!candidates_ready_for_disconnected_staging(&[
            candidate("alice", 1, true),
            candidate("bob", 2, true),
        ]));
        assert!(!candidates_ready_for_disconnected_staging(&[
            candidate("alice", 1, true),
            candidate("alice", 2, false),
        ]));
    }
}
