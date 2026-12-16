// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub use crate::host::exit_with_gpu_idle;
mod caption;
mod gone;
pub use gone::on_window_gone;
pub mod identity;

use std::path::Path;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static GAME: LazyLock<Mutex<gone::Window>> = LazyLock::new(|| Mutex::new(gone::Window::new(*gone::ENABLED)));

static HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn keep_hidden() {
    HIDDEN.store(true, Ordering::Relaxed);
    tracing::info!("window: the title's windows are kept hidden (the prepare pass)");
}

pub(crate) fn hidden() -> bool {
    HIDDEN.load(Ordering::Relaxed)
}

pub fn conceal(raw: *mut std::ffi::c_void, show: bool) {
    let hwnd = HWND(raw);
    if hwnd.is_invalid() {
        return;
    }
    if crate::presentation::splash::cloak(hwnd) {
        if show {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
    } else {
        tracing::warn!("window: a window of the title could not be cloaked; it is left hidden");
    }
}

pub(crate) fn game() -> Option<HWND> {
    GAME.lock()
        .unwrap_or_else(|e| e.into_inner())
        .current()
        .map(|h| HWND(h as *mut _))
}

pub fn game_window() -> Option<*mut std::ffi::c_void> {
    game().map(|h| h.0)
}

pub fn destroyed(raw: *mut std::ffi::c_void) {
    if GAME.lock().unwrap_or_else(|e| e.into_inner()).lost(raw as usize, std::time::Instant::now())
    {
        crate::presentation::splash::destroyed(raw as usize);
    }
}

pub fn loading() {
    crate::presentation::splash::loading();
}

pub fn extended_languages() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("KELVAROQ_LANGS_39").is_none_or(|value| value != "0"))
}

static LANGUAGE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Script {
    Latin,
    Cyrillic,
    Chinese,
}

static SCRIPT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(Script::Latin as u8);

pub fn simplified_chinese(tag: &str) -> bool {
    let lower = tag.trim().to_ascii_lowercase();
    let mut parts = lower.split(['-', '_']);
    parts.next() == Some("zh")
        && matches!(parts.next(), None | Some("cn" | "sg" | "hans"))
        && extended_languages()
}

pub fn set_language(code: &str) {
    let script = if code.trim().eq_ignore_ascii_case("ru") {
        Script::Cyrillic
    } else if simplified_chinese(code) {
        Script::Chinese
    } else {
        Script::Latin
    };
    *LANGUAGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(code.to_owned());
    SCRIPT.store(script as u8, std::sync::atomic::Ordering::Release);
}

pub(crate) fn script() -> Script {
    match SCRIPT.load(std::sync::atomic::Ordering::Acquire) {
        x if x == Script::Cyrillic as u8 => Script::Cyrillic,
        x if x == Script::Chinese as u8 => Script::Chinese,
        _ => Script::Latin,
    }
}

pub(crate) fn language() -> Option<String> {
    LANGUAGE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

static CLOSE_CALLBACK: OnceLock<fn()> = OnceLock::new();

pub fn start(exe: &Path, close: fn()) {
    let _ = CLOSE_CALLBACK.set(close);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let absolute = std::path::absolute(exe).unwrap_or_else(|_| exe.to_owned());
    crate::presentation::splash::open();
    identity::set_game(absolute.parent().unwrap_or(Path::new(".")), exe);
}

pub fn hide_for_quit() {
    if let Some(hwnd) = game() {
        unsafe {
            let _ = ShowWindowAsync(hwnd, SW_HIDE);
        }
    }
    crate::presentation::splash::hide();
}

pub(crate) fn has_started() -> bool {
    CLOSE_CALLBACK.get().is_some()
}

pub(crate) fn close() -> bool {
    if let Some(close) = CLOSE_CALLBACK.get() {
        close();
        true
    } else {
        false
    }
}

pub(crate) fn home() -> Option<(RECT, u32)> {
    if let Some(home) = crate::presentation::display::home() {
        return Some(home);
    }
    let mut work = RECT::default();
    unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut work).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .ok()?;
        Some((work, GetDpiForSystem()))
    }
}

