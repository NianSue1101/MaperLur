use std::{
    collections::{HashMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{self, Receiver, Sender},
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use eframe::egui::{self, Color32, RichText, ScrollArea, Stroke};
use maperlur_core::{
    DesktopLaunchRequest, DeviceInfo, DeviceKind, DeviceSnapshot, DisplayBounds,
    HIDHIDE_CONTROL_DEVICE, HidHideInstallHint, InputCaptureDeviceKind, InputCaptureEventOutcome,
    InputCaptureProgress, InputFilterSetupGuide, InputRoutingObservationReport,
    IsolationExperimentLog, IsolationTrack, ProjectConfig, RawInputEvent, RawInputEventKind,
    RawInputMonitorOptions, RdpLoginHostRoute, RdsCapabilityReport, SeatActivityTracker,
    SeatConfig, SeatInputStats, VirtualPointerMap, WindowsLocalUser, build_aster_readiness_report,
    build_aster_session_plan, build_hidhide_apply_plan, build_input_filter_plan,
    build_input_filter_setup_guide, build_input_routing_isolation_observation,
    build_isolation_plan, build_rdp_login_plan, build_rdp_login_plan_for_route, build_runtime_plan,
    build_session_host_launch_plan, default_config_path, default_experiment_log_dir,
    default_experiment_log_path, default_service_event_log_path, diagnose_rds_capability,
    enumerate_local_windows_users, evaluate_project_readiness, launch_on_desktop,
    launch_rdp_client_on_seat_display, load_isolation_experiment_log, load_project_config,
    load_service_event_log, prepare_aster_two_seats, probe_hidhide_control_device,
    probe_rdp_target, quick_setup_seat, rdp_login_display_bounds, ready_host_launch_candidates,
    run_gpu_probe, save_isolation_experiment_log, save_project_config, spawn_raw_input_listener,
    summarize_input_routing_observation,
};

mod gui_fonts;
mod gui_text;

use gui_text::{
    activity_age_label, aster_blocker_label, aster_setup_summary, aster_warning_label,
    display_bounds_label, format_optional_list, issue_label, quick_setup_summary,
};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 720.0])
            .with_min_inner_size([900.0, 580.0]),
        ..Default::default()
    };

    eframe::run_native(
        "MaperLur 座位管理器",
        options,
        Box::new(|cc| Ok(Box::new(MaperLurApp::new(cc)))),
    )
}

struct MaperLurApp {
    snapshot: DeviceSnapshot,
    config: ProjectConfig,
    selected_seat: usize,
    config_path: PathBuf,
    status: String,
    input_receiver: Receiver<RawInputEvent>,
    input_listener: Option<JoinHandle<anyhow::Result<()>>>,
    input_status: String,
    recent_input_events: VecDeque<SeatActivity>,
    recent_device_ids: VecDeque<String>,
    device_activity: HashMap<String, DeviceActivity>,
    latest_input_device_id: Option<String>,
    virtual_pointers: VirtualPointerMap,
    diagnostics_receiver: Receiver<DiagnosticMessage>,
    diagnostics_sender: Sender<DiagnosticMessage>,
    diagnostics_status: String,
    diagnostics_report: String,
    gpu_probe_running: bool,
    input_filter_broker_running: bool,
    activity_tracker: SeatActivityTracker,
    last_hotplug_rescan: Option<Instant>,
    pending_hotplug_rescan: bool,
    local_users: Vec<WindowsLocalUser>,
    input_capture: Option<InputCaptureProgress>,
    two_seat_capture: Option<TwoSeatCaptureState>,
    confirm_session_experiment: bool,
    rdp_host_route: RdpLoginHostRoute,
    rdp_target: String,
    rdp_port: String,
    rdp_user: String,
}

#[derive(Debug, Clone)]
struct SeatActivity {
    seat_name: String,
    summary: String,
    device_id: String,
    color: Color32,
}

#[derive(Debug, Clone)]
struct DeviceActivity {
    seen_at: Instant,
    summary: String,
}

#[derive(Debug, Clone)]
struct TwoSeatCaptureState {
    seat_indices: [usize; 2],
    current: usize,
}

impl TwoSeatCaptureState {
    fn new(seat_indices: [usize; 2]) -> Self {
        Self {
            seat_indices,
            current: 0,
        }
    }

    fn active_seat_index(&self) -> usize {
        self.seat_indices[self.current]
    }

    fn advance(&mut self) -> Option<usize> {
        if self.current + 1 >= self.seat_indices.len() {
            return None;
        }
        self.current += 1;
        Some(self.active_seat_index())
    }
}

#[derive(Debug, Clone)]
enum DiagnosticMessage {
    GpuProbeFinished(Result<String, String>),
    InputFilterBrokerFinished(Result<String, String>),
    InputBaselineCheckFinished(Result<String, String>),
}

