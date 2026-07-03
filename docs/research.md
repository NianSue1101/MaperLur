# Research Notes

Last checked: 2026-07-03.

## Similar Products And Projects

### ASTER

ASTER is a commercial Windows multiseat product for Windows 11/10/8/7. Its site describes independent local workplaces on one PC, with separate monitors, keyboards, mice, optional audio/camera/game devices, and up to six simultaneous users depending on edition.

Source: https://www.ibik.ru/

Takeaway for MaperLur: the target UX is clear, but ASTER appears to rely on low-level Windows integration that is not available through ordinary GUI APIs alone.

### DuoStream/Duo

Duo is an active Windows-oriented multiseat streaming project. Its GitHub page describes independent desktops for multiple game streaming users, built around TermWrap, Sunshine, Moonlight, custom drivers, and patched libraries. It is not the same as local wired multiseat, but it is highly relevant for high-performance gaming and per-user desktop separation.

Source: https://github.com/DuoStream/Duo

Takeaway for MaperLur: for gaming, a streaming/session model may reach useful results earlier than pure local desktop multiplexing. It also proves that modern Windows gaming multiseat often needs custom drivers or patched components.

### Looking Glass

Looking Glass is a low-latency KVM frame relay project for guests with GPU passthrough. It is Linux/KVM centered rather than native Windows multiseat, but it is relevant to future high-performance display capture and GPU isolation research.

Source: https://github.com/gnif/LookingGlass

Takeaway for MaperLur: VM-based approaches can isolate users well, but GPU passthrough/partitioning and local peripheral routing are a different product shape than one native Windows desktop split into seats.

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

### Window Stations And Desktops

Window stations and desktops are securable objects. A desktop contains windows, menus, hooks, and a logical display surface. Microsoft documents that only one desktop of the interactive station is active and receives input at a time.

Sources:
- https://learn.microsoft.com/en-us/windows/win32/winstation/window-stations
- https://learn.microsoft.com/en-us/windows/win32/winstation/desktops

Immediate use:
- Research branch for launching per-seat shells on separate desktops.

Limit:
- Separate desktops alone are not a complete local multiseat solution.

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

