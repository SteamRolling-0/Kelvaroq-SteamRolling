// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod notch;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};

use kelvaroq_game::hooks::PadEffects;

use super::dualsense::{self, Ask, Asked, Choice, FREE, Out, Side, Sony};
use crate::settings::profile_text::PadEffectSettings;

struct Placed {
    original: usize,
    classes: Vec<usize>,
    value_bytes: &'static [u8],
}

static PLACED: OnceLock<Placed> = OnceLock::new();
static HOOKED: AtomicBool = AtomicBool::new(false);

static ASKED: Mutex<Asked> = Mutex::new(Asked::NONE);

static CHOICE: AtomicU32 = AtomicU32::new(1 | 1 << 1 | 1 << 2 | 100 << 8 | 100 << 16);

static LISTS: AtomicU64 = AtomicU64::new(0);
static CHANGES: AtomicU64 = AtomicU64::new(0);
static STRANGERS: AtomicU64 = AtomicU64::new(0);

pub fn off() -> bool {
    static OFF: LazyLock<bool> =
        LazyLock::new(|| std::env::var("KELVAROQ_PAD_EFFECTS").is_ok_and(|v| v.trim() == "0" || v.trim().eq_ignore_ascii_case("off")));
    *OFF
}

fn logged() -> bool {
    static LOG: LazyLock<bool> = LazyLock::new(|| std::env::var("KELVAROQ_PAD_EFFECTS_LOG").is_ok_and(|v| v.trim() == "1"));
    *LOG
}

pub fn placed() -> bool {
    HOOKED.load(Ordering::Acquire)
}

pub fn install(blake3_hex: &str, base: usize) {
    if off() {
        tracing::info!(
            "pad effects: off (KELVAROQ_PAD_EFFECTS=0): no hook in the title; a DualSense's triggers stay free and a \
             PlayStation pad's light bar keeps its colour"
        );
        return;
    }
    let Some(effects) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.pad_effects) else {
        tracing::info!("pad effects: none for this build: a DualSense's triggers stay free, its light bar keeps its colour");
        return;
    };
    match unsafe { place(base, &effects) } {
        Ok(()) => {
            HOOKED.store(true, Ordering::Release);
            tracing::info!(
                entry = format_args!("title+{:#x}", effects.apply_entry),
                apply = format_args!("title+{:#x}", effects.apply.rva),
                "pad effects: the title's trigger effects and light bar colours are read after its pad's apply ({} effect \
                 classes checked); a DualSense in a slot the title reads plays them",
                effects.value_bytes.len()
            );
            if let Some(throttle) = &effects.throttle_notch {
                notch::install(base, throttle);
            }
        }
        Err(why) => tracing::warn!("pad effects: not placed ({why}): a DualSense's triggers stay free"),
    }
}

fn getter(kind: u8) -> Vec<u8> {
    if kind == 0 { vec![0x31, 0xC0, 0xC3] } else { vec![0xB8, kind, 0, 0, 0, 0xC3] }
}

unsafe fn place(base: usize, effects: &PadEffects) -> Result<(), String> {
    let apply = base + effects.apply.rva;
    let first = unsafe { std::slice::from_raw_parts(apply as *const u8, effects.apply.entry.len()) };
    if first != effects.apply.entry {
        return Err(format!("the apply at title+{:#x} is not the code expected", effects.apply.rva));
    }
    let entry = base + effects.apply_entry;
    let held = unsafe { (entry as *const usize).read_unaligned() };
    if held != apply {
        return Err(format!("the table entry at title+{:#x} does not hold the apply", effects.apply_entry));
    }
    let mut classes = Vec::with_capacity(effects.value_bytes.len());
    for (kind, &bytes) in effects.value_bytes.iter().enumerate() {
        let table = base + effects.classes + kind * effects.class_stride;
        let get = unsafe { ((table + 8) as *const usize).read_unaligned() };
        if get < base || get >= base + effects.classes || bytes > 16 {
            return Err(format!("the effect class {kind}'s table at title+{:#x} is not one", table - base));
        }
        let want = getter(kind as u8);
        if unsafe { std::slice::from_raw_parts(get as *const u8, want.len()) } != want.as_slice() {
            return Err(format!("the effect class {kind}'s kind getter is not the code expected"));
        }
        classes.push(table);
    }
    if PLACED.set(Placed { original: apply, classes, value_bytes: effects.value_bytes }).is_err() {
        return Err("placed twice".into());
    }
    let ours = apply_then_read as *const () as usize;
    unsafe { kelvaroq_loader::patch(entry, &apply.to_le_bytes(), &ours.to_le_bytes()) }.map_err(|e| e.to_string())

}