impl MaperLurApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_style(&cc.egui_ctx);
        gui_fonts::install_chinese_fonts(&cc.egui_ctx);

        let config_path = default_config_path();
        let mut config = load_project_config(&config_path).unwrap_or_default();
        config.ensure_non_empty();

        let (snapshot, status) = match maperlur_core::scan_devices() {
            Ok(snapshot) => {
                let status = format!(
                    "就绪：{} 个输入设备，{} 个显示器",
                    snapshot.input_devices.len(),
                    snapshot.displays.len()
                );
                (snapshot, status)
            }
            Err(error) => (DeviceSnapshot::default(), format!("设备扫描失败：{error}")),
        };

        let (input_sender, input_receiver) = mpsc::channel();
        let input_listener =
            spawn_raw_input_listener(input_sender, RawInputMonitorOptions::default());
        let (diagnostics_sender, diagnostics_receiver) = mpsc::channel();
        let local_users = enumerate_local_windows_users();

        Self {
            snapshot,
            config,
            selected_seat: 0,
            config_path,
            status,
            input_receiver,
            input_listener: Some(input_listener),
            input_status: "实时输入监听已运行".to_string(),
            recent_input_events: VecDeque::with_capacity(64),
            recent_device_ids: VecDeque::with_capacity(12),
            device_activity: HashMap::new(),
            latest_input_device_id: None,
            virtual_pointers: VirtualPointerMap::default(),
            diagnostics_receiver,
            diagnostics_sender,
            diagnostics_status: "诊断已就绪".to_string(),
            diagnostics_report: String::new(),
            gpu_probe_running: false,
            input_filter_broker_running: false,
            activity_tracker: SeatActivityTracker::default(),
            last_hotplug_rescan: None,
            pending_hotplug_rescan: false,
            local_users,
            input_capture: None,
            two_seat_capture: None,
            confirm_session_experiment: false,
            rdp_host_route: RdpLoginHostRoute::LocalDiagnosedHost,
            rdp_target: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "localhost".to_string()),
            rdp_port: "3389".to_string(),
            rdp_user: String::new(),
        }
    }

    fn refresh_devices(&mut self) {
        match maperlur_core::scan_devices() {
            Ok(snapshot) => {
                self.status = format!(
                    "已刷新：{} 个输入设备，{} 个显示器",
                    snapshot.input_devices.len(),
                    snapshot.displays.len()
                );
                self.snapshot = snapshot;
            }
            Err(error) => {
                self.status = format!("设备扫描失败：{error}");
            }
        }
    }

    fn save(&mut self) {
        match save_project_config(&self.config_path, &self.config) {
            Ok(()) => {
                self.status = format!("已保存 {}", self.config_path.display());
            }
            Err(error) => {
                self.status = format!("保存失败：{error}");
            }
        }
    }

    fn quick_setup_selected_seat(&mut self) {
        let seat_name = self
            .config
            .seats
            .get(self.selected_seat)
            .map(|seat| seat.name.clone())
            .unwrap_or_else(|| "当前座位".to_string());

        match quick_setup_seat(
            &mut self.config,
            &self.snapshot,
            self.selected_seat,
            Some("notepad.exe"),
        ) {
            Ok(result) => {
                let summary = quick_setup_summary(&result);
                match save_project_config(&self.config_path, &self.config) {
                    Ok(()) => {
                        self.status = format!("已快速配置 {seat_name}：{summary}");
                    }
                    Err(error) => {
                        self.status = format!("已应用 {seat_name} 的快速配置，但保存失败：{error}");
                    }
                }
            }
            Err(error) => {
                self.status = format!("{seat_name} 快速配置失败：{error}");
            }
        }
    }

    fn prepare_aster_two_seats(&mut self) {
        match prepare_aster_two_seats(&mut self.config, &self.snapshot, Some("notepad.exe"), &[]) {
            Ok(result) => {
                let summary = aster_setup_summary(&result);
                let plan = build_aster_session_plan(&self.config, &self.snapshot);
                let readiness_summary = format_aster_readiness_brief(&plan);
                self.selected_seat = self.selected_seat.min(self.config.seats.len() - 1);
                match save_project_config(&self.config_path, &self.config) {
                    Ok(()) => {
                        self.status = "已准备 MaperLur 原生双座席配置".to_string();
                        self.diagnostics_report = format!(
                            "MaperLur 原生双座席准备\n{}\n\n{}\n\n下一步：给两个座位填写不同的 Windows 用户，然后点击“原生双座席计划”或“会话 dry-run”。",
                            summary, readiness_summary
                        );
                        self.diagnostics_status = "原生双座席准备完成".to_string();
                    }
                    Err(error) => {
                        self.status = format!("原生双座席已应用，但保存失败：{error}");
                        self.diagnostics_report = format!("{summary}\n\n{readiness_summary}");
                        self.diagnostics_status = "原生双座席保存失败".to_string();
                    }
                }
            }
            Err(error) => {
                self.status = format!("原生双座席准备失败：{error:#}");
                self.diagnostics_status = "原生双座席准备失败".to_string();
            }
        }
    }

    fn preview_aster_two_seats(&mut self) {
        let mut preview_config = self.config.clone();
        match prepare_aster_two_seats(
            &mut preview_config,
            &self.snapshot,
            Some("notepad.exe"),
            &[],
        ) {
            Ok(result) => {
                let summary = aster_setup_summary(&result);
                let plan = build_aster_session_plan(&preview_config, &self.snapshot);
                let readiness_summary = format_aster_readiness_brief(&plan);
                self.status = "原生双座席预演完成，未保存配置".to_string();
                self.diagnostics_report = format!(
                    "MaperLur 原生双座席预演（未保存）\n{}\n\n{}\n\n确认无误后再点击“准备双座位”保存配置。",
                    summary, readiness_summary
                );
                self.diagnostics_status = "原生双座席预演完成".to_string();
            }
            Err(error) => {
                self.status = format!("原生双座席预演失败：{error:#}");
                self.diagnostics_status = "原生双座席预演失败".to_string();
            }
        }
    }

    fn assign_latest_device_to_selected_seat(&mut self) {
        let Some(device_id) = self.latest_input_device_id.clone() else {
            self.status = "请先移动键盘或鼠标，再使用最新设备。".to_string();
            return;
        };
        let Some(device) = self
            .snapshot
            .input_devices
            .iter()
            .find(|device| device.id == device_id)
            .cloned()
        else {
            self.status = "最新输入设备已不在扫描列表中。".to_string();
            return;
        };

        self.config.assign_input_to(self.selected_seat, &device.id);
        self.status = format!(
            "已把最新的 {} 分配给 {}",
            device.kind.label().to_lowercase(),
            self.config.seats[self.selected_seat].name
        );
    }

    fn selected_seat_mut(&mut self) -> Option<&mut SeatConfig> {
        self.config.seats.get_mut(self.selected_seat)
    }

    fn open_selected_host(&mut self) {
        let Some(seat) = self.config.seats.get(self.selected_seat) else {
            self.status = "未选择座位".to_string();
            return;
        };

        let seat_id = seat.id.clone();
        let seat_name = seat.name.clone();
        let display_bounds = self.selected_display_bounds();
        if let Err(error) = save_project_config(&self.config_path, &self.config) {
            self.status = format!("打开主机窗口前保存失败：{error}");
            return;
        }

        match self.spawn_host(&seat_id, &self.config_path, display_bounds) {
            Ok(()) => {
                self.status = format!("已打开 {seat_name} 的主机窗口");
            }
            Err(error) => {
                self.status = error;
            }
        }
    }

    fn open_ready_hosts(&mut self) {
        let candidates = ready_host_launch_candidates(&self.config, &self.snapshot);
        if candidates.is_empty() {
            self.status = "没有可打开的就绪座位".to_string();
            return;
        }

        if let Err(error) = save_project_config(&self.config_path, &self.config) {
            self.status = format!("打开主机窗口前保存失败：{error}");
            return;
        }

        let mut opened = 0usize;
        let mut failures = Vec::new();
        for candidate in candidates {
            match self.spawn_host(
                &candidate.seat_id,
                &self.config_path,
                candidate.display_bounds,
            ) {
                Ok(()) => opened += 1,
                Err(error) => failures.push(format!("{}: {error}", candidate.seat_name)),
            }
        }

        if failures.is_empty() {
            self.status = format!("已打开 {opened} 个就绪主机窗口");
        } else {
            self.status = format!("已打开 {opened} 个；失败 {}", failures.join("; "));
        }
    }

    fn spawn_host(
        &self,
        seat_id: &str,
        config_path: &PathBuf,
        display_bounds: Option<DisplayBounds>,
    ) -> Result<(), String> {
        let Ok(current_exe) = std::env::current_exe() else {
            return Err("无法定位当前可执行文件".to_string());
        };

        let host_exe = current_exe.with_file_name("maperlur-seat-host.exe");
        let mut command = Command::new(&host_exe);
        command
            .arg("--seat")
            .arg(seat_id)
            .arg("--config")
            .arg(config_path);
        if let Some(bounds) = display_bounds {
            command
                .arg("--display-bounds")
                .arg(display_bounds_arg(bounds));
        }

        match command.spawn() {
            Ok(_) => Ok(()),
            Err(error) => Err(format!("无法打开 {}：{error}", host_exe.display())),
        }
    }

    fn selected_display_bounds(&self) -> Option<DisplayBounds> {
        let display_id = self
            .config
            .seats
            .get(self.selected_seat)?
            .display_id
            .as_ref()?;
        self.snapshot
            .displays
            .iter()
            .find(|display| &display.id == display_id)
            .and_then(|display| display.display_bounds)
    }

    fn drain_input_events(&mut self) {
        while let Ok(event) = self.input_receiver.try_recv() {
            if matches!(event.kind, RawInputEventKind::DeviceChange { .. }) {
                self.pending_hotplug_rescan = true;
            }
            let (seat_name, color) = self.seat_for_event(&event);
            self.track_device_activity(&event);
            self.apply_input_capture(&event);
            self.apply_event_to_virtual_pointer(&event);
            self.activity_tracker.apply_event(&self.config, &event);
            if self.recent_input_events.len() >= 64 {
                self.recent_input_events.pop_back();
            }
            self.recent_input_events.push_front(SeatActivity {
                seat_name,
                summary: event.summary(),
                device_id: event.device_id,
                color,
            });
        }

        if self
            .input_listener
            .as_ref()
            .is_some_and(|listener| listener.is_finished())
        {
            if let Some(listener) = self.input_listener.take() {
                self.input_status = match listener.join() {
                    Ok(Ok(())) => "实时输入监听已停止".to_string(),
                    Ok(Err(error)) => format!("实时输入监听失败：{error}"),
                    Err(_) => "实时输入监听线程异常".to_string(),
                };
            }
        }
    }

    /// Debounced hotplug rescan. When the Raw Input layer reports a device
    /// change, refresh the device snapshot so newly plugged keyboards, mice,
    /// displays, or audio endpoints appear without a manual Refresh click.
    fn handle_hotplug_rescan(&mut self) {
        if !self.pending_hotplug_rescan {
            return;
        }
        let due = self
            .last_hotplug_rescan
            .is_none_or(|instant| instant.elapsed() >= Duration::from_secs(2));
        if !due {
            return;
        }
        self.pending_hotplug_rescan = false;
        self.last_hotplug_rescan = Some(Instant::now());
        self.refresh_devices();
    }

    fn drain_diagnostics(&mut self) {
        while let Ok(message) = self.diagnostics_receiver.try_recv() {
            match message {
                DiagnosticMessage::GpuProbeFinished(Ok(report)) => {
                    self.diagnostics_report = report;
                    self.diagnostics_status = "GPU 探测完成".to_string();
                    self.gpu_probe_running = false;
                }
                DiagnosticMessage::GpuProbeFinished(Err(error)) => {
                    self.diagnostics_report = error;
                    self.diagnostics_status = "GPU 探测失败".to_string();
                    self.gpu_probe_running = false;
                }
                DiagnosticMessage::InputFilterBrokerFinished(Ok(report)) => {
                    self.diagnostics_report = report;
                    self.diagnostics_status = "输入过滤 broker 已完成".to_string();
                    self.input_filter_broker_running = false;
                }
                DiagnosticMessage::InputFilterBrokerFinished(Err(error)) => {
                    self.diagnostics_report = error;
                    self.diagnostics_status = "输入过滤 broker 失败".to_string();
                    self.input_filter_broker_running = false;
                }
                DiagnosticMessage::InputBaselineCheckFinished(Ok(report)) => {
                    self.diagnostics_report = report;
                    self.diagnostics_status = "输入隔离基线检查已完成".to_string();
                    self.input_filter_broker_running = false;
                }
                DiagnosticMessage::InputBaselineCheckFinished(Err(error)) => {
                    self.diagnostics_report = error;
                    self.diagnostics_status = "输入隔离基线检查失败".to_string();
                    self.input_filter_broker_running = false;
                }
            }
        }
    }

    fn run_desktop_probe(&mut self) {
        let request = DesktopLaunchRequest {
            desktop_name: format!("MaperLurGuiProbe-{}", std::process::id()),
            command_line: "cmd.exe /C exit 0".to_string(),
        };

        match launch_on_desktop(&request) {
            Ok(result) => {
                self.diagnostics_status = format!(
                    "桌面探测已启动 pid {} 于 {}",
                    result.process_id, result.desktop_name
                );
            }
            Err(error) => {
                self.diagnostics_status = format!("桌面探测失败：{error:#}");
            }
        }
    }

    fn run_gpu_probe(&mut self) {
        if self.gpu_probe_running {
            return;
        }

        self.gpu_probe_running = true;
        self.diagnostics_status = "GPU 探测运行中".to_string();
        let sender = self.diagnostics_sender.clone();
        std::thread::spawn(move || {
            let message = match run_gpu_probe() {
                Ok(report) => DiagnosticMessage::GpuProbeFinished(Ok(report.text)),
                Err(error) => DiagnosticMessage::GpuProbeFinished(Err(format!("{error:#}"))),
            };
            let _ = sender.send(message);
        });
    }

    fn run_input_filter_broker(&mut self, execute: bool) {
        if self.input_filter_broker_running {
            return;
        }

        self.input_filter_broker_running = true;
        self.diagnostics_status = if execute {
            "输入过滤隔离 10 秒运行中".to_string()
        } else {
            "输入过滤观察运行中".to_string()
        };
        let sender = self.diagnostics_sender.clone();
        let config_path = self.config_path.clone();
        std::thread::spawn(move || {
            let message = run_input_filter_broker_command(config_path, execute)
                .map_err(|error| format!("{error:#}"));
            let _ = sender.send(DiagnosticMessage::InputFilterBrokerFinished(message));
        });
    }

    fn run_input_baseline_check(&mut self) {
        if self.input_filter_broker_running {
            return;
        }
        if let Err(error) = save_project_config(&self.config_path, &self.config) {
            self.diagnostics_status = "输入隔离基线检查失败".to_string();
            self.diagnostics_report = format!("保存配置失败：{error:#}");
            return;
        }

        self.input_filter_broker_running = true;
        self.diagnostics_status = "输入隔离基线检查运行中".to_string();
        self.diagnostics_report =
            "正在生成隔离向导并运行 dry-run 输入路由观察。请触发两套键盘和鼠标。".to_string();
        let sender = self.diagnostics_sender.clone();
        let config_path = self.config_path.clone();
        std::thread::spawn(move || {
            let message =
                run_input_baseline_check_command(config_path).map_err(|error| format!("{error:#}"));
            let _ = sender.send(DiagnosticMessage::InputBaselineCheckFinished(message));
        });
    }

    fn show_runtime_plan(&mut self) {
        let plan = build_runtime_plan(&self.config, &self.snapshot);
        let mut report = format!(
            "{}\nReady seats: {}/{}\n\nComponents:\n",
            plan.phase,
            plan.ready_seat_count(),
            plan.seats.len()
        );
        for component in &plan.components {
            report.push_str(&format!(
                "- {} [{}]\n  {}\n",
                component.name,
                component.status.label(),
                component.detail
            ));
        }
        report.push_str("\nSeats:\n");
        for seat in &plan.seats {
            report.push_str(&format!(
                "- {} ({}) enabled={} ready={} launchable={}\n",
                seat.seat_name, seat.seat_id, seat.enabled, seat.ready, seat.launchable
            ));
            for issue in &seat.issues {
                report.push_str(&format!("  - {issue}\n"));
            }
        }
        self.diagnostics_report = report;
        self.diagnostics_status = "运行计划已生成".to_string();
    }

    fn show_isolation_plan(&mut self) {
        let plan = build_isolation_plan(&self.config, &self.snapshot);
        let mut report = format!(
            "{}\nReady seats for experiments: {}\n\n",
            plan.phase, plan.ready_seats
        );
        for track in &plan.tracks {
            report.push_str(&format!(
                "- {} [{}]\n  support: {}\n  next: {}\n  risk: {}\n",
                track.track.label(),
                track.status.label(),
                track.current_support,
                track.next_step,
                track.risk
            ));
        }
        self.diagnostics_report = report;
        self.diagnostics_status = "隔离计划已生成".to_string();
    }

    fn show_input_filter_plan(&mut self) {
        let plan = build_input_filter_plan(&self.config, &self.snapshot);
        let mut report = format!(
            "底层输入过滤计划\n可执行：{}\n输入就绪座位：{}\n支持后端：{}\nMaperLurInputFilter：{}\nHidHide：{}\nInterception：{}\n\n",
            if plan.enforceable { "是" } else { "否" },
            plan.input_ready_seat_count,
            plan.backend
                .supported_backend_detected
                .as_deref()
                .unwrap_or("<none>"),
            plan.backend
                .maperlur_filter_service_state
                .as_deref()
                .unwrap_or("<未安装>"),
            plan.backend
                .hidhide_service_state
                .as_deref()
                .unwrap_or("<未安装>"),
            plan.backend
                .interception_service_state
                .as_deref()
                .unwrap_or("<未安装>")
        );

        if let Some(error) = &plan.backend.probe_error {
            report.push_str(&format!("后端探测错误：{error}\n\n"));
        }

        report.push_str("座位过滤策略：\n");
        for policy in &plan.seat_policies {
            report.push_str(&format!(
                "- {} ({}) ready={} 键盘={} 鼠标={} HID={} 允许设备={}\n",
                policy.seat_name,
                policy.seat_id,
                if policy.ready_for_filtering {
                    "是"
                } else {
                    "否"
                },
                policy.keyboard_count,
                policy.mouse_count,
                policy.hid_count,
                policy.allowed_device_ids.len()
            ));
            if let Some(issue) = &policy.issue {
                report.push_str(&format!("  问题：{issue}\n"));
            }
        }

        report.push_str(&format!(
            "\n未分配输入设备：{}\n冲突输入设备：{}\n",
            plan.unassigned_input_device_ids.len(),
            format_optional_list(&plan.conflicting_input_device_ids)
        ));

        if !plan.blockers.is_empty() {
            report.push_str("\n阻塞项：\n");
            for blocker in &plan.blockers {
                report.push_str(&format!("- {blocker}\n"));
            }
        }
        if !plan.warnings.is_empty() {
            report.push_str("\n警告：\n");
            for warning in &plan.warnings {
                report.push_str(&format!("- {}\n", shorten(warning, 180)));
            }
        }
        report.push_str("\n下一步：\n");
        for step in &plan.next_steps {
            report.push_str(&format!("- {step}\n"));
        }

        self.diagnostics_report = report;
        self.diagnostics_status = "输入过滤计划已生成".to_string();
    }

    fn show_input_filter_apply_dry_run(&mut self) {
        let plan = build_input_filter_plan(&self.config, &self.snapshot);
        let document = plan.to_policy_document("hidhide");
        let apply_plan = build_hidhide_apply_plan(&document, "maperlur-service.exe");
        let mut report = format!(
            "HidHide 输入过滤 dry-run\n可应用：{}\n所有者进程：{}\n控制设备：{}\n已转换设备：{}\n跳过设备：{}\n\n",
            if apply_plan.can_apply { "是" } else { "否" },
            apply_plan.owner_process,
            apply_plan.control_device.as_deref().unwrap_or("<none>"),
            apply_plan.translated_device_count,
            format_optional_list(&apply_plan.skipped_device_ids)
        );

        if !apply_plan.blockers.is_empty() {
            report.push_str("阻塞项：\n");
            for blocker in &apply_plan.blockers {
                report.push_str(&format!("- {blocker}\n"));
            }
            report.push('\n');
        }
        if !apply_plan.warnings.is_empty() {
            report.push_str("警告：\n");
            for warning in &apply_plan.warnings {
                report.push_str(&format!("- {}\n", shorten(warning, 180)));
            }
            report.push('\n');
        }

        report.push_str("dry-run 操作：\n");
        for operation in &apply_plan.operations {
            report.push_str(&format!(
                "- {:?}: {}\n  {}\n",
                operation.kind,
                operation
                    .source_device_id
                    .as_deref()
                    .map(|source| format!("{} <= {}", operation.target, source))
                    .unwrap_or_else(|| operation.target.clone()),
                operation.detail
            ));
        }

        report.push_str("\n下一步：\n");
        for step in &apply_plan.next_steps {
            report.push_str(&format!("- {step}\n"));
        }

        self.diagnostics_report = report;
        self.diagnostics_status = "输入过滤 dry-run 已生成".to_string();
    }

    fn show_input_filter_setup_guide(&mut self) {
        let guide =
            build_input_filter_setup_guide(&self.config, &self.snapshot, "maperlur-service.exe");
        let mut report = format!(
            "输入隔离向导\n可执行短时隔离：{}\n已就绪座席：{}\n后端：{}\n可转换设备：{}\n跳过设备：{}\n\n",
            if guide.ready_to_execute { "是" } else { "否" },
            guide.ready_seat_count,
            guide.backend.as_deref().unwrap_or("<none>"),
            guide.translated_device_count,
            format_optional_list(&guide.skipped_device_ids)
        );

        report.push_str("准备阶段：\n");
        for stage in &guide.stages {
            report.push_str(&format!(
                "- {} {}\n  {}\n",
                if stage.ready { "[通过]" } else { "[阻断]" },
                stage.summary,
                stage.detail
            ));
            if let Some(action) = &stage.action {
                report.push_str(&format!("  下一步：{action}\n"));
            }
        }

        if guide.hidhide_install_hint.needed {
            report.push_str("\nHidHide 安装提示：\n");
            report.push_str(&format!(
                "- winget：{}\n",
                guide.hidhide_install_hint.winget_install_command
            ));
            report.push_str(&format!(
                "- 官方下载：{}\n",
                guide.hidhide_install_hint.official_releases_url
            ));
            report.push_str(&format!(
                "- 文档：{}\n",
                guide.hidhide_install_hint.developer_docs_url
            ));
            for note in &guide.hidhide_install_hint.notes {
                report.push_str(&format!("- {note}\n"));
            }
        }

        if !guide.blockers.is_empty() {
            report.push_str("\n阻断项：\n");
            for blocker in &guide.blockers {
                report.push_str(&format!("- {blocker}\n"));
            }
        }
        if !guide.warnings.is_empty() {
            report.push_str("\n警告：\n");
            for warning in &guide.warnings {
                report.push_str(&format!("- {}\n", shorten(warning, 180)));
            }
        }
        append_recommended_input_action(&mut report, &guide.recommended_next_action);
        if !guide.next_actions.is_empty() {
            report.push_str("\n建议动作：\n");
            for action in &guide.next_actions {
                report.push_str(&format!("- {action}\n"));
            }
        }

        self.diagnostics_report = report;
        self.diagnostics_status = "输入隔离向导已生成".to_string();
    }

    fn show_hidhide_status(&mut self) {
        let plan = build_input_filter_plan(&self.config, &self.snapshot);
        let guide =
            build_input_filter_setup_guide(&self.config, &self.snapshot, "maperlur-service.exe");
        let control_probe = probe_hidhide_control_device();
        let mut report = format!(
            "HidHide 检测\n控制设备：{}\n控制设备可打开：{}\n支持后端：{}\nHidHide 服务：{}\n需要安装：{}\n可执行短时隔离：{}\n输入就绪座位：{}\n\n",
            HIDHIDE_CONTROL_DEVICE,
            if control_probe.openable { "是" } else { "否" },
            plan.backend
                .supported_backend_detected
                .as_deref()
                .unwrap_or("<none>"),
            plan.backend
                .hidhide_service_state
                .as_deref()
                .unwrap_or("<未安装>"),
            if guide.hidhide_install_hint.needed {
                "是"
            } else {
                "否"
            },
            if guide.ready_to_execute { "是" } else { "否" },
            guide.ready_seat_count
        );

        if let Some(error) = &control_probe.error {
            report.push_str(&format!("控制设备错误：{error}\n\n"));
        }
        if let Some(error) = &plan.backend.probe_error {
            report.push_str(&format!("探测错误：{error}\n\n"));
        }
        if guide.hidhide_install_hint.needed {
            report.push_str("安装命令：\n");
            report.push_str(&format!(
                "{}\n",
                guide.hidhide_install_hint.winget_install_command
            ));
            report.push_str(&format!(
                "官方下载：{}\n文档：{}\n",
                guide.hidhide_install_hint.official_releases_url,
                guide.hidhide_install_hint.developer_docs_url
            ));
            report.push_str("安装后如有提示请重启，然后重新点击“检测HidHide”或“基线检查”。\n");
        }
        if !guide.blockers.is_empty() {
            report.push_str("\n阻塞项：\n");
            for blocker in &guide.blockers {
                report.push_str(&format!("- {blocker}\n"));
            }
        }
        append_recommended_input_action(&mut report, &guide.recommended_next_action);
        if !guide.next_actions.is_empty() {
            report.push_str("\n下一步：\n");
            for action in &guide.next_actions {
                report.push_str(&format!("- {action}\n"));
            }
        }

        self.diagnostics_report = report;
        self.diagnostics_status = "HidHide 检测已完成".to_string();
    }

    fn open_hidhide_releases(&mut self) {
        let hint = HidHideInstallHint::for_backend_missing(true);
        match open_url_in_default_browser(&hint.official_releases_url) {
            Ok(()) => {
                self.diagnostics_status = "Opened HidHide releases".to_string();
                self.diagnostics_report = format!(
                    "HidHide official releases page was opened.\n\nReleases: {}\nDocs: {}\n\nImportant: HidHide's official FAQ says it cannot hide keyboards or mice. This download is only for supported controller/HID research, not MaperLur keyboard/mouse seat isolation.",
                    hint.official_releases_url, hint.developer_docs_url
                );
            }
            Err(error) => {
                self.diagnostics_status = "Failed to open HidHide releases".to_string();
                self.diagnostics_report = format!("{error:#}");
            }
        }
    }

    fn start_hidhide_winget_install(&mut self) {
        let hint = HidHideInstallHint::for_backend_missing(true);
        match spawn_hidhide_winget_install_window(&hint) {
            Ok(()) => {
                self.diagnostics_status = "Started HidHide winget installer".to_string();
                self.diagnostics_report = format!(
                    "A visible PowerShell window was opened for HidHide installation.\n\nCommand: {}\n\nThis is an explicit controller/HID research action. HidHide's official FAQ says it cannot hide keyboards or mice, so this does not enable MaperLur keyboard/mouse seat isolation.",
                    hint.winget_install_command
                );
            }
            Err(error) => {
                self.diagnostics_status = "Failed to start HidHide winget installer".to_string();
                self.diagnostics_report = format!("{error:#}");
            }
        }
    }

    fn show_aster_plan(&mut self) {
        let plan = build_aster_session_plan(&self.config, &self.snapshot);
        let readiness = build_aster_readiness_report(&plan);
        let mut report = format!(
            "MaperLur 原生双座席会话计划\n阶段进度：{}/{}\n可做会话 dry-run：{}\n可做启动器实验：{}\n显示器：{}\n就绪座位：{}\n已配置 Windows 用户：{}\n已登录用户：{}\n活跃/已连接用户：{}\n已匹配会话的配置用户：{}\n缺少会话的配置用户：{}\n会话探测来源：{}\n当前用户：{}\n实验就绪：{}\n\n",
            readiness.completed_stage_count,
            readiness.total_stage_count,
            if readiness.ready_for_session_host_dry_run {
                "是"
            } else {
                "否"
            },
            if readiness.ready_for_launcher_experiment {
                "是"
            } else {
                "否"
            },
            plan.display_count,
            plan.ready_seat_count,
            format_optional_list(&plan.configured_windows_users),
            format_optional_list(&plan.logged_on_users),
            format_optional_list(&plan.interactive_users),
            format_optional_list(&plan.configured_users_with_sessions),
            format_optional_list(&plan.configured_users_missing_sessions),
            plan.session_probe_source,
            plan.current_user.as_deref().unwrap_or("<unknown>"),
            if plan.can_experiment() { "是" } else { "否" }
        );

        if let Some(action) = &readiness.recommended_next_action {
            report.push_str("推荐下一步：\n");
            report.push_str(&format!("- {}：{}\n", action.title, action.detail));
            if let Some(command) = &action.command {
                report.push_str(&format!("  命令：{command}\n"));
            }
            report.push('\n');
        }

        report.push_str("准备阶段：\n");
        for stage in &readiness.stages {
            report.push_str(&format!(
                "- {} {}\n  {}\n",
                if stage.ready { "[通过]" } else { "[阻断]" },
                stage.summary,
                stage.detail
            ));
            for blocker in &stage.blockers {
                report.push_str(&format!("  阻塞：{}\n", aster_blocker_label(blocker)));
            }
            for warning in &stage.warnings {
                report.push_str(&format!("  警告：{}\n", aster_warning_label(warning)));
            }
            if let Some(action) = &stage.next_action {
                report.push_str(&format!("  下一步：{action}\n"));
            }
        }
        report.push('\n');

        if let Some(topology) = &plan.display_topology {
            report.push_str(&format!(
                "显示拓扑：可用显示矩形 {} / 显示器 {}\n无边界显示器：{}\n无效边界显示器：{}\n",
                topology.usable_display_count,
                plan.display_count,
                format_optional_list(&topology.displays_without_bounds),
                format_optional_list(&topology.displays_with_invalid_bounds)
            ));
            for binding in &topology.seat_display_bindings {
                report.push_str(&format!(
                    "- {} ({}) display={} bounds={} ready={}\n",
                    binding.seat_name,
                    binding.seat_id,
                    binding.display_id.as_deref().unwrap_or("<none>"),
                    binding
                        .display_bounds
                        .map(display_bounds_arg)
                        .as_deref()
                        .unwrap_or("<none>"),
                    if binding.ready_for_aster_display {
                        "是"
                    } else {
                        "否"
                    }
                ));
                if let Some(issue) = &binding.issue {
                    report.push_str(&format!("  问题：{issue}\n"));
                }
            }
            report.push('\n');
        }

        if let Some(rds) = &plan.rds_capability {
            report.push_str(&format!(
                "RDS/会话预检：{}\nTermService：{}\n远程桌面连接：{}\nRDP 端口：{}\nRDP 监听：{}\n防火墙放行：{}\nWindows：{} edition={} build={}\n\n",
                if rds.can_attempt_session_launch() {
                    "可继续"
                } else {
                    "有阻塞"
                },
                rds.term_service_state.as_deref().unwrap_or("<unknown>"),
                match rds.remote_desktop_connections_allowed {
                    Some(true) => "允许",
                    Some(false) => "禁用",
                    None => "<unknown>",
                },
                rds.rdp_tcp_port
                    .map(|port| port.to_string())
                    .as_deref()
                    .unwrap_or("<unknown>"),
                match rds.rdp_tcp_listener_active {
                    Some(true) => "是",
                    Some(false) => "否",
                    None => "<unknown>",
                },
                match rds.firewall_allows_rdp_tcp {
                    Some(true) => "是",
                    Some(false) => "否",
                    None => "<unknown>",
                },
                rds.os_product_name.as_deref().unwrap_or("<unknown>"),
                rds.edition_id.as_deref().unwrap_or("<unknown>"),
                rds.current_build.as_deref().unwrap_or("<unknown>")
            ));
        }
        if let Some(access) = &plan.user_login_access
            && (!access.users.is_empty() || access.group_probe_error.is_some())
        {
            report.push_str("已配置用户权限：\n");
            if let Some(error) = &access.group_probe_error {
                report.push_str(&format!("  组成员查询失败：{error}\n"));
            }
            for user in &access.users {
                report.push_str(&format!(
                    "- {} 本机启用={} 管理员={} 远程桌面用户={} 可 RDP 登录={}\n",
                    user.configured_user,
                    format_optional_bool_zh(user.local_user_enabled),
                    format_optional_bool_zh(user.administrator),
                    format_optional_bool_zh(user.remote_desktop_user),
                    format_optional_bool_zh(user.can_remote_desktop_logon)
                ));
                if let Some(issue) = &user.issue {
                    report.push_str(&format!(
                        "  问题：{}\n",
                        aster_warning_label(&format!("Windows user access warning: {issue}"))
                    ));
                }
            }
            report.push('\n');
        }

        if !plan.blockers.is_empty() {
            report.push_str("阻塞项：\n");
            for blocker in &plan.blockers {
                report.push_str(&format!("- {}\n", aster_blocker_label(blocker)));
            }
            report.push('\n');
        }
        if !plan.warnings.is_empty() {
            report.push_str("警告：\n");
            for warning in &plan.warnings {
                report.push_str(&format!("- {}\n", aster_warning_label(warning)));
            }
            report.push('\n');
        }

        report.push_str("下一步：\n");
        for step in &plan.next_steps {
            report.push_str(&format!("- {step}\n"));
        }

        if !plan.windows_sessions.is_empty() {
            report.push_str("\nWindows 会话：\n");
            for session in &plan.windows_sessions {
                report.push_str(&format!(
                    "- id={} state={} station={} user={}\n",
                    session.session_id,
                    session.state.label(),
                    session.station_name.as_deref().unwrap_or("<none>"),
                    session.qualified_user().as_deref().unwrap_or("<none>")
                ));
            }
        }

        if !plan.seat_session_bindings.is_empty() {
            report.push_str("\n座位会话绑定：\n");
            for binding in &plan.seat_session_bindings {
                report.push_str(&format!(
                    "- {} ({}) user={} session={} state={} station={} process-launch-ready={} interactive-workplace-ready={}\n",
                    binding.seat_name,
                    binding.seat_id,
                    binding
                        .configured_windows_user
                        .as_deref()
                        .unwrap_or("<none>"),
                    binding
                        .session_id
                        .map(|id| id.to_string())
                        .as_deref()
                        .unwrap_or("<none>"),
                    binding.session_state.as_deref().unwrap_or("<none>"),
                    binding.station_name.as_deref().unwrap_or("<none>"),
                    if binding.ready_for_process_launch {
                        "是"
                    } else {
                        "否"
                    },
                    if binding.ready_for_interactive_workplace {
                        "是"
                    } else {
                        "否"
                    }
                ));
                if let Some(issue) = &binding.issue {
                    report.push_str(&format!("  问题：{issue}\n"));
                }
            }
        }

        if let Some(raw) = plan.raw_query_user.as_deref() {
            report.push_str("\nquery user 原始输出：\n");
            report.push_str(raw);
        }

        self.diagnostics_report = report;
        self.diagnostics_status = "原生双座席计划已生成".to_string();
    }

    fn show_aster_guide(&mut self) {
        let plan = build_aster_session_plan(&self.config, &self.snapshot);
        let mut report = format!(
            "MaperLur 原生双座席体验向导\n配置文件：{}\n\n当前状态：\n- 显示器：{} / 需要至少 2\n- 就绪座位：{} / 需要至少 2\n- 已配置 Windows 用户：{}\n- 已登录用户会话：{}\n- 可交互用户会话：{}\n- 体验就绪：{}\n\n",
            self.config_path.display(),
            plan.display_count,
            plan.ready_seat_count,
            format_optional_list(&plan.configured_windows_users),
            format_optional_list(&plan.logged_on_users),
            format_optional_list(&plan.interactive_users),
            if plan.can_experiment() { "是" } else { "否" },
        );

        if let Some(topology) = &plan.display_topology {
            report.push_str(&format!(
                "- 可用显示矩形：{} / 需要至少 2\n\n",
                topology.usable_display_count
            ));
        }

        if let Some(rds) = &plan.rds_capability {
            report.push_str(&format!(
                "- RDS/会话预检：{}，TermService={}，远程桌面={}，端口={}，监听={}，防火墙={}\n\n",
                if rds.can_attempt_session_launch() {
                    "可继续"
                } else {
                    "有阻塞"
                },
                rds.term_service_state.as_deref().unwrap_or("<unknown>"),
                match rds.remote_desktop_connections_allowed {
                    Some(true) => "允许",
                    Some(false) => "禁用",
                    None => "<unknown>",
                },
                rds.rdp_tcp_port
                    .map(|port| port.to_string())
                    .as_deref()
                    .unwrap_or("<unknown>"),
                match rds.rdp_tcp_listener_active {
                    Some(true) => "是",
                    Some(false) => "否",
                    None => "<unknown>",
                },
                match rds.firewall_allows_rdp_tcp {
                    Some(true) => "允许",
                    Some(false) => "未放行",
                    None => "<unknown>",
                },
            ));
        }
        if let Some(access) = &plan.user_login_access
            && (!access.users.is_empty() || access.group_probe_error.is_some())
        {
            report.push_str("- 已配置用户权限：\n");
            if let Some(error) = &access.group_probe_error {
                report.push_str(&format!("  - 组成员查询失败：{error}\n"));
            }
            for user in &access.users {
                report.push_str(&format!(
                    "  - {}：本机启用={} 管理员={} 远程桌面用户={} 可 RDP 登录={}\n",
                    user.configured_user,
                    format_optional_bool_zh(user.local_user_enabled),
                    format_optional_bool_zh(user.administrator),
                    format_optional_bool_zh(user.remote_desktop_user),
                    format_optional_bool_zh(user.can_remote_desktop_logon)
                ));
            }
            report.push('\n');
        }

        if !plan.blockers.is_empty() {
            report.push_str("当前阻塞项：\n");
            for blocker in &plan.blockers {
                report.push_str(&format!("- {}\n", aster_blocker_label(blocker)));
            }
            report.push('\n');
        }
        if !plan.warnings.is_empty() {
            report.push_str("当前警告：\n");
            for warning in &plan.warnings {
                report.push_str(&format!("- {}\n", aster_warning_label(warning)));
            }
            report.push('\n');
        }

        report.push_str(
            "建议操作顺序：\n\
1. 接入第二块显示器，并在 Windows 显示设置里扩展桌面。\n\
2. 准备第二套键盘、鼠标、音频输出，并在 MaperLur GUI 中分配到 Seat 2。\n\
3. 给两个座位分别填写不同的 Windows 用户，例如 DESKTOP\\alice 和 DESKTOP\\bob。\n\
4. 让第二个 Windows 用户产生真实登录会话；当前路线要求是系统策略允许的 RDS/multi-session 或 VM/远程会话路径。\n\
5. 点击“原生双座席计划”反复预检，直到没有阻塞项。\n\
6. 点击“会话 dry-run”，确认每个座位都匹配到正确用户会话。\n\
7. 用管理员 PowerShell 执行 install-session-launcher --dry-run，确认服务命令后再安装并 start-session-launcher。\n\
8. 点击“服务事件”查看启动结果和错误。\n\n",
        );

        if !plan.seat_session_bindings.is_empty() {
            report.push_str("座位到 Windows 会话绑定：\n");
            for binding in &plan.seat_session_bindings {
                report.push_str(&format!(
                    "- {}：user={} session={} process-launch-ready={} interactive-workplace-ready={}\n",
                    binding.seat_name,
                    binding
                        .configured_windows_user
                        .as_deref()
                        .unwrap_or("<未配置>"),
                    binding
                        .session_id
                        .map(|id| id.to_string())
                        .as_deref()
                        .unwrap_or("<未匹配>"),
                    if binding.ready_for_process_launch {
                        "是"
                    } else {
                        "否"
                    },
                    if binding.ready_for_interactive_workplace {
                        "是"
                    } else {
                        "否"
                    }
                ));
            }
        }

        self.diagnostics_report = report;
        self.diagnostics_status = "原生双座席向导已生成".to_string();
    }

    fn show_session_launch_dry_run(&mut self) {
        let Ok(current_exe) = std::env::current_exe() else {
            self.diagnostics_report = "无法定位当前可执行文件。".to_string();
            self.diagnostics_status = "会话 dry-run 失败".to_string();
            return;
        };
        let host_exe = current_exe.with_file_name("maperlur-seat-host.exe");
        let launch_plan = build_session_host_launch_plan(
            &self.config,
            &self.snapshot,
            &host_exe,
            &self.config_path,
            "winsta0\\default",
        );
        let mut report = format!(
            "会话启动 dry-run\n座位主机：{}\n配置文件：{}\n\n",
            host_exe.display(),
            self.config_path.display()
        );

        if launch_plan.candidates.is_empty() {
            report.push_str("当前没有可启动的座位/会话候选。\n\n");
            if !launch_plan.blockers.is_empty() {
                report.push_str("阻塞项：\n");
                for blocker in &launch_plan.blockers {
                    report.push_str(&format!("- {}\n", aster_blocker_label(blocker)));
                }
            }
            if !launch_plan.warnings.is_empty() {
                report.push_str("警告：\n");
                for warning in &launch_plan.warnings {
                    report.push_str(&format!("- {}\n", aster_warning_label(warning)));
                }
            }
        } else {
            report.push_str("候选：\n");
            for candidate in &launch_plan.candidates {
                report.push_str(&format!(
                    "- {} ({}) user={} session={} station={}\n  command: {}\n",
                    candidate.seat_name,
                    candidate.seat_id,
                    candidate.windows_user,
                    candidate.session_id,
                    candidate.station_name.as_deref().unwrap_or("<none>"),
                    candidate.command_line
                ));
                if let Some(bounds) = candidate.display_bounds {
                    report.push_str(&format!("  display: {}\n", display_bounds_arg(bounds)));
                }
            }
            report.push_str(
                "\n真正启动需要管理员 PowerShell 安装并启动 LocalSystem 会话启动器：\n\
cargo run -p maperlur-service -- install-session-launcher --dry-run\n\
cargo run -p maperlur-service -- install-session-launcher\n\
cargo run -p maperlur-service -- start-session-launcher\n",
            );
        }

        self.diagnostics_report = report;
        self.diagnostics_status = "会话 dry-run 已生成".to_string();
    }

    fn advance_session_experiment(&mut self) {
        let launch_plan = match std::env::current_exe() {
            Ok(current_exe) => build_session_host_launch_plan(
                &self.config,
                &self.snapshot,
                &current_exe.with_file_name("maperlur-seat-host.exe"),
                &self.config_path,
                "winsta0\\default",
            ),
            Err(error) => {
                self.diagnostics_status = "真实会话实验不可用".to_string();
                self.diagnostics_report = format!("无法定位当前程序：{error}");
                return;
            }
        };

        if !launch_plan.ready_to_execute {
            self.confirm_session_experiment = false;
            let mut report = "真实会话实验尚未就绪。不会安装或启动服务。\n\n阻塞项：\n".to_string();
            for blocker in &launch_plan.blockers {
                report.push_str(&format!("- {}\n", aster_blocker_label(blocker)));
            }
            self.diagnostics_status = "真实会话实验被前置条件阻止".to_string();
            self.diagnostics_report = report;
            return;
        }

        if !self.confirm_session_experiment {
            self.confirm_session_experiment = true;
            self.diagnostics_status = "等待确认真实会话实验".to_string();
            self.diagnostics_report = format!(
                "已验证 {} 个会话启动候选。\n\n再次点击“确认安装并启动”将弹出 UAC，安装按需 LocalSystem 服务并立即启动一次。该操作不会修改 RDS、组策略、防火墙或驱动。实验后可运行 delete-session-launcher 删除服务。",
                launch_plan.candidates.len()
            );
            return;
        }

        if let Err(error) = save_project_config(&self.config_path, &self.config) {
            self.confirm_session_experiment = false;
            self.diagnostics_status = "真实会话实验保存配置失败".to_string();
            self.diagnostics_report = format!("{error:#}");
            return;
        }

        match spawn_elevated_session_experiment(&self.config_path) {
            Ok(()) => {
                self.confirm_session_experiment = false;
                self.diagnostics_status = "真实会话实验已请求管理员权限".to_string();
                self.diagnostics_report = "已打开 UAC 提权流程。管理员窗口将安装、启动并查询一次性会话启动器；窗口会保留结果和清理命令。".to_string();
            }
            Err(error) => {
                self.confirm_session_experiment = false;
                self.diagnostics_status = "真实会话实验启动失败".to_string();
                self.diagnostics_report = format!("{error:#}");
            }
        }
    }

    fn open_second_user_rdp_login(&mut self) {
        let aster = build_aster_session_plan(&self.config, &self.snapshot);
        let configured_users_needing_session = aster.configured_users_needing_interactive_session();
        let display_bounds = configured_users_needing_session
            .first()
            .and_then(|user| rdp_login_display_bounds(&aster, user));
        let login_users = if self.rdp_user.trim().is_empty() {
            configured_users_needing_session
        } else {
            vec![self.rdp_user.trim().to_string()]
        };
        let target = self.rdp_target.trim().to_string();
        let plan = if self.rdp_host_route == RdpLoginHostRoute::LocalDiagnosedHost {
            build_rdp_login_plan(
                &login_users,
                aster.rds_capability.as_ref(),
                &target,
                display_bounds,
            )
        } else {
            let port = match self.rdp_port.trim().parse::<u16>() {
                Ok(port) if port > 0 => port,
                _ => {
                    self.diagnostics_status = "远程 RDP 端口无效".to_string();
                    self.diagnostics_report = "请输入 1..65535 范围内的远程 RDP 端口。".to_string();
                    return;
                }
            };
            let probe = match self.rdp_host_route {
                RdpLoginHostRoute::WindowsServerRds | RdpLoginHostRoute::LicensedVirtualMachine => {
                    Some(probe_rdp_target(&target, port, Duration::from_millis(1500)))
                }
                _ => None,
            };
            build_rdp_login_plan_for_route(
                &login_users,
                None,
                &target,
                display_bounds,
                self.rdp_host_route,
                probe.as_ref(),
            )
        };
        if !plan.ready_to_open {
            let mut report =
                "第二用户 RDP 登录当前不可用。未打开 mstsc，也未修改 RDS 设置。\n\n阻塞项：\n"
                    .to_string();
            for blocker in &plan.blockers {
                report.push_str(&format!("- {blocker}\n"));
            }
            for warning in &plan.warnings {
                report.push_str(&format!("- 警告：{warning}\n"));
            }
            self.diagnostics_status = "第二用户登录被 RDS 预检阻止".to_string();
            self.diagnostics_report = report;
            return;
        }

        let path = default_experiment_log_dir().join("second-user-login.rdp");
        let result = (|| -> anyhow::Result<maperlur_core::RdpClientLaunchResult> {
            fs::create_dir_all(default_experiment_log_dir())?;
            fs::write(
                &path,
                plan.rdp_file_content
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("RDP plan did not contain file content"))?,
            )?;
            let bounds = plan
                .seat_display_bounds
                .ok_or_else(|| anyhow::anyhow!("RDP plan did not contain display bounds"))?;
            let launch = launch_rdp_client_on_seat_display(&path, bounds)?;
            Ok(launch)
        })();
        match result {
            Ok(launch) => {
                self.diagnostics_status = "已打开第二用户登录窗口".to_string();
                self.diagnostics_report = format!(
                    "已为 {} 打开到 {} 的凭据提示。密码不会写入文件。登录成功后刷新设备并运行原生双座席计划。\n\nRDP 文件：{}",
                    plan.windows_user.as_deref().unwrap_or("<unknown>"),
                    plan.target,
                    path.display()
                );
                if !launch.positioned_on_seat_display {
                    self.diagnostics_report.push_str(&format!(
                        "\n\n警告：mstsc pid={} 已启动，但窗口未能自动移动到座位显示器，请手动移动。",
                        launch.process_id
                    ));
                }
            }
            Err(error) => {
                self.diagnostics_status = "打开第二用户登录失败".to_string();
                self.diagnostics_report = format!("{error:#}");
            }
        }
    }

    fn show_local_users(&mut self) {
        self.local_users = enumerate_local_windows_users();
        if self.local_users.is_empty() {
            self.diagnostics_report =
                "没有枚举到本机 Windows 用户。请确认当前系统支持本地用户枚举。".to_string();
            self.diagnostics_status = "本机用户为空".to_string();
            return;
        }

        let mut report = format!(
            "本机 Windows 用户\n共 {} 个。可把 qualified 名称填入座位的 Windows 用户字段。\n\n",
            self.local_users.len()
        );
        for user in &self.local_users {
            report.push_str(&format!(
                "- {} ({}) {}\n",
                user.qualified_name,
                user.name,
                if user.enabled { "可用" } else { "已禁用" }
            ));
        }

        self.diagnostics_report = report;
        self.diagnostics_status = "本机用户已加载".to_string();
    }

    fn show_rds_diagnostics(&mut self) {
        let report = diagnose_rds_capability();
        self.diagnostics_report = format_rds_diagnostics(&report);
        self.diagnostics_status = "RDS 诊断已生成".to_string();
    }

    fn show_service_events(&mut self) {
        let event_log_path = default_service_event_log_path();
        match load_service_event_log(&event_log_path) {
            Ok(log) if log.events.is_empty() => {
                self.diagnostics_report =
                    format!("服务事件：{}\n暂无服务事件。", event_log_path.display());
                self.diagnostics_status = "服务事件日志为空".to_string();
            }
            Ok(log) => {
                let mut report = format!("服务事件：{}\n", event_log_path.display());
                let start = log.events.len().saturating_sub(8);
                for event in &log.events[start..] {
                    report.push_str(&format!(
                        "- {} {} {}\n",
                        event.timestamp_unix_ms,
                        event.event_type.label(),
                        event.summary
                    ));
                    if !event.seat_ids.is_empty() {
                        report.push_str(&format!("  座位：{}\n", event.seat_ids.join(",")));
                    }
                    if let Some(detail) = &event.detail {
                        report.push_str(&format!("  详情：{detail}\n"));
                    }
                }
                self.diagnostics_report = report;
                self.diagnostics_status = "服务事件已加载".to_string();
            }
            Err(error) => {
                self.diagnostics_report = format!(
                    "服务事件：{}\n加载事件日志失败：{error:#}",
                    event_log_path.display()
                );
                self.diagnostics_status = "服务事件加载失败".to_string();
            }
        }
    }

    fn ensure_virtual_pointers(&mut self) {
        self.virtual_pointers.sync_seats(&self.config);
        self.activity_tracker.sync_seats(&self.config);
    }

    fn apply_event_to_virtual_pointer(&mut self, event: &RawInputEvent) {
        self.virtual_pointers.apply_event(&self.config, event);
    }

    fn track_device_activity(&mut self, event: &RawInputEvent) {
        if event.device_id.is_empty()
            || matches!(
                event.kind,
                RawInputEventKind::DeviceChange { .. } | RawInputEventKind::Unknown { .. }
            )
        {
            return;
        }

        self.latest_input_device_id = Some(event.device_id.clone());
        self.recent_device_ids.retain(|id| id != &event.device_id);
        self.recent_device_ids.push_front(event.device_id.clone());
        while self.recent_device_ids.len() > 8 {
            self.recent_device_ids.pop_back();
        }
        self.device_activity.insert(
            event.device_id.clone(),
            DeviceActivity {
                seen_at: Instant::now(),
                summary: event.summary(),
            },
        );
    }

    fn start_input_capture_for_selected_seat(&mut self) {
        self.two_seat_capture = None;
        self.input_capture = Some(InputCaptureProgress::new(self.selected_seat));
        self.status = format!(
            "正在采集 {}：请依次按下键盘并移动鼠标。",
            self.config.seats[self.selected_seat].name
        );
    }

    fn stop_input_capture(&mut self) {
        self.input_capture = None;
        self.two_seat_capture = None;
        self.status = "已停止输入采集。".to_string();
    }

    fn start_two_seat_input_capture(&mut self) {
        let seat_indices = self.ensure_two_enabled_capture_seats();
        self.selected_seat = seat_indices[0];
        self.two_seat_capture = Some(TwoSeatCaptureState::new(seat_indices));
        self.input_capture = Some(InputCaptureProgress::new(seat_indices[0]));
        self.status = format!(
            "Two-seat capture: trigger keyboard and mouse for {}.",
            self.config.seats[seat_indices[0]].name
        );
        self.diagnostics_report = format!(
            "Two-seat input capture started.\n\n1. Trigger one keyboard and one mouse for {}.\n2. Then trigger one keyboard and one mouse for {}.\n\nExisting assignments are preserved unless a captured device is moved to the active seat.",
            self.config.seats[seat_indices[0]].name, self.config.seats[seat_indices[1]].name
        );
        self.diagnostics_status = "Two-seat input capture running".to_string();
    }

    fn ensure_two_enabled_capture_seats(&mut self) -> [usize; 2] {
        self.config.ensure_non_empty();
        while self.config.seats.len() < 2 {
            let mut seat = self.config.next_seat();
            seat.enabled = true;
            self.config.seats.push(seat);
        }
        self.config.seats[0].enabled = true;
        self.config.seats[1].enabled = true;
        [0, 1]
    }

    fn apply_input_capture(&mut self, event: &RawInputEvent) {
        let Some(mut capture) = self.input_capture.clone() else {
            return;
        };
        if capture.seat_index >= self.config.seats.len() {
            self.input_capture = None;
            self.two_seat_capture = None;
            return;
        }

        if let InputCaptureEventOutcome::Captured(assignment) = capture.apply_event(event) {
            self.config
                .assign_input_to(assignment.seat_index, &assignment.device_id);
            let seat_name = &self.config.seats[assignment.seat_index].name;
            self.status = match assignment.device_kind {
                InputCaptureDeviceKind::Keyboard => {
                    format!("已采集键盘，继续移动 {seat_name} 的鼠标。")
                }
                InputCaptureDeviceKind::Mouse => {
                    format!("已采集鼠标，继续按下 {seat_name} 的键盘。")
                }
            };
        }

        if capture.is_complete() {
            if self.advance_two_seat_capture_after_completed_seat(capture.seat_index) {
                return;
            }
            self.status = format!(
                "已完成 {} 的键盘和鼠标采集，请保存配置。",
                self.config.seats[capture.seat_index].name
            );
            self.input_capture = None;
        } else {
            self.input_capture = Some(capture);
        }
    }

    fn advance_two_seat_capture_after_completed_seat(
        &mut self,
        completed_seat_index: usize,
    ) -> bool {
        let Some(mut two_seat_capture) = self.two_seat_capture.clone() else {
            return false;
        };
        if two_seat_capture.active_seat_index() != completed_seat_index {
            self.two_seat_capture = None;
            return false;
        }

        let completed_name = self.config.seats[completed_seat_index].name.clone();
        if let Some(next_seat_index) = two_seat_capture.advance() {
            let next_name = self.config.seats[next_seat_index].name.clone();
            self.two_seat_capture = Some(two_seat_capture);
            self.selected_seat = next_seat_index;
            self.input_capture = Some(InputCaptureProgress::new(next_seat_index));
            self.status = format!(
                "Two-seat capture: {completed_name} complete. Trigger keyboard and mouse for {next_name}."
            );
            self.diagnostics_report = format!(
                "{completed_name} input capture complete.\n\nNow trigger one keyboard and one mouse for {next_name}."
            );
            self.diagnostics_status = "Two-seat input capture running".to_string();
            return true;
        }

        self.two_seat_capture = None;
        self.input_capture = None;
        match save_project_config(&self.config_path, &self.config) {
            Ok(()) => {
                self.status =
                    "Two-seat input capture complete and configuration saved.".to_string();
            }
            Err(error) => {
                self.status =
                    format!("Two-seat input capture complete, but saving failed: {error}");
            }
        }
        self.show_input_filter_setup_guide();
        true
    }

    fn seat_for_event(&self, event: &RawInputEvent) -> (String, Color32) {
        if let Some(seat) = self.config.owner_of_input(&event.device_id) {
            return (seat.name.clone(), parse_color(&seat.color));
        }

        match event.kind {
            RawInputEventKind::DeviceChange { .. } => {
                ("系统".to_string(), Color32::from_rgb(102, 112, 133))
            }
            _ => ("未分配".to_string(), Color32::from_rgb(102, 112, 133)),
        }
    }
}

