use std::{mem::size_of, ptr};

use anyhow::{Context, bail};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    System::{
        StationsAndDesktops::{
            CloseDesktop, CreateDesktopW, DESKTOP_CREATEWINDOW, DESKTOP_READOBJECTS,
            DESKTOP_WRITEOBJECTS,
        },
        Threading::{CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW},
    },
};

use crate::{DesktopLaunchRequest, DesktopLaunchResult};

pub fn launch_on_desktop(request: &DesktopLaunchRequest) -> anyhow::Result<DesktopLaunchResult> {
    let desktop_name = sanitize_desktop_name(&request.desktop_name);
    let desktop_name_wide = wide_null(&desktop_name);

    let desktop = unsafe {
        CreateDesktopW(
            desktop_name_wide.as_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            DESKTOP_CREATEWINDOW | DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS,
            ptr::null(),
        )
    };
    if desktop.is_null() {
        bail!("CreateDesktopW failed for '{desktop_name}'");
    }

    let result = create_process_on_desktop(&desktop_name, &request.command_line)
        .with_context(|| format!("failed to launch process on desktop '{desktop_name}'"));

    unsafe {
        CloseDesktop(desktop);
    }

    result
}

fn create_process_on_desktop(
    desktop_name: &str,
    command_line: &str,
) -> anyhow::Result<DesktopLaunchResult> {
    let mut desktop_name_wide = wide_null(desktop_name);
    let mut command_line_wide = wide_null(command_line);
    let mut startup_info = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: desktop_name_wide.as_mut_ptr(),
        ..Default::default()
    };
    let mut process_info = PROCESS_INFORMATION::default();

    let ok = unsafe {
        CreateProcessW(
            ptr::null(),
            command_line_wide.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            0,
            ptr::null(),
            ptr::null(),
            &mut startup_info,
            &mut process_info,
        )
    };
    if ok == 0 {
        bail!("CreateProcessW failed for '{command_line}'");
    }

    unsafe {
        CloseHandle(process_info.hThread);
        CloseHandle(process_info.hProcess);
    }

    Ok(DesktopLaunchResult {
        desktop_name: desktop_name.to_string(),
        process_id: process_info.dwProcessId,
        thread_id: process_info.dwThreadId,
    })
}

fn sanitize_desktop_name(value: &str) -> String {
    let mut output = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            output.push(ch);
        } else {
            output.push('_');
        }
    }

    if output.is_empty() {
        "maperlur-seat".to_string()
    } else {
        output
    }
}

fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::sanitize_desktop_name;

    #[test]
    fn sanitize_desktop_name_removes_invalid_characters() {
        assert_eq!(sanitize_desktop_name("Seat 1/Main"), "Seat_1_Main");
    }
}