#[repr(C)]
struct List {
    objects: *const usize,
    count: u32,
}

type Apply = unsafe extern "system" fn(usize, *const List) -> usize;

unsafe extern "system" fn apply_then_read(pad: usize, list: *const List) -> usize {
    let Some(placed) = PLACED.get() else {
        super::hook_stop::unplaced("apply_then_read");
    };
    let result = unsafe { std::mem::transmute::<usize, Apply>(placed.original)(pad, list) };
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        unsafe { read(placed, list) }
    }));
    result
}

const LIST_MAX: u32 = 64;

unsafe fn read(placed: &Placed, list: *const List) {
    if list.is_null() {
        return;
    }
    let List { objects, count } = unsafe { list.read_unaligned() };
    if objects.is_null() || count == 0 || count > LIST_MAX {
        return;
    }
    LISTS.fetch_add(1, Ordering::Relaxed);
    let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    for i in 0..count as usize {
        let object = unsafe { objects.add(i).read_unaligned() };
        if object == 0 {
            continue;
        }
        let class = unsafe { (object as *const usize).read_unaligned() };
        let Some(kind) = placed.classes.iter().position(|&c| c == class) else {
            STRANGERS.fetch_add(1, Ordering::Relaxed);
            continue;
        };
        let (target, values) = unsafe {
            (
                ((object + 8) as *const u32).read_unaligned(),
                std::slice::from_raw_parts((object + 0x10) as *const u8, usize::from(placed.value_bytes[kind])),
            )
        };
        let ask = dualsense::ask(kind as u8, target, values);
        first_of_its_kind(kind as u8, target, ask);
        if asked.take(ask) {
            CHANGES.fetch_add(1, Ordering::Relaxed);
            if logged() {
                said_asked(ask);
            }
        }
    }
}

fn target_name(target: u32) -> &'static str {
    match target {
        0 => "the left motor",
        1 => "the right motor",
        2 => "L2",
        3 => "R2",
        4 => "the light bar",
        _ => "another target",
    }
}

fn first_of_its_kind(kind: u8, target: u32, ask: Ask) {
    static SEEN: Mutex<Vec<(u8, u32)>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    if seen.len() < 64 && !seen.contains(&(kind, target)) {
        seen.push((kind, target));
        tracing::info!(kind, target, "pad effects: the title's first effect of kind {kind} on {}: {ask:?}", target_name(target));
    }
}

const LINES_MAX: u64 = 5000;