impl eframe::App for MaperLurApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.drain_input_events();
        self.drain_diagnostics();
        self.handle_hotplug_rescan();
        self.ensure_virtual_pointers();
        ui.ctx().request_repaint_after(Duration::from_millis(100));

        egui::Panel::top("top_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("MaperLur");
                ui.separator();
                if ui.button("刷新").clicked() {
                    self.refresh_devices();
                }
                if ui.button("保存").clicked() {
                    self.save();
                }
                if ui.button("打开就绪主机").clicked() {
                    self.open_ready_hosts();
                }
                if ui.button("预演双座位").clicked() {
                    self.preview_aster_two_seats();
                }
                if ui.button("准备双座位").clicked() {
                    self.prepare_aster_two_seats();
                }
                ui.label(RichText::new(&self.status).color(Color32::from_rgb(74, 85, 104)));
            });
        });

        egui::Panel::left("seats")
            .resizable(false)
            .exact_size(240.0)
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.heading("座位");
                    if ui.button("+").on_hover_text("添加座位").clicked() {
                        self.config.seats.push(self.config.next_seat());
                        self.selected_seat = self.config.seats.len() - 1;
                    }
                });
                ui.add_space(8.0);

                let readiness = evaluate_project_readiness(&self.config, &self.snapshot);
                for (index, seat) in self.config.seats.iter().enumerate() {
                    let selected = self.selected_seat == index;
                    let report = readiness
                        .seats
                        .iter()
                        .find(|report| report.seat_id == seat.id);
                    let ready = report.is_some_and(|report| report.ready);
                    let status = if !seat.enabled {
                        "已禁用"
                    } else if ready {
                        "就绪"
                    } else {
                        "待配置"
                    };
                    let label = format!(
                        "{}  {} 个输入  {status}",
                        seat.name,
                        seat.input_device_ids.len()
                    );
                    let text = if seat.enabled {
                        RichText::new(label).strong()
                    } else {
                        RichText::new(label).color(Color32::from_gray(140))
                    };
                    if ui.selectable_label(selected, text).clicked() {
                        self.selected_seat = index;
                    }
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(RichText::new(self.config_path.display().to_string()).small());
                    if self.config.seats.len() > 1 && ui.button("删除当前座位").clicked() {
                        self.config.seats.remove(self.selected_seat);
                        self.selected_seat = self
                            .selected_seat
                            .min(self.config.seats.len().saturating_sub(1));
                    }
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            if self.config.seats.is_empty() {
                self.config.ensure_non_empty();
            }
            self.selected_seat = self.selected_seat.min(self.config.seats.len() - 1);

            let seat_id = self.config.seats[self.selected_seat].id.clone();
            let seat_name = self.config.seats[self.selected_seat].name.clone();
            let seat_color = parse_color(&self.config.seats[self.selected_seat].color);

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(ui.cursor().min, egui::vec2(14.0, 28.0)),
                    3.0,
                    seat_color,
                );
                ui.add_space(20.0);
                ui.heading(seat_name);
                ui.label(RichText::new(seat_id).color(Color32::from_gray(110)));
                if ui.button("快速配置").clicked() {
                    self.quick_setup_selected_seat();
                }
                if ui.button("打开主机").clicked() {
                    self.open_selected_host();
                }
            });
            ui.add_space(10.0);

            let local_user_options: Vec<(String, bool)> = self
                .local_users
                .iter()
                .map(|user| (user.qualified_name.clone(), user.enabled))
                .collect();
            let mut refresh_local_users = false;
            if let Some(seat) = self.selected_seat_mut() {
                ui.horizontal(|ui| {
                    ui.label("名称");
                    ui.text_edit_singleline(&mut seat.name);
                    ui.label("颜色");
                    ui.text_edit_singleline(&mut seat.color);
                });
                ui.horizontal(|ui| {
                    ui.label("启动命令");
                    let launch_command = seat.launch_command.get_or_insert_with(String::new);
                    ui.text_edit_singleline(launch_command);
                    if launch_command.trim().is_empty() {
                        seat.launch_command = None;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Windows 用户");
                    let windows_user = seat.windows_user.get_or_insert_with(String::new);
                    ui.text_edit_singleline(windows_user);
                    egui::ComboBox::from_id_salt("seat_windows_user_picker")
                        .selected_text("选择本机用户")
                        .show_ui(ui, |ui| {
                            for (qualified_name, enabled) in &local_user_options {
                                let label = if *enabled {
                                    qualified_name.clone()
                                } else {
                                    format!("{qualified_name}（已禁用）")
                                };
                                if ui
                                    .add_enabled(
                                        *enabled,
                                        egui::Button::new(label)
                                            .selected(windows_user == qualified_name),
                                    )
                                    .clicked()
                                {
                                    *windows_user = qualified_name.clone();
                                }
                            }
                            if local_user_options.is_empty() {
                                ui.label("未枚举到本机用户");
                            }
                        });
                    if ui.button("刷新用户").clicked() {
                        refresh_local_users = true;
                    }
                    if windows_user.trim().is_empty() {
                        seat.windows_user = None;
                    }
                });
                if let Some(seat) = self.selected_seat_mut() {
                    ui.checkbox(&mut seat.enabled, "启用");
                    if !seat.enabled {
                        ui.label(
                            RichText::new("禁用的座位会被“打开就绪主机”跳过")
                                .small()
                                .color(Color32::from_gray(110)),
                        );
                    }
                }
            }
            if refresh_local_users {
                self.local_users = enumerate_local_windows_users();
                self.status = format!("已刷新本机用户：{} 个", self.local_users.len());
            }

            self.selected_seat_readiness(ui);

            ui.separator();
            ui.columns(3, |columns| {
                columns[0].horizontal(|ui| {
                    ui.heading("输入设备");
                    if ui.button("使用最新").clicked() {
                        self.assign_latest_device_to_selected_seat();
                    }
                    let capture_running = self.input_capture.is_some();
                    if ui
                        .button(if capture_running {
                            "停止采集"
                        } else {
                            "采集键鼠"
                        })
                        .clicked()
                    {
                        if capture_running {
                            self.stop_input_capture();
                        } else {
                            self.start_input_capture_for_selected_seat();
                        }
                    }
                    if ui
                        .add_enabled(!capture_running, egui::Button::new("Capture 2 seats"))
                        .clicked()
                    {
                        self.start_two_seat_input_capture();
                    }
                });
                self.input_capture_panel(&mut columns[0]);
                self.latest_input_device_panel(&mut columns[0]);
                columns[0].add_space(6.0);
                ScrollArea::vertical()
                    .id_salt("input_devices")
                    .max_height(500.0)
                    .show(&mut columns[0], |ui| {
                        for device in self.snapshot.input_devices.clone() {
                            self.device_assignment_row(ui, &device);
                        }
                        if self.snapshot.input_devices.is_empty() {
                            empty_state(ui, "没有发现 Raw Input 设备。");
                        }
                    });

                columns[1].heading("显示器");
                columns[1].add_space(6.0);
                ScrollArea::vertical()
                    .id_salt("display_devices")
                    .max_height(500.0)
                    .show(&mut columns[1], |ui| {
                        let selected_display =
                            self.config.seats[self.selected_seat].display_id.clone();
                        if ui
                            .radio(selected_display.is_none(), "未分配显示器")
                            .clicked()
                        {
                            self.config.assign_display_to(self.selected_seat, None);
                        }
                        for display in self.snapshot.displays.clone() {
                            self.display_assignment_row(ui, &display);
                        }
                    });

                columns[2].heading("音频");
                columns[2].add_space(6.0);
                ScrollArea::vertical()
                    .id_salt("audio_devices")
                    .max_height(500.0)
                    .show(&mut columns[2], |ui| {
                        let selected_audio = self.config.seats[self.selected_seat]
                            .audio_device_id
                            .clone();
                        if ui.radio(selected_audio.is_none(), "未分配音频").clicked() {
                            self.config.assign_audio_to(self.selected_seat, None);
                        }
                        for audio in self.snapshot.audio_devices.clone() {
                            self.audio_assignment_row(ui, &audio);
                        }
                        if self.snapshot.audio_devices.is_empty() {
                            empty_state(ui, "没有发现音频输出设备。");
                        }
                    });
            });

            ui.separator();
            self.diagnostics_view(ui);

            ui.separator();
            ui.heading("座位沙盒");
            ui.add_space(6.0);
            self.seat_sandbox_view(ui);

            ui.separator();
            ui.horizontal(|ui| {
                ui.heading("实时输入");
                ui.label(RichText::new(&self.input_status).color(Color32::from_gray(110)));
            });
            ui.add_space(6.0);
            self.live_input_view(ui);
        });
    }
}

