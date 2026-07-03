# Isolation Experiments

MaperLur Phase 3 is an experiment stage, not a claim that true Windows multiseat isolation is solved. The goal is to compare isolation tracks with repeatable observations before committing to a privileged service, HID filter driver, RDS/session approach, VM-backed seats, or streaming architecture.

## Experiment Tracks

The tracks are represented in `maperlur-core::isolation` and reported by:

```powershell
cargo run -p maperlur-agent -- isolation-plan
cargo run -p maperlur-service -- plan
```

The GUI also exposes the same report through `Diagnostics` -> `Isolation plan`.

Experiment logs are managed from the agent CLI:

```powershell
cargo run -p maperlur-agent -- experiment-log new --track input-router --seats seat-1,seat-2
cargo run -p maperlur-agent -- experiment-log add --path C:\path\to\log.json --kind input --outcome fail --seat seat-1 --summary "Keyboard also reached the foreground desktop" --expected "Only Seat 1 host receives input" --actual "Foreground desktop received it too"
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

What to test later:

- Whether a signed HID filter can suppress input from one seat before Windows delivers it to another seat.
- Failure behavior if the service or virtual input component crashes.
- Safe uninstall and recovery paths.

Hard limitation:

- This requires WDK work, driver signing, and careful kernel/user-mode boundaries.

### RDS/session isolation

Current support:

- The service model can later own per-seat launch requests.

What to test later:

- Policy-safe session discovery.
- Windows edition and licensing constraints.
- Credential, display, audio, and local device mapping behavior.

Hard limitation:

- Do not bypass Windows licensing or local security policy.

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
