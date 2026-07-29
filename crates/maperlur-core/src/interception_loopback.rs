use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::InterceptionMappingReport;

pub const INTERCEPTION_LOOPBACK_MIN_HOLD_MS: u32 = 250;
pub const INTERCEPTION_LOOPBACK_MAX_HOLD_MS: u32 = 10_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterceptionLoopbackPlan {
    pub schema_version: u32,
    pub dll_path: PathBuf,
    pub hold_ms: u32,
    pub device_numbers: Vec<usize>,
    pub recovery_path_confirmed: bool,
    pub ready_to_execute: bool,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub rollback_steps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterceptionLoopbackResult {
    pub schema_version: u32,
    pub requested_hold_ms: u32,
    pub elapsed_ms: u128,
    pub device_numbers: Vec<usize>,
    pub received_stroke_count: u64,
    pub reinjected_stroke_count: u64,
    pub suppressed_stroke_count: u64,
    pub dispatch_failure_count: u64,
    pub last_dispatch_error: Option<String>,
    pub rollback_attempted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterceptionStrokeDisposition {
    ReinjectOriginal,
    SuppressAfterDelivery,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterceptionLoopbackError {
    pub message: String,
}

impl std::fmt::Display for InterceptionLoopbackError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for InterceptionLoopbackError {}

pub fn build_interception_loopback_plan(
    mapping: &InterceptionMappingReport,
    dll_path: impl AsRef<Path>,
    hold_ms: u32,
    recovery_path_confirmed: bool,
) -> InterceptionLoopbackPlan {
    let path = dll_path.as_ref();
    build_interception_loopback_plan_from_parts(
        mapping,
        path,
        hold_ms,
        path.is_file(),
        recovery_path_confirmed,
    )
}

fn build_interception_loopback_plan_from_parts(
    mapping: &InterceptionMappingReport,
    dll_path: &Path,
    hold_ms: u32,
    dll_exists: bool,
    recovery_path_confirmed: bool,
) -> InterceptionLoopbackPlan {
    let mut blockers = Vec::new();
    if !mapping.ready_for_isolation_experiment {
        blockers.extend(
            mapping
                .blockers
                .iter()
                .map(|blocker| format!("Interception mapping blocked: {blocker}")),
        );
    }
    if !dll_path.is_absolute() {
        blockers.push(
            "Interception DLL path must be absolute to avoid search-path DLL hijacking."
                .to_string(),
        );
    }
    if !dll_exists {
        blockers.push(format!(
            "Interception DLL does not exist: {}.",
            dll_path.display()
        ));
    }
    if !(INTERCEPTION_LOOPBACK_MIN_HOLD_MS..=INTERCEPTION_LOOPBACK_MAX_HOLD_MS).contains(&hold_ms) {
        blockers.push(format!(
            "Loopback hold must be {}..={} ms.",
            INTERCEPTION_LOOPBACK_MIN_HOLD_MS, INTERCEPTION_LOOPBACK_MAX_HOLD_MS
        ));
    }

    let mut device_numbers = mapping
        .mappings
        .iter()
        .filter(|mapping| {
            mapping.matched_raw_input_device_id.is_some() && !mapping.assigned_seat_ids.is_empty()
        })
        .map(|mapping| mapping.interception_device_number)
        .collect::<Vec<_>>();
    device_numbers.sort_unstable();
    device_numbers.dedup();
    if device_numbers.len() < 4 {
        blockers.push(format!(
            "Loopback requires four uniquely mapped assigned keyboard/mouse devices; found {}.",
            device_numbers.len()
        ));
    }
    if device_numbers
        .iter()
        .any(|device| !(1..=20).contains(device))
    {
        blockers.push("Interception device numbers must be within 1..=20.".to_string());
    }
    if !recovery_path_confirmed {
        blockers.push("A recovery path must be explicitly confirmed: keep an unselected keyboard/mouse or a tested remote-administration session available during the loopback.".to_string());
    }

    InterceptionLoopbackPlan {
        schema_version: 1,
        dll_path: dll_path.to_path_buf(),
        hold_ms,
        device_numbers,
        recovery_path_confirmed,
        ready_to_execute: blockers.is_empty(),
        blockers,
        warnings: vec![
            "This experiment temporarily filters the selected physical keyboards/mice and immediately reinjects every received stroke; input loss or latency is still possible.".to_string(),
            "Interception creates a context for all 20 control devices even though the filter predicate selects only mapped seat devices.".to_string(),
            "The upstream project was last released in 2017, documents testing only through Windows 10, has dual-license constraints, and may be blocked by anti-cheat software.".to_string(),
            "Do not run this experiment without a recovery input path such as an unselected keyboard/mouse or remote administration session.".to_string(),
        ],
        rollback_steps: vec![
            "Set the selected-device filter to zero on normal exit or any loop error.".to_string(),
            "Destroy the Interception context so all driver handles and registered events are closed.".to_string(),
            "If the driver itself malfunctions after the process exits, use the upstream installer /uninstall procedure and reboot; never delete driver files manually.".to_string(),
        ],
    }
}

pub fn execute_interception_loopback(
    plan: &InterceptionLoopbackPlan,
) -> Result<InterceptionLoopbackResult, InterceptionLoopbackError> {
    if !plan.ready_to_execute {
        return Err(InterceptionLoopbackError {
            message: format!(
                "Interception loopback plan is blocked: {}",
                plan.blockers.join("; ")
            ),
        });
    }
    execute_interception_dispatch(plan, |_device, _stroke| {
        Ok(InterceptionStrokeDisposition::ReinjectOriginal)
    })
}

/// Receives selected Interception strokes for a short, pre-gated experiment.
/// A stroke is suppressed only when the callback explicitly confirms delivery.
/// Callback failures and panics fall back to reinjecting the original stroke.
pub fn execute_interception_dispatch<F>(
    plan: &InterceptionLoopbackPlan,
    dispatch: F,
) -> Result<InterceptionLoopbackResult, InterceptionLoopbackError>
where
    F: FnMut(usize, &[u8]) -> Result<InterceptionStrokeDisposition, String>,
{
    if !plan.ready_to_execute {
        return Err(InterceptionLoopbackError {
            message: format!(
                "Interception dispatch plan is blocked: {}",
                plan.blockers.join("; ")
            ),
        });
    }
    platform::execute_interception_dispatch(plan, dispatch)
}

#[cfg(windows)]
mod platform {
    use std::{
        ffi::{CStr, c_void},
        mem,
        path::Path,
        sync::atomic::{AtomicBool, AtomicU32, Ordering},
        time::{Duration, Instant},
    };

    use windows_sys::Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LoadLibraryW},
    };

    use super::{
        InterceptionLoopbackError, InterceptionLoopbackPlan, InterceptionLoopbackResult,
        InterceptionStrokeDisposition,
    };

    type Context = *mut c_void;
    type Predicate = unsafe extern "C" fn(i32) -> i32;
    type CreateContext = unsafe extern "C" fn() -> Context;
    type DestroyContext = unsafe extern "C" fn(Context);
    type SetFilter = unsafe extern "C" fn(Context, Predicate, u16);
    type WaitWithTimeout = unsafe extern "C" fn(Context, u32) -> i32;
    type Receive = unsafe extern "C" fn(Context, i32, *mut u8, u32) -> i32;
    type Send = unsafe extern "C" fn(Context, i32, *const u8, u32) -> i32;

    const FILTER_ALL: u16 = 0xffff;
    const STROKE_BUFFER_BYTES: usize = 32;
    static SELECTED_DEVICE_MASK: AtomicU32 = AtomicU32::new(0);
    static LOOPBACK_RUNNING: AtomicBool = AtomicBool::new(false);

    unsafe extern "C" fn selected_device(device: i32) -> i32 {
        if !(1..=20).contains(&device) {
            return 0;
        }
        let bit = 1u32 << (device as u32 - 1);
        i32::from(SELECTED_DEVICE_MASK.load(Ordering::Acquire) & bit != 0)
    }

    pub fn execute_interception_dispatch<F>(
        plan: &InterceptionLoopbackPlan,
        mut dispatch: F,
    ) -> Result<InterceptionLoopbackResult, InterceptionLoopbackError>
    where
        F: FnMut(usize, &[u8]) -> Result<InterceptionStrokeDisposition, String>,
    {
        if LOOPBACK_RUNNING.swap(true, Ordering::AcqRel) {
            return Err(error("another Interception loopback is already running"));
        }
        let _running_guard = RunningGuard;

        let mask = plan
            .device_numbers
            .iter()
            .fold(0u32, |mask, device| mask | (1u32 << (*device as u32 - 1)));
        SELECTED_DEVICE_MASK.store(mask, Ordering::Release);

        let api = LoadedApi::load(&plan.dll_path)?;
        let context = unsafe { (api.create_context)() };
        if context.is_null() {
            return Err(error(
                "interception_create_context returned null; the driver may be absent, incompatible, busy, or incomplete",
            ));
        }
        let context_guard = ContextGuard { context, api: &api };
        unsafe {
            (api.set_filter)(context, selected_device, FILTER_ALL);
        }

        let started = Instant::now();
        let deadline = started + Duration::from_millis(plan.hold_ms as u64);
        let mut received_stroke_count = 0u64;
        let mut reinjected_stroke_count = 0u64;
        let mut suppressed_stroke_count = 0u64;
        let mut dispatch_failure_count = 0u64;
        let mut last_dispatch_error = None;
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let wait_ms = remaining.as_millis().clamp(1, 25) as u32;
            let device = unsafe { (api.wait_with_timeout)(context, wait_ms) };
            if device == 0 {
                continue;
            }
            if !(1..=20).contains(&device) || mask & (1u32 << (device as u32 - 1)) == 0 {
                return Err(error(format!(
                    "Interception returned unexpected unselected device {device}"
                )));
            }
            let mut stroke = [0u8; STROKE_BUFFER_BYTES];
            let received = unsafe { (api.receive)(context, device, stroke.as_mut_ptr(), 1) };
            if received <= 0 {
                return Err(error(format!(
                    "interception_receive failed for device {device}"
                )));
            }
            received_stroke_count += received as u64;
            let stroke_len = if device <= 10 { 8 } else { 20 };
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                dispatch(device as usize, &stroke[..stroke_len])
            }));
            let disposition = match outcome {
                Ok(Ok(disposition)) => disposition,
                Ok(Err(dispatch_error)) => {
                    dispatch_failure_count += 1;
                    last_dispatch_error = Some(dispatch_error);
                    InterceptionStrokeDisposition::ReinjectOriginal
                }
                Err(_) => {
                    dispatch_failure_count += 1;
                    last_dispatch_error = Some("input dispatch callback panicked".to_string());
                    InterceptionStrokeDisposition::ReinjectOriginal
                }
            };
            if disposition == InterceptionStrokeDisposition::SuppressAfterDelivery {
                suppressed_stroke_count += received as u64;
            } else {
                let sent = unsafe { (api.send)(context, device, stroke.as_ptr(), received as u32) };
                if sent != received {
                    return Err(error(format!(
                        "interception_send reinjected {sent}/{received} stroke(s) for device {device}"
                    )));
                }
                reinjected_stroke_count += sent as u64;
            }
        }

        drop(context_guard);
        Ok(InterceptionLoopbackResult {
            schema_version: 1,
            requested_hold_ms: plan.hold_ms,
            elapsed_ms: started.elapsed().as_millis(),
            device_numbers: plan.device_numbers.clone(),
            received_stroke_count,
            reinjected_stroke_count,
            suppressed_stroke_count,
            dispatch_failure_count,
            last_dispatch_error,
            rollback_attempted: true,
        })
    }

    struct LoadedApi {
        module: HMODULE,
        create_context: CreateContext,
        destroy_context: DestroyContext,
        set_filter: SetFilter,
        wait_with_timeout: WaitWithTimeout,
        receive: Receive,
        send: Send,
    }

    impl LoadedApi {
        fn load(path: &Path) -> Result<Self, InterceptionLoopbackError> {
            let wide = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect::<Vec<_>>();
            let module = unsafe { LoadLibraryW(wide.as_ptr()) };
            if module.is_null() {
                return Err(error(format!(
                    "LoadLibraryW failed for {}: {}",
                    path.display(),
                    std::io::Error::last_os_error()
                )));
            }
            let module_guard = ModuleGuard(module);
            let loaded = unsafe {
                Self {
                    module,
                    create_context: symbol(module, c"interception_create_context")?,
                    destroy_context: symbol(module, c"interception_destroy_context")?,
                    set_filter: symbol(module, c"interception_set_filter")?,
                    wait_with_timeout: symbol(module, c"interception_wait_with_timeout")?,
                    receive: symbol(module, c"interception_receive")?,
                    send: symbol(module, c"interception_send")?,
                }
            };
            mem::forget(module_guard);
            Ok(loaded)
        }
    }

    impl Drop for LoadedApi {
        fn drop(&mut self) {
            unsafe {
                FreeLibrary(self.module);
            }
        }
    }

    struct ModuleGuard(HMODULE);

    impl Drop for ModuleGuard {
        fn drop(&mut self) {
            unsafe {
                FreeLibrary(self.0);
            }
        }
    }

    unsafe fn symbol<T: Copy>(
        module: HMODULE,
        name: &CStr,
    ) -> Result<T, InterceptionLoopbackError> {
        let Some(function) = (unsafe { GetProcAddress(module, name.as_ptr().cast()) }) else {
            return Err(error(format!(
                "Interception DLL export '{}' was not found",
                name.to_string_lossy()
            )));
        };
        if mem::size_of::<T>() != mem::size_of_val(&function) {
            return Err(error("Interception DLL function pointer size mismatch"));
        }
        Ok(unsafe { mem::transmute_copy(&function) })
    }

    struct ContextGuard<'a> {
        context: Context,
        api: &'a LoadedApi,
    }

    impl Drop for ContextGuard<'_> {
        fn drop(&mut self) {
            unsafe {
                (self.api.set_filter)(self.context, selected_device, 0);
                (self.api.destroy_context)(self.context);
            }
            SELECTED_DEVICE_MASK.store(0, Ordering::Release);
        }
    }

    struct RunningGuard;

    impl Drop for RunningGuard {
        fn drop(&mut self) {
            SELECTED_DEVICE_MASK.store(0, Ordering::Release);
            LOOPBACK_RUNNING.store(false, Ordering::Release);
        }
    }

    fn error(message: impl Into<String>) -> InterceptionLoopbackError {
        InterceptionLoopbackError {
            message: message.into(),
        }
    }

    use std::os::windows::ffi::OsStrExt;
}

