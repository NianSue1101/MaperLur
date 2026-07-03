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
  - Per-seat keyboard, mouse, display, and audio device assignment.
  - Seat enable/disable flag; disabled seats are skipped by `Open ready hosts`.
  - Quick setup that fills a seat with the first free keyboard, mouse, display, audio device, and launch command.
  - GUI live input monitor and per-seat virtual pointer sandbox.
  - Per-seat input activity statistics (keyboard/mouse event counts and last-activity timestamps).
  - Hotplug-aware device rescan: newly plugged devices appear without a manual refresh.
  - JSON config persistence under the user config directory.
- Not implemented yet:
  - Real desktop/session isolation.
  - Per-seat cursor/input injection.
  - Real audio routing to a chosen endpoint per seat (audio is enumerable and assignable now; routing is still a future task).
  - GPU partitioning, GPU virtualization, or game-ready isolation.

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
cargo run -p maperlur-agent -- process-probe
cargo run -p maperlur-agent -- open-hosts --dry-run
cargo run -p maperlur-agent -- gpu-probe
cargo run -p maperlur-agent -- validate-config
cargo run -p maperlur-seat-host -- --seat seat-1
```

`listen-input` reports per-device keyboard and mouse events and labels them with the matching seat from the saved config when possible. It does not suppress normal Windows input delivery yet.

For the fastest prototype path, run `quick-setup` or press `Quick setup` in the GUI. It only fills missing items on the selected seat, using devices that are not already assigned to another seat, then saves the config.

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

For future game-ready GPU work, `gpu-probe` prints read-only diagnostics for video controllers, the Hyper-V optional feature, and the `Get-VMHostPartitionableGpu` GPU-P command when available.

The GUI includes a `Diagnostics` panel with live input/display/audio device counts plus `Desktop probe` and `GPU probe` actions. These checks are read-only except for launching a short-lived process on a temporary hidden desktop for the desktop boundary probe.

Each seat has a readiness status. A seat is considered ready for the current prototype when it has a keyboard, mouse, display, audio device, and launch command assigned. `validate-config` prints the same readiness checks from the command line.

## Why This Starts With Device Assignment

Windows exposes Raw Input APIs that can identify individual keyboards, mice, and HID devices. That is the first reliable layer we can build without a driver. Real ASTER-like behavior requires a deeper stack: process/session orchestration, desktop/display control, filtered input routing, and possibly a signed kernel driver for HID isolation.

See [docs/research.md](docs/research.md) and [docs/architecture.md](docs/architecture.md).
