mod config_store;
mod desktop_launch;
mod display_topology;
mod experiment_log_store;
mod gpu_probe;
mod hidhide_backend;
mod host_launch;
mod input_capture;
mod input_event;
mod input_filter_plan;
mod interception;
mod interception_loopback;
mod isolation;
mod local_users;
mod model;
mod native_workplace;
mod parsec_vdd;
mod quick_setup;
#[cfg(windows)]
mod raw_input_monitor;
mod rdp_login;
mod rds_diagnostics;
mod readiness;
mod runtime;
mod scanner;
mod seat_activity;
mod seat_input;
mod seat_pointer;
mod seat_process;
mod service_event_log;
mod session_host_launch;
mod session_inventory;
mod session_plan;
mod session_process;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_desktop;
#[cfg(windows)]
mod windows_process;

#[cfg(not(windows))]
mod fallback;

pub use config_store::{default_config_path, load_project_config, save_project_config};
pub use desktop_launch::{DesktopLaunchRequest, DesktopLaunchResult, launch_on_desktop};
pub use display_topology::{
    DISPLAY_TOPOLOGY_MICROSOFT_SOURCE_URL, DisplayPathSnapshot, DisplaySourceRect,
    DisplayTopologyChangePlan, DisplayTopologyRestorePoint, DisplayTopologySnapshot,
    DisplayTopologyValidation, apply_extended_display_topology, build_display_topology_change_plan,
    capture_display_topology_restore_point, query_display_topology,
    restore_database_display_topology, restore_display_topology,
    validate_extended_display_topology,
};
pub use experiment_log_store::{
    default_experiment_log_dir, default_experiment_log_path, load_isolation_experiment_log,
    save_isolation_experiment_log,
};
pub use gpu_probe::{GpuProbeReport, gpu_probe_script, run_gpu_probe};
pub use hidhide_backend::{
    HIDHIDE_ADD_SESSION_BLACKLIST_IOCTL, HIDHIDE_CLEAR_SESSION_BLACKLIST_IOCTL,
    HIDHIDE_CONTROL_DEVICE, HidHideApplyError, HidHideControlDeviceProbe,
    HidHideSessionApplyRequest, HidHideSessionApplyResult, apply_hidhide_session_blacklist,
    build_hidhide_session_apply_request, ctl_code, encode_multi_sz_utf16,
    probe_hidhide_control_device,
};
pub use host_launch::{HostLaunchCandidate, ready_host_launch_candidates};
pub use input_capture::{
    InputCaptureAssignment, InputCaptureDeviceKind, InputCaptureEventOutcome,
    InputCaptureIgnoreReason, InputCaptureProgress,
};
pub use input_event::{
    RawInputEvent, RawInputEventKind, RawInputMonitorOptions, listen_raw_input,
    spawn_raw_input_listener,
};
pub use input_filter_plan::{
    HidHideInstallHint, InputFilterBackendApplyMode, InputFilterBackendApplyPlan,
    InputFilterBackendOperation, InputFilterBackendOperationKind, InputFilterBackendProbe,
    InputFilterDeviceAction, InputFilterNextAction, InputFilterNextActionId, InputFilterPlan,
    InputFilterPolicyBackend, InputFilterPolicyDocument, InputFilterSeatPolicyDocument,
    InputFilterSetupGuide, InputFilterSetupStage, InputFilterSetupStageId, SeatInputFilterPolicy,
    build_hidhide_apply_plan, build_input_filter_plan, build_input_filter_setup_guide,
    hidhide_device_instance_path,
};
pub use interception::{
    INTERCEPTION_GET_HARDWARE_ID_IOCTL, INTERCEPTION_MAX_DEVICE, INTERCEPTION_MAX_KEYBOARD,
    INTERCEPTION_MAX_MOUSE, INTERCEPTION_SOURCE_URL, InterceptionDeviceIdentity,
    InterceptionDeviceKind, InterceptionDeviceMapping, InterceptionInventory,
    InterceptionMappingReport, InterceptionMappingStatus, build_interception_mapping_report,
    interception_control_device_name, interception_device_kind, probe_interception_inventory,
};
pub use interception_loopback::{
    INTERCEPTION_LOOPBACK_MAX_HOLD_MS, INTERCEPTION_LOOPBACK_MIN_HOLD_MS,
    InterceptionLoopbackError, InterceptionLoopbackPlan, InterceptionLoopbackResult,
    InterceptionStrokeDisposition, build_interception_loopback_plan, execute_interception_dispatch,
    execute_interception_loopback,
};
pub use isolation::{
    IsolationExperimentLog, IsolationObservation, IsolationObservationKind,
    IsolationObservationOutcome, IsolationPlan, IsolationTrack, IsolationTrackReport,
    IsolationTrackStatus, ParseIsolationEnumError, build_isolation_plan,
};
pub use local_users::{
    WindowsLocalUser, WindowsUserLoginAccess, WindowsUserLoginAccessReport,
    enumerate_local_windows_users, evaluate_windows_user_login_access,
};
pub use model::{DeviceInfo, DeviceKind, DisplayBounds, ProjectConfig, SeatConfig};
pub use native_workplace::{
    CREDENTIAL_PROVIDER_SOURCE_URL, NATIVE_WORKPLACE_ABI_VERSION,
    NATIVE_WORKPLACE_CAPABILITY_CONTROL_DEVICE, NATIVE_WORKPLACE_DEVICE_DOS_PATH,
    NATIVE_WORKPLACE_DEVICE_NT_NAME, NATIVE_WORKPLACE_QUERY_CAPABILITIES_MASK,
    NATIVE_WORKPLACE_ROUTE, NativeDriverToolchainProbe, NativeWorkplaceBrokerContract,
    NativeWorkplaceBrokerError, NativeWorkplaceBrokerEvent, NativeWorkplaceBrokerSnapshot,
    NativeWorkplaceBrokerState, NativeWorkplaceCapabilitiesResponse, NativeWorkplaceDriverContract,
    NativeWorkplaceOperation, NativeWorkplaceOperationOwner, NativeWorkplacePlan,
    NativeWorkplaceProtocolError, NativeWorkplaceProtocolOperation, NativeWorkplaceRequestHeader,
    NativeWorkplaceStage, NativeWorkplaceStageId, NativeWorkplaceStageStatus,
    WDK_DOWNLOAD_SOURCE_URL, WDK_NUGET_SOURCE_URL, WINDOW_STATION_SOURCE_URL,
    build_current_native_workplace_plan, build_native_workplace_plan,
    probe_native_driver_toolchain,
};
pub use parsec_vdd::{
    PARSEC_VDD_ADAPTER_NAME, PARSEC_VDD_HARDWARE_ID, PARSEC_VDD_KEEPALIVE_INTERVAL,
    ParsecVddController, ParsecVddProbe, probe_parsec_vdd,
};
pub use quick_setup::{
    AsterTwoSeatSetupResult, QuickSetupResult, prepare_aster_two_seats, quick_setup_seat,
};
pub use rdp_login::{
    RdpClientLaunchResult, RdpLoginHostRoute, RdpLoginPlan, RdpTargetProbe, build_rdp_login_plan,
    build_rdp_login_plan_for_route, launch_rdp_client_on_seat_display, probe_rdp_target,
    rdp_login_display_bounds,
};
pub use rds_diagnostics::{
    ConcurrentSessionHostAssessment, ConcurrentSessionHostKind, MICROSOFT_AVD_OVERVIEW_URL,
    MICROSOFT_RDP_HOST_EDITIONS_URL, MICROSOFT_RDS_LICENSING_URL,
    MICROSOFT_WINDOWS_DESKTOP_TERMS_URL, MultiUserSessionRoute, MultiUserSessionRouteId,
    RdsCapabilityReport, assess_concurrent_session_host, diagnose_rds_capability,
};
pub use readiness::{
    ProjectReadinessReport, SeatReadinessIssue, SeatReadinessReport, evaluate_project_readiness,
};
pub use runtime::{
    RuntimeComponent, RuntimeComponentStatus, RuntimePlan, SeatRuntimePlan, build_runtime_plan,
};
pub use scanner::{DeviceScanner, DeviceSnapshot};
pub use seat_activity::{
    InputRoutingObservationReport, InputRoutingObservationSummary, SeatActivityTracker,
    SeatInputObservation, SeatInputStats, build_input_routing_isolation_observation,
    build_input_routing_observation_report, summarize_input_routing_observation,
};
pub use seat_input::{
    SEAT_INPUT_PIPE_PREFIX, SeatInputKind, SeatInputPacket, SeatInputPipeClient, SeatInputRoute,
    SeatInputRoutePlan, build_seat_input_route_plan, current_process_session_id,
    inject_seat_input_packet, run_seat_input_pipe_server, seat_input_pipe_name,
};
pub use seat_pointer::{VirtualPointer, VirtualPointerMap};
pub use seat_process::{SeatProcess, SeatProcessLaunchRequest, launch_seat_process};
pub use service_event_log::{
    ServiceEvent, ServiceEventLog, ServiceEventType, append_service_event,
    default_service_event_log_path, load_service_event_log, save_service_event_log,
};
pub use session_host_launch::{
    SessionHostLaunchCandidate, SessionHostLaunchPlan, build_session_host_launch_plan,
    quote_windows_command_arg, ready_session_host_launch_candidates,
};
pub use session_inventory::{WindowsSessionInfo, WindowsSessionState, enumerate_windows_sessions};
pub use session_plan::{
    AsterDisplayTopology, AsterNextAction, AsterNextActionId, AsterReadinessReport,
    AsterReadinessStage, AsterReadinessStageId, AsterSessionPlan, SeatDisplayBinding,
    SeatSessionBinding, build_aster_readiness_report, build_aster_session_plan,
    refine_aster_readiness_with_display_topology,
};
pub use session_process::{
    SessionProcessLaunchRequest, SessionProcessLaunchResult, launch_session_process,
    validate_session_desktop_target, validate_session_process_launch_request,
};

pub fn scan_devices() -> anyhow::Result<DeviceSnapshot> {
    #[cfg(windows)]
    {
        windows::WindowsDeviceScanner.scan()
    }

    #[cfg(not(windows))]
    {
        fallback::FallbackDeviceScanner.scan()
    }
}
