// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]
#![allow(clippy::too_many_arguments)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, RwLock};
use std::time::Duration;

use windows_sys::Win32::Foundation::{GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SetLastError, WPARAM};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows_sys::Win32::UI::WindowsAndMessaging::{self as wm, HMENU};
use windows_sys::core::{PCSTR, PCWSTR, s, w};

use crate::{HleModule, hle_export};

pub(crate) mod awake;
pub mod shutdown;

pub use shutdown::{Quit, exit_clean, quit, restart};

type AppStateRoutine = extern "system" fn(quiesced: u8, context: *mut c_void);

static APP_STATE_ROUTINES: Mutex<Vec<(usize, AppStateRoutine, usize)>> = Mutex::new(Vec::new());

fn lock_app_state_routines() -> MutexGuard<'static, Vec<(usize, AppStateRoutine, usize)>> {
    APP_STATE_ROUTINES.lock().unwrap_or_else(|e| e.into_inner())
}

const SUSPEND_GRACE: Duration = Duration::from_secs(1);

const ERROR_INVALID_PARAMETER: u32 = 87;

pub extern "system" fn RegisterAppStateChangeNotification(
    routine: Option<AppStateRoutine>,
    context: *mut c_void,
    registration: *mut usize,
) -> u32 {
    let Some(routine) = routine else {
        return ERROR_INVALID_PARAMETER;
    };
    if registration.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    lock_app_state_routines().push((id, routine, context as usize));
    unsafe { registration.write(id) };
    0
}

pub extern "system" fn UnregisterAppStateChangeNotification(registration: usize) {
    lock_app_state_routines().retain(|&(id, ..)| id != registration);
}

const CONSTRAINED: &str = "api-ms-win-core-psm-appnotify-l1-1-1.dll";

type ConstrainedRoutine = extern "system" fn(constrained: u8, context: *mut c_void);

pub extern "system" fn RegisterAppConstrainedChangeNotification(
    routine: Option<ConstrainedRoutine>,
    _context: *mut c_void,
    registration: *mut usize,
) -> u32 {
    if routine.is_none() || registration.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    unsafe { registration.write(NEXT.fetch_add(1, Ordering::Relaxed)) };
    0
}

pub extern "system" fn UnregisterAppConstrainedChangeNotification(_registration: usize) {}

static GUEST_WNDPROCS: RwLock<Vec<(usize, isize)>> = RwLock::new(Vec::new());

fn guest_wndproc(hwnd: HWND) -> Option<isize> {
    let procs = GUEST_WNDPROCS.read().unwrap_or_else(|e| e.into_inner());
    procs.iter().find(|&&(w, _)| w == hwnd as usize).map(|&(_, p)| p)
}

fn set_guest_wndproc(hwnd: HWND, proc: Option<isize>) -> Option<isize> {
    let mut procs = GUEST_WNDPROCS.write().unwrap_or_else(|e| e.into_inner());
    let at = procs.iter().position(|&(w, _)| w == hwnd as usize);
    let old = at.map(|i| procs.swap_remove(i).1);
    if let Some(proc) = proc {
        procs.push((hwnd as usize, proc));
    }
    old
}

pub extern "system" fn CreateWindowExW(
    ex_style: u32,
    class: PCWSTR,
    name: PCWSTR,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: HWND,
    menu: HMENU,
    instance: HINSTANCE,
    param: *const c_void,
) -> HWND {
    let (window, style, x, y, width, height) =
        creation_bounds(parent, style, ex_style, x, y, width, height);
    let (hidden, ex_style, style) = hidden_style(parent, ex_style, style);
    let name = if parent.is_null() { w!("Kelvaroq") } else { name };
    let hwnd = unsafe {
        wm::CreateWindowExW(
            ex_style, class, name, style, x, y, width, height, parent, menu, instance, param,
        )
    };
    window.created(hwnd, hidden);
    hwnd
}

pub extern "system" fn CreateWindowExA(
    ex_style: u32,
    class: PCSTR,
    name: PCSTR,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: HWND,
    menu: HMENU,
    instance: HINSTANCE,
    param: *const c_void,
) -> HWND {
    let (window, style, x, y, width, height) =
        creation_bounds(parent, style, ex_style, x, y, width, height);
    let (hidden, ex_style, style) = hidden_style(parent, ex_style, style);
    let name = if parent.is_null() { s!("Kelvaroq") } else { name };
    let hwnd = unsafe {
        wm::CreateWindowExA(
            ex_style, class, name, style, x, y, width, height, parent, menu, instance, param,
        )
    };
    window.created(hwnd, hidden);
    hwnd
}

static HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn keep_window_hidden() {
    HIDDEN.store(true, Ordering::Relaxed);
    kelvaroq_gpu::presentation::window::keep_hidden();
}

pub(crate) fn prepare_pass() -> bool {
    HIDDEN.load(Ordering::Relaxed)
}

