use std::collections::HashSet;

use serde::{Deserialize, Serialize};

pub const DISPLAY_TOPOLOGY_MICROSOFT_SOURCE_URL: &str =
    "https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setdisplayconfig";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DisplaySourceRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl DisplaySourceRect {
    fn overlaps(&self, other: &Self) -> bool {
        let self_right = self.x as i64 + self.width as i64;
        let self_bottom = self.y as i64 + self.height as i64;
        let other_right = other.x as i64 + other.width as i64;
        let other_bottom = other.y as i64 + other.height as i64;
        (self.x as i64) < other_right
            && (other.x as i64) < self_right
            && (self.y as i64) < other_bottom
            && (other.y as i64) < self_bottom
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DisplayPathSnapshot {
    pub source_name: Option<String>,
    pub target_friendly_name: Option<String>,
    pub target_device_path: Option<String>,
    pub adapter_low_part: u32,
    pub adapter_high_part: i32,
    pub source_id: u32,
    pub target_id: u32,
    pub source_rect: Option<DisplaySourceRect>,
    pub active: bool,
    pub target_available: bool,
    pub indirect_virtual: bool,
    pub refresh_hz: Option<f64>,
}

impl DisplayPathSnapshot {
    pub fn target_key(&self) -> (u32, i32, u32) {
        (
            self.adapter_low_part,
            self.adapter_high_part,
            self.target_id,
        )
    }

    pub fn is_parsec_vdd(&self) -> bool {
        [
            self.target_friendly_name.as_deref(),
            self.target_device_path.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|value| {
            let value = value.to_ascii_lowercase();
            value.contains("parsec") || value.contains("psccdd0")
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DisplayTopologySnapshot {
    pub schema_version: u32,
    pub all_path_count: usize,
    pub paths: Vec<DisplayPathSnapshot>,
    pub active_target_count: usize,
    pub available_target_count: usize,
    pub active_source_rect_count: usize,
    pub has_two_non_overlapping_source_rects: bool,
    pub parsec_target_available: bool,
    pub parsec_target_active: bool,
}

impl DisplayTopologySnapshot {
    pub fn from_paths(paths: Vec<DisplayPathSnapshot>) -> Self {
        let all_path_count = paths.len();
        let mut representatives = Vec::<DisplayPathSnapshot>::new();
        for path in paths
            .into_iter()
            .filter(|path| path.active || path.target_available)
        {
            if let Some(existing) = representatives
                .iter_mut()
                .find(|existing| existing.target_key() == path.target_key())
            {
                if representative_rank(&path) > representative_rank(existing) {
                    *existing = path;
                }
            } else {
                representatives.push(path);
            }
        }
        let paths = representatives;
        let active_target_count = unique_target_count(&paths, |path| path.active);
        let available_target_count = unique_target_count(&paths, |path| path.target_available);
        let mut active_source_rects = Vec::<DisplaySourceRect>::new();
        for rect in paths
            .iter()
            .filter(|path| path.active)
            .filter_map(|path| path.source_rect.clone())
        {
            if !active_source_rects.contains(&rect) {
                active_source_rects.push(rect);
            }
        }
        let has_two_non_overlapping_source_rects =
            active_source_rects
                .iter()
                .enumerate()
                .any(|(index, first)| {
                    active_source_rects
                        .iter()
                        .skip(index + 1)
                        .any(|second| !first.overlaps(second))
                });
        let parsec_target_available = paths
            .iter()
            .any(|path| path.target_available && path.is_parsec_vdd());
        let parsec_target_active = paths.iter().any(|path| path.active && path.is_parsec_vdd());
        Self {
            schema_version: 1,
            all_path_count,
            paths,
            active_target_count,
            available_target_count,
            active_source_rect_count: active_source_rects.len(),
            has_two_non_overlapping_source_rects,
            parsec_target_available,
            parsec_target_active,
        }
    }
}

fn representative_rank(path: &DisplayPathSnapshot) -> u8 {
    match (
        path.active,
        path.source_rect.is_some(),
        path.target_available,
    ) {
        (true, true, _) => 3,
        (true, false, _) => 2,
        (false, _, true) => 1,
        _ => 0,
    }
}

fn unique_target_count(
    paths: &[DisplayPathSnapshot],
    include: impl Fn(&DisplayPathSnapshot) -> bool,
) -> usize {
    paths
        .iter()
        .filter(|path| include(path))
        .map(DisplayPathSnapshot::target_key)
        .collect::<HashSet<_>>()
        .len()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DisplayTopologyValidation {
    pub supported: bool,
    pub win32_error: Option<i32>,
    pub issue: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DisplayTopologyChangePlan {
    pub schema_version: u32,
    pub snapshot: DisplayTopologySnapshot,
    pub extend_validation: DisplayTopologyValidation,
    pub ready_for_temporary_extend: bool,
    pub already_extended: bool,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub apply_flags: Vec<String>,
    pub automatic_rollback_flags: Vec<String>,
    pub rollback_flags: Vec<String>,
    pub official_source_url: String,
}

pub fn build_display_topology_change_plan(
    snapshot: DisplayTopologySnapshot,
    extend_validation: DisplayTopologyValidation,
) -> DisplayTopologyChangePlan {
    let already_extended = snapshot.has_two_non_overlapping_source_rects;
    let mut blockers = Vec::new();
    if snapshot.available_target_count < 2 {
        blockers.push(format!(
            "Only {} available display target(s) were found; temporary extend needs at least two.",
            snapshot.available_target_count
        ));
    }
    if !extend_validation.supported {
        blockers.push(
            extend_validation
                .issue
                .clone()
                .unwrap_or_else(|| "Windows rejected extended-topology validation.".to_string()),
        );
    }

    let mut warnings = vec![
        "Applying a display topology can move windows, interrupt full-screen applications, and disturb capture or games."
            .to_string(),
        "The MaperLur extend action is temporary and does not save a new topology to the CCD database."
            .to_string(),
        "Before temporary extend, MaperLur captures the active CCD paths and modes in memory. Failed verification first restores that supplied configuration, then falls back to the CCD database if exact restore fails."
            .to_string(),
        "The explicit rollback command restores the current CCD database topology; it cannot recover unsaved third-party display changes made after this plan was built."
            .to_string(),
    ];
    if snapshot.parsec_target_available && !snapshot.parsec_target_active {
        warnings.push(
            "A Parsec VDD target is available but is not an active desktop path.".to_string(),
        );
    }
    if snapshot.active_target_count >= 2 && !already_extended {
        warnings.push(
            "Multiple targets are active but they do not expose two non-overlapping source rectangles; this is clone/overlap, not a two-seat extended desktop."
                .to_string(),
        );
    }

    DisplayTopologyChangePlan {
        schema_version: 1,
        ready_for_temporary_extend: !already_extended && blockers.is_empty(),
        already_extended,
        snapshot,
        extend_validation,
        blockers,
        warnings,
        apply_flags: vec!["SDC_APPLY".to_string(), "SDC_TOPOLOGY_EXTEND".to_string()],
        automatic_rollback_flags: vec![
            "SDC_APPLY".to_string(),
            "SDC_USE_SUPPLIED_DISPLAY_CONFIG".to_string(),
            "SDC_ALLOW_CHANGES".to_string(),
            "SDC_VIRTUAL_MODE_AWARE".to_string(),
        ],
        rollback_flags: vec![
            "SDC_APPLY".to_string(),
            "SDC_USE_DATABASE_CURRENT".to_string(),
        ],
        official_source_url: DISPLAY_TOPOLOGY_MICROSOFT_SOURCE_URL.to_string(),
    }
}

pub fn query_display_topology() -> anyhow::Result<DisplayTopologySnapshot> {
    platform::query_display_topology()
}

pub fn validate_extended_display_topology() -> DisplayTopologyValidation {
    platform::validate_extended_display_topology()
}

pub fn apply_extended_display_topology() -> anyhow::Result<()> {
    platform::apply_extended_display_topology()
}

pub fn restore_database_display_topology() -> anyhow::Result<()> {
    platform::restore_database_display_topology()
}

pub fn capture_display_topology_restore_point() -> anyhow::Result<DisplayTopologyRestorePoint> {
    platform::capture_display_topology_restore_point()
}

pub fn restore_display_topology(restore_point: &DisplayTopologyRestorePoint) -> anyhow::Result<()> {
    platform::restore_display_topology(restore_point)
}

pub use platform::DisplayTopologyRestorePoint;

#[cfg(windows)]
mod platform {
    use std::{mem::size_of, ptr::null_mut};

    use anyhow::{Context, anyhow, bail};
    use windows_sys::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO,
        DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL,
        DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
        DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
        QDC_ALL_PATHS, QDC_ONLY_ACTIVE_PATHS, QDC_VIRTUAL_MODE_AWARE, QueryDisplayConfig,
        SDC_ALLOW_CHANGES, SDC_APPLY, SDC_TOPOLOGY_EXTEND, SDC_USE_DATABASE_CURRENT,
        SDC_USE_SUPPLIED_DISPLAY_CONFIG, SDC_VALIDATE, SDC_VIRTUAL_MODE_AWARE, SetDisplayConfig,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        DISPLAYCONFIG_PATH_ACTIVE, DISPLAYCONFIG_PATH_SOURCE_MODE_IDX_INVALID,
        DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE,
    };

    use super::{
        DisplayPathSnapshot, DisplaySourceRect, DisplayTopologySnapshot, DisplayTopologyValidation,
    };

    const ERROR_SUCCESS: i32 = 0;
    const ERROR_INSUFFICIENT_BUFFER: i32 = 122;

    #[derive(Clone)]
    pub struct DisplayTopologyRestorePoint {
        paths: Vec<DISPLAYCONFIG_PATH_INFO>,
        modes: Vec<DISPLAYCONFIG_MODE_INFO>,
    }

    impl std::fmt::Debug for DisplayTopologyRestorePoint {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter
                .debug_struct("DisplayTopologyRestorePoint")
                .field("path_count", &self.path_count())
                .field("mode_count", &self.mode_count())
                .finish()
        }
    }

    impl DisplayTopologyRestorePoint {
        pub fn path_count(&self) -> usize {
            self.paths.len()
        }

        pub fn mode_count(&self) -> usize {
            self.modes.len()
        }
    }

    pub fn query_display_topology() -> anyhow::Result<DisplayTopologySnapshot> {
        let flags = QDC_ALL_PATHS | QDC_VIRTUAL_MODE_AWARE;
        let (paths, modes) = query_raw_display_config(flags)?;
        let paths = paths
            .into_iter()
            .map(|path| display_path_snapshot(&path, &modes))
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok(DisplayTopologySnapshot::from_paths(paths))
    }

    pub fn capture_display_topology_restore_point() -> anyhow::Result<DisplayTopologyRestorePoint> {
        let (paths, modes) =
            query_raw_display_config(QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE)?;
        if paths.is_empty() || modes.is_empty() {
            bail!("active display topology returned no paths or modes");
        }
        Ok(DisplayTopologyRestorePoint { paths, modes })
    }

    pub fn restore_display_topology(
        restore_point: &DisplayTopologyRestorePoint,
    ) -> anyhow::Result<()> {
        let result = unsafe {
            SetDisplayConfig(
                restore_point.paths.len() as u32,
                restore_point.paths.as_ptr(),
                restore_point.modes.len() as u32,
                restore_point.modes.as_ptr(),
                SDC_APPLY
                    | SDC_USE_SUPPLIED_DISPLAY_CONFIG
                    | SDC_ALLOW_CHANGES
                    | SDC_VIRTUAL_MODE_AWARE,
            )
        };
        if result == ERROR_SUCCESS {
            Ok(())
        } else {
            bail!("SetDisplayConfig exact restore failed with Win32 error {result}")
        }
    }

    fn query_raw_display_config(
        flags: u32,
    ) -> anyhow::Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
        for _ in 0..4 {
            let mut path_count = 0_u32;
            let mut mode_count = 0_u32;
            let size_result =
                unsafe { GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count) }
                    as i32;
            if size_result != ERROR_SUCCESS {
                bail!("GetDisplayConfigBufferSizes failed with Win32 error {size_result}");
            }

            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            let query_result = unsafe {
                QueryDisplayConfig(
                    flags,
                    &mut path_count,
                    paths.as_mut_ptr(),
                    &mut mode_count,
                    modes.as_mut_ptr(),
                    null_mut(),
                )
            } as i32;
            if query_result == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if query_result != ERROR_SUCCESS {
                bail!("QueryDisplayConfig failed with Win32 error {query_result}");
            }
            paths.truncate(path_count as usize);
            modes.truncate(mode_count as usize);
            return Ok((paths, modes));
        }
        Err(anyhow!(
            "display topology changed repeatedly while QueryDisplayConfig buffers were allocated"
        ))
    }

    pub fn validate_extended_display_topology() -> DisplayTopologyValidation {
        let result = unsafe {
            SetDisplayConfig(
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                SDC_VALIDATE | SDC_TOPOLOGY_EXTEND,
            )
        };
        if result == ERROR_SUCCESS {
            DisplayTopologyValidation {
                supported: true,
                win32_error: None,
                issue: None,
            }
        } else {
            DisplayTopologyValidation {
                supported: false,
                win32_error: Some(result),
                issue: Some(format!(
                    "SetDisplayConfig extend validation failed with Win32 error {result}"
                )),
            }
        }
    }

    pub fn apply_extended_display_topology() -> anyhow::Result<()> {
        set_topology(SDC_APPLY | SDC_TOPOLOGY_EXTEND, "temporary extend")
    }

    pub fn restore_database_display_topology() -> anyhow::Result<()> {
        set_topology(
            SDC_APPLY | SDC_USE_DATABASE_CURRENT,
            "restore CCD database topology",
        )
    }

    fn set_topology(flags: u32, operation: &str) -> anyhow::Result<()> {
        let result = unsafe { SetDisplayConfig(0, std::ptr::null(), 0, std::ptr::null(), flags) };
        if result == ERROR_SUCCESS {
            Ok(())
        } else {
            bail!("SetDisplayConfig {operation} failed with Win32 error {result}")
        }
    }

    fn display_path_snapshot(
        path: &DISPLAYCONFIG_PATH_INFO,
        modes: &[DISPLAYCONFIG_MODE_INFO],
    ) -> anyhow::Result<DisplayPathSnapshot> {
        let source_name = source_name(path).context("read display source name")?;
        let (target_friendly_name, target_device_path) =
            target_name(path).context("read display target name")?;
        let denominator = path.targetInfo.refreshRate.Denominator;
        let refresh_hz = (denominator != 0)
            .then(|| path.targetInfo.refreshRate.Numerator as f64 / denominator as f64);

        Ok(DisplayPathSnapshot {
            source_name,
            target_friendly_name,
            target_device_path,
            adapter_low_part: path.targetInfo.adapterId.LowPart,
            adapter_high_part: path.targetInfo.adapterId.HighPart,
            source_id: path.sourceInfo.id,
            target_id: path.targetInfo.id,
            source_rect: source_rect(path, modes),
            active: path.flags & DISPLAYCONFIG_PATH_ACTIVE != 0,
            target_available: path.targetInfo.targetAvailable != 0,
            indirect_virtual: path.targetInfo.outputTechnology
                == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL,
            refresh_hz,
        })
    }

    fn source_rect(
        path: &DISPLAYCONFIG_PATH_INFO,
        modes: &[DISPLAYCONFIG_MODE_INFO],
    ) -> Option<DisplaySourceRect> {
        if path.flags & DISPLAYCONFIG_PATH_ACTIVE == 0 {
            return None;
        }
        let raw_index = unsafe { path.sourceInfo.Anonymous.modeInfoIdx };
        let mode_index = if path.flags & DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE != 0 {
            raw_index >> 16
        } else {
            raw_index
        };
        if mode_index == u32::MAX || mode_index == DISPLAYCONFIG_PATH_SOURCE_MODE_IDX_INVALID {
            return None;
        }
        let mode = modes.get(mode_index as usize)?;
        if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
            return None;
        }
        let source = unsafe { mode.Anonymous.sourceMode };
        Some(DisplaySourceRect {
            x: source.position.x,
            y: source.position.y,
            width: source.width,
            height: source.height,
        })
    }

    fn source_name(path: &DISPLAYCONFIG_PATH_INFO) -> anyhow::Result<Option<String>> {
        let mut info = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        let result = unsafe { DisplayConfigGetDeviceInfo(&mut info.header) };
        if result != ERROR_SUCCESS {
            bail!("DisplayConfigGetDeviceInfo(source) failed with Win32 error {result}");
        }
        Ok(utf16_string(&info.viewGdiDeviceName))
    }

    fn target_name(
        path: &DISPLAYCONFIG_PATH_INFO,
    ) -> anyhow::Result<(Option<String>, Option<String>)> {
        let mut info = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        let result = unsafe { DisplayConfigGetDeviceInfo(&mut info.header) };
        if result != ERROR_SUCCESS {
            bail!("DisplayConfigGetDeviceInfo(target) failed with Win32 error {result}");
        }
        Ok((
            utf16_string(&info.monitorFriendlyDeviceName),
            utf16_string(&info.monitorDevicePath),
        ))
    }

    fn utf16_string(value: &[u16]) -> Option<String> {
        let end = value
            .iter()
            .position(|character| *character == 0)
            .unwrap_or(value.len());
        let value = String::from_utf16_lossy(&value[..end]).trim().to_string();
        (!value.is_empty()).then_some(value)
    }
}

#[cfg(not(windows))]
mod platform {
    use anyhow::bail;

    use super::{DisplayTopologySnapshot, DisplayTopologyValidation};

    #[derive(Debug, Clone)]
    pub struct DisplayTopologyRestorePoint;

    impl DisplayTopologyRestorePoint {
        pub fn path_count(&self) -> usize {
            0
        }

        pub fn mode_count(&self) -> usize {
            0
        }
    }

    pub fn query_display_topology() -> anyhow::Result<DisplayTopologySnapshot> {
        bail!("Windows DisplayConfig is available only on Windows")
    }

    pub fn validate_extended_display_topology() -> DisplayTopologyValidation {
        DisplayTopologyValidation {
            supported: false,
            win32_error: None,
            issue: Some("Windows DisplayConfig is available only on Windows".to_string()),
        }
    }

    pub fn apply_extended_display_topology() -> anyhow::Result<()> {
        bail!("Windows DisplayConfig is available only on Windows")
    }

    pub fn restore_database_display_topology() -> anyhow::Result<()> {
        bail!("Windows DisplayConfig is available only on Windows")
    }

    pub fn capture_display_topology_restore_point() -> anyhow::Result<DisplayTopologyRestorePoint> {
        bail!("Windows DisplayConfig is available only on Windows")
    }

    pub fn restore_display_topology(
        _restore_point: &DisplayTopologyRestorePoint,
    ) -> anyhow::Result<()> {
        bail!("Windows DisplayConfig is available only on Windows")
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DisplayPathSnapshot, DisplaySourceRect, DisplayTopologySnapshot, DisplayTopologyValidation,
        build_display_topology_change_plan,
    };

    fn path(target_id: u32, active: bool, available: bool, name: &str) -> DisplayPathSnapshot {
        DisplayPathSnapshot {
            source_name: Some(format!(r"\\.\DISPLAY{}", target_id + 1)),
            target_friendly_name: Some(name.to_string()),
            target_device_path: None,
            adapter_low_part: 1,
            adapter_high_part: 0,
            source_id: target_id,
            target_id,
            source_rect: active.then_some(DisplaySourceRect {
                x: (target_id as i32) * 1920,
                y: 0,
                width: 1920,
                height: 1080,
            }),
            active,
            target_available: available,
            indirect_virtual: name.contains("Parsec"),
            refresh_hz: Some(60.0),
        }
    }

    #[test]
    fn snapshot_counts_unique_available_and_active_targets() {
        let snapshot = DisplayTopologySnapshot::from_paths(vec![
            path(0, true, true, "Internal Display"),
            path(1, false, true, "Parsec Virtual Display"),
            path(1, false, true, "Parsec Virtual Display"),
        ]);
        assert_eq!(snapshot.active_target_count, 1);
        assert_eq!(snapshot.available_target_count, 2);
        assert_eq!(snapshot.active_source_rect_count, 1);
        assert!(!snapshot.has_two_non_overlapping_source_rects);
        assert_eq!(snapshot.all_path_count, 3);
        assert_eq!(snapshot.paths.len(), 2);
        assert!(snapshot.parsec_target_available);
        assert!(!snapshot.parsec_target_active);
    }

    #[test]
    fn snapshot_prefers_active_source_path_regardless_of_query_order() {
        let mut inactive = path(1, false, true, "Parsec Virtual Display");
        inactive.source_name = Some(r"\\.\DISPLAY99".to_string());
        let active = path(1, true, true, "Parsec Virtual Display");

        let snapshot = DisplayTopologySnapshot::from_paths(vec![inactive, active.clone()]);

        assert_eq!(snapshot.paths, vec![active]);
        assert_eq!(snapshot.active_target_count, 1);
        assert_eq!(snapshot.active_source_rect_count, 1);
    }

    #[test]
    fn extend_plan_requires_two_available_targets_and_validation() {
        let ready = build_display_topology_change_plan(
            DisplayTopologySnapshot::from_paths(vec![
                path(0, true, true, "Internal Display"),
                path(1, false, true, "Parsec Virtual Display"),
            ]),
            DisplayTopologyValidation {
                supported: true,
                win32_error: None,
                issue: None,
            },
        );
        assert!(ready.ready_for_temporary_extend);
        assert_eq!(ready.apply_flags, ["SDC_APPLY", "SDC_TOPOLOGY_EXTEND"]);
        assert_eq!(
            ready.automatic_rollback_flags,
            [
                "SDC_APPLY",
                "SDC_USE_SUPPLIED_DISPLAY_CONFIG",
                "SDC_ALLOW_CHANGES",
                "SDC_VIRTUAL_MODE_AWARE"
            ]
        );

        let blocked = build_display_topology_change_plan(
            DisplayTopologySnapshot::from_paths(vec![path(0, true, true, "Internal Display")]),
            DisplayTopologyValidation {
                supported: false,
                win32_error: Some(1610),
                issue: Some("validation failed".to_string()),
            },
        );
        assert!(!blocked.ready_for_temporary_extend);
        assert_eq!(blocked.blockers.len(), 2);
    }

    #[test]
    fn already_extended_is_not_an_apply_candidate() {
        let plan = build_display_topology_change_plan(
            DisplayTopologySnapshot::from_paths(vec![
                path(0, true, true, "Internal Display"),
                path(1, true, true, "Parsec Virtual Display"),
            ]),
            DisplayTopologyValidation {
                supported: true,
                win32_error: None,
                issue: None,
            },
        );
        assert!(plan.already_extended);
        assert!(!plan.ready_for_temporary_extend);
    }

    #[test]
    fn cloned_active_targets_are_not_classified_as_extended() {
        let first = path(0, true, true, "Internal Display");
        let mut clone = path(1, true, true, "Parsec Virtual Display");
        clone.source_rect = first.source_rect.clone();
        let plan = build_display_topology_change_plan(
            DisplayTopologySnapshot::from_paths(vec![first, clone]),
            DisplayTopologyValidation {
                supported: true,
                win32_error: None,
                issue: None,
            },
        );
        assert!(!plan.already_extended);
        assert!(plan.ready_for_temporary_extend);
        assert_eq!(plan.snapshot.active_source_rect_count, 1);
        assert!(
            plan.warnings
                .iter()
                .any(|warning| warning.contains("clone/overlap"))
        );
    }
}
