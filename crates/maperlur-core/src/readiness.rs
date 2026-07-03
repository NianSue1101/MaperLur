use std::collections::HashSet;

use crate::{DeviceKind, DeviceSnapshot, ProjectConfig};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectReadinessReport {
    pub seats: Vec<SeatReadinessReport>,
}

impl ProjectReadinessReport {
    pub fn ready_count(&self) -> usize {
        self.seats.iter().filter(|seat| seat.ready).count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatReadinessReport {
    pub seat_id: String,
    pub seat_name: String,
    pub ready: bool,
    pub issues: Vec<SeatReadinessIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeatReadinessIssue {
    NoKeyboard,
    NoMouse,
    NoDisplay,
    NoAudio,
    AssignedInputMissing(String),
    AssignedDisplayMissing(String),
    AssignedAudioMissing(String),
    NoLaunchCommand,
    SeatDisabled,
}

impl SeatReadinessIssue {
    pub fn label(&self) -> String {
        match self {
            Self::NoKeyboard => "No keyboard assigned".to_string(),
            Self::NoMouse => "No mouse assigned".to_string(),
            Self::NoDisplay => "No display assigned".to_string(),
            Self::NoAudio => "No audio device assigned".to_string(),
            Self::AssignedInputMissing(id) => format!("Assigned input is missing: {id}"),
            Self::AssignedDisplayMissing(id) => format!("Assigned display is missing: {id}"),
            Self::AssignedAudioMissing(id) => format!("Assigned audio device is missing: {id}"),
            Self::NoLaunchCommand => "No launch command configured".to_string(),
            Self::SeatDisabled => "Seat is disabled".to_string(),
        }
    }
}

pub fn evaluate_project_readiness(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
) -> ProjectReadinessReport {
    let input_ids: HashSet<&str> = snapshot
        .input_devices
        .iter()
        .map(|device| device.id.as_str())
        .collect();
    let display_ids: HashSet<&str> = snapshot
        .displays
        .iter()
        .map(|device| device.id.as_str())
        .collect();
    let audio_ids: HashSet<&str> = snapshot
        .audio_devices
        .iter()
        .map(|device| device.id.as_str())
        .collect();

    let seats = config
        .seats
        .iter()
        .map(|seat| {
            let mut issues = Vec::new();

            if !seat.enabled {
                issues.push(SeatReadinessIssue::SeatDisabled);
                return SeatReadinessReport {
                    seat_id: seat.id.clone(),
                    seat_name: seat.name.clone(),
                    ready: false,
                    issues,
                };
            }

            let assigned_inputs: Vec<_> = seat
                .input_device_ids
                .iter()
                .filter_map(|id| {
                    snapshot
                        .input_devices
                        .iter()
                        .find(|device| &device.id == id)
                })
                .collect();

            if !assigned_inputs
                .iter()
                .any(|device| device.kind == DeviceKind::Keyboard)
            {
                issues.push(SeatReadinessIssue::NoKeyboard);
            }
            if !assigned_inputs
                .iter()
                .any(|device| device.kind == DeviceKind::Mouse)
            {
                issues.push(SeatReadinessIssue::NoMouse);
            }
            for id in &seat.input_device_ids {
                if !input_ids.contains(id.as_str()) {
                    issues.push(SeatReadinessIssue::AssignedInputMissing(id.clone()));
                }
            }

            match seat.display_id.as_deref() {
                Some(display_id) if display_ids.contains(display_id) => {}
                Some(display_id) => {
                    issues.push(SeatReadinessIssue::AssignedDisplayMissing(
                        display_id.to_string(),
                    ));
                }
                None => issues.push(SeatReadinessIssue::NoDisplay),
            }

            match seat.audio_device_id.as_deref() {
                Some(audio_id) if audio_ids.contains(audio_id) => {}
                Some(audio_id) => {
                    issues.push(SeatReadinessIssue::AssignedAudioMissing(
                        audio_id.to_string(),
                    ));
                }
                None => issues.push(SeatReadinessIssue::NoAudio),
            }

            if seat
                .launch_command
                .as_deref()
                .is_none_or(|command| command.trim().is_empty())
            {
                issues.push(SeatReadinessIssue::NoLaunchCommand);
            }

            SeatReadinessReport {
                seat_id: seat.id.clone(),
                seat_name: seat.name.clone(),
                ready: issues.is_empty(),
                issues,
            }
        })
        .collect();

    ProjectReadinessReport { seats }
}