fn said_asked(ask: Ask) {
    static LINES: AtomicU64 = AtomicU64::new(0);
    let n = LINES.fetch_add(1, Ordering::Relaxed);
    if n >= LINES_MAX {
        if n == LINES_MAX {
            tracing::info!("pad effects: {LINES_MAX} changes logged, the next ones are only counted");
        }
        return;
    }
    let percent = choice().percent;
    match ask {
        Ask::Trigger(side, pull) => tracing::info!(
            "pad effects: the title asks {}: {pull:?} -> DualSense {} (at {percent} %)",
            if side == Side::Left { "L2" } else { "R2" },
            hex(&dualsense::trigger_bytes(pull, percent))
        ),
        Ask::RumbleEnd(side) => {
            tracing::info!("pad effects: the title's rumble on {} ends", if side == Side::Left { "L2" } else { "R2" })
        }
        Ask::Light(Some([r, g, b])) => tracing::info!("pad effects: the title asks the light bar: #{r:02x}{g:02x}{b:02x}"),
        Ask::Light(None) => tracing::info!("pad effects: the title gives the light bar back (the pad's blue)"),
        Ask::Motors | Ask::Unknown => {}
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

pub(super) fn said_sent(pad: Sony, bluetooth: bool, out: &Out, report: &[u8]) {
    if out.left.is_none() && out.right.is_none() && out.light.is_none() {
        return;
    }
    static LINES: AtomicU64 = AtomicU64::new(0);
    let n = LINES.fetch_add(1, Ordering::Relaxed);
    if !(n == 0 || logged() && n < LINES_MAX) {
        return;
    }
    let trigger = |t: Option<[u8; 11]>| t.map_or_else(|| "kept".to_owned(), |b| hex(&b));
    tracing::info!(
        "pad effects: sent to the {} ({}): L2 {}, R2 {}, light bar {}; report {} ({} bytes)",
        if pad == Sony::DualSense { "DualSense" } else { "DualShock 4" },
        if bluetooth { "Bluetooth" } else { "USB" },
        if pad == Sony::DualSense { trigger(out.left) } else { "none".into() },
        if pad == Sony::DualSense { trigger(out.right) } else { "none".into() },
        out.light.map_or_else(|| "kept".to_owned(), |[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}")),
        hex(&report[..report.len().min(12)]),
        report.len()
    );
}

pub(super) fn choose(settings: PadEffectSettings) {
    let packed = u32::from(settings.adaptive_triggers)
        | u32::from(settings.light_bar) << 1
        | u32::from(settings.haptics) << 2
        | u32::from(settings.trigger_intensity.clamp(1, 100)) << 8
        | u32::from(settings.vibration_intensity.clamp(1, 100)) << 16;
    let before = CHOICE.swap(packed, Ordering::Relaxed);
    if before != packed {
        tracing::info!(
            "pad effects: the player's choice: adaptive triggers {}, at {} % of the title's force, light bar {}, native \
             vibration {} at {} % of the title's strength",
            if settings.adaptive_triggers { "on" } else { "off" },
            settings.trigger_intensity,
            if settings.light_bar { "on" } else { "off" },
            if settings.haptics { "on" } else { "off" },
            settings.vibration_intensity
        );
    }
}

pub(super) fn vibration() -> super::haptics::Choice {
    let packed = CHOICE.load(Ordering::Relaxed);
    super::haptics::Choice { on: packed & 1 << 2 != 0, percent: (packed >> 16) as u8 }
}

pub(super) fn dualsense_at_hand(throttle: Option<f32>) {
    notch::at_hand(throttle);
}

fn choice() -> Choice {
    if off() {
        return Choice { triggers: false, percent: 100, light: false };
    }
    let packed = CHOICE.load(Ordering::Relaxed);
    Choice { triggers: packed & 1 != 0, light: packed & 2 != 0, percent: (packed >> 8) as u8 }
}

pub(super) fn for_pad(pad: Sony, seated: bool, levels: (f32, f32)) -> ([u8; 11], [u8; 11], Option<[u8; 3]>) {
    if !seated {
        return (FREE, FREE, None);
    }
    let asked = *ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    let (left, right, light) = dualsense::wanted(&asked, placed(), levels, choice());
    match pad {
        Sony::DualSense => (left, right, light),
        Sony::DualShock4 => (FREE, FREE, light),
    }
}

pub(super) fn report() {
    let lists = LISTS.swap(0, Ordering::Relaxed);
    let changes = CHANGES.swap(0, Ordering::Relaxed);
    let strangers = STRANGERS.swap(0, Ordering::Relaxed);
    if changes == 0 && strangers == 0 && !(logged() && placed()) {
        return;
    }
    let asked = *ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    let (left, right) = asked.played();
    tracing::info!(
        "pad effects since the last line: {lists} lists read, {changes} effects changed, {strangers} objects of another \
         class; now L2 {:?}, R2 {:?}, light bar {}",
        left,
        right,
        match (asked.light_driven, asked.light) {
            (false, _) => "the pad's".to_owned(),
            (true, None) => "given back".to_owned(),
            (true, Some([r, g, b])) => format!("#{r:02x}{g:02x}{b:02x}"),
        }
    );
}
