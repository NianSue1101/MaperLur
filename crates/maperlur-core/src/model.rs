use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Keyboard,
    Mouse,
    Hid,
    Display,
    Audio,
    Unknown,
}

impl DeviceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Keyboard => "Keyboard",
            Self::Mouse => "Mouse",
            Self::Hid => "HID",
            Self::Display => "Display",
            Self::Audio => "Audio",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub raw_path: Option<String>,
    #[serde(default)]
    pub display_bounds: Option<DisplayBounds>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatConfig {
    pub id: String,
    pub name: String,
    pub color: String,
    pub input_device_ids: Vec<String>,
    pub display_id: Option<String>,
    #[serde(default)]
    pub audio_device_id: Option<String>,
    #[serde(default)]
    pub windows_user: Option<String>,
    #[serde(default)]
    pub launch_command: Option<String>,
    #[serde(default = "default_seat_enabled")]
    pub enabled: bool,
}

fn default_seat_enabled() -> bool {
    true
}

impl SeatConfig {
    pub fn new(index: usize) -> Self {
        let palette = [
            "#2f80ed", "#27ae60", "#f2994a", "#eb5757", "#9b51e0", "#00a8a8",
        ];
        Self {
            id: format!("seat-{index}"),
            name: format!("Seat {index}"),
            color: palette[(index - 1) % palette.len()].to_string(),
            input_device_ids: Vec::new(),
            display_id: None,
            audio_device_id: None,
            windows_user: None,
            launch_command: None,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub schema_version: u32,
    pub seats: Vec<SeatConfig>,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            seats: vec![SeatConfig::new(1)],
        }
    }
}

impl ProjectConfig {
    pub fn ensure_non_empty(&mut self) {
        if self.seats.is_empty() {
            self.seats.push(SeatConfig::new(1));
        }
    }

    pub fn next_seat(&self) -> SeatConfig {
        let mut next_index = 1;
        loop {
            let seat = SeatConfig::new(next_index);
            if !self.seats.iter().any(|existing| existing.id == seat.id) {
                return seat;
            }
            next_index += 1;
        }
    }

    pub fn owner_of_input(&self, device_id: &str) -> Option<&SeatConfig> {
        self.seats
            .iter()
            .find(|seat| seat.input_device_ids.iter().any(|id| id == device_id))
    }

    pub fn owner_of_display(&self, display_id: &str) -> Option<&SeatConfig> {
        self.seats
            .iter()
            .find(|seat| seat.display_id.as_deref() == Some(display_id))
    }

    pub fn assign_input_to(&mut self, seat_index: usize, device_id: &str) {
        for seat in &mut self.seats {
            seat.input_device_ids.retain(|id| id != device_id);
        }

        if let Some(seat) = self.seats.get_mut(seat_index) {
            seat.input_device_ids.push(device_id.to_string());
            seat.input_device_ids.sort();
            seat.input_device_ids.dedup();
        }
    }

    pub fn unassign_input(&mut self, device_id: &str) {
        for seat in &mut self.seats {
            seat.input_device_ids.retain(|id| id != device_id);
        }
    }

    pub fn assign_display_to(&mut self, seat_index: usize, display_id: Option<String>) {
        if let Some(display_id) = display_id.as_deref() {
            for seat in &mut self.seats {
                if seat.display_id.as_deref() == Some(display_id) {
                    seat.display_id = None;
                }
            }
        }

        if let Some(seat) = self.seats.get_mut(seat_index) {
            seat.display_id = display_id;
        }
    }

    pub fn owner_of_audio(&self, device_id: &str) -> Option<&SeatConfig> {
        self.seats
            .iter()
            .find(|seat| seat.audio_device_id.as_deref() == Some(device_id))
    }

    pub fn assign_audio_to(&mut self, seat_index: usize, audio_device_id: Option<String>) {
        if let Some(audio_device_id) = audio_device_id.as_deref() {
            for seat in &mut self.seats {
                if seat.audio_device_id.as_deref() == Some(audio_device_id) {
                    seat.audio_device_id = None;
                }
            }
        }

        if let Some(seat) = self.seats.get_mut(seat_index) {
            seat.audio_device_id = audio_device_id;
        }
    }
}
