use std::{ffi::c_void, mem::size_of, ptr};

use anyhow::{Context, bail};
use windows_sys::{
    Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW},
        Media::Audio::{
            WAVEOUTCAPSW, waveOutGetDevCapsW, waveOutGetNumDevs,
        },
        UI::{
            Input::{
                GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RIDI_DEVICENAME,
                RIM_TYPEHID, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
            },
            WindowsAndMessaging::MONITORINFOF_PRIMARY,
        },
    },
    core::BOOL,
};

use crate::{DeviceInfo, DeviceKind, DeviceScanner, DeviceSnapshot, DisplayBounds};

const UINT_MAX: u32 = u32::MAX;

pub struct WindowsDeviceScanner;

impl DeviceScanner for WindowsDeviceScanner {
    fn scan(&self) -> anyhow::Result<DeviceSnapshot> {
        Ok(DeviceSnapshot {
            input_devices: scan_raw_input_devices()?,
            displays: scan_displays(),
            audio_devices: scan_audio_devices(),
        })
    }
}

fn scan_raw_input_devices() -> anyhow::Result<Vec<DeviceInfo>> {
    let mut count = 0u32;
    let item_size = size_of::<RAWINPUTDEVICELIST>() as u32;

    let first_result = unsafe { GetRawInputDeviceList(ptr::null_mut(), &mut count, item_size) };
    if first_result == UINT_MAX {
        bail!("GetRawInputDeviceList failed while counting devices");
    }

    if count == 0 {
        return Ok(Vec::new());
    }

    let mut devices = vec![
        RAWINPUTDEVICELIST {
            hDevice: ptr::null_mut(),
            dwType: 0,
        };
        count as usize
    ];

    let second_result =
        unsafe { GetRawInputDeviceList(devices.as_mut_ptr(), &mut count, item_size) };
    if second_result == UINT_MAX {
        bail!("GetRawInputDeviceList failed while reading devices");
    }

    let mut output = Vec::with_capacity(second_result as usize);
    for (index, device) in devices.iter().take(second_result as usize).enumerate() {
        let raw_path = device_name(device.hDevice)
            .with_context(|| format!("failed to read raw input device name for item {index}"))?;
        let kind = match device.dwType {
            RIM_TYPEKEYBOARD => DeviceKind::Keyboard,
            RIM_TYPEMOUSE => DeviceKind::Mouse,
            RIM_TYPEHID => DeviceKind::Hid,
            _ => DeviceKind::Unknown,
        };
        let fallback_id = format!("raw-{}-{index}", kind.label().to_ascii_lowercase());
        let id = raw_path.clone().unwrap_or(fallback_id);

        output.push(DeviceInfo {
            id,
            name: friendly_input_name(kind, raw_path.as_deref(), index),
            kind,
            raw_path,
            display_bounds: None,
        });
    }

    output.sort_by(|a, b| a.kind.label().cmp(b.kind.label()).then(a.name.cmp(&b.name)));
    Ok(output)
}

fn device_name(handle: *mut c_void) -> anyhow::Result<Option<String>> {
    let mut char_count = 0u32;
    let count_result = unsafe {
        GetRawInputDeviceInfoW(handle, RIDI_DEVICENAME, ptr::null_mut(), &mut char_count)
    };

    if count_result == UINT_MAX {
        return Ok(None);
    }

    if char_count == 0 {
        return Ok(None);
    }

    let mut buffer = vec![0u16; char_count as usize];
    let read_result = unsafe {
        GetRawInputDeviceInfoW(
            handle,
            RIDI_DEVICENAME,
            buffer.as_mut_ptr().cast::<c_void>(),
            &mut char_count,
        )
    };

    if read_result == UINT_MAX {
        return Ok(None);
    }

    let end = buffer
        .iter()
        .position(|ch| *ch == 0)
        .unwrap_or(buffer.len());
    Ok(Some(String::from_utf16_lossy(&buffer[..end])))
}