impl MaperLurApp {
    fn input_capture_panel(&self, ui: &mut egui::Ui) {
        let Some(capture) = &self.input_capture else {
            return;
        };
        let Some(seat) = self.config.seats.get(capture.seat_index) else {
            return;
        };

        egui::Frame::group(ui.style())
            .fill(Color32::from_rgb(246, 250, 255))
            .stroke(Stroke::new(1.0, parse_color(&seat.color)))
            .show(ui, |ui| {
                ui.label(RichText::new(format!("正在采集 {}", seat.name)).strong());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(if capture.keyboard_id.is_some() {
                            "键盘：已采集"
                        } else {
                            "键盘：等待按键"
                        })
                        .small(),
                    );
                    ui.label(
                        RichText::new(if capture.mouse_id.is_some() {
                            "鼠标：已采集"
                        } else {
                            "鼠标：等待移动"
                        })
                        .small(),
                    );
                });
                ui.label(
                    RichText::new("触发一只键盘和一只鼠标后会自动分配到该座席。")
                        .small()
                        .color(Color32::from_gray(100)),
                );
            });
    }

    fn latest_input_device_panel(&mut self, ui: &mut egui::Ui) {
        if self.recent_device_ids.is_empty() {
            ui.label(
                RichText::new("移动鼠标或按下键盘后，这里会显示最近触发的设备。")
                    .small()
                    .color(Color32::from_gray(110)),
            );
            return;
        }

        ui.label(RichText::new("最近触发").strong());
        for device_id in self.recent_device_ids.clone() {
            self.recent_input_device_row(ui, &device_id);
        }
    }

    fn recent_input_device_row(&mut self, ui: &mut egui::Ui, device_id: &str) {
        let device = self
            .snapshot
            .input_devices
            .iter()
            .find(|device| device.id == device_id)
            .cloned();
        let activity = self.device_activity.get(device_id).cloned();
        let owner = self
            .config
            .owner_of_input(device_id)
            .map(|seat| seat.id.clone())
            .unwrap_or_else(|| "未分配".to_string());
        let selected_seat_id = self.config.seats[self.selected_seat].id.clone();
        let assigned_to_selected = owner == selected_seat_id;
        let kind = device
            .as_ref()
            .map(|device| device.kind)
            .unwrap_or(DeviceKind::Unknown);
        let flash = activity
            .as_ref()
            .and_then(|activity| device_activity_flash(activity.seen_at.elapsed(), kind));

        let mut frame = egui::Frame::group(ui.style());
        if let Some(flash) = flash {
            frame = frame.fill(flash.fill).stroke(flash.stroke);
        }
        frame.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if let Some(device) = &device {
                    ui.label(
                        RichText::new(device.kind.label())
                            .small()
                            .color(kind_color(device.kind)),
                    );
                    ui.label(shorten(&device.name, 36));
                } else {
                    ui.label(RichText::new("设备已不在扫描列表").color(Color32::from_gray(110)));
                }
                ui.label(RichText::new(format!("归属：{owner}")).small());
            });
            ui.horizontal_wrapped(|ui| {
                if let Some(activity) = &activity {
                    ui.label(
                        RichText::new(activity_age_label(activity.seen_at.elapsed()))
                            .small()
                            .color(Color32::from_gray(100)),
                    );
                }
                if ui
                    .add_enabled(!assigned_to_selected, egui::Button::new("分配到当前座席"))
                    .clicked()
                {
                    self.config.assign_input_to(self.selected_seat, device_id);
                    self.latest_input_device_id = Some(device_id.to_string());
                    self.status = format!(
                        "已把最近触发设备分配给 {}",
                        self.config.seats[self.selected_seat].name
                    );
                }
                if ui
                    .add_enabled(owner != "未分配", egui::Button::new("取消分配"))
                    .clicked()
                {
                    self.config.unassign_input(device_id);
                    self.status = "已取消输入设备的座席分配。".to_string();
                }
            });
        });
    }

    fn device_assignment_row(&mut self, ui: &mut egui::Ui, device: &DeviceInfo) {
        let owner = self
            .config
            .owner_of_input(&device.id)
            .map(|seat| seat.id.clone());
        let checked = owner.as_deref() == Some(&self.config.seats[self.selected_seat].id);
        let mut next_checked = checked;
        let activity = self.device_activity.get(&device.id).cloned();
        let flash = activity
            .as_ref()
            .and_then(|activity| device_activity_flash(activity.seen_at.elapsed(), device.kind));
        if flash.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }

        let mut frame = egui::Frame::group(ui.style());
        if let Some(flash) = flash {
            frame = frame.fill(flash.fill).stroke(flash.stroke);
        } else if checked {
            frame = frame.stroke(Stroke::new(1.0, Color32::from_rgb(45, 128, 237)));
        }

        frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut next_checked, "");
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&device.name).strong());
                        if flash.is_some() {
                            ui.label(
                                RichText::new("识别中")
                                    .small()
                                    .strong()
                                    .color(kind_color(device.kind)),
                            );
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(device.kind.label())
                                .small()
                                .color(kind_color(device.kind)),
                        );
                        if let Some(activity) = &activity {
                            ui.label(
                                RichText::new(activity_age_label(activity.seen_at.elapsed()))
                                    .small()
                                    .color(Color32::from_gray(100)),
                            );
                        }
                    });
                    if let Some(raw_path) = &device.raw_path {
                        ui.label(RichText::new(shorten(raw_path, 70)).small().monospace());
                    }
                    if let Some(activity) = &activity {
                        ui.label(
                            RichText::new(shorten(&activity.summary, 90))
                                .small()
                                .color(Color32::from_gray(100)),
                        );
                    }
                    if let Some(owner_id) = &owner {
                        ui.label(RichText::new(format!("已分配给 {owner_id}")).small());
                    }
                });
            });
        });

        if next_checked != checked {
            if next_checked {
                self.config.assign_input_to(self.selected_seat, &device.id);
            } else {
                self.config.unassign_input(&device.id);
            }
        }
    }

    fn display_assignment_row(&mut self, ui: &mut egui::Ui, display: &DeviceInfo) {
        let owner = self
            .config
            .owner_of_display(&display.id)
            .map(|seat| seat.id.clone());
        let checked = owner.as_deref() == Some(&self.config.seats[self.selected_seat].id);

        ui.group(|ui| {
            ui.horizontal(|ui| {
                if ui.radio(checked, "").clicked() {
                    self.config
                        .assign_display_to(self.selected_seat, Some(display.id.clone()));
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(&display.name).strong());
                    if let Some(raw_path) = &display.raw_path {
                        ui.label(RichText::new(raw_path).small().monospace());
                    }
                    if let Some(bounds) = display.display_bounds {
                        ui.label(
                            RichText::new(display_bounds_label(bounds))
                                .small()
                                .color(Color32::from_gray(100)),
                        );
                    }
                    if let Some(owner_id) = owner {
                        ui.label(RichText::new(format!("已分配给 {owner_id}")).small());
                    }
                });
            });
        });
    }

    fn audio_assignment_row(&mut self, ui: &mut egui::Ui, audio: &DeviceInfo) {
        let owner = self
            .config
            .owner_of_audio(&audio.id)
            .map(|seat| seat.id.clone());
        let checked = owner.as_deref() == Some(&self.config.seats[self.selected_seat].id);

        ui.group(|ui| {
            ui.horizontal(|ui| {
                if ui.radio(checked, "").clicked() {
                    self.config
                        .assign_audio_to(self.selected_seat, Some(audio.id.clone()));
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(&audio.name).strong());
                    if let Some(raw_path) = &audio.raw_path {
                        ui.label(RichText::new(raw_path).small().monospace());
                    }
                    if let Some(owner_id) = owner {
                        ui.label(RichText::new(format!("已分配给 {owner_id}")).small());
                    }
                });
            });
        });
    }

    fn live_input_view(&self, ui: &mut egui::Ui) {
        if self.recent_input_events.is_empty() {
            empty_state(ui, "移动鼠标或按下键盘后，这里会显示每个设备的输入活动。");
            return;
        }

        ScrollArea::vertical()
            .id_salt("live_input_events")
            .max_height(160.0)
            .show(ui, |ui| {
                for activity in &self.recent_input_events {
                    ui.horizontal(|ui| {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                ui.cursor().min + egui::vec2(0.0, 4.0),
                                egui::vec2(10.0, 18.0),
                            ),
                            2.0,
                            activity.color,
                        );
                        ui.add_space(16.0);
                        ui.label(RichText::new(&activity.seat_name).strong());
                        ui.label(&activity.summary);
                    });
                    ui.label(
                        RichText::new(shorten(&activity.device_id, 110))
                            .small()
                            .monospace()
                            .color(Color32::from_gray(110)),
                    );
                    ui.add_space(4.0);
                }
            });
    }

    fn selected_seat_readiness(&self, ui: &mut egui::Ui) {
        let readiness = evaluate_project_readiness(&self.config, &self.snapshot);
        let Some(seat_report) = readiness
            .seats
            .iter()
            .find(|report| report.seat_id == self.config.seats[self.selected_seat].id)
        else {
            return;
        };

        let color = if seat_report.ready {
            Color32::from_rgb(39, 174, 96)
        } else {
            Color32::from_rgb(242, 153, 74)
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(if seat_report.ready {
                    "就绪"
                } else {
                    "需要配置"
                })
                .color(color)
                .strong(),
            );
            if seat_report.issues.is_empty() {
                ui.label("座位已分配键盘、鼠标、显示器、音频和启动命令。");
            } else {
                for issue in &seat_report.issues {
                    ui.label(RichText::new(issue_label(issue)).color(Color32::from_gray(100)));
                }
            }
        });
    }

    fn diagnostics_view(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("诊断");
            ui.label(RichText::new(&self.diagnostics_status).color(Color32::from_gray(110)));
        });
        ui.add_space(6.0);
        ui.group(|ui| {
            ui.label(RichText::new("第二座席会话目标").strong());
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("rdp_host_route")
                    .selected_text(rdp_host_route_label(self.rdp_host_route))
                    .show_ui(ui, |ui| {
                        for route in [
                            RdpLoginHostRoute::LocalDiagnosedHost,
                            RdpLoginHostRoute::WindowsServerRds,
                            RdpLoginHostRoute::LicensedVirtualMachine,
                            RdpLoginHostRoute::AzureVirtualDesktop,
                        ] {
                            ui.selectable_value(
                                &mut self.rdp_host_route,
                                route,
                                rdp_host_route_label(route),
                            );
                        }
                    });
                ui.label("目标：");
                ui.text_edit_singleline(&mut self.rdp_target);
                if self.rdp_host_route != RdpLoginHostRoute::LocalDiagnosedHost {
                    ui.label("端口：");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.rdp_port).desired_width(58.0),
                    );
                }
                ui.label("远端用户（可留空）：");
                ui.add(egui::TextEdit::singleline(&mut self.rdp_user).desired_width(150.0));
            });
            ui.small("Windows Server/独立 VM 会先做只读 TCP 探测；AVD 需要 workspace/feed，当前不会生成伪造的主机直连文件。");
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("输入设备：{}", self.snapshot.input_devices.len()));
            ui.separator();
            ui.label(format!("显示器：{}", self.snapshot.displays.len()));
            ui.separator();
            ui.label(format!("音频：{}", self.snapshot.audio_devices.len()));
            ui.separator();
            ui.label(format!("座位：{}", self.config.seats.len()));
            if ui.button("运行计划").clicked() {
                self.show_runtime_plan();
            }
            if ui.button("隔离计划").clicked() {
                self.show_isolation_plan();
            }
            if ui.button("输入过滤计划").clicked() {
                self.show_input_filter_plan();
            }
            if ui.button("隔离向导").clicked() {
                self.show_input_filter_setup_guide();
            }
            if ui
                .add_enabled(
                    !self.input_filter_broker_running,
                    egui::Button::new("基线检查"),
                )
                .clicked()
            {
                self.run_input_baseline_check();
            }
            if ui.button("检测HidHide").clicked() {
                self.show_hidhide_status();
            }
            if ui.button("HidHide下载").clicked() {
                self.open_hidhide_releases();
            }
            if ui.button("安装HidHide（仅手柄实验）").clicked() {
                self.start_hidhide_winget_install();
            }
            if ui.button("过滤 dry-run").clicked() {
                self.show_input_filter_apply_dry_run();
            }
            if ui
                .add_enabled(
                    !self.input_filter_broker_running,
                    egui::Button::new("过滤观察"),
                )
                .clicked()
            {
                self.run_input_filter_broker(false);
            }
            ui.add_enabled(false, egui::Button::new("键鼠隔离待真实后端"))
                .on_hover_text("HidHide 官方明确不支持隐藏键盘和鼠标；需要 Interception 实验或签名 KMDF 过滤驱动。");
            if ui.button("原生双座席计划").clicked() {
                self.show_aster_plan();
            }
            if ui.button("预演双座位").clicked() {
                self.preview_aster_two_seats();
            }
            if ui.button("准备双座位").clicked() {
                self.prepare_aster_two_seats();
            }
            if ui.button("双座席向导").clicked() {
                self.show_aster_guide();
            }
            if ui.button("登录第二用户").clicked() {
                self.open_second_user_rdp_login();
            }
            if ui.button("会话 dry-run").clicked() {
                self.show_session_launch_dry_run();
            }
            let session_experiment_label = if self.confirm_session_experiment {
                "确认安装并启动"
            } else {
                "真实会话实验"
            };
            if ui.button(session_experiment_label).clicked() {
                self.advance_session_experiment();
            }
            if self.confirm_session_experiment && ui.button("取消会话实验").clicked() {
                self.confirm_session_experiment = false;
                self.diagnostics_status = "已取消真实会话实验".to_string();
            }
            if ui.button("RDS 诊断").clicked() {
                self.show_rds_diagnostics();
            }
            if ui.button("本机用户").clicked() {
                self.show_local_users();
            }
            if ui.button("服务事件").clicked() {
                self.show_service_events();
            }
            if ui.button("桌面探测").clicked() {
                self.run_desktop_probe();
            }
            if ui
                .add_enabled(!self.gpu_probe_running, egui::Button::new("GPU 探测"))
                .clicked()
            {
                self.run_gpu_probe();
            }
        });

        if !self.diagnostics_report.is_empty() {
            ScrollArea::vertical()
                .id_salt("diagnostics_report")
                .max_height(140.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(&self.diagnostics_report).monospace().small());
                });
        }
    }

    fn seat_sandbox_view(&self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        let columns = if width > 720.0 { 3 } else { 2 };
        egui::Grid::new("seat_sandbox_grid")
            .num_columns(columns)
            .spacing(egui::vec2(10.0, 10.0))
            .show(ui, |ui| {
                for (index, seat) in self.config.seats.iter().enumerate() {
                    self.seat_sandbox_cell(ui, seat);
                    if (index + 1) % columns == 0 {
                        ui.end_row();
                    }
                }
            });
    }

    fn seat_sandbox_cell(&self, ui: &mut egui::Ui, seat: &SeatConfig) {
        let desired_size = egui::vec2((ui.available_width() / 2.0).clamp(220.0, 360.0), 128.0);
        let (rect, _response) = ui.allocate_exact_size(desired_size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        let color = parse_color(&seat.color);
        let pointer = self.virtual_pointers.get(&seat.id);
        let stats: SeatInputStats = self.activity_tracker.get(&seat.id);
        let active = stats.is_active_within(Duration::from_secs(2));

        painter.rect_filled(rect, 6.0, Color32::from_rgb(247, 249, 252));
        painter.rect_stroke(
            rect,
            6.0,
            Stroke::new(1.0, Color32::from_rgb(220, 226, 235)),
            egui::StrokeKind::Outside,
        );
        painter.text(
            rect.left_top() + egui::vec2(12.0, 10.0),
            egui::Align2::LEFT_TOP,
            &seat.name,
            egui::FontId::proportional(15.0),
            Color32::from_rgb(29, 41, 57),
        );
        let status_text = if !seat.enabled {
            "已禁用".to_string()
        } else if active {
            format!(
                "{} 个输入，活跃（{} 键盘/{} 鼠标）",
                seat.input_device_ids.len(),
                stats.keyboard_events,
                stats.mouse_events
            )
        } else {
            format!(
                "{} 个输入，{} 键盘/{} 鼠标事件",
                seat.input_device_ids.len(),
                stats.keyboard_events,
                stats.mouse_events
            )
        };
        let status_color = if active && seat.enabled {
            Color32::from_rgb(39, 174, 96)
        } else {
            Color32::from_rgb(102, 112, 133)
        };
        painter.text(
            rect.left_top() + egui::vec2(12.0, 34.0),
            egui::Align2::LEFT_TOP,
            status_text,
            egui::FontId::proportional(12.0),
            status_color,
        );

        let cursor_pos = egui::pos2(
            rect.left() + pointer.x * rect.width(),
            rect.top() + pointer.y * rect.height(),
        );
        let radius = if pointer.active { 8.0 } else { 6.0 };
        painter.circle_filled(cursor_pos, radius + 4.0, Color32::from_white_alpha(180));
        painter.circle_filled(cursor_pos, radius, color);
        painter.circle_stroke(cursor_pos, radius + 1.0, Stroke::new(1.0, Color32::WHITE));
    }
}

