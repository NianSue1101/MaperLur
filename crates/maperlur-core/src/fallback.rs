use crate::{DeviceScanner, DeviceSnapshot};

pub struct FallbackDeviceScanner;

impl DeviceScanner for FallbackDeviceScanner {
    fn scan(&self) -> anyhow::Result<DeviceSnapshot> {
        Ok(DeviceSnapshot::default())
    }
}
