use maperlur_core::{
    DeviceInfo, DeviceKind, DeviceSnapshot, ProjectConfig, SeatConfig, quick_setup_seat,
};

#[test]
fn quick_setup_assigns_free_devices_and_launch_command() {
    let mut config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1)],
    };
    let snapshot = snapshot();

    let result = quick_setup_seat(&mut config, &snapshot, 0, Some("notepad.exe")).unwrap();

    assert_eq!(result.seat_id, "seat-1");
    assert_eq!(result.assigned_keyboard.as_deref(), Some("keyboard-1"));
    assert_eq!(result.assigned_mouse.as_deref(), Some("mouse-1"));
    assert_eq!(result.assigned_display.as_deref(), Some("display-1"));
    assert_eq!(result.assigned_audio.as_deref(), Some("audio-1"));
    assert!(result.launch_command_set);
    assert_eq!(config.seats[0].launch_command.as_deref(), Some("notepad.exe"));
    assert!(config.seats[0].input_device_ids.contains(&"keyboard-1".to_string()));
    assert!(config.seats[0].input_device_ids.contains(&"mouse-1".to_string()));
    assert_eq!(config.seats[0].display_id.as_deref(), Some("display-1"));
    assert_eq!(config.seats[0].audio_device_id.as_deref(), Some("audio-1"));
}

#[test]
fn quick_setup_does_not_steal_from_another_seat() {
    let mut config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1), SeatConfig::new(2)],
    };
    config.assign_input_to(0, "keyboard-1");
    config.assign_input_to(0, "mouse-1");
    config.assign_display_to(0, Some("display-1".to_string()));
    config.assign_audio_to(0, Some("audio-1".to_string()));

    let result = quick_setup_seat(&mut config, &snapshot(), 1, Some("calc.exe")).unwrap();

    assert_eq!(result.assigned_keyboard.as_deref(), Some("keyboard-2"));
    assert_eq!(result.assigned_mouse.as_deref(), Some("mouse-2"));
    assert_eq!(result.assigned_display.as_deref(), Some("display-2"));
    assert_eq!(result.assigned_audio.as_deref(), Some("audio-2"));
    assert!(config.seats[0].input_device_ids.contains(&"keyboard-1".to_string()));
    assert!(config.seats[0].input_device_ids.contains(&"mouse-1".to_string()));
    assert_eq!(config.seats[0].display_id.as_deref(), Some("display-1"));
    assert_eq!(config.seats[0].audio_device_id.as_deref(), Some("audio-1"));
}

#[test]
fn quick_setup_keeps_existing_valid_assignments() {
    let mut config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1)],
    };
    config.assign_input_to(0, "keyboard-2");
    config.assign_display_to(0, Some("display-2".to_string()));
    config.assign_audio_to(0, Some("audio-2".to_string()));
    config.seats[0].launch_command = Some("existing.exe".to_string());

    let result = quick_setup_seat(&mut config, &snapshot(), 0, Some("notepad.exe")).unwrap();

    assert_eq!(result.assigned_keyboard, None);
    assert_eq!(result.assigned_mouse.as_deref(), Some("mouse-1"));
    assert_eq!(result.assigned_display, None);
    assert_eq!(result.assigned_audio, None);
    assert!(!result.launch_command_set);
    assert!(config.seats[0].input_device_ids.contains(&"keyboard-2".to_string()));
    assert_eq!(config.seats[0].launch_command.as_deref(), Some("existing.exe"));
}

fn snapshot() -> DeviceSnapshot {
    DeviceSnapshot {
        input_devices: vec![
            device("keyboard-1", "Keyboard 1", DeviceKind::Keyboard),
            device("keyboard-2", "Keyboard 2", DeviceKind::Keyboard),
            device("mouse-1", "Mouse 1", DeviceKind::Mouse),
            device("mouse-2", "Mouse 2", DeviceKind::Mouse),
        ],
        displays: vec![
            device("display-1", "Display 1", DeviceKind::Display),
            device("display-2", "Display 2", DeviceKind::Display),
        ],
        audio_devices: vec![
            device("audio-1", "Audio 1", DeviceKind::Audio),
            device("audio-2", "Audio 2", DeviceKind::Audio),
        ],
    }
}

fn device(id: &str, name: &str, kind: DeviceKind) -> DeviceInfo {
    DeviceInfo {
        id: id.to_string(),
        name: name.to_string(),
        kind,
        raw_path: None,
        display_bounds: None,
    }
}
