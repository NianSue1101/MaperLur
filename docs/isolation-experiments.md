# Isolation Experiments

MaperLur Phase 3 is an experiment stage, not a claim that true Windows multiseat isolation is solved. The goal is to compare isolation tracks with repeatable observations before committing to a privileged service, HID filter driver, RDS/session approach, VM-backed seats, or streaming architecture.

See [rds-references.md](rds-references.md) for RDP Wrapper and related GitHub reference projects.

## Experiment Tracks

The tracks are represented in `maperlur-core::isolation` and reported by:

```powershell
cargo run -p maperlur-agent -- isolation-plan
cargo run -p maperlur-agent -- input-filter-plan
cargo run -p maperlur-agent -- input-filter-plan --backend hidhide --output .\maperlur-input-policy.json
cargo run -p maperlur-agent -- interception-inventory --output .\interception-inventory.json
cargo run -p maperlur-agent -- interception-mapping --output .\interception-mapping.json
cargo run -p maperlur-agent -- input-baseline-check
cargo run -p maperlur-agent -- input-filter-apply --backend hidhide --dry-run
cargo run -p maperlur-agent -- input-filter-apply --backend hidhide --apply
cargo run -p maperlur-agent -- input-filter-apply --backend hidhide --apply --hold
cargo run -p maperlur-agent -- aster-plan
cargo run -p maperlur-agent -- aster-setup --user1 DESKTOP\alice --user2 DESKTOP\bob
cargo run -p maperlur-agent -- sessions --json
cargo run -p maperlur-agent -- users
cargo run -p maperlur-agent -- rds-diagnostics --json
cargo run -p maperlur-service -- plan
cargo run -p maperlur-service -- input-filter-broker --dry-run
cargo run -p maperlur-service -- input-filter-broker --dry-run --observe-ms 5000
cargo run -p maperlur-service -- input-filter-broker --dry-run --observe-ms 5000 --observation-output .\input-routing-observation.json
cargo run -p maperlur-agent -- input-baseline-check --observation .\input-routing-observation.json
cargo run -p maperlur-agent -- input-routing-observation --path .\input-routing-observation.json
cargo run -p maperlur-agent -- experiment-log import-input-routing --observation .\input-routing-observation.json --create
cargo run -p maperlur-service -- input-filter-broker --execute --hold
cargo run -p maperlur-service -- launch-session-hosts
cargo run -p maperlur-service -- launch-session-hosts --output .\session-host-plan.json
cargo run -p maperlur-service -- install-session-launcher --dry-run
cargo run -p maperlur-service -- start-session-launcher --dry-run
cargo run -p maperlur-service -- delete-session-launcher --dry-run
```

The GUI also exposes these reports through `Diagnostics` -> `Isolation plan` and `Diagnostics` -> `Aster plan`. The `基线检查` button runs the input isolation guide first, then calls the service broker in dry-run observation mode, saves an input-routing observation JSON, evaluates that JSON in the GUI report, and appends the same evidence to a local experiment log. The `过滤观察` and `过滤隔离10秒` buttons use the same JSON evaluation and log append path so blockers, next actions, and before/after evidence are visible without a separate CLI step. `真实会话实验` recomputes the shared session launch plan, shows blockers without elevation, requires a second confirmation when ready, then opens a visible UAC flow that installs, starts, queries, and displays event-log evidence for the dedicated `MaperLurSessionLauncherExperiment` service. The administrator window prints the cleanup command.

Experiment logs can also be managed from the agent CLI:

```powershell
cargo run -p maperlur-agent -- experiment-log new --track input-router --seats seat-1,seat-2
cargo run -p maperlur-agent -- experiment-log add --path C:\path\to\log.json --kind input --outcome fail --seat seat-1 --summary "Keyboard also reached the foreground desktop" --expected "Only Seat 1 host receives input" --actual "Foreground desktop received it too"
cargo run -p maperlur-agent -- experiment-log import-input-routing --path C:\path\to\log.json --observation .\input-routing-observation.json
cargo run -p maperlur-agent -- experiment-log conclude --path C:\path\to\log.json --text "User-mode observation is not enough for suppression."
cargo run -p maperlur-agent -- experiment-log show --path C:\path\to\log.json
```

