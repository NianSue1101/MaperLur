use maperlur_core::{
    DeviceInfo, DeviceKind, DeviceSnapshot, ProjectConfig, SeatConfig, SeatReadinessIssue,
    evaluate_project_readiness,
};

#[test]
fn complete_seat_is_ready() {
    let mut seat = SeatConfig::new(1);
    seat.input_device_ids = vec!["keyboard-a".to_string(), "mouse-a".to_string()];
    seat.display_id = Some("display-a".to_string());
    seat.audio_device_id = Some("audio-a".to_string());
    seat.launch_command = Some("notepad.exe".to_string());
    let config = ProjectConfig {
        schema_version: 1,
        seats: vec![seat],
    };
    let snapshot = DeviceSnapshot {
        input_devices: vec![
            device("keyboard-a", DeviceKind::Keyboard),
            device("mouse-a", DeviceKind::Mouse),
        ],
        displays: vec![device("display-a", DeviceKind::Display)],
        audio_devices: vec![device("audio-a", DeviceKind::Audio)],
    };

    let report = evaluate_project_readiness(&config, &snapshot);

    assert!(report.seats[0].ready);
    assert_eq!(report.ready_count(), 1);
}

#[test]
fn missing_assignments_are_reported() {
    let config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1)],
    };
    let snapshot = DeviceSnapshot::default();

    let report = evaluate_project_readiness(&config, &snapshot);

    assert!(!report.seats[0].ready);
    assert!(
        report.seats[0]
            .issues
            .contains(&SeatReadinessIssue::NoKeyboard)
    );
    assert!(
        report.seats[0]
            .issues
            .contains(&SeatReadinessIssue::NoMouse)
    );
    assert!(
        report.seats[0]
            .issues
            .contains(&SeatReadinessIssue::NoDisplay)
    );
    assert!(
        report.seats[0]
            .issues
            .contains(&SeatReadinessIssue::NoAudio)
    );
    assert!(
        report.seats[0]
            .issues
            .contains(&SeatReadinessIssue::NoLaunchCommand)
    );
}

#[test]
fn disabled_seat_is_not_ready() {
    let mut seat = SeatConfig::new(1);
    seat.enabled = false;
    seat.input_device_ids = vec!["keyboard-a".to_string(), "mouse-a".to_string()];
    seat.display_id = Some("display-a".to_string());
    seat.audio_device_id = Some("audio-a".to_string());
    seat.launch_command = Some("notepad.exe".to_string());
    let config = ProjectConfig {
        schema_version: 1,
        seats: vec![seat],
    };
    let snapshot = DeviceSnapshot::default();

    let report = evaluate_project_readiness(&config, &snapshot);

    assert!(!report.seats[0].ready);
    assert!(
        report.seats[0]
            .issues
            .contains(&SeatReadinessIssue::SeatDisabled)
    );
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
