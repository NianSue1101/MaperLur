# RDS/RDP Reference Projects

This page records RDS-related projects that are useful for MaperLur research.
They are references for diagnostics and architecture comparison, not code paths
that MaperLur should silently copy or enable.

## GitHub Projects

### RDP Wrapper

- Repository: <https://github.com/stascorp/rdpwrap>
- Related maintained fork: <https://github.com/asmtron/rdpwrap>
- Core idea: put a wrapper layer between Service Control Manager and Terminal
  Services so `termsrv.dll` is not directly replaced.
- Useful lessons for MaperLur:
  - RDS capability changes are version-sensitive and need explicit diagnostics.
  - A separate checker/config tool is useful for support.
  - Service state, listener state, edition policy, and session behavior should be
    reported clearly.
- Boundary for MaperLur:
  - Do not ship an automatic RDP policy bypass.
  - Do not rely on community offset tables as a required runtime dependency.
  - Treat the project as a reference for what to detect and document.

### SuperRDP

- Repository: <https://github.com/anhkgg/SuperRDP>
- Core idea: a patch-oriented RDPWrap-like project for enabling RDP behavior on
  Windows builds.
- Useful lessons for MaperLur:
  - Patch-based approaches have a high Windows-update compatibility burden.
  - RDS/multi-session behavior must be validated per Windows build.
  - A rollback path is mandatory for any system-level experiment.
- Boundary for MaperLur:
  - Patch-based RDS enablement should remain out of the default product path.
  - If ever studied, it belongs in a separate manual experiment track with clear
    legal, licensing, and recovery warnings.

### DuoStream/Duo

- Repository: <https://github.com/DuoStream/Duo>
- Core idea: expose independent Windows desktops for multiple game-streaming
  users by combining TermWrap, Sunshine/Moonlight, custom drivers, and patched
  libraries.
- Useful lessons for MaperLur:
  - High-performance gaming multiseat is likely a session plus capture/streaming
    problem before it is a pure local window-routing problem.
  - The seat/session layer should stay independent from any Sunshine/Moonlight
    or GPU/capture backend so those experiments can be swapped later.
  - Driver and library patching must be treated as explicit experiment tracks
    with recovery guidance, not hidden default behavior.
- Boundary for MaperLur:
  - Duo is a streaming-first reference, not a local wired dual-monitor ASTER
    clone.
  - Reuse the architecture lessons and diagnostics shape; do not copy patched
    binaries or make them mandatory.

## MaperLur Direction

MaperLur's current RDS/session track should stay policy-safe:

- Enumerate sessions with WTS APIs.
- Match seats to already logged-on Windows users.
- Launch seat components into matched sessions only through explicit service
  experiments.
- Report blockers and required privileges instead of silently changing policy or
  patching system binaries.
- Treat Windows Home and standard Windows client editions as unsupported for the
  concurrent physical-host path. Home cannot serve as an RDP host, and the
  Windows desktop product terms permit only one user to access and use the
  software at a time.
- Offer only supported concurrent alternatives: Windows Server with a properly
  licensed RDS deployment, Azure Virtual Desktop multi-session, or separate
  properly licensed Windows virtual machines.

Official sources:

- RDP host editions: <https://learn.microsoft.com/en-us/windows-server/remote/remote-desktop-services/remotepc/remote-desktop-allow-access>
- Windows desktop product terms: <https://www.microsoft.com/licensing/terms/en-US/productoffering/WindowsDesktopOperatingSystem/SS>
- Windows Server RDS licensing: <https://learn.microsoft.com/en-us/windows-server/remote/remote-desktop-services/rds-license-session-hosts>
- Azure Virtual Desktop: <https://learn.microsoft.com/en-us/azure/virtual-desktop/overview>

The near-term implementation path is:

1. Keep `maperlur-agent sessions` and `aster-plan` as read-only diagnostics.
2. Use `maperlur-agent rds-diagnostics` to inspect Windows edition/build,
   TermService state, Remote Desktop policy, configured RDP TCP port, and
   active TCP listener state before attempting a session launch. `aster-plan`
   exposes this as an optional RDP-route stage in the combined ASTER readiness result.
   Service/policy/listener failures block only RDP login planning; they do not block
   a service dry-run against two sessions that already exist. Home/Core and standard
   Windows client editions are hard blockers for the local RDP route, not evidence
   against a future native local multiseat driver/workplace implementation. The JSON
   report includes the RDP host classification and supported alternative routes.
3. Use `maperlur-service launch-session-hosts` for dry-run launch planning.
   If a configured second user has no session, run `maperlur-agent rdp-login-plan`
   first. On a policy-supported RDS host, `open-rdp-login` or the GUI
   `登录第二用户` action writes a credential-free `.rdp` file and opens the
   standard `mstsc` password prompt. It never enables RDS or stores a password.
   For a separate Windows Server or licensed VM target, explicitly select
   `--route windows-server-rds` or `--route licensed-vm`, provide `--target`,
   and optionally provide `--port` and the remote `--user`. This uses a
   read-only TCP probe instead of applying local-host diagnostics to a remote
   machine. A reachable port is not licensing or RDS-role evidence. Direct AVD
   host mode remains blocked because AVD needs workspace/feed broker metadata.
4. Use `install-session-launcher --dry-run` before installing the LocalSystem
   experiment service. The installed service runs `run-session-launcher-service`
   so SCM receives service status instead of starting a plain console command.
5. Validate the session launch command and require an explicit
   `WINDOW_STATION\\DESKTOP` target such as `winsta0\\default` before calling
   WTS token or process APIs; embedded NUL characters are rejected. Require
   `CreateEnvironmentBlock` to succeed so a user process is never silently
   launched with the LocalSystem service environment. Build both seat-host
   commands and SCM `binPath` values with Windows command-line quoting rules,
   including correct handling of quotes and trailing backslashes.
6. Treat process creation as real session evidence only after
   `ProcessIdToSessionId` matches the requested session and the new process is
   still active immediately after launch. Reject invalid desktop targets before
   generating or installing the SCM service.
7. Record every privileged experiment in the service event log.
8. Build a long-running SCM supervisor only after the one-shot launcher proves
   the session launch path.
