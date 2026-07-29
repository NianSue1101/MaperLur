use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowsSessionState {
    Active,
    Connected,
    ConnectQuery,
    Shadow,
    Disconnected,
    Idle,
    Listen,
    Reset,
    Down,
    Init,
    Unknown,
}

impl WindowsSessionState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Connected => "connected",
            Self::ConnectQuery => "connect-query",
            Self::Shadow => "shadow",
            Self::Disconnected => "disconnected",
            Self::Idle => "idle",
            Self::Listen => "listen",
            Self::Reset => "reset",
            Self::Down => "down",
            Self::Init => "init",
            Self::Unknown => "unknown",
        }
    }

    pub fn is_logged_on(self) -> bool {
        matches!(
            self,
            Self::Active | Self::Connected | Self::Disconnected | Self::Idle
        )
    }

    pub fn is_interactive_candidate(self) -> bool {
        matches!(self, Self::Active | Self::Connected)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsSessionInfo {
    pub session_id: u32,
    pub user: Option<String>,
    pub domain: Option<String>,
    pub station_name: Option<String>,
    pub state: WindowsSessionState,
}

impl WindowsSessionInfo {
    pub fn qualified_user(&self) -> Option<String> {
        let user = self.user.as_deref()?.trim();
        if user.is_empty() {
            return None;
        }

        Some(match self.domain.as_deref().map(str::trim) {
            Some(domain) if !domain.is_empty() => format!("{domain}\\{user}"),
            _ => user.to_string(),
        })
    }
}

pub fn enumerate_windows_sessions() -> Vec<WindowsSessionInfo> {
    platform_sessions()
}

#[cfg(windows)]
fn platform_sessions() -> Vec<WindowsSessionInfo> {
    windows_sessions::enumerate_wts_sessions().unwrap_or_default()
}

#[cfg(not(windows))]
fn platform_sessions() -> Vec<WindowsSessionInfo> {
    Vec::new()
}

#[cfg(windows)]
mod windows_sessions {
    use std::{ptr, slice};

    use anyhow::bail;
    use windows_sys::{
        Win32::System::RemoteDesktop::{
            WTS_CURRENT_SERVER_HANDLE, WTS_SESSION_INFOW, WTSActive, WTSConnectQuery, WTSConnected,
            WTSDisconnected, WTSDomainName, WTSDown, WTSEnumerateSessionsW, WTSFreeMemory, WTSIdle,
            WTSInit, WTSListen, WTSQuerySessionInformationW, WTSReset, WTSShadow, WTSUserName,
            WTSWinStationName,
        },
        core::PWSTR,
    };

    use super::{WindowsSessionInfo, WindowsSessionState};

    pub fn enumerate_wts_sessions() -> anyhow::Result<Vec<WindowsSessionInfo>> {
        let mut raw_sessions: *mut WTS_SESSION_INFOW = ptr::null_mut();
        let mut count = 0u32;
        let ok = unsafe {
            WTSEnumerateSessionsW(
                WTS_CURRENT_SERVER_HANDLE,
                0,
                1,
                &mut raw_sessions,
                &mut count,
            )
        };
        if ok == 0 {
            bail!("WTSEnumerateSessionsW failed");
        }

        let sessions = unsafe { slice::from_raw_parts(raw_sessions, count as usize) }
            .iter()
            .map(|session| WindowsSessionInfo {
                session_id: session.SessionId,
                user: query_session_string(session.SessionId, WTSUserName),
                domain: query_session_string(session.SessionId, WTSDomainName),
                station_name: query_session_string(session.SessionId, WTSWinStationName)
                    .or_else(|| wide_ptr_to_string(session.pWinStationName)),
                state: session_state(session.State),
            })
            .collect();

        unsafe {
            WTSFreeMemory(raw_sessions.cast());
        }

        Ok(sessions)
    }

    fn query_session_string(session_id: u32, info_class: i32) -> Option<String> {
        let mut buffer: PWSTR = ptr::null_mut();
        let mut bytes_returned = 0u32;
        let ok = unsafe {
            WTSQuerySessionInformationW(
                WTS_CURRENT_SERVER_HANDLE,
                session_id,
                info_class,
                &mut buffer,
                &mut bytes_returned,
            )
        };
        if ok == 0 || buffer.is_null() || bytes_returned == 0 {
            return None;
        }

        let text = wide_buffer_to_string(buffer, bytes_returned);
        unsafe {
            WTSFreeMemory(buffer.cast());
        }
        text
    }

    fn wide_buffer_to_string(buffer: PWSTR, bytes_returned: u32) -> Option<String> {
        let len = (bytes_returned as usize) / 2;
        if len == 0 {
            return None;
        }
        let slice = unsafe { slice::from_raw_parts(buffer, len) };
        let end = slice.iter().position(|ch| *ch == 0).unwrap_or(slice.len());
        let text = String::from_utf16_lossy(&slice[..end]).trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    fn wide_ptr_to_string(buffer: PWSTR) -> Option<String> {
        if buffer.is_null() {
            return None;
        }

        let mut len = 0usize;
        while unsafe { *buffer.add(len) } != 0 {
            len += 1;
        }
        let text = String::from_utf16_lossy(unsafe { slice::from_raw_parts(buffer, len) })
            .trim()
            .to_string();
        (!text.is_empty()).then_some(text)
    }

    fn session_state(value: i32) -> WindowsSessionState {
        if value == WTSActive {
            WindowsSessionState::Active
        } else if value == WTSConnected {
            WindowsSessionState::Connected
        } else if value == WTSConnectQuery {
            WindowsSessionState::ConnectQuery
        } else if value == WTSShadow {
            WindowsSessionState::Shadow
        } else if value == WTSDisconnected {
            WindowsSessionState::Disconnected
        } else if value == WTSIdle {
            WindowsSessionState::Idle
        } else if value == WTSListen {
            WindowsSessionState::Listen
        } else if value == WTSReset {
            WindowsSessionState::Reset
        } else if value == WTSDown {
            WindowsSessionState::Down
        } else if value == WTSInit {
            WindowsSessionState::Init
        } else {
            WindowsSessionState::Unknown
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{WindowsSessionInfo, WindowsSessionState};

    #[test]
    fn qualified_user_includes_domain_when_present() {
        let session = WindowsSessionInfo {
            session_id: 1,
            user: Some("alice".to_string()),
            domain: Some("DESKTOP".to_string()),
            station_name: Some("console".to_string()),
            state: WindowsSessionState::Active,
        };

        assert_eq!(session.qualified_user(), Some("DESKTOP\\alice".to_string()));
    }

    #[test]
    fn active_sessions_are_interactive_candidates() {
        assert!(WindowsSessionState::Active.is_interactive_candidate());
        assert!(!WindowsSessionState::Disconnected.is_interactive_candidate());
    }
}
