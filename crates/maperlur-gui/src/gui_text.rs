use std::time::Duration;

use maperlur_core::{AsterTwoSeatSetupResult, DisplayBounds, QuickSetupResult, SeatReadinessIssue};

pub fn activity_age_label(elapsed: Duration) -> String {
    if elapsed <= Duration::from_millis(900) {
        "刚刚".to_string()
    } else if elapsed <= Duration::from_secs(59) {
        format!("{} 秒前", elapsed.as_secs())
    } else {
        format!("{} 分钟前", elapsed.as_secs() / 60)
    }
}

pub fn display_bounds_label(bounds: DisplayBounds) -> String {
    let primary = if bounds.primary { " 主显示器" } else { "" };
    format!(
        "{}x{} 位于 {},{}{}",
        bounds.width, bounds.height, bounds.x, bounds.y, primary
    )
}

pub fn format_optional_list(values: &[String]) -> String {
    if values.is_empty() {
        "<none>".to_string()
    } else {
        values.join(", ")
    }
}

pub fn aster_blocker_label(blocker: &str) -> String {
    if blocker == "Aster-like mode needs at least two physical displays." {
        return "需要至少两块物理显示器。".to_string();
    }
    if blocker == "Aster-like mode needs at least two usable extended display rectangles." {
        return "需要至少两个可用于扩展桌面的显示器矩形。".to_string();
    }
    if let Some(reason) = blocker.strip_prefix("Display topology blocked: ") {
        return format!("显示拓扑阻塞：{reason}");
    }
    if blocker
        == "Configure at least two ready seats with keyboard, mouse, display, audio, and launch command."
    {
        return "需要至少两个就绪座位，每个座位都要有键盘、鼠标、显示器、音频和启动命令。"
            .to_string();
    }
    if blocker == "Assign two distinct Windows users to the seats." {
        return "需要给两个座位分配不同的 Windows 用户。".to_string();
    }
    if blocker
        == "Log in a second Windows user/session before attempting real multi-user desktop isolation."
    {
        return "需要先让第二个 Windows 用户产生已登录会话。".to_string();
    }
    if blocker == "At least two logged-in Windows users must be active or connected sessions." {
        return "需要至少两个处于 active/connected 状态的 Windows 用户会话。".to_string();
    }
    if let Some(users) = blocker
        .strip_prefix("Configured Windows users without a matching session: ")
        .and_then(|value| value.strip_suffix('.'))
    {
        return format!("这些已配置 Windows 用户还没有匹配到登录会话：{users}。");
    }
    if let Some(seats) = blocker
        .strip_prefix("Seats without an active/connected Windows session binding: ")
        .and_then(|value| value.strip_suffix('.'))
    {
        return format!("这些座位还没有匹配到 active/connected Windows 会话：{seats}。");
    }
    if let Some(reason) = blocker.strip_prefix("RDS/session preflight blocked: ") {
        return format!("RDS/会话预检阻塞：{reason}");
    }
    blocker.to_string()
}

pub fn aster_warning_label(warning: &str) -> String {
    if let Some(reason) = warning.strip_prefix("RDS/session warning: ") {
        return format!("RDS/会话预检警告：{reason}");
    }
    if let Some(reason) = warning.strip_prefix("Windows user access warning: ") {
        return format!("Windows 用户权限警告：{reason}");
    }
    warning.to_string()
}

pub fn quick_setup_summary(result: &QuickSetupResult) -> String {
    let mut parts = Vec::new();
    if let Some(device_id) = &result.assigned_keyboard {
        parts.push(format!("键盘 {device_id}"));
    }
    if let Some(device_id) = &result.assigned_mouse {
        parts.push(format!("鼠标 {device_id}"));
    }
    if let Some(display_id) = &result.assigned_display {
        parts.push(format!("显示器 {display_id}"));
    }
    if let Some(audio_id) = &result.assigned_audio {
        parts.push(format!("音频 {audio_id}"));
    }
    if !result.removed_missing_input_devices.is_empty() {
        parts.push(format!(
            "已清理缺失输入 {}",
            format_optional_list(&result.removed_missing_input_devices)
        ));
    }
    if let Some(display_id) = &result.cleared_missing_display {
        parts.push(format!("已清理缺失显示器 {display_id}"));
    }
    if let Some(audio_id) = &result.cleared_missing_audio {
        parts.push(format!("已清理缺失音频 {audio_id}"));
    }
    if result.launch_command_set {
        parts.push("启动命令".to_string());
    }

    if parts.is_empty() {
        "没有找到可自动补齐的空闲设备".to_string()
    } else {
        parts.join(", ")
    }
}

pub fn aster_setup_summary(result: &AsterTwoSeatSetupResult) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "已创建座位：{}",
        format_optional_list(&result.created_seats)
    ));
    lines.push(format!(
        "已填写 Windows 用户的座位：{}",
        format_optional_list(&result.windows_users_set)
    ));
    lines.push(format!(
        "仍缺 Windows 用户的座位：{}",
        format_optional_list(&result.missing_windows_user_seats)
    ));
    for quick in &result.quick_setup_results {
        lines.push(format!("{}：{}", quick.seat_id, quick_setup_summary(quick)));
    }
    lines.join("\n")
}

