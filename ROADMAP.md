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
- Optional per-seat Windows user assignment for the ASTER-like session track.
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
  - `events` for inspecting the prototype service event/audit log.
- `maperlur-agent runtime-plan` for querying the same plan from the existing CLI.
- GUI Diagnostics buttons: `Runtime plan`, `Isolation plan`, and `Service events`.
- Unit tests for runtime plan readiness and disabled-seat behavior.
- Service actions append structured JSON events for run cycles, plan exports, and host launch dry-runs/starts.
- `maperlur-service launch-session-hosts` dry-runs seat-host launch inside matched Windows sessions, `--output PATH` exports a versioned plan with candidates and blockers, and `--execute` attempts the WTS token/CreateProcessAsUser path for service-context experiments.
- The session-host dry-run contract now lives in `maperlur-core`, so the GUI preview and service JSON export share the same candidates, blockers, warnings, desktop, and readiness verdict.
- The on-demand SCM launcher reports `SERVICE_ACCEPT_STOP`, keeps `STOP_PENDING` until work actually exits, and maps failures to service-specific exit codes instead of claiming a premature successful stop.
- The `CreateProcessAsUserW` boundary validates non-empty commands, rejects embedded NUL characters, and requires an explicit `WINDOW_STATION\\DESKTOP` target before requesting a WTS user token.
- Session launch now requires a real user environment block; it refuses to fall back to the LocalSystem environment and includes the underlying Win32 error in WTS, token, environment, and process-launch failures.
- Seat-host commands and SCM `binPath` values now share Windows-compatible argument quoting, including embedded quotes and trailing backslashes, instead of relying on Unix-like escaping.
- A successful `CreateProcessAsUserW` result is now accepted only after `ProcessIdToSessionId` proves the seat host entered the requested Windows session and `GetExitCodeProcess` proves it did not exit immediately.
- Invalid or implicit desktop targets are rejected during service/install option parsing, before any SCM mutation is attempted.
- The GUI now exposes a two-step `真实会话实验` action. It first rebuilds the shared launch plan and refuses blocked machines; only a second confirmation opens UAC and runs the explicit install/start/query/event-log sequence for a dedicated on-demand LocalSystem experiment service.
- `rdp-login-plan`, `open-rdp-login`, and the GUI `登录第二用户` action can now create the missing second-user login step on policy-supported RDS hosts. The generated `.rdp` file stores no password and cannot be produced when edition/listener/policy preflight is blocked.
- RDS diagnostics classify only RDP concurrent-session host eligibility. Windows Home and ordinary Windows client editions block the local RDP route, but no longer incorrectly block or define the native ASTER-like local multiseat target. RDS, AVD multi-session, and licensed VMs remain optional alternatives.
- Remote seat login now distinguishes local diagnostics from explicit `windows-server-rds` and `licensed-vm` routes, probes the selected remote TCP endpoint, supports a remote username override, and exposes the same controls in the GUI. AVD direct-host mode remains intentionally blocked pending workspace/feed integration.
- The RDP login plan now requires the target seat's usable display rectangle, sets the remote desktop resolution to that rectangle, and moves the new `mstsc` window onto the assigned seat display. Missing/invalid display bounds block launch instead of opening on Seat 1.
- Keyboard/mouse backend readiness now excludes HidHide by design. Interception detection follows its upstream `\\.\interception00`–`19` control-device contract. A service-owned, short suppression/reinjection loopback is implemented behind unique mapping, absolute DLL, 250–10000 ms hold, explicit `--execute`, confirmed independent recovery input, cleanup guards, and audit events; real hardware evidence is still required.
- Added an experimental cross-session input chain: the session-0 Interception router sends versioned keyboard/mouse packets to a named-pipe endpoint hosted inside each bound Windows user session, verifies both pipe endpoint session ids, and suppresses a physical stroke only after a sequence-matched positive `SendInput` acknowledgement. Missing endpoints or failed injection fall back to the original physical path. The separate on-demand input-router service has dry-run install/start/query/delete commands; real hardware execution is still blocked on this machine.
- Added explicit `interception-inventory` JSON diagnostics using upstream's read-only hardware-ID request. This establishes device-number/kind evidence without installing a driver or taking over input; Raw Input identity correlation is still the next gate.
- Added `interception-mapping` and connected its conservative one-to-one result to `input-filter-guide`; missing and identical-device ambiguity now keep the backend mapping stage unready.
- `install-session-launcher`, `start-session-launcher`, `query-session-launcher`, and `delete-session-launcher` manage an explicit on-demand LocalSystem SCM service for the session launch experiment.
- Session evidence now distinguishes process launch into an already logged-on disconnected session from a visible interactive workplace. Disconnected staging requires the explicit `--allow-disconnected-staging` execution gate and cannot make ASTER readiness or input routing pass.
- `maperlur-service parsec-vdd` can query an already installed Parsec VDD control interface without mutation, or explicitly create and keep alive one virtual display with automatic removal on exit. Driver installation and Windows display-topology changes remain separate, explicit operations.
- `maperlur-service display-topology` now normalizes Windows CCD paths, reports active source rectangles, identifies Parsec/`PSCCDD0` targets, and uses non-mutating `SDC_VALIDATE` to gate a temporary extend plan. Apply and database rollback require explicit confirmation. Before apply it captures exact active paths/modes in memory, waits up to five seconds for two non-overlapping rectangles, and on verification failure prefers supplied-config restore before database fallback.
- `maperlur-agent aster-plan` now includes that CCD change plan in JSON and refines the display recommendation when a Parsec target is present but cloned. The recommended command remains query-only; it does not silently apply a display change.
- `maperlur-agent native-workplace-plan` is now the vendor-neutral, open-source-only architecture/readiness report. It combines live CCD/WTS evidence, a WDK toolchain probe, the broker/driver security split, and a versioned driver contract without requiring a paid backend or Windows Home RDP Host.
- Added an inert `MaperLurWorkplace` KMDF source project and shared Rust/C ABI. Only `QueryCapabilities` is implemented; all mutating workplace/display/input operations return `STATUS_NOT_IMPLEMENTED`. Rust ABI tests and an MSVC C layout compile pass. A full `.sys` build is still blocked by the missing WDK NuGet restore and has not been installed or loaded.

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
- `maperlur-agent aster-plan` checks whether the machine currently has the minimum ASTER-like prerequisites: two displays, two ready seats, two configured Windows users, and two logged-on user sessions. RDP/RDS preflight is shown separately as an optional route and does not gate work against sessions that already exist.
- `aster-plan --json` and the GUI `ASTER 计划` report a structured readiness summary with staged blockers, dry-run readiness, launcher-experiment readiness, and the recommended next action.
- `maperlur-agent sessions` lists WTS session id, state, station, and user for debugging the separate-user path; `--json` and `--output PATH` expose a stable versioned document for automation and experiment evidence.
- `maperlur-agent rds-diagnostics --json` (or `--output PATH`) exports the read-only RDS capability report as a stable versioned document.
- Aster plan now includes per-seat session bindings that map enabled seats to active/connected WTS sessions by configured Windows user.
- GUI Diagnostics button: `Isolation plan`.
- GUI Diagnostics button: `Aster plan`.
- Unit tests for actionable tracks, blocked VM/streaming prerequisites, and failed-observation counting.
- `docs/isolation-experiments.md` defines the manual experiment matrix and the log schema.
- `maperlur-agent experiment-log` can create, append, conclude, and inspect JSON experiment logs.

