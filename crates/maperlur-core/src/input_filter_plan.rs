use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    DeviceInfo, DeviceKind, DeviceSnapshot, InterceptionMappingReport, ProjectConfig,
    build_interception_mapping_report, probe_interception_inventory,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFilterPlan {
    pub backend: InputFilterBackendProbe,
    pub seat_policies: Vec<SeatInputFilterPolicy>,
    pub unassigned_input_device_ids: Vec<String>,
    pub conflicting_input_device_ids: Vec<String>,
    pub input_ready_seat_count: usize,
    pub enforceable: bool,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub next_steps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFilterPolicyDocument {
    pub schema_version: u32,
    pub generated_by: String,
    pub backend: InputFilterPolicyBackend,
    pub default_unassigned_device_action: InputFilterDeviceAction,
    pub seats: Vec<InputFilterSeatPolicyDocument>,
    pub quarantined_unassigned_device_ids: Vec<String>,
    pub enforceable: bool,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFilterBackendApplyPlan {
    pub backend: String,
    pub mode: InputFilterBackendApplyMode,
    pub owner_process: String,
    pub control_device: Option<String>,
    pub operations: Vec<InputFilterBackendOperation>,
    pub translated_device_count: usize,
    pub skipped_device_ids: Vec<String>,
    pub can_apply: bool,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub next_steps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFilterSetupGuide {
    pub backend: Option<String>,
    pub ready_to_execute: bool,
    pub ready_seat_count: usize,
    pub translated_device_count: usize,
    pub skipped_device_ids: Vec<String>,
    pub hidhide_install_hint: HidHideInstallHint,
    pub stages: Vec<InputFilterSetupStage>,
    #[serde(default)]
    pub recommended_next_action: Option<InputFilterNextAction>,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub next_actions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFilterNextAction {
    pub id: InputFilterNextActionId,
    pub title: String,
    pub detail: String,
    #[serde(default)]
    pub command: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputFilterNextActionId {
    InstallHidHide,
    InstallKeyboardMouseFilter,
    CaptureTwoSeats,
    ResolveInputConflicts,
    ResolveDevicePaths,
    RunBaselineCheck,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HidHideInstallHint {
    pub needed: bool,
    pub service_name: String,
    pub winget_package_id: String,
    pub winget_install_command: String,
    pub official_project_url: String,
    pub official_releases_url: String,
    pub developer_docs_url: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFilterSetupStage {
    pub id: InputFilterSetupStageId,
    pub ready: bool,
    pub summary: String,
    pub detail: String,
    pub action: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputFilterSetupStageId {
    BackendDetected,
    TwoSeatInputPolicy,
    NoDeviceConflicts,
    HidHideDevicePaths,
    BackendDeviceMapping,
    OwnerProcess,
}

impl HidHideInstallHint {
    pub fn for_backend_missing(needed: bool) -> Self {
        Self {
            needed,
            service_name: "HidHide".to_string(),
            winget_package_id: "Nefarius.HidHide".to_string(),
            winget_install_command: "winget install --id Nefarius.HidHide --source winget"
                .to_string(),
            official_project_url: "https://github.com/nefarius/HidHide".to_string(),
            official_releases_url: "https://github.com/nefarius/HidHide/releases".to_string(),
            developer_docs_url: "https://docs.nefarius.at/projects/HidHide/"
                .to_string(),
            notes: vec![
                "Install the official HidHide driver package, then reboot if the installer requests it.".to_string(),
                "HidHide is useful for supported HID/game-controller scenarios, but its official FAQ states that it cannot hide keyboards or mice.".to_string(),
                "Do not treat HidHide installation as readiness for MaperLur keyboard/mouse seat isolation.".to_string(),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputFilterBackendApplyMode {
    DryRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFilterBackendOperation {
    pub kind: InputFilterBackendOperationKind,
    pub target: String,
    pub source_device_id: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputFilterBackendOperationKind {
    VerifyBackendService,
    OpenControlDevice,
    GetActiveState,
    AddSessionBlacklist,
    KeepOwnerProcessAlive,
    ClearSessionBlacklistOnExit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFilterPolicyBackend {
    pub requested: String,
    pub detected: Option<String>,
    pub maperlur_filter_service_state: Option<String>,
    pub hidhide_service_state: Option<String>,
    pub interception_service_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFilterSeatPolicyDocument {
    pub seat_id: String,
    pub seat_name: String,
    pub allowed_device_ids: Vec<String>,
    pub action: InputFilterDeviceAction,
    pub ready_for_filtering: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputFilterDeviceAction {
    AllowForSeat,
    Quarantine,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatInputFilterPolicy {
    pub seat_id: String,
    pub seat_name: String,
    pub allowed_device_ids: Vec<String>,
    pub keyboard_count: usize,
    pub mouse_count: usize,
    pub hid_count: usize,
    pub missing_device_ids: Vec<String>,
    pub ready_for_filtering: bool,
    pub issue: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFilterBackendProbe {
    pub maperlur_filter_service_state: Option<String>,
    pub hidhide_service_state: Option<String>,
    pub interception_service_state: Option<String>,
    pub supported_backend_detected: Option<String>,
    pub probe_error: Option<String>,
}

impl InputFilterBackendProbe {
    pub fn has_supported_backend(&self) -> bool {
        matches!(
            self.supported_backend_detected.as_deref(),
            Some("maperlur_input_filter" | "interception")
        )
    }
}

impl InputFilterPlan {
    pub fn to_policy_document(
        &self,
        requested_backend: impl Into<String>,
    ) -> InputFilterPolicyDocument {
        InputFilterPolicyDocument {
            schema_version: 1,
            generated_by: "maperlur-agent input-filter-plan".to_string(),
            backend: InputFilterPolicyBackend {
                requested: requested_backend.into(),
                detected: self.backend.supported_backend_detected.clone(),
                maperlur_filter_service_state: self.backend.maperlur_filter_service_state.clone(),
                hidhide_service_state: self.backend.hidhide_service_state.clone(),
                interception_service_state: self.backend.interception_service_state.clone(),
            },
            default_unassigned_device_action: InputFilterDeviceAction::Quarantine,
            seats: self
                .seat_policies
                .iter()
                .map(|policy| InputFilterSeatPolicyDocument {
                    seat_id: policy.seat_id.clone(),
                    seat_name: policy.seat_name.clone(),
                    allowed_device_ids: policy.allowed_device_ids.clone(),
                    action: InputFilterDeviceAction::AllowForSeat,
                    ready_for_filtering: policy.ready_for_filtering,
                })
                .collect(),
            quarantined_unassigned_device_ids: self.unassigned_input_device_ids.clone(),
            enforceable: self.enforceable,
            blockers: self.blockers.clone(),
            warnings: self.warnings.clone(),
        }
    }
}

pub fn build_hidhide_apply_plan(
    document: &InputFilterPolicyDocument,
    owner_process: impl Into<String>,
) -> InputFilterBackendApplyPlan {
    let owner_process = owner_process.into();
    let mut blockers = Vec::new();
    let mut warnings = Vec::new();
    let mut operations = Vec::new();
    let mut skipped_device_ids = Vec::new();
    let mut translated_devices = BTreeMap::<String, String>::new();

    if document.backend.detected.as_deref() != Some("hidhide") {
        blockers.push("HidHide backend is not detected.".to_string());
    }
    blockers.push(
        "HidHide cannot enforce MaperLur keyboard/mouse seat isolation; the official HidHide FAQ states that mouse and keyboard input use unsupported Windows paths."
            .to_string(),
    );
    if !document.enforceable {
        blockers.extend(
            document
                .blockers
                .iter()
                .map(|blocker| format!("Policy is not enforceable: {blocker}")),
        );
    }

    for device_id in document
        .seats
        .iter()
        .flat_map(|seat| seat.allowed_device_ids.iter())
        .chain(document.quarantined_unassigned_device_ids.iter())
    {
        match hidhide_device_instance_path(device_id) {
            Some(instance_path) => {
                translated_devices.insert(instance_path, device_id.clone());
            }
            None => {
                skipped_device_ids.push(device_id.clone());
            }
        }
    }

    if translated_devices.is_empty() {
        blockers.push(
            "No policy devices can be translated to HidHide device instance paths.".to_string(),
        );
    }
    if !skipped_device_ids.is_empty() {
        warnings.push(format!(
            "Some input devices are not HidHide-compatible HID interface paths and will need another backend: {}.",
            skipped_device_ids.join(", ")
        ));
    }
    if owner_process.trim().is_empty() {
        blockers.push(
            "An owner process path is required for HidHide session blacklist ownership."
                .to_string(),
        );
    }

    operations.push(InputFilterBackendOperation {
        kind: InputFilterBackendOperationKind::VerifyBackendService,
        target: "HidHide".to_string(),
        source_device_id: None,
        detail: "Verify the HidHide service/driver is installed and running before opening the control device.".to_string(),
    });
    operations.push(InputFilterBackendOperation {
        kind: InputFilterBackendOperationKind::OpenControlDevice,
        target: r"\\.\HidHide".to_string(),
        source_device_id: None,
        detail: "Open the WDM control device exposed by HidHide.".to_string(),
    });
    operations.push(InputFilterBackendOperation {
        kind: InputFilterBackendOperationKind::GetActiveState,
        target: "HidHide active state".to_string(),
        source_device_id: None,
        detail: "Read HidHide active state; if hiding is disabled, require an explicit administrator/user action before changing it.".to_string(),
    });
    for (instance_path, source_device_id) in &translated_devices {
        operations.push(InputFilterBackendOperation {
            kind: InputFilterBackendOperationKind::AddSessionBlacklist,
            target: instance_path.clone(),
            source_device_id: Some(source_device_id.clone()),
            detail: "Add this device to HidHide's session blacklist from the MaperLur owner process so the persistent user configuration is not mutated.".to_string(),
        });
    }
    operations.push(InputFilterBackendOperation {
        kind: InputFilterBackendOperationKind::KeepOwnerProcessAlive,
        target: owner_process.clone(),
        source_device_id: None,
        detail: "Keep the process that issued ADD_SESSION_BLACKLIST alive while the seat broker owns and routes the physical devices.".to_string(),
    });
    operations.push(InputFilterBackendOperation {
        kind: InputFilterBackendOperationKind::ClearSessionBlacklistOnExit,
        target: owner_process.clone(),
        source_device_id: None,
        detail: "Optionally clear session blacklist entries on clean shutdown; HidHide also removes them automatically when the owner process exits.".to_string(),
    });

    let can_apply = blockers.is_empty();
    InputFilterBackendApplyPlan {
        backend: "hidhide".to_string(),
        mode: InputFilterBackendApplyMode::DryRun,
        owner_process,
        control_device: Some(r"\\.\HidHide".to_string()),
        operations,
        translated_device_count: translated_devices.len(),
        skipped_device_ids,
        can_apply,
        blockers,
        warnings,
        next_steps: vec![
            "Implement a privileged MaperLur owner process that calls HidHide's IOCTL API instead of changing persistent HidHide configuration.".to_string(),
            "Keep Raw Input capture and virtual input injection in that owner process so physical devices can be hidden from ordinary applications.".to_string(),
            "Use Interception only as an explicit compatibility experiment, or build a signed MaperLur KMDF keyboard/mouse filter for the supported long-term path.".to_string(),
        ],
    }
}

pub fn build_input_filter_setup_guide(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
    owner_process: impl Into<String>,
) -> InputFilterSetupGuide {
    let plan = build_input_filter_plan(config, snapshot);
    let document = plan.to_policy_document("hidhide");
    let apply_plan = build_hidhide_apply_plan(&document, owner_process);
    let inventory = probe_interception_inventory();
    let mapping = build_interception_mapping_report(config, snapshot, &inventory);
    build_input_filter_setup_guide_from_parts_with_mapping(&plan, &apply_plan, Some(&mapping))
}

#[cfg(test)]
pub fn build_input_filter_setup_guide_from_parts(
    plan: &InputFilterPlan,
    apply_plan: &InputFilterBackendApplyPlan,
) -> InputFilterSetupGuide {
    build_input_filter_setup_guide_from_parts_with_mapping(plan, apply_plan, None)
}

fn build_input_filter_setup_guide_from_parts_with_mapping(
    plan: &InputFilterPlan,
    apply_plan: &InputFilterBackendApplyPlan,
    interception_mapping: Option<&InterceptionMappingReport>,
) -> InputFilterSetupGuide {
    let backend_ready = plan.backend.has_supported_backend();
    let two_seat_policy_ready = plan.input_ready_seat_count >= 2
        && plan
            .seat_policies
            .iter()
            .filter(|seat| seat.ready_for_filtering)
            .count()
            >= 2;
    let no_conflicts_ready = plan.conflicting_input_device_ids.is_empty();
    let device_paths_ready = interception_mapping
        .map(|mapping| mapping.ready_for_isolation_experiment)
        .unwrap_or_else(|| {
            apply_plan.translated_device_count > 0 && apply_plan.skipped_device_ids.is_empty()
        });
    let translated_device_count = interception_mapping
        .map(|mapping| mapping.uniquely_mapped_assigned_input_device_count)
        .unwrap_or(apply_plan.translated_device_count);
    let skipped_device_ids = interception_mapping
        .map(|mapping| mapping.unmapped_assigned_input_device_ids.clone())
        .unwrap_or_else(|| apply_plan.skipped_device_ids.clone());
    let owner_process_ready = !apply_plan.owner_process.trim().is_empty();

    let stages = vec![
        InputFilterSetupStage {
            id: InputFilterSetupStageId::BackendDetected,
            ready: backend_ready,
            summary: "bottom-level input filter backend".to_string(),
            detail: plan
                .backend
                .supported_backend_detected
                .as_deref()
                .map(|backend| format!("Detected backend: {backend}."))
                .unwrap_or_else(|| {
                    "No supported keyboard/mouse backend is available; HidHide is explicitly not a keyboard/mouse filter. Interception or a signed MaperLur filter is required."
                        .to_string()
                }),
            action: (!backend_ready)
                .then(|| "Evaluate Interception for an explicit short experiment or install a future signed MaperLur keyboard/mouse filter, then run detection again.".to_string()),
        },
        InputFilterSetupStage {
            id: InputFilterSetupStageId::TwoSeatInputPolicy,
            ready: two_seat_policy_ready,
            summary: "two complete keyboard/mouse seats".to_string(),
            detail: format!(
                "{} seat(s) currently have at least one present keyboard and mouse.",
                plan.input_ready_seat_count
            ),
            action: (!two_seat_policy_ready)
                .then(|| "Use device flashing/capture to assign one keyboard and one mouse to each of two enabled seats.".to_string()),
        },
        InputFilterSetupStage {
            id: InputFilterSetupStageId::NoDeviceConflicts,
            ready: no_conflicts_ready,
            summary: "no shared physical input device".to_string(),
            detail: if no_conflicts_ready {
                "No input device is assigned to multiple seats.".to_string()
            } else {
                format!(
                    "Conflicting input devices: {}.",
                    plan.conflicting_input_device_ids.join(", ")
                )
            },
            action: (!no_conflicts_ready)
                .then(|| "Remove duplicate input assignments so every physical keyboard/mouse belongs to only one seat.".to_string()),
        },
        InputFilterSetupStage {
            id: InputFilterSetupStageId::BackendDeviceMapping,
            ready: device_paths_ready,
            summary: "backend-compatible device mapping".to_string(),
            detail: if let Some(mapping) = interception_mapping {
                format!(
                    "{}/{} assigned Raw Input device(s) have unique Interception identities. Unmapped: {}.",
                    mapping.uniquely_mapped_assigned_input_device_count,
                    mapping.required_assigned_input_device_count,
                    if mapping.unmapped_assigned_input_device_ids.is_empty() {
                        "<none>".to_string()
                    } else {
                        mapping.unmapped_assigned_input_device_ids.join(", ")
                    }
                )
            } else {
                format!(
                    "{} device identifier(s) currently translate through the legacy HidHide mapper; this does not provide keyboard/mouse filtering. Skipped: {}.",
                    apply_plan.translated_device_count,
                    if apply_plan.skipped_device_ids.is_empty() {
                        "<none>".to_string()
                    } else {
                        apply_plan.skipped_device_ids.join(", ")
                    }
                )
            },
            action: (!device_paths_ready)
                .then(|| "Run `maperlur-agent interception-mapping --json` and resolve every missing or ambiguous keyboard/mouse identity.".to_string()),
        },
        InputFilterSetupStage {
            id: InputFilterSetupStageId::OwnerProcess,
            ready: owner_process_ready,
            summary: "broker owner process".to_string(),
            detail: if owner_process_ready {
                format!("The future input-filter adapter owner is {}.", apply_plan.owner_process)
            } else {
                "No owner process was provided for input-filter ownership.".to_string()
            },
            action: (!owner_process_ready)
                .then(|| "Start maperlur-service input-filter-broker so the future keyboard/mouse adapter has a supervised owner.".to_string()),
        },
    ];

    let ready_to_execute =
        plan.enforceable && apply_plan.can_apply && stages.iter().all(|s| s.ready);
    let mut next_actions = Vec::new();
    for stage in stages.iter().filter(|stage| !stage.ready) {
        if let Some(action) = &stage.action {
            next_actions.push(action.clone());
        }
    }
    if ready_to_execute {
        next_actions.push(
            "Run the broker in a short execute window first, then verify each seat only receives its own keyboard and mouse events."
                .to_string(),
        );
    }
    let recommended_next_action = recommended_input_filter_next_action(
        backend_ready,
        two_seat_policy_ready,
        no_conflicts_ready,
        device_paths_ready,
        ready_to_execute,
    );

    let (blockers, warnings) = if let Some(mapping) = interception_mapping {
        let mut blockers = plan.blockers.clone();
        blockers.extend(mapping.blockers.clone());
        blockers.push(
            "The Interception suppression/reinjection adapter and emergency rollback path are not implemented; execute remains disabled."
                .to_string(),
        );
        let mut warnings = plan.warnings.clone();
        warnings.extend(mapping.warnings.clone());
        (blockers, warnings)
    } else {
        (apply_plan.blockers.clone(), apply_plan.warnings.clone())
    };

    InputFilterSetupGuide {
        backend: plan.backend.supported_backend_detected.clone(),
        ready_to_execute,
        ready_seat_count: plan.input_ready_seat_count,
        translated_device_count,
        skipped_device_ids,
        hidhide_install_hint: HidHideInstallHint::for_backend_missing(false),
        stages,
        recommended_next_action,
        blockers,
        warnings,
        next_actions,
    }
}

fn recommended_input_filter_next_action(
    backend_ready: bool,
    two_seat_policy_ready: bool,
    no_conflicts_ready: bool,
    device_paths_ready: bool,
    ready_to_execute: bool,
) -> Option<InputFilterNextAction> {
    if !backend_ready {
        return Some(InputFilterNextAction {
            id: InputFilterNextActionId::InstallKeyboardMouseFilter,
            title: "Choose a keyboard/mouse filter backend".to_string(),
            detail: "HidHide cannot hide keyboards or mice. Evaluate Interception only as an explicit compatibility experiment, or use a future signed MaperLur KMDF filter.".to_string(),
            command: Some("maperlur-agent interception-inventory --json".to_string()),
        });
    }
    if !two_seat_policy_ready {
        return Some(InputFilterNextAction {
            id: InputFilterNextActionId::CaptureTwoSeats,
            title: "Capture two keyboard/mouse seats".to_string(),
            detail: "Use GUI Capture 2 seats or device flashing to assign one real keyboard and one real mouse to each of two enabled seats.".to_string(),
            command: None,
        });
    }
    if !no_conflicts_ready {
        return Some(InputFilterNextAction {
            id: InputFilterNextActionId::ResolveInputConflicts,
            title: "Resolve duplicate input assignments".to_string(),
            detail: "Remove duplicate keyboard or mouse assignments so each physical input device belongs to exactly one enabled seat.".to_string(),
            command: None,
        });
    }
    if !device_paths_ready {
        return Some(InputFilterNextAction {
            id: InputFilterNextActionId::ResolveDevicePaths,
            title: "Resolve keyboard/mouse backend mapping".to_string(),
            detail: "Map each physical keyboard and mouse to the selected filter driver's stable device identity.".to_string(),
            command: None,
        });
    }
    if ready_to_execute {
        return Some(InputFilterNextAction {
            id: InputFilterNextActionId::RunBaselineCheck,
            title: "Run baseline observation".to_string(),
            detail: "Run a dry-run baseline observation and confirm both seats generate assigned events before the short HidHide isolation window.".to_string(),
            command: Some("maperlur-agent input-baseline-check".to_string()),
        });
    }
    None
}

pub fn hidhide_device_instance_path(device_id: &str) -> Option<String> {
    let value = device_id.trim();
    if value.is_empty() {
        return None;
    }
    if is_hidhide_instance_path(value) {
        return Some(value.to_string());
    }

    let without_prefix = value
        .strip_prefix(r"\\?\")
        .or_else(|| value.strip_prefix(r"\\.\"))
        .unwrap_or(value);
    let interface_without_guid = without_prefix
        .split_once("#{")
        .map(|(head, _)| head)
        .unwrap_or(without_prefix);

    if !interface_without_guid.contains('#') {
        return None;
    }
    let instance_path = interface_without_guid.replace('#', r"\");
    is_hidhide_instance_path(&instance_path).then_some(instance_path)
}

fn is_hidhide_instance_path(value: &str) -> bool {
    let upper = value.to_ascii_uppercase();
    upper.starts_with(r"HID\") || upper.starts_with(r"USB\")
}

pub fn build_input_filter_plan(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
) -> InputFilterPlan {
    let backend = probe_input_filter_backends();
    build_input_filter_plan_from_parts(config, snapshot, backend)
}

pub fn build_input_filter_plan_from_parts(
    config: &ProjectConfig,
    snapshot: &DeviceSnapshot,
    backend: InputFilterBackendProbe,
) -> InputFilterPlan {
    let input_device_ids: BTreeSet<String> = snapshot
        .input_devices
        .iter()
        .map(|device| device.id.clone())
        .collect();
    let assigned_input_ids: BTreeSet<String> = config
        .seats
        .iter()
        .filter(|seat| seat.enabled)
        .flat_map(|seat| seat.input_device_ids.iter().cloned())
        .collect();
    let unassigned_input_device_ids: Vec<String> = snapshot
        .input_devices
        .iter()
        .filter(|device| !assigned_input_ids.contains(&device.id))
        .map(|device| device.id.clone())
        .collect();
    let conflicting_input_device_ids = conflicting_input_device_ids(config);

    let seat_policies: Vec<SeatInputFilterPolicy> = config
        .seats
        .iter()
        .filter(|seat| seat.enabled)
        .map(|seat| {
            let missing_device_ids: Vec<String> = seat
                .input_device_ids
                .iter()
                .filter(|device_id| !input_device_ids.contains(*device_id))
                .cloned()
                .collect();
            let assigned_devices: Vec<&DeviceInfo> = seat
                .input_device_ids
                .iter()
                .filter_map(|device_id| {
                    snapshot
                        .input_devices
                        .iter()
                        .find(|device| &device.id == device_id)
                })
                .collect();
            let keyboard_count = assigned_devices
                .iter()
                .filter(|device| device.kind == DeviceKind::Keyboard)
                .count();
            let mouse_count = assigned_devices
                .iter()
                .filter(|device| device.kind == DeviceKind::Mouse)
                .count();
            let hid_count = assigned_devices
                .iter()
                .filter(|device| device.kind == DeviceKind::Hid)
                .count();
            let ready_for_filtering =
                keyboard_count > 0 && mouse_count > 0 && missing_device_ids.is_empty();
            let issue = if !missing_device_ids.is_empty() {
                Some(format!(
                    "Missing assigned input device(s): {}.",
                    missing_device_ids.join(", ")
                ))
            } else if keyboard_count == 0 || mouse_count == 0 {
                Some(
                    "Seat needs at least one keyboard and one mouse for bottom-level filtering."
                        .to_string(),
                )
            } else {
                None
            };

            SeatInputFilterPolicy {
                seat_id: seat.id.clone(),
                seat_name: seat.name.clone(),
                allowed_device_ids: seat.input_device_ids.clone(),
                keyboard_count,
                mouse_count,
                hid_count,
                missing_device_ids,
                ready_for_filtering,
                issue,
            }
        })
        .collect();

    let input_ready_seat_count = seat_policies
        .iter()
        .filter(|policy| policy.ready_for_filtering)
        .count();

    let mut blockers = Vec::new();
    let mut warnings = Vec::new();
    if !backend.has_supported_backend() {
        blockers.push("No supported bottom-level input filter backend was detected.".to_string());
    }
    if backend.hidhide_service_state.is_some() {
        warnings.push(
            "HidHide is installed, but it is not a supported MaperLur keyboard/mouse isolation backend; its official FAQ states that it cannot hide keyboards or mice."
                .to_string(),
        );
    }
    if input_ready_seat_count < 2 {
        blockers.push(
            "At least two seats need one present keyboard and one present mouse.".to_string(),
        );
    }
    if !conflicting_input_device_ids.is_empty() {
        blockers.push(format!(
            "Input devices assigned to multiple seats: {}.",
            conflicting_input_device_ids.join(", ")
        ));
    }
    for policy in &seat_policies {
        if let Some(issue) = &policy.issue {
            blockers.push(format!("{}: {issue}", policy.seat_name));
        }
    }
    if !unassigned_input_device_ids.is_empty() {
        warnings.push(format!(
            "Unassigned input devices would need a default quarantine rule: {}.",
            unassigned_input_device_ids.join(", ")
        ));
    }
    if let Some(error) = &backend.probe_error {
        warnings.push(format!("Input filter backend probe failed: {error}"));
    }

    let enforceable = blockers.is_empty();
    InputFilterPlan {
        backend,
        seat_policies,
        unassigned_input_device_ids,
        conflicting_input_device_ids,
        input_ready_seat_count,
        enforceable,
        blockers,
        warnings,
        next_steps: vec![
            "Keep the seat-to-device policy as the source of truth for a future HID filter driver."
                .to_string(),
            "Evaluate Interception as a reversible compatibility experiment before writing a signed custom KMDF keyboard/mouse filter."
                .to_string(),
            "Require an explicit administrator action before installing, enabling, or changing any input filter driver."
                .to_string(),
        ],
    }
}

fn conflicting_input_device_ids(config: &ProjectConfig) -> Vec<String> {
    let mut owners: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for seat in config.seats.iter().filter(|seat| seat.enabled) {
        for device_id in &seat.input_device_ids {
            owners
                .entry(device_id.clone())
                .or_default()
                .insert(seat.id.clone());
        }
    }
    owners
        .into_iter()
        .filter_map(|(device_id, owners)| (owners.len() > 1).then_some(device_id))
        .collect()
}

fn probe_input_filter_backends() -> InputFilterBackendProbe {
    #[cfg(windows)]
    {
        windows_backend_probe::probe_input_filter_backends()
    }

    #[cfg(not(windows))]
    {
        InputFilterBackendProbe {
            maperlur_filter_service_state: None,
            hidhide_service_state: None,
            interception_service_state: None,
            supported_backend_detected: None,
            probe_error: Some("Input filter backend probing requires Windows.".to_string()),
        }
    }
}

#[cfg(windows)]
mod windows_backend_probe {
    use std::process::Command;

    use serde::Deserialize;
    use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;

    use super::InputFilterBackendProbe;
    use crate::interception_control_device_name;

    pub fn probe_input_filter_backends() -> InputFilterBackendProbe {
        let interception_control_devices = interception_control_device_count();
        match query_driver_services() {
            Ok(records) => {
                let maperlur_filter_service_state = service_state(&records, "MaperLurInputFilter");
                let hidhide_service_state = service_state(&records, "HidHide");
                let interception_service_state =
                    service_state(&records, "Interception").or_else(|| {
                        (interception_control_devices > 0).then(|| {
                            format!("detected {interception_control_devices}/20 control devices")
                        })
                    });
                let supported_backend_detected = if maperlur_filter_service_state.is_some() {
                    Some("maperlur_input_filter".to_string())
                } else if interception_service_state.is_some() {
                    Some("interception".to_string())
                } else {
                    None
                };

                InputFilterBackendProbe {
                    maperlur_filter_service_state,
                    hidhide_service_state,
                    interception_service_state,
                    supported_backend_detected,
                    probe_error: None,
                }
            }
            Err(error) => InputFilterBackendProbe {
                maperlur_filter_service_state: None,
                hidhide_service_state: None,
                interception_service_state: (interception_control_devices > 0)
                    .then(|| format!("detected {interception_control_devices}/20 control devices")),
                supported_backend_detected: (interception_control_devices > 0)
                    .then(|| "interception".to_string()),
                probe_error: Some(error),
            },
        }
    }

    fn interception_control_device_count() -> usize {
        (0..20)
            .filter(|index| {
                let Some(name) = interception_control_device_name(*index) else {
                    return false;
                };
                let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
                let mut target = vec![0u16; 512];
                unsafe {
                    QueryDosDeviceW(wide.as_ptr(), target.as_mut_ptr(), target.len() as u32) != 0
                }
            })
            .count()
    }

    #[derive(Debug, Deserialize)]
    struct ServiceRecord {
        name: String,
        state: String,
    }

    fn query_driver_services() -> Result<Vec<ServiceRecord>, String> {
        let script = r#"
$ErrorActionPreference = 'Stop'
$names = @('MaperLurInputFilter', 'HidHide', 'Interception')
$items = foreach ($name in $names) {
    $service = Get-Service -Name $name -ErrorAction SilentlyContinue
    if ($null -ne $service) {
        [pscustomobject]@{
            name = [string]$service.Name
            state = [string]$service.Status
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
            .map_err(|error| format!("failed to run PowerShell driver probe: {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                format!(
                    "PowerShell driver probe exited with status {}",
                    output.status
                )
            } else {
                stderr
            });
        }

        parse_service_records_json(String::from_utf8_lossy(&output.stdout).trim())
    }

    fn service_state(records: &[ServiceRecord], name: &str) -> Option<String> {
        records
            .iter()
            .find(|record| record.name.eq_ignore_ascii_case(name))
            .map(|record| record.state.clone())
    }

    fn parse_service_records_json(value: &str) -> Result<Vec<ServiceRecord>, String> {
        if value.trim().is_empty() {
            return Ok(Vec::new());
        }
        let parsed: serde_json::Value = serde_json::from_str(value)
            .map_err(|error| format!("driver service JSON parse failed: {error}"))?;
        if parsed.is_null() {
            return Ok(Vec::new());
        }
        if let Ok(records) = serde_json::from_value::<Vec<ServiceRecord>>(parsed.clone()) {
            return Ok(records);
        }
        serde_json::from_value::<ServiceRecord>(parsed)
            .map(|record| vec![record])
            .map_err(|error| format!("driver service JSON shape failed: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use crate::{DeviceInfo, DeviceKind, DeviceSnapshot, ProjectConfig};

    use super::{
        InputFilterBackendOperationKind, InputFilterBackendProbe, InputFilterNextActionId,
        InputFilterSetupStageId, build_hidhide_apply_plan, build_input_filter_plan_from_parts,
        build_input_filter_setup_guide_from_parts, conflicting_input_device_ids,
        hidhide_device_instance_path,
    };
    use crate::interception_control_device_name;

    #[test]
    fn filter_plan_requires_backend_and_two_input_ready_seats() {
        let mut config = two_seat_input_config();
        let snapshot = input_snapshot(vec![
            input("keyboard-1", DeviceKind::Keyboard),
            input("mouse-1", DeviceKind::Mouse),
            input("keyboard-2", DeviceKind::Keyboard),
            input("mouse-2", DeviceKind::Mouse),
        ]);

        let plan = build_input_filter_plan_from_parts(&config, &snapshot, backend(None));
        assert!(!plan.enforceable);
        assert!(plan.blockers.iter().any(|item| item.contains("backend")));

        let plan =
            build_input_filter_plan_from_parts(&config, &snapshot, backend(Some("interception")));
        assert!(plan.enforceable);
        assert_eq!(plan.input_ready_seat_count, 2);

        config.seats[1].input_device_ids.clear();
        let plan =
            build_input_filter_plan_from_parts(&config, &snapshot, backend(Some("interception")));
        assert!(!plan.enforceable);
        assert!(
            plan.blockers
                .iter()
                .any(|item| item.contains("at least one keyboard and one mouse"))
        );
    }

    #[test]
    fn filter_plan_reports_missing_unassigned_and_conflicting_devices() {
        let mut config = two_seat_input_config();
        config.seats[1]
            .input_device_ids
            .push("keyboard-1".to_string());
        config.seats[1]
            .input_device_ids
            .push("missing-mouse".to_string());
        let snapshot = input_snapshot(vec![
            input("keyboard-1", DeviceKind::Keyboard),
            input("mouse-1", DeviceKind::Mouse),
            input("keyboard-2", DeviceKind::Keyboard),
            input("spare-mouse", DeviceKind::Mouse),
        ]);

        let plan =
            build_input_filter_plan_from_parts(&config, &snapshot, backend(Some("interception")));

        assert!(!plan.enforceable);
        assert_eq!(
            conflicting_input_device_ids(&config),
            vec!["keyboard-1".to_string()]
        );
        assert!(
            plan.unassigned_input_device_ids
                .contains(&"spare-mouse".to_string())
        );
        assert!(
            plan.blockers
                .iter()
                .any(|item| item.contains("missing-mouse"))
        );
    }

    #[test]
    fn policy_document_exports_stable_allow_and_quarantine_contract() {
        let config = two_seat_input_config();
        let snapshot = input_snapshot(vec![
            input("keyboard-1", DeviceKind::Keyboard),
            input("mouse-1", DeviceKind::Mouse),
            input("keyboard-2", DeviceKind::Keyboard),
            input("mouse-2", DeviceKind::Mouse),
            input("spare-hid", DeviceKind::Hid),
        ]);

        let plan =
            build_input_filter_plan_from_parts(&config, &snapshot, backend(Some("interception")));
        let document = plan.to_policy_document("interception");

        assert_eq!(document.schema_version, 1);
        assert_eq!(document.backend.requested, "interception");
        assert_eq!(document.backend.detected, Some("interception".to_string()));
        assert_eq!(document.seats.len(), 2);
        assert_eq!(
            document.quarantined_unassigned_device_ids,
            vec!["spare-hid".to_string()]
        );
        assert!(document.enforceable);
        assert!(
            document.seats[0]
                .allowed_device_ids
                .contains(&"keyboard-1".to_string())
        );
    }

    #[test]
    fn hidhide_device_instance_path_translates_raw_input_interface_paths() {
        let raw = r"\\?\HID#VID_054C&PID_09CC&MI_03#7&123456&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";

        assert_eq!(
            hidhide_device_instance_path(raw),
            Some(r"HID\VID_054C&PID_09CC&MI_03\7&123456&0&0000".to_string())
        );
        assert_eq!(
            hidhide_device_instance_path(r"HID\VID_054C&PID_09CC\7&123456&0&0000"),
            Some(r"HID\VID_054C&PID_09CC\7&123456&0&0000".to_string())
        );
        assert_eq!(
            hidhide_device_instance_path(r"\\?\Microsoft Keyboard RID\0"),
            None
        );
    }

    #[test]
    fn interception_control_device_names_match_upstream_library() {
        assert_eq!(
            interception_control_device_name(0).as_deref(),
            Some("interception00")
        );
        assert_eq!(
            interception_control_device_name(19).as_deref(),
            Some("interception19")
        );
        assert_eq!(interception_control_device_name(20), None);
    }

    #[test]
    fn hidhide_apply_plan_rejects_keyboard_mouse_isolation() {
        let config = two_seat_input_config_with_raw_ids();
        let snapshot = input_snapshot(vec![
            input(&config.seats[0].input_device_ids[0], DeviceKind::Keyboard),
            input(&config.seats[0].input_device_ids[1], DeviceKind::Mouse),
            input(&config.seats[1].input_device_ids[0], DeviceKind::Keyboard),
            input(&config.seats[1].input_device_ids[1], DeviceKind::Mouse),
            input("spare-hid", DeviceKind::Hid),
        ]);
        let plan = build_input_filter_plan_from_parts(&config, &snapshot, backend(Some("hidhide")));
        let document = plan.to_policy_document("hidhide");

        let apply_plan = build_hidhide_apply_plan(&document, "maperlur-service.exe");

        assert!(!apply_plan.can_apply);
        assert!(apply_plan.blockers.iter().any(
            |blocker| blocker.contains("cannot enforce") && blocker.contains("keyboard/mouse")
        ));
        assert_eq!(apply_plan.translated_device_count, 4);
        assert_eq!(apply_plan.skipped_device_ids, vec!["spare-hid".to_string()]);
        assert!(apply_plan.operations.iter().any(|operation| {
            operation.kind == InputFilterBackendOperationKind::AddSessionBlacklist
                && operation.target.starts_with(r"HID\VID_1111")
        }));
        assert!(apply_plan.operations.iter().any(|operation| {
            operation.kind == InputFilterBackendOperationKind::KeepOwnerProcessAlive
        }));
    }

    #[test]
    fn setup_guide_reports_missing_backend_and_incomplete_seats() {
        let mut config = two_seat_input_config();
        config.seats[1].input_device_ids.clear();
        let snapshot = input_snapshot(vec![
            input("keyboard-1", DeviceKind::Keyboard),
            input("mouse-1", DeviceKind::Mouse),
            input("keyboard-2", DeviceKind::Keyboard),
            input("mouse-2", DeviceKind::Mouse),
        ]);
        let plan = build_input_filter_plan_from_parts(&config, &snapshot, backend(None));
        let document = plan.to_policy_document("hidhide");
        let apply_plan = build_hidhide_apply_plan(&document, "maperlur-service.exe");

        let guide = build_input_filter_setup_guide_from_parts(&plan, &apply_plan);

        assert!(!guide.ready_to_execute);
        assert!(!guide.hidhide_install_hint.needed);
        assert_eq!(
            guide.hidhide_install_hint.winget_package_id,
            "Nefarius.HidHide"
        );
        assert!(
            guide
                .hidhide_install_hint
                .official_releases_url
                .contains("github.com/nefarius/HidHide/releases")
        );
        assert_stage(&guide, InputFilterSetupStageId::BackendDetected, false);
        assert_stage(&guide, InputFilterSetupStageId::TwoSeatInputPolicy, false);
        assert_eq!(
            guide
                .recommended_next_action
                .as_ref()
                .map(|action| action.id),
            Some(InputFilterNextActionId::InstallKeyboardMouseFilter)
        );
        assert!(
            guide
                .next_actions
                .iter()
                .any(|action| action.contains("Interception") || action.contains("MaperLur"))
        );
    }

    #[test]
    fn setup_guide_never_allows_hidhide_keyboard_mouse_execute() {
        let config = two_seat_input_config_with_raw_ids();
        let snapshot = input_snapshot(vec![
            input(&config.seats[0].input_device_ids[0], DeviceKind::Keyboard),
            input(&config.seats[0].input_device_ids[1], DeviceKind::Mouse),
            input(&config.seats[1].input_device_ids[0], DeviceKind::Keyboard),
            input(&config.seats[1].input_device_ids[1], DeviceKind::Mouse),
        ]);
        let plan = build_input_filter_plan_from_parts(&config, &snapshot, backend(Some("hidhide")));
        let document = plan.to_policy_document("hidhide");
        let apply_plan = build_hidhide_apply_plan(&document, "maperlur-service.exe");

        let guide = build_input_filter_setup_guide_from_parts(&plan, &apply_plan);

        assert!(!guide.ready_to_execute);
        assert!(!guide.hidhide_install_hint.needed);
        assert_eq!(guide.ready_seat_count, 2);
        assert_eq!(guide.translated_device_count, 4);
        assert_stage(&guide, InputFilterSetupStageId::BackendDetected, false);
        assert_eq!(
            guide
                .recommended_next_action
                .as_ref()
                .map(|action| action.id),
            Some(InputFilterNextActionId::InstallKeyboardMouseFilter)
        );
        assert!(
            guide
                .next_actions
                .iter()
                .any(|action| action.contains("Interception") || action.contains("MaperLur"))
        );
    }

    fn two_seat_input_config() -> ProjectConfig {
        let mut config = ProjectConfig::default();
        config.seats[0].input_device_ids = vec!["keyboard-1".to_string(), "mouse-1".to_string()];
        config.seats.push(crate::SeatConfig::new(2));
        config.seats[1].input_device_ids = vec!["keyboard-2".to_string(), "mouse-2".to_string()];
        config
    }

    fn two_seat_input_config_with_raw_ids() -> ProjectConfig {
        let mut config = ProjectConfig::default();
        config.seats[0].input_device_ids = vec![
            r"\\?\HID#VID_1111&PID_0001#7&111111&0&0000#{378de44c-56ef-11d1-bc8c-00a0c91405dd}"
                .to_string(),
            r"\\?\HID#VID_1111&PID_0002#7&222222&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd}"
                .to_string(),
        ];
        config.seats.push(crate::SeatConfig::new(2));
        config.seats[1].input_device_ids = vec![
            r"\\?\HID#VID_2222&PID_0001#7&333333&0&0000#{378de44c-56ef-11d1-bc8c-00a0c91405dd}"
                .to_string(),
            r"\\?\HID#VID_2222&PID_0002#7&444444&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd}"
                .to_string(),
        ];
        config
    }

    fn input_snapshot(input_devices: Vec<DeviceInfo>) -> DeviceSnapshot {
        DeviceSnapshot {
            input_devices,
            displays: Vec::new(),
            audio_devices: Vec::new(),
        }
    }

    fn input(id: &str, kind: DeviceKind) -> DeviceInfo {
        DeviceInfo {
            id: id.to_string(),
            name: id.to_string(),
            kind,
            raw_path: None,
            display_bounds: None,
        }
    }

    fn backend(name: Option<&str>) -> InputFilterBackendProbe {
        InputFilterBackendProbe {
            maperlur_filter_service_state: None,
            hidhide_service_state: (name == Some("hidhide")).then(|| "Running".to_string()),
            interception_service_state: (name == Some("interception"))
                .then(|| "Running".to_string()),
            supported_backend_detected: name.map(str::to_string),
            probe_error: None,
        }
    }

    fn assert_stage(
        guide: &super::InputFilterSetupGuide,
        id: InputFilterSetupStageId,
        ready: bool,
    ) {
        let stage = guide
            .stages
            .iter()
            .find(|stage| stage.id == id)
            .expect("stage");
        assert_eq!(stage.ready, ready);
    }
}
