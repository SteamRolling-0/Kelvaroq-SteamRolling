// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, Ordering};

static ACTIVE: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static ROUTE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

fn requested(value: Option<&str>) -> bool {
    !matches!(
        value.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

#[cfg(windows)]
pub(super) fn route_lock() -> std::sync::MutexGuard<'static, ()> {
    ROUTE.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(windows)]
pub(super) fn register_fallback(hwnd: *mut std::ffi::c_void) {
    let _route = ROUTE.lock().unwrap_or_else(|error| error.into_inner());
    if active()
        || super::RAW_WINDOW.load(Ordering::Relaxed) == hwnd as usize
        || !super::host::focused()
    {
        return;
    }
    super::RAW_WINDOW.store(hwnd as usize, Ordering::Relaxed);
    super::host::register_raw(hwnd);
}

#[cfg(windows)]
struct RawThread {
    id: u32,
    hwnd: usize,
    handle: std::thread::JoinHandle<()>,
}

#[cfg(windows)]
unsafe extern "system" fn window_proc(
    hwnd: *mut std::ffi::c_void,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DefWindowProcW, WM_INPUT};
    if message == WM_INPUT
        && super::captured()
        && let Some((dx, dy)) = super::host::raw_motion(lparam)
    {
        super::add_motion(dx, dy);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

#[cfg(windows)]
fn run(sender: std::sync::mpsc::SyncSender<Result<(u32, usize), String>>) {
    use windows_sys::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RIDEV_INPUTSINK, RegisterRawInputDevices};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG,
        RegisterClassExW, WNDCLASSEXW,
    };

    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
    let class_name: Vec<u16> = "KelvaroqRawMouseInput\0".encode_utf16().collect();
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(window_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: std::ptr::null_mut(),
    };
    if unsafe { RegisterClassExW(&class) } == 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS as i32) {
            let _ = sender.send(Err(format!("RegisterClassExW: {error}")));
            return;
        }
    }
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        let _ = sender.send(Err(format!(
            "CreateWindowExW: {}",
            std::io::Error::last_os_error()
        )));
        return;
    }
    let device = RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: 0x02,
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: hwnd,
    };
    let _route = ROUTE.lock().unwrap_or_else(|error| error.into_inner());
    if unsafe { RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        let _ = sender.send(Err(format!(
            "RegisterRawInputDevices: {}",
            std::io::Error::last_os_error()
        )));
        unsafe { DestroyWindow(hwnd) };
        return;
    }
    ACTIVE.store(true, Ordering::Release);
    super::RAW_WINDOW.store(0, Ordering::Relaxed);
    drop(_route);
    let _ = sender.send(Ok((unsafe { GetCurrentThreadId() }, hwnd as usize)));
    if super::lean::on() {
        pump_batched();
    } else {
        let mut message: MSG = unsafe { std::mem::zeroed() };
        while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {
            unsafe { DispatchMessageW(&message) };
        }
    }
    let _route = ROUTE.lock().unwrap_or_else(|error| error.into_inner());
    ACTIVE.store(false, Ordering::Release);
    super::RAW_WINDOW.store(0, Ordering::Relaxed);
    drop(_route);
    unsafe { DestroyWindow(hwnd) };
}

#[cfg(windows)]
fn pump_batched() {
    use windows_sys::Win32::Foundation::WAIT_FAILED;
    use windows_sys::Win32::System::Threading::INFINITE;
    use windows_sys::Win32::UI::Input::{GetRawInputBuffer, RAWINPUTHEADER};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
        PeekMessageW, QS_POSTMESSAGE, QS_RAWINPUT, QS_SENDMESSAGE, WM_QUIT,
    };

    let mut room = vec![0u64; 8192];
    let room_bytes = size_of_val(room.as_slice());
    loop {
        let waited = unsafe {
            MsgWaitForMultipleObjectsEx(
                0,
                std::ptr::null(),
                INFINITE,
                QS_RAWINPUT | QS_POSTMESSAGE | QS_SENDMESSAGE,
                MWMO_INPUTAVAILABLE,
            )
        };
        if waited == WAIT_FAILED {
            std::thread::sleep(super::lean::PACE);
        }
        let woke = std::time::Instant::now();
        let mut batch = super::lean::Batch::default();
        loop {
            let mut size = room_bytes as u32;
            let count = unsafe {
                GetRawInputBuffer(
                    room.as_mut_ptr().cast(),
                    &mut size,
                    size_of::<RAWINPUTHEADER>() as u32,
                )
            };
            if count == 0 || count == u32::MAX {
                break;
            }
            let bytes =
                unsafe { std::slice::from_raw_parts(room.as_ptr().cast::<u8>(), room_bytes) };
            batch.read(bytes, count);
        }
        if batch.reports > 0 && super::captured() {
            super::add_travel(batch.motion, batch.travel);
        }
        let mut message: MSG = unsafe { std::mem::zeroed() };
        while unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            if message.message == WM_QUIT {
                return;
            }
            unsafe { DispatchMessageW(&message) };
        }
        let handed = std::time::Instant::now();
        if let Some(rest) = super::lean::rest_after(woke, handed, batch.reports) {
            std::thread::sleep(rest);
        }
    }
}

#[cfg(windows)]
fn spawn() -> Result<RawThread, String> {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    let handle = std::thread::Builder::new()
        .name("kelvaroq-raw-mouse".into())
        .spawn(move || run(sender))
        .map_err(|error| error.to_string())?;
    match receiver.recv() {
        Ok(Ok((id, hwnd))) => Ok(RawThread { id, hwnd, handle }),
        Ok(Err(error)) => {
            let _ = handle.join();
            Err(error)
        }
        Err(error) => {
            let _ = handle.join();
            Err(format!("raw-input thread startup: {error}"))
        }
    }
}

#[cfg(windows)]
pub(super) fn start() {
    static STARTED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if !requested(std::env::var("KELVAROQ_MOUSE_RAW_THREAD").ok().as_deref()) {
        tracing::info!("mouse: raw input stays on the guest window (KELVAROQ_MOUSE_RAW_THREAD=0)");
        return;
    }
    STARTED.get_or_init(|| match spawn() {
        Ok(thread) => {
            tracing::info!(
                thread_id = thread.id,
                window = format_args!("{:#x}", thread.hwnd),
                "mouse: dedicated raw-input thread active"
            );
            drop(thread.handle);
        }
        Err(error) => {
            tracing::warn!(
                error,
                "mouse: dedicated raw input unavailable; the guest window receives it"
            );
        }
    });
}

#[cfg(not(windows))]
pub(super) fn start() {}
