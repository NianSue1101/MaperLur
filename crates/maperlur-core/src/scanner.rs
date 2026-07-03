use crate::DeviceInfo;

#[derive(Debug, Clone, Default)]
pub struct DeviceSnapshot {
    pub input_devices: Vec<DeviceInfo>,
    pub displays: Vec<DeviceInfo>,
    pub audio_devices: Vec<DeviceInfo>,
}

impl DeviceSnapshot {
    pub fn total_device_count(&self) -> usize {
        self.input_devices.len() + self.displays.len() + self.audio_devices.len()
    }
}

pub trait DeviceScanner {
    fn scan(&self) -> anyhow::Result<DeviceSnapshot>;
}