Supported `--track` aliases include `input-router`, `desktop`, `hid-filter`, `rds`, `vm`, and `gpu`. Supported `--kind` aliases include `input`, `focus`, `window`, `clipboard`, `audio`, `process`, `performance`, and `compatibility`. Supported outcomes are `pass`, `warn`, `fail`, and `unknown`.

### User-mode input router

Current support:

- Raw Input can identify the physical keyboard or mouse that produced an event.
- Seat assignments can map those device IDs to a configured seat.
- GUI and seat-host windows maintain independent virtual pointers.

What to test:

- Keyboard and mouse routing expectations in normal Win32 apps.
- Whether target apps accept mediated or injected input.
- Whether games using Raw Input, DirectInput, XInput, or exclusive fullscreen can be controlled without a driver.

Hard limitation:

- Raw Input observation does not suppress normal Windows input delivery.

### Win32 desktop boundary

Current support:

- `desktop-probe` creates a Win32 desktop and launches a short-lived process.
- The seat host has a `Start on desktop` experiment path.

What to test:

- Window visibility.
- Focus switching.
- Clipboard boundary behavior.
- Whether launched processes remain manageable from the service.

Hard limitation:

- Only the active desktop on the interactive window station receives normal local input at a time.

### Native HID filter driver

Current support:

- The project has device assignments and readiness expectations that can feed a future driver test matrix.
- `input-filter-plan` compiles the saved seat-to-input-device assignments into a bottom-level allow/quarantine policy for a future HID filter backend.
- `input-filter-plan` probes Interception or a future signed `MaperLurInputFilter` for keyboard/mouse work. HidHide can be detected for controller/HID research but is explicitly excluded from keyboard/mouse readiness.
- `interception-inventory` is a read-only, explicitly triggered identity probe. It briefly opens detected upstream control devices and requests hardware IDs without registering events, setting filters, reading strokes, or injecting input. `ready_for_mapping` means only that at least two keyboard and two mouse hardware IDs exist; isolation execute remains disabled.
- `interception-mapping` correlates that inventory with the configured Raw Input snapshot. Missing, multiple, or reverse-duplicate candidates are hard blockers; enumeration order is never accepted as identity evidence.
- `input-filter-plan --json` or `--output PATH` exports the stable policy document: schema version, requested/detected backend, per-seat allow lists, unassigned-device quarantine list, blockers, and warnings.
- `input-filter-apply --backend hidhide --dry-run` may still show legacy controller/HID path translation, but always includes a hard keyboard/mouse capability blocker.
- `input-filter-apply --backend hidhide --apply` must refuse MaperLur seat keyboard/mouse policies even when the service and control device are present. HidHide's official FAQ says it cannot hide keyboards or mice.
- Do not record HidHide session-blacklist results as keyboard/mouse isolation evidence. A real short execute experiment requires an Interception adapter or signed MaperLur KMDF filter with tested emergency rollback.
- `maperlur-service input-filter-broker --observe-ms N` runs the service-side Raw Input routing observation loop. It attributes keyboard/mouse events to configured seats and reports per-seat counts, forming the bridge between "devices hidden by backend" and "events captured for later virtual input injection".
- `input-baseline-check [--observation PATH]` prints the same preflight plus optional observation verdict used by the GUI `基线检查` flow, without starting a broker or changing system state.
- `input-routing-observation --path PATH` evaluates the saved observation JSON and reports whether events were assigned, which seats were active, and what still blocks treating the run as isolation evidence. The GUI uses the same summary after `过滤观察` or `过滤隔离10秒`.
- `experiment-log import-input-routing --observation PATH --create` converts that saved observation JSON into a standard experiment-log observation with `pass`, `warn`, or `fail` outcome. The GUI performs this import automatically after each broker observation; use the CLI form for batch imports, manual reruns, or inspecting logs outside the GUI.

What to test later:

- Whether Interception can safely map, suppress, and reinject the exact test keyboards/mice without breaking recovery, anti-cheat compatibility, or device hotplug; otherwise proceed directly to a signed KMDF filter.
- Whether a signed HID filter can suppress input from one seat before Windows delivers it to another seat.
- Failure behavior if the service or virtual input component crashes.
- Safe uninstall and recovery paths.

Hard limitation:

- This requires WDK work, driver signing, and careful kernel/user-mode boundaries.

### RDS/session isolation

Current support:

- The service model can later own per-seat launch requests.
- `aster-setup` prepares the first two seats for the ASTER-like path: it creates/enables two seats, fills free keyboard/mouse/display/audio/launch-command assignments where possible, and optionally records two Windows users with `--user1` and `--user2`.
- `users` lists local Windows users through the Windows NetUserEnum API and prints qualified names suitable for the seat `Windows 用户` field.
- `rds-diagnostics` performs read-only RDS/session diagnostics inspired by RDP Wrapper-style checker tooling: Windows edition/build, concurrent-host classification, TermService state, Remote Desktop policy, configured RDP TCP port, active TCP listener state, and active Remote Desktop firewall rules. Home and ordinary Windows client editions are hard blockers for concurrent use; the report lists Windows Server RDS, AVD multi-session, and separate licensed VM routes instead of attempting a patch or policy bypass. Use `--json` for stdout or `--output PATH` for a stable versioned evidence file; `sessions` supports the same output options.
- `aster-plan` performs a read-only prerequisite check for two physical displays, two usable non-overlapping extended display rectangles, two ready seats, two configured Windows users, and logged-on users visible through WTS session enumeration. It checks whether local accounts are enabled. Membership in `Administrators` or `Remote Desktop Users`, TermService, listener, policy, and firewall state are informational or blocking only for the optional RDP route; they do not define native local multiseat eligibility. The plan reports per-seat session and display bindings, while `sessions` prints the raw WTS list for debugging.
- `rdp-login-plan --route windows-server-rds|licensed-vm --target HOST --user USER` is the supported remote-host experiment shape. It probes the selected TCP endpoint without mutating it, keeps the password out of the plan, and never uses local Home/client diagnostics as evidence about a remote host. The operator must separately verify server/guest licensing and user rights. `--route avd` remains blocked until workspace/feed broker integration exists.
- `launch-session-hosts` is the service-side dry-run for the same path. It prints the seat-host command that would be launched in each matched session. `--output PATH` writes a versioned dry-run artifact containing candidates and the exact ASTER blockers/warnings, and cannot be combined with execution. `--execute` is intentionally explicit because it calls Windows user-token process launch APIs and normally needs LocalSystem/service privileges.
- A WTS `Disconnected` session remains logged on and may be used for the explicit `--execute --allow-disconnected-staging` process-only experiment. It does not have a locally visible workplace, cannot satisfy final ASTER readiness, and is rejected by the seat input router.
- `install-session-launcher --dry-run` prints the SCM command for an on-demand LocalSystem service. Its `binPath` runs `run-session-launcher-service`, which reports real SCM service status and then invokes `launch-session-hosts --execute` once. The matching `start-session-launcher`, `query-session-launcher`, and `delete-session-launcher` commands keep that experiment explicit and reversible.

### Parsec VDD background display experiment (2026-07-13)

- Goal: obtain a second display device without installing another driver or taking over the foreground desktop.
- Query command: `maperlur-service parsec-vdd`. Explicit execution shape: `maperlur-service parsec-vdd --execute --hold` or bounded `--hold-ms N`.
- Topology query command: `maperlur-service display-topology --json`. It calls `QueryDisplayConfig`, captures the current `QDC_ONLY_ACTIVE_PATHS` path/mode counts, and validates `SDC_TOPOLOGY_EXTEND` with `SDC_VALIDATE`; query mode does not call `SDC_APPLY`. Temporary extend requires `--apply-extend --confirm-display-change`, and manual database rollback requires `--rollback-database --confirm-display-change`.
- Expected: query opens the existing Parsec VDD control interface and reads its version without adding a display; execution adds one display, sends keepalive every 50 ms, and removes it on normal exit. The controller does not install/enable the driver or silently change Windows topology.
- Actual on this host: the VDD query opened the installed Parsec Virtual Display Adapter and returned driver minor version 45. EasyVirtualDisplay 0.1.1 separately added `PSCCDD0 #0`. The CCD query returned 433 possible paths and normalized them to two available/active targets: physical `DISPLAY1` at 165.014 Hz and ParsecVDA `DISPLAY22` at 60 Hz. Both currently map to the same `(0,0) 1920x1080` source rectangle, while `EnumDisplayMonitors` exposes only one desktop rectangle. This is clone/overlap evidence, not a two-seat extended desktop. Windows accepted the non-mutating extend validation, so the plan reports `ready_for_temporary_extend=true`; query mode also captured an exact in-memory restore summary of 2 active paths and 6 modes. No apply or rollback action was executed while the operator was gaming. The integrated `aster-plan --json` reported 2/10 readiness stages and changed its recommendation to `PrepareDisplayTopology` with the query-only command; Seat 2 remains bound to stale `DISPLAY2`, and `laper` still has no WTS session.
- Risk and rollback: adding/removing a display or applying topology can disturb games, full-screen applications, capture, and window placement. Run execution only after an explicit operator action when the foreground desktop is idle. Stop the VDD holding process or remove the display in EasyVirtualDisplay to remove the target. The confirmed temporary extend captures raw active paths/modes before mutation and waits up to five seconds for two non-overlapping source rectangles. Failed verification first calls `SetDisplayConfig` with `SDC_USE_SUPPLIED_DISPLAY_CONFIG`, `SDC_ALLOW_CHANGES`, and virtual-mode awareness; if that fails it attempts the CCD database fallback. A later manual rollback remains the separately confirmed database action.

