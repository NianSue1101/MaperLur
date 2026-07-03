use std::{
    ffi::c_void,
    mem::size_of,
    ptr,
    sync::atomic::{AtomicUsize, Ordering},
    sync::{Mutex, OnceLock, mpsc::Sender},
};

use anyhow::{Context, bail};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::{
            GetRawInputData, GetRawInputDeviceInfoW, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE,
            RAWINPUTHEADER, RID_INPUT, RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDI_DEVICENAME,
            RIM_TYPEHID, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE, RegisterRawInputDevices,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE,
            KillTimer, MSG, PostQuitMessage, RegisterClassW, SetTimer, TranslateMessage, WM_INPUT,
            WM_INPUT_DEVICE_CHANGE, WM_TIMER, WNDCLASSW,
        },
    },
};

use crate::{RawInputEvent, RawInputEventKind, RawInputMonitorOptions};

const UINT_MAX: u32 = u32::MAX;
const TIMER_ID: usize = 1;

static MONITOR_STATE: OnceLock<Mutex<Option<MonitorState>>> = OnceLock::new();
static CLASS_COUNTER: AtomicUsize = AtomicUsize::new(1);

struct MonitorState {
    sender: Sender<RawInputEvent>,
    max_events: usize,
    event_count: usize,
}

pub fn listen(
    sender: Sender<RawInputEvent>,
    options: RawInputMonitorOptions,
) -> anyhow::Result<()> {
    let state = MONITOR_STATE.get_or_init(|| Mutex::new(None));
    {
        let mut guard = state
            .lock()
            .map_err(|_| anyhow::anyhow!("Raw Input monitor state is poisoned"))?;
        if guard.is_some() {
            bail!("Raw Input monitor is already running in this process");
        }
        *guard = Some(MonitorState {
            sender,
            max_events: options.max_events.unwrap_or(0),
            event_count: 0,
        });
    }

    let result = run_message_loop(options);
    if let Ok(mut guard) = state.lock() {
        *guard = None;
    }
    result
}

fn run_message_loop(options: RawInputMonitorOptions) -> anyhow::Result<()> {
    let class_index = CLASS_COUNTER.fetch_add(1, Ordering::Relaxed);
    let class_name = wide_null(&format!(
        "MaperLurRawInputWindow-{}-{class_index}",
        std::process::id()
    ));
    let instance = unsafe { GetModuleHandleW(ptr::null()) };
    if instance.is_null() {
        bail!("GetModuleHandleW failed");
    }

    let window_class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: class_name.as_ptr(),
        ..Default::default()
    };

    let class_atom = unsafe { RegisterClassW(&window_class) };
    if class_atom == 0 {
        bail!("RegisterClassW failed");
    }

    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            ptr::null_mut(),
            instance,
            ptr::null(),
        )
    };
    if hwnd.is_null() {
        bail!("CreateWindowExW failed");
    }

    register_keyboard_and_mouse(hwnd)?;

    if let Some(duration_ms) = options.duration_ms {
        let timer = unsafe { SetTimer(hwnd, TIMER_ID, duration_ms, None) };
        if timer == 0 {
            bail!("SetTimer failed");
        }
    }

    let mut message = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) };
        if result == -1 {
            bail!("GetMessageW failed");
        }
        if result == 0 {
            break;
        }
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    Ok(())
}

