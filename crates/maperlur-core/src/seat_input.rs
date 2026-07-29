use serde::{Deserialize, Serialize};

use crate::{AsterSessionPlan, InterceptionMappingReport, InterceptionMappingStatus};

pub const SEAT_INPUT_PIPE_PREFIX: &str = r"\\.\pipe\MaperLur.SeatInput.";
const PACKET_MAGIC: [u8; 4] = *b"MLIP";
const ACK_MAGIC: [u8; 4] = *b"MLIA";
const PROTOCOL_VERSION: u16 = 1;
const MAX_STROKE_BYTES: usize = 20;
const PACKET_WIRE_BYTES: usize = 40;
const ACK_WIRE_BYTES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatInputKind {
    Keyboard,
    Mouse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatInputPacket {
    pub schema_version: u32,
    pub sequence: u64,
    pub interception_device_number: u32,
    pub kind: SeatInputKind,
    pub stroke_bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatInputRoute {
    pub interception_device_number: usize,
    pub seat_id: String,
    pub windows_user: String,
    pub session_id: u32,
    pub pipe_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatInputRoutePlan {
    pub schema_version: u32,
    pub ready_to_connect: bool,
    pub routes: Vec<SeatInputRoute>,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn build_seat_input_route_plan(
    mapping: &InterceptionMappingReport,
    aster_plan: &AsterSessionPlan,
) -> SeatInputRoutePlan {
    let mut blockers = Vec::new();
    blockers.extend(
        aster_plan
            .blockers
            .iter()
            .map(|item| format!("ASTER session route blocked: {item}")),
    );
    if !mapping.ready_for_isolation_experiment {
        blockers.extend(
            mapping
                .blockers
                .iter()
                .map(|item| format!("Interception mapping blocked: {item}")),
        );
    }
    let mut routes = Vec::new();
    for device in &mapping.mappings {
        if device.status != InterceptionMappingStatus::Unique
            || device.matched_raw_input_device_id.is_none()
            || device.assigned_seat_ids.is_empty()
        {
            continue;
        }
        if device.assigned_seat_ids.len() != 1 {
            blockers.push(format!(
                "Interception device {} must belong to exactly one seat; found {}.",
                device.interception_device_number,
                device.assigned_seat_ids.join(", ")
            ));
            continue;
        }
        let seat_id = &device.assigned_seat_ids[0];
        let Some(binding) = aster_plan
            .seat_session_bindings
            .iter()
            .find(|binding| binding.seat_id == *seat_id)
        else {
            blockers.push(format!("Seat '{seat_id}' has no Windows session binding."));
            continue;
        };
        if !binding.ready_for_interactive_workplace {
            blockers.push(format!(
                "Seat '{}' is matched only to a logged-on {} session; input routing requires an active/connected visible workplace.",
                binding.seat_name,
                binding.session_state.as_deref().unwrap_or("unknown")
            ));
            continue;
        }
        let (Some(session_id), Some(windows_user)) =
            (binding.session_id, binding.matched_user.as_ref())
        else {
            blockers.push(format!(
                "Seat '{}' is not bound to an active/connected Windows user session.",
                binding.seat_name
            ));
            continue;
        };
        let pipe_name = match seat_input_pipe_name(seat_id, session_id) {
            Ok(name) => name,
            Err(error) => {
                blockers.push(error.to_string());
                continue;
            }
        };
        routes.push(SeatInputRoute {
            interception_device_number: device.interception_device_number,
            seat_id: seat_id.clone(),
            windows_user: windows_user.clone(),
            session_id,
            pipe_name,
        });
    }
    routes.sort_by_key(|route| route.interception_device_number);
    if routes.len() != 4 {
        blockers.push(format!(
            "Seat input routing needs exactly four keyboard/mouse routes; found {}.",
            routes.len()
        ));
    }
    let distinct_seats = routes
        .iter()
        .map(|route| route.seat_id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    if distinct_seats.len() != 2 {
        blockers.push(format!(
            "Seat input routing needs exactly two destination seats; found {}.",
            distinct_seats.len()
        ));
    }
    let mut seen_blockers = std::collections::BTreeSet::new();
    blockers.retain(|item| seen_blockers.insert(item.clone()));
    let mut warnings = aster_plan
        .warnings
        .iter()
        .map(|item| format!("ASTER session warning: {item}"))
        .collect::<Vec<_>>();
    warnings.extend([
        "SendInput is session-local but subject to UIPI; elevated applications may reject input from the ordinary-user seat host.".to_string(),
        "A route is suppressed only after the destination session acknowledges successful SendInput injection; otherwise the original Interception stroke is reinjected.".to_string(),
    ]);
    SeatInputRoutePlan {
        schema_version: 1,
        ready_to_connect: blockers.is_empty(),
        routes,
        blockers,
        warnings,
    }
}

impl SeatInputPacket {
    pub fn from_interception_stroke(
        sequence: u64,
        device_number: usize,
        stroke: &[u8],
    ) -> anyhow::Result<Self> {
        let (kind, expected_len) = match device_number {
            1..=10 => (SeatInputKind::Keyboard, 8),
            11..=20 => (SeatInputKind::Mouse, 20),
            _ => anyhow::bail!("Interception device number must be within 1..=20"),
        };
        if stroke.len() < expected_len {
            anyhow::bail!(
                "Interception {:?} stroke needs {} bytes; got {}",
                kind,
                expected_len,
                stroke.len()
            );
        }
        Ok(Self {
            schema_version: PROTOCOL_VERSION as u32,
            sequence,
            interception_device_number: device_number as u32,
            kind,
            stroke_bytes: stroke[..expected_len].to_vec(),
        })
    }

    fn encode_wire(&self) -> anyhow::Result<[u8; PACKET_WIRE_BYTES]> {
        self.validate()?;
        let mut bytes = [0u8; PACKET_WIRE_BYTES];
        bytes[0..4].copy_from_slice(&PACKET_MAGIC);
        bytes[4..6].copy_from_slice(&PROTOCOL_VERSION.to_le_bytes());
        bytes[6] = match self.kind {
            SeatInputKind::Keyboard => 1,
            SeatInputKind::Mouse => 2,
        };
        bytes[7] = self.stroke_bytes.len() as u8;
        bytes[8..12].copy_from_slice(&self.interception_device_number.to_le_bytes());
        bytes[12..20].copy_from_slice(&self.sequence.to_le_bytes());
        bytes[20..20 + self.stroke_bytes.len()].copy_from_slice(&self.stroke_bytes);
        Ok(bytes)
    }

    fn decode_wire(bytes: &[u8]) -> anyhow::Result<Self> {
        if bytes.len() != PACKET_WIRE_BYTES {
            anyhow::bail!("seat input packet must be {PACKET_WIRE_BYTES} bytes");
        }
        if bytes[0..4] != PACKET_MAGIC {
            anyhow::bail!("seat input packet magic is invalid");
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != PROTOCOL_VERSION {
            anyhow::bail!("unsupported seat input protocol version {version}");
        }
        let kind = match bytes[6] {
            1 => SeatInputKind::Keyboard,
            2 => SeatInputKind::Mouse,
            value => anyhow::bail!("unknown seat input kind {value}"),
        };
        let payload_len = bytes[7] as usize;
        if payload_len > MAX_STROKE_BYTES {
            anyhow::bail!("seat input payload is too large");
        }
        let packet = Self {
            schema_version: version as u32,
            interception_device_number: u32::from_le_bytes(bytes[8..12].try_into()?),
            sequence: u64::from_le_bytes(bytes[12..20].try_into()?),
            kind,
            stroke_bytes: bytes[20..20 + payload_len].to_vec(),
        };
        packet.validate()?;
        Ok(packet)
    }

    fn validate(&self) -> anyhow::Result<()> {
        if self.schema_version != PROTOCOL_VERSION as u32 {
            anyhow::bail!(
                "unsupported seat input schema version {}",
                self.schema_version
            );
        }
        let expected = match self.kind {
            SeatInputKind::Keyboard => 8,
            SeatInputKind::Mouse => 20,
        };
        if self.stroke_bytes.len() != expected {
            anyhow::bail!(
                "seat input {:?} payload must be {} bytes; got {}",
                self.kind,
                expected,
                self.stroke_bytes.len()
            );
        }
        let valid_device = match self.kind {
            SeatInputKind::Keyboard => (1..=10).contains(&self.interception_device_number),
            SeatInputKind::Mouse => (11..=20).contains(&self.interception_device_number),
        };
        if !valid_device {
            anyhow::bail!("seat input kind does not match Interception device number");
        }
        Ok(())
    }
}

pub fn seat_input_pipe_name(seat_id: &str, session_id: u32) -> anyhow::Result<String> {
    let seat_id = seat_id.trim();
    if seat_id.is_empty() {
        anyhow::bail!("seat input pipe needs a non-empty seat id");
    }
    let safe = seat_id
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .take(64)
        .collect::<String>();
    Ok(format!(
        "{SEAT_INPUT_PIPE_PREFIX}{safe}.session-{session_id}"
    ))
}

pub struct SeatInputPipeClient {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl SeatInputPipeClient {
    pub fn connect(
        pipe_name: &str,
        expected_server_session_id: u32,
        timeout_ms: u32,
    ) -> anyhow::Result<Self> {
        platform::connect_pipe(pipe_name, expected_server_session_id, timeout_ms)
    }

    /// Sends one packet and waits for an acknowledgement from the target
    /// session. Success means SendInput accepted the event in that session.
    pub fn inject(&mut self, packet: &SeatInputPacket) -> anyhow::Result<()> {
        platform::send_packet(self, packet)
    }
}

#[cfg(windows)]
impl Drop for SeatInputPipeClient {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

pub fn run_seat_input_pipe_server(
    pipe_name: &str,
    required_client_session_id: Option<u32>,
) -> anyhow::Result<()> {
    platform::run_pipe_server(pipe_name, required_client_session_id)
}

pub fn inject_seat_input_packet(packet: &SeatInputPacket) -> anyhow::Result<()> {
    packet.validate()?;
    platform::inject_packet(packet)
}

pub fn current_process_session_id() -> anyhow::Result<u32> {
    platform::current_process_session_id()
}

fn encode_ack(sequence: u64, success: bool) -> [u8; ACK_WIRE_BYTES] {
    let mut bytes = [0u8; ACK_WIRE_BYTES];
    bytes[0..4].copy_from_slice(&ACK_MAGIC);
    bytes[4..6].copy_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    bytes[6..8].copy_from_slice(&(u16::from(!success)).to_le_bytes());
    bytes[8..16].copy_from_slice(&sequence.to_le_bytes());
    bytes
}

fn validate_ack(bytes: &[u8], sequence: u64) -> anyhow::Result<()> {
    if bytes.len() != ACK_WIRE_BYTES || bytes[0..4] != ACK_MAGIC {
        anyhow::bail!("seat input acknowledgement is invalid");
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if version != PROTOCOL_VERSION {
        anyhow::bail!("seat input acknowledgement version mismatch");
    }
    let status = u16::from_le_bytes([bytes[6], bytes[7]]);
    let acknowledged_sequence = u64::from_le_bytes(bytes[8..16].try_into()?);
    if acknowledged_sequence != sequence {
        anyhow::bail!("seat input acknowledgement sequence mismatch");
    }
    if status != 0 {
        anyhow::bail!("target session rejected or failed to inject the input packet");
    }
    Ok(())
}

#[cfg(windows)]
mod platform {
    use std::{mem::size_of, ptr};

    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, GENERIC_READ,
            GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile,
            WriteFile,
        },
        System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientSessionId,
            GetNamedPipeServerSessionId, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_TYPE_MESSAGE, PIPE_WAIT, WaitNamedPipeW,
        },
        UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
            KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
            MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
            MOUSEEVENTF_MOVE, MOUSEEVENTF_MOVE_NOCOALESCE, MOUSEEVENTF_RIGHTDOWN,
            MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN,
            MOUSEEVENTF_XUP, MOUSEINPUT, SendInput,
        },
    };

    use super::{
        ACK_WIRE_BYTES, PACKET_WIRE_BYTES, SeatInputKind, SeatInputPacket, SeatInputPipeClient,
        encode_ack, validate_ack,
    };

    const INTERCEPTION_KEY_UP: u16 = 0x01;
    const INTERCEPTION_KEY_E0: u16 = 0x02;
    const INTERCEPTION_KEY_UNSUPPORTED: u16 = 0x04 | 0x08 | 0x10 | 0x20;
    const INTERCEPTION_MOUSE_LEFT_DOWN: u16 = 0x001;
    const INTERCEPTION_MOUSE_LEFT_UP: u16 = 0x002;
    const INTERCEPTION_MOUSE_RIGHT_DOWN: u16 = 0x004;
    const INTERCEPTION_MOUSE_RIGHT_UP: u16 = 0x008;
    const INTERCEPTION_MOUSE_MIDDLE_DOWN: u16 = 0x010;
    const INTERCEPTION_MOUSE_MIDDLE_UP: u16 = 0x020;
    const INTERCEPTION_MOUSE_X1_DOWN: u16 = 0x040;
    const INTERCEPTION_MOUSE_X1_UP: u16 = 0x080;
    const INTERCEPTION_MOUSE_X2_DOWN: u16 = 0x100;
    const INTERCEPTION_MOUSE_X2_UP: u16 = 0x200;
    const INTERCEPTION_MOUSE_WHEEL: u16 = 0x400;
    const INTERCEPTION_MOUSE_HWHEEL: u16 = 0x800;
    const INTERCEPTION_MOUSE_ABSOLUTE: u16 = 0x001;
    const INTERCEPTION_MOUSE_VIRTUAL_DESKTOP: u16 = 0x002;
    const INTERCEPTION_MOUSE_ATTRIBUTES_CHANGED: u16 = 0x004;
    const INTERCEPTION_MOUSE_NOCOALESCE: u16 = 0x008;
    const INTERCEPTION_MOUSE_TERMSRV_SHADOW: u16 = 0x100;

    pub fn connect_pipe(
        pipe_name: &str,
        expected_server_session_id: u32,
        timeout_ms: u32,
    ) -> anyhow::Result<SeatInputPipeClient> {
        validate_pipe_name(pipe_name)?;
        let wide = wide_null(pipe_name);
        let waited = unsafe { WaitNamedPipeW(wide.as_ptr(), timeout_ms) };
        if waited == 0 {
            anyhow::bail!(
                "seat input pipe did not become available: {}",
                std::io::Error::last_os_error()
            );
        }
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            anyhow::bail!(
                "opening seat input pipe failed: {}",
                std::io::Error::last_os_error()
            );
        }
        let client = SeatInputPipeClient { handle };
        let mut server_session_id = u32::MAX;
        let ok = unsafe { GetNamedPipeServerSessionId(handle, &mut server_session_id) };
        if ok == 0 || server_session_id != expected_server_session_id {
            anyhow::bail!(
                "seat input pipe server session mismatch: expected {}, got {}",
                expected_server_session_id,
                server_session_id
            );
        }
        Ok(client)
    }

    pub fn send_packet(
        client: &mut SeatInputPipeClient,
        packet: &SeatInputPacket,
    ) -> anyhow::Result<()> {
        let wire = packet.encode_wire()?;
        write_exact(client.handle, &wire)?;
        let mut ack = [0u8; ACK_WIRE_BYTES];
        read_exact(client.handle, &mut ack)?;
        validate_ack(&ack, packet.sequence)
    }

    pub fn run_pipe_server(
        pipe_name: &str,
        required_client_session_id: Option<u32>,
    ) -> anyhow::Result<()> {
        validate_pipe_name(pipe_name)?;
        let wide = wide_null(pipe_name);
        loop {
            let handle = unsafe {
                CreateNamedPipeW(
                    wide.as_ptr(),
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_MESSAGE
                        | PIPE_READMODE_MESSAGE
                        | PIPE_WAIT
                        | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    PACKET_WIRE_BYTES as u32,
                    PACKET_WIRE_BYTES as u32,
                    1_000,
                    ptr::null(),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                anyhow::bail!(
                    "creating seat input pipe failed: {}",
                    std::io::Error::last_os_error()
                );
            }
            let _guard = HandleGuard(handle);
            let connected = unsafe { ConnectNamedPipe(handle, ptr::null_mut()) };
            if connected == 0 && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
                continue;
            }
            if let Some(required_session_id) = required_client_session_id {
                let mut client_session_id = u32::MAX;
                let ok = unsafe { GetNamedPipeClientSessionId(handle, &mut client_session_id) };
                if ok == 0 || client_session_id != required_session_id {
                    unsafe { DisconnectNamedPipe(handle) };
                    continue;
                }
            }
            if let Err(error) = serve_connection(handle) {
                eprintln!("MaperLur seat input pipe connection closed after an error: {error:#}");
            }
            unsafe { DisconnectNamedPipe(handle) };
        }
    }

    fn serve_connection(handle: HANDLE) -> anyhow::Result<()> {
        loop {
            let mut wire = [0u8; PACKET_WIRE_BYTES];
            match read_exact(handle, &mut wire) {
                Ok(()) => {}
                Err(error)
                    if matches!(
                        error.raw_os_error(),
                        Some(code)
                            if code == ERROR_BROKEN_PIPE as i32 || code == ERROR_NO_DATA as i32
                    ) =>
                {
                    return Ok(());
                }
                Err(error) => return Err(error.into()),
            }
            let packet = SeatInputPacket::decode_wire(&wire)?;
            let success = inject_packet(&packet).is_ok();
            write_exact(handle, &encode_ack(packet.sequence, success))?;
        }
    }

    pub fn inject_packet(packet: &SeatInputPacket) -> anyhow::Result<()> {
        let input = match packet.kind {
            SeatInputKind::Keyboard => keyboard_input(packet)?,
            SeatInputKind::Mouse => mouse_input(packet)?,
        };
        let sent = unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
        if sent != 1 {
            anyhow::bail!(
                "SendInput accepted {sent}/1 event(s); UIPI may block injection into an elevated target"
            );
        }
        Ok(())
    }

    pub fn current_process_session_id() -> anyhow::Result<u32> {
        let mut session_id = u32::MAX;
        let ok = unsafe {
            windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(
                std::process::id(),
                &mut session_id,
            )
        };
        if ok == 0 {
            anyhow::bail!(
                "ProcessIdToSessionId failed: {}",
                std::io::Error::last_os_error()
            );
        }
        Ok(session_id)
    }

    fn keyboard_input(packet: &SeatInputPacket) -> anyhow::Result<INPUT> {
        let code = u16::from_le_bytes(packet.stroke_bytes[0..2].try_into()?);
        let state = u16::from_le_bytes(packet.stroke_bytes[2..4].try_into()?);
        if state & INTERCEPTION_KEY_UNSUPPORTED != 0 {
            anyhow::bail!("E1/terminal-server Interception key states are not safely translatable");
        }
        let mut flags = KEYEVENTF_SCANCODE;
        if state & INTERCEPTION_KEY_UP != 0 {
            flags |= KEYEVENTF_KEYUP;
        }
        if state & INTERCEPTION_KEY_E0 != 0 {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        Ok(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: code,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: packet.interception_device_number as usize,
                },
            },
        })
    }

    fn mouse_input(packet: &SeatInputPacket) -> anyhow::Result<INPUT> {
        let state = u16::from_le_bytes(packet.stroke_bytes[0..2].try_into()?);
        let source_flags = u16::from_le_bytes(packet.stroke_bytes[2..4].try_into()?);
        let rolling = i16::from_le_bytes(packet.stroke_bytes[4..6].try_into()?);
        let x = i32::from_le_bytes(packet.stroke_bytes[8..12].try_into()?);
        let y = i32::from_le_bytes(packet.stroke_bytes[12..16].try_into()?);
        if source_flags
            & (INTERCEPTION_MOUSE_ATTRIBUTES_CHANGED | INTERCEPTION_MOUSE_TERMSRV_SHADOW)
            != 0
        {
            anyhow::bail!(
                "attribute-change/terminal-server Interception mouse flags are unsupported"
            );
        }
        let mut flags = 0;
        if x != 0 || y != 0 {
            flags |= MOUSEEVENTF_MOVE;
        }
        if source_flags & INTERCEPTION_MOUSE_ABSOLUTE != 0 {
            flags |= MOUSEEVENTF_ABSOLUTE;
        }
        if source_flags & INTERCEPTION_MOUSE_VIRTUAL_DESKTOP != 0 {
            flags |= MOUSEEVENTF_VIRTUALDESK;
        }
        if source_flags & INTERCEPTION_MOUSE_NOCOALESCE != 0 {
            flags |= MOUSEEVENTF_MOVE_NOCOALESCE;
        }
        if state & INTERCEPTION_MOUSE_LEFT_DOWN != 0 {
            flags |= MOUSEEVENTF_LEFTDOWN;
        }
        if state & INTERCEPTION_MOUSE_LEFT_UP != 0 {
            flags |= MOUSEEVENTF_LEFTUP;
        }
        if state & INTERCEPTION_MOUSE_RIGHT_DOWN != 0 {
            flags |= MOUSEEVENTF_RIGHTDOWN;
        }
        if state & INTERCEPTION_MOUSE_RIGHT_UP != 0 {
            flags |= MOUSEEVENTF_RIGHTUP;
        }
        if state & INTERCEPTION_MOUSE_MIDDLE_DOWN != 0 {
            flags |= MOUSEEVENTF_MIDDLEDOWN;
        }
        if state & INTERCEPTION_MOUSE_MIDDLE_UP != 0 {
            flags |= MOUSEEVENTF_MIDDLEUP;
        }

        let x_buttons = state
            & (INTERCEPTION_MOUSE_X1_DOWN
                | INTERCEPTION_MOUSE_X1_UP
                | INTERCEPTION_MOUSE_X2_DOWN
                | INTERCEPTION_MOUSE_X2_UP);
        let wheel = state & (INTERCEPTION_MOUSE_WHEEL | INTERCEPTION_MOUSE_HWHEEL);
        if x_buttons != 0 && wheel != 0 {
            anyhow::bail!(
                "combined X-button and wheel stroke cannot be represented by one SendInput event"
            );
        }
        let mut mouse_data = 0u32;
        if x_buttons != 0 {
            if state & (INTERCEPTION_MOUSE_X1_DOWN | INTERCEPTION_MOUSE_X2_DOWN) != 0 {
                flags |= MOUSEEVENTF_XDOWN;
            }
            if state & (INTERCEPTION_MOUSE_X1_UP | INTERCEPTION_MOUSE_X2_UP) != 0 {
                flags |= MOUSEEVENTF_XUP;
            }
            if state & (INTERCEPTION_MOUSE_X1_DOWN | INTERCEPTION_MOUSE_X1_UP) != 0 {
                mouse_data |= 1;
            }
            if state & (INTERCEPTION_MOUSE_X2_DOWN | INTERCEPTION_MOUSE_X2_UP) != 0 {
                mouse_data |= 2;
            }
        } else if state & INTERCEPTION_MOUSE_WHEEL != 0 {
            flags |= MOUSEEVENTF_WHEEL;
            mouse_data = i32::from(rolling) as u32;
        } else if state & INTERCEPTION_MOUSE_HWHEEL != 0 {
            flags |= MOUSEEVENTF_HWHEEL;
            mouse_data = i32::from(rolling) as u32;
        }

        Ok(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: x,
                    dy: y,
                    mouseData: mouse_data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: packet.interception_device_number as usize,
                },
            },
        })
    }

    fn validate_pipe_name(pipe_name: &str) -> anyhow::Result<()> {
        if !pipe_name.starts_with(super::SEAT_INPUT_PIPE_PREFIX) || pipe_name.contains('\0') {
            anyhow::bail!("invalid MaperLur seat input pipe name");
        }
        Ok(())
    }

    fn read_exact(handle: HANDLE, buffer: &mut [u8]) -> std::io::Result<()> {
        let mut offset = 0usize;
        while offset < buffer.len() {
            let mut read = 0u32;
            let ok = unsafe {
                ReadFile(
                    handle,
                    buffer[offset..].as_mut_ptr(),
                    (buffer.len() - offset) as u32,
                    &mut read,
                    ptr::null_mut(),
                )
            };
            if ok == 0 || read == 0 {
                return Err(std::io::Error::last_os_error());
            }
            offset += read as usize;
        }
        Ok(())
    }

    fn write_exact(handle: HANDLE, buffer: &[u8]) -> anyhow::Result<()> {
        let mut offset = 0usize;
        while offset < buffer.len() {
            let mut written = 0u32;
            let ok = unsafe {
                WriteFile(
                    handle,
                    buffer[offset..].as_ptr(),
                    (buffer.len() - offset) as u32,
                    &mut written,
                    ptr::null_mut(),
                )
            };
            if ok == 0 || written == 0 {
                anyhow::bail!(
                    "writing seat input pipe failed: {}",
                    std::io::Error::last_os_error()
                );
            }
            offset += written as usize;
        }
        Ok(())
    }

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    fn wide_null(value: &str) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(value)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{SeatInputPacket, SeatInputPipeClient};

    pub fn connect_pipe(
        _pipe_name: &str,
        _expected_server_session_id: u32,
        _timeout_ms: u32,
    ) -> anyhow::Result<SeatInputPipeClient> {
        anyhow::bail!("seat input named pipes require Windows")
    }

    pub fn send_packet(
        _client: &mut SeatInputPipeClient,
        _packet: &SeatInputPacket,
    ) -> anyhow::Result<()> {
        anyhow::bail!("seat input named pipes require Windows")
    }

    pub fn run_pipe_server(
        _pipe_name: &str,
        _required_client_session_id: Option<u32>,
    ) -> anyhow::Result<()> {
        anyhow::bail!("seat input named pipes require Windows")
    }

    pub fn inject_packet(_packet: &SeatInputPacket) -> anyhow::Result<()> {
        anyhow::bail!("seat input injection requires Windows")
    }

    pub fn current_process_session_id() -> anyhow::Result<u32> {
        anyhow::bail!("process session discovery requires Windows")
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SeatInputKind, SeatInputPacket, build_seat_input_route_plan, seat_input_pipe_name,
        validate_ack,
    };
    use crate::{
        AsterSessionPlan, InterceptionDeviceKind, InterceptionDeviceMapping,
        InterceptionMappingReport, InterceptionMappingStatus, SeatSessionBinding,
    };

    #[test]
    fn packet_round_trip_preserves_keyboard_stroke_and_sequence() {
        let packet = SeatInputPacket::from_interception_stroke(42, 2, &[0x1e, 0, 0, 0, 9, 8, 7, 6])
            .expect("keyboard packet");
        let decoded =
            SeatInputPacket::decode_wire(&packet.encode_wire().expect("wire")).expect("decode");
        assert_eq!(decoded, packet);
        assert_eq!(decoded.kind, SeatInputKind::Keyboard);
    }

    #[test]
    fn packet_rejects_kind_device_and_payload_mismatches() {
        assert!(SeatInputPacket::from_interception_stroke(1, 0, &[0; 20]).is_err());
        assert!(SeatInputPacket::from_interception_stroke(1, 1, &[0; 7]).is_err());
        assert!(SeatInputPacket::from_interception_stroke(1, 11, &[0; 19]).is_err());
    }

    #[test]
    fn pipe_names_are_deterministic_and_sanitized() {
        assert_eq!(
            seat_input_pipe_name("seat 2/guest", 7).expect("pipe"),
            r"\\.\pipe\MaperLur.SeatInput.seat_2_guest.session-7"
        );
        assert!(seat_input_pipe_name("", 1).is_err());
    }

    #[test]
    fn acknowledgement_requires_matching_successful_sequence() {
        let ok = super::encode_ack(9, true);
        validate_ack(&ok, 9).expect("ack");
        assert!(validate_ack(&ok, 10).is_err());
        assert!(validate_ack(&super::encode_ack(9, false), 9).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn named_pipe_client_verifies_the_actual_server_session() {
        let session_id = super::current_process_session_id().expect("current session");
        let pipe_name = format!(
            "{}protocol_probe_{}_{}",
            super::SEAT_INPUT_PIPE_PREFIX,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        );
        let server_pipe = pipe_name.clone();
        std::thread::spawn(move || {
            super::run_seat_input_pipe_server(&server_pipe, None).expect("seat input pipe server");
        });

        let mut last_error = None;
        for _ in 0..20 {
            match super::SeatInputPipeClient::connect(&pipe_name, session_id, 100) {
                Ok(client) => {
                    drop(client);
                    return;
                }
                Err(error) => {
                    last_error = Some(error);
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
            }
        }
        panic!("pipe did not become verifiable: {last_error:?}");
    }

    #[test]
    fn route_plan_maps_four_unique_devices_to_two_bound_sessions() {
        let mappings = (0..4)
            .map(|index| InterceptionDeviceMapping {
                interception_device_number: [1, 2, 11, 12][index],
                kind: if index < 2 {
                    InterceptionDeviceKind::Keyboard
                } else {
                    InterceptionDeviceKind::Mouse
                },
                hardware_id: Some(format!("HID\\{index}")),
                status: InterceptionMappingStatus::Unique,
                raw_input_candidate_ids: vec![format!("raw-{index}")],
                matched_raw_input_device_id: Some(format!("raw-{index}")),
                assigned_seat_ids: vec![
                    if index % 2 == 0 { "seat-1" } else { "seat-2" }.to_string(),
                ],
            })
            .collect();
        let mapping = InterceptionMappingReport {
            schema_version: 1,
            ready_for_isolation_experiment: true,
            required_assigned_input_device_count: 4,
            uniquely_mapped_assigned_input_device_count: 4,
            mappings,
            unmapped_assigned_input_device_ids: Vec::new(),
            blockers: Vec::new(),
            warnings: Vec::new(),
        };
        let mut aster: AsterSessionPlan = serde_json::from_value(serde_json::json!({
            "display_count": 2,
            "ready_seat_count": 2,
            "display_topology": null,
            "rds_capability": null,
            "user_login_access": null,
            "configured_windows_users": ["alice", "bob"],
            "configured_users_with_sessions": ["alice", "bob"],
            "configured_users_missing_sessions": [],
            "current_user": "alice",
            "logged_on_users": ["alice", "bob"],
            "interactive_users": ["alice", "bob"],
            "windows_sessions": [],
            "seat_session_bindings": [],
            "session_probe_source": "test",
            "raw_query_user": null,
            "blockers": [],
            "warnings": [],
            "next_steps": []
        }))
        .expect("plan fixture");
        aster.seat_session_bindings = vec![
            SeatSessionBinding {
                seat_id: "seat-1".into(),
                seat_name: "Seat 1".into(),
                configured_windows_user: Some("alice".into()),
                session_id: Some(1),
                matched_user: Some("alice".into()),
                session_state: Some("active".into()),
                station_name: Some("Console".into()),
                ready_for_process_launch: true,
                ready_for_interactive_workplace: true,
                issue: None,
            },
            SeatSessionBinding {
                seat_id: "seat-2".into(),
                seat_name: "Seat 2".into(),
                configured_windows_user: Some("bob".into()),
                session_id: Some(2),
                matched_user: Some("bob".into()),
                session_state: Some("active".into()),
                station_name: Some("RDP-Tcp#1".into()),
                ready_for_process_launch: true,
                ready_for_interactive_workplace: true,
                issue: None,
            },
        ];
        let plan = build_seat_input_route_plan(&mapping, &aster);
        assert!(plan.ready_to_connect);
        assert_eq!(plan.routes.len(), 4);
        assert!(plan.routes.iter().any(|route| route.session_id == 2));

        aster
            .blockers
            .push("Aster-like mode needs at least two physical displays.".into());
        let blocked = build_seat_input_route_plan(&mapping, &aster);
        assert!(!blocked.ready_to_connect);
        assert!(
            blocked
                .blockers
                .iter()
                .any(|item| item.contains("two physical displays"))
        );
    }
}