Next implementation:

- Add an experiment log format for recording input, focus, window, clipboard, audio, and process-boundary observations.
- Restore the pinned official WDK NuGet packages in an idle window, build the inert `QueryCapabilities`-only driver, and inspect its binary/import/signing metadata without installing or loading it.
- Implement a credential-free native workplace broker state machine around the supported Winlogon/LSA boundary; do not pass passwords, PINs, or serialized credentials to the driver.
- Extend RDS/session feasibility checks beyond the current WTS + TermService + Remote Desktop policy + RDP TCP listener preflight: firewall state, session launch options, and credential handling without bypassing licensing or policy.
- Replace the on-demand session launcher wrapper with a long-running SCM service that owns config, hotplug, IPC, and launch supervision.
- Define a VM/streaming experiment contract: input in, encoded frames out, audio endpoint policy, controller support, latency telemetry.
- Extend `gpu-probe` into a richer feasibility report: WDDM mode, encoder availability, VRAM pressure, Hyper-V/GPU-P capability, and explicit admin-only setup steps.

Hard limitations:

- Real input isolation likely requires a signed HID filter driver or equivalent low-level component.
- Real simultaneous visible Windows workplaces require separate user sessions, virtualization, streaming, or deeper Windows integration; two local windows in one session are not the target ASTER-like mode.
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