fn hidden_style(parent: HWND, ex_style: u32, style: u32) -> (Option<bool>, u32, u32) {
    if !parent.is_null() || !HIDDEN.load(Ordering::Relaxed) {
        return (None, ex_style, style);
    }
    (
        Some(style & wm::WS_VISIBLE != 0),
        ex_style | wm::WS_EX_TOOLWINDOW | wm::WS_EX_NOACTIVATE,
        style & !wm::WS_VISIBLE,
    )
}

enum GuestWindow {
    Placed { show: bool },
    TopLevel { main_candidate: bool },
    Child,
}

impl GuestWindow {
    fn created(self, hwnd: HWND, hidden: Option<bool>) {
        use kelvaroq_gpu::presentation::window;

        if hwnd.is_null() {
            return;
        }
        subclass_window(hwnd);
        match self {
            Self::Placed { show } => window::dress(hwnd, show),
            Self::TopLevel { main_candidate } => {
                if main_candidate {
                    window::track_replacement(hwnd);
                }
                window::dress_caption(hwnd);
                if let Some(visible) = hidden {
                    window::conceal(hwnd, visible);
                }
            }
            Self::Child => {}
        }
    }
}

fn creation_bounds(parent: HWND, style: u32, ex_style: u32, x: i32, y: i32, width: i32, height: i32)
    -> (GuestWindow, u32, i32, i32, i32, i32)
{
    use kelvaroq_gpu::presentation::window;

    let window = if parent.is_null() {
        if let Some((style, x, y, width, height)) = window::placement(style, ex_style, width, height) {
            let show = style & wm::WS_VISIBLE != 0;
            return (GuestWindow::Placed { show }, style & !wm::WS_VISIBLE, x, y, width, height);
        }
        GuestWindow::TopLevel { main_candidate: window::main_candidate(style, ex_style, width, height) }
    } else {
        GuestWindow::Child
    };
    let (x, y, width, height) = fit(parent, x, y, width, height);
    (window, style, x, y, width, height)
}

pub fn start_window(exe: &std::path::Path) -> std::io::Result<()> {
    shutdown::install_shutdown_handling()?;
    crate::settings::configure_display();
    kelvaroq_gpu::presentation::window::on_window_gone(|| shutdown::quit(Quit::WindowGone));
    kelvaroq_gpu::presentation::window::start(exe, close_window);
    Ok(())
}

pub use kelvaroq_gpu::presentation::window::loading;

pub(crate) fn close_window() {
    shutdown::quit(Quit::Window);
}

fn fit(parent: HWND, x: i32, y: i32, width: i32, height: i32) -> (i32, i32, i32, i32) {
    let mut area = RECT::default();
    let known =
        unsafe { wm::SystemParametersInfoW(wm::SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) };
    let fitted = scale_to_fit(&area, width, height);
    if !parent.is_null() || known == 0 || fitted == (width, height) {
        return (x, y, width, height);
    }
    tracing::debug!(width, height, to = ?fitted, "title window: fitted to the screen");
    let (w, h) = fitted;
    let left = area.left + (area.right - area.left - w) / 2;
    let top = area.top + (area.bottom - area.top - h) / 2;
    (left, top, w, h)
}

fn scale_to_fit(area: &RECT, width: i32, height: i32) -> (i32, i32) {
    let (aw, ah) = (area.right - area.left, area.bottom - area.top);
    if width <= 0 || height <= 0 || aw <= 0 || ah <= 0 || (width <= aw && height <= ah) {
        return (width, height);
    }
    let scale = f64::min(
        f64::from(aw) / f64::from(width),
        f64::from(ah) / f64::from(height),
    );
    (
        (f64::from(width) * scale) as i32,
        (f64::from(height) * scale) as i32,
    )
}

fn subclass_window(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    let ours = engine_window_proc as *const () as isize;
    unsafe {
        let title = wm::GetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC);
        if title == 0 || title == ours {
            return;
        }
        set_guest_wndproc(hwnd, Some(title));
        SetLastError(0);
        let replaced = wm::SetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC, ours);
        if replaced == 0 && GetLastError() != 0 {
            set_guest_wndproc(hwnd, None);
            tracing::warn!(
                hwnd = hwnd as usize,
                error = %std::io::Error::last_os_error(),
                "title window: our procedure not put in front of the title's; the window is left as it is"
            );
            return;
        }
        if replaced != 0 && replaced != title && replaced != ours {
            set_guest_wndproc(hwnd, Some(replaced));
        }
    }
}

