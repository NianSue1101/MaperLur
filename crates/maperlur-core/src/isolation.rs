use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

use crate::{DeviceSnapshot, ProjectConfig, evaluate_project_readiness};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationPlan {
    pub phase: String,
    pub ready_seats: usize,
    pub tracks: Vec<IsolationTrackReport>,
}

impl IsolationPlan {
    pub fn has_actionable_track(&self) -> bool {
        self.tracks.iter().any(|track| {
            matches!(
                track.status,
                IsolationTrackStatus::Started | IsolationTrackStatus::ReadyForExperiment
            )
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationTrackReport {
    pub track: IsolationTrack,
    pub status: IsolationTrackStatus,
    pub current_support: String,
    pub next_step: String,
    pub risk: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationTrack {
    UserModeInputRouter,
    Win32DesktopBoundary,
    NativeHidFilter,
    RdsSession,
    VmStreaming,
    GpuPartitioning,
}

impl IsolationTrack {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UserModeInputRouter => "user_mode_input_router",
            Self::Win32DesktopBoundary => "win32_desktop_boundary",
            Self::NativeHidFilter => "native_hid_filter",
            Self::RdsSession => "rds_session",
            Self::VmStreaming => "vm_streaming",
            Self::GpuPartitioning => "gpu_partitioning",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::UserModeInputRouter => "User-mode input router",
            Self::Win32DesktopBoundary => "Win32 desktop boundary",
            Self::NativeHidFilter => "Native HID filter driver",
            Self::RdsSession => "RDS/session isolation",
            Self::VmStreaming => "VM/streaming seat",
            Self::GpuPartitioning => "GPU partitioning",
        }
    }
}

impl FromStr for IsolationTrack {
    type Err = ParseIsolationEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let normalized = normalize_enum_value(value);
        match normalized.as_str() {
            "user_mode_input_router" | "input_router" | "user_mode_input" => {
                Ok(Self::UserModeInputRouter)
            }
            "win32_desktop_boundary" | "desktop_boundary" | "desktop" => {
                Ok(Self::Win32DesktopBoundary)
            }
            "native_hid_filter" | "hid_filter" | "driver" => Ok(Self::NativeHidFilter),
            "rds_session" | "session" | "rds" => Ok(Self::RdsSession),
            "vm_streaming" | "streaming" | "vm" => Ok(Self::VmStreaming),
            "gpu_partitioning" | "gpu_p" | "gpup" | "gpu" => Ok(Self::GpuPartitioning),
            _ => Err(ParseIsolationEnumError::new("isolation track", value)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationTrackStatus {
    Started,
    ReadyForExperiment,
    RequiresService,
    RequiresDriver,
    ResearchOnly,
    Blocked,
}

impl IsolationTrackStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::ReadyForExperiment => "ready for experiment",
            Self::RequiresService => "requires service",
            Self::RequiresDriver => "requires driver",
            Self::ResearchOnly => "research only",
            Self::Blocked => "blocked",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationExperimentLog {
    pub track: IsolationTrack,
    pub seat_ids: Vec<String>,
    pub observations: Vec<IsolationObservation>,
    #[serde(default)]
    pub conclusion: Option<String>,
}

impl IsolationExperimentLog {
    pub fn new(track: IsolationTrack, seat_ids: Vec<String>) -> Self {
        Self {
            track,
            seat_ids,
            observations: Vec::new(),
            conclusion: None,
        }
    }

    pub fn record(&mut self, observation: IsolationObservation) {
        self.observations.push(observation);
    }

    pub fn set_conclusion(&mut self, conclusion: impl Into<String>) {
        self.conclusion = Some(conclusion.into());
    }

    pub fn failed_observation_count(&self) -> usize {
        self.observations
            .iter()
            .filter(|observation| observation.outcome == IsolationObservationOutcome::Fail)
            .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationObservation {
    pub kind: IsolationObservationKind,
    pub outcome: IsolationObservationOutcome,
    #[serde(default)]
    pub seat_id: Option<String>,
    pub summary: String,
    pub expected: String,
    pub actual: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationObservationKind {
    InputRouting,
    FocusBoundary,
    WindowBoundary,
    ClipboardBoundary,
    AudioRouting,
    ProcessLifecycle,
    Performance,
    Compatibility,
}

impl IsolationObservationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InputRouting => "input_routing",
            Self::FocusBoundary => "focus_boundary",
            Self::WindowBoundary => "window_boundary",
            Self::ClipboardBoundary => "clipboard_boundary",
            Self::AudioRouting => "audio_routing",
            Self::ProcessLifecycle => "process_lifecycle",
            Self::Performance => "performance",
            Self::Compatibility => "compatibility",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::InputRouting => "Input routing",
            Self::FocusBoundary => "Focus boundary",
            Self::WindowBoundary => "Window boundary",
            Self::ClipboardBoundary => "Clipboard boundary",
            Self::AudioRouting => "Audio routing",
            Self::ProcessLifecycle => "Process lifecycle",
            Self::Performance => "Performance",
            Self::Compatibility => "Compatibility",
        }
    }
}

impl FromStr for IsolationObservationKind {
    type Err = ParseIsolationEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let normalized = normalize_enum_value(value);
        match normalized.as_str() {
            "input_routing" | "input" => Ok(Self::InputRouting),
            "focus_boundary" | "focus" => Ok(Self::FocusBoundary),
            "window_boundary" | "window" => Ok(Self::WindowBoundary),
            "clipboard_boundary" | "clipboard" => Ok(Self::ClipboardBoundary),
            "audio_routing" | "audio" => Ok(Self::AudioRouting),
            "process_lifecycle" | "process" => Ok(Self::ProcessLifecycle),
            "performance" | "perf" => Ok(Self::Performance),
            "compatibility" | "compat" => Ok(Self::Compatibility),
            _ => Err(ParseIsolationEnumError::new("observation kind", value)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationObservationOutcome {
    Pass,
    Warn,
    Fail,
    Unknown,
}

impl IsolationObservationOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Warn => "warn",
            Self::Fail => "fail",
            Self::Unknown => "unknown",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Warn => "warn",
            Self::Fail => "fail",
            Self::Unknown => "unknown",
        }
    }
}

impl FromStr for IsolationObservationOutcome {
    type Err = ParseIsolationEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let normalized = normalize_enum_value(value);
        match normalized.as_str() {
            "pass" | "passed" | "ok" => Ok(Self::Pass),
            "warn" | "warning" | "risky" => Ok(Self::Warn),
            "fail" | "failed" | "block" | "blocked" => Ok(Self::Fail),
            "unknown" | "unk" | "todo" => Ok(Self::Unknown),
            _ => Err(ParseIsolationEnumError::new("observation outcome", value)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseIsolationEnumError {
    kind: &'static str,
    value: String,
}

impl ParseIsolationEnumError {
    fn new(kind: &'static str, value: &str) -> Self {
        Self {
            kind,
            value: value.to_string(),
        }
    }
}

impl fmt::Display for ParseIsolationEnumError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "unknown {} '{}'", self.kind, self.value)
    }
}

impl std::error::Error for ParseIsolationEnumError {}

fn normalize_enum_value(value: &str) -> String {
    value
        .trim()
        .to_ascii_lowercase()
        .replace('-', "_")
        .replace(' ', "_")
}

pub fn build_isolation_plan(config: &ProjectConfig, snapshot: &DeviceSnapshot) -> IsolationPlan {
    let readiness = evaluate_project_readiness(config, snapshot);
    let ready_seats = readiness.ready_count();
    let has_two_ready_seats = ready_seats >= 2;
    let has_any_seat = !config.seats.is_empty();
    let has_display = !snapshot.displays.is_empty();
    let has_input = !snapshot.input_devices.is_empty();

    IsolationPlan {
        phase: "Phase 3: Isolation Experiments".to_string(),
        ready_seats,
        tracks: vec![
            IsolationTrackReport {
                track: IsolationTrack::UserModeInputRouter,
                status: if has_input {
                    IsolationTrackStatus::Started
                } else {
                    IsolationTrackStatus::Blocked
                },
                current_support: "Raw Input events are already labeled by physical device and seat; GUI/seat-host virtual pointers are implemented.".to_string(),
                next_step: "Add a service-owned event bus, then test which target apps can accept mediated or injected per-seat input without a kernel filter.".to_string(),
                risk: "Raw Input observation does not suppress normal Windows input delivery.".to_string(),
            },
            IsolationTrackReport {
                track: IsolationTrack::Win32DesktopBoundary,
                status: if has_any_seat && has_display {
                    IsolationTrackStatus::ReadyForExperiment
                } else {
                    IsolationTrackStatus::Blocked
                },
                current_support: "desktop-probe and the seat-host Start on desktop path can create a hidden desktop and launch a process there.".to_string(),
                next_step: "Bind the experiment to service-owned seat lifecycle and record whether windows, focus, clipboard, and input boundaries behave as expected.".to_string(),
                risk: "Only one desktop in the interactive window station receives normal local input at a time, so this is not complete local multiseat isolation.".to_string(),
            },
            IsolationTrackReport {
                track: IsolationTrack::NativeHidFilter,
                status: IsolationTrackStatus::RequiresDriver,
                current_support: "input-filter-plan now compiles seat keyboard/mouse/HID assignments into a future driver-facing policy and probes for reusable backends such as HidHide or Interception.".to_string(),
                next_step: "Prototype the policy against a reusable backend such as HidHide, then decide whether a custom signed KMDF HID filter is required.".to_string(),
                risk: "Kernel input filtering requires WDK work, signing, explicit administrator install/uninstall, upgrade strategy, and careful failure handling.".to_string(),
            },
            IsolationTrackReport {
                track: IsolationTrack::RdsSession,
                status: IsolationTrackStatus::RequiresService,
                current_support: "The service/runtime model can later own per-seat launch requests; no RDS session launcher is implemented yet.".to_string(),
                next_step: "Prototype policy-safe session discovery and document Windows edition/licensing constraints before launching anything automatically.".to_string(),
                risk: "Windows licensing, interactive logon policy, credentials, and local display routing can block this track.".to_string(),
            },
            IsolationTrackReport {
                track: IsolationTrack::VmStreaming,
                status: if has_two_ready_seats {
                    IsolationTrackStatus::ResearchOnly
                } else {
                    IsolationTrackStatus::Blocked
                },
                current_support: "The project has seat assignments and host windows that can become launch/control surfaces for VM-backed or streamed seats.".to_string(),
                next_step: "Define a Sunshine/Moonlight-like experiment contract: seat input in, encoded frames out, audio endpoint policy, and latency telemetry.".to_string(),
                risk: "Streaming changes the product shape and adds encoder, network, capture, and per-game compatibility constraints.".to_string(),
            },
            IsolationTrackReport {
                track: IsolationTrack::GpuPartitioning,
                status: IsolationTrackStatus::ResearchOnly,
                current_support: "gpu-probe already prints read-only Hyper-V/GPU-P diagnostics.".to_string(),
                next_step: "Extend gpu-probe into a feasibility report covering WDDM mode, encoder availability, VRAM pressure, and explicit admin-only setup steps.".to_string(),
                risk: "GPU-P support varies by OS, driver, firmware, GPU model, and game anti-cheat behavior.".to_string(),
            },
        ],
    }
}
