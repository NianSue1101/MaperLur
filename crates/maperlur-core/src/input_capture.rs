use crate::{RawInputEvent, RawInputEventKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputCaptureProgress {
    pub seat_index: usize,
    pub keyboard_id: Option<String>,
    pub mouse_id: Option<String>,
}

impl InputCaptureProgress {
    pub fn new(seat_index: usize) -> Self {
        Self {
            seat_index,
            keyboard_id: None,
            mouse_id: None,
        }
    }

    pub fn is_complete(&self) -> bool {
        self.keyboard_id.is_some() && self.mouse_id.is_some()
    }

    pub fn apply_event(&mut self, event: &RawInputEvent) -> InputCaptureEventOutcome {
        if event.device_id.is_empty() {
            return InputCaptureEventOutcome::Ignored(InputCaptureIgnoreReason::EmptyDeviceId);
        }

        match event.kind {
            RawInputEventKind::Keyboard { .. } => {
                if self.keyboard_id.is_some() {
                    return InputCaptureEventOutcome::Ignored(
                        InputCaptureIgnoreReason::DeviceKindAlreadyCaptured(
                            InputCaptureDeviceKind::Keyboard,
                        ),
                    );
                }

                self.keyboard_id = Some(event.device_id.clone());
                InputCaptureEventOutcome::Captured(InputCaptureAssignment {
                    seat_index: self.seat_index,
                    device_id: event.device_id.clone(),
                    device_kind: InputCaptureDeviceKind::Keyboard,
                    complete: self.is_complete(),
                })
            }
            RawInputEventKind::Mouse { .. } => {
                if self.mouse_id.is_some() {
                    return InputCaptureEventOutcome::Ignored(
                        InputCaptureIgnoreReason::DeviceKindAlreadyCaptured(
                            InputCaptureDeviceKind::Mouse,
                        ),
                    );
                }

                self.mouse_id = Some(event.device_id.clone());
                InputCaptureEventOutcome::Captured(InputCaptureAssignment {
                    seat_index: self.seat_index,
                    device_id: event.device_id.clone(),
                    device_kind: InputCaptureDeviceKind::Mouse,
                    complete: self.is_complete(),
                })
            }
            RawInputEventKind::Hid { .. }
            | RawInputEventKind::DeviceChange { .. }
            | RawInputEventKind::Unknown { .. } => {
                InputCaptureEventOutcome::Ignored(InputCaptureIgnoreReason::UnsupportedEventKind)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputCaptureDeviceKind {
    Keyboard,
    Mouse,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputCaptureAssignment {
    pub seat_index: usize,
    pub device_id: String,
    pub device_kind: InputCaptureDeviceKind,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputCaptureEventOutcome {
    Captured(InputCaptureAssignment),
    Ignored(InputCaptureIgnoreReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputCaptureIgnoreReason {
    EmptyDeviceId,
    DeviceKindAlreadyCaptured(InputCaptureDeviceKind),
    UnsupportedEventKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyboard(id: &str) -> RawInputEvent {
        RawInputEvent {
            device_id: id.to_string(),
            kind: RawInputEventKind::Keyboard {
                vkey: 65,
                make_code: 30,
                flags: 0,
                message: 0x0100,
            },
        }
    }

    fn mouse(id: &str) -> RawInputEvent {
        RawInputEvent {
            device_id: id.to_string(),
            kind: RawInputEventKind::Mouse {
                dx: 1,
                dy: 1,
                buttons: 0,
            },
        }
    }

    #[test]
    fn captures_one_keyboard_and_one_mouse_for_seat() {
        let mut capture = InputCaptureProgress::new(1);

        let keyboard_outcome = capture.apply_event(&keyboard("keyboard-a"));
        assert_eq!(
            keyboard_outcome,
            InputCaptureEventOutcome::Captured(InputCaptureAssignment {
                seat_index: 1,
                device_id: "keyboard-a".to_string(),
                device_kind: InputCaptureDeviceKind::Keyboard,
                complete: false,
            })
        );
        assert!(!capture.is_complete());

        let mouse_outcome = capture.apply_event(&mouse("mouse-a"));
        assert_eq!(
            mouse_outcome,
            InputCaptureEventOutcome::Captured(InputCaptureAssignment {
                seat_index: 1,
                device_id: "mouse-a".to_string(),
                device_kind: InputCaptureDeviceKind::Mouse,
                complete: true,
            })
        );
        assert!(capture.is_complete());
    }

    #[test]
    fn ignores_duplicate_device_kind_after_capture() {
        let mut capture = InputCaptureProgress::new(0);

        assert!(matches!(
            capture.apply_event(&keyboard("keyboard-a")),
            InputCaptureEventOutcome::Captured(_)
        ));

        assert_eq!(
            capture.apply_event(&keyboard("keyboard-b")),
            InputCaptureEventOutcome::Ignored(InputCaptureIgnoreReason::DeviceKindAlreadyCaptured(
                InputCaptureDeviceKind::Keyboard
            ))
        );
        assert_eq!(capture.keyboard_id.as_deref(), Some("keyboard-a"));
    }

    #[test]
    fn ignores_hid_unknown_device_change_and_empty_ids() {
        let mut capture = InputCaptureProgress::new(0);

        let unsupported_events = [
            RawInputEvent {
                device_id: "hid-a".to_string(),
                kind: RawInputEventKind::Hid { size: 8, count: 1 },
            },
            RawInputEvent {
                device_id: "change-a".to_string(),
                kind: RawInputEventKind::DeviceChange { code: 1 },
            },
            RawInputEvent {
                device_id: "unknown-a".to_string(),
                kind: RawInputEventKind::Unknown { raw_type: 99 },
            },
        ];

        for event in unsupported_events {
            assert_eq!(
                capture.apply_event(&event),
                InputCaptureEventOutcome::Ignored(InputCaptureIgnoreReason::UnsupportedEventKind)
            );
        }

        assert_eq!(
            capture.apply_event(&RawInputEvent {
                device_id: String::new(),
                kind: RawInputEventKind::Mouse {
                    dx: 1,
                    dy: 1,
                    buttons: 0,
                },
            }),
            InputCaptureEventOutcome::Ignored(InputCaptureIgnoreReason::EmptyDeviceId)
        );
        assert!(!capture.is_complete());
    }
}
