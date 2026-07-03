use crate::{DeviceSnapshot, DisplayBounds, ProjectConfig, evaluate_project_readiness};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostLaunchCandidate {
    pub seat_id: String,
    pub seat_name: String,
    pub display_bounds: Option<DisplayBounds>,
}

pub fn ready_host_launch_candidates(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
) -> Vec<HostLaunchCandidate> {
    let readiness = evaluate_project_readiness(config, snapshot);

    config
        .seats
        .iter()
        .filter(|seat| {
            readiness
                .seats
                .iter()
                .find(|report| report.seat_id == seat.id)
                .is_some_and(|report| report.ready)
        })
        .map(|seat| HostLaunchCandidate {
            seat_id: seat.id.clone(),
            seat_name: seat.name.clone(),
            display_bounds: seat.display_id.as_ref().and_then(|display_id| {
                snapshot
                    .displays
                    .iter()
                    .find(|display| &display.id == display_id)
                    .and_then(|display| display.display_bounds)
            }),
        })
        .collect()
}
