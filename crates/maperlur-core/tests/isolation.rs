use maperlur_core::{
    DeviceInfo, DeviceKind, DeviceSnapshot, IsolationExperimentLog, IsolationObservation,
    IsolationObservationKind, IsolationObservationOutcome, IsolationTrack, IsolationTrackStatus,
    ProjectConfig, SeatConfig, build_isolation_plan,
};

#[test]
fn isolation_plan_has_actionable_tracks_with_devices() {
    let config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1)],
    };
    let snapshot = DeviceSnapshot {
        input_devices: vec![device("keyboard-a", DeviceKind::Keyboard)],
        displays: vec![device("display-a", DeviceKind::Display)],
        audio_devices: Vec::new(),
    };

    let plan = build_isolation_plan(&config, &snapshot);

    assert!(plan.has_actionable_track());
    assert_eq!(
        status_for(&plan, IsolationTrack::UserModeInputRouter),
        IsolationTrackStatus::Started
    );
    assert_eq!(
        status_for(&plan, IsolationTrack::Win32DesktopBoundary),
        IsolationTrackStatus::ReadyForExperiment
    );
}

#[test]
fn isolation_plan_blocks_streaming_until_two_ready_seats_exist() {
    let config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1)],
    };

    let plan = build_isolation_plan(&config, &DeviceSnapshot::default());

    assert_eq!(plan.ready_seats, 0);
    assert_eq!(
        status_for(&plan, IsolationTrack::VmStreaming),
        IsolationTrackStatus::Blocked
    );
}

#[test]
fn isolation_experiment_log_counts_failed_observations() {
    let mut log = IsolationExperimentLog::new(
        IsolationTrack::UserModeInputRouter,
        vec!["seat-1".to_string(), "seat-2".to_string()],
    );
    log.record(IsolationObservation {
        kind: IsolationObservationKind::InputRouting,
        outcome: IsolationObservationOutcome::Fail,
        seat_id: Some("seat-1".to_string()),
        summary: "Keyboard event reached the foreground seat".to_string(),
        expected: "Only seat-1 host receives the event".to_string(),
        actual: "Windows also delivered it to the foreground desktop".to_string(),
    });
    log.set_conclusion("User-mode observation is not enough for suppression.");

    assert_eq!(log.failed_observation_count(), 1);
    assert!(log.conclusion.is_some());
}

#[test]
fn isolation_enums_parse_common_aliases() {
    assert_eq!(
        "input-router".parse::<IsolationTrack>().unwrap(),
        IsolationTrack::UserModeInputRouter
    );
    assert_eq!(
        "desktop".parse::<IsolationTrack>().unwrap(),
        IsolationTrack::Win32DesktopBoundary
    );
    assert_eq!(
        "audio".parse::<IsolationObservationKind>().unwrap(),
        IsolationObservationKind::AudioRouting
    );
    assert_eq!(
        "failed".parse::<IsolationObservationOutcome>().unwrap(),
        IsolationObservationOutcome::Fail
    );
}

fn status_for(
    plan: &maperlur_core::IsolationPlan,
    track: IsolationTrack,
) -> IsolationTrackStatus {
    plan.tracks
        .iter()
        .find(|report| report.track == track)
        .map(|report| report.status)
        .expect("track exists")
}

fn device(id: &str, kind: DeviceKind) -> DeviceInfo {
    DeviceInfo {
        id: id.to_string(),
        name: id.to_string(),
        kind,
        raw_path: Some(id.to_string()),
        display_bounds: None,
    }
}
