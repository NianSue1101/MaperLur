use std::{sync::mpsc::Sender, thread::JoinHandle};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawInputEvent {
    pub device_id: String,
    pub kind: RawInputEventKind,
}

impl RawInputEvent {
    pub fn summary(&self) -> String {
        match &self.kind {
            RawInputEventKind::Mouse { dx, dy, buttons } => {
                format!("mouse dx={dx} dy={dy} buttons=0x{buttons:08x}")
            }
            RawInputEventKind::Keyboard {
                vkey,
                make_code,
                flags,
                message,
            } => format!(
                "keyboard vkey={vkey} make={make_code} flags=0x{flags:04x} message=0x{message:04x}"
            ),
            RawInputEventKind::Hid { size, count } => format!("hid size={size} count={count}"),
            RawInputEventKind::DeviceChange { code } => format!("device change code={code}"),
            RawInputEventKind::Unknown { raw_type } => format!("unknown raw input type={raw_type}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawInputEventKind {
    Mouse {
        dx: i32,
        dy: i32,
        buttons: u32,
    },
    Keyboard {
        vkey: u16,
        make_code: u16,
        flags: u16,
        message: u32,
    },
    Hid {
        size: u32,
        count: u32,
    },
    DeviceChange {
        code: usize,
    },
    Unknown {
        raw_type: u32,
    },
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RawInputMonitorOptions {
    pub duration_ms: Option<u32>,
    pub max_events: Option<usize>,
}

pub fn listen_raw_input(
    sender: Sender<RawInputEvent>,
    options: RawInputMonitorOptions,
) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        crate::raw_input_monitor::listen(sender, options)
    }

    #[cfg(not(windows))]
    {
        let _ = (sender, options);
        anyhow::bail!("Raw Input listening is only available on Windows")
    }
}

pub fn spawn_raw_input_listener(
    sender: Sender<RawInputEvent>,
    options: RawInputMonitorOptions,
) -> JoinHandle<anyhow::Result<()>> {
    std::thread::spawn(move || listen_raw_input(sender, options))
}
