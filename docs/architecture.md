# Architecture

## Goal Shape

MaperLur should grow into a Windows multiseat stack:

1. Administrator GUI for discovering hardware and assigning it to seats.
2. Privileged service that owns seat configuration, launches per-seat components, and watches hotplug events.
3. Input layer that maps physical devices to a seat and prevents cross-seat interference.
4. Display/session layer that gives each seat an independent visible workspace.
5. Optional game-ready acceleration layer using GPU partitioning, VM-backed seats, streaming, or vendor-specific capabilities.

## Current Milestone

The first milestone is a native seat manager:

- Enumerate Raw Input devices.
- Enumerate attached monitors.
- Enumerate audio output devices via the `waveOut` API.
- Let the admin create seats and assign devices.
- Persist the assignment as JSON.
- Validate whether each seat has the minimum prototype setup: keyboard, mouse, display, audio, and launch command.

This milestone deliberately does not claim true multiseat isolation. It creates the configuration and discovery substrate needed for the next layer.

## Proposed Repository Layout

```text
crates/
  maperlur-agent/     command-line agent and diagnostics entrypoint
  maperlur-core/      shared models, device scanning, config schema, runtime/isolation plans
  maperlur-gui/       native egui seat manager
  maperlur-seat-host/ independent per-seat host window prototype
  maperlur-service/   Phase 2 service-shaped process skeleton
future/
  input-filter/       HID filter/virtual input driver experiments
  seat-host/          per-seat shell/session process
  gpu-lab/            GPU-P, capture, encoder, and VM experiments
docs/
  research.md
  architecture.md
```

## Data Model

```text
DeviceInfo
  id
  name
  kind: keyboard | mouse | hid | display | audio | unknown
  raw_path
  display_bounds?

DeviceSnapshot
  input_devices[]   // keyboards, mice, HID
  displays[]
  audio_devices[]   // waveOut render endpoints

SeatConfig
  id
  name
  color
  enabled
  input_device_ids[]
  display_id?
  audio_device_id?
  launch_command?
```

The `id` values are stable enough for a first prototype but should later be normalized through SetupAPI/PnP instance IDs where possible. Audio device IDs currently combine the `waveOut` index with the product name (`audio-{index}-{name}`); the index is not guaranteed to be stable across reboots or hotplug events, so the WASAPI MMDevice endpoint ID is the preferred future identifier.

## Implementation Phases

### Phase 0: Discovery GUI

Status: started.

- Build Rust workspace.
- Use Raw Input for keyboard/mouse/HID enumeration.
- Add an agent command that listens to per-device Raw Input events without suppressing normal Windows input.
- Use monitor enumeration for display candidates.
- Enumerate audio output devices with the `waveOut` API.
- Save/load seat assignments.
- Show a GUI seat sandbox where assigned mice move independent virtual pointers.
- Launch a separate seat-host window for one configured seat.
- Let the GUI launch the selected seat's host window.
- Per-seat input activity statistics (keyboard/mouse event counts, last-activity).
- Hotplug-aware rescan driven by `WM_INPUT_DEVICE_CHANGE`.
- Seat `enabled` flag so an admin can disable a seat without deleting it.

### Phase 1: User-Mode Input Router

Status: started.

- Register for Raw Input device events.
- Build a per-device event stream.
- Compare observed Raw Input handles with saved seat assignments.
- Report whether each observed event belongs to a configured seat or is still unassigned.
- Prototype per-seat virtual cursor windows.
- Promote the GUI sandbox into a separate per-seat host window that can later receive injected input.
- Track per-seat keyboard and mouse event counts as a user-mode activity signal.
- Prove which app/game input APIs can be mediated without a driver.

### Phase 1.5: Seat Host Surface

- Run `maperlur-seat-host --seat seat-1` as an independent native window.
- Keep one virtual pointer per configured seat, driven only by assigned mouse devices.
- Launch and track one configured child process for the seat, passing seat identity through environment variables.
- Experimentally launch a process on a created Win32 desktop with `CreateDesktopW` and `CreateProcessW`.
- Treat this window as a future boundary for per-seat shell/process hosting.
- Later replace the demo surface with either a created desktop, a launched shell, a streamed session, or a VM-backed seat.

Important limitation: a created Win32 desktop is not automatically a visible local seat. Only the active desktop on the interactive window station receives normal user input. The current desktop launch path is a boundary experiment, not finished ASTER-like behavior.

### Phase 2: Seat Runtime Service

Status: prototype skeleton added.

- `maperlur-core::runtime` builds a service/runtime plan from the current config and device snapshot.
- `maperlur-service run-once` performs one service-shaped cycle: load config, scan devices, evaluate readiness, and print runtime/isolation plans.
- `maperlur-service watch` repeats the planning cycle for development diagnostics.
- `maperlur-service export-plan` writes the runtime/isolation report as JSON for logs, bug reports, or future GUI/service IPC.
- `maperlur-service launch-hosts` dry-runs or launches one seat-host process for every currently ready seat.
- `maperlur-agent runtime-plan` and the GUI Diagnostics `Runtime plan` button expose the same model.
- Later: Windows service runs elevated.
- Later: GUI becomes an admin client over local IPC instead of editing config directly.
- Later: Service owns config, hotplug, logs, and launch lifecycle.
- Later: Investigate per-seat desktop creation and process launch under service supervision.

### Phase 3: Isolation Experiments

Status: experiment planner added.

Parallel tracks are represented in `maperlur-core::isolation` and exposed by `maperlur-agent isolation-plan`, `maperlur-service plan`, and the GUI Diagnostics `Isolation plan` button. `maperlur-agent experiment-log` creates JSON experiment records for manual test evidence:

- User-mode input router: build on Raw Input seat labels and virtual pointers.
- Win32 desktop boundary: use `desktop-probe` and seat-host desktop launch to study process/window/focus boundaries.
- Native local track: HID filter driver plus virtual input per seat.
- RDS/session track: launch separate Windows sessions where licensing and policy allow.
- VM/streaming track: Hyper-V/GPU-P, Sunshine/Moonlight-like streaming, or Looking Glass-like low-latency frame transport.
- GPU partitioning track: keep expanding read-only GPU-P feasibility diagnostics before any admin-only system changes.

### Phase 4: Game-Ready Path

- Read-only GPU probe: video controllers, Hyper-V optional feature, GPU-P PowerShell command availability.
- GPU feasibility probe: WDDM mode, GPU-P support, encoder availability, VRAM limits.
- Controller support: XInput/Raw Input/HID gamepads.
- Fullscreen and anti-cheat compatibility matrix.
- Latency/performance telemetry.

The first GPU step is diagnostic only. Enabling Hyper-V, changing firmware virtualization settings, assigning GPU partitions to VMs, or installing drivers must remain explicit administrator actions.

The GUI diagnostics panel should remain the operator-facing place for capability checks: Raw Input counts, display counts, desktop launch probe, and GPU-P readiness. It should never silently mutate system virtualization, driver, or GPU assignment settings.

## Why Rust

Rust is a good fit for the user-space layers because it gives C/C++-class performance, safe concurrency for device/event routing, good Windows FFI, and a practical GUI ecosystem. Kernel drivers may still need C/C++/WDK depending on the final input isolation design.
