use serde::{Deserialize, Serialize};

use crate::{
    InputFilterBackendApplyPlan, InputFilterBackendOperationKind, hidhide_device_instance_path,
};

pub const HIDHIDE_CONTROL_DEVICE: &str = r"\\.\HidHide";
const HIDHIDE_DEVICE_TYPE: u32 = 32769;
const METHOD_BUFFERED: u32 = 0;
const FILE_READ_DATA_ACCESS: u32 = 0x0001;
const HIDHIDE_ADD_SESSION_BLACKLIST_FUNCTION: u32 = 2056;
const HIDHIDE_CLEAR_SESSION_BLACKLIST_FUNCTION: u32 = 2057;

pub const HIDHIDE_ADD_SESSION_BLACKLIST_IOCTL: u32 = ctl_code(
    HIDHIDE_DEVICE_TYPE,
    HIDHIDE_ADD_SESSION_BLACKLIST_FUNCTION,
    METHOD_BUFFERED,
    FILE_READ_DATA_ACCESS,
);
pub const HIDHIDE_CLEAR_SESSION_BLACKLIST_IOCTL: u32 = ctl_code(
    HIDHIDE_DEVICE_TYPE,
    HIDHIDE_CLEAR_SESSION_BLACKLIST_FUNCTION,
    METHOD_BUFFERED,
    FILE_READ_DATA_ACCESS,
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HidHideSessionApplyRequest {
    pub device_instance_paths: Vec<String>,
    pub clear_existing_session_entries_first: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HidHideSessionApplyResult {
    pub control_device: String,
    pub requested_device_count: usize,
    pub applied_device_count: usize,
    pub cleared_existing_session_entries_first: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HidHideControlDeviceProbe {
    pub control_device: String,
    pub openable: bool,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HidHideApplyError {
    pub message: String,
}

impl std::fmt::Display for HidHideApplyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for HidHideApplyError {}

pub fn build_hidhide_session_apply_request(
    plan: &InputFilterBackendApplyPlan,
) -> Result<HidHideSessionApplyRequest, HidHideApplyError> {
    if !plan.can_apply {
        return Err(HidHideApplyError {
            message: format!(
                "HidHide apply plan is not applicable: {}",
                plan.blockers.join("; ")
            ),
        });
    }

    let mut device_instance_paths = Vec::new();
    for operation in &plan.operations {
        if operation.kind == InputFilterBackendOperationKind::AddSessionBlacklist {
            let Some(instance_path) = hidhide_device_instance_path(&operation.target) else {
                return Err(HidHideApplyError {
                    message: format!(
                        "HidHide operation target is not a device instance path: {}",
                        operation.target
                    ),
                });
            };
            if !device_instance_paths.contains(&instance_path) {
                device_instance_paths.push(instance_path);
            }
        }
    }

    if device_instance_paths.is_empty() {
        return Err(HidHideApplyError {
            message: "HidHide apply plan has no session blacklist devices.".to_string(),
        });
    }

    Ok(HidHideSessionApplyRequest {
        device_instance_paths,
        clear_existing_session_entries_first: false,
    })
}

pub const fn ctl_code(device_type: u32, function: u32, method: u32, access: u32) -> u32 {
    (device_type << 16) | (access << 14) | (function << 2) | method
}

pub fn encode_multi_sz_utf16(values: &[String]) -> Vec<u16> {
    let mut buffer = Vec::new();
    for value in values {
        buffer.extend(value.encode_utf16());
        buffer.push(0);
    }
    buffer.push(0);
    buffer
}

pub fn apply_hidhide_session_blacklist(
    request: &HidHideSessionApplyRequest,
) -> Result<HidHideSessionApplyResult, HidHideApplyError> {
    platform::apply_hidhide_session_blacklist(request)
}

pub fn probe_hidhide_control_device() -> HidHideControlDeviceProbe {
    platform::probe_hidhide_control_device()
}

#[cfg(windows)]
mod platform {
    use std::{ffi::c_void, io, ptr};

    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        },
        System::IO::DeviceIoControl,
    };

    use super::{
        HIDHIDE_ADD_SESSION_BLACKLIST_IOCTL, HIDHIDE_CLEAR_SESSION_BLACKLIST_IOCTL,
        HIDHIDE_CONTROL_DEVICE, HidHideApplyError, HidHideSessionApplyRequest,
        HidHideSessionApplyResult, encode_multi_sz_utf16,
    };

    const GENERIC_READ_ACCESS: u32 = 0x8000_0000;
    const GENERIC_WRITE_ACCESS: u32 = 0x4000_0000;

    pub fn probe_hidhide_control_device() -> super::HidHideControlDeviceProbe {
        match open_hidhide_control_device(0) {
            Ok(handle) => {
                let _guard = HandleGuard(handle);
                super::HidHideControlDeviceProbe {
                    control_device: HIDHIDE_CONTROL_DEVICE.to_string(),
                    openable: true,
                    error: None,
                }
            }
            Err(error) => super::HidHideControlDeviceProbe {
                control_device: HIDHIDE_CONTROL_DEVICE.to_string(),
                openable: false,
                error: Some(error.message),
            },
        }
    }

    pub fn apply_hidhide_session_blacklist(
        request: &HidHideSessionApplyRequest,
    ) -> Result<HidHideSessionApplyResult, HidHideApplyError> {
        let handle = open_hidhide_control_device(GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS)?;
        let _guard = HandleGuard(handle);

        if request.clear_existing_session_entries_first {
            send_multi_sz_ioctl(handle, HIDHIDE_CLEAR_SESSION_BLACKLIST_IOCTL, &[])?;
        }
        send_multi_sz_ioctl(
            handle,
            HIDHIDE_ADD_SESSION_BLACKLIST_IOCTL,
            &request.device_instance_paths,
        )?;

        Ok(HidHideSessionApplyResult {
            control_device: HIDHIDE_CONTROL_DEVICE.to_string(),
            requested_device_count: request.device_instance_paths.len(),
            applied_device_count: request.device_instance_paths.len(),
            cleared_existing_session_entries_first: request.clear_existing_session_entries_first,
        })
    }

    fn open_hidhide_control_device(desired_access: u32) -> Result<HANDLE, HidHideApplyError> {
        let mut path: Vec<u16> = HIDHIDE_CONTROL_DEVICE.encode_utf16().collect();
        path.push(0);

        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                desired_access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(last_error("CreateFileW \\\\.\\HidHide failed"));
        }
        Ok(handle)
    }

    fn send_multi_sz_ioctl(
        handle: HANDLE,
        ioctl: u32,
        values: &[String],
    ) -> Result<(), HidHideApplyError> {
        let mut data = encode_multi_sz_utf16(values);
        let mut bytes_returned = 0u32;
        let input_bytes = byte_len(&data)?;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                ioctl,
                data.as_mut_ptr().cast::<c_void>(),
                input_bytes,
                ptr::null_mut(),
                0,
                &mut bytes_returned,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(last_error(
                "DeviceIoControl HidHide session blacklist failed",
            ));
        }
        Ok(())
    }

    fn byte_len(data: &[u16]) -> Result<u32, HidHideApplyError> {
        data.len()
            .checked_mul(std::mem::size_of::<u16>())
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(|| HidHideApplyError {
                message: "HidHide MULTI_SZ payload is too large.".to_string(),
            })
    }

    fn last_error(context: &str) -> HidHideApplyError {
        HidHideApplyError {
            message: format!("{context}: {}", io::Error::last_os_error()),
        }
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
    use super::{
        HIDHIDE_CONTROL_DEVICE, HidHideApplyError, HidHideControlDeviceProbe,
        HidHideSessionApplyRequest, HidHideSessionApplyResult,
    };

    pub fn probe_hidhide_control_device() -> HidHideControlDeviceProbe {
        HidHideControlDeviceProbe {
            control_device: HIDHIDE_CONTROL_DEVICE.to_string(),
            openable: false,
            error: Some("HidHide control device probing requires Windows.".to_string()),
        }
    }

    pub fn apply_hidhide_session_blacklist(
        _request: &HidHideSessionApplyRequest,
    ) -> Result<HidHideSessionApplyResult, HidHideApplyError> {
        Err(HidHideApplyError {
            message: "HidHide session blacklist application requires Windows.".to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HIDHIDE_ADD_SESSION_BLACKLIST_IOCTL, HIDHIDE_CLEAR_SESSION_BLACKLIST_IOCTL,
        build_hidhide_session_apply_request, ctl_code, encode_multi_sz_utf16,
    };
    use crate::{
        InputFilterBackendApplyPlan, InputFilterBackendOperation, InputFilterBackendOperationKind,
    };

    #[test]
    fn hidhide_ioctl_codes_match_developer_guide_formula() {
        assert_eq!(
            HIDHIDE_ADD_SESSION_BLACKLIST_IOCTL,
            ctl_code(32769, 2056, 0, 0x0001)
        );
        assert_eq!(
            HIDHIDE_CLEAR_SESSION_BLACKLIST_IOCTL,
            ctl_code(32769, 2057, 0, 0x0001)
        );
        assert_ne!(
            HIDHIDE_ADD_SESSION_BLACKLIST_IOCTL,
            HIDHIDE_CLEAR_SESSION_BLACKLIST_IOCTL
        );
    }

    #[test]
    fn multi_sz_encoder_writes_double_nul_terminated_utf16() {
        let encoded =
            encode_multi_sz_utf16(&[r"HID\VID_1111\1".to_string(), r"HID\VID_2222\2".to_string()]);
        assert_eq!(encoded.last(), Some(&0));
        assert_eq!(
            encoded
                .iter()
                .rev()
                .take(2)
                .filter(|item| **item == 0)
                .count(),
            2
        );

        let decoded = String::from_utf16_lossy(&encoded);
        assert!(decoded.contains(r"HID\VID_1111\1"));
        assert!(decoded.contains(r"HID\VID_2222\2"));
    }

    #[test]
    fn apply_request_extracts_unique_session_blacklist_targets() {
        let plan = InputFilterBackendApplyPlan {
            backend: "hidhide".to_string(),
            mode: crate::InputFilterBackendApplyMode::DryRun,
            owner_process: "maperlur-service.exe".to_string(),
            control_device: Some(r"\\.\HidHide".to_string()),
            operations: vec![
                InputFilterBackendOperation {
                    kind: InputFilterBackendOperationKind::AddSessionBlacklist,
                    target: r"HID\VID_1111\1".to_string(),
                    source_device_id: None,
                    detail: String::new(),
                },
                InputFilterBackendOperation {
                    kind: InputFilterBackendOperationKind::AddSessionBlacklist,
                    target: r"HID\VID_1111\1".to_string(),
                    source_device_id: None,
                    detail: String::new(),
                },
            ],
            translated_device_count: 1,
            skipped_device_ids: Vec::new(),
            can_apply: true,
            blockers: Vec::new(),
            warnings: Vec::new(),
            next_steps: Vec::new(),
        };

        let request = build_hidhide_session_apply_request(&plan).expect("request");

        assert_eq!(
            request.device_instance_paths,
            vec![r"HID\VID_1111\1".to_string()]
        );
    }
}
