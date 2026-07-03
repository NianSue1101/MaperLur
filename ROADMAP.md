# MaperLur Roadmap

This roadmap tracks the practical path from the current user-mode seat manager toward real Windows multiseat experiments. It is intentionally explicit about what is implemented, what is only a prototype, and what still requires privileged services, drivers, VM/session work, or administrator-controlled system changes.

## Phase 0: Discovery GUI

Status: mostly implemented.

Goal: give an administrator a native Windows GUI for discovering devices and assigning them to seats.

Implemented:

- Rust workspace and shared core models.
- Raw Input keyboard, mouse, and HID discovery.
- Raw Input event observation.
- Monitor discovery.
- Audio render endpoint enumeration through the legacy `waveOut` API.
- Seat creation, deletion, naming, enable/disable, and JSON persistence.
- Per-seat keyboard, mouse, display, audio, and launch command assignment.
- Quick setup for filling a seat with the first free devices.
- GUI seat sandbox with per-seat virtual pointers.
- Hotplug-aware rescan in the GUI.
- Readiness checks for seat host launch.

Next cleanup:

- Normalize device identifiers through SetupAPI/PnP where possible.
- Replace audio IDs based on `waveOut` indexes with WASAPI MMDevice endpoint IDs.
- Keep the GUI as the friendly admin surface while moving privileged ownership into Phase 2.

## Phase 1: User-Mode Input Router

Status: started.

Goal: prove seat-specific input mapping without claiming OS-level input isolation.

Implemented:

- `listen-input` command labels Raw Input events by device and seat.
- GUI and seat-host maintain one virtual pointer per configured seat.
- Per-seat keyboard and mouse activity counters.
- Per-seat host window prototype.

Next implementation:

- Move input event ownership into a service-owned event bus.
- Add a test matrix for applications and games that accept mediated user-mode input.
- Decide whether injected input can be useful before a HID filter driver exists.

Hard limitation:

- Raw Input identifies devices but does not suppress normal Windows input delivery.

## Phase 1.5: Seat Host Surface

Status: started.

Goal: make each seat visible as an independent host surface that can later become a shell, desktop, stream, or VM-backed seat.

Implemented:

- `maperlur-seat-host --seat <id>` opens an independent native host window.
- The host uses the same Raw Input listener and virtual pointer map as the GUI.
- The host can launch a configured child command with seat identity and display bounds in environment variables.
- Experimental Win32 desktop launch path exists through `desktop-probe` and the seat-host button.

Next implementation:

- Let the service own host launch and stop lifecycle.
- Track launched child processes and expose status back to the GUI.
- Capture per-seat logs and readiness changes.

Hard limitation:

- A created Win32 desktop is not automatically a simultaneous visible local workplace.

## Phase 2: Seat Runtime Service

Status: prototype skeleton added.

Goal: move config ownership, hotplug monitoring, readiness, launch lifecycle, and experiment orchestration into a service-shaped process.

Implemented in this iteration:

- `maperlur-core::runtime` with `RuntimePlan`, `RuntimeComponent`, and per-seat runtime state.
- `maperlur-service` crate with:
  - `run-once` for one service planning cycle.
  - `watch` for repeated development diagnostics.
  - `plan` for printing Phase 2 and Phase 3 plans.
  - `export-plan` for writing the service/runtime and isolation report as JSON.
  - `launch-hosts` for dry-running or launching one ready seat-host per ready seat.
- `maperlur-agent runtime-plan` for querying the same plan from the existing CLI.
- GUI Diagnostics button: `Runtime plan`.
- Unit tests for runtime plan readiness and disabled-seat behavior.

Next implementation:

- Register a real Windows Service Control Manager service entrypoint.
- Add local IPC so the GUI becomes an admin client instead of writing config directly.
- Move hotplug watcher ownership into the service.
- Add launch supervision, restart/stop policy, logs, and audit events.
- Make service actions explicit and reversible; do not silently change drivers, virtualization, GPU settings, or system policy.

## Phase 3: Isolation Experiments

Status: experiment planner added; implementation tracks defined.

Goal: compare realistic isolation strategies before committing to a driver, RDS/session, VM, or streaming architecture.

Implemented in this iteration:

- `maperlur-core::isolation` with:
  - `IsolationPlan`
  - `IsolationTrack`
  - `IsolationTrackStatus`
  - per-track support, next step, and risk text
- Tracks defined:
  - User-mode input router
  - Win32 desktop boundary
  - Native HID filter driver
  - RDS/session isolation
  - VM/streaming seat
  - GPU partitioning
- `maperlur-agent isolation-plan`.
- GUI Diagnostics button: `Isolation plan`.
- Unit tests for actionable tracks, blocked VM/streaming prerequisites, and failed-observation counting.
- `docs/isolation-experiments.md` defines the manual experiment matrix and the log schema.
- `maperlur-agent experiment-log` can create, append, conclude, and inspect JSON experiment logs.

Next implementation:

- Add an experiment log format for recording input, focus, window, clipboard, audio, and process-boundary observations.
- Add a no-op HID filter design document before any WDK code is attempted.
- Add RDS/session feasibility checks that only report policy state and never bypass licensing or policy.
- Define a VM/streaming experiment contract: input in, encoded frames out, audio endpoint policy, controller support, latency telemetry.
- Extend `gpu-probe` into a richer feasibility report: WDDM mode, encoder availability, VRAM pressure, Hyper-V/GPU-P capability, and explicit admin-only setup steps.

Hard limitations:

- Real input isolation likely requires a signed HID filter driver or equivalent low-level component.
- Real simultaneous visible Windows workplaces likely require sessions, virtualization, streaming, or deeper Windows integration.
- Game support must be validated per title, input API, fullscreen mode, capture path, encoder path, and anti-cheat system.

## Phase 4: Game-Ready Path

Status: research and read-only diagnostics only.

Goal: make the selected isolation strategy practical for games.

Planned:

- GPU readiness report.
- Encoder capability detection.
- XInput, Raw Input, DirectInput, and HID controller support matrix.
- Fullscreen/exclusive mode compatibility matrix.
- Anti-cheat compatibility notes.
- Latency and frame pacing telemetry.
- Per-seat audio routing through WASAPI policy work.

Guardrail:

- GPU partitioning, Hyper-V changes, firmware virtualization settings, driver installation, and VM assignment must stay explicit administrator actions.
