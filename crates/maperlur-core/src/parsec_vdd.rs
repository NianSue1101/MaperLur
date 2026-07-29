// Parsec VDD user-mode protocol constants and keepalive behavior are adapted from
// https://github.com/nomi-san/parsec-vdd/blob/main/core/parsec-vdd.h
// Copyright (c) 2023 Nguyen Duy. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions are met:
// 1. Redistributions of source code must retain the above copyright notice,
//    this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright notice,
//    this list of conditions and the following disclaimer in the documentation
//    and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
// AND ANY EXPRESS OR IMPLIED WARRANTIES ARE DISCLAIMED. IN NO EVENT SHALL THE
// COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DAMAGES ARISING FROM USE OF
// THIS SOFTWARE.

use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const PARSEC_VDD_ADAPTER_NAME: &str = "Parsec Virtual Display Adapter";
pub const PARSEC_VDD_HARDWARE_ID: &str = r"Root\Parsec\VDA";
pub const PARSEC_VDD_KEEPALIVE_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParsecVddProbe {
    pub adapter_name: String,
    pub hardware_id: String,
    pub control_handle_opened: bool,
    pub driver_minor_version: Option<u32>,
    pub issue: Option<String>,
}

pub fn probe_parsec_vdd() -> ParsecVddProbe {
    match ParsecVddController::open() {
        Ok(controller) => match controller.version() {
            Ok(version) => ParsecVddProbe {
                adapter_name: PARSEC_VDD_ADAPTER_NAME.to_string(),
                hardware_id: PARSEC_VDD_HARDWARE_ID.to_string(),
                control_handle_opened: true,
                driver_minor_version: Some(version),
                issue: None,
            },
            Err(error) => ParsecVddProbe {
                adapter_name: PARSEC_VDD_ADAPTER_NAME.to_string(),
                hardware_id: PARSEC_VDD_HARDWARE_ID.to_string(),
                control_handle_opened: true,
                driver_minor_version: None,
                issue: Some(error.to_string()),
            },
        },
        Err(error) => ParsecVddProbe {
            adapter_name: PARSEC_VDD_ADAPTER_NAME.to_string(),
            hardware_id: PARSEC_VDD_HARDWARE_ID.to_string(),
            control_handle_opened: false,
            driver_minor_version: None,
            issue: Some(error.to_string()),
        },
    }
}

#[cfg(windows)]
mod platform {
    use std::{
        ffi::c_void,
        io,
        mem::{size_of, zeroed},
        ptr::{null, null_mut},
    };

