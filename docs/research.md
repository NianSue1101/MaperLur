# Research Notes

Last checked: 2026-07-13.

## Similar Products And Projects

### ASTER

ASTER is a commercial Windows multiseat product for Windows 11/10/8/7. Its site describes independent local workplaces on one PC, with separate monitors, keyboards, mice, optional audio/camera/game devices, and up to six simultaneous users depending on edition.

Source: https://www.ibik.ru/

Takeaway for MaperLur: the target UX is clear, but ASTER appears to rely on low-level Windows integration that is not available through ordinary GUI APIs alone.

Project constraint: ASTER is commercial and is not a MaperLur runtime dependency, optional backend, library, service, or deployment prerequisite. Public behavior and locally observed static metadata may be used only to understand the capability boundary. MaperLur's implementation must remain free/open-source and must work without an ASTER license or installation. Historical `aster-*` CLI aliases refer only to MaperLur's own planning code and are being replaced by `two-seat-*`/`native-workplace-plan` names.

### DuoStream/Duo

Duo is an active Windows-oriented multiseat streaming project. Its GitHub page describes independent desktops for multiple game streaming users, built around TermWrap, Sunshine, Moonlight, custom drivers, and patched libraries. It is not the same as local wired multiseat, but it is highly relevant for high-performance gaming and per-user desktop separation.

Source: https://github.com/DuoStream/Duo

Takeaway for MaperLur: for gaming, a streaming/session model may reach useful results earlier than pure local desktop multiplexing. It also proves that modern Windows gaming multiseat often needs custom drivers or patched components.

Reusable ideas:
- Treat gaming as a session/streaming problem before assuming pure local window
  multiplexing is enough.
- Keep a clear separation between seat/session orchestration and the eventual
  capture/streaming backend, so MaperLur can test Sunshine/Moonlight-like
  routes without baking them into the core config format.
- Study driver and library patch boundaries as manual experiment tracks, not as
  hidden default behavior.

### Looking Glass

Looking Glass is a low-latency KVM frame relay project for guests with GPU passthrough. It is Linux/KVM centered rather than native Windows multiseat, but it is relevant to future high-performance display capture and GPU isolation research.

Source: https://github.com/gnif/LookingGlass

Takeaway for MaperLur: VM-based approaches can isolate users well, but GPU passthrough/partitioning and local peripheral routing are a different product shape than one native Windows desktop split into seats.

### RDP Wrapper / SuperRDP

RDP Wrapper and SuperRDP are open-source RDS-related projects that explore
multi-session behavior on consumer Windows builds.

Sources:
- https://github.com/stascorp/rdpwrap
- https://github.com/asmtron/rdpwrap
- https://github.com/anhkgg/SuperRDP

Takeaway for MaperLur: RDS-style multiple Windows sessions are central to the
"another desktop logs in as another user" requirement, but patch/bypass tools
carry licensing, policy, and Windows-update compatibility risk. MaperLur should
reuse the diagnostic lessons: report service state, session state, listener
state, Windows edition/policy blockers, and per-build fragility. It should not
silently patch Terminal Services or depend on offset tables as a normal runtime
path.

### Windows MultiPoint / RDS Concepts

Microsoft's window station documentation states that the interactive window station is the only station that can display UI or receive user input in a session, and Remote Desktop Services creates a separate session with its own interactive `WinSta0`.

Sources:
- https://learn.microsoft.com/en-us/windows/win32/winstation/window-stations
- https://learn.microsoft.com/en-us/windows/win32/winstation/desktops

Takeaway for MaperLur: ordinary Win32 desktops are not enough for simultaneous local visible seats, because only one desktop in an interactive station receives input at a time. True user separation likely needs separate Windows sessions, virtualization, or low-level mediation.

## Useful Windows APIs

### Raw Input

Raw Input can enumerate attached keyboards, mice, and HID devices, and can receive input events with a device identity.

Sources:
- https://learn.microsoft.com/en-us/windows/win32/inputdev/raw-input
- https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getrawinputdevicelist

Immediate use:
- Device discovery.
- Per-device assignment UI.
- Later input router prototype.

