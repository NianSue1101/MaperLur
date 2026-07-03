use maperlur_core::{RawInputEvent, RawInputEventKind};

#[test]
fn mouse_event_summary_includes_motion_and_buttons() {
    let event = RawInputEvent {
        device_id: "mouse-a".to_string(),
        kind: RawInputEventKind::Mouse {
            dx: 4,
            dy: -2,
            buttons: 1,
        },
    };

    assert_eq!(event.summary(), "mouse dx=4 dy=-2 buttons=0x00000001");
}
