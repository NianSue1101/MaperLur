# MaperLur

MaperLur is an open-source Windows multiseat experiment. The long-term goal is to let several people use one Windows PC at the same time, each with an isolated seat made of their own display, keyboard, mouse, audio devices, and eventually shared high-performance GPU resources.

The first milestone is intentionally smaller: a native Windows seat manager that discovers physical input/display devices, lets an administrator assign them to seats, and saves a configuration that later services and drivers can consume.

## Current Status

- Language: Rust for the user-space core and GUI.
- GUI: egui/eframe native desktop app.
- Implemented now:
  - Raw Input enumeration for keyboards, mice, and other HID devices on Windows.
  - Raw Input event observation for keyboards and mice in a command-line agent.
  - Basic monitor enumeration on Windows.
  - Audio output device enumeration via the Windows `waveOut` API.
  - Seat creation, deletion, naming, and device assignment.
  - Chinese GUI text and Windows CJK font loading for readable Chinese labels.
  - Per-seat keyboard, mouse, display, and audio device assignment.
  - Optional per-seat Windows user assignment for native two-seat session experiments.
  - Seat enable/disable flag; disabled seats are skipped by `Open ready hosts`.
  - Quick setup that fills a seat with the first free keyboard, mouse, display, audio device, and launch command.
  - GUI live input monitor and per-seat virtual pointer sandbox.
  - Per-seat input activity statistics (keyboard/mouse event counts and last-activity timestamps).
  - Hotplug-aware device rescan: newly plugged devices appear without a manual refresh.
  - JSON config persistence under the user config directory.
  - Phase 2 runtime/service planning model and `maperlur-service` prototype skeleton.
  - Phase 3 isolation experiment planning model covering user-mode input, Win32 desktops, HID filter, RDS/session, VM/streaming, and GPU partitioning tracks.
  - Bottom-level keyboard/mouse policy export with explicit backend capability gates. HidHide execution is blocked for keyboard/mouse seats because the official HidHide FAQ says those device paths are unsupported; Interception/custom KMDF work remains experimental.
  - Native two-seat session prerequisite check for two displays, two ready seats, two configured Windows users, and two logged-on sessions; RDP/RDS is reported separately as an optional route.
  - `native-workplace-plan` exports an open-source-only local-workplace architecture, current CCD/WTS evidence, WDK toolchain readiness, and a versioned broker/driver ABI. It explicitly reports that no paid/proprietary runtime backend and no Windows Home RDP Host are required.
  - An inert `MaperLurWorkplace` KMDF source scaffold now exposes only `QueryCapabilities`; every display/input/workplace mutation returns `STATUS_NOT_IMPLEMENTED`. The shared Rust/C ABI has 24-byte request/response layout tests. No driver has been built, installed, loaded, or started.
  - A credential-free native-workplace broker state machine rejects session 0, user/session mismatches, non-`WinSta0\\default` desktops, cross-session bindings, and activation before both display and input are attached. It defines the privileged workflow but does not yet create a second Windows session.
  - Read-only Interception driver inventory and Raw Input mapping, plus an explicitly gated 250–10000 ms suppression/reinjection loopback experiment owned by the service process.
- Not implemented yet:
  - Real desktop/session isolation.
  - A built, signed, installed, or loaded `MaperLurWorkplace` driver. The current machine is missing the WDK kernel toolchain and the official NuGet restore was deferred by Windows game mode.
  - Per-seat cursor/input injection.
  - Real audio routing to a chosen endpoint per seat (audio is enumerable and assignable now; routing is still a future task).
  - Real Windows Service Control Manager integration for `maperlur-service`.
  - Kernel HID filtering or any other true input suppression path.
  - GPU partitioning, GPU virtualization, or game-ready isolation.

See [ROADMAP.md](ROADMAP.md) for the phase-by-phase plan, [docs/isolation-experiments.md](docs/isolation-experiments.md) for the Phase 3 experiment matrix, [docs/rds-references.md](docs/rds-references.md) for RDS/RDP reference projects, [docs/hidhide-setup.md](docs/hidhide-setup.md) for HidHide setup, and [docs/gui-localization.md](docs/gui-localization.md) for Chinese GUI/font maintenance notes.

## Run

```powershell
cargo run -p maperlur-gui
```

Command-line discovery and live Raw Input observation:

