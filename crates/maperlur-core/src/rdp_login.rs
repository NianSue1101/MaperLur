use std::{
    net::{TcpStream, ToSocketAddrs},
    path::Path,
    process::Command,
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{AsterSessionPlan, DisplayBounds, RdsCapabilityReport};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RdpLoginPlan {
    pub schema_version: u32,
    pub host_route: RdpLoginHostRoute,
    pub target: String,
    pub windows_user: Option<String>,
    pub seat_display_bounds: Option<DisplayBounds>,
    pub ready_to_open: bool,
    pub rdp_file_content: Option<String>,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub next_action: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RdpLoginHostRoute {
    LocalDiagnosedHost,
    WindowsServerRds,
    LicensedVirtualMachine,
    AzureVirtualDesktop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RdpTargetProbe {
    pub host: String,
    pub port: u16,
    pub reachable: bool,
    #[serde(default)]
    pub resolved_addresses: Vec<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RdpClientLaunchResult {
    pub process_id: u32,
    pub positioned_on_seat_display: bool,
    pub display_bounds: DisplayBounds,
}

pub fn launch_rdp_client_on_seat_display(
    rdp_file: &Path,
    display_bounds: DisplayBounds,
) -> anyhow::Result<RdpClientLaunchResult> {
    if !rdp_file.is_file() {
        anyhow::bail!("RDP file does not exist: {}", rdp_file.display());
    }
    let child = Command::new("mstsc.exe")
        .arg(rdp_file)
        .arg("/prompt")
        .spawn()?;
    let process_id = child.id();
    let positioned_on_seat_display = position_rdp_window(process_id, display_bounds);
    Ok(RdpClientLaunchResult {
        process_id,
        positioned_on_seat_display,
        display_bounds,
    })
}

#[cfg(windows)]
fn position_rdp_window(process_id: u32, bounds: DisplayBounds) -> bool {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindowThreadProcessId, HWND_TOP, IsWindowVisible, SWP_SHOWWINDOW,
            SetWindowPos,
        },
    };

    struct Search {
        process_id: u32,
        window: HWND,
    }

    unsafe extern "system" fn find_window(window: HWND, parameter: LPARAM) -> i32 {
        let search = unsafe { &mut *(parameter as *mut Search) };
        let mut owner_process_id = 0u32;
        unsafe { GetWindowThreadProcessId(window, &mut owner_process_id) };
        if owner_process_id == search.process_id && unsafe { IsWindowVisible(window) } != 0 {
            search.window = window;
            return 0;
        }
        1
    }

    for _ in 0..50 {
        let mut search = Search {
            process_id,
            window: std::ptr::null_mut(),
        };
        unsafe {
            EnumWindows(Some(find_window), &mut search as *mut Search as LPARAM);
        }
        if !search.window.is_null() {
            return unsafe {
                SetWindowPos(
                    search.window,
                    HWND_TOP,
                    bounds.x,
                    bounds.y,
                    bounds.width,
                    bounds.height,
                    SWP_SHOWWINDOW,
                )
            } != 0;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

#[cfg(not(windows))]
fn position_rdp_window(_process_id: u32, _bounds: DisplayBounds) -> bool {
    false
}

pub fn build_rdp_login_plan(
    configured_users_missing_sessions: &[String],
    rds: Option<&RdsCapabilityReport>,
    target_host: &str,
    seat_display_bounds: Option<DisplayBounds>,
) -> RdpLoginPlan {
    build_rdp_login_plan_for_route(
        configured_users_missing_sessions,
        rds,
        target_host,
        seat_display_bounds,
        RdpLoginHostRoute::LocalDiagnosedHost,
        None,
    )
}

pub fn probe_rdp_target(host: &str, port: u16, timeout: Duration) -> RdpTargetProbe {
    let host = host.trim().to_string();
    let mut resolved_addresses = Vec::new();
    let mut last_error = None;
    let addresses = match (host.as_str(), port).to_socket_addrs() {
        Ok(addresses) => addresses.collect::<Vec<_>>(),
        Err(error) => {
            return RdpTargetProbe {
                host,
                port,
                reachable: false,
                resolved_addresses,
                error: Some(format!("RDP target resolution failed: {error}")),
            };
        }
    };
    for address in addresses {
        resolved_addresses.push(address.to_string());
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(_) => {
                return RdpTargetProbe {
                    host,
                    port,
                    reachable: true,
                    resolved_addresses,
                    error: None,
                };
            }
            Err(error) => last_error = Some(error.to_string()),
        }
    }
    RdpTargetProbe {
        host,
        port,
        reachable: false,
        resolved_addresses,
        error: Some(
            last_error
                .map(|error| format!("RDP TCP connection failed: {error}"))
                .unwrap_or_else(|| "RDP target resolved to no socket addresses.".to_string()),
        ),
    }
}

pub fn build_rdp_login_plan_for_route(
    configured_users_missing_sessions: &[String],
    rds: Option<&RdsCapabilityReport>,
    target_host: &str,
    seat_display_bounds: Option<DisplayBounds>,
    host_route: RdpLoginHostRoute,
    target_probe: Option<&RdpTargetProbe>,
) -> RdpLoginPlan {
    let target_host = target_host.trim();
    let mut blockers = Vec::new();
    let mut warnings = Vec::new();

    if target_host.is_empty() || target_host.contains(['\r', '\n']) {
        blockers.push("RDP target host is empty or invalid.".to_string());
    }

    let windows_user = configured_users_missing_sessions.first().cloned();
    if windows_user.is_none() {
        blockers.push(
            "No configured Windows user is currently missing an active/connected session."
                .to_string(),
        );
    }
    if windows_user
        .as_deref()
        .is_some_and(|user| user.contains(['\r', '\n']))
    {
        blockers.push("Configured Windows user contains invalid line breaks.".to_string());
    }

    match seat_display_bounds {
        Some(bounds)
            if (200..=8192).contains(&bounds.width) && (200..=8192).contains(&bounds.height) => {}
        Some(_) => blockers.push(
            "The target seat display bounds are outside the RDP 200..8192 pixel range.".to_string(),
        ),
        None => blockers.push(
            "The Windows user needing a session has no usable assigned seat display rectangle."
                .to_string(),
        ),
    }

    let port = match host_route {
        RdpLoginHostRoute::LocalDiagnosedHost => match rds {
            Some(report) => {
                blockers.extend(
                    report
                        .blockers
                        .iter()
                        .map(|item| format!("RDS preflight blocked: {item}")),
                );
                warnings.extend(
                    report
                        .warnings
                        .iter()
                        .map(|item| format!("RDS preflight warning: {item}")),
                );
                report.rdp_tcp_port.unwrap_or(3389)
            }
            None => {
                blockers.push("RDS capability diagnostics are unavailable.".to_string());
                3389
            }
        },
        RdpLoginHostRoute::WindowsServerRds | RdpLoginHostRoute::LicensedVirtualMachine => {
            let Some(probe) = target_probe else {
                blockers.push("Remote RDP target reachability was not probed.".to_string());
                return finish_rdp_login_plan(
                    host_route,
                    target_host,
                    3389,
                    windows_user,
                    seat_display_bounds,
                    blockers,
                    warnings,
                );
            };
            if !probe.host.eq_ignore_ascii_case(target_host) {
                blockers
                    .push("Remote RDP probe host does not match the requested target.".to_string());
            }
            if !probe.reachable {
                blockers.push(format!(
                    "Remote RDP target {}:{} is not reachable: {}",
                    probe.host,
                    probe.port,
                    probe.error.as_deref().unwrap_or("TCP connection failed")
                ));
            }
            warnings.push(match host_route {
                RdpLoginHostRoute::WindowsServerRds => "The Windows Server RDS route is explicitly selected. TCP reachability does not verify server roles, RDS CALs, user rights, or licensing; an administrator must verify them.".to_string(),
                RdpLoginHostRoute::LicensedVirtualMachine => "The licensed-VM route is explicitly selected. TCP reachability does not verify the guest Windows license, user rights, or VM isolation; an administrator must verify them.".to_string(),
                _ => unreachable!(),
            });
            probe.port
        }
        RdpLoginHostRoute::AzureVirtualDesktop => {
            blockers.push("Direct host-based Azure Virtual Desktop login is not implemented. AVD requires its workspace/feed and brokered connection metadata rather than an unsigned host-only .rdp file.".to_string());
            3389
        }
    };

    finish_rdp_login_plan(
        host_route,
        target_host,
        port,
        windows_user,
        seat_display_bounds,
        blockers,
        warnings,
    )
}

fn finish_rdp_login_plan(
    host_route: RdpLoginHostRoute,
    target_host: &str,
    port: u16,
    windows_user: Option<String>,
    seat_display_bounds: Option<DisplayBounds>,
    blockers: Vec<String>,
    warnings: Vec<String>,
) -> RdpLoginPlan {
    let target = if port == 3389 {
        target_host.to_string()
    } else if target_host.contains(':') && !target_host.starts_with('[') {
        format!("[{target_host}]:{port}")
    } else {
        format!("{target_host}:{port}")
    };
    let ready_to_open = blockers.is_empty();
    let rdp_file_content = if ready_to_open {
        windows_user.as_deref().map(|user| {
            let bounds = seat_display_bounds.expect("ready plan has display bounds");
            format!(
                "full address:s:{target}\r\nusername:s:{user}\r\nprompt for credentials:i:1\r\nscreen mode id:i:1\r\nuse multimon:i:0\r\ndesktopwidth:i:{}\r\ndesktopheight:i:{}\r\ndynamic resolution:i:0\r\nsmart sizing:i:1\r\n",
                bounds.width, bounds.height
            )
        })
    } else {
        None
    };
    let next_action = if ready_to_open {
        "Open the generated .rdp file, enter the configured user's password, then rerun sessions and aster-plan after login."
            .to_string()
    } else {
        match host_route {
            RdpLoginHostRoute::LocalDiagnosedHost => "Select a supported concurrent host and resolve the local RDS/session blockers without bypassing Windows licensing or policy, then rebuild this login plan.".to_string(),
            RdpLoginHostRoute::WindowsServerRds | RdpLoginHostRoute::LicensedVirtualMachine => "Resolve the seat display and remote TCP blockers, verify the selected host's licensing and user rights, then rebuild this login plan.".to_string(),
            RdpLoginHostRoute::AzureVirtualDesktop => "Use an AVD workspace/feed client until MaperLur implements brokered AVD connection metadata; do not replace it with an unsigned host-only .rdp file.".to_string(),
        }
    };

    RdpLoginPlan {
        schema_version: 2,
        host_route,
        target,
        windows_user,
        seat_display_bounds,
        ready_to_open,
        rdp_file_content,
        blockers,
        warnings,
        next_action,
    }
}

pub fn rdp_login_display_bounds(
    plan: &AsterSessionPlan,
    windows_user: &str,
) -> Option<DisplayBounds> {
    let binding = plan.seat_session_bindings.iter().find(|binding| {
        !binding.ready_for_interactive_workplace
            && binding
                .configured_windows_user
                .as_deref()
                .is_some_and(|user| user.eq_ignore_ascii_case(windows_user))
    })?;
    plan.display_topology
        .as_ref()?
        .seat_display_bindings
        .iter()
        .find(|display| display.seat_id == binding.seat_id && display.ready_for_aster_display)?
        .display_bounds
}

#[cfg(test)]
mod tests {
    use crate::{DisplayBounds, RdsCapabilityReport, assess_concurrent_session_host};

    use super::{
        RdpLoginHostRoute, RdpTargetProbe, build_rdp_login_plan, build_rdp_login_plan_for_route,
        launch_rdp_client_on_seat_display,
    };

    fn ready_rds(port: u16) -> RdsCapabilityReport {
        RdsCapabilityReport {
            os_product_name: Some("Windows Server".to_string()),
            edition_id: Some("ServerStandard".to_string()),
            current_build: Some("26100".to_string()),
            ubr: Some(1),
            term_service_state: Some("running".to_string()),
            term_service_error: None,
            remote_desktop_connections_allowed: Some(true),
            remote_desktop_policy_error: None,
            rdp_tcp_port: Some(port),
            rdp_tcp_port_error: None,
            rdp_tcp_listener_active: Some(true),
            rdp_tcp_listener_error: None,
            firewall_allows_rdp_tcp: Some(true),
            firewall_error: None,
            firewall_rules: Vec::new(),
            concurrent_session_host: assess_concurrent_session_host(
                Some("Windows Server"),
                Some("ServerStandard"),
            ),
            supported_multi_user_routes: Vec::new(),
            blockers: Vec::new(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn rdp_login_plan_builds_prompt_only_file_for_missing_user() {
        let plan = build_rdp_login_plan(
            &["DESKTOP\\second".to_string()],
            Some(&ready_rds(3390)),
            "DESKTOP",
            Some(DisplayBounds {
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
                primary: false,
            }),
        );

        assert!(plan.ready_to_open);
        assert_eq!(plan.target, "DESKTOP:3390");
        let content = plan.rdp_file_content.expect("rdp content");
        assert!(content.contains("full address:s:DESKTOP:3390"));
        assert!(content.contains("username:s:DESKTOP\\second"));
        assert!(content.contains("prompt for credentials:i:1"));
        assert!(content.contains("desktopwidth:i:1920"));
        assert!(content.contains("desktopheight:i:1080"));
        assert!(!content.to_ascii_lowercase().contains("password"));
    }

    #[test]
    fn remote_server_route_uses_remote_probe_instead_of_local_host_diagnostics() {
        let probe = RdpTargetProbe {
            host: "server.example".to_string(),
            port: 3390,
            reachable: true,
            resolved_addresses: vec!["192.0.2.10:3390".to_string()],
            error: None,
        };
        let plan = build_rdp_login_plan_for_route(
            &["SERVER\\bob".to_string()],
            None,
            "server.example",
            Some(DisplayBounds {
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
                primary: false,
            }),
            RdpLoginHostRoute::WindowsServerRds,
            Some(&probe),
        );

        assert!(plan.ready_to_open);
        assert_eq!(plan.schema_version, 2);
        assert_eq!(plan.target, "server.example:3390");
        assert_eq!(plan.host_route, RdpLoginHostRoute::WindowsServerRds);
        assert!(plan.warnings.iter().any(|item| item.contains("RDS CALs")));
    }

    #[test]
    fn remote_route_blocks_unreachable_target_and_direct_avd_host_mode() {
        let probe = RdpTargetProbe {
            host: "vm.example".to_string(),
            port: 3389,
            reachable: false,
            resolved_addresses: Vec::new(),
            error: Some("connection refused".to_string()),
        };
        let vm = build_rdp_login_plan_for_route(
            &["VM\\bob".to_string()],
            None,
            "vm.example",
            Some(DisplayBounds {
                x: 0,
                y: 0,
                width: 1280,
                height: 720,
                primary: false,
            }),
            RdpLoginHostRoute::LicensedVirtualMachine,
            Some(&probe),
        );
        assert!(!vm.ready_to_open);
        assert!(
            vm.blockers
                .iter()
                .any(|item| item.contains("not reachable"))
        );

        let avd = build_rdp_login_plan_for_route(
            &["bob@example.com".to_string()],
            None,
            "avd.example",
            vm.seat_display_bounds,
            RdpLoginHostRoute::AzureVirtualDesktop,
            None,
        );
        assert!(!avd.ready_to_open);
        assert!(
            avd.blockers
                .iter()
                .any(|item| item.contains("workspace/feed"))
        );
    }

    #[test]
    fn rdp_login_plan_blocks_missing_user_or_rds_listener() {
        let mut rds = ready_rds(3389);
        rds.blockers.push("listener missing".to_string());
        let plan = build_rdp_login_plan(&[], Some(&rds), "DESKTOP", None);

        assert!(!plan.ready_to_open);
        assert!(plan.rdp_file_content.is_none());
        assert_eq!(plan.blockers.len(), 3);
    }

    #[test]
    fn rdp_login_plan_rejects_line_injection() {
        let plan = build_rdp_login_plan(
            &["DESKTOP\\second\r\npassword:s:bad".to_string()],
            Some(&ready_rds(3389)),
            "DESKTOP\r\nusername:s:bad",
            Some(DisplayBounds {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                primary: false,
            }),
        );
        assert!(!plan.ready_to_open);
        assert!(plan.rdp_file_content.is_none());
    }

    #[test]
    fn rdp_client_launch_rejects_missing_file_before_spawning() {
        let error = launch_rdp_client_on_seat_display(
            std::path::Path::new(r"Z:\maperlur-does-not-exist\login.rdp"),
            DisplayBounds {
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
                primary: false,
            },
        )
        .expect_err("missing RDP file");
        assert!(error.to_string().contains("does not exist"));
    }
}
