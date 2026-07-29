use maperlur_core::{
    DeviceInfo, DeviceKind, DeviceSnapshot, ProjectConfig, RuntimeComponentStatus, SeatConfig,
    build_runtime_plan,
};

#[test]
fn runtime_plan_marks_ready_seat_launchable() {
    let mut seat = SeatConfig::new(1);
    seat.input_device_ids = vec!["keyboard-a".to_string(), "mouse-a".to_string()];
    seat.display_id = Some("display-a".to_string());
    seat.audio_device_id = Some("audio-a".to_string());
    seat.launch_command = Some("notepad.exe".to_string());
    let config = ProjectConfig {
        schema_version: 1,
        seats: vec![seat],
    };
    let snapshot = complete_snapshot();

    let plan = build_runtime_plan(&config, &snapshot);

    assert_eq!(plan.ready_seat_count(), 1);
    assert!(plan.prototype_ready());
    assert!(plan.seats[0].launchable);
    assert!(
        plan.components
            .iter()
            .any(|component| component.status == RuntimeComponentStatus::Prototype)
    );
}

#[test]
fn runtime_plan_reports_disabled_seat_as_not_launchable() {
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

    let plan = build_runtime_plan(&config, &complete_snapshot());

    assert_eq!(plan.ready_seat_count(), 0);
    assert!(!plan.seats[0].enabled);
    assert!(!plan.seats[0].launchable);
    assert!(
        plan.seats[0]
            .issues
            .iter()
            .any(|issue| issue == "Seat is disabled")
    );
}

fn complete_snapshot() -> DeviceSnapshot {
    DeviceSnapshot {
        input_devices: vec![
            device("keyboard-a", DeviceKind::Keyboard),
            device("mouse-a", DeviceKind::Mouse),
        ],
        displays: vec![device("display-a", DeviceKind::Display)],
        audio_devices: vec![device("audio-a", DeviceKind::Audio)],
    }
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
