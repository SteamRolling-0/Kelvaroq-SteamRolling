// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once, OnceLock};
use std::time::Duration;

use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

const MINUTE: Duration = Duration::from_secs(60);

static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
static MEASURING: AtomicBool = AtomicBool::new(false);
static EVER: AtomicBool = AtomicBool::new(false);
static LINES: Mutex<()> = Mutex::new(());
static MINUTES: Once = Once::new();

fn dir() -> Option<&'static PathBuf> {
    DIR.get_or_init(|| {
        let p = PathBuf::from(std::env::var_os("KELVAROQ_SESSION_DIR").filter(|p| !p.is_empty())?);
        p.is_absolute().then_some(p)
    })
    .as_ref()
}

pub fn start() {
    super::dark_entry::start();
    super::hair_trace::start();
    let Some(d) = dir() else { return };
    let asked = std::env::var("KELVAROQ_SESSION_MEASURE").is_ok_and(|v| v == "1");
    tracing::info!(folder = %d.display(), on = asked, "measured session: the launcher's folder; the F10 menu turns it on and off");
    if asked {
        set(true);
    }
}

pub fn available() -> bool {
    dir().is_some()
}

pub fn measuring() -> bool {
    MEASURING.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn recording() -> bool {
    MEASURING.load(Ordering::Relaxed) || DIR.get().is_none_or(Option::is_none)
}

pub(crate) fn frame_path() -> Option<PathBuf> {
    if EVER.load(Ordering::Relaxed) { dir().map(|d| d.join("presents.csv")) } else { None }
}

pub fn set(on: bool) {
    apply(on, None);
}

pub fn set_from_menu(on: bool) {
    apply(on, Some("menu"));
}

/// What a line says of who asked: nothing for the launcher's option, `,"by":"menu"` for the F10 menu.
fn by_field(by: Option<&str>) -> String {
    by.map_or_else(String::new, |who| format!(",\"by\":\"{who}\""))
}

fn apply(on: bool, by: Option<&str>) {
    let Some(d) = dir() else { return };
    if on == measuring() && (on || EVER.load(Ordering::Relaxed)) {
        return;
    }
    if on {
        if let Err(e) = std::fs::create_dir_all(d) {
            tracing::warn!(folder = %d.display(), error = %e, "measured session: its folder could not be made, not measured");
            return;
        }
        EVER.store(true, Ordering::Relaxed);
        MINUTES.call_once(|| {
            if let Err(e) = std::thread::Builder::new().name("kelvaroq-session".into()).spawn(minutes) {
                tracing::warn!(error = %e, "measured session: no thread for its minutes; frame times only");
            }
        });
    }
    MEASURING.store(on, Ordering::Relaxed);
    crate::overlay::presents::window::reset();
    line(d, if on { "on" } else { "off" }, by);
    tracing::info!(on, "measured session: {}", if on { "measured from now" } else { "no longer measured" });
}

fn minutes() {
    loop {
        std::thread::sleep(MINUTE);
        if let Some(d) = dir()
            && measuring()
        {
            line(d, "minute", None);
        }
    }
}

pub(super) fn clock() -> (i64, i64) {
    let (mut ticks, mut hz) = (0i64, 0i64);
    unsafe {
        QueryPerformanceCounter(&mut ticks);
        QueryPerformanceFrequency(&mut hz);
    }
    (ticks, hz)
}

fn line(d: &Path, event: &str, by: Option<&str>) {
    let (ticks, hz) = clock();
    let (private, working) = process_memory();
    let card = crate::host::made().and_then(|h| h.video_memory());
    let mut text = format!(
        "{{\"event\":\"{event}\",\"qpc_ticks\":{ticks},\"qpc_hz\":{hz},\"pipelines_made\":{},\"private_mb\":{},\"working_set_mb\":{}",
        crate::pipeline::made_total(),
        private >> 20,
        working >> 20
    );
    text.push_str(&format!(
        ",\"small_profile_armed\":{},\"small_profile_step\":{},\"manual_texture_drop_levels\":{},\"small_profile_card_time\":{}",
        crate::memory::card_budget::small_profile::armed(),
        crate::memory::card_budget::small_profile::step(),
        crate::memory::card_budget::texture_drop(),
        crate::memory::card_budget::small_profile::card_time_on()
    ));
    if let Some([budget, used, ..]) = card {
        text.push_str(&format!(",\"vram_mb\":{},\"vram_budget_mb\":{}", used >> 20, budget >> 20));
    }
    if card.is_some()
        && *crate::memory::card_budget::hysteresis::ENABLED
        && let Some(f) = crate::memory::card_budget::figures()
        && f.budget > 0
    {
        let pressure = crate::memory::card_budget::pressure::session_pressure(&f);
        text.push_str(&format!(",\"vram_pressure\":{pressure}"));
    }
    if let Some([_, _, _, shared]) = card
        && crate::memory::card_budget::pressure::spill_on()
    {
        let [spill, over_s] = crate::memory::card_budget::pressure::take_minute();
        text.push_str(&format!(
            ",\"shared_mb\":{},\"vram_spill_peak_mb\":{},\"vram_over_s\":{over_s}",
            shared >> 20,
            spill >> 20
        ));
    }
    if let Some((refused, peak, budget)) = crate::memory::pager::session_figures() {
        text.push_str(&format!(
            ",\"stream_refused\":{refused},\"stream_peak_mb\":{},\"stream_budget_mb\":{}",
            peak >> 20,
            budget >> 20
        ));
    }
    text.push_str(&by_field(by));
    text.push_str("}\n");
    let _held = LINES.lock().unwrap_or_else(|e| e.into_inner());
    let written = OpenOptions::new().create(true).append(true).open(d.join("session.jsonl")).and_then(|mut f| f.write_all(text.as_bytes()));
    if let Err(e) = written {
        tracing::warn!(error = %e, "measured session: session.jsonl not written");
    }
}

fn process_memory() -> (u64, u64) {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (c.PagefileUsage as u64, c.WorkingSetSize as u64)
}
