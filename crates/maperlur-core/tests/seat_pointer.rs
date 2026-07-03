use maperlur_core::{
    ProjectConfig, RawInputEvent, RawInputEventKind, SeatConfig, VirtualPointerMap,
};

#[test]
fn assigned_mouse_event_moves_only_owner_seat_pointer() {
    let mut config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1), SeatConfig::new(2)],
    };
    config.assign_input_to(1, "mouse-a");

    let mut pointers = VirtualPointerMap::default();
    pointers.sync_seats(&config);
    let changed_seat = pointers.apply_event(
        &config,
        &RawInputEvent {
            device_id: "mouse-a".to_string(),
            kind: RawInputEventKind::Mouse {
                dx: 10,
                dy: -5,
                buttons: 0,
            },
        },
    );

    assert_eq!(changed_seat.as_deref(), Some("seat-2"));
    assert_eq!(pointers.get("seat-1").x, 0.5);
    assert!(pointers.get("seat-2").x > 0.5);
    assert!(pointers.get("seat-2").y < 0.5);
}

#[test]
fn unassigned_mouse_event_does_not_move_any_pointer() {
    let config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1)],
    };
    let mut pointers = VirtualPointerMap::default();
    pointers.sync_seats(&config);

    let changed_seat = pointers.apply_event(
        &config,
        &RawInputEvent {
            device_id: "mouse-a".to_string(),
            kind: RawInputEventKind::Mouse {
                dx: 10,
                dy: 10,
                buttons: 0,
            },
        },
    );

    assert_eq!(changed_seat, None);
    assert_eq!(pointers.get("seat-1").x, 0.5);
    assert_eq!(pointers.get("seat-1").y, 0.5);
}