fn register_keyboard_and_mouse(hwnd: HWND) -> anyhow::Result<()> {
    let flags = RIDEV_INPUTSINK | RIDEV_DEVNOTIFY;
    let devices = [
        RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x02,
            dwFlags: flags,
            hwndTarget: hwnd,
        },
        RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x06,
            dwFlags: flags,
            hwndTarget: hwnd,
        },
    ];

    let ok = unsafe {
        RegisterRawInputDevices(
            devices.as_ptr(),
            devices.len() as u32,
            size_of::<RAWINPUTDEVICE>() as u32,
        )
    };
    if ok == 0 {
        bail!("RegisterRawInputDevices failed");
    }

    Ok(())
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_INPUT => {
            if let Err(error) = handle_raw_input(lparam as HRAWINPUT) {
                eprintln!("Raw Input read failed: {error:#}");
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_INPUT_DEVICE_CHANGE => {
            send_event(RawInputEvent {
                device_id: "<device-change>".to_string(),
                kind: RawInputEventKind::DeviceChange { code: wparam },
            });
            0
        }
        WM_TIMER => {
            unsafe {
                KillTimer(hwnd, TIMER_ID);
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn handle_raw_input(input: HRAWINPUT) -> anyhow::Result<()> {
    let mut byte_count = 0u32;
    let header_size = size_of::<RAWINPUTHEADER>() as u32;
    let count_result = unsafe {
        GetRawInputData(
            input,
            RID_INPUT,
            ptr::null_mut(),
            &mut byte_count,
            header_size,
        )
    };
    if count_result == UINT_MAX {
        bail!("GetRawInputData failed while counting bytes");
    }
    if byte_count == 0 {
        return Ok(());
    }

    let mut buffer = vec![0u8; byte_count as usize];
    let read_result = unsafe {
        GetRawInputData(
            input,
            RID_INPUT,
            buffer.as_mut_ptr().cast::<c_void>(),
            &mut byte_count,
            header_size,
        )
    };
    if read_result == UINT_MAX {
        bail!("GetRawInputData failed while reading input bytes");
    }

    let raw = unsafe { &*(buffer.as_ptr().cast::<RAWINPUT>()) };
    let device_id = device_name(raw.header.hDevice)
        .context("failed to read Raw Input device name")?
        .unwrap_or_else(|| "<unknown device>".to_string());

    let kind = match raw.header.dwType {
        RIM_TYPEMOUSE => {
            let mouse = unsafe { raw.data.mouse };
            let buttons = unsafe { mouse.Anonymous.ulButtons };
            RawInputEventKind::Mouse {
                dx: mouse.lLastX,
                dy: mouse.lLastY,
                buttons,
            }
        }
        RIM_TYPEKEYBOARD => {
            let keyboard = unsafe { raw.data.keyboard };
            RawInputEventKind::Keyboard {
                vkey: keyboard.VKey,
                make_code: keyboard.MakeCode,
                flags: keyboard.Flags,
                message: keyboard.Message,
            }
        }
        RIM_TYPEHID => {
            let hid = unsafe { raw.data.hid };
            RawInputEventKind::Hid {
                size: hid.dwSizeHid,
                count: hid.dwCount,
            }
        }
        raw_type => RawInputEventKind::Unknown { raw_type },
    };

    send_event(RawInputEvent { device_id, kind });
    Ok(())
}

fn send_event(event: RawInputEvent) {
    let Some(state) = MONITOR_STATE.get() else {
        return;
    };

    let Ok(mut guard) = state.lock() else {
        return;
    };

    let Some(runtime) = guard.as_mut() else {
        return;
    };

    runtime.event_count += 1;
    match runtime.sender.send(event) {
        Ok(()) => {}
        Err(_error) => unsafe { PostQuitMessage(0) },
    }

    if runtime.max_events != 0 && runtime.event_count >= runtime.max_events {
        unsafe { PostQuitMessage(0) };
    }
}

fn device_name(handle: *mut c_void) -> anyhow::Result<Option<String>> {
    let mut char_count = 0u32;
    let count_result = unsafe {
        GetRawInputDeviceInfoW(handle, RIDI_DEVICENAME, ptr::null_mut(), &mut char_count)
    };
    if count_result == UINT_MAX || char_count == 0 {
        return Ok(None);
    }

    let mut buffer = vec![0u16; char_count as usize];
    let read_result = unsafe {
        GetRawInputDeviceInfoW(
            handle,
            RIDI_DEVICENAME,
            buffer.as_mut_ptr().cast::<c_void>(),
            &mut char_count,
        )
    };
    if read_result == UINT_MAX {
        return Ok(None);
    }

    let end = buffer
        .iter()
        .position(|ch| *ch == 0)
        .unwrap_or(buffer.len());
    Ok(Some(String::from_utf16_lossy(&buffer[..end])))
}

fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
