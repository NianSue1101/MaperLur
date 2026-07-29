use std::collections::HashMap;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::{
    IsolationObservation, IsolationObservationKind, IsolationObservationOutcome, ProjectConfig,
    RawInputEvent, RawInputEventKind,
};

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputRoutingObservationReport {
    pub schema_version: u32,
    pub duration_ms: Option<u32>,
    pub max_events: Option<usize>,
    pub assigned_events: u64,
    pub unassigned_events: u64,
    pub seats: Vec<SeatInputObservation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatInputObservation {
    pub seat_id: String,
    pub seat_name: String,
    pub enabled: bool,
    pub assigned_input_device_count: usize,
    pub keyboard_events: u64,
    pub mouse_events: u64,
    pub total_events: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputRoutingObservationSummary {
    pub schema_version: u32,
    pub total_events: u64,
    pub assigned_events: u64,
    pub unassigned_events: u64,
    pub enabled_seat_count: usize,
    pub seats_with_assigned_inputs: usize,
    pub seats_with_events: usize,
    pub active_seat_ids: Vec<String>,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub next_actions: Vec<String>,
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
    pub fn apply_event(&mut self, config: &ProjectConfig, event: &RawInputEvent) -> Option<String> {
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

pub fn build_input_routing_observation_report(
    config: &ProjectConfig,
    tracker: &SeatActivityTracker,
    duration_ms: Option<u32>,
    max_events: Option<usize>,
    assigned_events: u64,
    unassigned_events: u64,
) -> InputRoutingObservationReport {
    InputRoutingObservationReport {
        schema_version: 1,
        duration_ms,
        max_events,
        assigned_events,
        unassigned_events,
        seats: config
            .seats
            .iter()
            .map(|seat| {
                let stats = tracker.get(&seat.id);
                SeatInputObservation {
                    seat_id: seat.id.clone(),
                    seat_name: seat.name.clone(),
                    enabled: seat.enabled,
                    assigned_input_device_count: seat.input_device_ids.len(),
                    keyboard_events: stats.keyboard_events,
                    mouse_events: stats.mouse_events,
                    total_events: stats.total_events(),
                }
            })
            .collect(),
    }
}

pub fn summarize_input_routing_observation(
    report: &InputRoutingObservationReport,
) -> InputRoutingObservationSummary {
    let total_events = report.assigned_events + report.unassigned_events;
    let enabled_seat_count = report.seats.iter().filter(|seat| seat.enabled).count();
    let seats_with_assigned_inputs = report
        .seats
        .iter()
        .filter(|seat| seat.enabled && seat.assigned_input_device_count > 0)
        .count();
    let active_seat_ids: Vec<String> = report
        .seats
        .iter()
        .filter(|seat| seat.total_events > 0)
        .map(|seat| seat.seat_id.clone())
        .collect();
    let seats_with_events = active_seat_ids.len();

    let mut blockers = Vec::new();
    let mut warnings = Vec::new();
    let mut next_actions = Vec::new();

    if total_events == 0 {
        blockers.push("No input events were observed.".to_string());
        next_actions.push(
            "Move or press the devices assigned to each seat while the observation is running."
                .to_string(),
        );
    }
    if report.unassigned_events > 0 {
        blockers.push(format!(
            "{} input event(s) were not assigned to any configured seat.",
            report.unassigned_events
        ));
        next_actions.push(
            "Use device flashing/capture to assign the active physical keyboards and mice before treating this as isolation evidence."
                .to_string(),
        );
    }
    if enabled_seat_count >= 2 && seats_with_assigned_inputs < 2 {
        blockers.push(format!(
            "Only {seats_with_assigned_inputs} enabled seat(s) have assigned input devices."
        ));
        next_actions
            .push("Capture one keyboard and one mouse for each of two enabled seats.".to_string());
    }
    if seats_with_assigned_inputs >= 2 && seats_with_events < 2 {
        warnings.push(format!(
            "Only {seats_with_events} seat(s) produced input events during this observation."
        ));
        next_actions.push(
            "Repeat the observation and intentionally trigger each seat's keyboard and mouse."
                .to_string(),
        );
    }
    if total_events > 0 && report.assigned_events == total_events && seats_with_events >= 2 {
        next_actions.push(
            "Use this as a candidate before/after baseline for short HidHide isolation tests."
                .to_string(),
        );
    }

    next_actions.sort();
    next_actions.dedup();

    InputRoutingObservationSummary {
        schema_version: 1,
        total_events,
        assigned_events: report.assigned_events,
        unassigned_events: report.unassigned_events,
        enabled_seat_count,
        seats_with_assigned_inputs,
        seats_with_events,
        active_seat_ids,
        blockers,
        warnings,
        next_actions,
    }
}

pub fn build_input_routing_isolation_observation(
    report: &InputRoutingObservationReport,
    source_label: impl AsRef<str>,
) -> IsolationObservation {
    let summary = summarize_input_routing_observation(report);
    let source_label = source_label.as_ref();
    let outcome = if !summary.blockers.is_empty() {
        IsolationObservationOutcome::Fail
    } else if !summary.warnings.is_empty() {
        IsolationObservationOutcome::Warn
    } else {
        IsolationObservationOutcome::Pass
    };
    let active_seats = format_observation_list(&summary.active_seat_ids);
    let blockers = format_observation_list(&summary.blockers);
    let warnings = format_observation_list(&summary.warnings);
    let seat_lines = report
        .seats
        .iter()
        .map(|seat| {
            format!(
                "{} ({}) enabled={} inputs={} keyboard={} mouse={} total={}",
                seat.seat_name,
                seat.seat_id,
                seat.enabled,
                seat.assigned_input_device_count,
                seat.keyboard_events,
                seat.mouse_events,
                seat.total_events
            )
        })
        .collect::<Vec<_>>()
        .join("; ");

    IsolationObservation {
        kind: IsolationObservationKind::InputRouting,
        outcome,
        seat_id: None,
        summary: format!(
            "Input routing observation from {source_label}: {}/{} event(s) assigned; active seats: {}; blockers={}; warnings={}.",
            summary.assigned_events,
            summary.total_events,
            active_seats,
            summary.blockers.len(),
            summary.warnings.len()
        ),
        expected: "All observed keyboard/mouse events are assigned to configured seats, and a two-seat baseline should show activity from both seats before short HidHide isolation tests."
            .to_string(),
        actual: format!(
            "duration_ms={:?}; max_events={:?}; assigned_events={}; unassigned_events={}; active_seats={}; seats=[{}]; blockers=[{}]; warnings=[{}]",
            report.duration_ms,
            report.max_events,
            summary.assigned_events,
            summary.unassigned_events,
            active_seats,
            seat_lines,
            blockers,
            warnings
        ),
    }
}

fn format_observation_list(values: &[String]) -> String {
    if values.is_empty() {
        "<none>".to_string()
    } else {
        values.join(", ")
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

    #[test]
    fn observation_report_serializes_stable_counts() {
        let config = config_with_assigned_mouse();
        let mut tracker = SeatActivityTracker::default();
        tracker.sync_seats(&config);
        tracker.apply_event(
            &config,
            &RawInputEvent {
                device_id: "mouse-a".to_string(),
                kind: RawInputEventKind::Mouse {
                    dx: 1,
                    dy: 1,
                    buttons: 0,
                },
            },
        );

        let report =
            build_input_routing_observation_report(&config, &tracker, Some(5000), Some(4), 1, 2);

        assert_eq!(report.schema_version, 1);
        assert_eq!(report.duration_ms, Some(5000));
        assert_eq!(report.max_events, Some(4));
        assert_eq!(report.assigned_events, 1);
        assert_eq!(report.unassigned_events, 2);
        assert_eq!(report.seats.len(), 2);
        assert_eq!(report.seats[1].seat_id, "seat-2");
        assert_eq!(report.seats[1].mouse_events, 1);
        assert_eq!(report.seats[1].total_events, 1);
    }

    #[test]
    fn observation_summary_flags_unassigned_events() {
        let report = InputRoutingObservationReport {
            schema_version: 1,
            duration_ms: Some(1000),
            max_events: Some(4),
            assigned_events: 0,
            unassigned_events: 4,
            seats: vec![SeatInputObservation {
                seat_id: "seat-1".to_string(),
                seat_name: "Seat 1".to_string(),
                enabled: true,
                assigned_input_device_count: 0,
                keyboard_events: 0,
                mouse_events: 0,
                total_events: 0,
            }],
        };

        let summary = summarize_input_routing_observation(&report);

        assert_eq!(summary.total_events, 4);
        assert_eq!(summary.unassigned_events, 4);
        assert!(
            summary
                .blockers
                .iter()
                .any(|blocker| blocker.contains("not assigned"))
        );
    }

    #[test]
    fn observation_summary_accepts_two_active_assigned_seats_as_baseline() {
        let report = InputRoutingObservationReport {
            schema_version: 1,
            duration_ms: Some(1000),
            max_events: Some(8),
            assigned_events: 8,
            unassigned_events: 0,
            seats: vec![
                SeatInputObservation {
                    seat_id: "seat-1".to_string(),
                    seat_name: "Seat 1".to_string(),
                    enabled: true,
                    assigned_input_device_count: 2,
                    keyboard_events: 2,
                    mouse_events: 2,
                    total_events: 4,
                },
                SeatInputObservation {
                    seat_id: "seat-2".to_string(),
                    seat_name: "Seat 2".to_string(),
                    enabled: true,
                    assigned_input_device_count: 2,
                    keyboard_events: 2,
                    mouse_events: 2,
                    total_events: 4,
                },
            ],
        };

        let summary = summarize_input_routing_observation(&report);

        assert!(summary.blockers.is_empty());
        assert_eq!(summary.seats_with_events, 2);
        assert_eq!(summary.active_seat_ids, vec!["seat-1", "seat-2"]);
        assert!(
            summary
                .next_actions
                .iter()
                .any(|action| action.contains("candidate before/after baseline"))
        );
    }

    #[test]
    fn isolation_observation_from_input_routing_report_marks_blockers_as_fail() {
        let report = InputRoutingObservationReport {
            schema_version: 1,
            duration_ms: Some(1000),
            max_events: Some(4),
            assigned_events: 0,
            unassigned_events: 4,
            seats: vec![SeatInputObservation {
                seat_id: "seat-1".to_string(),
                seat_name: "Seat 1".to_string(),
                enabled: true,
                assigned_input_device_count: 1,
                keyboard_events: 0,
                mouse_events: 0,
                total_events: 0,
            }],
        };

        let observation = build_input_routing_isolation_observation(&report, "observe.json");

        assert_eq!(observation.kind, IsolationObservationKind::InputRouting);
        assert_eq!(observation.outcome, IsolationObservationOutcome::Fail);
        assert!(observation.summary.contains("0/4 event(s) assigned"));
        assert!(observation.actual.contains("not assigned"));
    }

    #[test]
    fn isolation_observation_from_clean_two_seat_report_passes() {
        let report = InputRoutingObservationReport {
            schema_version: 1,
            duration_ms: Some(1000),
            max_events: Some(8),
            assigned_events: 8,
            unassigned_events: 0,
            seats: vec![
                SeatInputObservation {
                    seat_id: "seat-1".to_string(),
                    seat_name: "Seat 1".to_string(),
                    enabled: true,
                    assigned_input_device_count: 2,
                    keyboard_events: 2,
                    mouse_events: 2,
                    total_events: 4,
                },
                SeatInputObservation {
                    seat_id: "seat-2".to_string(),
                    seat_name: "Seat 2".to_string(),
                    enabled: true,
                    assigned_input_device_count: 2,
                    keyboard_events: 2,
                    mouse_events: 2,
                    total_events: 4,
                },
            ],
        };

        let observation = build_input_routing_isolation_observation(&report, "observe.json");

        assert_eq!(observation.outcome, IsolationObservationOutcome::Pass);
        assert!(observation.summary.contains("8/8 event(s) assigned"));
        assert!(observation.actual.contains("seat-1, seat-2"));
    }
}