What to test later:

- Policy-safe session discovery.
- Windows edition and licensing constraints.
- Credential, display, audio, and local device mapping behavior.
- Launching a second seat only after the second Windows user has a real session.

Hard limitation:

- Do not bypass Windows licensing or local security policy.

### SCM launcher dry-run evidence (2026-07-13)

- Goal: verify the reversible LocalSystem session-launcher lifecycle before any service installation.
- Commands: run `install-session-launcher`, `start-session-launcher`, `query-session-launcher`, and `delete-session-launcher` with `--dry-run` and a dedicated test service name. The install preview used config, event-log, and seat-host paths containing spaces plus the explicit `winsta0\\default` desktop.
- Expected: print four valid `sc.exe` operations, preserve quoted paths inside the service `binPath`, and state that `sc.exe` was not called.
- Actual: all four previews completed successfully; the generated create command contained the service entry point, service name, quoted config/event/host paths, explicit desktop, demand start, and LocalSystem account. Every operation printed `Dry run: not calling sc.exe.`
- Risk: no system mutation occurred. A future real install still requires administrator review and must respect Windows edition, licensing, session, and security-policy constraints.
- Rollback: none required for this dry-run. For a future real experiment, stop the test service if running and execute `delete-session-launcher` explicitly.

### VM/streaming seat

Current support:

- Seat assignments and host windows can become a control surface for VM-backed or streamed seats.

What to test later:

- Input-in/frame-out contract.
- Audio endpoint policy.
- Controller handling.
- Latency and frame pacing telemetry.
- Sunshine/Moonlight-like or Looking Glass-like transport feasibility.

Hard limitation:

- This changes the product shape and adds capture, encoding, streaming, and compatibility constraints.

### GPU partitioning

Current support:

- `gpu-probe` performs read-only diagnostics for GPU-P and Hyper-V capability signals.

What to test later:

- WDDM mode.
- Encoder availability.
- VRAM pressure.
- GPU-P support.
- Game and anti-cheat behavior.

Hard limitation:

- Hyper-V, firmware virtualization, GPU partitioning, driver installation, and VM assignment must remain explicit administrator actions.

### Interception suppression/reinjection loopback

- Goal: prove that the installed Interception backend can receive strokes from the four uniquely mapped seat keyboards/mice, suppress their normal path, and immediately reinject each stroke without losing input.
- Dry-run command: `maperlur-service interception-loopback --dll C:\absolute\path\interception.dll --dry-run --json`.
- Explicit execution command: `maperlur-service interception-loopback --dll C:\absolute\path\interception.dll --hold-ms 1000 --execute --confirm-recovery-input`.
- Expected: inventory and Raw Input mapping are unambiguous, the DLL path is absolute, the hold is 250–10000 ms, an independent recovery input path is confirmed, and received/reinjected stroke counts match.
- Current actual result: implementation and automated gate tests are complete, but no real execution result is claimed on this machine because the Interception driver/DLL and four mapped physical input devices have not been verified here.
- Risks: temporary input loss, latency, incompatible/outdated driver behavior, anti-cheat rejection, or a driver fault that survives the process. The command never installs the driver and defaults to dry-run.
- Rollback: the process clears the selected-device filter and destroys the context on normal exit and errors. Keep an unselected keyboard/mouse or a tested remote-administration path available. If the driver itself malfunctions, use the upstream installer `/uninstall` flow and reboot; do not delete driver files manually.

