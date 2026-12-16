// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod eta;
mod gpu;
mod hold;
pub(crate) mod look;
mod scene;
mod text;

pub use hold::{end_hold, is_holding};
pub(crate) use hold::{adopt, destroyed, is_own_window};
pub(crate) use hold::cloak_for_good as cloak;

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_TIMING_INFO, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    DwmGetCompositionTimingInfo, DwmSetWindowAttribute,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage { Starting, Shaders, Loading }

static GUEST_PRESENTED: AtomicBool = AtomicBool::new(false);
static WINDOW_UP: AtomicBool = AtomicBool::new(false);
static RENDER_FAILED: AtomicBool = AtomicBool::new(false);
static GUEST_LOADING: AtomicBool = AtomicBool::new(false);

pub(crate) fn first_present() {
    if !GUEST_PRESENTED.load(Ordering::Relaxed) { GUEST_PRESENTED.store(true, Ordering::Release); }
}
pub(crate) fn loading() { GUEST_LOADING.store(true, Ordering::Release); }

pub(crate) fn tell_launcher(words: &str) {
    launcher_state("startup", words);
}

pub(crate) fn launcher_state(topic: &str, words: &str) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(|| {
        std::env::var_os("KELVAROQ_LAUNCHER_JOURNAL").is_some_and(|v| v == "1") || std::env::var_os("KELVAROQ_DESKTOP_LOG").is_some()
    });
    if on {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "kelvaroq-state {topic} {words}");
        let _ = out.flush();
    }
}
pub(crate) fn showing() -> bool { WINDOW_UP.load(Ordering::Acquire) }

const FADE_IN: f32 = 0.25;
const FADE_OUT: f32 = 0.3;
const LOADING_GRACE: Duration = Duration::from_secs(25);
const MAX_FREE_WAIT: Duration = Duration::from_secs(90);
const MIN_FRAME: Duration = Duration::from_millis(12);

pub fn is_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_SPLASH").is_none_or(|v| v != "0"))
}

pub fn open() {
    if !crate::presentation::window::has_started() || !is_enabled() || RENDER_FAILED.load(Ordering::Acquire) || WINDOW_UP.swap(true, Ordering::AcqRel) {
        return;
    }
    hold::begin_hold();
    if let Some(game) = crate::presentation::window::game() { adopt(game, false); }
    let spawned = std::thread::Builder::new().name("kelvaroq-splash".into()).spawn(|| {
        let result = std::panic::catch_unwind(run);
        if !matches!(result, Ok(Ok(()))) {
            tracing::warn!(?result, "launch card closed after a rendering error");
            RENDER_FAILED.store(true, Ordering::Release);
        }
        end_hold();
        WINDOW_UP.store(false, Ordering::Release);
        if crate::pipeline::holding_input() { open(); }
    });
    if spawned.is_err() {
        RENDER_FAILED.store(true, Ordering::Release);
        WINDOW_UP.store(false, Ordering::Release);
        end_hold();
    }
}

thread_local! {
    static RESCALED: Cell<Option<(u32, i32, i32)>> = const { Cell::new(None) };
    static DIP_SCALE: Cell<f32> = const { Cell::new(1.0) };
}