    use windows_sys::{
        Win32::{
            Devices::DeviceAndDriverInstallation::{
                DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
                SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
                SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
                SetupDiGetDeviceInterfaceDetailW,
            },
            Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE},
            Storage::FileSystem::{
                CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_NO_BUFFERING, FILE_FLAG_OVERLAPPED,
                FILE_FLAG_WRITE_THROUGH, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
            },
            System::{
                IO::{DeviceIoControl, GetOverlappedResultEx, OVERLAPPED},
                Threading::CreateEventW,
            },
        },
        core::GUID,
    };

    const ADAPTER_GUID: GUID = GUID::from_u128(0x00b41627_04c4_429e_a26e_0265cf50c8fa);
    const IOCTL_ADD: u32 = 0x0022_e004;
    const IOCTL_REMOVE: u32 = 0x0022_a008;
    const IOCTL_UPDATE: u32 = 0x0022_a00c;
    const IOCTL_VERSION: u32 = 0x0022_e010;

    #[derive(Debug)]
    pub struct ParsecVddController {
        handle: HANDLE,
        display_indexes: Vec<u32>,
    }

    impl ParsecVddController {
        pub fn open() -> io::Result<Self> {
            let handle = open_device_handle()?;
            Ok(Self {
                handle,
                display_indexes: Vec::new(),
            })
        }

        pub fn version(&self) -> io::Result<u32> {
            self.io_control(IOCTL_VERSION, None)
        }

        pub fn add_display(&mut self) -> io::Result<u32> {
            let index = self.io_control(IOCTL_ADD, None)?;
            self.update()?;
            self.display_indexes.push(index);
            Ok(index)
        }

        pub fn update(&self) -> io::Result<()> {
            self.io_control(IOCTL_UPDATE, None).map(|_| ())
        }

        pub fn remove_display(&mut self, index: u32) -> io::Result<()> {
            let wire_index = (index as u16).swap_bytes().to_ne_bytes();
            self.io_control(IOCTL_REMOVE, Some(&wire_index))?;
            self.update()?;
            self.display_indexes.retain(|candidate| *candidate != index);
            Ok(())
        }

        fn io_control(&self, code: u32, data: Option<&[u8]>) -> io::Result<u32> {
            let mut input = [0_u8; 32];
            if let Some(data) = data {
                let len = data.len().min(input.len());
                input[..len].copy_from_slice(&data[..len]);
            }

            let event = unsafe { CreateEventW(null(), 1, 0, null()) };
            if event.is_null() {
                return Err(io::Error::last_os_error());
            }

            let mut overlapped: OVERLAPPED = unsafe { zeroed() };
            overlapped.hEvent = event;
            let mut output = 0_u32;
            unsafe {
                DeviceIoControl(
                    self.handle,
                    code,
                    input.as_ptr().cast::<c_void>(),
                    input.len() as u32,
                    (&mut output as *mut u32).cast::<c_void>(),
                    size_of::<u32>() as u32,
                    null_mut(),
                    &mut overlapped,
                );
            }

            let mut transferred = 0_u32;
            let ok = unsafe {
                GetOverlappedResultEx(self.handle, &overlapped, &mut transferred, 5_000, 0)
            };
            let result = if ok == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(output)
            };
            unsafe {
                CloseHandle(event);
            }
            result
        }
    }

    impl Drop for ParsecVddController {
        fn drop(&mut self) {
            for index in std::mem::take(&mut self.display_indexes).into_iter().rev() {
                let wire_index = (index as u16).swap_bytes().to_ne_bytes();
                let _ = self.io_control(IOCTL_REMOVE, Some(&wire_index));
                let _ = self.update();
            }
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }

    fn open_device_handle() -> io::Result<HANDLE> {
        let devices = unsafe {
            SetupDiGetClassDevsW(
                &ADAPTER_GUID,
                null(),
                null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
        };
        if devices == -1_isize {
            return Err(io::Error::last_os_error());
        }

        let result = (|| {
            let mut interface = SP_DEVICE_INTERFACE_DATA {
                cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            if unsafe {
                SetupDiEnumDeviceInterfaces(devices, null(), &ADAPTER_GUID, 0, &mut interface)
            } == 0
            {
                return Err(io::Error::last_os_error());
            }

            let mut required_size = 0_u32;
            unsafe {
                SetupDiGetDeviceInterfaceDetailW(
                    devices,
                    &interface,
                    null_mut(),
                    0,
                    &mut required_size,
                    null_mut(),
                );
            }
            if required_size < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 {
                return Err(io::Error::last_os_error());
            }

            let word_count = (required_size as usize).div_ceil(size_of::<usize>());
            let mut storage = vec![0_usize; word_count];
            let detail = storage
                .as_mut_ptr()
                .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            unsafe {
                (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            }
            if unsafe {
                SetupDiGetDeviceInterfaceDetailW(
                    devices,
                    &interface,
                    detail,
                    required_size,
                    &mut required_size,
                    null_mut(),
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }

            let handle = unsafe {
                CreateFileW(
                    (*detail).DevicePath.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL
                        | FILE_FLAG_NO_BUFFERING
                        | FILE_FLAG_OVERLAPPED
                        | FILE_FLAG_WRITE_THROUGH,
                    null_mut(),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                Err(io::Error::last_os_error())
            } else {
                Ok(handle)
            }
        })();

        unsafe {
            SetupDiDestroyDeviceInfoList(devices);
        }
        result
    }
}

#[cfg(not(windows))]
mod platform {
    use std::io;

    #[derive(Debug)]
    pub struct ParsecVddController;

    impl ParsecVddController {
        pub fn open() -> io::Result<Self> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Parsec VDD control is available only on Windows",
            ))
        }

        pub fn version(&self) -> io::Result<u32> {
            unreachable!()
        }

        pub fn add_display(&mut self) -> io::Result<u32> {
            unreachable!()
        }

        pub fn update(&self) -> io::Result<()> {
            unreachable!()
        }

        pub fn remove_display(&mut self, _index: u32) -> io::Result<()> {
            unreachable!()
        }
    }
}

pub use platform::ParsecVddController;

#[cfg(test)]
mod tests {
    use super::{PARSEC_VDD_HARDWARE_ID, PARSEC_VDD_KEEPALIVE_INTERVAL};

    #[test]
    fn parsec_vdd_constants_preserve_driver_contract() {
        assert_eq!(PARSEC_VDD_HARDWARE_ID, r"Root\Parsec\VDA");
        assert!(PARSEC_VDD_KEEPALIVE_INTERVAL < std::time::Duration::from_millis(100));
    }
}
