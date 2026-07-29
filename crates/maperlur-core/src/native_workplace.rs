use std::{
    collections::HashSet,
    env, fs,
    mem::size_of,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    DisplayTopologySnapshot, ProjectConfig, WindowsSessionInfo, enumerate_windows_sessions,
    query_display_topology,
};

pub const NATIVE_WORKPLACE_ROUTE: &str = "maperlur_native_local";
pub const NATIVE_WORKPLACE_ABI_VERSION: u32 = 1;
pub const NATIVE_WORKPLACE_DEVICE_DOS_PATH: &str = r"\\.\MaperLurWorkplace";
pub const NATIVE_WORKPLACE_DEVICE_NT_NAME: &str = r"\Device\MaperLurWorkplace";
pub const NATIVE_WORKPLACE_QUERY_CAPABILITIES_MASK: u32 = 1;
pub const NATIVE_WORKPLACE_CAPABILITY_CONTROL_DEVICE: u32 = 1;
pub const WDK_NUGET_SOURCE_URL: &str =
    "https://learn.microsoft.com/en-us/windows-hardware/drivers/install-the-wdk-using-nuget";
pub const WDK_DOWNLOAD_SOURCE_URL: &str =
    "https://learn.microsoft.com/en-us/windows-hardware/drivers/download-the-wdk";
pub const WINDOW_STATION_SOURCE_URL: &str = "https://learn.microsoft.com/en-us/windows/win32/winstation/window-station-and-desktop-creation";
pub const CREDENTIAL_PROVIDER_SOURCE_URL: &str =
    "https://learn.microsoft.com/en-us/windows/win32/secauthn/credential-providers-in-windows";

const FILE_DEVICE_MAPERLUR_WORKPLACE: u32 = 0x8000;
const FILE_READ_DATA: u32 = 0x0001;
const FILE_WRITE_DATA: u32 = 0x0002;
const METHOD_BUFFERED: u32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u32)]
pub enum NativeWorkplaceOperation {
    QueryCapabilities = 0x800,
    PrepareWorkplace = 0x801,
    AttachDisplay = 0x802,
    AttachInputDevice = 0x803,
    ActivateWorkplace = 0x804,
    DeactivateWorkplace = 0x805,
    DestroyWorkplace = 0x806,
}

impl NativeWorkplaceOperation {
    pub const ALL: [Self; 7] = [
        Self::QueryCapabilities,
        Self::PrepareWorkplace,
        Self::AttachDisplay,
        Self::AttachInputDevice,
        Self::ActivateWorkplace,
        Self::DeactivateWorkplace,
        Self::DestroyWorkplace,
    ];

    pub const fn function_code(self) -> u32 {
        self as u32
    }

    pub const fn ioctl_code(self) -> u32 {
        ctl_code(
            FILE_DEVICE_MAPERLUR_WORKPLACE,
            self.function_code(),
            METHOD_BUFFERED,
            FILE_READ_DATA | FILE_WRITE_DATA,
        )
    }

    pub fn from_function_code(value: u32) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|operation| operation.function_code() == value)
    }
}