This is only a loopback proof. It does not yet route Seat 1 strokes exclusively into user/session 1 or Seat 2 strokes into user/session 2.

### Interception to target-session input route (2026-07-13)

- Goal: route each of four uniquely identified physical keyboard/mouse devices from a session-0 broker into the seat host running in its configured Windows user session, without losing the administrator's input when routing fails.
- Dry-run command: `maperlur-service interception-route --dll C:\missing\interception.dll --dry-run --json`. The deliberately missing absolute DLL keeps the probe non-executable while exercising the complete inventory, mapping, ASTER/session, pipe-route, recovery, and service-context gates.
- Explicit future execution shape: first launch a seat host in each already-existing target session, then install/start the separate input-router service with `maperlur-service install-input-router --dll C:\absolute\path\interception.dll --hold-ms 1000` and `maperlur-service start-input-router`. This is not authorized by a dry-run and must be reviewed at the machine before use.
- Expected: exactly two usable seat/display/session bindings and four unique Interception-to-Raw-Input mappings; every named-pipe server is verified to run in its expected target session; the server accepts only a session-0 client; every packet receives a matching positive acknowledgement after `SendInput`; only acknowledged packets are suppressed; all failures reinject the original stroke.
- Actual dry-run: blocked safely. This Windows Home machine currently has one usable display rectangle, only the Administrator console session, no active session for configured user `DESKTOP-48PDCVS\laper`, no Interception control devices/DLL, and no four-device mapping. Running the command interactively also correctly reported session 1 instead of the required session-0 service context. The report contained all display, session, mapping, recovery, DLL, and service-context blockers without enabling a filter.
- SCM lifecycle dry-run: `install-input-router`, `start-input-router`, `query-input-router`, and `delete-input-router`, each with `--dry-run`, printed their `sc.exe` operations and `Dry run: not calling sc.exe.` No service was created, started, queried, or deleted.
- Risks: temporary loss/duplication/latency of physical input; `SendInput` rejection under UIPI; device hotplug or pipe loss during the bounded hold; a compromised session-0 service attempting to use a predictable pipe name; outdated Interception/anti-cheat incompatibility. The current default pipe DACL plus local/session checks are prototype controls, not the final production authorization model.
- Rollback: before the Interception filter is enabled, all target endpoints must connect successfully. During routing, a missing/negative acknowledgement causes original-stroke reinjection. On normal/error exit the context guard clears filters and destroys the Interception context. A future real service experiment must be bounded to 250–10000 ms, keep an independent recovery input path, then explicitly delete the on-demand service. If the driver itself remains faulty, use the upstream `/uninstall` flow and reboot.

This experiment closes the capture-to-target-session transport gap only. It still cannot create a second local Windows login workplace, bind a WDDM display surface to that workplace, or prove focus/audio/GPU/game isolation.

## Experiment Log Model

`maperlur-core::isolation` includes a serializable experiment log format:

```rust
IsolationExperimentLog
  track: IsolationTrack
  seat_ids: Vec<String>
  observations: Vec<IsolationObservation>
  conclusion: Option<String>

IsolationObservation
  kind: InputRouting | FocusBoundary | WindowBoundary | ClipboardBoundary | AudioRouting | ProcessLifecycle | Performance | Compatibility
  outcome: Pass | Warn | Fail | Unknown
  seat_id?
  summary
  expected
  actual
```

Use this model to record observations from each experiment in a comparable way. For example, if a keyboard assigned to Seat 1 also controls the foreground desktop for Seat 2, record it as `InputRouting` with outcome `Fail`; that evidence points toward needing a HID filter, virtual input stack, session isolation, or VM/streaming approach.

## Minimum Manual Test Matrix

For each track, record at least:

- Two-seat configuration used.
- Device IDs assigned to each seat.
- App/game tested.
- Input API if known: Win32 keyboard/mouse, Raw Input, DirectInput, XInput, SDL, browser, or unknown.
- Display mode: windowed, borderless, exclusive fullscreen, streamed, or VM console.
- Audio path.
- Expected boundary.
- Actual behavior.
- Latency/performance notes.
- Whether the result is acceptable, risky, or blocked.
