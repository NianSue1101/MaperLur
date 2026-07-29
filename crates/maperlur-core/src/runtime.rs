use serde::{Deserialize, Serialize};

use crate::{
    DeviceSnapshot, ProjectConfig, evaluate_project_readiness, ready_host_launch_candidates,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimePlan {
    pub phase: String,
    pub components: Vec<RuntimeComponent>,
    pub seats: Vec<SeatRuntimePlan>,
}

impl RuntimePlan {
    pub fn prototype_ready(&self) -> bool {
        self.components
            .iter()
            .any(|component| component.status == RuntimeComponentStatus::Prototype)
    }

    pub fn ready_seat_count(&self) -> usize {
        self.seats.iter().filter(|seat| seat.ready).count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeComponent {
    pub name: String,
    pub status: RuntimeComponentStatus,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeComponentStatus {
    Ready,
    Prototype,
    Planned,
    Blocked,
}

impl RuntimeComponentStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Prototype => "prototype",
            Self::Planned => "planned",
            Self::Blocked => "blocked",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatRuntimePlan {
    pub seat_id: String,
    pub seat_name: String,
    pub enabled: bool,
    pub ready: bool,
    pub launchable: bool,
    pub issues: Vec<String>,
}

pub fn build_runtime_plan(config: &ProjectConfig, snapshot: &DeviceSnapshot) -> RuntimePlan {
    let readiness = evaluate_project_readiness(config, snapshot);
    let launch_candidates = ready_host_launch_candidates(config, snapshot);

    let seats = readiness
        .seats
        .iter()
        .map(|seat| SeatRuntimePlan {
            seat_id: seat.seat_id.clone(),
            seat_name: seat.seat_name.clone(),
            enabled: !seat
                .issues
                .iter()
                .any(|issue| matches!(issue, crate::SeatReadinessIssue::SeatDisabled)),
            ready: seat.ready,
            launchable: launch_candidates
                .iter()
                .any(|candidate| candidate.seat_id == seat.seat_id),
            issues: seat.issues.iter().map(|issue| issue.label()).collect(),
        })
        .collect();

    RuntimePlan {
        phase: "Phase 2: Seat Runtime Service".to_string(),
        components: runtime_components(config, snapshot, launch_candidates.len()),
        seats,
    }
}

fn runtime_components(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
    launch_candidate_count: usize,
) -> Vec<RuntimeComponent> {
    let has_devices = snapshot.total_device_count() > 0;
    let has_enabled_seats = config.seats.iter().any(|seat| seat.enabled);

    vec![
        RuntimeComponent {
            name: "Service process skeleton".to_string(),
            status: RuntimeComponentStatus::Prototype,
            detail: "maperlur-service can run a one-shot service cycle and print the runtime plan. Windows SCM integration is still planned.".to_string(),
        },
        RuntimeComponent {
            name: "Config ownership".to_string(),
            status: RuntimeComponentStatus::Prototype,
            detail: "The service skeleton can load the shared JSON config. Exclusive write ownership and IPC with the GUI are planned.".to_string(),
        },
        RuntimeComponent {
            name: "Hotplug watcher".to_string(),
            status: if has_devices {
                RuntimeComponentStatus::Prototype
            } else {
                RuntimeComponentStatus::Planned
            },
            detail: "The GUI already performs hotplug-aware rescans. Moving the watcher into the service is the next implementation step.".to_string(),
        },
        RuntimeComponent {
            name: "Seat launch lifecycle".to_string(),
            status: if launch_candidate_count > 0 {
                RuntimeComponentStatus::Prototype
            } else if has_enabled_seats {
                RuntimeComponentStatus::Planned
            } else {
                RuntimeComponentStatus::Blocked
            },
            detail: format!(
                "{launch_candidate_count} seat(s) currently pass the readiness gate for host launch. Supervision, restart policy, and stop handling are planned."
            ),
        },
        RuntimeComponent {
            name: "Admin client API".to_string(),
            status: RuntimeComponentStatus::Planned,
            detail: "The GUI still edits config directly. A local IPC API should replace direct config writes in Phase 2.".to_string(),
        },
        RuntimeComponent {
            name: "Service logs and audit trail".to_string(),
            status: RuntimeComponentStatus::Planned,
            detail: "Structured logs for hotplug events, launches, readiness changes, and isolation experiments are planned.".to_string(),
        },
    ]
}
