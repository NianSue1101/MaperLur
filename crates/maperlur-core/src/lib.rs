mod config_store;
mod desktop_launch;
mod experiment_log_store;
mod gpu_probe;
mod host_launch;
mod input_event;
mod isolation;
mod model;
mod quick_setup;
#[cfg(windows)]
mod raw_input_monitor;
mod readiness;
mod runtime;
mod scanner;
mod seat_activity;
mod seat_pointer;
mod seat_process;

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
pub use experiment_log_store::{
    default_experiment_log_dir, default_experiment_log_path, load_isolation_experiment_log,
    save_isolation_experiment_log,
};
pub use gpu_probe::{GpuProbeReport, gpu_probe_script, run_gpu_probe};
pub use host_launch::{HostLaunchCandidate, ready_host_launch_candidates};
pub use input_event::{
    RawInputEvent, RawInputEventKind, RawInputMonitorOptions, listen_raw_input,
    spawn_raw_input_listener,
};
pub use isolation::{
    IsolationExperimentLog, IsolationObservation, IsolationObservationKind,
    IsolationObservationOutcome, IsolationPlan, IsolationTrack, IsolationTrackReport,
    IsolationTrackStatus, ParseIsolationEnumError, build_isolation_plan,
};
pub use model::{DeviceInfo, DeviceKind, DisplayBounds, ProjectConfig, SeatConfig};
pub use quick_setup::{QuickSetupResult, quick_setup_seat};
pub use readiness::{
    ProjectReadinessReport, SeatReadinessIssue, SeatReadinessReport, evaluate_project_readiness,
};
pub use runtime::{
    RuntimeComponent, RuntimeComponentStatus, RuntimePlan, SeatRuntimePlan, build_runtime_plan,
};
pub use scanner::{DeviceScanner, DeviceSnapshot};
pub use seat_activity::{SeatActivityTracker, SeatInputStats};
pub use seat_pointer::{VirtualPointer, VirtualPointerMap};
pub use seat_process::{SeatProcess, SeatProcessLaunchRequest, launch_seat_process};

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