#[cfg(not(windows))]
mod platform {
    use super::{
        InterceptionLoopbackError, InterceptionLoopbackPlan, InterceptionLoopbackResult,
        InterceptionStrokeDisposition,
    };

    pub fn execute_interception_dispatch<F>(
        _plan: &InterceptionLoopbackPlan,
        _dispatch: F,
    ) -> Result<InterceptionLoopbackResult, InterceptionLoopbackError>
    where
        F: FnMut(usize, &[u8]) -> Result<InterceptionStrokeDisposition, String>,
    {
        Err(InterceptionLoopbackError {
            message: "Interception loopback execution requires Windows.".to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        INTERCEPTION_LOOPBACK_MAX_HOLD_MS, InterceptionLoopbackPlan,
        build_interception_loopback_plan_from_parts, execute_interception_loopback,
    };
    use crate::{
        InterceptionDeviceKind, InterceptionDeviceMapping, InterceptionMappingReport,
        InterceptionMappingStatus,
    };

    fn mapping(ready: bool) -> InterceptionMappingReport {
        let mappings = [
            (1, InterceptionDeviceKind::Keyboard),
            (2, InterceptionDeviceKind::Keyboard),
            (11, InterceptionDeviceKind::Mouse),
            (12, InterceptionDeviceKind::Mouse),
        ]
        .into_iter()
        .map(|(device, kind)| InterceptionDeviceMapping {
            interception_device_number: device,
            kind,
            hardware_id: Some(format!("HID\\DEVICE_{device}")),
            status: InterceptionMappingStatus::Unique,
            raw_input_candidate_ids: vec![format!("raw-{device}")],
            matched_raw_input_device_id: Some(format!("raw-{device}")),
            assigned_seat_ids: vec![if device == 1 || device == 11 {
                "seat-1".to_string()
            } else {
                "seat-2".to_string()
            }],
        })
        .collect();
        InterceptionMappingReport {
            schema_version: 1,
            ready_for_isolation_experiment: ready,
            required_assigned_input_device_count: 4,
            uniquely_mapped_assigned_input_device_count: 4,
            mappings,
            unmapped_assigned_input_device_ids: Vec::new(),
            blockers: (!ready)
                .then(|| "mapping not ready".to_string())
                .into_iter()
                .collect(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn loopback_plan_requires_mapping_absolute_dll_and_short_hold() {
        let ready = build_interception_loopback_plan_from_parts(
            &mapping(true),
            std::path::Path::new(r"C:\Interception\interception.dll"),
            1_000,
            true,
            true,
        );
        assert!(ready.ready_to_execute);
        assert_eq!(ready.device_numbers, vec![1, 2, 11, 12]);

        let blocked = build_interception_loopback_plan_from_parts(
            &mapping(false),
            std::path::Path::new("interception.dll"),
            INTERCEPTION_LOOPBACK_MAX_HOLD_MS + 1,
            false,
            false,
        );
        assert!(!blocked.ready_to_execute);
        assert!(blocked.blockers.len() >= 4);
    }

    #[test]
    fn execute_refuses_blocked_plan_before_loading_a_dll() {
        let plan = InterceptionLoopbackPlan {
            schema_version: 1,
            dll_path: r"C:\missing\interception.dll".into(),
            hold_ms: 1_000,
            device_numbers: Vec::new(),
            recovery_path_confirmed: false,
            ready_to_execute: false,
            blockers: vec!["test blocker".to_string()],
            warnings: Vec::new(),
            rollback_steps: Vec::new(),
        };
        let error = execute_interception_loopback(&plan).expect_err("blocked plan");
        assert!(error.message.contains("test blocker"));
    }
}
