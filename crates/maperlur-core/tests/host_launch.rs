use maperlur_core::{
    DeviceInfo, DeviceKind, DeviceSnapshot, DisplayBounds, ProjectConfig, SeatConfig,
    ready_host_launch_candidates,
};

#[test]
fn ready_candidates_include_display_bounds() {
    let mut seat = SeatConfig::new(1);
    seat.input_device_ids = vec!["keyboard-1".to_string(), "mouse-1".to_string()];
    seat.display_id = Some("display-1".to_string());
    seat.audio_device_id = Some("audio-1".to_string());
    seat.launch_command = Some("notepad.exe".to_string());
    let config = ProjectConfig {
        schema_version: 1,
        seats: vec![seat],
    };

    let candidates = ready_host_launch_candidates(&config, &snapshot());

    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].seat_id, "seat-1");
    assert_eq!(
        candidates[0].display_bounds,
        Some(DisplayBounds {
            x: 10,
            y: 20,
            width: 1280,
            height: 720,
            primary: true,
        })
    );
}

#[test]
fn incomplete_seats_are_not_candidates() {
    let config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1)],
    };

    assert!(ready_host_launch_candidates(&config, &snapshot()).is_empty());
}

#[test]
fn disabled_seats_are_not_candidates() {
    let mut seat = SeatConfig::new(1);
    seat.enabled = false;
    seat.input_device_ids = vec!["keyboard-1".to_string(), "mouse-1".to_string()];
    seat.display_id = Some("display-1".to_string());
    seat.audio_device_id = Some("audio-1".to_string());
    seat.launch_command = Some("notepad.exe".to_string());
    let config = ProjectConfig {
        schema_version: 1,
        seats: vec![seat],
    };

    assert!(ready_host_launch_candidates(&config, &snapshot()).is_empty());
}

fn snapshot() -> DeviceSnapshot {
    DeviceSnapshot {
        input_devices: vec![
            device("keyboard-1", "Keyboard 1", DeviceKind::Keyboard, None),
            device("mouse-1", "Mouse 1", DeviceKind::Mouse, None),
        ],
        displays: vec![device(
            "display-1",
            "Display 1",
            DeviceKind::Display,
            Some(DisplayBounds {
                x: 10,
                y: 20,
                width: 1280,
                height: 720,
                primary: true,
            }),
        )],
        audio_devices: vec![device("audio-1", "Audio 1", DeviceKind::Audio, None)],
    }
}

fn device(
    id: &str,
    name: &str,
    kind: DeviceKind,
    display_bounds: Option<DisplayBounds>,
) -> DeviceInfo {
    DeviceInfo {
        id: id.to_string(),
        name: name.to_string(),
        kind,
        raw_path: None,
        display_bounds,
    }
}