pub const fn ctl_code(device_type: u32, function: u32, method: u32, access: u32) -> u32 {
    (device_type << 16) | (access << 14) | (function << 2) | method
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub struct NativeWorkplaceRequestHeader {
    pub size: u32,
    pub abi_version: u32,
    pub operation: u32,
    pub flags: u32,
    pub request_id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub struct NativeWorkplaceCapabilitiesResponse {
    pub size: u32,
    pub abi_version: u32,
    pub implemented_operations_mask: u32,
    pub capability_flags: u32,
    pub request_id: u64,
}

impl NativeWorkplaceCapabilitiesResponse {
    pub fn query_only(request_id: u64) -> Self {
        Self {
            size: size_of::<Self>() as u32,
            abi_version: NATIVE_WORKPLACE_ABI_VERSION,
            implemented_operations_mask: NATIVE_WORKPLACE_QUERY_CAPABILITIES_MASK,
            capability_flags: NATIVE_WORKPLACE_CAPABILITY_CONTROL_DEVICE,
            request_id,
        }
    }
}

impl NativeWorkplaceRequestHeader {
    pub fn new(operation: NativeWorkplaceOperation, request_size: usize, request_id: u64) -> Self {
        Self {
            size: u32::try_from(request_size).unwrap_or(u32::MAX),
            abi_version: NATIVE_WORKPLACE_ABI_VERSION,
            operation: operation.function_code(),
            flags: 0,
            request_id,
        }
    }

    pub fn validate(
        self,
        received_size: usize,
    ) -> Result<NativeWorkplaceOperation, NativeWorkplaceProtocolError> {
        if self.abi_version != NATIVE_WORKPLACE_ABI_VERSION {
            return Err(NativeWorkplaceProtocolError::UnsupportedAbiVersion {
                expected: NATIVE_WORKPLACE_ABI_VERSION,
                actual: self.abi_version,
            });
        }
        let minimum = size_of::<Self>();
        if (self.size as usize) < minimum || self.size as usize > received_size {
            return Err(NativeWorkplaceProtocolError::InvalidRequestSize {
                minimum,
                declared: self.size as usize,
                received: received_size,
            });
        }
        if self.flags != 0 {
            return Err(NativeWorkplaceProtocolError::UnsupportedFlags(self.flags));
        }
        if self.request_id == 0 {
            return Err(NativeWorkplaceProtocolError::MissingRequestId);
        }
        NativeWorkplaceOperation::from_function_code(self.operation).ok_or(
            NativeWorkplaceProtocolError::UnknownOperation(self.operation),
        )
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum NativeWorkplaceProtocolError {
    #[error("unsupported native-workplace ABI version {actual}; expected {expected}")]
    UnsupportedAbiVersion { expected: u32, actual: u32 },
    #[error(
        "invalid native-workplace request size: declared={declared}, received={received}, minimum={minimum}"
    )]
    InvalidRequestSize {
        minimum: usize,
        declared: usize,
        received: usize,
    },
    #[error("unsupported native-workplace request flags 0x{0:08x}")]
    UnsupportedFlags(u32),
    #[error("native-workplace request id must be non-zero")]
    MissingRequestId,
    #[error("unknown native-workplace operation 0x{0:08x}")]
    UnknownOperation(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeWorkplaceProtocolOperation {
    pub operation: NativeWorkplaceOperation,
    pub function_code: u32,
    pub ioctl_code: u32,
    pub owner: NativeWorkplaceOperationOwner,
    pub implemented_in_driver_scaffold: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeWorkplaceOperationOwner {
    UserModeBroker,
    KernelDriver,
    BrokerAndDriver,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeWorkplaceDriverContract {
    pub schema_version: u32,
    pub abi_version: u32,
    pub device_dos_path: String,
    pub device_nt_name: String,
    pub request_header_size: usize,
    pub credentials_allowed_in_driver_requests: bool,
    pub broker_owns_authentication_and_session_lifecycle: bool,
    pub driver_owns_display_and_input_enforcement: bool,
    pub required_device_acl: String,
    pub implemented_operations_mask: u32,
    pub operations: Vec<NativeWorkplaceProtocolOperation>,
}

impl NativeWorkplaceDriverContract {
    pub fn version_one() -> Self {
        let operation = |operation, owner, implemented_in_driver_scaffold, summary: &str| {
            NativeWorkplaceProtocolOperation {
                operation,
                function_code: operation.function_code(),
                ioctl_code: operation.ioctl_code(),
                owner,
                implemented_in_driver_scaffold,
                summary: summary.to_string(),
            }
        };
        Self {
            schema_version: 1,
            abi_version: NATIVE_WORKPLACE_ABI_VERSION,
            device_dos_path: NATIVE_WORKPLACE_DEVICE_DOS_PATH.to_string(),
            device_nt_name: NATIVE_WORKPLACE_DEVICE_NT_NAME.to_string(),
            request_header_size: size_of::<NativeWorkplaceRequestHeader>(),
            credentials_allowed_in_driver_requests: false,
            broker_owns_authentication_and_session_lifecycle: true,
            driver_owns_display_and_input_enforcement: true,
            required_device_acl:
                "LocalSystem and elevated Administrators only; deny unprivileged opens".to_string(),
            implemented_operations_mask: NATIVE_WORKPLACE_QUERY_CAPABILITIES_MASK,
            operations: vec![
                operation(
                    NativeWorkplaceOperation::QueryCapabilities,
                    NativeWorkplaceOperationOwner::KernelDriver,
                    true,
                    "Negotiate ABI and report supported workplace/display/input capabilities.",
                ),
                operation(
                    NativeWorkplaceOperation::PrepareWorkplace,
                    NativeWorkplaceOperationOwner::BrokerAndDriver,
                    false,
                    "Register a broker-created Windows session id; this operation never authenticates a user.",
                ),
                operation(
                    NativeWorkplaceOperation::AttachDisplay,
                    NativeWorkplaceOperationOwner::KernelDriver,
                    false,
                    "Bind an adapter LUID plus source/target id to a prepared workplace.",
                ),
                operation(
                    NativeWorkplaceOperation::AttachInputDevice,
                    NativeWorkplaceOperationOwner::KernelDriver,
                    false,
                    "Bind an already resolved keyboard or mouse device identity to a workplace.",
                ),
                operation(
                    NativeWorkplaceOperation::ActivateWorkplace,
                    NativeWorkplaceOperationOwner::BrokerAndDriver,
                    false,
                    "Atomically activate the prepared bindings after broker-side validation.",
                ),
                operation(
                    NativeWorkplaceOperation::DeactivateWorkplace,
                    NativeWorkplaceOperationOwner::BrokerAndDriver,
                    false,
                    "Fail safe to the physical console before releasing workplace resources.",
                ),
                operation(
                    NativeWorkplaceOperation::DestroyWorkplace,
                    NativeWorkplaceOperationOwner::BrokerAndDriver,
                    false,
                    "Remove an inactive workplace and all device bindings.",
                ),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeWorkplaceBrokerState {
    Idle,
    AwaitingInteractiveSession,
    SessionObserved,
    InteractiveWorkplaceVerified,
    BindingsIncomplete,
    ReadyToActivate,
    Active,
    Stopped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum NativeWorkplaceBrokerEvent {
    Begin {
        workplace_id: u64,
        expected_qualified_user: String,
    },
    ObserveInteractiveSession {
        session_id: u32,
        qualified_user: String,
    },
    VerifyInteractiveDesktop {
        session_id: u32,
        desktop: String,
    },
    AttachDisplay {
        session_id: u32,
    },
    AttachInput {
        session_id: u32,
    },
    Activate {
        session_id: u32,
    },
    Deactivate,
    Fail {
        reason: String,
    },
    Reset,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeWorkplaceBrokerSnapshot {
    pub schema_version: u32,
    pub state: NativeWorkplaceBrokerState,
    pub workplace_id: Option<u64>,
    pub expected_qualified_user: Option<String>,
    pub session_id: Option<u32>,
    pub interactive_desktop_verified: bool,
    pub display_attached: bool,
    pub input_attached: bool,
    pub active: bool,
    pub failure: Option<String>,
}

impl Default for NativeWorkplaceBrokerSnapshot {
    fn default() -> Self {
        Self {
            schema_version: 1,
            state: NativeWorkplaceBrokerState::Idle,
            workplace_id: None,
            expected_qualified_user: None,
            session_id: None,
            interactive_desktop_verified: false,
            display_attached: false,
            input_attached: false,
            active: false,
            failure: None,
        }
    }
}

impl NativeWorkplaceBrokerSnapshot {
    pub fn apply(
        &mut self,
        event: NativeWorkplaceBrokerEvent,
    ) -> Result<(), NativeWorkplaceBrokerError> {
        match event {
            NativeWorkplaceBrokerEvent::Begin {
                workplace_id,
                expected_qualified_user,
            } => {
                self.require_state(&[
                    NativeWorkplaceBrokerState::Idle,
                    NativeWorkplaceBrokerState::Stopped,
                ])?;
                let expected_qualified_user = expected_qualified_user.trim();
                if workplace_id == 0 {
                    return Err(NativeWorkplaceBrokerError::InvalidWorkplaceId);
                }
                if expected_qualified_user.is_empty() {
                    return Err(NativeWorkplaceBrokerError::MissingExpectedUser);
                }
                *self = Self {
                    state: NativeWorkplaceBrokerState::AwaitingInteractiveSession,
                    workplace_id: Some(workplace_id),
                    expected_qualified_user: Some(expected_qualified_user.to_string()),
                    ..Self::default()
                };
            }
            NativeWorkplaceBrokerEvent::ObserveInteractiveSession {
                session_id,
                qualified_user,
            } => {
                self.require_state(&[NativeWorkplaceBrokerState::AwaitingInteractiveSession])?;
                if session_id == 0 {
                    return Err(NativeWorkplaceBrokerError::SessionZeroIsNotInteractive);
                }
                let expected = self.expected_qualified_user.as_deref().unwrap_or_default();
                if !users_match(expected, &qualified_user) {
                    return Err(NativeWorkplaceBrokerError::UnexpectedUser {
                        expected: expected.to_string(),
                        actual: qualified_user,
                    });
                }
                self.session_id = Some(session_id);
                self.state = NativeWorkplaceBrokerState::SessionObserved;
            }
            NativeWorkplaceBrokerEvent::VerifyInteractiveDesktop {
                session_id,
                desktop,
            } => {
                self.require_state(&[NativeWorkplaceBrokerState::SessionObserved])?;
                self.require_session(session_id)?;
                if !desktop.eq_ignore_ascii_case(r"WinSta0\default") {
                    return Err(NativeWorkplaceBrokerError::NonInteractiveDesktop(desktop));
                }
                self.interactive_desktop_verified = true;
                self.state = NativeWorkplaceBrokerState::InteractiveWorkplaceVerified;
            }
            NativeWorkplaceBrokerEvent::AttachDisplay { session_id } => {
                self.require_binding_state()?;
                self.require_session(session_id)?;
                self.display_attached = true;
                self.refresh_binding_state();
            }
            NativeWorkplaceBrokerEvent::AttachInput { session_id } => {
                self.require_binding_state()?;
                self.require_session(session_id)?;
                self.input_attached = true;
                self.refresh_binding_state();
            }
            NativeWorkplaceBrokerEvent::Activate { session_id } => {
                self.require_state(&[NativeWorkplaceBrokerState::ReadyToActivate])?;
                self.require_session(session_id)?;
                if !self.interactive_desktop_verified
                    || !self.display_attached
                    || !self.input_attached
                {
                    return Err(NativeWorkplaceBrokerError::BindingsIncomplete);
                }
                self.active = true;
                self.state = NativeWorkplaceBrokerState::Active;
            }
            NativeWorkplaceBrokerEvent::Deactivate => {
                self.require_state(&[NativeWorkplaceBrokerState::Active])?;
                self.active = false;
                self.display_attached = false;
                self.input_attached = false;
                self.state = NativeWorkplaceBrokerState::Stopped;
            }
            NativeWorkplaceBrokerEvent::Fail { reason } => {
                self.active = false;
                self.failure = Some(if reason.trim().is_empty() {
                    "unspecified broker failure".to_string()
                } else {
                    reason
                });
                self.state = NativeWorkplaceBrokerState::Failed;
            }
            NativeWorkplaceBrokerEvent::Reset => {
                self.require_state(&[
                    NativeWorkplaceBrokerState::Stopped,
                    NativeWorkplaceBrokerState::Failed,
                ])?;
                *self = Self::default();
            }
        }
        Ok(())
    }

    fn require_state(
        &self,
        allowed: &[NativeWorkplaceBrokerState],
    ) -> Result<(), NativeWorkplaceBrokerError> {
        if allowed.contains(&self.state) {
            Ok(())
        } else {
            Err(NativeWorkplaceBrokerError::InvalidTransition { state: self.state })
        }
    }

    fn require_session(&self, actual: u32) -> Result<(), NativeWorkplaceBrokerError> {
        let expected = self
            .session_id
            .ok_or(NativeWorkplaceBrokerError::SessionNotObserved)?;
        if expected == actual {
            Ok(())
        } else {
            Err(NativeWorkplaceBrokerError::WrongSession { expected, actual })
        }
    }

    fn require_binding_state(&self) -> Result<(), NativeWorkplaceBrokerError> {
        self.require_state(&[
            NativeWorkplaceBrokerState::InteractiveWorkplaceVerified,
            NativeWorkplaceBrokerState::BindingsIncomplete,
            NativeWorkplaceBrokerState::ReadyToActivate,
        ])
    }

    fn refresh_binding_state(&mut self) {
        self.state = if self.display_attached && self.input_attached {
            NativeWorkplaceBrokerState::ReadyToActivate
        } else {
            NativeWorkplaceBrokerState::BindingsIncomplete
        };
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum NativeWorkplaceBrokerError {
    #[error("invalid broker transition from {state:?}")]
    InvalidTransition { state: NativeWorkplaceBrokerState },
    #[error("workplace id must be non-zero")]
    InvalidWorkplaceId,
    #[error("expected qualified user is required")]
    MissingExpectedUser,
    #[error("session 0 cannot be accepted as an interactive user workplace")]
    SessionZeroIsNotInteractive,
    #[error("observed user '{actual}' does not match expected user '{expected}'")]
    UnexpectedUser { expected: String, actual: String },
    #[error("interactive session has not been observed")]
    SessionNotObserved,
    #[error("event targeted session {actual}, but workplace belongs to session {expected}")]
    WrongSession { expected: u32, actual: u32 },
    #[error("desktop '{0}' is not WinSta0\\default")]
    NonInteractiveDesktop(String),
    #[error("display and input bindings must both be ready before activation")]
    BindingsIncomplete,
}

fn users_match(expected: &str, actual: &str) -> bool {
    expected.trim().eq_ignore_ascii_case(actual.trim())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeWorkplaceBrokerContract {
    pub schema_version: u32,
    pub credentials_accepted: bool,
    pub session_zero_accepted_as_interactive: bool,
    pub required_interactive_desktop: String,
    pub activation_requires: Vec<String>,
    pub fail_safe_state: NativeWorkplaceBrokerState,
    pub initial_snapshot: NativeWorkplaceBrokerSnapshot,
}

impl NativeWorkplaceBrokerContract {
    pub fn version_one() -> Self {
        Self {
            schema_version: 1,
            credentials_accepted: false,
            session_zero_accepted_as_interactive: false,
            required_interactive_desktop: r"WinSta0\default".to_string(),
            activation_requires: vec![
                "matching qualified Windows user".to_string(),
                "non-zero interactive session id".to_string(),
                r"verified WinSta0\default in the same session".to_string(),
                "display binding for the same session".to_string(),
                "input binding for the same session".to_string(),
            ],
            fail_safe_state: NativeWorkplaceBrokerState::Failed,
            initial_snapshot: NativeWorkplaceBrokerSnapshot::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeWorkplaceStageId {
    DisplayFabric,
    DriverContract,
    DriverToolchain,
    InteractiveSessionCreation,
    InteractiveWindowStation,
    SessionDisplayBinding,
    InputIsolation,
    SessionProcessLaunch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeWorkplaceStageStatus {
    Implemented,
    Prototype,
    Missing,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeWorkplaceStage {
    pub id: NativeWorkplaceStageId,
    pub status: NativeWorkplaceStageStatus,
    pub summary: String,
    pub evidence: Vec<String>,
    pub blockers: Vec<String>,
    pub next_action: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeDriverToolchainProbe {
    pub schema_version: u32,
    pub host_is_windows: bool,
    pub windows_kits_root: Option<String>,
    pub sdk_version: Option<String>,
    pub user_mode_sdk_headers_present: bool,
    pub wdk_kernel_headers_present: bool,
    pub wdk_kernel_libraries_present: bool,
    pub kmdf_headers_present: bool,
    pub inf2cat_present: bool,
    pub signtool_present: bool,
    pub msbuild_present: bool,
    pub driver_scaffold_present: bool,
    pub project_wdk_nuget_restored: bool,
    pub official_wdk_nuget_cached: bool,
    pub ready_for_driver_build: bool,
    pub blockers: Vec<String>,
    pub official_sources: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NativeWorkplacePlan {
    pub schema_version: u32,
    pub route: String,
    pub open_source_only: bool,
    pub external_paid_backend_used: bool,
    pub windows_home_rdp_host_required: bool,
    pub configured_enabled_seat_count: usize,
    pub configured_distinct_user_count: usize,
    pub logged_on_user_session_count: usize,
    pub interactive_user_session_count: usize,
    pub display_topology: Option<DisplayTopologySnapshot>,
    pub display_topology_probe_error: Option<String>,
    pub driver_toolchain: NativeDriverToolchainProbe,
    pub driver_contract: NativeWorkplaceDriverContract,
    pub broker_contract: NativeWorkplaceBrokerContract,
    pub stages: Vec<NativeWorkplaceStage>,
    pub completed_stage_count: usize,
    pub ready_for_native_workplace_experiment: bool,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub recommended_next_action: String,
    pub official_sources: Vec<String>,
}

pub fn build_current_native_workplace_plan(config: &ProjectConfig) -> NativeWorkplacePlan {
    let (display_topology, display_topology_probe_error) = match query_display_topology() {
        Ok(snapshot) => (Some(snapshot), None),
        Err(error) => (None, Some(error.to_string())),
    };
    build_native_workplace_plan(
        config,
        display_topology,
        display_topology_probe_error,
        enumerate_windows_sessions(),
        probe_native_driver_toolchain(),
    )
}

pub fn build_native_workplace_plan(
    config: &ProjectConfig,
    display_topology: Option<DisplayTopologySnapshot>,
    display_topology_probe_error: Option<String>,
    windows_sessions: Vec<WindowsSessionInfo>,
    driver_toolchain: NativeDriverToolchainProbe,
) -> NativeWorkplacePlan {
    let configured_enabled_seat_count = config.seats.iter().filter(|seat| seat.enabled).count();
    let configured_distinct_user_count = config
        .seats
        .iter()
        .filter(|seat| seat.enabled)
        .filter_map(|seat| seat.windows_user.as_deref())
        .map(str::trim)
        .filter(|user| !user.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<HashSet<_>>()
        .len();
    let logged_on_user_session_count = windows_sessions
        .iter()
        .filter(|session| session.qualified_user().is_some() && session.state.is_logged_on())
        .count();
    let interactive_user_session_count = windows_sessions
        .iter()
        .filter(|session| {
            session.qualified_user().is_some() && session.state.is_interactive_candidate()
        })
        .count();

    let display_stage = display_stage(
        display_topology.as_ref(),
        display_topology_probe_error.as_deref(),
    );
    let toolchain_stage = toolchain_stage(&driver_toolchain);
    let stages = vec![
        display_stage,
        NativeWorkplaceStage {
            id: NativeWorkplaceStageId::DriverContract,
            status: NativeWorkplaceStageStatus::Implemented,
            summary: "Versioned broker/driver ABI is defined without a proprietary runtime backend."
                .to_string(),
            evidence: vec![
                format!(
                    "ABI v{} exposes {} bounded operations and forbids credentials in driver requests.",
                    NATIVE_WORKPLACE_ABI_VERSION,
                    NativeWorkplaceOperation::ALL.len()
                ),
                "The inert KMDF source scaffold implements QueryCapabilities only; all mutating operations return STATUS_NOT_IMPLEMENTED."
                    .to_string(),
            ],
            blockers: Vec::new(),
            next_action: "Keep the Rust and C protocol definitions byte-for-byte synchronized."
                .to_string(),
        },
        toolchain_stage,
        NativeWorkplaceStage {
            id: NativeWorkplaceStageId::InteractiveSessionCreation,
            status: NativeWorkplaceStageStatus::Missing,
            summary: "MaperLur does not yet create a second native local interactive Windows session."
                .to_string(),
            evidence: vec![format!(
                "Observed {interactive_user_session_count} active/connected user session(s); {logged_on_user_session_count} logged-on user session(s)."
            ), "The credential-free broker state machine rejects session 0, user mismatches, non-WinSta0 desktops, cross-session bindings, and activation before display+input are ready.".to_string()],
            blockers: vec![
                "A supported broker/session-manager path that creates a distinct local session id is not implemented."
                    .to_string(),
                "A Credential Provider collects credentials but is not itself a session-isolation or enforcement mechanism."
                    .to_string(),
            ],
            next_action: "Implement a credential-free broker state machine around the supported logon boundary; keep authentication inside Winlogon/LSA and never send passwords to the driver."
                .to_string(),
        },
        NativeWorkplaceStage {
            id: NativeWorkplaceStageId::InteractiveWindowStation,
            status: NativeWorkplaceStageStatus::Missing,
            summary: "A second visible per-session WinSta0\\default workplace is not yet owned by MaperLur."
                .to_string(),
            evidence: vec![
                "Creating an ordinary desktop or service window station does not create another interactive workplace."
                    .to_string(),
            ],
            blockers: vec![
                "Windows creates and associates the interactive WinSta0 during interactive logon; a service-created window station is noninteractive."
                    .to_string(),
            ],
            next_action: "Bind the broker-created session to its system-created WinSta0\\default and prove visibility without switching the foreground console."
                .to_string(),
        },
        NativeWorkplaceStage {
            id: NativeWorkplaceStageId::SessionDisplayBinding,
            status: NativeWorkplaceStageStatus::Missing,
            summary: "Display targets can be discovered, but no target is isolated to a second session/workplace."
                .to_string(),
            evidence: display_topology
                .as_ref()
                .map(|snapshot| {
                    vec![format!(
                        "CCD sees {} active target(s), {} unique active rectangle(s), Parsec target available={}.",
                        snapshot.active_target_count,
                        snapshot.active_source_rect_count,
                        snapshot.parsec_target_available
                    )]
                })
                .unwrap_or_default(),
            blockers: vec![
                "Extended desktop geometry is not the same as per-session display ownership."
                    .to_string(),
                "The MaperLur workplace display-binding driver path is not implemented."
                    .to_string(),
            ],
            next_action: "Implement AttachDisplay against adapter LUID/source/target identities after the driver build scaffold exists."
                .to_string(),
        },
        NativeWorkplaceStage {
            id: NativeWorkplaceStageId::InputIsolation,
            status: NativeWorkplaceStageStatus::Prototype,
            summary: "Cross-session routing and ACK-gated fallback exist, but kernel keyboard/mouse ownership is not implemented."
                .to_string(),
            evidence: vec![
                "The service/seat-host prototype routes versioned packets and restores original input when injection or ACK fails."
                    .to_string(),
            ],
            blockers: vec![
                "No signed MaperLur keyboard/mouse filter has proven suppression and per-workplace reinjection on this machine."
                    .to_string(),
            ],
            next_action: "Build the signed KMDF filter and map stable device identities to workplace ids before enabling suppression."
                .to_string(),
        },
        NativeWorkplaceStage {
            id: NativeWorkplaceStageId::SessionProcessLaunch,
            status: NativeWorkplaceStageStatus::Prototype,
            summary: "LocalSystem can plan/launch into an existing session, but it cannot create the missing interactive workplace."
                .to_string(),
            evidence: vec![
                "WTSQueryUserToken/CreateProcessAsUserW launcher and explicit SCM lifecycle dry-runs are implemented."
                    .to_string(),
            ],
            blockers: vec![
                "The launcher requires a real existing session id and visible workplace evidence."
                    .to_string(),
            ],
            next_action: "Connect the launcher only after the native broker reports an active workplace."
                .to_string(),
        },
    ];

    let completed_stage_count = stages
        .iter()
        .filter(|stage| stage.status == NativeWorkplaceStageStatus::Implemented)
        .count();
    let blockers = stages
        .iter()
        .flat_map(|stage| stage.blockers.iter().cloned())
        .collect::<Vec<_>>();
    let ready_for_native_workplace_experiment = stages
        .iter()
        .all(|stage| stage.status == NativeWorkplaceStageStatus::Implemented)
        && configured_enabled_seat_count >= 2
        && configured_distinct_user_count >= 2
        && interactive_user_session_count >= 2;

    let recommended_next_action = if !driver_toolchain.ready_for_driver_build {
        "Acquire a compatible official WDK toolchain (prefer the Microsoft.Windows.WDK.x64 NuGet route), then build the inert MaperLurWorkplace driver scaffold; do not install or start it during foreground use."
            .to_string()
    } else {
        "Build and test the inert MaperLurWorkplace driver scaffold, then implement QueryCapabilities before any display/input binding operation."
            .to_string()
    };

    NativeWorkplacePlan {
        schema_version: 1,
        route: NATIVE_WORKPLACE_ROUTE.to_string(),
        open_source_only: true,
        external_paid_backend_used: false,
        windows_home_rdp_host_required: false,
        configured_enabled_seat_count,
        configured_distinct_user_count,
        logged_on_user_session_count,
        interactive_user_session_count,
        display_topology,
        display_topology_probe_error,
        driver_toolchain,
        driver_contract: NativeWorkplaceDriverContract::version_one(),
        broker_contract: NativeWorkplaceBrokerContract::version_one(),
        stages,
        completed_stage_count,
        ready_for_native_workplace_experiment,
        blockers,
        warnings: vec![
            "This plan is read-only. It does not create a session, change display topology, install a driver, start a service, or switch the foreground desktop."
                .to_string(),
            "No proprietary multiseat product is a runtime dependency or optional backend of this route."
                .to_string(),
            "Windows Home RDP Host is not required because this is a native local-workplace research route, not an RDP concurrency bypass."
                .to_string(),
        ],
        recommended_next_action,
        official_sources: vec![
            WINDOW_STATION_SOURCE_URL.to_string(),
            CREDENTIAL_PROVIDER_SOURCE_URL.to_string(),
            WDK_NUGET_SOURCE_URL.to_string(),
            WDK_DOWNLOAD_SOURCE_URL.to_string(),
        ],
    }
}

fn display_stage(
    snapshot: Option<&DisplayTopologySnapshot>,
    probe_error: Option<&str>,
) -> NativeWorkplaceStage {
    match snapshot {
        Some(snapshot) if snapshot.has_two_non_overlapping_source_rects => NativeWorkplaceStage {
            id: NativeWorkplaceStageId::DisplayFabric,
            status: NativeWorkplaceStageStatus::Prototype,
            summary: "Two non-overlapping desktop rectangles exist, but they are not yet session-isolated workplaces."
                .to_string(),
            evidence: vec![format!(
                "CCD reports {} active target(s) and {} unique active source rectangle(s).",
                snapshot.active_target_count, snapshot.active_source_rect_count
            )],
            blockers: vec![
                "Per-session display ownership still requires the native workplace binding component."
                    .to_string(),
            ],
            next_action: "Keep the current topology stable and implement per-session target binding."
                .to_string(),
        },
        Some(snapshot) => NativeWorkplaceStage {
            id: NativeWorkplaceStageId::DisplayFabric,
            status: NativeWorkplaceStageStatus::Prototype,
            summary: "A virtual display target is available, but two non-overlapping desktop rectangles are not active."
                .to_string(),
            evidence: vec![format!(
                "CCD reports active_targets={}, active_rectangles={}, Parsec_available={}, Parsec_active={}.",
                snapshot.active_target_count,
                snapshot.active_source_rect_count,
                snapshot.parsec_target_available,
                snapshot.parsec_target_active
            )],
            blockers: vec![
                "The current topology does not expose two non-overlapping source rectangles."
                    .to_string(),
            ],
            next_action: "Remain query-only during foreground use; validate temporary extend only in an approved idle window."
                .to_string(),
        },
        None => NativeWorkplaceStage {
            id: NativeWorkplaceStageId::DisplayFabric,
            status: NativeWorkplaceStageStatus::Blocked,
            summary: "Windows CCD topology could not be inspected.".to_string(),
            evidence: Vec::new(),
            blockers: vec![probe_error
                .unwrap_or("Windows CCD topology probe returned no evidence.")
                .to_string()],
            next_action: "Repair the read-only CCD probe before attempting any display experiment."
                .to_string(),
        },
    }
}

fn toolchain_stage(toolchain: &NativeDriverToolchainProbe) -> NativeWorkplaceStage {
    NativeWorkplaceStage {
        id: NativeWorkplaceStageId::DriverToolchain,
        status: if toolchain.ready_for_driver_build {
            NativeWorkplaceStageStatus::Prototype
        } else {
            NativeWorkplaceStageStatus::Blocked
        },
        summary: if toolchain.ready_for_driver_build {
            "A driver build toolchain was detected; no MaperLur workplace driver binary exists yet."
                .to_string()
        } else {
            "The current machine lacks a complete WDK kernel-driver build toolchain."
                .to_string()
        },
        evidence: vec![format!(
            "SDK={}, kernel_headers={}, kernel_libs={}, KMDF={}, Inf2Cat={}, SignTool={}, MSBuild={}, scaffold={}, project_WDK_restored={}, WDK_NuGet_cached={}.",
            toolchain.sdk_version.as_deref().unwrap_or("<none>"),
            toolchain.wdk_kernel_headers_present,
            toolchain.wdk_kernel_libraries_present,
            toolchain.kmdf_headers_present,
            toolchain.inf2cat_present,
            toolchain.signtool_present,
            toolchain.msbuild_present,
            toolchain.driver_scaffold_present,
            toolchain.project_wdk_nuget_restored,
            toolchain.official_wdk_nuget_cached,
        )],
        blockers: toolchain.blockers.clone(),
        next_action: "Use Microsoft's WDK NuGet package or a matching WDK install; keep acquisition explicit and separate from driver installation."
            .to_string(),
    }
}

pub fn probe_native_driver_toolchain() -> NativeDriverToolchainProbe {
    let host_is_windows = cfg!(windows);
    let roots = windows_kits_roots();
    let root = roots.iter().find(|candidate| candidate.is_dir()).cloned();
    let version = root
        .as_deref()
        .and_then(|root| newest_version_directory(&root.join("Include")));
    let user_mode_sdk_headers_present =
        root.as_deref()
            .zip(version.as_deref())
            .is_some_and(|(root, version)| {
                root.join("Include")
                    .join(version)
                    .join("um")
                    .join("Windows.h")
                    .is_file()
            });
    let wdk_kernel_headers_present =
        root.as_deref()
            .zip(version.as_deref())
            .is_some_and(|(root, version)| {
                let km = root.join("Include").join(version).join("km");
                km.join("wdm.h").is_file() && km.join("ntddk.h").is_file()
            });
    let wdk_kernel_libraries_present =
        root.as_deref()
            .zip(version.as_deref())
            .is_some_and(|(root, version)| {
                root.join("Lib")
                    .join(version)
                    .join("km")
                    .join("x64")
                    .join("ntoskrnl.lib")
                    .is_file()
            });
    let kmdf_headers_present = root.as_deref().is_some_and(|root| {
        contains_file_named(&root.join("Include").join("wdf").join("kmdf"), "wdf.h", 3)
    });
    let inf2cat_present = root
        .as_deref()
        .is_some_and(|root| contains_file_named(&root.join("bin"), "Inf2Cat.exe", 3));
    let signtool_present = root
        .as_deref()
        .is_some_and(|root| contains_file_named(&root.join("bin"), "signtool.exe", 3));
    let msbuild_present = visual_studio_msbuild_candidates()
        .into_iter()
        .any(|path| path.is_file());
    let project_driver_root = project_driver_root();
    let driver_scaffold_present = project_driver_root
        .as_deref()
        .is_some_and(|root| root.join("maperlur-workplace.vcxproj").is_file());
    let project_wdk_nuget_restored = project_driver_root.as_deref().is_some_and(|root| {
        root.join("packages")
            .join("Microsoft.Windows.WDK.x64.10.0.28000.1839")
            .join("build")
            .join("native")
            .join("Microsoft.Windows.WDK.x64.props")
            .is_file()
    });
    let official_wdk_nuget_cached =
        env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .is_some_and(|profile| {
                profile
                    .join(".nuget")
                    .join("packages")
                    .join("microsoft.windows.wdk.x64")
                    .is_dir()
            });
    let system_wdk_ready = wdk_kernel_headers_present
        && wdk_kernel_libraries_present
        && kmdf_headers_present
        && inf2cat_present;
    let ready_for_driver_build = host_is_windows
        && msbuild_present
        && driver_scaffold_present
        && (system_wdk_ready || project_wdk_nuget_restored);
    let mut blockers = Vec::new();
    if !host_is_windows {
        blockers.push("The native workplace driver must be built for Windows.".to_string());
    }
    if !msbuild_present {
        blockers
            .push("MSBuild was not found in the installed Visual Studio locations.".to_string());
    }
    if !driver_scaffold_present {
        blockers.push("The MaperLurWorkplace driver project was not found.".to_string());
    }
    if !system_wdk_ready && !project_wdk_nuget_restored {
        blockers.push(
            "WDK kernel headers/libraries/KMDF/Inf2Cat are incomplete and the project-local Microsoft.Windows.WDK.x64 package is not restored."
                .to_string(),
        );
    }

    NativeDriverToolchainProbe {
        schema_version: 1,
        host_is_windows,
        windows_kits_root: root.as_deref().map(path_text),
        sdk_version: version,
        user_mode_sdk_headers_present,
        wdk_kernel_headers_present,
        wdk_kernel_libraries_present,
        kmdf_headers_present,
        inf2cat_present,
        signtool_present,
        msbuild_present,
        driver_scaffold_present,
        project_wdk_nuget_restored,
        official_wdk_nuget_cached,
        ready_for_driver_build,
        blockers,
        official_sources: vec![
            WDK_NUGET_SOURCE_URL.to_string(),
            WDK_DOWNLOAD_SOURCE_URL.to_string(),
        ],
    }
}

fn windows_kits_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for variable in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(root) = env::var_os(variable) {
            roots.push(PathBuf::from(root).join("Windows Kits").join("10"));
        }
    }
    roots.sort();
    roots.dedup();
    roots
}

fn project_driver_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(current) = env::current_dir() {
        for ancestor in current.ancestors() {
            candidates.push(ancestor.join("drivers").join("maperlur-workplace"));
        }
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if let Some(workspace) = manifest.parent().and_then(Path::parent) {
        candidates.push(workspace.join("drivers").join("maperlur-workplace"));
    }
    candidates
        .into_iter()
        .find(|candidate| candidate.join("maperlur-workplace.vcxproj").is_file())
}

fn newest_version_directory(root: &Path) -> Option<String> {
    let mut versions = fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            name.chars()
                .next()
                .is_some_and(|character| character.is_ascii_digit())
        })
        .collect::<Vec<_>>();
    versions.sort_by(|left, right| version_parts(left).cmp(&version_parts(right)));
    versions.pop()
}

fn version_parts(value: &str) -> Vec<u32> {
    value
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or_default())
        .collect()
}

fn contains_file_named(root: &Path, name: &str, remaining_depth: usize) -> bool {
    if remaining_depth == 0 || !root.is_dir() {
        return false;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return false;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_file()
            && path
                .file_name()
                .is_some_and(|file_name| file_name.to_string_lossy().eq_ignore_ascii_case(name))
        {
            return true;
        }
        if path.is_dir() && contains_file_named(&path, name, remaining_depth - 1) {
            return true;
        }
    }
    false
}

fn visual_studio_msbuild_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for variable in ["ProgramFiles(x86)", "ProgramFiles"] {
        let Some(program_files) = env::var_os(variable).map(PathBuf::from) else {
            continue;
        };
        let visual_studio = program_files.join("Microsoft Visual Studio");
        let Ok(generations) = fs::read_dir(visual_studio) else {
            continue;
        };
        for generation in generations.filter_map(Result::ok) {
            let Ok(editions) = fs::read_dir(generation.path()) else {
                continue;
            };
            for edition in editions.filter_map(Result::ok) {
                candidates.push(
                    edition
                        .path()
                        .join("MSBuild")
                        .join("Current")
                        .join("Bin")
                        .join("MSBuild.exe"),
                );
            }
        }
    }
    candidates
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::{
        NATIVE_WORKPLACE_CAPABILITY_CONTROL_DEVICE, NATIVE_WORKPLACE_QUERY_CAPABILITIES_MASK,
        NativeDriverToolchainProbe, NativeWorkplaceBrokerError, NativeWorkplaceBrokerEvent,
        NativeWorkplaceBrokerSnapshot, NativeWorkplaceBrokerState,
        NativeWorkplaceCapabilitiesResponse, NativeWorkplaceOperation, NativeWorkplacePlan,
        NativeWorkplaceProtocolError, NativeWorkplaceRequestHeader, NativeWorkplaceStageId,
        NativeWorkplaceStageStatus, build_native_workplace_plan,
    };
    use crate::{
        DisplayPathSnapshot, DisplaySourceRect, DisplayTopologySnapshot, ProjectConfig, SeatConfig,
        WindowsSessionInfo, WindowsSessionState,
    };

    #[test]
    fn protocol_header_accepts_only_matching_bounded_requests() {
        let size = std::mem::size_of::<NativeWorkplaceRequestHeader>();
        let header = NativeWorkplaceRequestHeader::new(
            NativeWorkplaceOperation::QueryCapabilities,
            size,
            42,
        );
        assert_eq!(
            header.validate(size),
            Ok(NativeWorkplaceOperation::QueryCapabilities)
        );

        let mut wrong_abi = header;
        wrong_abi.abi_version += 1;
        assert!(matches!(
            wrong_abi.validate(size),
            Err(NativeWorkplaceProtocolError::UnsupportedAbiVersion { .. })
        ));

        let mut oversized = header;
        oversized.size += 1;
        assert!(matches!(
            oversized.validate(size),
            Err(NativeWorkplaceProtocolError::InvalidRequestSize { .. })
        ));
    }

    #[test]
    fn ioctl_codes_are_unique_and_use_private_function_range() {
        let mut ioctls = NativeWorkplaceOperation::ALL
            .into_iter()
            .map(NativeWorkplaceOperation::ioctl_code)
            .collect::<Vec<_>>();
        let original_len = ioctls.len();
        ioctls.sort_unstable();
        ioctls.dedup();
        assert_eq!(ioctls.len(), original_len);
        assert!(
            NativeWorkplaceOperation::ALL
                .iter()
                .all(|operation| operation.function_code() >= 0x800)
        );
    }

    #[test]
    fn capabilities_response_reports_only_the_inert_query_operation() {
        let response = NativeWorkplaceCapabilitiesResponse::query_only(99);
        assert_eq!(response.size as usize, std::mem::size_of_val(&response));
        assert_eq!(
            response.implemented_operations_mask,
            NATIVE_WORKPLACE_QUERY_CAPABILITIES_MASK
        );
        assert_eq!(
            response.capability_flags,
            NATIVE_WORKPLACE_CAPABILITY_CONTROL_DEVICE
        );
        assert_eq!(response.request_id, 99);
    }

    #[test]
    fn rust_contract_stays_synchronized_with_the_c_header() {
        let header = include_str!(
            "../../../drivers/maperlur-workplace/include/maperlur_workplace_protocol.h"
        );
        for line in [
            "#define MAPERLUR_WORKPLACE_ABI_VERSION 1u",
            "MaperLurWorkplaceQueryCapabilities = 0x800",
            "MaperLurWorkplacePrepareWorkplace = 0x801",
            "MaperLurWorkplaceAttachDisplay = 0x802",
            "MaperLurWorkplaceAttachInputDevice = 0x803",
            "MaperLurWorkplaceActivateWorkplace = 0x804",
            "MaperLurWorkplaceDeactivateWorkplace = 0x805",
            "MaperLurWorkplaceDestroyWorkplace = 0x806",
            "#define MAPERLUR_WORKPLACE_CAPABILITY_CONTROL_DEVICE 0x00000001u",
        ] {
            assert!(header.contains(line), "missing C ABI declaration: {line}");
        }
        assert_eq!(std::mem::size_of::<NativeWorkplaceRequestHeader>(), 24);
        assert_eq!(
            std::mem::size_of::<NativeWorkplaceCapabilitiesResponse>(),
            24
        );
    }

    #[test]
    fn broker_requires_session_desktop_and_both_bindings_before_activation() {
        let mut broker = NativeWorkplaceBrokerSnapshot::default();
        broker
            .apply(NativeWorkplaceBrokerEvent::Begin {
                workplace_id: 7,
                expected_qualified_user: r"PC\bob".to_string(),
            })
            .unwrap();
        broker
            .apply(NativeWorkplaceBrokerEvent::ObserveInteractiveSession {
                session_id: 2,
                qualified_user: r"pc\BOB".to_string(),
            })
            .unwrap();
        broker
            .apply(NativeWorkplaceBrokerEvent::VerifyInteractiveDesktop {
                session_id: 2,
                desktop: r"WinSta0\default".to_string(),
            })
            .unwrap();
        broker
            .apply(NativeWorkplaceBrokerEvent::AttachDisplay { session_id: 2 })
            .unwrap();
        assert_eq!(
            broker.apply(NativeWorkplaceBrokerEvent::Activate { session_id: 2 }),
            Err(NativeWorkplaceBrokerError::InvalidTransition {
                state: NativeWorkplaceBrokerState::BindingsIncomplete,
            })
        );
        broker
            .apply(NativeWorkplaceBrokerEvent::AttachInput { session_id: 2 })
            .unwrap();
        broker
            .apply(NativeWorkplaceBrokerEvent::Activate { session_id: 2 })
            .unwrap();
        assert_eq!(broker.state, NativeWorkplaceBrokerState::Active);
        assert!(broker.active);
    }

    #[test]
    fn broker_rejects_wrong_user_desktop_and_session() {
        let mut wrong_user = NativeWorkplaceBrokerSnapshot::default();
        wrong_user
            .apply(NativeWorkplaceBrokerEvent::Begin {
                workplace_id: 1,
                expected_qualified_user: r"PC\bob".to_string(),
            })
            .unwrap();
        assert!(matches!(
            wrong_user.apply(NativeWorkplaceBrokerEvent::ObserveInteractiveSession {
                session_id: 2,
                qualified_user: r"PC\alice".to_string(),
            }),
            Err(NativeWorkplaceBrokerError::UnexpectedUser { .. })
        ));

        let mut broker = NativeWorkplaceBrokerSnapshot::default();
        broker
            .apply(NativeWorkplaceBrokerEvent::Begin {
                workplace_id: 2,
                expected_qualified_user: r"PC\bob".to_string(),
            })
            .unwrap();
        broker
            .apply(NativeWorkplaceBrokerEvent::ObserveInteractiveSession {
                session_id: 2,
                qualified_user: r"PC\bob".to_string(),
            })
            .unwrap();
        assert!(matches!(
            broker.apply(NativeWorkplaceBrokerEvent::VerifyInteractiveDesktop {
                session_id: 2,
                desktop: r"Service-0x0-3e7$\default".to_string(),
            }),
            Err(NativeWorkplaceBrokerError::NonInteractiveDesktop(_))
        ));
        broker
            .apply(NativeWorkplaceBrokerEvent::VerifyInteractiveDesktop {
                session_id: 2,
                desktop: r"WinSta0\default".to_string(),
            })
            .unwrap();
        assert_eq!(
            broker.apply(NativeWorkplaceBrokerEvent::AttachDisplay { session_id: 3 }),
            Err(NativeWorkplaceBrokerError::WrongSession {
                expected: 2,
                actual: 3,
            })
        );
    }

    #[test]
    fn broker_failure_requires_reset_before_reuse() {
        let mut broker = NativeWorkplaceBrokerSnapshot::default();
        broker
            .apply(NativeWorkplaceBrokerEvent::Fail {
                reason: "driver disconnected".to_string(),
            })
            .unwrap();
        assert_eq!(broker.state, NativeWorkplaceBrokerState::Failed);
        assert!(!broker.active);
        assert!(
            broker
                .apply(NativeWorkplaceBrokerEvent::Begin {
                    workplace_id: 1,
                    expected_qualified_user: "bob".to_string(),
                })
                .is_err()
        );
        broker.apply(NativeWorkplaceBrokerEvent::Reset).unwrap();
        assert_eq!(broker, NativeWorkplaceBrokerSnapshot::default());
    }

    #[test]
    fn native_plan_never_claims_third_party_or_rdp_backend() {
        let plan = plan_with_two_sessions(false);
        assert!(plan.open_source_only);
        assert!(!plan.external_paid_backend_used);
        assert!(!plan.windows_home_rdp_host_required);
        assert!(!plan.broker_contract.credentials_accepted);
        assert!(!plan.broker_contract.session_zero_accepted_as_interactive);
        assert_eq!(
            plan.broker_contract.required_interactive_desktop,
            r"WinSta0\default"
        );
        assert!(!plan.ready_for_native_workplace_experiment);
        assert_stage(
            &plan,
            NativeWorkplaceStageId::DriverContract,
            NativeWorkplaceStageStatus::Implemented,
        );
        assert_stage(
            &plan,
            NativeWorkplaceStageId::InteractiveSessionCreation,
            NativeWorkplaceStageStatus::Missing,
        );
    }

    #[test]
    fn extended_rectangles_remain_a_prototype_without_session_binding() {
        let plan = plan_with_two_sessions(true);
        assert_stage(
            &plan,
            NativeWorkplaceStageId::DisplayFabric,
            NativeWorkplaceStageStatus::Prototype,
        );
        assert_stage(
            &plan,
            NativeWorkplaceStageId::SessionDisplayBinding,
            NativeWorkplaceStageStatus::Missing,
        );
        assert!(!plan.ready_for_native_workplace_experiment);
    }

    fn plan_with_two_sessions(extended: bool) -> NativeWorkplacePlan {
        let mut first = SeatConfig::new(1);
        first.windows_user = Some(r"PC\alice".to_string());
        let mut second = SeatConfig::new(2);
        second.windows_user = Some(r"PC\bob".to_string());
        let config = ProjectConfig {
            schema_version: 1,
            seats: vec![first, second],
        };
        let x = if extended { 1920 } else { 0 };
        let topology = DisplayTopologySnapshot::from_paths(vec![
            display_path(0, 0, "Physical"),
            display_path(1, x, "Parsec Virtual Display"),
        ]);
        build_native_workplace_plan(
            &config,
            Some(topology),
            None,
            vec![
                session(1, "alice", WindowsSessionState::Active),
                session(2, "bob", WindowsSessionState::Connected),
            ],
            blocked_toolchain(),
        )
    }

    fn display_path(target_id: u32, x: i32, name: &str) -> DisplayPathSnapshot {
        DisplayPathSnapshot {
            source_name: Some(format!(r"\\.\DISPLAY{}", target_id + 1)),
            target_friendly_name: Some(name.to_string()),
            target_device_path: None,
            adapter_low_part: 1,
            adapter_high_part: 0,
            source_id: target_id,
            target_id,
            source_rect: Some(DisplaySourceRect {
                x,
                y: 0,
                width: 1920,
                height: 1080,
            }),
            active: true,
            target_available: true,
            indirect_virtual: target_id == 1,
            refresh_hz: Some(60.0),
        }
    }

    fn session(id: u32, user: &str, state: WindowsSessionState) -> WindowsSessionInfo {
        WindowsSessionInfo {
            session_id: id,
            user: Some(user.to_string()),
            domain: Some("PC".to_string()),
            station_name: Some("console".to_string()),
            state,
        }
    }

    fn blocked_toolchain() -> NativeDriverToolchainProbe {
        NativeDriverToolchainProbe {
            schema_version: 1,
            host_is_windows: true,
            windows_kits_root: Some(r"C:\Windows Kits\10".to_string()),
            sdk_version: Some("10.0.26100.0".to_string()),
            user_mode_sdk_headers_present: true,
            wdk_kernel_headers_present: false,
            wdk_kernel_libraries_present: false,
            kmdf_headers_present: false,
            inf2cat_present: false,
            signtool_present: true,
            msbuild_present: true,
            driver_scaffold_present: true,
            project_wdk_nuget_restored: false,
            official_wdk_nuget_cached: false,
            ready_for_driver_build: false,
            blockers: vec!["WDK missing".to_string()],
            official_sources: Vec::new(),
        }
    }

    fn assert_stage(
        plan: &NativeWorkplacePlan,
        id: NativeWorkplaceStageId,
        status: NativeWorkplaceStageStatus,
    ) {
        assert_eq!(
            plan.stages
                .iter()
                .find(|stage| stage.id == id)
                .map(|stage| stage.status),
            Some(status)
        );
    }
}
