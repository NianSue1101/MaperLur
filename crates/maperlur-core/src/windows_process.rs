use std::{ffi::c_void, mem::size_of, ptr};

use anyhow::bail;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, STILL_ACTIVE},
    System::Threading::{
        CREATE_UNICODE_ENVIRONMENT, CreateProcessW, GetExitCodeProcess, INFINITE,
        PROCESS_INFORMATION, STARTF_USEPOSITION, STARTF_USESIZE, STARTUPINFOW, TerminateProcess,
        WaitForSingleObject,
    },
};

use crate::{SeatProcess, SeatProcessLaunchRequest, seat_process::PlatformSeatProcess};

pub(crate) struct WindowsSeatProcess {
    handle: HANDLE,
}

impl WindowsSeatProcess {
    pub(crate) fn try_exit_code(&mut self) -> anyhow::Result<Option<u32>> {
        let mut exit_code = 0u32;
        let ok = unsafe { GetExitCodeProcess(self.handle, &mut exit_code) };
        if ok == 0 {
            bail!("GetExitCodeProcess failed");
        }

        if exit_code == STILL_ACTIVE as u32 {
            Ok(None)
        } else {
            Ok(Some(exit_code))
        }
    }

    pub(crate) fn terminate_and_wait(&mut self) -> anyhow::Result<Option<u32>> {
        if self.try_exit_code()?.is_none() {
            let ok = unsafe { TerminateProcess(self.handle, 1) };
            if ok == 0 {
                bail!("TerminateProcess failed");
            }
            unsafe {
                WaitForSingleObject(self.handle, INFINITE);
            }
        }

        self.try_exit_code()
    }

    pub(crate) fn wait_exit_code(&mut self) -> anyhow::Result<Option<u32>> {
        unsafe {
            WaitForSingleObject(self.handle, INFINITE);
        }
        self.try_exit_code()
    }
}

impl Drop for WindowsSeatProcess {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

pub(crate) fn launch_seat_process(
    request: &SeatProcessLaunchRequest,
) -> anyhow::Result<SeatProcess> {
    let mut command_line = wide_null(&request.command_line);
    let mut startup_info = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };

    if let Some(bounds) = request.display_bounds {
        startup_info.dwFlags = STARTF_USEPOSITION | STARTF_USESIZE;
        startup_info.dwX = bounds.x as u32;
        startup_info.dwY = bounds.y as u32;
        startup_info.dwXSize = bounds.width.max(1) as u32;
        startup_info.dwYSize = bounds.height.max(1) as u32;
    }

    let environment = seat_environment_block(request);
    let mut process_info = PROCESS_INFORMATION::default();
    let ok = unsafe {
        CreateProcessW(
            ptr::null(),
            command_line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr().cast::<c_void>(),
            ptr::null(),
            &startup_info,
            &mut process_info,
        )
    };
    if ok == 0 {
        bail!("CreateProcessW failed for '{}'", request.command_line);
    }

    unsafe {
        CloseHandle(process_info.hThread);
    }

    Ok(SeatProcess::new(
        process_info.dwProcessId,
        PlatformSeatProcess {
            handle: process_info.hProcess,
        },
    ))
}

fn seat_environment_block(request: &SeatProcessLaunchRequest) -> Vec<u16> {
    let mut variables: Vec<(String, String)> = std::env::vars().collect();
    set_env_var(&mut variables, "MAPERLUR_SEAT_ID", &request.seat_id);
    set_env_var(&mut variables, "MAPERLUR_SEAT_NAME", &request.seat_name);

    if let Some(bounds) = request.display_bounds {
        set_env_var(&mut variables, "MAPERLUR_DISPLAY_X", &bounds.x.to_string());
        set_env_var(&mut variables, "MAPERLUR_DISPLAY_Y", &bounds.y.to_string());
        set_env_var(
            &mut variables,
            "MAPERLUR_DISPLAY_WIDTH",
            &bounds.width.to_string(),
        );
        set_env_var(
            &mut variables,
            "MAPERLUR_DISPLAY_HEIGHT",
            &bounds.height.to_string(),
        );
        set_env_var(
            &mut variables,
            "MAPERLUR_DISPLAY_PRIMARY",
            if bounds.primary { "1" } else { "0" },
        );
    }

    variables.sort_by(|left, right| left.0.to_uppercase().cmp(&right.0.to_uppercase()));
    let mut block = Vec::new();
    for (key, value) in variables {
        block.extend(format!("{key}={value}").encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

fn set_env_var(variables: &mut Vec<(String, String)>, key: &str, value: &str) {
    if let Some((_existing_key, existing_value)) = variables
        .iter_mut()
        .find(|(existing_key, _value)| existing_key.eq_ignore_ascii_case(key))
    {
        *existing_value = value.to_string();
    } else {
        variables.push((key.to_string(), value.to_string()));
    }
}

fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use crate::{DisplayBounds, SeatProcessLaunchRequest};

    use super::seat_environment_block;

    #[test]
    fn environment_block_contains_seat_and_display_values() {
        let block = seat_environment_block(&SeatProcessLaunchRequest {
            command_line: "notepad.exe".to_string(),
            seat_id: "seat-2".to_string(),
            seat_name: "Player 2".to_string(),
            display_bounds: Some(DisplayBounds {
                x: -1920,
                y: 0,
                width: 1920,
                height: 1080,
                primary: false,
            }),
        });
        let text = String::from_utf16_lossy(&block);

        assert!(text.contains("MAPERLUR_SEAT_ID=seat-2"));
        assert!(text.contains("MAPERLUR_SEAT_NAME=Player 2"));
        assert!(text.contains("MAPERLUR_DISPLAY_X=-1920"));
        assert!(text.contains("MAPERLUR_DISPLAY_WIDTH=1920"));
    }
}