fn apply_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::light();
    visuals.widgets.active.bg_fill = Color32::from_rgb(45, 128, 237);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(232, 240, 252);
    visuals.window_stroke = Stroke::new(1.0, Color32::from_rgb(220, 226, 235));
    ctx.set_visuals(visuals);
}

fn parse_color(value: &str) -> Color32 {
    let value = value.trim_start_matches('#');
    if value.len() != 6 {
        return Color32::from_rgb(47, 128, 237);
    }

    let Ok(rgb) = u32::from_str_radix(value, 16) else {
        return Color32::from_rgb(47, 128, 237);
    };

    Color32::from_rgb(
        ((rgb >> 16) & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        (rgb & 0xff) as u8,
    )
}

fn kind_color(kind: DeviceKind) -> Color32 {
    match kind {
        DeviceKind::Keyboard => Color32::from_rgb(45, 128, 237),
        DeviceKind::Mouse => Color32::from_rgb(39, 174, 96),
        DeviceKind::Hid => Color32::from_rgb(242, 153, 74),
        DeviceKind::Display => Color32::from_rgb(155, 81, 224),
        DeviceKind::Audio => Color32::from_rgb(0, 168, 168),
        DeviceKind::Unknown => Color32::from_rgb(102, 112, 133),
    }
}

#[derive(Debug, Clone, Copy)]
struct DeviceFlashStyle {
    fill: Color32,
    stroke: Stroke,
}

fn device_activity_flash(elapsed: Duration, kind: DeviceKind) -> Option<DeviceFlashStyle> {
    const FLASH_WINDOW: Duration = Duration::from_millis(1800);
    if elapsed > FLASH_WINDOW {
        return None;
    }

    let phase = (elapsed.as_millis() / 160) % 2;
    let base = kind_color(kind);
    let fill = if phase == 0 {
        Color32::from_rgb(232, 248, 241)
    } else {
        Color32::from_rgb(235, 243, 255)
    };
    let width = if phase == 0 { 2.5 } else { 1.5 };

    Some(DeviceFlashStyle {
        fill,
        stroke: Stroke::new(width, base),
    })
}

fn shorten(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }

    let tail: String = value
        .chars()
        .rev()
        .take(max_chars.saturating_sub(3))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("...{tail}")
}