```powershell
cargo run -p maperlur-agent -- scan
cargo run -p maperlur-agent -- listen-input
cargo run -p maperlur-agent -- listen-input --duration-ms 5000 --config C:\path\to\seats.json
cargo run -p maperlur-agent -- quick-setup
cargo run -p maperlur-agent -- quick-setup --dry-run
cargo run -p maperlur-agent -- aster-setup --dry-run --user1 DESKTOP\alice --user2 DESKTOP\bob
cargo run -p maperlur-agent -- aster-setup --user1 DESKTOP\alice --user2 DESKTOP\bob
cargo run -p maperlur-agent -- process-probe
cargo run -p maperlur-agent -- native-workplace-plan
cargo run -p maperlur-agent -- native-workplace-plan --json
cargo run -p maperlur-agent -- two-seat-plan
cargo run -p maperlur-agent -- aster-plan
cargo run -p maperlur-agent -- aster-plan --json
cargo run -p maperlur-agent -- aster-guide
cargo run -p maperlur-agent -- sessions --json
cargo run -p maperlur-agent -- users
cargo run -p maperlur-agent -- rds-diagnostics --json
cargo run -p maperlur-agent -- rdp-login-plan --json
cargo run -p maperlur-agent -- open-rdp-login
cargo run -p maperlur-agent -- open-hosts --dry-run
cargo run -p maperlur-agent -- runtime-plan
cargo run -p maperlur-agent -- isolation-plan
cargo run -p maperlur-agent -- input-filter-plan
cargo run -p maperlur-agent -- input-filter-plan --backend hidhide --output .\maperlur-input-policy.json
cargo run -p maperlur-agent -- input-filter-guide
cargo run -p maperlur-agent -- input-filter-guide --json
cargo run -p maperlur-agent -- input-baseline-check
cargo run -p maperlur-agent -- hidhide-status
cargo run -p maperlur-agent -- interception-inventory --json
cargo run -p maperlur-agent -- interception-mapping --json
cargo run -p maperlur-agent -- input-filter-apply --backend hidhide --dry-run
cargo run -p maperlur-agent -- input-filter-apply --backend hidhide --apply
cargo run -p maperlur-agent -- input-filter-apply --backend hidhide --apply --hold
cargo run -p maperlur-agent -- gpu-probe
cargo run -p maperlur-agent -- validate-config
cargo run -p maperlur-service -- run-once
cargo run -p maperlur-service -- plan
cargo run -p maperlur-service -- export-plan --output .\maperlur-plan.json
cargo run -p maperlur-service -- launch-hosts --dry-run
cargo run -p maperlur-service -- input-filter-broker --dry-run
cargo run -p maperlur-service -- input-filter-broker --dry-run --observe-ms 5000
cargo run -p maperlur-service -- input-filter-broker --dry-run --observe-ms 5000 --observation-output .\input-routing-observation.json
cargo run -p maperlur-service -- interception-loopback --dll C:\absolute\path\interception.dll --dry-run --json
# Execute only with an independent, tested recovery keyboard/mouse or remote administration path:
cargo run -p maperlur-service -- interception-loopback --dll C:\absolute\path\interception.dll --hold-ms 1000 --execute --confirm-recovery-input
# Route only after two target Windows sessions and their seat-host endpoints already exist:
cargo run -p maperlur-service -- interception-route --dll C:\absolute\path\interception.dll --dry-run --json
cargo run -p maperlur-service -- parsec-vdd
# Explicitly add one Parsec VDD display and keep it alive until this process stops:
cargo run -p maperlur-service -- parsec-vdd --execute --hold
# Read all Windows CCD paths and validate an extended topology without applying it:
cargo run -p maperlur-service -- display-topology --json
# Run these only after foreground games/capture have stopped and the operator explicitly approves a display change:
cargo run -p maperlur-service -- display-topology --apply-extend --confirm-display-change
cargo run -p maperlur-service -- display-topology --rollback-database --confirm-display-change
cargo run -p maperlur-service -- install-input-router --dll C:\absolute\path\interception.dll --hold-ms 1000 --dry-run
cargo run -p maperlur-service -- start-input-router --dry-run
cargo run -p maperlur-service -- query-input-router --dry-run
cargo run -p maperlur-service -- delete-input-router --dry-run
cargo run -p maperlur-agent -- input-baseline-check --observation .\input-routing-observation.json
cargo run -p maperlur-agent -- input-routing-observation --path .\input-routing-observation.json
cargo run -p maperlur-agent -- experiment-log import-input-routing --observation .\input-routing-observation.json --create
cargo run -p maperlur-service -- input-filter-broker --execute --hold
cargo run -p maperlur-service -- launch-session-hosts
cargo run -p maperlur-service -- launch-session-hosts --output .\session-host-plan.json
cargo run -p maperlur-service -- install-session-launcher --dry-run
cargo run -p maperlur-service -- start-session-launcher --dry-run
cargo run -p maperlur-service -- query-session-launcher --dry-run
cargo run -p maperlur-service -- delete-session-launcher --dry-run
cargo run -p maperlur-service -- events
cargo run -p maperlur-seat-host -- --seat seat-1
```