fn friendly_input_name(kind: DeviceKind, raw_path: Option<&str>, index: usize) -> String {
    let suffix = raw_path
        .and_then(|path| path.rsplit('#').nth(1))
        .or_else(|| raw_path.and_then(|path| path.rsplit('\\').next()))
        .filter(|part| !part.is_empty())
        .unwrap_or("device");

    format!("{} {} ({suffix})", kind.label(), index + 1)
}

fn scan_displays() -> Vec<DeviceInfo> {
    let mut displays = Vec::<DeviceInfo>::new();
    let lparam = (&mut displays as *mut Vec<DeviceInfo>) as LPARAM;

    unsafe {
        EnumDisplayMonitors(ptr::null_mut(), ptr::null(), Some(enum_monitor), lparam);
    }

    if displays.is_empty() {
        displays.push(DeviceInfo {
            id: "display-primary".to_string(),
            name: "Primary display".to_string(),
            kind: DeviceKind::Display,
            raw_path: None,
            display_bounds: None,
        });
    }

    displays
}

unsafe extern "system" fn enum_monitor(
    monitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let displays = unsafe { &mut *(lparam as *mut Vec<DeviceInfo>) };
    let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;

    if unsafe { GetMonitorInfoW(monitor, (&mut info as *mut MONITORINFOEXW).cast()) } == 0 {
        return 1;
    }

    let device_name_end = info
        .szDevice
        .iter()
        .position(|ch| *ch == 0)
        .unwrap_or(info.szDevice.len());
    let device_name = String::from_utf16_lossy(&info.szDevice[..device_name_end]);
    let width = info.monitorInfo.rcMonitor.right - info.monitorInfo.rcMonitor.left;
    let height = info.monitorInfo.rcMonitor.bottom - info.monitorInfo.rcMonitor.top;
    let x = info.monitorInfo.rcMonitor.left;
    let y = info.monitorInfo.rcMonitor.top;
    let primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;
    let label = if primary {
        "Primary display"
    } else {
        "Display"
    };

    displays.push(DeviceInfo {
        id: device_name.clone(),
        name: format!("{label} {device_name} ({width}x{height} at {x},{y})"),
        kind: DeviceKind::Display,
        raw_path: Some(device_name),
        display_bounds: Some(DisplayBounds {
            x,
            y,
            width,
            height,
            primary,
        }),
    });

    1
}

/// Enumerate waveform-audio output devices using the legacy `waveOut` API.
///
/// On modern Windows this surfaces the active audio render endpoints (the same
/// devices shown in the volume mixer). The device index is not guaranteed to be
/// stable across reboots or hotplug events, so the ID combines the index with
/// the product name. Real per-seat audio routing will later need the WASAPI
/// MMDevice API; this enumeration is enough to make audio assignable in the GUI.
fn scan_audio_devices() -> Vec<DeviceInfo> {
    let count = unsafe { waveOutGetNumDevs() };
    let mut devices = Vec::with_capacity(count as usize);

    for index in 0..count {
        let mut caps: WAVEOUTCAPSW = unsafe { std::mem::zeroed() };
        let result = unsafe {
            waveOutGetDevCapsW(
                index as usize,
                &mut caps,
                size_of::<WAVEOUTCAPSW>() as u32,
            )
        };
        if result != 0 {
            continue;
        }

        // WAVEOUTCAPSW is repr(packed), so the szPname field cannot be referenced
        // directly. Copy it into an aligned local first.
        let pname: [u16; 32] = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(caps.szPname)) };
        let name_end = pname.iter().position(|ch| *ch == 0).unwrap_or(pname.len());
        let name = String::from_utf16_lossy(&pname[..name_end]);
        let trimmed = name.trim();
        let friendly = if trimmed.is_empty() {
            format!("Audio {index}")
        } else {
            trimmed.to_string()
        };
        let id = format!("audio-{index}-{friendly}");

        devices.push(DeviceInfo {
            id,
            name: friendly,
            kind: DeviceKind::Audio,
            raw_path: Some(format!("waveOut:{index}")),
            display_bounds: None,
        });
    }

    devices
}

