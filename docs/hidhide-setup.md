# HidHide capability boundary

HidHide is **not** a MaperLur keyboard/mouse isolation backend. Its official FAQ
states that keyboard and mouse input travel through Windows paths that HidHide
cannot block. MaperLur keeps the detection, control-device probe, and reversible
session-blacklist code only for supported controller/HID research and for
negative capability diagnostics. Real ASTER-like keyboard/mouse seats require
an explicit Interception compatibility experiment or, preferably, a signed
MaperLur KMDF keyboard/mouse filter.

## Official sources

- Project: <https://github.com/nefarius/HidHide>
- Releases: <https://github.com/nefarius/HidHide/releases>
- Documentation: <https://docs.nefarius.at/projects/HidHide/>
- Keyboard/mouse limitation: <https://docs.nefarius.at/projects/HidHide/FAQ/>
- Winget package: `Nefarius.HidHide`

## Install

Install the official package, then reboot if the installer asks for it.

```powershell
winget install --id Nefarius.HidHide --source winget
```

Installing HidHide does not make MaperLur keyboard/mouse isolation ready.
MaperLur intentionally does not perform silent driver installation from the GUI.
Installing or changing a kernel input filter must stay an explicit administrator
action.

The GUI diagnostics panel also exposes two explicit helper buttons:

- `检测HidHide` performs a read-only backend check and prints the service state,
  control device name, whether `\\.\HidHide` can be opened, install command,
  blockers, and recheck steps.
- `HidHide下载` opens the official release page in the default browser.
- `安装HidHide（仅手柄实验）` opens a visible PowerShell window that runs the
  same winget command above, then waits so the installer result can be read.

## Verify from MaperLur

After installing HidHide and rebooting if needed, rerun:

```powershell
target\debug\maperlur-agent.exe hidhide-status
target\debug\maperlur-agent.exe input-filter-guide
target\debug\maperlur-agent.exe input-baseline-check
```

`hidhide-status` reports the HidHide service state and control-device probe, but
must keep keyboard/mouse isolation blocked even when both succeed. If the
control device cannot be opened for a controller/HID experiment, check the
service state and reboot only if the explicit installer requested it.

## Keyboard/mouse isolation path

With two enabled seats each assigned a real keyboard and mouse:

1. Open the GUI and click `隔离向导`.
2. Confirm all stages are marked ready.
3. Click `过滤观察` to inspect Raw Input routing without hiding devices.
4. Keep keyboard/mouse execute disabled until Interception or a signed MaperLur
   KMDF filter has proven capture, suppression, reinjection, and emergency
   rollback on the exact machine.

Do not use HidHide session blacklist operations as keyboard/mouse evidence.
HidHide's reversible ownership model may still be tested for supported
controller/HID devices without mutating the user's persistent lists.