extern "system" fn engine_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if (message == wm::WM_CLOSE || (message == wm::WM_SYSCOMMAND && wparam & 0xFFF0 == wm::SC_CLOSE as usize))
        && unsafe { wm::GetAncestor(hwnd, wm::GA_ROOT) } == hwnd {
        close_window();
        return 0;
    }
    if message == wm::WM_SYSCOMMAND && wparam & 0xFFF0 == wm::SC_KEYMENU as usize {
        return 0;
    }
    if message == wm::WM_ACTIVATEAPP {
        awake::window_in_front(wparam != 0);
    }
    if let Some(result) = crate::modules::input::gameinput::mouse::window_message(hwnd, message, wparam, lparam) {
        return result;
    }
    if matches!(message, wm::WM_THEMECHANGED | wm::WM_SETTINGCHANGE) && unsafe { wm::GetAncestor(hwnd, wm::GA_ROOT) } == hwnd {
        kelvaroq_gpu::presentation::window::theme_message(hwnd, message);
    }
    if kelvaroq_gpu::alt_enter(hwnd, message, wparam, lparam) {
        return 0;
    }
    if crate::modules::input::gameinput::kbm_ignore::keep_from_title(message, lparam) {
        return unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) };
    }
    let title = if message == wm::WM_NCDESTROY {
        kelvaroq_gpu::presentation::window::destroyed(hwnd);
        set_guest_wndproc(hwnd, None)
    } else {
        guest_wndproc(hwnd)
    };
    unsafe {
        match title.filter(|&p| p != 0) {
            Some(title) => {
                let title = std::mem::transmute::<isize, wm::WNDPROC>(title);
                wm::CallWindowProcW(title, hwnd, message, wparam, lparam)
            }
            None => wm::DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

pub(crate) fn end_guest(why: &'static str, then: Box<dyn FnOnce() + Send>) {
    static END_STARTED: AtomicBool = AtomicBool::new(false);
    if END_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let suspend = lock_app_state_routines().clone();
    tracing::info!(routines = suspend.len(), "title: suspending ({why})");
    let then = std::sync::Arc::new(Mutex::new(Some(then)));
    let finish = move |how: &str| {
        let mut then = then.lock().unwrap_or_else(|e| e.into_inner());
        tracing::info!("title: ending ({how})");
        if let Some(then) = then.take() {
            then();
        }
        end();
    };
    let late = finish.clone();
    std::thread::spawn(move || {
        kelvaroq_tracy::thread_name("kelvaroq: title suspend routines");
        crate::modules::system::placement::title_thread();
        for (_, routine, context) in suspend {
            routine(1, context as *mut c_void);
        }
        finish("suspended");
    });
    std::thread::spawn(move || {
        std::thread::sleep(SUSPEND_GRACE);
        late("did not finish suspending in time");
    });
}

const RELAUNCH_HANDLE_VAR: &str = "KELVAROQ_RELAUNCHED_FROM";

pub(crate) fn spawn_relaunch(args: Vec<std::ffi::OsString>) {
    use windows_sys::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
    let mut me: HANDLE = std::ptr::null_mut();
    let duplicated = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            GetCurrentProcess(),
            GetCurrentProcess(),
            &mut me,
            0,
            1,
            DUPLICATE_SAME_ACCESS,
        )
    } != 0;
    let spawned = std::env::current_exe().and_then(|exe| {
        let mut command = std::process::Command::new(exe);
        command.args(&args);
        if duplicated {
            command.env(RELAUNCH_HANDLE_VAR, (me as usize).to_string());
        }
        command.spawn()
    });
    match spawned {
        Ok(child) => tracing::info!(pid = child.id(), ?args, "relaunch: started"),
        Err(e) => tracing::warn!(%e, "relaunch: failed, the title just ends"),
    }
}

pub fn wait_for_previous() {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    let Some(handle) = std::env::var(RELAUNCH_HANDLE_VAR)
        .ok()
        .and_then(|h| h.parse::<usize>().ok())
    else {
        return;
    };
    unsafe { std::env::remove_var(RELAUNCH_HANDLE_VAR) };
    let handle = handle as HANDLE;
    unsafe {
        WaitForSingleObject(handle, 30_000);
        CloseHandle(handle);
    }
}

fn end() {
    kelvaroq_gpu::pipeline::save_pipeline_cache();
    kelvaroq_gpu::diag::frame_file::flush();
    kelvaroq_gpu::diag::unclean_end::clean_exit();
    tracing::info!("title: the pipelines and the frame file written; the process ends (TerminateProcess)");
    kelvaroq_core::logging::flush();
    unsafe { TerminateProcess(GetCurrentProcess(), 0) };
}

pub(crate) fn module() -> HleModule {
    let mut exports = vec![
        hle_export!(RegisterAppStateChangeNotification),
        hle_export!(UnregisterAppStateChangeNotification),
        hle_export!(CreateWindowExW),
        hle_export!(CreateWindowExA),
    ];
    if crate::host::function(CONSTRAINED, "RegisterAppConstrainedChangeNotification").is_none() {
        tracing::info!(
            "lifecycle: this Windows has no constrained-mode notification ({CONSTRAINED}): the title's registrations \
             are kept by the layer and never called (a PC never constrains a title)"
        );
        exports.push(hle_export!(RegisterAppConstrainedChangeNotification));
        exports.push(hle_export!(UnregisterAppConstrainedChangeNotification));
    }
    HleModule {
        name: "lifecycle",
        dlls: &[
            "api-ms-win-core-psm-appnotify-*",
            "ext-ms-win-rtcore-ntuser-window-*",
        ],
        exports,
    }
}
