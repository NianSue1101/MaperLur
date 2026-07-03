use maperlur_core::{ProjectConfig, SeatConfig};

#[test]
fn input_assignment_moves_device_between_seats() {
    let mut config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1), SeatConfig::new(2)],
    };

    config.assign_input_to(0, "keyboard-a");
    config.assign_input_to(1, "keyboard-a");

    assert!(
        !config.seats[0]
            .input_device_ids
            .contains(&"keyboard-a".to_string())
    );
    assert!(
        config.seats[1]
            .input_device_ids
            .contains(&"keyboard-a".to_string())
    );
}

#[test]
fn display_assignment_is_exclusive() {
    let mut config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1), SeatConfig::new(2)],
    };

    config.assign_display_to(0, Some("display-1".to_string()));
    config.assign_display_to(1, Some("display-1".to_string()));

    assert_eq!(config.seats[0].display_id, None);
    assert_eq!(config.seats[1].display_id.as_deref(), Some("display-1"));
}

#[test]
fn audio_assignment_is_exclusive() {
    let mut config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1), SeatConfig::new(2)],
    };

    config.assign_audio_to(0, Some("audio-1".to_string()));
    config.assign_audio_to(1, Some("audio-1".to_string()));

    assert_eq!(config.seats[0].audio_device_id, None);
    assert_eq!(config.seats[1].audio_device_id.as_deref(), Some("audio-1"));
}

#[test]
fn new_seat_is_enabled_by_default() {
    let seat = SeatConfig::new(1);

    assert!(seat.enabled);
    assert_eq!(seat.audio_device_id, None);
}

#[test]
fn next_seat_skips_existing_ids() {
    let config = ProjectConfig {
        schema_version: 1,
        seats: vec![SeatConfig::new(1), SeatConfig::new(2), SeatConfig::new(4)],
    };

    assert_eq!(config.next_seat().id, "seat-3");
}

#[test]
fn new_seat_has_no_launch_command_by_default() {
    let seat = SeatConfig::new(1);

    assert_eq!(seat.launch_command, None);
}