fn display_bounds_arg(bounds: DisplayBounds) -> String {
    format!(
        "{},{},{},{}",
        bounds.x, bounds.y, bounds.width, bounds.height
    )
}

fn format_optional_bool_zh(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "是",
        Some(false) => "否",
        None => "<unknown>",
    }
}

fn rdp_host_route_label(route: RdpLoginHostRoute) -> &'static str {
    match route {
        RdpLoginHostRoute::LocalDiagnosedHost => "本机（受诊断门禁）",
        RdpLoginHostRoute::WindowsServerRds => "远程 Windows Server RDS",
        RdpLoginHostRoute::LicensedVirtualMachine => "远程独立授权 Windows VM",
        RdpLoginHostRoute::AzureVirtualDesktop => "Azure Virtual Desktop（待接入）",
    }
}

fn format_rds_diagnostics(report: &RdsCapabilityReport) -> String {
    let mut text = format!(
        "RDS/会话诊断\nWindows：{} edition={} build={} ubr={}\nTermService：{}\n远程桌面连接允许：{}\nRDP TCP 端口：{}\nRDP TCP 监听：{}\n防火墙放行 RDP TCP：{}\n会话启动预检：{}\n\n",
        report.os_product_name.as_deref().unwrap_or("<unknown>"),
        report.edition_id.as_deref().unwrap_or("<unknown>"),
        report.current_build.as_deref().unwrap_or("<unknown>"),
        report
            .ubr
            .map(|value| value.to_string())
            .as_deref()
            .unwrap_or("<unknown>"),
        report.term_service_state.as_deref().unwrap_or("<unknown>"),
        match report.remote_desktop_connections_allowed {
            Some(true) => "是",
            Some(false) => "否",
            None => "<unknown>",
        },
        report
            .rdp_tcp_port
            .map(|port| port.to_string())
            .as_deref()
            .unwrap_or("<unknown>"),
        match report.rdp_tcp_listener_active {
            Some(true) => "是",
            Some(false) => "否",
            None => "<unknown>",
        },
        match report.firewall_allows_rdp_tcp {
            Some(true) => "是",
            Some(false) => "否",
            None => "<unknown>",
        },
        if report.can_attempt_session_launch() {
            "可继续"
        } else {
            "有阻塞"
        },
    );

    text.push_str(&format!(
        "并发会话宿主：{:?}\n宿主可用于双用户：{}\n说明：{}\n官方依据：{}\n\n",
        report.concurrent_session_host.kind,
        if report
            .concurrent_session_host
            .eligible_for_rdp_concurrent_session_path
        {
            "是"
        } else {
            "否"
        },
        report.concurrent_session_host.summary,
        report.concurrent_session_host.official_source_url,
    ));
    text.push_str("受支持的多用户路线：\n");
    for route in &report.supported_multi_user_routes {
        text.push_str(&format!(
            "- {}（当前宿主匹配：{}）\n",
            route.title,
            if route.current_host_matches {
                "是"
            } else {
                "否"
            }
        ));
        for requirement in &route.requirements {
            text.push_str(&format!("  - {requirement}\n"));
        }
    }
    text.push('\n');

    if let Some(error) = &report.term_service_error {
        text.push_str(&format!("TermService 错误：{error}\n"));
    }
    if let Some(error) = &report.remote_desktop_policy_error {
        text.push_str(&format!("远程桌面策略读取错误：{error}\n"));
    }
    if let Some(error) = &report.rdp_tcp_port_error {
        text.push_str(&format!("RDP TCP 端口读取错误：{error}\n"));
    }
    if let Some(error) = &report.rdp_tcp_listener_error {
        text.push_str(&format!("RDP TCP 监听读取错误：{error}\n"));
    }
    if let Some(error) = &report.firewall_error {
        text.push_str(&format!("防火墙规则读取错误：{error}\n"));
    }
    if !report.firewall_rules.is_empty() {
        text.push_str("远程桌面防火墙规则：\n");
        for rule in &report.firewall_rules {
            text.push_str(&format!(
                "- {} enabled={} direction={} action={} profile={} protocol={} local_port={}\n",
                rule.name,
                rule.enabled,
                rule.direction,
                rule.action,
                rule.profile,
                rule.protocol,
                rule.local_port
            ));
        }
    }
    if !report.blockers.is_empty() {
        text.push_str("阻塞项：\n");
        for blocker in &report.blockers {
            text.push_str(&format!("- {blocker}\n"));
        }
    }
    if !report.warnings.is_empty() {
        text.push_str("警告：\n");
        for warning in &report.warnings {
            text.push_str(&format!("- {warning}\n"));
        }
    }

    text
}