Limit:
- Raw Input observes and receives device-specific input, but does not by itself stop Windows from also delivering keyboard/mouse input to the foreground desktop.

### Bottom-Level Input Filtering Candidates

Raw Input is not enough for ASTER-like isolation because it does not suppress normal delivery. The bottom-level path needs either a reusable filter backend or a MaperLur-signed filter driver.

Sources:
- https://github.com/oblitum/Interception
- https://github.com/nefarius/HidHide
- https://raw.githubusercontent.com/nefarius/HidHide/master/DEVELOPER.md
- https://docs.nefarius.at/projects/HidHide/FAQ/
- https://github.com/microsoft/Windows-driver-samples/tree/main/input/kbfiltr

Immediate use:
- `input-filter-plan` compiles MaperLur seat assignments into a future driver-facing policy.
- HidHide-style allow lists are a practical reference for supported controller/HID devices, but not for keyboard/mouse seats.
- HidHide's developer guide documents a WDM control device at `\\.\HidHide`, IOCTL-based list operations, and a session blacklist designed for feeder applications. Session blacklist entries live only in kernel memory, are owned by the issuing process, and are automatically removed when that process exits, making them safer for a MaperLur experiment than mutating the user's persistent HidHide blacklist.
- `input-filter-apply --backend hidhide --dry-run` translates the MaperLur policy into those session-blacklist operations without opening the driver or changing persistent configuration.
- HidHide's official FAQ explicitly states that it cannot hide mice or keyboards because those inputs travel through different Windows paths. Therefore `input-filter-apply --backend hidhide` must remain blocked for MaperLur seat keyboard/mouse policies. The existing IOCTL implementation is retained only for supported controller/HID research and must not be cited as ASTER input-isolation evidence.
- Because session blacklist ownership is tied to the caller process, `input-filter-apply --apply --hold` keeps the process alive for foreground experiments. The production shape should be a supervised `maperlur-service` broker that keeps ownership while it captures Raw Input and emits per-seat virtual input.
- Interception is useful prior art for low-level keyboard/mouse interception, but it has a higher install/recovery risk profile.
- Microsoft's `kbfiltr` sample is the official WDK reference shape for a keyboard filter driver.

Boundary:
- MaperLur must not silently install, enable, or modify any input filter driver.
- MaperLur must not assume exclusive ownership of an existing HidHide installation or overwrite a user's permanent allow/block lists.
- The keyboard/mouse path must instead evaluate Interception as a high-risk compatibility prototype and prioritize Microsoft's keyboard/mouse class-filter model plus a signed MaperLur KMDF driver for the supported implementation.
- Interception's upstream `library/interception.c` opens `\\.\interception00` through `\\.\interception19`. MaperLur detection now queries those DOS device names read-only instead of assuming a Windows service literally named `Interception`; this also works when the PowerShell service probe is unavailable.
- `maperlur-agent interception-inventory` is an explicit, non-background probe. For each detected control device it uses the upstream `GET_HARDWARE_ID` IOCTL, closes the handle immediately, and exports device number, keyboard/mouse kind, hardware ID, errors, and a conservative mapping gate as versioned JSON. It deliberately never calls `SET_EVENT`, `SET_FILTER`, `READ`, or `WRITE`.
- Upstream numbers keyboards as 1–10 and mice as 11–20. Even when two identities of each kind are available, the inventory only permits the next identity-matching experiment; it does not prove that a Raw Input path and an Interception path refer to the same physical device.
- `maperlur-agent interception-mapping --json` performs that conservative correlation against the current configuration and Raw Input snapshot. A match counts only when exactly one same-kind Raw Input path has the hardware-ID prefix and that Raw Input device is not claimed by multiple Interception slots; identical-device ambiguity stays blocked.
- Any driver experiment must be explicit, administrator-triggered, reversible, and documented with recovery steps.

### Window Stations And Desktops

Window stations and desktops are securable objects. A desktop contains windows, menus, hooks, and a logical display surface. Microsoft documents that only one desktop of the interactive station is active and receives input at a time.

Sources:
- https://learn.microsoft.com/en-us/windows/win32/winstation/window-stations
- https://learn.microsoft.com/en-us/windows/win32/winstation/desktops

