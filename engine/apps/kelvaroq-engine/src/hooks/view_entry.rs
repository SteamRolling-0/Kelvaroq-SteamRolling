// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use kelvaroq_game::handle_map::{self, GROUP, GROUP_BYTES, NULL_KEY, SLOT_BYTES};
use kelvaroq_game::hooks::ViewEntryFill;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

static TABLE: OnceLock<(ViewEntryFill, usize)> = OnceLock::new();

static MISSES: AtomicU64 = AtomicU64::new(0);

const MISSES_SAID: u64 = 16;
const MISSES_PER_LINE: u64 = 1024;

type Fill = extern "system" fn(u64, usize, usize, u64, u64, u64, u64) -> u64;

unsafe fn load<T: Copy>(address: usize) -> T {
    unsafe { (address as *const T).read_unaligned() }
}

unsafe fn global<T: Copy>(address: usize) -> T {
    unsafe { (address as *const T).read_volatile() }
}

unsafe fn key(t: &ViewEntryFill, image: usize, object: usize) -> Option<u32> {
    if object == 0 {
        return Some(NULL_KEY);
    }
    unsafe {
        let pool_type: u8 = load(object + t.pool_type_at);
        let pool: usize = global(image + t.pools + 8 * usize::from(pool_type));
        let base: u64 = load(pool + t.pool_base_at);
        let stride = u64::from(load::<u32>(pool + t.pool_stride_at));
        if stride == 0 {
            return None;
        }
        let index = ((object as u64).wrapping_sub(base) / stride) & 0x1_FFFF;
        let generations: usize = load(pool + t.pool_generations_at);
        let generation: u32 = load(generations + 4 * index as usize);
        Some(handle_map::key(pool_type, index, generation))
    }
}

struct Miss {
    key: u32,
    groups: u32,
    count: u32,
    readers: u32,
    census: handle_map::MissReport,
}

unsafe fn missing(t: &ViewEntryFill, image: usize, key: u32) -> Option<Miss> {
    unsafe {
        let groups: u32 = global(image + t.map_groups);
        let table: usize = global(image + t.map_table);
        if groups != 0 && table == 0 {
            return None;
        }
        let control = |g: usize| -> [u8; GROUP] { load(table + g * GROUP_BYTES) };
        let slot_key =
            |g: usize, s: usize| -> u32 { load(table + g * GROUP_BYTES + GROUP + s * SLOT_BYTES) };
        if handle_map::probe_key(key, groups, control, slot_key).is_some() {
            return None;
        }
        Some(Miss {
            key,
            groups,
            count: global(image + t.map_count),
            readers: global(image + t.readers),
            census: handle_map::describe_miss(key, groups, control, slot_key),
        })
    }
}

fn said(miss: &Miss, id: u64, object: usize, views: u64) {
    let n = MISSES.fetch_add(1, Ordering::Relaxed) + 1;
    if n > MISSES_SAID && !n.is_multiple_of(MISSES_PER_LINE) {
        return;
    }
    let k = miss.key;
    let same = match miss.census.same_slot {
        Some(other) => format!(
            "{other:#x} (generation bits {:#x}: the slot was freed and reused)",
            other >> 22
        ),
        None => "none".to_owned(),
    };
    tracing::warn!(
        "view finish: object {object:#x} (key {k:#x}: pool type {}, slot {:#x}, generation bits {:#x}; entity id {:#x}, \
         views {:#x}) is in no group of the title's map of objects ({} groups, count {}, {} full slots; same slot: {same}; \
         view finish jobs running {:#x}): its item is left out of the views' lists for this frame, where the title's \
         lookup would never end (miss {n})",
        (k >> 17) & 0x1F,
        k & 0x1_FFFF,
        k >> 22,
        id as u32,
        views as u8,
        miss.groups,
        miss.count,
        miss.census.full,
        miss.readers,
    );
}

extern "system" fn entry_filling(
    id: u64,
    object: usize,
    item: usize,
    a: u64,
    b: u64,
    flag: u64,
    views: u64,
) -> u64 {
    let original: Fill = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    if let Some((t, image)) = TABLE.get()
        && let Some(key) = unsafe { key(t, *image, object) }
        && let Some(miss) = unsafe { missing(t, *image, key) }
    {
        said(&miss, id, object, views);
        return 0;
    }
    original(id, object, item, a, b, flag, views)
}

pub fn install(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "an object missing from the title's map spins a job worker until the title's watchdog stops the game";
    let Some(t) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.view_entry_fill) else {
        tracing::warn!("hook: none for this build (frameheap_view_entry_fill_q): {WITHOUT}");
        return;
    };
    let _ = TABLE.set((t, base));
    let f = t.function;
    match unsafe {
        kelvaroq_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            entry_filling as *const () as usize,
            &ORIGINAL,
        )
    } {
        Ok(()) => tracing::debug!(
            "hook: frameheap_view_entry_fill_q at title+{:#x} (its lookup in the map of objects bounded)",
            f.rva
        ),
        Err(e) => tracing::warn!(
            "hook: frameheap_view_entry_fill_q at title+{:#x} not placed: {e}; {WITHOUT}",
            f.rva
        ),
    }
}
