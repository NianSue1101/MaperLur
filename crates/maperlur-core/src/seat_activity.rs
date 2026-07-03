use std::collections::HashMap;
use std::time::Instant;

use crate::{ProjectConfig, RawInputEvent, RawInputEventKind};

/// Per-seat aggregate input statistics, updated as raw input events arrive.
///
/// This complements [`crate::VirtualPointerMap`], which tracks mouse pointer
/// positions. The tracker records how many keyboard and mouse events each seat
/// has produced and when it was last active. It is the user-mode feedback layer
/// for "which seat is being used right now" without yet claiming OS-level input
/// isolation.
#[derive(Debug, Clone, Copy, Default)]
pub struct SeatInputStats {
    pub keyboard_events: u64,
    pub mouse_events: u64,
    pub last_activity: Option<Instant>,
}

impl SeatInputStats {
    pub fn total_events(&self) -> u64 {
        self.keyboard_events + self.mouse_events
    }

    pub fn is_active_within(&self, threshold: std::time::Duration) -> bool {
        self.last_activity
            .is_some_and(|instant| instant.elapsed() <= threshold)
    }
}

#[derive(Debug, Clone, Default)]
pub struct SeatActivityTracker {
    stats: HashMap<String, SeatInputStats>,
}

impl SeatActivityTracker {
    pub fn sync_seats(&mut self, config: &ProjectConfig) {
        for seat in &config.seats {
            self.stats.entry(seat.id.clone()).or_default();
        }
        self.stats
            .retain(|seat_id, _| config.seats.iter().any(|seat| &seat.id == seat_id));
    }

    pub fn get(&self, seat_id: &str) -> SeatInputStats {
        self.stats.get(seat_id).copied().unwrap_or_default()
    }

    /// Process one raw input event. Returns the seat id that owns the source
    /// device when the event could be attributed to a configured seat.
    pub fn apply_event(
        &mut self,
        config: &ProjectConfig,
        event: &RawInputEvent,
    ) -> Option<String> {
        let seat = config.owner_of_input(&event.device_id)?;
        let stats = self.stats.entry(seat.id.clone()).or_default();
        match event.kind {
            RawInputEventKind::Keyboard { .. } => stats.keyboard_events += 1,
            RawInputEventKind::Mouse { .. } => stats.mouse_events += 1,
            RawInputEventKind::Hid { .. } => {}
            RawInputEventKind::DeviceChange { .. } => {}
            RawInputEventKind::Unknown { .. } => {}
        }
        stats.last_activity = Some(Instant::now());
        Some(seat.id.clone())
    }

    pub fn seat_ids(&self) -> impl Iterator<Item = &str> {
        self.stats.keys().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RawInputEventKind, SeatConfig};

    fn config_with_assigned_mouse() -> ProjectConfig {
        let mut config = ProjectConfig {
            schema_version: 1,
            seats: vec![SeatConfig::new(1), SeatConfig::new(2)],
        };
        config.assign_input_to(1, "mouse-a");
        config.assign_input_to(0, "keyboard-a");
        config
    }

    #[test]
    fn mouse_events_are_counted_for_the_owning_seat() {
        let config = config_with_assigned_mouse();
        let mut tracker = SeatActivityTracker::default();
        tracker.sync_seats(&config);

        let event = RawInputEvent {
            device_id: "mouse-a".to_string(),
            kind: RawInputEventKind::Mouse {
                dx: 1,
                dy: 1,
                buttons: 0,
            },
        };

        let changed = tracker.apply_event(&config, &event);

        assert_eq!(changed.as_deref(), Some("seat-2"));
        assert_eq!(tracker.get("seat-2").mouse_events, 1);
        assert_eq!(tracker.get("seat-2").keyboard_events, 0);
        assert!(tracker.get("seat-2").last_activity.is_some());
    }

    #[test]
    fn keyboard_events_are_counted_separately() {
        let config = config_with_assigned_mouse();
        let mut tracker = SeatActivityTracker::default();
        tracker.sync_seats(&config);

        let event = RawInputEvent {
            device_id: "keyboard-a".to_string(),
            kind: RawInputEventKind::Keyboard {
                vkey: 65,
                make_code: 30,
                flags: 0,
                message: 0x0100,
            },
        };

        let changed = tracker.apply_event(&config, &event);

        assert_eq!(changed.as_deref(), Some("seat-1"));
        assert_eq!(tracker.get("seat-1").keyboard_events, 1);
        assert_eq!(tracker.get("seat-1").mouse_events, 0);
    }

    #[test]
    fn unassigned_events_are_ignored() {
        let config = config_with_assigned_mouse();
        let mut tracker = SeatActivityTracker::default();
        tracker.sync_seats(&config);

        let event = RawInputEvent {
            device_id: "unknown-device".to_string(),
            kind: RawInputEventKind::Mouse {
                dx: 1,
                dy: 1,
                buttons: 0,
            },
        };

        let changed = tracker.apply_event(&config, &event);

        assert_eq!(changed, None);
        assert_eq!(tracker.get("seat-1").total_events(), 0);
        assert_eq!(tracker.get("seat-2").total_events(), 0);
    }
}