pub fn issue_label(issue: &SeatReadinessIssue) -> String {
    match issue {
        SeatReadinessIssue::NoKeyboard => "未分配键盘".to_string(),
        SeatReadinessIssue::NoMouse => "未分配鼠标".to_string(),
        SeatReadinessIssue::NoDisplay => "未分配显示器".to_string(),
        SeatReadinessIssue::NoAudio => "未分配音频设备".to_string(),
        SeatReadinessIssue::AssignedInputMissing(id) => format!("已分配的输入设备缺失：{id}"),
        SeatReadinessIssue::AssignedDisplayMissing(id) => format!("已分配的显示器缺失：{id}"),
        SeatReadinessIssue::AssignedAudioMissing(id) => format!("已分配的音频设备缺失：{id}"),
        SeatReadinessIssue::NoLaunchCommand => "未配置启动命令".to_string(),
        SeatReadinessIssue::SeatDisabled => "座位已禁用".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use maperlur_core::{
        AsterTwoSeatSetupResult, DisplayBounds, QuickSetupResult, SeatReadinessIssue,
    };

    use super::{
        activity_age_label, aster_blocker_label, aster_setup_summary, aster_warning_label,
        display_bounds_label, issue_label, quick_setup_summary,
    };

    #[test]
    fn chinese_time_labels_are_readable() {
        assert_eq!(activity_age_label(Duration::from_millis(100)), "刚刚");
        assert_eq!(activity_age_label(Duration::from_secs(5)), "5 秒前");
    }

    #[test]
    fn display_bounds_label_marks_primary_in_chinese() {
        let label = display_bounds_label(DisplayBounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            primary: true,
        });

        assert_eq!(label, "1920x1080 位于 0,0 主显示器");
    }

    #[test]
    fn quick_setup_summary_uses_chinese_labels() {
        let summary = quick_setup_summary(&QuickSetupResult {
            seat_id: "seat-1".to_string(),
            assigned_keyboard: Some("kbd".to_string()),
            assigned_mouse: Some("mouse".to_string()),
            assigned_display: None,
            assigned_audio: Some("audio".to_string()),
            removed_missing_input_devices: vec!["old-kbd".to_string()],
            cleared_missing_display: Some("old-display".to_string()),
            cleared_missing_audio: None,
            launch_command_set: true,
        });

        assert!(summary.contains("键盘 kbd"));
        assert!(summary.contains("鼠标 mouse"));
        assert!(summary.contains("音频 audio"));
        assert!(summary.contains("已清理缺失输入 old-kbd"));
        assert!(summary.contains("已清理缺失显示器 old-display"));
        assert!(summary.contains("启动命令"));
    }

    #[test]
    fn aster_setup_summary_reports_missing_windows_users() {
        let summary = aster_setup_summary(&AsterTwoSeatSetupResult {
            created_seats: vec!["seat-2".to_string()],
            quick_setup_results: vec![QuickSetupResult {
                seat_id: "seat-1".to_string(),
                assigned_keyboard: Some("kbd".to_string()),
                assigned_mouse: None,
                assigned_display: None,
                assigned_audio: None,
                removed_missing_input_devices: Vec::new(),
                cleared_missing_display: None,
                cleared_missing_audio: None,
                launch_command_set: false,
            }],
            windows_users_set: vec!["seat-1".to_string()],
            missing_windows_user_seats: vec!["seat-2".to_string()],
        });

        assert!(summary.contains("已创建座位：seat-2"));
        assert!(summary.contains("仍缺 Windows 用户的座位：seat-2"));
    }

    #[test]
    fn issue_label_translates_core_readiness_issue() {
        assert_eq!(issue_label(&SeatReadinessIssue::NoKeyboard), "未分配键盘");
        assert_eq!(
            issue_label(&SeatReadinessIssue::AssignedDisplayMissing(
                "display-2".to_string()
            )),
            "已分配的显示器缺失：display-2"
        );
    }

    #[test]
    fn aster_blocker_label_translates_known_blockers() {
        assert_eq!(
            aster_blocker_label("Aster-like mode needs at least two physical displays."),
            "需要至少两块物理显示器。"
        );
        assert_eq!(
            aster_blocker_label(
                "Seats without an active/connected Windows session binding: Seat 1, Seat 2."
            ),
            "这些座位还没有匹配到 active/connected Windows 会话：Seat 1, Seat 2。"
        );
        assert_eq!(
            aster_blocker_label("RDS/session preflight blocked: TermService is stopped."),
            "RDS/会话预检阻塞：TermService is stopped."
        );
        assert_eq!(
            aster_blocker_label(
                "Display topology blocked: Seats without a usable assigned display rectangle: Seat 2."
            ),
            "显示拓扑阻塞：Seats without a usable assigned display rectangle: Seat 2."
        );
        assert_eq!(
            aster_warning_label("RDS/session warning: Windows Home may not support RDP host."),
            "RDS/会话预检警告：Windows Home may not support RDP host."
        );
        assert_eq!(
            aster_warning_label(
                "Windows user access warning: Configured Windows user 'bob' is not in Administrators or Remote Desktop Users."
            ),
            "Windows 用户权限警告：Configured Windows user 'bob' is not in Administrators or Remote Desktop Users."
        );
    }

    #[test]
    fn text_module_does_not_contain_common_mojibake_fragments() {
        let source = include_str!("gui_text.rs");
        for codepoint in [0x6434, 0x6D93, 0x7481, 0x9363, 0x93C8, 0x69A7, 0x95BF] {
            let fragment = char::from_u32(codepoint).expect("valid mojibake codepoint");
            assert!(!source.contains(fragment), "found mojibake-like fragment");
        }
    }
}