fn run_input_filter_broker_command(config_path: PathBuf, execute: bool) -> anyhow::Result<String> {
    let service_exe = service_executable_for_gui(&std::env::current_exe()?);
    if !service_exe.exists() {
        anyhow::bail!(
            "找不到 {}。请先构建 maperlur-service，再从 GUI 运行输入过滤 broker。",
            service_exe.display()
        );
    }

    let observation_output_path = default_input_routing_observation_path(execute)?;
    if let Some(parent) = observation_output_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut args = vec![
        "input-filter-broker".to_string(),
        "--config".to_string(),
        config_path.display().to_string(),
        "--backend".to_string(),
        "hidhide".to_string(),
        "--observe-ms".to_string(),
        if execute {
            "5000".to_string()
        } else {
            "3000".to_string()
        },
        "--max-events".to_string(),
        "16".to_string(),
        "--observation-output".to_string(),
        observation_output_path.display().to_string(),
    ];
    if execute {
        args.push("--execute".to_string());
        args.push("--hold-ms".to_string());
        args.push("10000".to_string());
    } else {
        args.push("--dry-run".to_string());
    }

    let output = Command::new(&service_exe).args(&args).output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut report = format!(
        "MaperLur 输入过滤 broker\n模式：{}\n命令：{} {}\n退出码：{}\n\n",
        if execute {
            "执行 HidHide session blacklist 10 秒"
        } else {
            "dry-run + 输入路由观察"
        },
        service_exe.display(),
        args.join(" "),
        output
            .status
            .code()
            .map(|code| code.to_string())
            .unwrap_or_else(|| "<terminated>".to_string())
    );
    report.push_str(&format!(
        "Observation JSON: {}\n\n",
        observation_output_path.display()
    ));
    match load_input_routing_observation_report(&observation_output_path) {
        Ok(observation) => {
            report.push_str(&format_input_routing_observation_report(
                &observation_output_path,
                &observation,
            ));
            match append_input_routing_experiment_log(&observation_output_path, &observation) {
                Ok(log_path) => {
                    report.push_str(&format!("\n实验日志已自动写入：{}\n", log_path.display()));
                }
                Err(error) => {
                    report.push_str(&format!(
                        "\n实验日志自动写入失败：{error:#}\n备用导入命令：maperlur-agent experiment-log import-input-routing --observation \"{}\" --create\n",
                        observation_output_path.display()
                    ));
                }
            }
            report.push('\n');
        }
        Err(error) => {
            report.push_str(&format!(
                "输入路由观察评估：无法读取观察 JSON：{error:#}\n\n"
            ));
        }
    }

    if !stdout.trim().is_empty() {
        report.push_str("stdout:\n");
        report.push_str(&stdout);
        if !report.ends_with('\n') {
            report.push('\n');
        }
    }
    if !stderr.trim().is_empty() {
        report.push_str("\nstderr:\n");
        report.push_str(&stderr);
        if !report.ends_with('\n') {
            report.push('\n');
        }
    }

    if !output.status.success() {
        anyhow::bail!("{report}");
    }
    Ok(report)
}

fn run_input_baseline_check_command(config_path: PathBuf) -> anyhow::Result<String> {
    let mut config = load_project_config(&config_path).unwrap_or_default();
    config.ensure_non_empty();
    let snapshot = maperlur_core::scan_devices()?;
    let guide = build_input_filter_setup_guide(&config, &snapshot, "maperlur-service.exe");
    let mut report = format_input_baseline_preflight(&config_path, &guide);
    report.push_str("\n--- dry-run 输入路由观察 ---\n\n");
    report.push_str(&run_input_filter_broker_command(config_path, false)?);
    Ok(report)
}

fn format_input_baseline_preflight(config_path: &Path, guide: &InputFilterSetupGuide) -> String {
    let mut text = format!(
        "输入隔离基线检查\n配置：{}\n可执行短时隔离：{}\n输入就绪座位：{}\n后端：{}\n可转换设备：{}\n跳过设备：{}\n\n",
        config_path.display(),
        if guide.ready_to_execute { "是" } else { "否" },
        guide.ready_seat_count,
        guide.backend.as_deref().unwrap_or("<none>"),
        guide.translated_device_count,
        format_optional_list(&guide.skipped_device_ids)
    );

    text.push_str("前置阶段：\n");
    for stage in &guide.stages {
        text.push_str(&format!(
            "- {} {}\n  {}\n",
            if stage.ready { "[通过]" } else { "[阻断]" },
            stage.summary,
            stage.detail
        ));
        if let Some(action) = &stage.action {
            text.push_str(&format!("  下一步：{action}\n"));
        }
    }

    if !guide.blockers.is_empty() {
        text.push_str("\n阻塞项：\n");
        for blocker in &guide.blockers {
            text.push_str(&format!("- {blocker}\n"));
        }
    }
    if !guide.warnings.is_empty() {
        text.push_str("\n警告：\n");
        for warning in &guide.warnings {
            text.push_str(&format!("- {}\n", shorten(warning, 180)));
        }
    }
    append_recommended_input_action(&mut text, &guide.recommended_next_action);
    if !guide.next_actions.is_empty() {
        text.push_str("\n建议动作：\n");
        for action in &guide.next_actions {
            text.push_str(&format!("- {action}\n"));
        }
    }

    text
}

fn format_aster_readiness_brief(plan: &maperlur_core::AsterSessionPlan) -> String {
    let readiness = build_aster_readiness_report(plan);
    let mut text = format!(
        "预演后原生双座席阶段：{}/{}\n可做会话 dry-run：{}\n可做启动器实验：{}\n",
        readiness.completed_stage_count,
        readiness.total_stage_count,
        if readiness.ready_for_session_host_dry_run {
            "是"
        } else {
            "否"
        },
        if readiness.ready_for_launcher_experiment {
            "是"
        } else {
            "否"
        }
    );
    if let Some(action) = &readiness.recommended_next_action {
        text.push_str("推荐下一步：\n");
        text.push_str(&format!("- {}：{}\n", action.title, action.detail));
        if let Some(command) = &action.command {
            text.push_str(&format!("  命令：{command}\n"));
        }
    }
    if !plan.blockers.is_empty() {
        text.push_str("剩余阻塞项：\n");
        for blocker in plan.blockers.iter().take(6) {
            text.push_str(&format!("- {}\n", aster_blocker_label(blocker)));
        }
        if plan.blockers.len() > 6 {
            text.push_str(&format!(
                "- 还有 {} 项，点击“原生双座席计划”查看全部。\n",
                plan.blockers.len() - 6
            ));
        }
    }
    text
}

fn append_recommended_input_action(
    text: &mut String,
    action: &Option<maperlur_core::InputFilterNextAction>,
) {
    let Some(action) = action else {
        return;
    };
    text.push_str("\n推荐下一步：\n");
    text.push_str(&format!("- {}\n  {}\n", action.title, action.detail));
    if let Some(command) = &action.command {
        text.push_str(&format!("  命令：{command}\n"));
    }
}

