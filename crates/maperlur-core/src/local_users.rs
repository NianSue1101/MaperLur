use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsLocalUser {
    pub name: String,
    pub qualified_name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsUserLoginAccess {
    pub configured_user: String,
    pub local_user_enabled: Option<bool>,
    pub administrator: Option<bool>,
    pub remote_desktop_user: Option<bool>,
    pub can_remote_desktop_logon: Option<bool>,
    pub issue: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsUserLoginAccessReport {
    pub users: Vec<WindowsUserLoginAccess>,
    pub group_probe_error: Option<String>,
}

pub fn enumerate_local_windows_users() -> Vec<WindowsLocalUser> {
    #[cfg(windows)]
    {
        windows_local_users::enumerate_local_windows_users().unwrap_or_default()
    }

    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

pub fn evaluate_windows_user_login_access(
    configured_users: &[String],
) -> WindowsUserLoginAccessReport {
    let local_users = enumerate_local_windows_users();
    let group_probe = local_group_membership_probe();
    let group_probe_error = group_probe.as_ref().err().cloned();
    let group_membership = group_probe.unwrap_or_default();
    let users = configured_users
        .iter()
        .map(|configured_user| {
            evaluate_windows_user_login_access_one(configured_user, &local_users, &group_membership)
        })
        .collect();

    WindowsUserLoginAccessReport {
        users,
        group_probe_error,
    }
}

fn evaluate_windows_user_login_access_one(
    configured_user: &str,
    local_users: &[WindowsLocalUser],
    group_membership: &LocalGroupMembership,
) -> WindowsUserLoginAccess {
    let local_user = local_users
        .iter()
        .find(|user| windows_users_match(configured_user, &user.qualified_name));
    let local_user_enabled = local_user.map(|user| user.enabled);
    let administrator = group_membership.probe_complete.then(|| {
        group_membership
            .administrators
            .iter()
            .any(|user| windows_users_match(configured_user, user))
    });
    let remote_desktop_user = group_membership.probe_complete.then(|| {
        group_membership
            .remote_desktop_users
            .iter()
            .any(|user| windows_users_match(configured_user, user))
    });
    let can_remote_desktop_logon = match (administrator, remote_desktop_user) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), Some(false)) => Some(false),
        _ => None,
    };

    let issue = if local_user.is_none() {
        Some(format!(
            "Configured Windows user '{configured_user}' was not found in local users; domain or Microsoft accounts may require manual verification."
        ))
    } else if local_user_enabled == Some(false) {
        Some(format!(
            "Configured Windows user '{configured_user}' is disabled."
        ))
    } else {
        None
    };

    WindowsUserLoginAccess {
        configured_user: configured_user.to_string(),
        local_user_enabled,
        administrator,
        remote_desktop_user,
        can_remote_desktop_logon,
        issue,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct LocalGroupMembership {
    probe_complete: bool,
    administrators: Vec<String>,
    remote_desktop_users: Vec<String>,
}

fn local_group_membership_probe() -> Result<LocalGroupMembership, String> {
    #[cfg(windows)]
    {
        windows_local_users::local_group_membership_probe()
    }

    #[cfg(not(windows))]
    {
        Err("Windows group membership diagnostics require Windows.".to_string())
    }
}

fn qualify_user_name(computer_name: Option<&str>, user_name: &str) -> String {
    let user_name = user_name.trim();
    match computer_name.map(str::trim).filter(|name| !name.is_empty()) {
        Some(computer_name) => format!("{computer_name}\\{user_name}"),
        None => user_name.to_string(),
    }
}

fn windows_users_match(left: &str, right: &str) -> bool {
    let left = left.trim();
    let right = right.trim();
    if left.eq_ignore_ascii_case(right) {
        return true;
    }

    user_leaf(left).eq_ignore_ascii_case(user_leaf(right))
}

fn user_leaf(value: &str) -> &str {
    value
        .rsplit_once('\\')
        .map(|(_, user)| user)
        .unwrap_or(value)
}

fn current_computer_name() -> Option<String> {
    std::env::var("COMPUTERNAME").ok().and_then(|name| {
        let name = name.trim();
        if name.is_empty() {
            None
        } else {
            Some(name.to_string())
        }
    })
}

#[cfg(windows)]
mod windows_local_users {
    use std::{process::Command, ptr, slice};

    use anyhow::bail;
    use windows_sys::Win32::{
        Foundation::ERROR_MORE_DATA,
        NetworkManagement::NetManagement::{
            FILTER_NORMAL_ACCOUNT, MAX_PREFERRED_LENGTH, NERR_Success, NetApiBufferFree,
            NetUserEnum, UF_ACCOUNTDISABLE, USER_INFO_1,
        },
    };

    use super::{LocalGroupMembership, WindowsLocalUser, current_computer_name, qualify_user_name};

    pub fn enumerate_local_windows_users() -> anyhow::Result<Vec<WindowsLocalUser>> {
        let mut resume_handle = 0u32;
        let mut users = Vec::new();
        let computer_name = current_computer_name();

        loop {
            let mut buffer: *mut u8 = ptr::null_mut();
            let mut entries_read = 0u32;
            let mut total_entries = 0u32;
            let status = unsafe {
                NetUserEnum(
                    ptr::null(),
                    1,
                    FILTER_NORMAL_ACCOUNT,
                    &mut buffer,
                    MAX_PREFERRED_LENGTH,
                    &mut entries_read,
                    &mut total_entries,
                    &mut resume_handle,
                )
            };

            if status != NERR_Success && status != ERROR_MORE_DATA {
                if !buffer.is_null() {
                    unsafe {
                        NetApiBufferFree(buffer.cast());
                    }
                }
                bail!("NetUserEnum failed with status {status}");
            }

            if !buffer.is_null() && entries_read > 0 {
                let entries = unsafe {
                    slice::from_raw_parts(buffer.cast::<USER_INFO_1>(), entries_read as usize)
                };
                for entry in entries {
                    if let Some(name) = wide_ptr_to_string(entry.usri1_name) {
                        users.push(WindowsLocalUser {
                            qualified_name: qualify_user_name(computer_name.as_deref(), &name),
                            name,
                            enabled: entry.usri1_flags & UF_ACCOUNTDISABLE == 0,
                        });
                    }
                }
            }

            if !buffer.is_null() {
                unsafe {
                    NetApiBufferFree(buffer.cast());
                }
            }

            if status != ERROR_MORE_DATA {
                break;
            }
        }

        users.sort_by(|left, right| {
            left.qualified_name
                .to_ascii_lowercase()
                .cmp(&right.qualified_name.to_ascii_lowercase())
        });
        users.dedup_by(|left, right| {
            left.qualified_name
                .eq_ignore_ascii_case(&right.qualified_name)
        });
        Ok(users)
    }

    fn wide_ptr_to_string(ptr: *const u16) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        let mut len = 0usize;
        unsafe {
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let value = String::from_utf16_lossy(slice::from_raw_parts(ptr, len));
            let value = value.trim();
            if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        }
    }

    pub fn local_group_membership_probe() -> Result<LocalGroupMembership, String> {
        let script = r#"
$ErrorActionPreference = 'Stop'
$groups = @(
    @{ key = 'administrators'; sid = 'S-1-5-32-544' },
    @{ key = 'remote_desktop_users'; sid = 'S-1-5-32-555' }
)
$localGroups = @(Get-LocalGroup)
$items = foreach ($group in $groups) {
    $localGroup = $localGroups | Where-Object { $_.SID.Value -eq $group.sid } | Select-Object -First 1
    if ($null -eq $localGroup) {
        continue
    }
    $members = Get-LocalGroupMember -Group $localGroup.Name -ErrorAction SilentlyContinue
    foreach ($member in $members) {
        [pscustomobject]@{
            group = [string]$group.key
            name = [string]$member.Name
        }
    }
}
@($items) | ConvertTo-Json -Compress
"#;
        let output = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                script,
            ])
            .output()
            .map_err(|error| format!("failed to run PowerShell group query: {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                format!(
                    "PowerShell group query exited with status {}",
                    output.status
                )
            } else {
                stderr
            });
        }

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        parse_group_membership_json(&stdout)
    }

    #[derive(Debug, serde::Deserialize)]
    struct GroupMemberRecord {
        group: String,
        name: String,
    }

    fn parse_group_membership_json(value: &str) -> Result<LocalGroupMembership, String> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(LocalGroupMembership::default());
        }
        let parsed: serde_json::Value = serde_json::from_str(value)
            .map_err(|error| format!("group membership JSON parse failed: {error}"))?;
        if parsed.is_null() {
            return Ok(LocalGroupMembership::default());
        }

        let records =
            if let Ok(records) = serde_json::from_value::<Vec<GroupMemberRecord>>(parsed.clone()) {
                records
            } else {
                vec![
                    serde_json::from_value::<GroupMemberRecord>(parsed)
                        .map_err(|error| format!("group membership JSON shape failed: {error}"))?,
                ]
            };

        let mut membership = LocalGroupMembership {
            probe_complete: true,
            ..Default::default()
        };
        for record in records {
            match record.group.as_str() {
                "administrators" => membership.administrators.push(record.name),
                "remote_desktop_users" => membership.remote_desktop_users.push(record.name),
                _ => {}
            }
        }
        membership
            .administrators
            .sort_by_key(|name| name.to_ascii_lowercase());
        membership
            .remote_desktop_users
            .sort_by_key(|name| name.to_ascii_lowercase());
        membership
            .administrators
            .dedup_by(|left, right| left.eq_ignore_ascii_case(right));
        membership
            .remote_desktop_users
            .dedup_by(|left, right| left.eq_ignore_ascii_case(right));
        Ok(membership)
    }

    #[cfg(test)]
    pub(super) fn parse_group_membership_json_for_test(
        value: &str,
    ) -> Result<LocalGroupMembership, String> {
        parse_group_membership_json(value)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LocalGroupMembership, WindowsLocalUser, evaluate_windows_user_login_access_one,
        qualify_user_name, windows_users_match,
    };

    #[test]
    fn qualify_user_name_uses_computer_prefix() {
        assert_eq!(
            qualify_user_name(Some("DESKTOP"), "alice"),
            "DESKTOP\\alice"
        );
    }

    #[test]
    fn qualify_user_name_accepts_missing_computer_name() {
        assert_eq!(qualify_user_name(None, "alice"), "alice");
    }

    #[test]
    fn user_matching_accepts_qualified_or_leaf_names() {
        assert!(windows_users_match("DESKTOP\\alice", "alice"));
        assert!(windows_users_match("bob", "DESKTOP\\bob"));
        assert!(!windows_users_match("alice", "bob"));
    }

    #[test]
    fn login_access_accepts_admin_or_remote_desktop_group() {
        let local_users = vec![local_user("alice", true), local_user("bob", true)];
        let membership = LocalGroupMembership {
            probe_complete: true,
            administrators: vec!["DESKTOP\\alice".to_string()],
            remote_desktop_users: vec!["DESKTOP\\bob".to_string()],
        };

        let alice = evaluate_windows_user_login_access_one("alice", &local_users, &membership);
        let bob = evaluate_windows_user_login_access_one("bob", &local_users, &membership);

        assert_eq!(alice.can_remote_desktop_logon, Some(true));
        assert_eq!(bob.can_remote_desktop_logon, Some(true));
        assert!(alice.issue.is_none());
        assert!(bob.issue.is_none());
    }

    #[test]
    fn login_access_blocks_disabled_but_keeps_rdp_membership_separate() {
        let local_users = vec![local_user("alice", false), local_user("bob", true)];
        let membership = LocalGroupMembership {
            probe_complete: true,
            ..Default::default()
        };

        let alice = evaluate_windows_user_login_access_one("alice", &local_users, &membership);
        let bob = evaluate_windows_user_login_access_one("bob", &local_users, &membership);

        assert_eq!(alice.local_user_enabled, Some(false));
        assert!(
            alice
                .issue
                .as_deref()
                .is_some_and(|issue| issue.contains("disabled"))
        );
        assert_eq!(bob.can_remote_desktop_logon, Some(false));
        assert!(bob.issue.is_none());
    }

    #[cfg(windows)]
    #[test]
    fn group_membership_json_parser_reads_single_and_array_records() {
        let membership = super::windows_local_users::parse_group_membership_json_for_test(
            r#"[{"group":"administrators","name":"DESKTOP\\alice"},{"group":"remote_desktop_users","name":"DESKTOP\\bob"}]"#,
        )
        .expect("array json");
        assert_eq!(
            membership.administrators,
            vec!["DESKTOP\\alice".to_string()]
        );
        assert_eq!(
            membership.remote_desktop_users,
            vec!["DESKTOP\\bob".to_string()]
        );

        let membership = super::windows_local_users::parse_group_membership_json_for_test(
            r#"{"group":"administrators","name":"DESKTOP\\alice"}"#,
        )
        .expect("single json");
        assert_eq!(
            membership.administrators,
            vec!["DESKTOP\\alice".to_string()]
        );
    }

    fn local_user(name: &str, enabled: bool) -> WindowsLocalUser {
        WindowsLocalUser {
            name: name.to_string(),
            qualified_name: format!("DESKTOP\\{name}"),
            enabled,
        }
    }
}
