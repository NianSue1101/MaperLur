use anyhow::Context;

use crate::{DeviceKind, DeviceSnapshot, ProjectConfig};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickSetupResult {
    pub seat_id: String,
    pub assigned_keyboard: Option<String>,
    pub assigned_mouse: Option<String>,
    pub assigned_display: Option<String>,
    pub assigned_audio: Option<String>,
    pub removed_missing_input_devices: Vec<String>,
    pub cleared_missing_display: Option<String>,
    pub cleared_missing_audio: Option<String>,
    pub launch_command_set: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsterTwoSeatSetupResult {
    pub created_seats: Vec<String>,
    pub quick_setup_results: Vec<QuickSetupResult>,
    pub windows_users_set: Vec<String>,
    pub missing_windows_user_seats: Vec<String>,
}

pub fn prepare_aster_two_seats(
    config: &mut ProjectConfig,
    snapshot: &DeviceSnapshot,
    default_launch: Option<&str>,
    windows_users: &[String],
) -> anyhow::Result<AsterTwoSeatSetupResult> {
    config.ensure_non_empty();

    let mut created_seats = Vec::new();
    while config.seats.len() < 2 {
        let seat = config.next_seat();
        created_seats.push(seat.id.clone());
        config.seats.push(seat);
    }

    for seat in config.seats.iter_mut().take(2) {
        seat.enabled = true;
    }

    let mut windows_users_set = Vec::new();
    for (index, user) in windows_users.iter().take(2).enumerate() {
        let user = user.trim();
        if user.is_empty() {
            continue;
        }
        if let Some(seat) = config.seats.get_mut(index) {
            seat.windows_user = Some(user.to_string());
            windows_users_set.push(seat.id.clone());
        }
    }

    let mut quick_setup_results = Vec::new();
    for seat_index in 0..2 {
        quick_setup_results.push(quick_setup_seat(
            config,
            snapshot,
            seat_index,
            default_launch,
        )?);
    }

    let missing_windows_user_seats = config
        .seats
        .iter()
        .take(2)
        .filter(|seat| {
            seat.windows_user
                .as_deref()
                .is_none_or(|user| user.trim().is_empty())
        })
        .map(|seat| seat.id.clone())
        .collect();

    Ok(AsterTwoSeatSetupResult {
        created_seats,
        quick_setup_results,
        windows_users_set,
        missing_windows_user_seats,
    })
}

pub fn quick_setup_seat(
    config: &mut ProjectConfig,
    snapshot: &DeviceSnapshot,
    seat_index: usize,
    default_launch: Option<&str>,
) -> anyhow::Result<QuickSetupResult> {
    let seat_id = config
        .seats
        .get(seat_index)
        .with_context(|| format!("seat index {seat_index} does not exist"))?
        .id
        .clone();

    let cleanup = cleanup_missing_assignments(config, snapshot, seat_index)?;

    let needs_keyboard = !seat_has_input_kind(config, snapshot, seat_index, DeviceKind::Keyboard)?;
    let needs_mouse = !seat_has_input_kind(config, snapshot, seat_index, DeviceKind::Mouse)?;
    let needs_display = !seat_has_display(config, snapshot, seat_index)?;
    let needs_audio = !seat_has_audio(config, snapshot, seat_index)?;
    let needs_launch = config.seats[seat_index]
        .launch_command
        .as_deref()
        .is_none_or(|command| command.trim().is_empty());

    let keyboard_id = if needs_keyboard {
        first_free_input(config, snapshot, DeviceKind::Keyboard)
    } else {
        None
    };
    let mouse_id = if needs_mouse {
        first_free_input(config, snapshot, DeviceKind::Mouse)
    } else {
        None
    };
    let display_id = if needs_display {
        first_free_display(config, snapshot)
    } else {
        None
    };
    let audio_id = if needs_audio {
        first_free_audio(config, snapshot)
    } else {
        None
    };

    if let Some(device_id) = keyboard_id.as_deref() {
        config.assign_input_to(seat_index, device_id);
    }
    if let Some(device_id) = mouse_id.as_deref() {
        config.assign_input_to(seat_index, device_id);
    }
    if let Some(display_id) = display_id.clone() {
        config.assign_display_to(seat_index, Some(display_id));
    }
    if let Some(audio_id) = audio_id.clone() {
        config.assign_audio_to(seat_index, Some(audio_id));
    }

    let mut launch_command_set = false;
    if needs_launch {
        if let Some(command) = default_launch
            .map(str::trim)
            .filter(|command| !command.is_empty())
        {
            let seat = config
                .seats
                .get_mut(seat_index)
                .context("seat disappeared during quick setup")?;
            seat.launch_command = Some(command.to_string());
            launch_command_set = true;
        }
    }

    Ok(QuickSetupResult {
        seat_id,
        assigned_keyboard: keyboard_id,
        assigned_mouse: mouse_id,
        assigned_display: display_id,
        assigned_audio: audio_id,
        removed_missing_input_devices: cleanup.removed_missing_input_devices,
        cleared_missing_display: cleanup.cleared_missing_display,
        cleared_missing_audio: cleanup.cleared_missing_audio,
        launch_command_set,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MissingAssignmentCleanup {
    removed_missing_input_devices: Vec<String>,
    cleared_missing_display: Option<String>,
    cleared_missing_audio: Option<String>,
}

fn cleanup_missing_assignments(
    config: &mut ProjectConfig,
    snapshot: &DeviceSnapshot,
    seat_index: usize,
) -> anyhow::Result<MissingAssignmentCleanup> {
    let input_ids: std::collections::HashSet<&str> = snapshot
        .input_devices
        .iter()
        .map(|device| device.id.as_str())
        .collect();
    let display_ids: std::collections::HashSet<&str> = snapshot
        .displays
        .iter()
        .map(|device| device.id.as_str())
        .collect();
    let audio_ids: std::collections::HashSet<&str> = snapshot
        .audio_devices
        .iter()
        .map(|device| device.id.as_str())
        .collect();

    let seat = config
        .seats
        .get_mut(seat_index)
        .with_context(|| format!("seat index {seat_index} does not exist"))?;

    let mut removed_missing_input_devices = Vec::new();
    seat.input_device_ids.retain(|device_id| {
        let present = input_ids.contains(device_id.as_str());
        if !present {
            removed_missing_input_devices.push(device_id.clone());
        }
        present
    });

    let cleared_missing_display = seat
        .display_id
        .as_ref()
        .filter(|display_id| !display_ids.contains(display_id.as_str()))
        .cloned();
    if cleared_missing_display.is_some() {
        seat.display_id = None;
    }

    let cleared_missing_audio = seat
        .audio_device_id
        .as_ref()
        .filter(|audio_id| !audio_ids.contains(audio_id.as_str()))
        .cloned();
    if cleared_missing_audio.is_some() {
        seat.audio_device_id = None;
    }

    Ok(MissingAssignmentCleanup {
        removed_missing_input_devices,
        cleared_missing_display,
        cleared_missing_audio,
    })
}

fn seat_has_input_kind(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
    seat_index: usize,
    kind: DeviceKind,
) -> anyhow::Result<bool> {
    let seat = config
        .seats
        .get(seat_index)
        .with_context(|| format!("seat index {seat_index} does not exist"))?;

    Ok(seat.input_device_ids.iter().any(|device_id| {
        snapshot
            .input_devices
            .iter()
            .any(|device| device.id == *device_id && device.kind == kind)
    }))
}

fn first_free_input(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
    kind: DeviceKind,
) -> Option<String> {
    snapshot
        .input_devices
        .iter()
        .find(|device| device.kind == kind && config.owner_of_input(&device.id).is_none())
        .map(|device| device.id.clone())
}

fn seat_has_display(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
    seat_index: usize,
) -> anyhow::Result<bool> {
    let seat = config
        .seats
        .get(seat_index)
        .with_context(|| format!("seat index {seat_index} does not exist"))?;
    Ok(seat.display_id.as_ref().is_some_and(|display_id| {
        snapshot
            .displays
            .iter()
            .any(|display| display.id == *display_id)
    }))
}

fn seat_has_audio(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
    seat_index: usize,
) -> anyhow::Result<bool> {
    let seat = config
        .seats
        .get(seat_index)
        .with_context(|| format!("seat index {seat_index} does not exist"))?;
    Ok(seat.audio_device_id.as_ref().is_some_and(|audio_id| {
        snapshot
            .audio_devices
            .iter()
            .any(|audio| audio.id == *audio_id)
    }))
}

fn first_free_display(config: &ProjectConfig, snapshot: &DeviceSnapshot) -> Option<String> {
    snapshot
        .displays
        .iter()
        .find(|display| config.owner_of_display(&display.id).is_none())
        .map(|display| display.id.clone())
}

fn first_free_audio(config: &ProjectConfig, snapshot: &DeviceSnapshot) -> Option<String> {
    snapshot
        .audio_devices
        .iter()
        .find(|audio| config.owner_of_audio(&audio.id).is_none())
        .map(|audio| audio.id.clone())
}
