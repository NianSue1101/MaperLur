use serde::{Deserialize, Serialize};

use crate::{DeviceKind, DeviceSnapshot, ProjectConfig};

pub const INTERCEPTION_MAX_KEYBOARD: usize = 10;
pub const INTERCEPTION_MAX_MOUSE: usize = 10;
pub const INTERCEPTION_MAX_DEVICE: usize = INTERCEPTION_MAX_KEYBOARD + INTERCEPTION_MAX_MOUSE;
pub const INTERCEPTION_SOURCE_URL: &str =
    "https://github.com/oblitum/Interception/blob/master/library/interception.c";

const FILE_DEVICE_UNKNOWN: u32 = 0x22;
const METHOD_BUFFERED: u32 = 0;
const FILE_ANY_ACCESS: u32 = 0;
const GET_HARDWARE_ID_FUNCTION: u32 = 0x880;

pub const INTERCEPTION_GET_HARDWARE_ID_IOCTL: u32 = ctl_code(
    FILE_DEVICE_UNKNOWN,
    GET_HARDWARE_ID_FUNCTION,
    METHOD_BUFFERED,
    FILE_ANY_ACCESS,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterceptionDeviceKind {
    Keyboard,
    Mouse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterceptionDeviceIdentity {
    pub control_index: usize,
    pub device_number: usize,
    pub kind: InterceptionDeviceKind,
    pub control_device: String,
    pub query_succeeded: bool,
    #[serde(default)]
    pub hardware_id: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterceptionInventory {
    pub schema_version: u32,
    pub detected: bool,
    pub detected_control_device_count: usize,
    pub identified_keyboard_count: usize,
    pub identified_mouse_count: usize,
    pub ready_for_mapping: bool,
    pub devices: Vec<InterceptionDeviceIdentity>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub source_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterceptionMappingStatus {
    Unique,
    MissingHardwareId,
    NoRawInputCandidate,
    AmbiguousRawInputCandidates,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterceptionDeviceMapping {
    pub interception_device_number: usize,
    pub kind: InterceptionDeviceKind,
    #[serde(default)]
    pub hardware_id: Option<String>,
    pub status: InterceptionMappingStatus,
    pub raw_input_candidate_ids: Vec<String>,
    #[serde(default)]
    pub matched_raw_input_device_id: Option<String>,
    pub assigned_seat_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterceptionMappingReport {
    pub schema_version: u32,
    pub ready_for_isolation_experiment: bool,
    pub required_assigned_input_device_count: usize,
    pub uniquely_mapped_assigned_input_device_count: usize,
    pub mappings: Vec<InterceptionDeviceMapping>,
    pub unmapped_assigned_input_device_ids: Vec<String>,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn interception_control_device_name(index: usize) -> Option<String> {
    (index < INTERCEPTION_MAX_DEVICE).then(|| format!("interception{index:02}"))
}

pub fn interception_device_kind(device_number: usize) -> Option<InterceptionDeviceKind> {
    match device_number {
        1..=INTERCEPTION_MAX_KEYBOARD => Some(InterceptionDeviceKind::Keyboard),
        11..=INTERCEPTION_MAX_DEVICE => Some(InterceptionDeviceKind::Mouse),
        _ => None,
    }
}

pub fn probe_interception_inventory() -> InterceptionInventory {
    platform::probe_interception_inventory()
}

pub fn build_interception_mapping_report(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
    inventory: &InterceptionInventory,
) -> InterceptionMappingReport {
    let mut mappings = Vec::new();
    for interception in &inventory.devices {
        let candidates = interception
            .hardware_id
            .as_deref()
            .map(|hardware_id| {
                snapshot
                    .input_devices
                    .iter()
                    .filter(|device| {
                        device_kind_matches(device.kind, interception.kind)
                            && hardware_id_matches_raw_path(hardware_id, &device.id)
                    })
                    .map(|device| device.id.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let status = if interception.hardware_id.is_none() {
            InterceptionMappingStatus::MissingHardwareId
        } else if candidates.is_empty() {
            InterceptionMappingStatus::NoRawInputCandidate
        } else if candidates.len() == 1 {
            InterceptionMappingStatus::Unique
        } else {
            InterceptionMappingStatus::AmbiguousRawInputCandidates
        };
        let matched_raw_input_device_id =
            (status == InterceptionMappingStatus::Unique).then(|| candidates[0].clone());
        let assigned_seat_ids = matched_raw_input_device_id
            .as_deref()
            .map(|device_id| {
                config
                    .seats
                    .iter()
                    .filter(|seat| {
                        seat.enabled
                            && seat
                                .input_device_ids
                                .iter()
                                .any(|assigned| assigned == device_id)
                    })
                    .map(|seat| seat.id.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        mappings.push(InterceptionDeviceMapping {
            interception_device_number: interception.device_number,
            kind: interception.kind,
            hardware_id: interception.hardware_id.clone(),
            status,
            raw_input_candidate_ids: candidates,
            matched_raw_input_device_id,
            assigned_seat_ids,
        });
    }

    let required_assigned_input_device_ids = config
        .seats
        .iter()
        .filter(|seat| seat.enabled)
        .flat_map(|seat| seat.input_device_ids.iter())
        .filter(|device_id| {
            snapshot.input_devices.iter().any(|device| {
                device.id.as_str() == device_id.as_str()
                    && matches!(device.kind, DeviceKind::Keyboard | DeviceKind::Mouse)
            })
        })
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let mapped_id_counts = mappings
        .iter()
        .filter_map(|mapping| mapping.matched_raw_input_device_id.clone())
        .fold(
            std::collections::BTreeMap::<String, usize>::new(),
            |mut counts, device_id| {
                *counts.entry(device_id).or_default() += 1;
                counts
            },
        );
    let uniquely_mapped_ids = mapped_id_counts
        .into_iter()
        .filter_map(|(device_id, count)| (count == 1).then_some(device_id))
        .collect::<std::collections::BTreeSet<_>>();
    let unmapped_assigned_input_device_ids = required_assigned_input_device_ids
        .difference(&uniquely_mapped_ids)
        .cloned()
        .collect::<Vec<_>>();
    let required_assigned_input_device_count = required_assigned_input_device_ids.len();
    let uniquely_mapped_assigned_input_device_count = required_assigned_input_device_ids
        .intersection(&uniquely_mapped_ids)
        .count();

    let mut blockers = Vec::new();
    if !inventory.detected {
        blockers.push("Interception control devices are not detected.".to_string());
    }
    if !inventory.ready_for_mapping {
        blockers.push(
            "Fewer than two keyboard and two mouse hardware IDs are available from Interception."
                .to_string(),
        );
    }
    if required_assigned_input_device_count < 4 {
        blockers.push(
            "The enabled seat configuration does not currently contain four detected keyboard/mouse assignments."
                .to_string(),
        );
    }
    if !unmapped_assigned_input_device_ids.is_empty() {
        blockers.push(format!(
            "Assigned Raw Input devices do not have unique Interception matches: {}.",
            unmapped_assigned_input_device_ids.join(", ")
        ));
    }

    InterceptionMappingReport {
        schema_version: 1,
        ready_for_isolation_experiment: blockers.is_empty(),
        required_assigned_input_device_count,
        uniquely_mapped_assigned_input_device_count,
        mappings,
        unmapped_assigned_input_device_ids,
        blockers,
        warnings: vec![
            "A unique hardware-ID candidate is a mapping prerequisite, not proof that suppression or reinjection works.".to_string(),
            "Identical VID/PID devices remain blocked when more than one Raw Input candidate matches; never choose one by enumeration order.".to_string(),
        ],
    }
}

fn device_kind_matches(raw_kind: DeviceKind, interception_kind: InterceptionDeviceKind) -> bool {
    matches!(
        (raw_kind, interception_kind),
        (DeviceKind::Keyboard, InterceptionDeviceKind::Keyboard)
            | (DeviceKind::Mouse, InterceptionDeviceKind::Mouse)
    )
}

fn hardware_id_matches_raw_path(hardware_id: &str, raw_path: &str) -> bool {
    let Some(hardware_key) = normalized_device_key(hardware_id) else {
        return false;
    };
    let Some(raw_key) = normalized_device_key(raw_path) else {
        return false;
    };
    raw_key == hardware_key || raw_key.starts_with(&format!("{hardware_key}\\"))
}

fn normalized_device_key(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let without_prefix = value
        .strip_prefix(r"\\?\")
        .or_else(|| value.strip_prefix(r"\\.\"))
        .unwrap_or(value);
    let without_guid = without_prefix
        .split_once("#{")
        .map(|(head, _)| head)
        .unwrap_or(without_prefix);
    let normalized = without_guid.replace('#', r"\").to_ascii_uppercase();
    Some(
        normalized
            .trim_end_matches('\0')
            .trim_end_matches('\\')
            .to_string(),
    )
}

fn build_inventory(
    devices: Vec<InterceptionDeviceIdentity>,
    errors: Vec<String>,
) -> InterceptionInventory {
    let identified_keyboard_count = devices
        .iter()
        .filter(|device| {
            device.kind == InterceptionDeviceKind::Keyboard && device.hardware_id.is_some()
        })
        .count();
    let identified_mouse_count = devices
        .iter()
        .filter(|device| {
            device.kind == InterceptionDeviceKind::Mouse && device.hardware_id.is_some()
        })
        .count();
    let detected_control_device_count = devices.len();

    InterceptionInventory {
        schema_version: 1,
        detected: detected_control_device_count > 0,
        detected_control_device_count,
        identified_keyboard_count,
        identified_mouse_count,
        ready_for_mapping: identified_keyboard_count >= 2 && identified_mouse_count >= 2,
        devices,
        errors,
        warnings: vec![
            "This command only opens detected Interception control devices briefly and sends GET_HARDWARE_ID; it does not set filters, events, or inject input.".to_string(),
            "Hardware IDs are inventory evidence only. Raw Input-to-Interception identity matching must still be verified before isolation can be enabled.".to_string(),
            "Interception is an old experimental dependency with Windows-version and licensing compatibility risk; do not treat detection as production readiness.".to_string(),
        ],
        source_url: INTERCEPTION_SOURCE_URL.to_string(),
    }
}

fn decode_hardware_id(buffer: &[u8], returned_bytes: usize) -> Result<Option<String>, String> {
    if returned_bytes == 0 {
        return Ok(None);
    }
    if returned_bytes > buffer.len() {
        return Err(format!(
            "driver reported {returned_bytes} bytes for a {}-byte hardware ID buffer",
            buffer.len()
        ));
    }
    if returned_bytes % 2 != 0 {
        return Err(format!(
            "driver returned an odd-length UTF-16 hardware ID ({returned_bytes} bytes)"
        ));
    }

    let utf16 = buffer[..returned_bytes]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|unit| *unit != 0)
        .collect::<Vec<_>>();
    if utf16.is_empty() {
        return Ok(None);
    }
    String::from_utf16(&utf16)
        .map(Some)
        .map_err(|error| format!("driver returned an invalid UTF-16 hardware ID: {error}"))
}

const fn ctl_code(device_type: u32, function: u32, method: u32, access: u32) -> u32 {
    (device_type << 16) | (access << 14) | (function << 2) | method
}

#[cfg(windows)]
mod platform {
    use std::{ffi::c_void, io, ptr};

    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING, QueryDosDeviceW},
        System::IO::DeviceIoControl,
    };

    use super::{
        INTERCEPTION_GET_HARDWARE_ID_IOCTL, INTERCEPTION_MAX_DEVICE, InterceptionDeviceIdentity,
        build_inventory, decode_hardware_id, interception_control_device_name,
        interception_device_kind,
    };

    const GENERIC_READ_ACCESS: u32 = 0x8000_0000;
    const HARDWARE_ID_BUFFER_BYTES: usize = 2_000;

    pub fn probe_interception_inventory() -> super::InterceptionInventory {
        let mut devices = Vec::new();
        let mut errors = Vec::new();

        for control_index in 0..INTERCEPTION_MAX_DEVICE {
            let name = interception_control_device_name(control_index).expect("bounded index");
            if !control_device_exists(&name) {
                continue;
            }

            let device_number = control_index + 1;
            let kind = interception_device_kind(device_number).expect("bounded device number");
            let control_device = format!(r"\\.\{name}");
            let result = query_hardware_id(&control_device);
            let (query_succeeded, hardware_id, error) = match result {
                Ok(hardware_id) => (true, hardware_id, None),
                Err(error) => {
                    errors.push(format!("{control_device}: {error}"));
                    (false, None, Some(error))
                }
            };
            devices.push(InterceptionDeviceIdentity {
                control_index,
                device_number,
                kind,
                control_device,
                query_succeeded,
                hardware_id,
                error,
            });
        }

        build_inventory(devices, errors)
    }

    fn control_device_exists(name: &str) -> bool {
        let wide = name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>();
        let mut target = vec![0u16; 512];
        unsafe { QueryDosDeviceW(wide.as_ptr(), target.as_mut_ptr(), target.len() as u32) != 0 }
    }

    fn query_hardware_id(control_device: &str) -> Result<Option<String>, String> {
        let wide = control_device
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>();
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ_ACCESS,
                0,
                ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(format!(
                "CreateFileW failed: {}",
                io::Error::last_os_error()
            ));
        }
        let _guard = HandleGuard(handle);

        let mut buffer = vec![0u8; HARDWARE_ID_BUFFER_BYTES];
        let mut returned_bytes = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                INTERCEPTION_GET_HARDWARE_ID_IOCTL,
                ptr::null_mut(),
                0,
                buffer.as_mut_ptr().cast::<c_void>(),
                buffer.len() as u32,
                &mut returned_bytes,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(format!(
                "GET_HARDWARE_ID failed: {}",
                io::Error::last_os_error()
            ));
        }
        decode_hardware_id(&buffer, returned_bytes as usize)
    }

    struct HandleGuard(HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn probe_interception_inventory() -> super::InterceptionInventory {
        super::build_inventory(
            Vec::new(),
            vec!["Interception inventory probing requires Windows.".to_string()],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        INTERCEPTION_GET_HARDWARE_ID_IOCTL, InterceptionDeviceIdentity, InterceptionDeviceKind,
        InterceptionMappingStatus, build_interception_mapping_report, build_inventory, ctl_code,
        decode_hardware_id, hardware_id_matches_raw_path, interception_control_device_name,
        interception_device_kind,
    };
    use crate::{DeviceInfo, DeviceKind, DeviceSnapshot, ProjectConfig, SeatConfig};

    #[test]
    fn device_numbers_match_upstream_keyboard_and_mouse_ranges() {
        assert_eq!(
            interception_control_device_name(0).as_deref(),
            Some("interception00")
        );
        assert_eq!(
            interception_control_device_name(19).as_deref(),
            Some("interception19")
        );
        assert_eq!(interception_control_device_name(20), None);
        assert_eq!(
            interception_device_kind(1),
            Some(InterceptionDeviceKind::Keyboard)
        );
        assert_eq!(
            interception_device_kind(10),
            Some(InterceptionDeviceKind::Keyboard)
        );
        assert_eq!(
            interception_device_kind(11),
            Some(InterceptionDeviceKind::Mouse)
        );
        assert_eq!(
            interception_device_kind(20),
            Some(InterceptionDeviceKind::Mouse)
        );
        assert_eq!(interception_device_kind(0), None);
    }

    #[test]
    fn hardware_id_ioctl_matches_upstream_ctl_code() {
        assert_eq!(
            INTERCEPTION_GET_HARDWARE_ID_IOCTL,
            ctl_code(0x22, 0x880, 0, 0)
        );
    }

    #[test]
    fn decodes_utf16_hardware_id_and_ignores_terminator() {
        let mut bytes = "HID\\VID_1234"
            .encode_utf16()
            .chain([0, 0])
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        bytes.extend_from_slice(&[0xAA, 0xBB]);
        let returned = bytes.len() - 2;
        assert_eq!(
            decode_hardware_id(&bytes, returned).unwrap().as_deref(),
            Some("HID\\VID_1234")
        );
        assert_eq!(decode_hardware_id(&bytes, 0).unwrap(), None);
        assert!(decode_hardware_id(&bytes, 3).is_err());
    }

    #[test]
    fn inventory_json_has_stable_mapping_gate() {
        let devices = [
            (1, InterceptionDeviceKind::Keyboard),
            (2, InterceptionDeviceKind::Keyboard),
            (11, InterceptionDeviceKind::Mouse),
            (12, InterceptionDeviceKind::Mouse),
        ]
        .into_iter()
        .map(|(device_number, kind)| InterceptionDeviceIdentity {
            control_index: device_number - 1,
            device_number,
            kind,
            control_device: format!(r"\\.\interception{:02}", device_number - 1),
            query_succeeded: true,
            hardware_id: Some(format!("HID\\DEVICE_{device_number}")),
            error: None,
        })
        .collect();
        let inventory = build_inventory(devices, Vec::new());
        let value = serde_json::to_value(inventory).unwrap();
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["ready_for_mapping"], true);
        assert_eq!(value["identified_keyboard_count"], 2);
        assert_eq!(value["identified_mouse_count"], 2);
    }

    #[test]
    fn raw_input_path_matching_is_case_insensitive_and_instance_aware() {
        assert!(hardware_id_matches_raw_path(
            r"HID\VID_1234&PID_5678",
            r"\\?\hid#vid_1234&pid_5678#instance-1#{guid}"
        ));
        assert!(!hardware_id_matches_raw_path(
            r"HID\VID_1234&PID_5678",
            r"\\?\HID#VID_1234&PID_9999#instance-1#{guid}"
        ));
    }

    #[test]
    fn mapping_gate_requires_unique_one_to_one_matches_for_assigned_devices() {
        let raw_keyboard = r"\\?\HID#VID_1000&PID_0001#keyboard-a#{guid}";
        let raw_mouse = r"\\?\HID#VID_2000&PID_0001#mouse-a#{guid}";
        let snapshot = DeviceSnapshot {
            input_devices: vec![
                DeviceInfo {
                    id: raw_keyboard.to_string(),
                    name: "keyboard".to_string(),
                    kind: DeviceKind::Keyboard,
                    raw_path: Some(raw_keyboard.to_string()),
                    display_bounds: None,
                },
                DeviceInfo {
                    id: raw_mouse.to_string(),
                    name: "mouse".to_string(),
                    kind: DeviceKind::Mouse,
                    raw_path: Some(raw_mouse.to_string()),
                    display_bounds: None,
                },
            ],
            displays: Vec::new(),
            audio_devices: Vec::new(),
        };
        let mut seat = SeatConfig::new(1);
        seat.input_device_ids = vec![raw_keyboard.to_string(), raw_mouse.to_string()];
        let config = ProjectConfig {
            schema_version: 1,
            seats: vec![seat],
        };
        let inventory = build_inventory(
            vec![
                InterceptionDeviceIdentity {
                    control_index: 0,
                    device_number: 1,
                    kind: InterceptionDeviceKind::Keyboard,
                    control_device: r"\\.\interception00".to_string(),
                    query_succeeded: true,
                    hardware_id: Some(r"HID\VID_1000&PID_0001".to_string()),
                    error: None,
                },
                InterceptionDeviceIdentity {
                    control_index: 10,
                    device_number: 11,
                    kind: InterceptionDeviceKind::Mouse,
                    control_device: r"\\.\interception10".to_string(),
                    query_succeeded: true,
                    hardware_id: Some(r"HID\VID_2000&PID_0001".to_string()),
                    error: None,
                },
            ],
            Vec::new(),
        );

        let report = build_interception_mapping_report(&config, &snapshot, &inventory);
        assert_eq!(report.uniquely_mapped_assigned_input_device_count, 2);
        assert_eq!(report.mappings[0].status, InterceptionMappingStatus::Unique);
        assert!(!report.ready_for_isolation_experiment);
        assert!(
            report
                .blockers
                .iter()
                .any(|item| item.contains("four detected"))
        );
    }
}