pub fn main_candidate(style: u32, ex_style: u32, width: i32, height: i32) -> bool {
    style & WS_CHILD.0 == 0
        && width >= 640
        && height >= 360
        && (ex_style & WS_EX_TOOLWINDOW.0 == 0 || !*gone::ENABLED)
}

pub fn track_replacement(raw: *mut std::ffi::c_void) {
    GAME.lock().unwrap_or_else(|e| e.into_inner()).adopt(raw as usize, false);
}

pub fn placement(
    style: u32,
    ex_style: u32,
    width: i32,
    height: i32,
) -> Option<(u32, i32, i32, i32, i32)> {
    if game().is_some() || !main_candidate(style, ex_style, width, height) {
        return None;
    }
    let (work, dpi) = home()?;
    let style =
        WINDOW_STYLE((style & !(WS_POPUP | WS_MINIMIZE | WS_MAXIMIZE).0) | WS_OVERLAPPEDWINDOW.0);
    let mut frame = RECT::default();
    unsafe {
        AdjustWindowRectExForDpi(&mut frame, style, false, WINDOW_EX_STYLE(ex_style), dpi).ok()?;
    }
    let border = (frame.right - frame.left, frame.bottom - frame.top);
    let (w, h) = if let Some([cw, ch]) = crate::presentation::display::windowed_size() {
        let fits = (f64::from(work.right - work.left - border.0) / f64::from(cw))
            .min(f64::from(work.bottom - work.top - border.1) / f64::from(ch))
            .min(1.0);
        (
            ((f64::from(cw) * fits).round() as i32).max(320) + border.0,
            ((f64::from(ch) * fits).round() as i32).max(180) + border.1,
        )
    } else {
        let aspect = f64::from(width) / f64::from(height);
        let room = (0.9 * f64::from(work.right - work.left - border.0) / aspect)
            .min(0.9 * f64::from(work.bottom - work.top - border.1));
        let lines = [2160., 1440., 1080., 900., 720.]
            .into_iter()
            .find(|h| *h <= room)
            .unwrap_or(room);
        (((lines * aspect).round() as i32).max(320) + border.0, (lines.round() as i32).max(180) + border.1)
    };
    Some((
        style.0,
        work.left + (work.right - work.left - w) / 2,
        work.top + (work.bottom - work.top - h) / 2,
        w,
        h,
    ))
}

pub fn dress_caption(raw: *mut std::ffi::c_void) {
    identity::dress(HWND(raw));
    caption::apply_theme(HWND(raw), false);
}

pub fn dress(raw: *mut std::ffi::c_void, show: bool) {
    let hwnd = HWND(raw);
    if hwnd.is_invalid() {
        return;
    }
    let first = GAME.lock().unwrap_or_else(|e| e.into_inner()).adopt(raw as usize, true);
    dress_caption(raw);
    if first {
        crate::presentation::display::adopt(hwnd);
        crate::presentation::splash::adopt(hwnd, show);
    } else if hidden() {
        conceal(raw, show);
    } else if show {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
    }
}

pub fn theme_message(raw: *mut std::ffi::c_void, message: u32) {
    if matches!(message, WM_THEMECHANGED | WM_SETTINGCHANGE) {
        caption::apply_theme(HWND(raw), true);
    }
}

pub fn shutdown_trace(what: &str) {
    static ON: OnceLock<bool> = OnceLock::new();
    let on = *ON.get_or_init(|| {
        shutdown_trace_rule(std::env::var_os("KELVAROQ_SHUTDOWN_TRACE").as_deref())
    });
    shutdown_trace_with(
        on,
        || tracing::info!("shutdown trace: {what}"),
        || {
            kelvaroq_core::logging::flush();
        },
    );
}

fn shutdown_trace_rule(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| v == "1")
}

fn shutdown_trace_with(on: bool, write: impl FnOnce(), flush: impl FnOnce()) {
    if on {
        write();
        flush();
    }
}
