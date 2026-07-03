use std::collections::HashMap;

use crate::{ProjectConfig, RawInputEvent, RawInputEventKind};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VirtualPointer {
    pub x: f32,
    pub y: f32,
    pub active: bool,
}

impl Default for VirtualPointer {
    fn default() -> Self {
        Self {
            x: 0.5,
            y: 0.5,
            active: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct VirtualPointerMap {
    pointers: HashMap<String, VirtualPointer>,
}

impl VirtualPointerMap {
    pub fn sync_seats(&mut self, config: &ProjectConfig) {
        for seat in &config.seats {
            self.pointers.entry(seat.id.clone()).or_default();
        }
        self.pointers
            .retain(|seat_id, _pointer| config.seats.iter().any(|seat| &seat.id == seat_id));
    }

    pub fn get(&self, seat_id: &str) -> VirtualPointer {
        self.pointers.get(seat_id).copied().unwrap_or_default()
    }

    pub fn apply_event(&mut self, config: &ProjectConfig, event: &RawInputEvent) -> Option<String> {
        let RawInputEventKind::Mouse { dx, dy, buttons } = event.kind else {
            return None;
        };

        let seat = config.owner_of_input(&event.device_id)?;
        let pointer = self.pointers.entry(seat.id.clone()).or_default();
        pointer.x = (pointer.x + dx as f32 * 0.003).clamp(0.02, 0.98);
        pointer.y = (pointer.y + dy as f32 * 0.003).clamp(0.02, 0.98);
        pointer.active = buttons != 0 || dx != 0 || dy != 0;
        Some(seat.id.clone())
    }
}