`listen-input` reports per-device keyboard and mouse events and labels them with the matching seat from the saved config when possible. It does not suppress normal Windows input delivery yet.

For the fastest prototype path, run `quick-setup --dry-run` first to preview changes, then run `quick-setup` or press `Quick setup` in the GUI. It repairs stale input/display/audio assignments that are not present in the current device snapshot, fills missing items on the selected seat using devices that are not already assigned to another seat, then saves the config unless `--dry-run` is present. For the native two-seat path, run `users` to list local Windows account names, then run `two-seat-setup --dry-run --user1 DESKTOP\alice --user2 DESKTOP\bob` or click the GUI `预演双座位` button to preview, followed by `two-seat-setup --user1 DESKTOP\alice --user2 DESKTOP\bob` or the GUI `准备双座位` button when the preview looks right. The older `aster-*` command names remain temporary compatibility aliases for MaperLur's own planning code; they do not call, license, or depend on ASTER. The preview reports the post-setup native readiness stage count, session-host dry-run readiness, launcher-experiment readiness, and the recommended next action. That creates/enables the first two seats, repairs stale device references, fills free keyboard/mouse/display/audio/launch-command assignments where possible, and leaves any missing Windows user assignments visible for correction. In the GUI, the `Windows 用户` field includes a local-user picker and marks disabled accounts so you do not accidentally bind a seat to `Guest`, `DefaultAccount`, or another disabled account.