Immediate use:
- Research branch for launching per-seat shells on separate desktops.

Limit:
- Separate desktops alone are not a complete local multiseat solution.

### Native Windows multiseat evidence

ASTER's public behavior confirms that Windows Home's missing RDP Host feature is not, by itself, a technical prohibition on a third-party local multiseat product. Its official guide starts additional workplaces on additional monitors, presents a Windows welcome screen on each, and binds local or domain accounts per workplace:

- https://www.dokwiki.ibik.ru/en/v3/core/ugd/ugd_config
- https://www.dokwiki.ibik.ru/en/v2/core/gui/gui_logininfo
- https://www.dokwiki.ibik.ru/en/v3/core/faq/faq_config

Its official version history also shows the actual engineering scope: an ASTER driver, Windows-build-specific support, user-session management, monitor/WDDM/DirectX handling, GPU isolation, login-screen integration, HID routing, and BSOD fixes. This is evidence that ASTER is not merely an RDP client or two ordinary windows:

- https://ibiksoft.com/download-aster-multiseat-software/

Duo is useful comparison material but is a different architecture. Its own repository describes independent desktops built around TermWrap, Sunshine, Moonlight, display drivers, and library patches. TermWrap describes itself as an RDPWrap rewrite, so Duo's concurrent streamed sessions must not be presented as proof of an open-source ASTER-compatible native physical-monitor implementation:

- https://github.com/DuoStream/Duo
- https://github.com/llccd/TermWrap

Implication for MaperLur: keep RDP/RDS and VM/streaming as optional routes, but the native target needs its own workplace/session broker plus display, input, audio, and GPU/session routing. Ordinary WTS enumeration and `CreateProcessAsUserW` can operate inside sessions that already exist; they cannot create ASTER-style additional local login workplaces by themselves.

### Open MaperLur native-workplace boundary

The new `native-workplace-plan` makes the self-developed route explicit and machine-readable. Its invariants are `open_source_only=true`, `external_paid_backend_used=false`, and `windows_home_rdp_host_required=false`.

The architecture is split deliberately:

- A privileged user-mode broker owns authentication and Windows session lifecycle. Credentials remain inside the supported Winlogon/LSA/Credential Provider boundary and must never be sent to a kernel driver.
- A future `MaperLurWorkplace` KMDF driver owns only workplace records plus display/input binding and enforcement. The ABI uses fixed-width identifiers and a versioned 24-byte request header.
- The initial inert driver source implements only `QueryCapabilities`. `PrepareWorkplace`, display/input attachment, activation, deactivation, and destruction currently return `STATUS_NOT_IMPLEMENTED`; this prevents a source scaffold from being mistaken for working multiseat isolation.
- The control device must be restricted to LocalSystem and elevated administrators, validate ABI/version/size/request id, and fail safe back to the physical console before releasing bindings.
- A credential-free broker state machine now enforces the intended order: target user/session observation, same-session `WinSta0\\default` verification, display and input attachment, then activation. It rejects session 0, wrong users, cross-session events, and premature activation. This is a tested orchestration contract, not a session creator.

Microsoft's window-station documentation explains why an ordinary service-created station is insufficient: the system associates the interactive `WinSta0\\default` with an interactive user logon, while service-created stations are noninteractive. Credential Providers collect and serialize credentials but are not enforcement mechanisms. Therefore the unsolved broker/session-manager boundary cannot be replaced by `CreateDesktop`, an invisible service window station, or a password-bearing driver IOCTL.

Official sources:

- https://learn.microsoft.com/en-us/windows/win32/winstation/window-station-and-desktop-creation
- https://learn.microsoft.com/en-us/windows/win32/secauthn/credential-providers-in-windows
- https://learn.microsoft.com/en-us/windows-hardware/drivers/install-the-wdk-using-nuget
- https://learn.microsoft.com/en-us/windows-hardware/drivers/download-the-wdk

