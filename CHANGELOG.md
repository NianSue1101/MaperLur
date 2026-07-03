# Changelog

All notable changes to MaperLur are documented here. The format is loosely
based on [Keep a Changelog](https://keepachangelog.com/).

## [Unreleased] - 2026-07-03

This update extends the seat manager so each seat can own an audio device,
gives the admin a per-seat enable/disable switch, makes the GUI react to
device hotplug, and adds per-seat input activity statistics. It also starts
Phase 2 and Phase 3 as explicit implementation tracks by adding a service-shaped
runtime skeleton, runtime planning model, and isolation experiment planning
model. It is still user-mode configuration and discovery only; it does not yet
isolate input, displays, or audio at the OS level.

### Added

- **Roadmap.** New `ROADMAP.md` documents Phase 0 through Phase 4, including
  implemented work, next steps, and hard limitations for service, isolation,
  and game-ready tracks.
- **Phase 2 runtime planning model.** New `maperlur-core::runtime` module with
  `RuntimePlan`, `RuntimeComponent`, `RuntimeComponentStatus`, and
  `SeatRuntimePlan`. It evaluates service/runtime components, per-seat
  readiness, launchability, and blocked/planned/prototype status.
- **Phase 2 service skeleton.** New `maperlur-service` crate with `run-once`,
  `watch`, and `plan` commands. It loads the config, scans devices, evaluates
  readiness, and prints runtime/isolation plans. This is not a Windows
  SCM-registered service yet.
- **Phase 3 isolation planning model.** New `maperlur-core::isolation` module
  with `IsolationPlan`, `IsolationTrack`, `IsolationTrackStatus`, and
  `IsolationTrackReport`. It tracks user-mode input, Win32 desktops, native HID
  filter, RDS/session, VM/streaming, and GPU partitioning experiment paths.
- **Plan diagnostics.** `maperlur-agent runtime-plan` and
  `maperlur-agent isolation-plan` print the Phase 2/3 plans from the CLI. The
  GUI Diagnostics panel now has `Runtime plan` and `Isolation plan` buttons.
- **Isolation experiment logs.** New serializable `IsolationExperimentLog`,
  `IsolationObservation`, `IsolationObservationKind`, and
  `IsolationObservationOutcome` types provide a common format for recording
  Phase 3 input, focus, window, clipboard, audio, process, performance, and
  compatibility observations. `docs/isolation-experiments.md` documents the
  manual test matrix. `maperlur-agent experiment-log` can create, append,
  conclude, and inspect these logs.
- **Service report and launch commands.** `maperlur-service export-plan` writes
  runtime/isolation reports as JSON, and `maperlur-service launch-hosts` can
  dry-run or launch one `maperlur-seat-host` window for every ready seat.

- **Audio device enumeration.** A new `scan_audio_devices()` path in
  `maperlur-core::windows` uses the legacy `waveOut` API
  (`waveOutGetNumDevs` / `waveOutGetDevCapsW`) to list audio render endpoints
  with no COM dependency. Devices surface as `DeviceInfo` with
  `kind = Audio` and are stored in `DeviceSnapshot::audio_devices`.
- **Audio device assignment.** `SeatConfig` gained an `audio_device_id`
  field. `ProjectConfig` gained `owner_of_audio` and `assign_audio_to`, with
  the same exclusive-assignment semantics as displays (assigning an audio
  device to one seat removes it from any other seat).
- **`DeviceKind::Audio`.** New variant with label `"Audio"`. The GUI renders
  it in teal; the agent `scan` command prints it as `[Audio]`.
- **Seat `enabled` flag.** `SeatConfig::enabled` (defaults to `true`,
  `#[serde(default)]` for backward compatibility with old configs). Disabled
  seats fail readiness with `SeatReadinessIssue::SeatDisabled` and are
  skipped by `ready_host_launch_candidates` / `Open ready hosts`. The GUI
  shows a checkbox and grays out disabled seats in the seat list.
- **Per-seat input statistics.** New `SeatActivityTracker` and `SeatInputStats`
  in `maperlur-core::seat_activity`. They count keyboard and mouse events per
  seat and record the last activity timestamp. The GUI seat sandbox cells and
  the seat-host window surface these counts and an "active" indicator.
- **Hotplug-aware rescan.** The GUI now watches `RawInputEventKind::DeviceChange`
  and triggers a debounced device rescan (at most once per 2 seconds) so newly
  plugged keyboards, mice, displays, or audio endpoints appear without a
  manual `Refresh`.
- **Audio readiness checks.** `SeatReadinessIssue::NoAudio` and
  `AssignedAudioMissing` are reported by `evaluate_project_readiness`. A seat
  is now ready only when it has keyboard, mouse, display, audio, and a launch
  command.
- **Audio in quick setup.** `quick_setup_seat` assigns the first free audio
  device. `QuickSetupResult` gained an `assigned_audio` field.
- **Audio UI.** The GUI device panel is now three columns: Input devices,
  Displays, Audio. An `audio_assignment_row` mirrors the display assignment
  radio pattern. The Diagnostics panel shows an `Audio: N` count.
- **Agent output.** `maperlur-agent scan` prints an `Audio devices:` section.
  `quick-setup` prints `Assigned audio:`. `validate-config` labels disabled
  seats as `Disabled`. `help` text updated to mention audio.
- **Docs.** `docs/research.md` gained an "Audio Output Enumeration" section
  covering the `waveOut` API used now and the WASAPI MMDevice API planned for
  real routing. `docs/architecture.md` data model and phases updated.

### Changed

- `DeviceSnapshot` is no longer constructed with two fields; it now requires
  `audio_devices`. All in-tree tests and the GUI were updated. External code
  building `DeviceSnapshot` structurally must add the new field.
- `quick_setup_seat` now also fills audio; its result struct gained a field.
- The GUI device panel uses `ui.columns(3, ...)` instead of `ui.columns(2, ...)`.
- The seat-host window shows a second status line with keyboard/mouse event
  counts and an active indicator.

### Config schema

`seats.json` is forward/backward compatible for the existing fields. New
fields use `#[serde(default)]`:

```json
{
  "schema_version": 1,
  "seats": [
    {
      "id": "seat-1",
      "name": "Seat 1",
      "color": "#2f80ed",
      "input_device_ids": [],
      "display_id": null,
      "audio_device_id": null,
      "launch_command": null,
      "enabled": true
    }
  ]
}
```

`schema_version` is intentionally still `1` because the new fields are
optional and additive. Bump it only if a future change is not deserializable
by older code.

### How to verify

```powershell
cargo test --workspace
cargo run -p maperlur-agent -- scan           # now lists Audio devices
cargo run -p maperlur-agent -- quick-setup    # now assigns audio
cargo run -p maperlur-agent -- validate-config
cargo run -p maperlur-gui                     # 3-column device panel, stats, hotplug
```

### Next steps for contributors

1. **Real audio routing.** Replace the `waveOut` enumeration-only path with
   WASAPI `IMMDeviceEnumerator` for stable endpoint IDs, then implement
   per-seat endpoint activation/policy (likely needs a privileged service).
   See `docs/research.md` "Audio Output Enumeration".
2. **Input isolation.** The `SeatActivityTracker` only observes. The next
   layer must suppress cross-seat input delivery, which needs either a signed
   HID filter driver or a virtual-input-per-seat approach.
3. **Stable device IDs.** Audio IDs (`audio-{index}-{name}`) and some Raw
   Input IDs should be normalized through SetupAPI/PnP instance IDs.
4. **Seat runtime service (Phase 2).** Move config ownership, hotplug, and
   launch lifecycle into an elevated Windows service; make the GUI a client.
5. **GPU readiness (Phase 4).** The `gpu-probe` is read-only today. The next
   step is a feasibility probe (WDDM mode, GPU-P support, encoder availability)
   without mutating system settings.