extern "system" fn handle_launch_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_NCHITTEST => LRESULT(HTCAPTION as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_DPICHANGED => {
            let r = unsafe { *(lparam.0 as *const RECT) };
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            unsafe {
                let _ = SetWindowPos(hwnd, None, r.left, r.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            let dpi = (wparam.0 & 0xffff) as u32;
            DIP_SCALE.set(dpi as f32 / 96.0);
            RESCALED.set(Some((dpi, w, h)));
            LRESULT(0)
        }
        WM_CLOSE => {
            crate::presentation::window::close();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

static LAUNCH_HWND: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn is_window(hwnd: HWND) -> bool {
    let w = LAUNCH_HWND.load(Ordering::Acquire);
    w != 0 && w == hwnd.0 as usize
}

pub(crate) fn hide() {
    let w = LAUNCH_HWND.load(Ordering::Acquire);
    if w != 0 {
        unsafe {
            let _ = ShowWindowAsync(HWND(w as *mut _), SW_HIDE);
        }
    }
}

struct Window(HWND);

impl Window {
    fn new(hwnd: HWND) -> Self {
        LAUNCH_HWND.store(hwnd.0 as usize, Ordering::Release);
        Window(hwnd)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
        LAUNCH_HWND.store(0, Ordering::Release);
    }
}

fn create_launch_window(x: i32, y: i32, width: i32, height: i32) -> Result<Window> {
    const CLASS_NAME: PCWSTR = w!("KelvaroqLaunch");
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let icon = |metric_x, metric_y| {
            LoadImageW(
                Some(instance.into()),
                PCWSTR(1 as _),
                IMAGE_ICON,
                GetSystemMetrics(metric_x),
                GetSystemMetrics(metric_y),
                LR_DEFAULTCOLOR,
            )
            .map(|h| HICON(h.0))
            .unwrap_or_default()
        };
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(handle_launch_message),
            hInstance: instance.into(),
            lpszClassName: CLASS_NAME,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: icon(SM_CXICON, SM_CYICON),
            hIconSm: icon(SM_CXSMICON, SM_CYSMICON),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW,
            CLASS_NAME,
            w!("Kelvaroq"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let window = Window::new(hwnd);
        let round = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const round).cast(), size_of_val(&round) as u32);
        let none = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&raw const none).cast(), size_of_val(&none) as u32);
        Ok(window)
    }
}