Current toolchain evidence on 2026-07-13: Windows SDK 10.0.26100.0, MSBuild, MSVC, and SignTool exist, but WDK kernel headers/libraries, KMDF headers, and Inf2Cat do not. The WDK NuGet project is pinned to the current official x64 package `10.0.28000.1839`. Windows game mode paused the low-priority BITS acquisition at zero bytes, so it was not bypassed with a foreground/full-speed download. The shared C ABI header still compiled cleanly with MSVC `/W4 /WX`; full driver build currently fails early and accurately with `MSB8020` because `WindowsKernelModeDriver10.0` is not restored. No driver was built, signed, installed, loaded, or started.

### Cross-session input transport prototype

Microsoft documents `SendInput` as inserting keyboard/mouse events into the input stream and explicitly warns that UIPI permits injection only into applications at an equal or lower integrity level. A successful return count is therefore required evidence for each routed event, but it is not proof that elevated applications, games, Raw Input consumers, exclusive fullscreen, or anti-cheat paths will accept the input:

- https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput

Named pipes provide the current broker-to-seat-host transport. Windows exposes both client and server terminal-session ids for a pipe, which lets each side reject an endpoint in the wrong Windows session:

- https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getnamedpipeclientsessionid
- https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getnamedpipeserversessionid

Microsoft's pipe security guidance says the default DACL grants full control to LocalSystem, administrators, and the creator owner, but also grants read access more broadly; it recommends a logon SID in the DACL when access must be restricted by terminal-services session. MaperLur currently requests duplex access, rejects remote clients, verifies the target server session, and requires the broker client to be in session 0. Those are useful prototype gates, but the production service should create an explicit logon-SID/System DACL and authenticate the expected service identity rather than relying on a predictable pipe name and session id alone:

- https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights

The resulting safety invariant is deliberate: capture first, deliver and acknowledge second, suppress the original event last. If connection, protocol decoding, `SendInput`, or acknowledgement fails, the broker reinjects the original Interception stroke. This transport can target sessions that already exist; it does not create an additional local login session or solve WDDM display ownership.

### Audio Output Enumeration

The legacy waveform-audio API (`waveOutGetNumDevs` / `waveOutGetDevCapsW`) enumerates audio output devices without COM and is used now for seat audio assignment. On modern Windows it surfaces the active render endpoints (the same devices shown in the volume mixer).

The proper long-term API is WASAPI (`IMMDeviceEnumerator`), which exposes stable endpoint IDs, per-endpoint property stores, and the volume/policy controls needed for real per-seat audio routing. It requires COM initialization, which is more involved through raw `windows-sys` FFI.

Sources:
- https://learn.microsoft.com/en-us/windows/win32/multimedia/waveform-audio
- https://learn.microsoft.com/en-us/windows/win32/coreaudio/mmdevice-api

Immediate use:
- Enumerate render endpoints so an admin can assign one audio device per seat.

Limit:
- Enumeration is not routing. Actually sending a seat's audio to a chosen endpoint, or muting it for other seats, needs WASAPI endpoint activation and policy work that is not implemented yet.
- The `waveOut` device index is not guaranteed to be stable across reboots or hotplug events.

### GPU Partitioning

Microsoft documents Hyper-V GPU partitioning for Windows Server 2025, with requirements including Hyper-V, partitionable drivers, SR-IOV, IOMMU/DMA support, and PowerShell tooling such as `Get-VMHostPartitionableGpu`.

Source: https://learn.microsoft.com/en-us/windows-server/virtualization/hyper-v/partition-assign-vm-gpu

Immediate use:
- Future feasibility checks for VM-backed seats.

Limit:
- GPU-P is primarily documented for Hyper-V VM assignment. It does not automatically solve local multi-user Windows sessions or consumer GPU/game anti-cheat compatibility.

## Main Technical Risks

1. Input isolation: Raw Input identifies devices but does not exclusively route them.
2. Session/display isolation: Win32 desktops are not equal to independent local visible users.
3. Driver signing: kernel HID filtering or virtual input devices may require signed drivers.
4. GPU sharing: consumer driver support, anti-cheat systems, encoder limits, and Windows licensing can block gaming scenarios.
5. Security: cross-user clipboard, window messages, credentials, audio, camera, USB, and filesystem access all need clear boundaries.
6. Compatibility: games often use DirectInput, Raw Input, XInput, anti-cheat, exclusive fullscreen, and capture APIs differently.
