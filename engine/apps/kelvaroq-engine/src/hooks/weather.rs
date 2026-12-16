// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use kelvaroq_game::hooks::GuestFunction;
use kelvaroq_game::weather::{Lock, Pin, Release, Sample, TitleWeather, Watch, Why, game_seconds};
use kelvaroq_hle::modules::storage::xgamesave;

const OWN: &str = "a weather lock lasts until a script drops it";

static UPDATE: AtomicUsize = AtomicUsize::new(0);
static PLACED: OnceLock<Placed> = OnceLock::new();
static WATCH: Mutex<Watch> = Mutex::new(Watch::new());

struct Placed {
    base: usize,
    table: &'static TitleWeather,
}

type HoldElapsed = extern "system" fn(*const [u8; 32]) -> u8;
type DropLock = extern "system" fn();

extern "system" fn weather_updating() {
    if let Some(placed) = PLACED.get() {
        unsafe { step(placed) };
    }
    let original: extern "system" fn() =
        unsafe { std::mem::transmute(UPDATE.load(Ordering::Acquire)) };
    original()
}

unsafe fn step(p: &Placed) {
    let t = p.table;
    let at = |rva: usize| p.base + rva;
    let (clock, forced, frozen, timed, scripted, off) = unsafe {
        (
            (at(t.clock) as *const [u8; 32]).read_volatile(),
            (at(t.forced) as *const i32).read_volatile(),
            (at(t.frozen) as *const u8).read_volatile(),
            (at(t.timed_target) as *const i32).read_volatile(),
            (at(t.scripted) as *const [i32; 2]).read_volatile(),
            (at(t.dynamic_off) as *const i32).read_volatile(),
        )
    };
    let scripted = scripted[0] != -1 && scripted[1] != -1;
    let tests_hold = off == 0 && frozen == 0 && !scripted && forced < 0;
    let hold = at(t.hold_until) as *mut i32;
    unsafe {
        if !tests_hold && hold.read_volatile() > 0 {
            let elapsed: HoldElapsed = std::mem::transmute(at(t.hold_elapsed.rva));
            if elapsed(&clock) != 0 {
                hold.write_volatile(0);
                tracing::debug!(
                    "weather: an elapsed hold cleared, as the title's own test calls it"
                );
            }
        }
    }
    let sample = Sample {
        now: game_seconds(&clock),
        lock: Lock::of(forced, frozen),
        moving: timed != -1 || (scripted && frozen == 0) || off != 0,
        blending: timed != -1,
        saves: xgamesave::saves(),
    };
    let due = WATCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .sample(sample);
    if let Some(release) = due {
        unsafe { hand_back(p, release) };
    }
}

unsafe fn hand_back(p: &Placed, r: Release) {
    let t = p.table;
    let what = match r.lock.forced {
        Some(kind) => format!(
            "forced weather type {kind}{}",
            if r.lock.frozen { ", frozen" } else { "" }
        ),
        None => "frozen weather".to_owned(),
    };
    let release = if r.lock.forced.is_some() {
        &t.drop_persistent
    } else {
        &t.drop_forced
    };
    let after = unsafe {
        std::mem::transmute::<usize, DropLock>(p.base + release.rva)();
        Lock::of(
            ((p.base + t.forced) as *const i32).read_volatile(),
            ((p.base + t.frozen) as *const u8).read_volatile(),
        )
    };
    let why = match r.why {
        Why::AfterSave => "still held 10 game minutes after a save",
        Why::WholeDay => "held a whole game day",
    };
    let minutes = r.held / 60;
    match after {
        None => tracing::info!(
            "weather: {what} {why} ({minutes} game minutes), handed back to the schedule by the title's drop"
        ),
        Some(left) => tracing::warn!(
            "weather: {what} {why} ({minutes} game minutes): the title's drop left {left:?}"
        ),
    }
}

fn same(base: usize, f: &GuestFunction) -> bool {
    unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) == f.entry }
}

fn pinned(base: usize, pin: &Pin) -> bool {
    unsafe {
        std::slice::from_raw_parts((base + pin.rva) as *const u8, pin.bytes.len()) == pin.bytes
    }
}

static CLOCK: OnceLock<usize> = OnceLock::new();

fn read_clock() -> Option<[u8; 32]> {
    let at = *CLOCK.get()?;
    Some(unsafe { (at as *const [u8; 32]).read_volatile() })
}

pub fn sky_clock(blake3_hex: &str, base: usize) {
    const FIXED: &str = "the uniform light without ray tracing keeps noon's level at every hour";
    let Some(table) =
        kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.weather.as_ref())
    else {
        tracing::info!("weather: no clock for this build: {FIXED}");
        return;
    };
    match table.pins.iter().find(|pin| pin.names == table.clock) {
        Some(pin) if pinned(base, pin) => {}
        _ => {
            tracing::warn!(
                "weather: the clock at title+{:#x} is not the table's: {FIXED}",
                table.clock
            );
            return;
        }
    }
    if CLOCK.set(base + table.clock).is_err() {
        return;
    }
    kelvaroq_hle::absent::set_clock_source(read_clock);
    tracing::info!(
        "weather: the title's clock at title+{:#x} given to the uniform light without ray tracing \
         (KELVAROQ_RT_ABSENT_LIGHT_SKY=0 keeps its level fixed)",
        table.clock
    );
}

pub fn install(blake3_hex: &str, base: usize) {
    if std::env::var_os("KELVAROQ_WEATHER_RELEASE").is_some_and(|v| v == "0") {
        tracing::info!("weather: no detour (KELVAROQ_WEATHER_RELEASE=0): {OWN}");
        return;
    }
    if std::env::var_os("BENCHMARK_RUN_DIR").is_some_and(|v| !v.is_empty()) {
        tracing::info!("weather: no detour during a benchmark: {OWN}");
        return;
    }
    let Some(table) =
        kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.weather.as_ref())
    else {
        tracing::info!("weather: no table for this build: {OWN}");
        return;
    };
    if let Some(pin) = table.pins.iter().find(|pin| !pinned(base, pin)) {
        tracing::warn!(
            "weather: the code at title+{:#x} is not the table's: no detour, {OWN}",
            pin.rva
        );
        return;
    }
    if let Some(f) = table.functions().into_iter().find(|f| !same(base, f)) {
        tracing::warn!(
            "weather: the function at title+{:#x} is not the table's: no detour, {OWN}",
            f.rva
        );
        return;
    }
    if PLACED.set(Placed { base, table }).is_err() {
        tracing::warn!("weather: placed before: not placed again");
        return;
    }
    xgamesave::count_saves(table.save_slots);
    let f = &table.update;
    match unsafe {
        kelvaroq_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            weather_updating as *const () as usize,
            &UPDATE,
        )
    } {
        Ok(()) => tracing::info!(
            "weather: detour at title+{:#x}: a weather lock left by a script goes back to the schedule 10 game minutes after a \
             save or after a whole game day, never during a transition; KELVAROQ_WEATHER_RELEASE=0 turns it off",
            f.rva
        ),
        Err(e) => tracing::warn!(
            "weather: the detour at title+{:#x} not placed: {e}; {OWN}",
            f.rva
        ),
    }
}