For the native local path, each seat can be assigned a `Windows user` in the GUI. Run `maperlur-agent two-seat-plan` or press `原生双座席计划` in the GUI diagnostics panel to check the minimum real prerequisites: two physical displays, two usable extended display rectangles, two ready seats, two distinct configured Windows users, and two real logged-on Windows sessions. The CLI plan also consumes the read-only Windows CCD change plan: when an installed Parsec target is available but cloned, its recommended action points to `maperlur-service display-topology --json` instead of pretending another device must be installed. It never applies the topology. The plan includes a structured readiness report with stage progress, `ready_for_session_host_dry_run`, `ready_for_launcher_experiment`, one recommended next action, the optional CCD change plan, and a topology-probe error field; pass `--json` to export it. RDP is an optional session-creation alternative, not the architecture of the native target. `maperlur-agent rds-diagnostics` therefore classifies only eligibility for the RDP/RDS route: Windows Home remains blocked as a local RDP host, while that result does not declare a future native local multiseat driver/workplace route impossible. Windows Server RDS, [Azure Virtual Desktop multi-session](https://learn.microsoft.com/en-us/azure/virtual-desktop/overview), and licensed VMs remain optional alternatives; MaperLur does not patch Windows client RDP limits. The primary unresolved capability is still a native local workplace/session mechanism that can present two independent login desktops on two displays. `maperlur-agent native-workplace-plan --json` is the authoritative open-source-only architecture/readiness report. The GUI `会话 dry-run` button shows which seat host command would be launched into each already-existing matched Windows session before any privileged action. `maperlur-agent sessions` lists current sessions through WTS API. The second desktop must belong to the second Windows user; two windows inside one user session are not the target experience.

The GUI also shows a `Seat sandbox` area. Each seat has an independent virtual pointer driven only by the mouse devices assigned to that seat, plus live keyboard/mouse event counts so you can see which seat is being used. This is a user-mode proof of seat-specific input routing; it is not OS-level cursor isolation yet.

The input list marks devices that recently produced Raw Input events. Move a mouse or press a key, then use `Use latest` to assign that physical device to the selected seat.

`maperlur-seat-host` opens a separate native window for one configured seat. It uses the same Raw Input listener and virtual pointer map as the GUI, which makes it the first prototype of a per-seat host surface. It can also launch the seat's configured command with `MAPERLUR_SEAT_ID`, `MAPERLUR_SEAT_NAME`, and display bounds environment variables. On Windows, the launcher uses `CreateProcessW` with startup position and size hints when the seat has a display assignment. It is still a user-mode demo window, not a separate Windows session or kernel-isolated input path.

From the GUI, select a seat and use `Open host` to launch that seat's host window.
When a seat has a display assignment, the GUI passes that monitor's Windows coordinates to the host so the host window opens on the intended screen. Launching `maperlur-seat-host` directly also attempts to resolve the seat's saved display assignment from the current monitor scan.
Use `Open ready hosts` in the GUI, or `maperlur-agent open-hosts`, to start one host window for every seat that passes readiness checks.

For Windows desktop boundary experiments:

```powershell
cargo run -p maperlur-agent -- desktop-probe
cargo run -p maperlur-agent -- process-probe --display-bounds 0,0,1280,720
```

The seat host also has an experimental `Start on desktop` button. It creates a hidden Win32 desktop and launches the configured command there. This proves the API path, but it does not make a visible independent local workplace yet.

For Phase 2 service work, `maperlur-service run-once` loads the config, scans devices, evaluates seat launch readiness, and prints the runtime/isolation plans. `maperlur-service watch` repeats that planning cycle for development diagnostics. `maperlur-service export-plan` writes the same runtime/isolation report as JSON, and `maperlur-service launch-hosts --dry-run` shows which ready seat-host windows would be launched. `maperlur-service parsec-vdd` performs a read-only probe of an already installed Parsec Virtual Display Adapter; only `--execute --hold` or bounded `--execute --hold-ms N` adds a display, pings it every 50 ms, and removes it when the process stops. It never installs or enables a driver. `maperlur-service display-topology` queries Windows CCD paths, captures a read-only summary of the current active-path restore point, and validates `SDC_TOPOLOGY_EXTEND` without applying it. Temporary extend and database rollback are separate actions that require both an action flag and `--confirm-display-change`. Before apply, the service keeps the exact active paths and modes in memory, waits up to five seconds for two non-overlapping rectangles, and on failed verification first restores that supplied configuration; only a failed exact restore falls back to the CCD database. These actions can move windows or interrupt games and capture, so they must not run while the foreground desktop is in use. `maperlur-service input-filter-broker --dry-run` shows the service-side HidHide owner-process plan, `--observe-ms N` starts Raw Input observation and reports which configured seat produced keyboard/mouse events, and `--execute --hold` is the long-running experiment shape that keeps HidHide session blacklist entries alive while the broker process runs. `maperlur-service launch-session-hosts` performs the ASTER-path dry-run: it combines ready seats with matched WTS session ids and prints the exact seat-host command line that would be launched in each user's session. Passing `--execute` explicitly attempts `WTSQueryUserToken` plus `CreateProcessAsUserW`; this is expected to require LocalSystem/service privileges and is not a licensing or policy bypass. A logged-on but disconnected session can be used only for an explicit process-staging experiment with `--execute --allow-disconnected-staging`; it is not accepted as a visible interactive workplace and never receives routed seat input. For the LocalSystem privilege boundary, `install-session-launcher` can create an on-demand SCM service whose `binPath` calls `run-session-launcher-service`; that entry point reports real SCM service status, then runs `launch-session-hosts --execute` once. Use `--dry-run` first to inspect the `sc.exe create` command. Service actions append a JSON event log, and `maperlur-service events` prints recent entries.

For Phase 3 isolation work, `isolation-plan` reports the status, next step, and risk for the user-mode input router, Win32 desktop boundary, native keyboard/mouse filter driver, RDS/session, VM/streaming, and GPU partitioning tracks. `input-filter-plan` compiles seat keyboard/mouse assignments into a driver-facing policy and probes Interception or a future signed `MaperLurInputFilter`. `interception-inventory` explicitly and briefly opens only detected `\\.\interception00`–`19` devices and sends upstream's read-only `GET_HARDWARE_ID` request; it never sets filters/events or injects input. `interception-mapping` then compares those identities with configured Raw Input paths and refuses ambiguous same-model matches instead of relying on enumeration order. The resulting unique matches are only a gate for the next experiment, not proof of isolation. HidHide is still detected for controller/HID research, but is never accepted as keyboard/mouse readiness: its official [FAQ](https://docs.nefarius.at/projects/HidHide/FAQ/) explicitly says it cannot hide keyboards or mice. `input-filter-apply --backend hidhide` therefore remains blocked for seat keyboard/mouse policies even when HidHide is installed. `input-baseline-check`, Raw Input observation JSON, and experiment logs remain useful capture evidence, but the GUI execute action stays disabled until a real keyboard/mouse backend proves suppression, per-seat reinjection, and rollback. Interception is only a compatibility experiment because it is old, has driver/anti-cheat risks, and uses a nontrivial dual license; the supported long-term target is a signed KMDF keyboard/mouse filter based on Microsoft's documented class-filter model and input-driver samples.

`interception-route` is the first real cross-session input prototype. A LocalSystem/session-0 broker captures one of the four uniquely mapped physical keyboard/mouse streams, sends a versioned packet over a per-seat named pipe, and waits for the seat host inside the configured target Windows session to acknowledge a successful `SendInput` call. Only that positive, sequence-matched acknowledgement suppresses the original Interception stroke; connection, decoding, injection, UIPI, or acknowledgement failure falls back to reinjecting the original stroke. The broker connects every destination before enabling a non-zero Interception filter, limits execution to 250–10000 ms, and records dry-run/start/completion/failure events. `install-input-router` creates a separate demand-start LocalSystem experiment service only when run without `--dry-run`; its lifecycle remains explicit. This prototype does not create the second Windows login session or an ASTER-style display workplace. Its current pipe authorization combines local-only pipes, target/session-id checks, session-0 client checks, and the Windows default pipe DACL; a production build still needs an explicit logon-SID DACL and stronger service identity authentication.

For future game-ready GPU work, `gpu-probe` prints read-only diagnostics for video controllers, the Hyper-V optional feature, and the `Get-VMHostPartitionableGpu` GPU-P command when available.

The GUI includes live diagnostics and capture evidence. `检测HidHide` is a negative-capability/controller research check, and `安装HidHide（仅手柄实验）` is explicitly not a keyboard/mouse solution. `过滤观察` remains available for Raw Input evidence, while keyboard/mouse execute is disabled until an actual filter backend is ready. The guide now recommends Interception/custom KMDF evaluation rather than HidHide installation.

Each seat has a readiness status. A seat is considered ready for the current prototype when it has a keyboard, mouse, display, audio device, and launch command assigned. `validate-config` prints the same readiness checks from the command line.

The GUI `真实会话实验` action is the explicit end-to-end LocalSystem session-launch entry. It refuses blocked ASTER/session plans without elevation, requires a second confirmation when ready, then opens UAC and runs install/start/query plus service-event inspection for a dedicated on-demand experiment service. It does not enable RDS, change policy/firewall, install drivers, or bypass Windows licensing.

`rdp-login-plan` closes the missing-session gap only on supported concurrent-session hosts: it selects the configured user that lacks an active/connected session, checks host eligibility plus the existing RDS listener/policy diagnostics, requires that seat's usable display rectangle, and builds a versioned credential-free login plan. The default `--route local` uses local diagnostics. For a separate supported host, use `--route windows-server-rds|licensed-vm --target HOST [--port N] [--user DOMAIN\\USER]`; MaperLur performs a read-only TCP reachability probe and does not incorrectly apply the local Home/client classification to that remote target. TCP reachability is not accepted as proof of licensing, RDS roles, CALs, or guest isolation. The `avd` route stays blocked until workspace/feed and broker metadata are implemented. `open-rdp-login` writes a `.rdp` file containing the target, username, credential prompt, and seat display resolution, then opens `mstsc` and positions its window on that display; passwords are never stored. The GUI exposes the same route, target, port, and optional remote-user controls next to `登录第二用户`. Windows Home/client local host classifications, unreachable remote targets, missing display bounds, or policy blockers remain hard failures. The file fields follow Microsoft's documented [supported RDP properties](https://learn.microsoft.com/en-us/azure/virtual-desktop/rdp-properties), and `mstsc /prompt` is documented in the official [`mstsc` command reference](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/mstsc).

## Why This Starts With Device Assignment

Windows Raw Input can identify individual keyboards and mice but cannot suppress their normal system delivery. Real ASTER-like behavior therefore requires a keyboard/mouse class filter plus per-seat reinjection. `input-filter-plan` remains policy-first and non-mutating. Interception can inform a reversible prototype, but the long-term service must supervise a signed MaperLur KMDF filter and an emergency recovery path.

See [docs/research.md](docs/research.md) and [docs/architecture.md](docs/architecture.md).