fn load_input_routing_observation_report(
    path: &Path,
) -> anyhow::Result<InputRoutingObservationReport> {
    let data = fs::read_to_string(path)?;
    Ok(serde_json::from_str(&data)?)
}

fn format_input_routing_observation_report(
    path: &Path,
    observation: &InputRoutingObservationReport,
) -> String {
    let summary = summarize_input_routing_observation(observation);
    let mut text = format!(
        "输入路由观察评估\n文件：{}\n事件总数：{}\n已分配事件：{}\n未分配事件：{}\n已启用座位：{}\n已分配输入的座位：{}\n产生活动的座位：{}\n活动座位：{}\n\n",
        path.display(),
        summary.total_events,
        summary.assigned_events,
        summary.unassigned_events,
        summary.enabled_seat_count,
        summary.seats_with_assigned_inputs,
        summary.seats_with_events,
        format_optional_list(&summary.active_seat_ids)
    );

    text.push_str("座位观察：\n");
    for seat in &observation.seats {
        text.push_str(&format!(
            "- {} ({}) enabled={} 输入设备={} 键盘={} 鼠标={} 总计={}\n",
            seat.seat_name,
            seat.seat_id,
            seat.enabled,
            seat.assigned_input_device_count,
            seat.keyboard_events,
            seat.mouse_events,
            seat.total_events
        ));
    }

    if !summary.blockers.is_empty() {
        text.push_str("\n阻塞项：\n");
        for blocker in &summary.blockers {
            text.push_str(&format!("- {blocker}\n"));
        }
    }
    if !summary.warnings.is_empty() {
        text.push_str("\n警告：\n");
        for warning in &summary.warnings {
            text.push_str(&format!("- {warning}\n"));
        }
    }
    if !summary.next_actions.is_empty() {
        text.push_str("\n下一步：\n");
        for action in &summary.next_actions {
            text.push_str(&format!("- {action}\n"));
        }
    }

    text
}

fn append_input_routing_experiment_log(
    observation_path: &Path,
    report: &InputRoutingObservationReport,
) -> anyhow::Result<PathBuf> {
    let seed = input_routing_experiment_log_seed(report);
    let log_path = default_experiment_log_path(&seed);
    let mut log = if log_path.exists() {
        load_isolation_experiment_log(&log_path)?
    } else {
        seed
    };
    let source_label = observation_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("input-routing-observation.json");
    log.record(build_input_routing_isolation_observation(
        report,
        source_label,
    ));
    save_isolation_experiment_log(&log_path, &log)?;
    Ok(log_path)
}

fn input_routing_experiment_log_seed(
    report: &InputRoutingObservationReport,
) -> IsolationExperimentLog {
    IsolationExperimentLog::new(
        IsolationTrack::NativeHidFilter,
        report
            .seats
            .iter()
            .filter(|seat| seat.enabled)
            .map(|seat| seat.seat_id.clone())
            .collect(),
    )
}

fn open_url_in_default_browser(url: &str) -> anyhow::Result<()> {
    Command::new("cmd.exe")
        .args(["/C", "start", "", url])
        .spawn()?;
    Ok(())
}

fn spawn_hidhide_winget_install_window(hint: &HidHideInstallHint) -> anyhow::Result<()> {
    let script = hidhide_winget_install_script(hint);
    let args = hidhide_winget_install_args(&script);
    Command::new("cmd.exe").args(args).spawn()?;
    Ok(())
}

fn spawn_elevated_session_experiment(config_path: &Path) -> anyhow::Result<()> {
    let current_exe = std::env::current_exe()?;
    let service_exe = service_executable_for_gui(&current_exe);
    let host_exe = current_exe.with_file_name("maperlur-seat-host.exe");
    let event_log = default_service_event_log_path();
    let script =
        session_experiment_powershell_script(&service_exe, config_path, &event_log, &host_exe);
    let encoded = powershell_encoded_command(&script);
    let elevate = format!(
        "Start-Process -FilePath powershell.exe -Verb RunAs -ArgumentList '-NoProfile -ExecutionPolicy Bypass -EncodedCommand {encoded}'"
    );
    Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &elevate])
        .spawn()?;
    Ok(())
}

fn session_experiment_powershell_script(
    service_exe: &Path,
    config_path: &Path,
    event_log: &Path,
    host_exe: &Path,
) -> String {
    let service = powershell_single_quoted(&service_exe.display().to_string());
    let config = powershell_single_quoted(&config_path.display().to_string());
    let events = powershell_single_quoted(&event_log.display().to_string());
    let host = powershell_single_quoted(&host_exe.display().to_string());
    let service_name = "MaperLurSessionLauncherExperiment";
    format!(
        "$ErrorActionPreference='Stop'; \
Write-Host 'MaperLur 真实双用户会话实验'; \
& {service} delete-session-launcher --service-name {service_name} 2>$null; \
Start-Sleep -Milliseconds 500; \
& {service} install-session-launcher --service-name {service_name} --config {config} --event-log {events} --host-exe {host} --desktop 'winsta0\\default'; \
if ($LASTEXITCODE -ne 0) {{ throw '安装会话启动器失败' }}; \
& {service} start-session-launcher --service-name {service_name}; \
if ($LASTEXITCODE -ne 0) {{ throw '启动会话启动器失败' }}; \
Start-Sleep -Seconds 2; \
& {service} query-session-launcher --service-name {service_name}; \
& {service} events --event-log {events} --limit 20; \
Write-Host ''; Write-Host '实验完成。验证两个用户会话中的 seat-host 窗口与事件日志。'; \
Write-Host '清理命令：'; Write-Host \"& {service} delete-session-launcher --service-name {service_name}\"; \
Read-Host '按 Enter 关闭窗口'"
    )
}

fn powershell_single_quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn powershell_encoded_command(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64_encode(&bytes)
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        output.push(TABLE[(a >> 2) as usize] as char);
        output.push(TABLE[(((a & 0x03) << 4) | (b >> 4)) as usize] as char);
        output.push(if chunk.len() > 1 {
            TABLE[(((b & 0x0f) << 2) | (c >> 6)) as usize] as char
        } else {
            '='
        });
        output.push(if chunk.len() > 2 {
            TABLE[(c & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    output
}

fn hidhide_winget_install_script(hint: &HidHideInstallHint) -> String {
    format!(
        "$ErrorActionPreference='Continue'; {}; Write-Host ''; Write-Host 'HidHide 安装结束后，如安装程序要求请重启；然后回到 MaperLur 点击 隔离向导 重新检测。'; Read-Host '按 Enter 关闭窗口'",
        hint.winget_install_command
    )
}

fn hidhide_winget_install_args(script: &str) -> Vec<String> {
    vec![
        "/C".to_string(),
        "start".to_string(),
        "MaperLur HidHide Install".to_string(),
        "powershell.exe".to_string(),
        "-NoExit".to_string(),
        "-NoProfile".to_string(),
        "-ExecutionPolicy".to_string(),
        "Bypass".to_string(),
        "-Command".to_string(),
        script.to_string(),
    ]
}

fn default_input_routing_observation_path(execute: bool) -> anyhow::Result<PathBuf> {
    let unix_ms = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    Ok(default_experiment_log_dir().join(input_routing_observation_filename(execute, unix_ms)))
}

fn input_routing_observation_filename(execute: bool, unix_ms: u128) -> String {
    let mode = if execute { "isolate" } else { "observe" };
    format!("input-routing-{mode}-{unix_ms}.json")
}

fn service_executable_for_gui(current_exe: &Path) -> PathBuf {
    current_exe.with_file_name("maperlur-service.exe")
}

fn empty_state(ui: &mut egui::Ui, text: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(text).color(Color32::from_gray(110)));
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use maperlur_core::{
        HidHideInstallHint, InputFilterNextAction, InputFilterNextActionId, InputFilterSetupGuide,
        InputFilterSetupStage, InputFilterSetupStageId, InputRoutingObservationReport,
        SeatInputObservation,
    };

    use super::{
        TwoSeatCaptureState, base64_encode, format_input_baseline_preflight,
        format_input_routing_observation_report, hidhide_winget_install_args,
        hidhide_winget_install_script, input_routing_experiment_log_seed,
        input_routing_observation_filename, powershell_encoded_command, powershell_single_quoted,
        service_executable_for_gui, session_experiment_powershell_script,
    };

    #[test]
    fn service_executable_for_gui_uses_current_binary_directory() {
        let service =
            service_executable_for_gui(Path::new(r"C:\MaperLur\target\debug\maperlur-gui.exe"));

        assert_eq!(
            service.display().to_string(),
            r"C:\MaperLur\target\debug\maperlur-service.exe"
        );
    }

    #[test]
    fn session_experiment_script_runs_explicit_install_start_and_query() {
        let script = session_experiment_powershell_script(
            Path::new(r"C:\MaperLur\maperlur-service.exe"),
            Path::new(r"C:\Users\Alice Doe\seats.json"),
            Path::new(r"C:\Users\Alice Doe\events.json"),
            Path::new(r"C:\MaperLur\maperlur-seat-host.exe"),
        );

        assert!(script.contains("install-session-launcher"));
        assert!(script.contains("start-session-launcher"));
        assert!(script.contains("query-session-launcher"));
        assert!(script.contains("events --event-log"));
        assert!(script.contains("'C:\\Users\\Alice Doe\\seats.json'"));
        assert!(script.contains("winsta0\\default"));
    }

    #[test]
    fn powershell_encoding_and_literal_escaping_are_stable() {
        assert_eq!(base64_encode(&[b'A', 0]), "QQA=");
        assert_eq!(powershell_encoded_command("A"), "QQA=");
        assert_eq!(powershell_single_quoted("Alice's"), "'Alice''s'");
    }

    #[test]
    fn hidhide_winget_install_command_opens_visible_powershell_window() {
        let hint = HidHideInstallHint::for_backend_missing(true);
        let script = hidhide_winget_install_script(&hint);
        let args = hidhide_winget_install_args(&script);

        assert!(script.contains("winget install --id Nefarius.HidHide --source winget"));
        assert!(script.contains("隔离向导"));
        assert_eq!(args[0], "/C");
        assert_eq!(args[1], "start");
        assert!(args.iter().any(|arg| arg == "powershell.exe"));
        assert!(args.iter().any(|arg| arg == "-NoExit"));
    }

    #[test]
    fn two_seat_capture_state_advances_once() {
        let mut state = TwoSeatCaptureState::new([0, 1]);

        assert_eq!(state.active_seat_index(), 0);
        assert_eq!(state.advance(), Some(1));
        assert_eq!(state.active_seat_index(), 1);
        assert_eq!(state.advance(), None);
    }

    #[test]
    fn input_routing_observation_filename_marks_mode() {
        assert_eq!(
            input_routing_observation_filename(false, 123),
            "input-routing-observe-123.json"
        );
        assert_eq!(
            input_routing_observation_filename(true, 123),
            "input-routing-isolate-123.json"
        );
    }

    #[test]
    fn input_routing_observation_report_shows_blockers() {
        let report = InputRoutingObservationReport {
            schema_version: 1,
            duration_ms: Some(1000),
            max_events: Some(4),
            assigned_events: 0,
            unassigned_events: 4,
            seats: vec![SeatInputObservation {
                seat_id: "seat-1".to_string(),
                seat_name: "Seat 1".to_string(),
                enabled: true,
                assigned_input_device_count: 1,
                keyboard_events: 0,
                mouse_events: 0,
                total_events: 0,
            }],
        };

        let text = format_input_routing_observation_report(
            Path::new(r"C:\MaperLur\input-routing-observation.json"),
            &report,
        );

        assert!(text.contains("输入路由观察评估"));
        assert!(text.contains("未分配事件：4"));
        assert!(text.contains("阻塞项："));
        assert!(text.contains("not assigned"));
    }

    #[test]
    fn input_routing_experiment_log_seed_uses_enabled_seats() {
        let report = InputRoutingObservationReport {
            schema_version: 1,
            duration_ms: Some(1000),
            max_events: Some(4),
            assigned_events: 2,
            unassigned_events: 0,
            seats: vec![
                SeatInputObservation {
                    seat_id: "seat-1".to_string(),
                    seat_name: "Seat 1".to_string(),
                    enabled: true,
                    assigned_input_device_count: 2,
                    keyboard_events: 1,
                    mouse_events: 1,
                    total_events: 2,
                },
                SeatInputObservation {
                    seat_id: "seat-2".to_string(),
                    seat_name: "Seat 2".to_string(),
                    enabled: false,
                    assigned_input_device_count: 2,
                    keyboard_events: 0,
                    mouse_events: 0,
                    total_events: 0,
                },
            ],
        };

        let log = input_routing_experiment_log_seed(&report);

        assert_eq!(log.track, maperlur_core::IsolationTrack::NativeHidFilter);
        assert_eq!(log.seat_ids, vec!["seat-1"]);
        assert!(log.observations.is_empty());
    }

    #[test]
    fn baseline_preflight_report_shows_blockers_and_actions() {
        let guide = InputFilterSetupGuide {
            backend: None,
            ready_to_execute: false,
            ready_seat_count: 1,
            translated_device_count: 0,
            skipped_device_ids: vec!["device-a".to_string()],
            hidhide_install_hint: HidHideInstallHint::for_backend_missing(false),
            stages: vec![InputFilterSetupStage {
                id: InputFilterSetupStageId::BackendDetected,
                ready: false,
                summary: "Keyboard/mouse backend missing".to_string(),
                detail: "Choose Interception or a signed MaperLur filter.".to_string(),
                action: Some("Evaluate a real keyboard/mouse backend".to_string()),
            }],
            recommended_next_action: Some(InputFilterNextAction {
                id: InputFilterNextActionId::InstallKeyboardMouseFilter,
                title: "Choose a keyboard/mouse filter".to_string(),
                detail: "Evaluate Interception or a signed MaperLur filter.".to_string(),
                command: None,
            }),
            blockers: vec!["No keyboard/mouse backend is detected.".to_string()],
            warnings: vec!["Some devices were skipped.".to_string()],
            next_actions: vec!["Evaluate Interception and rerun baseline.".to_string()],
        };

        let text = format_input_baseline_preflight(Path::new(r"C:\MaperLur\seats.json"), &guide);

        assert!(text.contains("输入隔离基线检查"));
        assert!(text.contains("可执行短时隔离：否"));
        assert!(text.contains("推荐下一步："));
        assert!(text.contains("No keyboard/mouse backend is detected."));
        assert!(text.contains("Evaluate Interception and rerun baseline."));
    }
}
