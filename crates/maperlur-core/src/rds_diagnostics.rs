use serde::{Deserialize, Serialize};

pub const MICROSOFT_RDP_HOST_EDITIONS_URL: &str = "https://learn.microsoft.com/en-us/windows-server/remote/remote-desktop-services/remotepc/remote-desktop-allow-access";
pub const MICROSOFT_WINDOWS_DESKTOP_TERMS_URL: &str = "https://www.microsoft.com/licensing/terms/en-US/productoffering/WindowsDesktopOperatingSystem/SS";
pub const MICROSOFT_AVD_OVERVIEW_URL: &str =
    "https://learn.microsoft.com/en-us/azure/virtual-desktop/overview";
pub const MICROSOFT_RDS_LICENSING_URL: &str = "https://learn.microsoft.com/en-us/windows-server/remote/remote-desktop-services/rds-license-session-hosts";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConcurrentSessionHostKind {
    UnsupportedWindowsHome,
    SingleUserWindowsClient,
    WindowsServerRds,
    AzureVirtualDesktopMultiSession,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConcurrentSessionHostAssessment {
    pub kind: ConcurrentSessionHostKind,
    pub incoming_rdp_host_supported: Option<bool>,
    pub concurrent_multi_user_supported: Option<bool>,
    /// Whether this Windows installation is an eligible host for the RDP/RDS
    /// concurrent-session route. This says nothing about a native local
    /// multiseat implementation such as ASTER.
    pub eligible_for_rdp_concurrent_session_path: bool,
    pub summary: String,
    pub official_source_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MultiUserSessionRouteId {
    WindowsServerRds,
    AzureVirtualDesktop,
    LicensedVirtualMachines,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiUserSessionRoute {
    pub id: MultiUserSessionRouteId,
    pub title: String,
    pub current_host_matches: bool,
    pub requirements: Vec<String>,
    pub official_source_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RdpFirewallRuleInfo {
    pub name: String,
    pub enabled: String,
    pub direction: String,
    pub action: String,
    pub profile: String,
    pub protocol: String,
    pub local_port: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RdsCapabilityReport {
    pub os_product_name: Option<String>,
    pub edition_id: Option<String>,
    pub current_build: Option<String>,
    pub ubr: Option<u32>,
    pub term_service_state: Option<String>,
    pub term_service_error: Option<String>,
    pub remote_desktop_connections_allowed: Option<bool>,
    pub remote_desktop_policy_error: Option<String>,
    pub rdp_tcp_port: Option<u16>,
    pub rdp_tcp_port_error: Option<String>,
    pub rdp_tcp_listener_active: Option<bool>,
    pub rdp_tcp_listener_error: Option<String>,
    pub firewall_allows_rdp_tcp: Option<bool>,
    pub firewall_rules: Vec<RdpFirewallRuleInfo>,
    pub firewall_error: Option<String>,
    pub concurrent_session_host: ConcurrentSessionHostAssessment,
    pub supported_multi_user_routes: Vec<MultiUserSessionRoute>,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
}

impl RdsCapabilityReport {
    pub fn can_attempt_session_launch(&self) -> bool {
        self.blockers.is_empty()
    }
}

pub fn diagnose_rds_capability() -> RdsCapabilityReport {
    platform_diagnose_rds_capability()
}

#[cfg(not(windows))]
fn platform_diagnose_rds_capability() -> RdsCapabilityReport {
    let concurrent_session_host = assess_concurrent_session_host(None, None);
    RdsCapabilityReport {
        os_product_name: None,
        edition_id: None,
        current_build: None,
        ubr: None,
        term_service_state: None,
        term_service_error: Some("RDS diagnostics are only available on Windows.".to_string()),
        remote_desktop_connections_allowed: None,
        remote_desktop_policy_error: None,
        rdp_tcp_port: None,
        rdp_tcp_port_error: None,
        rdp_tcp_listener_active: None,
        rdp_tcp_listener_error: None,
        firewall_allows_rdp_tcp: None,
        firewall_rules: Vec::new(),
        firewall_error: None,
        supported_multi_user_routes: supported_multi_user_routes(&concurrent_session_host),
        concurrent_session_host,
        blockers: vec!["RDS diagnostics require Windows.".to_string()],
        warnings: Vec::new(),
    }
}

#[cfg(windows)]
fn platform_diagnose_rds_capability() -> RdsCapabilityReport {
    let os_product_name = registry_string(
        "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
        "ProductName",
    )
    .ok()
    .flatten();
    let edition_id = registry_string(
        "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
        "EditionID",
    )
    .ok()
    .flatten();
    let current_build = registry_string(
        "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
        "CurrentBuild",
    )
    .ok()
    .flatten();
    let ubr = registry_dword("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion", "UBR")
        .ok()
        .flatten();

    let (term_service_state, term_service_error) = match query_service_state("TermService") {
        Ok(state) => (Some(state), None),
        Err(error) => (None, Some(error)),
    };
    let (remote_desktop_connections_allowed, remote_desktop_policy_error) = match registry_dword(
        "SYSTEM\\CurrentControlSet\\Control\\Terminal Server",
        "fDenyTSConnections",
    ) {
        Ok(Some(value)) => (Some(value == 0), None),
        Ok(None) => (None, Some("fDenyTSConnections was not found.".to_string())),
        Err(error) => (None, Some(error)),
    };
    let (rdp_tcp_port, rdp_tcp_port_error) = match registry_dword(
        "SYSTEM\\CurrentControlSet\\Control\\Terminal Server\\WinStations\\RDP-Tcp",
        "PortNumber",
    ) {
        Ok(Some(value)) if value <= u16::MAX as u32 => (Some(value as u16), None),
        Ok(Some(value)) => (
            None,
            Some(format!("RDP-Tcp PortNumber {value} is outside u16")),
        ),
        Ok(None) => (None, Some("RDP-Tcp PortNumber was not found.".to_string())),
        Err(error) => (None, Some(error)),
    };
    let (rdp_tcp_listener_active, rdp_tcp_listener_error) = match rdp_tcp_port {
        Some(port) => match tcp_listener_ports() {
            Ok(ports) => (Some(ports.contains(&port)), None),
            Err(error) => (None, Some(error)),
        },
        None => (None, rdp_tcp_port_error.clone()),
    };
    let (firewall_rules, firewall_error) = match query_remote_desktop_firewall_rules() {
        Ok(rules) => (rules, None),
        Err(error) => (Vec::new(), Some(error)),
    };
    let firewall_allows_rdp_tcp = rdp_tcp_port
        .map(|port| firewall_rules_allow_rdp_tcp(&firewall_rules, port))
        .or_else(|| (!firewall_rules.is_empty()).then_some(false));

    let concurrent_session_host =
        assess_concurrent_session_host(os_product_name.as_deref(), edition_id.as_deref());
    let (mut blockers, warnings) = rds_findings(
        term_service_state.as_deref(),
        remote_desktop_connections_allowed,
        rdp_tcp_port,
        rdp_tcp_listener_active,
        firewall_allows_rdp_tcp,
        term_service_error.as_deref(),
        remote_desktop_policy_error.as_deref(),
        rdp_tcp_port_error.as_deref(),
        rdp_tcp_listener_error.as_deref(),
        firewall_error.as_deref(),
    );
    if !concurrent_session_host.eligible_for_rdp_concurrent_session_path {
        blockers.push(concurrent_session_host.summary.clone());
    }
    let supported_multi_user_routes = supported_multi_user_routes(&concurrent_session_host);

    RdsCapabilityReport {
        os_product_name,
        edition_id,
        current_build,
        ubr,
        term_service_state,
        term_service_error,
        remote_desktop_connections_allowed,
        remote_desktop_policy_error,
        rdp_tcp_port,
        rdp_tcp_port_error,
        rdp_tcp_listener_active,
        rdp_tcp_listener_error,
        firewall_allows_rdp_tcp,
        firewall_rules,
        firewall_error,
        concurrent_session_host,
        supported_multi_user_routes,
        blockers,
        warnings,
    }
}

pub fn assess_concurrent_session_host(
    product_name: Option<&str>,
    edition_id: Option<&str>,
) -> ConcurrentSessionHostAssessment {
    let product = product_name.unwrap_or_default().to_ascii_lowercase();
    let edition = edition_id.unwrap_or_default().to_ascii_lowercase();

    if product.contains("windows server") {
        return ConcurrentSessionHostAssessment {
            kind: ConcurrentSessionHostKind::WindowsServerRds,
            incoming_rdp_host_supported: Some(true),
            concurrent_multi_user_supported: Some(true),
            eligible_for_rdp_concurrent_session_path: true,
            summary: "Windows Server can provide concurrent sessions through a properly licensed and configured RDS deployment.".to_string(),
            official_source_url: MICROSOFT_RDS_LICENSING_URL.to_string(),
        };
    }
    if product.contains("multi-session")
        || edition.contains("multisession")
        || edition == "serverrdsh"
    {
        return ConcurrentSessionHostAssessment {
            kind: ConcurrentSessionHostKind::AzureVirtualDesktopMultiSession,
            incoming_rdp_host_supported: Some(true),
            concurrent_multi_user_supported: Some(true),
            eligible_for_rdp_concurrent_session_path: true,
            summary: "Windows Enterprise multi-session is eligible only through a supported Azure Virtual Desktop deployment and licensing path.".to_string(),
            official_source_url: MICROSOFT_AVD_OVERVIEW_URL.to_string(),
        };
    }
    if edition_id.is_some_and(edition_id_may_lack_rdp_host)
        || product.contains("windows 10 home")
        || product.contains("windows 11 home")
    {
        return ConcurrentSessionHostAssessment {
            kind: ConcurrentSessionHostKind::UnsupportedWindowsHome,
            incoming_rdp_host_supported: Some(false),
            concurrent_multi_user_supported: Some(false),
            eligible_for_rdp_concurrent_session_path: false,
            summary: "Windows Home editions cannot serve as Remote Desktop hosts. This blocks only MaperLur's local RDP route, not a future native local multiseat driver/workplace route.".to_string(),
            official_source_url: MICROSOFT_RDP_HOST_EDITIONS_URL.to_string(),
        };
    }
    if !product.is_empty() || !edition.is_empty() {
        return ConcurrentSessionHostAssessment {
            kind: ConcurrentSessionHostKind::SingleUserWindowsClient,
            incoming_rdp_host_supported: Some(true),
            concurrent_multi_user_supported: Some(false),
            eligible_for_rdp_concurrent_session_path: false,
            summary: "Standard Windows desktop editions are not treated as licensed concurrent RDP session hosts. This classification does not determine whether a separately implemented native local multiseat route is technically compatible.".to_string(),
            official_source_url: MICROSOFT_WINDOWS_DESKTOP_TERMS_URL.to_string(),
        };
    }

    ConcurrentSessionHostAssessment {
        kind: ConcurrentSessionHostKind::Unknown,
        incoming_rdp_host_supported: None,
        concurrent_multi_user_supported: None,
        eligible_for_rdp_concurrent_session_path: false,
        summary: "The Windows edition could not be classified as a supported concurrent RDP session host.".to_string(),
        official_source_url: MICROSOFT_RDP_HOST_EDITIONS_URL.to_string(),
    }
}

fn supported_multi_user_routes(
    assessment: &ConcurrentSessionHostAssessment,
) -> Vec<MultiUserSessionRoute> {
    vec![
        MultiUserSessionRoute {
            id: MultiUserSessionRouteId::WindowsServerRds,
            title: "Windows Server Remote Desktop Services".to_string(),
            current_host_matches: assessment.kind == ConcurrentSessionHostKind::WindowsServerRds,
            requirements: vec![
                "A supported Windows Server session host".to_string(),
                "An activated RDS license server and appropriate RDS CALs or subscription licenses".to_string(),
                "Two active user sessions and MaperLur seat bindings".to_string(),
            ],
            official_source_url: MICROSOFT_RDS_LICENSING_URL.to_string(),
        },
        MultiUserSessionRoute {
            id: MultiUserSessionRouteId::AzureVirtualDesktop,
            title: "Azure Virtual Desktop multi-session".to_string(),
            current_host_matches: assessment.kind
                == ConcurrentSessionHostKind::AzureVirtualDesktopMultiSession,
            requirements: vec![
                "A supported Azure Virtual Desktop host pool and session host".to_string(),
                "Eligible per-user Windows or Microsoft 365 licensing".to_string(),
                "A local display/input bridge from each MaperLur seat to its remote session".to_string(),
            ],
            official_source_url: MICROSOFT_AVD_OVERVIEW_URL.to_string(),
        },
        MultiUserSessionRoute {
            id: MultiUserSessionRouteId::LicensedVirtualMachines,
            title: "Separate licensed Windows virtual machines".to_string(),
            current_host_matches: false,
            requirements: vec![
                "One properly licensed Windows guest operating system per simultaneously used seat".to_string(),
                "A supported hypervisor and sufficient CPU, memory, GPU, storage, and display capacity".to_string(),
                "Per-seat display, keyboard/mouse, audio, and GPU routing or streaming".to_string(),
            ],
            official_source_url: MICROSOFT_WINDOWS_DESKTOP_TERMS_URL.to_string(),
        },
    ]
}

fn rds_findings(
    term_service_state: Option<&str>,
    remote_desktop_connections_allowed: Option<bool>,
    rdp_tcp_port: Option<u16>,
    rdp_tcp_listener_active: Option<bool>,
    firewall_allows_rdp_tcp: Option<bool>,
    term_service_error: Option<&str>,
    remote_desktop_policy_error: Option<&str>,
    rdp_tcp_port_error: Option<&str>,
    rdp_tcp_listener_error: Option<&str>,
    firewall_error: Option<&str>,
) -> (Vec<String>, Vec<String>) {
    let mut blockers = Vec::new();
    let mut warnings = Vec::new();

    match term_service_state {
        Some("running") => {}
        Some(state) => blockers.push(format!("TermService is {state}, not running.")),
        None => blockers.push(format!(
            "TermService state is unknown: {}.",
            term_service_error.unwrap_or("query failed")
        )),
    }

    match remote_desktop_connections_allowed {
        Some(true) => {}
        Some(false) => blockers
            .push("Remote Desktop connections are disabled by fDenyTSConnections.".to_string()),
        None => warnings.push(format!(
            "Remote Desktop policy could not be read: {}.",
            remote_desktop_policy_error.unwrap_or("registry query failed")
        )),
    }

    match (rdp_tcp_port, rdp_tcp_listener_active) {
        (Some(_), Some(true)) => {}
        (Some(port), Some(false)) => {
            blockers.push(format!(
                "No active TCP listener was found on RDP port {port}."
            ));
        }
        (Some(port), None) => warnings.push(format!(
            "RDP TCP listener state could not be read for port {port}: {}.",
            rdp_tcp_listener_error.unwrap_or("TCP table query failed")
        )),
        (None, _) => warnings.push(format!(
            "RDP TCP port could not be read: {}.",
            rdp_tcp_port_error.unwrap_or("registry query failed")
        )),
    }

    match firewall_allows_rdp_tcp {
        Some(true) => {}
        Some(false) => warnings.push(
            "No enabled inbound allow firewall rule was found for the configured RDP TCP port."
                .to_string(),
        ),
        None => warnings.push(format!(
            "Remote Desktop firewall rules could not be read: {}.",
            firewall_error.unwrap_or("firewall query failed")
        )),
    }

    (blockers, warnings)
}

fn firewall_rules_allow_rdp_tcp(rules: &[RdpFirewallRuleInfo], rdp_port: u16) -> bool {
    rules.iter().any(|rule| {
        value_eq(&rule.enabled, "true")
            && value_eq(&rule.direction, "inbound")
            && value_eq(&rule.action, "allow")
            && protocol_is_tcp(&rule.protocol)
            && port_filter_matches(&rule.local_port, rdp_port)
    })
}

fn value_eq(value: &str, expected: &str) -> bool {
    value.trim().eq_ignore_ascii_case(expected)
}

fn protocol_is_tcp(value: &str) -> bool {
    value_eq(value, "tcp") || value.trim() == "6"
}

fn port_filter_matches(value: &str, rdp_port: u16) -> bool {
    let value = value.trim();
    if value.eq_ignore_ascii_case("any") || value == "*" {
        return true;
    }

    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .any(|part| port_part_matches(part, rdp_port))
}

fn port_part_matches(part: &str, rdp_port: u16) -> bool {
    if part.eq_ignore_ascii_case("any") || part == "*" {
        return true;
    }
    if let Some((start, end)) = part.split_once('-') {
        let Ok(start) = start.trim().parse::<u16>() else {
            return false;
        };
        let Ok(end) = end.trim().parse::<u16>() else {
            return false;
        };
        return start <= rdp_port && rdp_port <= end;
    }

    part.parse::<u16>() == Ok(rdp_port)
}

fn edition_id_may_lack_rdp_host(edition_id: &str) -> bool {
    let edition = edition_id.to_ascii_lowercase();
    edition == "core"
        || edition.starts_with("core")
        || edition.contains("home")
        || edition.contains("starter")
}

#[cfg(windows)]
fn query_service_state(service_name: &str) -> Result<String, String> {
    use std::ptr;

    use windows_sys::Win32::System::Services::{
        OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
        SERVICE_CONTINUE_PENDING, SERVICE_PAUSE_PENDING, SERVICE_PAUSED, SERVICE_QUERY_STATUS,
        SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STOP_PENDING,
        SERVICE_STOPPED,
    };

    let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        return Err("OpenSCManagerW failed".to_string());
    }
    let _scm_guard = ServiceHandleGuard(scm);

    let service_name = wide_null(service_name);
    let service = unsafe { OpenServiceW(scm, service_name.as_ptr(), SERVICE_QUERY_STATUS) };
    if service.is_null() {
        return Err("OpenServiceW failed for TermService".to_string());
    }
    let _service_guard = ServiceHandleGuard(service);

    let mut status = SERVICE_STATUS::default();
    let ok = unsafe { QueryServiceStatus(service, &mut status) };
    if ok == 0 {
        return Err("QueryServiceStatus failed for TermService".to_string());
    }

    let label = match status.dwCurrentState {
        SERVICE_STOPPED => "stopped",
        SERVICE_START_PENDING => "start_pending",
        SERVICE_STOP_PENDING => "stop_pending",
        SERVICE_RUNNING => "running",
        SERVICE_CONTINUE_PENDING => "continue_pending",
        SERVICE_PAUSE_PENDING => "pause_pending",
        SERVICE_PAUSED => "paused",
        _ => "unknown",
    };
    Ok(label.to_string())
}

#[cfg(windows)]
fn tcp_listener_ports() -> Result<Vec<u16>, String> {
    use std::{ffi::c_void, mem, ptr};

    use windows_sys::Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
        NetworkManagement::IpHelper::{
            GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
        },
        Networking::WinSock::AF_INET,
    };

    let mut size = 0u32;
    let status = unsafe {
        GetExtendedTcpTable(
            ptr::null_mut(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if status != ERROR_INSUFFICIENT_BUFFER && status != NO_ERROR {
        return Err(format!(
            "GetExtendedTcpTable sizing failed with status {status}"
        ));
    }
    if size == 0 {
        return Ok(Vec::new());
    }

    let mut buffer = vec![0u8; size as usize];
    let status = unsafe {
        GetExtendedTcpTable(
            buffer.as_mut_ptr().cast::<c_void>(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if status != NO_ERROR {
        return Err(format!("GetExtendedTcpTable failed with status {status}"));
    }
    if buffer.len() < mem::size_of::<u32>() {
        return Err("TCP table response was too short".to_string());
    }

    let count = u32::from_ne_bytes(buffer[0..4].try_into().expect("slice length checked")) as usize;
    let row_size = mem::size_of::<MIB_TCPROW_OWNER_PID>();
    let rows_offset = mem::size_of::<u32>();
    let required = rows_offset.saturating_add(count.saturating_mul(row_size));
    if buffer.len() < required {
        return Err(format!(
            "TCP table response was too short for {count} listener row(s)"
        ));
    }

    let mut ports = Vec::with_capacity(count);
    for index in 0..count {
        let row_offset = rows_offset + index * row_size;
        let row = unsafe {
            ptr::read_unaligned(buffer[row_offset..].as_ptr().cast::<MIB_TCPROW_OWNER_PID>())
        };
        ports.push(tcp_table_port_to_host(row.dwLocalPort));
    }
    ports.sort_unstable();
    ports.dedup();
    Ok(ports)
}

#[cfg(windows)]
fn tcp_table_port_to_host(value: u32) -> u16 {
    u16::from_be((value & 0xffff) as u16)
}

#[cfg(windows)]
fn query_remote_desktop_firewall_rules() -> Result<Vec<RdpFirewallRuleInfo>, String> {
    use std::process::Command;

    let script = r#"
$ErrorActionPreference = 'Stop'
$rules = Get-NetFirewallRule -PolicyStore ActiveStore -Name 'RemoteDesktop-*' -ErrorAction SilentlyContinue | Where-Object { $_.Direction -eq 'Inbound' }
$items = foreach ($rule in $rules) {
    $filters = $rule | Get-NetFirewallPortFilter
    foreach ($filter in $filters) {
        [pscustomobject]@{
            name = [string]$rule.Name
            enabled = [string]$rule.Enabled
            direction = [string]$rule.Direction
            action = [string]$rule.Action
            profile = [string]$rule.Profile
            protocol = [string]$filter.Protocol
            local_port = [string]$filter.LocalPort
        }
    }
}
@($items) | ConvertTo-Json -Compress
"#;
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .output()
        .map_err(|error| format!("failed to run PowerShell firewall query: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!(
                "PowerShell firewall query exited with status {}",
                output.status
            )
        } else {
            stderr
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if stdout.is_empty() {
        return Ok(Vec::new());
    }
    parse_firewall_rules_json(&stdout)
}

#[cfg(not(windows))]
fn query_remote_desktop_firewall_rules() -> Result<Vec<RdpFirewallRuleInfo>, String> {
    Err("Remote Desktop firewall diagnostics are only available on Windows.".to_string())
}

fn parse_firewall_rules_json(value: &str) -> Result<Vec<RdpFirewallRuleInfo>, String> {
    let parsed: serde_json::Value = serde_json::from_str(value)
        .map_err(|error| format!("firewall JSON parse failed: {error}"))?;
    if parsed.is_null() {
        return Ok(Vec::new());
    }
    if let Ok(rules) = serde_json::from_value::<Vec<RdpFirewallRuleInfo>>(parsed.clone()) {
        return Ok(rules);
    }
    serde_json::from_value::<RdpFirewallRuleInfo>(parsed)
        .map(|rule| vec![rule])
        .map_err(|error| format!("firewall JSON shape was not recognized: {error}"))
}

#[cfg(windows)]
struct ServiceHandleGuard(windows_sys::Win32::System::Services::SC_HANDLE);

#[cfg(windows)]
impl Drop for ServiceHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::System::Services::CloseServiceHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn registry_string(key_path: &str, value_name: &str) -> Result<Option<String>, String> {
    use windows_sys::Win32::System::Registry::REG_SZ;

    let Some((kind, data)) = registry_value(key_path, value_name)? else {
        return Ok(None);
    };
    if kind != REG_SZ {
        return Err(format!("{value_name} is not REG_SZ"));
    }
    let words: Vec<u16> = data
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .take_while(|value| *value != 0)
        .collect();
    let value = String::from_utf16_lossy(&words).trim().to_string();
    Ok((!value.is_empty()).then_some(value))
}

#[cfg(windows)]
fn registry_dword(key_path: &str, value_name: &str) -> Result<Option<u32>, String> {
    use windows_sys::Win32::System::Registry::REG_DWORD;

    let Some((kind, data)) = registry_value(key_path, value_name)? else {
        return Ok(None);
    };
    if kind != REG_DWORD {
        return Err(format!("{value_name} is not REG_DWORD"));
    }
    if data.len() < 4 {
        return Err(format!("{value_name} DWORD data is too short"));
    }
    Ok(Some(u32::from_le_bytes([
        data[0], data[1], data[2], data[3],
    ])))
}

#[cfg(windows)]
fn registry_value(key_path: &str, value_name: &str) -> Result<Option<(u32, Vec<u8>)>, String> {
    use std::ptr;

    use windows_sys::Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{
            HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_VALUE_TYPE, RegOpenKeyExW, RegQueryValueExW,
        },
    };

    let mut key: HKEY = ptr::null_mut();
    let key_path = wide_null(key_path);
    let status =
        unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, key_path.as_ptr(), 0, KEY_READ, &mut key) };
    if status != ERROR_SUCCESS {
        return Err(format!("RegOpenKeyExW failed with status {status}"));
    }
    let _guard = RegistryKeyGuard(key);

    let value_name = wide_null(value_name);
    let mut kind: REG_VALUE_TYPE = 0;
    let mut byte_count = 0u32;
    let status = unsafe {
        RegQueryValueExW(
            key,
            value_name.as_ptr(),
            ptr::null(),
            &mut kind,
            ptr::null_mut(),
            &mut byte_count,
        )
    };
    if status != ERROR_SUCCESS {
        return Ok(None);
    }

    let mut data = vec![0u8; byte_count as usize];
    let status = unsafe {
        RegQueryValueExW(
            key,
            value_name.as_ptr(),
            ptr::null(),
            &mut kind,
            data.as_mut_ptr(),
            &mut byte_count,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!("RegQueryValueExW failed with status {status}"));
    }
    data.truncate(byte_count as usize);
    Ok(Some((kind, data)))
}

#[cfg(windows)]
struct RegistryKeyGuard(windows_sys::Win32::System::Registry::HKEY);

#[cfg(windows)]
impl Drop for RegistryKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::System::Registry::RegCloseKey(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::{
        ConcurrentSessionHostKind, RdpFirewallRuleInfo, assess_concurrent_session_host,
        edition_id_may_lack_rdp_host, firewall_rules_allow_rdp_tcp, parse_firewall_rules_json,
        rds_findings,
    };

    #[test]
    fn rds_findings_allow_running_service_and_enabled_rdp() {
        let (blockers, warnings) = rds_findings(
            Some("running"),
            Some(true),
            Some(3389),
            Some(true),
            Some(true),
            None,
            None,
            None,
            None,
            None,
        );
        assert!(blockers.is_empty());
        assert!(warnings.is_empty());
    }

    #[test]
    fn rds_findings_block_stopped_service_and_disabled_rdp() {
        let (blockers, warnings) = rds_findings(
            Some("stopped"),
            Some(false),
            Some(3389),
            Some(true),
            Some(true),
            None,
            None,
            None,
            None,
            None,
        );
        assert!(blockers.iter().any(|item| item.contains("TermService")));
        assert!(
            blockers
                .iter()
                .any(|item| item.contains("fDenyTSConnections"))
        );
        assert!(warnings.is_empty());
    }

    #[test]
    fn rds_findings_block_missing_rdp_listener() {
        let (blockers, warnings) = rds_findings(
            Some("running"),
            Some(true),
            Some(3390),
            Some(false),
            Some(true),
            None,
            None,
            None,
            None,
            None,
        );

        assert!(blockers.iter().any(|item| item.contains("RDP port 3390")));
        assert!(warnings.is_empty());
    }

    #[test]
    fn rds_findings_warn_when_rdp_port_is_unknown() {
        let (blockers, warnings) = rds_findings(
            Some("running"),
            Some(true),
            None,
            None,
            None,
            None,
            None,
            Some("missing"),
            None,
            Some("missing"),
        );

        assert!(blockers.is_empty());
        assert!(warnings.iter().any(|item| item.contains("RDP TCP port")));
    }

    #[test]
    fn rds_findings_warn_when_firewall_does_not_allow_rdp() {
        let (blockers, warnings) = rds_findings(
            Some("running"),
            Some(true),
            Some(3389),
            Some(true),
            Some(false),
            None,
            None,
            None,
            None,
            None,
        );

        assert!(blockers.is_empty());
        assert!(warnings.iter().any(|item| item.contains("firewall rule")));
    }

    #[test]
    fn firewall_rule_matching_accepts_any_range_and_exact_ports() {
        assert!(firewall_rules_allow_rdp_tcp(
            &[firewall_rule("True", "Inbound", "Allow", "TCP", "3389")],
            3389
        ));
        assert!(firewall_rules_allow_rdp_tcp(
            &[firewall_rule(
                "True",
                "Inbound",
                "Allow",
                "TCP",
                "3300-3390"
            )],
            3389
        ));
        assert!(firewall_rules_allow_rdp_tcp(
            &[firewall_rule("True", "Inbound", "Allow", "6", "Any")],
            3389
        ));
        assert!(!firewall_rules_allow_rdp_tcp(
            &[firewall_rule("False", "Inbound", "Allow", "TCP", "3389")],
            3389
        ));
        assert!(!firewall_rules_allow_rdp_tcp(
            &[firewall_rule("True", "Inbound", "Block", "TCP", "3389")],
            3389
        ));
    }

    #[test]
    fn firewall_json_parser_accepts_array_and_single_object() {
        let array = parse_firewall_rules_json(
            r#"[{"name":"RemoteDesktop-UserMode-In-TCP","enabled":"True","direction":"Inbound","action":"Allow","profile":"Any","protocol":"TCP","local_port":"3389"}]"#,
        )
        .expect("array json");
        assert_eq!(array.len(), 1);

        let single = parse_firewall_rules_json(
            r#"{"name":"RemoteDesktop-UserMode-In-TCP","enabled":"True","direction":"Inbound","action":"Allow","profile":"Any","protocol":"TCP","local_port":"3389"}"#,
        )
        .expect("single json");
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].local_port, "3389");
    }

    #[test]
    fn edition_id_warns_for_home_core_editions() {
        assert!(edition_id_may_lack_rdp_host("Core"));
        assert!(edition_id_may_lack_rdp_host("CoreCountrySpecific"));
        assert!(edition_id_may_lack_rdp_host("Home"));
        assert!(!edition_id_may_lack_rdp_host("Professional"));
        assert!(!edition_id_may_lack_rdp_host("Enterprise"));
    }

    #[test]
    fn concurrent_host_assessment_blocks_home_and_standard_client_editions() {
        let home = assess_concurrent_session_host(
            Some("Windows 10 Home China"),
            Some("CoreCountrySpecific"),
        );
        assert_eq!(home.kind, ConcurrentSessionHostKind::UnsupportedWindowsHome);
        assert_eq!(home.incoming_rdp_host_supported, Some(false));
        assert!(!home.eligible_for_rdp_concurrent_session_path);
        assert!(home.summary.contains("local RDP route"));

        let professional =
            assess_concurrent_session_host(Some("Windows 11 Pro"), Some("Professional"));
        assert_eq!(
            professional.kind,
            ConcurrentSessionHostKind::SingleUserWindowsClient
        );
        assert_eq!(professional.incoming_rdp_host_supported, Some(true));
        assert_eq!(professional.concurrent_multi_user_supported, Some(false));
        assert!(!professional.eligible_for_rdp_concurrent_session_path);
    }

    #[test]
    fn concurrent_host_assessment_accepts_server_and_avd_multisession() {
        let server =
            assess_concurrent_session_host(Some("Windows Server 2025"), Some("ServerDatacenter"));
        assert_eq!(server.kind, ConcurrentSessionHostKind::WindowsServerRds);
        assert!(server.eligible_for_rdp_concurrent_session_path);

        let avd = assess_concurrent_session_host(
            Some("Windows 11 Enterprise multi-session"),
            Some("ServerRdsh"),
        );
        assert_eq!(
            avd.kind,
            ConcurrentSessionHostKind::AzureVirtualDesktopMultiSession
        );
        assert!(avd.eligible_for_rdp_concurrent_session_path);
    }

    fn firewall_rule(
        enabled: &str,
        direction: &str,
        action: &str,
        protocol: &str,
        local_port: &str,
    ) -> RdpFirewallRuleInfo {
        RdpFirewallRuleInfo {
            name: "RemoteDesktop-UserMode-In-TCP".to_string(),
            enabled: enabled.to_string(),
            direction: direction.to_string(),
            action: action.to_string(),
            profile: "Any".to_string(),
            protocol: protocol.to_string(),
            local_port: local_port.to_string(),
        }
    }
}
