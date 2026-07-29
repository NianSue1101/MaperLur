#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionProcessLaunchRequest {
    pub session_id: u32,
    pub command_line: String,
    pub desktop: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionProcessLaunchResult {
    pub process_id: u32,
    pub thread_id: u32,
    pub verified_session_id: u32,
    pub running_after_launch: bool,
}

pub fn launch_session_process(
    request: &SessionProcessLaunchRequest,
) -> anyhow::Result<SessionProcessLaunchResult> {
    validate_session_process_launch_request(request)?;

    #[cfg(windows)]
    {
        windows_session_process::launch_session_process(request)
    }

    #[cfg(not(windows))]
    {
        let _ = request;
        anyhow::bail!("session process launch is only available on Windows")
    }
}

pub fn validate_session_process_launch_request(
    request: &SessionProcessLaunchRequest,
) -> anyhow::Result<()> {
    if request.command_line.trim().is_empty() {
        anyhow::bail!("session launch command is empty");
    }
    if request.command_line.contains('\0') {
        anyhow::bail!("session launch command contains an embedded NUL character");
    }

    validate_session_desktop_target(&request.desktop)?;
    Ok(())
}

pub fn validate_session_desktop_target(desktop: &str) -> anyhow::Result<()> {
    let desktop = desktop.trim();
    if desktop.is_empty() {
        anyhow::bail!("session launch desktop is empty");
    }
    if desktop.contains('\0') {
        anyhow::bail!("session launch desktop contains an embedded NUL character");
    }
    let Some((window_station, desktop_name)) = desktop.split_once('\\') else {
        anyhow::bail!("session launch desktop must use the explicit WINDOW_STATION\\DESKTOP form");
    };
    if window_station.is_empty() || desktop_name.is_empty() || desktop_name.contains('\\') {
        anyhow::bail!(
            "session launch desktop must contain one non-empty window station and desktop name"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        SessionProcessLaunchRequest, validate_session_desktop_target,
        validate_session_process_launch_request,
    };

    fn request(command_line: &str, desktop: &str) -> SessionProcessLaunchRequest {
        SessionProcessLaunchRequest {
            session_id: 2,
            command_line: command_line.to_string(),
            desktop: desktop.to_string(),
        }
    }

    #[test]
    fn session_launch_request_accepts_explicit_desktop() {
        validate_session_process_launch_request(&request(
            "maperlur-seat-host.exe --seat seat-1",
            "winsta0\\default",
        ))
        .expect("valid launch request");
    }

    #[test]
    fn session_launch_request_rejects_empty_or_implicit_desktop() {
        let empty = validate_session_process_launch_request(&request("host.exe", ""))
            .expect_err("empty desktop");
        assert!(empty.to_string().contains("desktop is empty"));

        let implicit = validate_session_process_launch_request(&request("host.exe", "default"))
            .expect_err("implicit desktop");
        assert!(implicit.to_string().contains("WINDOW_STATION\\DESKTOP"));
    }

    #[test]
    fn desktop_target_validator_is_reusable_before_process_launch() {
        validate_session_desktop_target("winsta0\\default").expect("explicit desktop");
        assert!(validate_session_desktop_target("default").is_err());
    }

    #[test]
    fn session_launch_request_rejects_embedded_nul() {
        let command = validate_session_process_launch_request(&request(
            "host.exe\0 --unexpected",
            "winsta0\\default",
        ))
        .expect_err("command NUL");
        assert!(command.to_string().contains("embedded NUL"));

        let desktop = validate_session_process_launch_request(&request(
            "host.exe",
            "winsta0\\default\0hidden",
        ))
        .expect_err("desktop NUL");
        assert!(desktop.to_string().contains("embedded NUL"));
    }
}

#[cfg(windows)]
mod windows_session_process {
    use std::{ffi::c_void, mem::size_of, ptr};

    use anyhow::bail;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, STILL_ACTIVE},
        Security::{DuplicateTokenEx, SecurityImpersonation, TOKEN_ALL_ACCESS, TokenPrimary},
        System::{
            Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
            RemoteDesktop::{ProcessIdToSessionId, WTSQueryUserToken},
            Threading::{
                CREATE_NEW_CONSOLE, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW,
                GetExitCodeProcess, PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
            },
        },
        UI::WindowsAndMessaging::SW_SHOW,
    };

    use super::{SessionProcessLaunchRequest, SessionProcessLaunchResult};

    pub fn launch_session_process(
        request: &SessionProcessLaunchRequest,
    ) -> anyhow::Result<SessionProcessLaunchResult> {
        let mut impersonation_token = ptr::null_mut();
        let ok = unsafe { WTSQueryUserToken(request.session_id, &mut impersonation_token) };
        if ok == 0 {
            let error = std::io::Error::last_os_error();
            bail!(
                "WTSQueryUserToken failed for session {}: {}. This usually requires LocalSystem service privileges.",
                request.session_id,
                error
            );
        }
        let _impersonation_guard = HandleGuard::new(impersonation_token);

        let mut primary_token = ptr::null_mut();
        let ok = unsafe {
            DuplicateTokenEx(
                impersonation_token,
                TOKEN_ALL_ACCESS,
                ptr::null(),
                SecurityImpersonation,
                TokenPrimary,
                &mut primary_token,
            )
        };
        if ok == 0 {
            bail!(
                "DuplicateTokenEx failed for session {}: {}",
                request.session_id,
                std::io::Error::last_os_error()
            );
        }
        let _primary_guard = HandleGuard::new(primary_token);

        let mut environment: *mut c_void = ptr::null_mut();
        let environment_ok = unsafe { CreateEnvironmentBlock(&mut environment, primary_token, 0) };
        if environment_ok == 0 || environment.is_null() {
            bail!(
                "CreateEnvironmentBlock failed for session {}: {}. Refusing to launch the user process with the LocalSystem environment.",
                request.session_id,
                std::io::Error::last_os_error()
            );
        }
        let environment_guard = EnvironmentGuard::new(environment);

        let mut command_line = wide_null(&request.command_line);
        let mut desktop = wide_null(&request.desktop);
        let startup_info = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: desktop.as_mut_ptr(),
            dwFlags: STARTF_USESHOWWINDOW,
            wShowWindow: SW_SHOW as u16,
            ..Default::default()
        };
        let mut process_info = PROCESS_INFORMATION::default();
        let creation_flags = CREATE_UNICODE_ENVIRONMENT | CREATE_NEW_CONSOLE;

        let ok = unsafe {
            CreateProcessAsUserW(
                primary_token,
                ptr::null(),
                command_line.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                creation_flags,
                environment_guard.as_ptr(),
                ptr::null(),
                &startup_info,
                &mut process_info,
            )
        };
        if ok == 0 {
            let error = std::io::Error::last_os_error();
            bail!(
                "CreateProcessAsUserW failed for session {} command '{}': {}",
                request.session_id,
                request.command_line,
                error
            );
        }

        let _process_guard = HandleGuard::new(process_info.hProcess);
        let _thread_guard = HandleGuard::new(process_info.hThread);

        let mut verified_session_id = 0u32;
        let session_ok =
            unsafe { ProcessIdToSessionId(process_info.dwProcessId, &mut verified_session_id) };
        if session_ok == 0 {
            bail!(
                "ProcessIdToSessionId failed for launched pid {}: {}",
                process_info.dwProcessId,
                std::io::Error::last_os_error()
            );
        }
        if verified_session_id != request.session_id {
            bail!(
                "launched pid {} entered session {}, expected session {}",
                process_info.dwProcessId,
                verified_session_id,
                request.session_id
            );
        }

        let mut exit_code = 0u32;
        let exit_ok = unsafe { GetExitCodeProcess(process_info.hProcess, &mut exit_code) };
        if exit_ok == 0 {
            bail!(
                "GetExitCodeProcess failed for launched pid {}: {}",
                process_info.dwProcessId,
                std::io::Error::last_os_error()
            );
        }
        if exit_code != STILL_ACTIVE as u32 {
            bail!(
                "launched pid {} exited immediately with code {}",
                process_info.dwProcessId,
                exit_code
            );
        }

        Ok(SessionProcessLaunchResult {
            process_id: process_info.dwProcessId,
            thread_id: process_info.dwThreadId,
            verified_session_id,
            running_after_launch: true,
        })
    }

    struct HandleGuard(HANDLE);

    impl HandleGuard {
        fn new(handle: HANDLE) -> Self {
            Self(handle)
        }
    }

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    struct EnvironmentGuard {
        environment: *mut c_void,
    }

    impl EnvironmentGuard {
        fn new(environment: *mut c_void) -> Self {
            Self { environment }
        }

        fn as_ptr(&self) -> *const c_void {
            self.environment.cast_const()
        }
    }

    impl Drop for EnvironmentGuard {
        fn drop(&mut self) {
            if !self.environment.is_null() {
                unsafe {
                    DestroyEnvironmentBlock(self.environment);
                }
            }
        }
    }

    fn wide_null(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }
}