fn sync_interval() -> u32 {
    let mut info = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    let hz = unsafe {
        DwmGetCompositionTimingInfo(HWND::default(), &mut info).ok().and_then(|()| {
            let rate = info.rateRefresh;
            (rate.uiDenominator != 0).then(|| rate.uiNumerator as f64 / rate.uiDenominator as f64)
        })
    };
    hz.map_or(1, |hz| ((hz / 60.0).round() as u32).clamp(1, 4))
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn read_pointer(hwnd: HWND) -> (f32, f32) {
    let (mut p, mut r) = (POINT::default(), RECT::default());
    unsafe {
        if GetCursorPos(&mut p).is_err() || GetWindowRect(hwnd, &mut r).is_err() {
            return (0.0, 0.0);
        }
    }
    let (hw, hh) = (((r.right - r.left) as f32 / 2.0).max(1.0), ((r.bottom - r.top) as f32 / 2.0).max(1.0));
    let x = (p.x as f32 - (r.left as f32 + hw)) / hw;
    let y = -(p.y as f32 - (r.top as f32 + hh)) / hh;
    (x.clamp(-1.5, 1.5), y.clamp(-1.5, 1.5))
}

fn run() -> Result<()> {
    let opened = Instant::now();
    let (work, dpi) = crate::presentation::window::home().unwrap_or((RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, 96));
    let scale = dpi as f32 / 96.0;
    DIP_SCALE.set(scale);
    let (width, height) = ((gpu::WIDTH_DIP * scale).round() as i32, (gpu::HEIGHT_DIP * scale).round() as i32);
    let x = work.left + (work.right - work.left - width) / 2;
    let y = work.top + (work.bottom - work.top - height) / 2;
    let window = create_launch_window(x, y, width, height)?;
    let hwnd = window.0;
    let warp = std::env::var_os("KELVAROQ_SPLASH_WARP").is_some_and(|v| v == "1");
    let language = text::Language::user();
    let plain = matches!(language, text::Language::Ru | text::Language::ZhCn);
    let mut renderer = gpu::Renderer::new(hwnd, width as u32, height as u32, dpi as f32, warp, plain)?;
    let interval = sync_interval();
    tracing::info!(
        drawn_by = %gpu::describe(&renderer),
        width,
        height,
        dpi,
        interval,
        language = ?language,
        "launch window: open"
    );
    let mut eta = eta::Eta::new();
    let mut aim = (0.0f32, 0.0f32);
    let mut last = Instant::now();
    let mut closing: Option<Instant> = None;
    let mut free_since: Option<Instant> = None;
    let mut prepared_since: Option<Instant> = None;
    let mut frames = 0u64;
    let mut told: Option<(u64, u64, Instant)> = None;
    let mut told_loading = false;
    let mut began: Option<Instant> = None;
    loop {
        let mut message = MSG::default();
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    return Ok(());
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let held = crate::pipeline::holding_input();
        let (done, total) = crate::pipeline::splash_counts();
        let stage = if held || done < total {
            Stage::Shaders
        } else if GUEST_LOADING.load(Ordering::Acquire) {
            Stage::Loading
        } else {
            Stage::Starting
        };
        let free = GUEST_PRESENTED.load(Ordering::Acquire) && !held;
        let free_for = if free { free_since.get_or_insert_with(Instant::now).elapsed() } else { Duration::ZERO };
        let prepared = free && crate::pipeline::launch_prepared();
        let prepared_for = if prepared { prepared_since.get_or_insert_with(Instant::now).elapsed() } else { Duration::ZERO };
        let why = if !free {
            None
        } else if look::is_picture_lit() {
            Some("the title's picture is not black")
        } else if crate::diag::capture::scene_shown() {
            Some("the title shows a scene")
        } else if prepared && crate::pipeline::held_once() {
            Some("the pipelines are made, the menu shows")
        } else if prepared && prepared_for >= LOADING_GRACE {
            Some("the pipelines are made, the title loads")
        } else if free_for >= MAX_FREE_WAIT {
            Some("the longest wait")
        } else {
            None
        };
        if closing.is_none() && let Some(why) = why {
            unsafe {
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            end_hold();
            tracing::info!(seconds = opened.elapsed().as_secs_f32(), frames, why, done, total, "launch window: fading out");
            closing = Some(Instant::now());
        }
        if let Some((dpi, w, h)) = RESCALED.take() {
            renderer.resize(w.max(1) as u32, h.max(1) as u32, dpi as f32)?;
        }
        let now = Instant::now();
        let t = began.get_or_insert(now).elapsed().as_secs_f32();
        let dt = now.duration_since(last).as_secs_f32().min(0.25);
        last = now;
        let target = read_pointer(hwnd);
        let k = 1.0 - 0.94f32.powf(dt * 60.0);
        aim = (aim.0 + (target.0 - aim.0) * k, aim.1 + (target.1 - aim.1) * k);
        let left = eta.sample(t as f64, done, total);
        let by_costs = crate::pipeline::start_time_left();
        let (left, estimating) = if done < total {
            (by_costs, by_costs.is_none())
        } else {
            (left, eta.estimating())
        };
        let shown = total;
        let detail = language.detail(stage, done, shown, left, estimating);
        match stage {
            Stage::Shaders if told.is_none_or(|(d, s, at)| (d, s) != (done, shown) && at.elapsed() >= Duration::from_secs(1)) => {
                tell_launcher(&format!("shaders {done} {shown}"));
                told = Some((done, shown, Instant::now()));
            }
            Stage::Loading if !told_loading => {
                tell_launcher("loading");
                told_loading = true;
            }
            _ => {}
        }
        renderer.draw(&gpu::What { t, pointer: aim, stage, done, total: shown, detail: &detail, language })?;
        renderer.present(interval)?;
        if frames == 0 {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
        }
        frames += 1;
        let opacity = match closing {
            Some(at) => 1.0 - at.elapsed().as_secs_f32() / FADE_OUT,
            None => t / FADE_IN,
        };
        renderer.set_opacity(smooth(opacity))?;
        if closing.is_some_and(|at| at.elapsed().as_secs_f32() >= FADE_OUT) {
            break;
        }
        let spent = now.elapsed();
        if spent < MIN_FRAME {
            std::thread::sleep(MIN_FRAME - spent);
        }
    }
    renderer.set_opacity(0.0)?;
    drop(renderer);
    drop(window);
    tracing::info!(seconds = opened.elapsed().as_secs_f32(), frames, "launch window: closed");
    Ok(())
}
