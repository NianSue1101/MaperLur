use anyhow::Context;

use crate::{DeviceKind, DeviceSnapshot, ProjectConfig};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickSetupResult {
    pub seat_id: String,
    pub assigned_keyboard: Option<String>,
    pub assigned_mouse: Option<String>,
    pub assigned_display: Option<String>,
    pub assigned_audio: Option<String>,
    pub launch_command_set: bool,
}

pub fn quick_setup_seat(
    config: &mut ProjectConfig,
    snapshot: &DeviceSnapshot,
    seat_index: usize,
    default_launch: Option<&str>,
) -> anyhow::Result<QuickSetupResult> {
    let seat = config
        .seats
        .get(seat_index)
        .with_context(|| format!("seat index {seat_index} does not exist"))?;
    let seat_id = seat.id.clone();

    let needs_keyboard = !seat_has_input_kind(config, snapshot, seat_index, DeviceKind::Keyboard)?;
    let needs_mouse = !seat_has_input_kind(config, snapshot, seat_index, DeviceKind::Mouse)?;
    let needs_display = seat.display_id.is_none();
    let needs_audio = seat.audio_device_id.is_none();
    let needs_launch = seat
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
        launch_command_set,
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
