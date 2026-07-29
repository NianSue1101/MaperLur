# MaperLurWorkplace driver boundary

This directory contains the open MaperLur native-workplace driver contract. It does not contain an installable driver yet, and nothing here installs, enables, or starts a driver.

The user-mode `MaperLurWorkplaceBroker` must own authentication and Windows session lifecycle. The future kernel driver will accept only opaque session/workplace identifiers and resolved display/input identities. Passwords, PINs, credential serialization, and authentication packages must never cross the driver ABI.

Implementation order:

1. Keep the C header synchronized with the Rust contract in `maperlur-core::native_workplace`.
2. Acquire a compatible official WDK build toolchain explicitly.
3. Build an inert KMDF control device that implements only `QueryCapabilities`.
4. Add strict request-size/version checks and a LocalSystem/elevated-administrator device ACL.
5. Add prepare/attach/activate operations one at a time with fail-safe teardown tests.

An ordinary service-created window station is not an interactive workplace. The broker must integrate with Windows' interactive logon boundary; a Credential Provider may collect credentials but is not an isolation mechanism. See the official Windows window-station, Credential Provider, and WDK sources emitted by `maperlur-agent native-workplace-plan --json`.
