// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use kelvaroq_shader::emit::{CONSTANTS_IN_HEAP, DIRECT_ROWS_MAX};

use crate::host::HostList;
use crate::submission::descriptor::host::HostHeap;

use super::{At, State};

pub(crate) static SHIFTED: AtomicU64 = AtomicU64::new(0);

pub(crate) static COPIED: AtomicU64 = AtomicU64::new(0);

pub(crate) static COPIED_PAST: AtomicU64 = AtomicU64::new(0);

pub(crate) static COPIED_OFF_16: AtomicU64 = AtomicU64::new(0);

pub(crate) static CARD: AtomicU64 = AtomicU64::new(0);

pub(crate) static CARD_UNMADE: AtomicU64 = AtomicU64::new(0);

pub(in crate::submission::draw) const UNMADE: u64 = u64::MAX;

pub(crate) fn in_place() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_DIRECT_IN_PLACE")
            .is_none_or(|v| v.to_str().map(str::trim) != Some("0"));
        tracing::info!(
            on,
            "direct constants: views on 16 bytes but not on 256 {} (KELVAROQ_DIRECT_IN_PLACE{})",
            if on {
                "are taken in place, past the boundary their CBV is bound at"
            } else {
                "are copied"
            },
            if on { "=0: copied" } else { "=0" }
        );
        on
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bound {
    gpu: u64,
    rows: u32,
}

impl Bound {
    fn at(gpu: u64) -> Bound {
        Bound { gpu, rows: 0 }
    }
}

impl State {
    pub(super) fn direct_constants(
        &mut self,
        list: &HostList,
        host: &HostHeap,
        (compute, at): (bool, At),
        direct: &[(u32, u32, usize)],
        rows: bool,
    ) {
        let shifted = rows && in_place();
        for &(entry, end, register) in direct {
            let word = self
                .built_ref(compute, at)
                .words
                .get(entry as usize)
                .copied();
            self.direct_constant(list, host, (word, end), register, shifted);
        }
    }

    fn direct_constant(
        &mut self,
        list: &HostList,
        host: &HostHeap,
        (word, end): (Option<u32>, u32),
        register: usize,
        shifted: bool,
    ) {
        let bound = address(list, host, word, end, shifted);
        if let Some(place) = self.scratch.direct.get_mut(register) {
            *place = bound.map_or(UNMADE, |b| b.gpu);
        }
        self.scratch.direct_rows = with_rows(
            self.scratch.direct_rows,
            register,
            bound.map_or(0, |b| b.rows),
        );
    }

    pub(in crate::submission::draw) fn direct_rows(&self) -> u32 {
        self.scratch.direct_rows
    }
}

fn with_rows(word: u32, register: usize, rows: u32) -> u32 {
    let field = 4 * register as u32;
    let mask = DIRECT_ROWS_MAX.checked_shl(field).unwrap_or(0);
    (word & !mask) | (rows.checked_shl(field).unwrap_or(0) & mask)
}

fn address(
    list: &HostList,
    host: &HostHeap,
    word: Option<u32>,
    end: u32,
    shifted: bool,
) -> Option<Bound> {
    let zeros = || crate::memory::shadow::zeros().map(Bound::at);
    let Some(word) = word else {
        return zeros();
    };
    if word & CONSTANTS_IN_HEAP != 0 {
        let Some((gpu, title, room)) = host.heap_view_place(word & 0x0fff_ffff) else {
            return zeros();
        };
        let taken = taken_in_place(gpu, room >= u64::from(end), shifted);
        let shown = room.min(u64::from(end)) as u32;
        let card_written = crate::pipeline::direct_guard::on()
            && crate::memory::fed_heap::card_may_have_written(title, u64::from(shown));
        if heap_source(taken.is_ok(), card_written) == HeapSource::Card {
            if let Some(gpu) = on_card(list, title, shown, end) {
                return Some(Bound::at(gpu));
            }
            said(
                "direct constants: a view of bytes the card may have written found no room for its copy on the card, \
                 taken as without the guard (KELVAROQ_DIRECT_GUARDS)",
                &CARD_UNMADE,
            );
        }
        return taken_or_copied(list, taken, title, shown, end);
    }
    if let Some((gpu, title, size)) = host.constants_at(word) {
        let taken = taken_in_place(
            gpu,
            u64::from(size).next_multiple_of(256) >= u64::from(end),
            shifted,
        );
        return taken_or_copied(list, taken, title, size.min(end), end);
    }
    zeros()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotInPlace {
    Past,
    Off16,
    Asked,
}

fn taken_in_place(gpu: u64, inside: bool, shifted: bool) -> Result<Bound, NotInPlace> {
    if !inside {
        return Err(NotInPlace::Past);
    }
    if gpu.is_multiple_of(256) {
        return Ok(Bound::at(gpu));
    }
    if !gpu.is_multiple_of(16) {
        return Err(NotInPlace::Off16);
    }
    if !shifted {
        return Err(NotInPlace::Asked);
    }
    Ok(Bound {
        gpu: gpu & !255,
        rows: (gpu & 255) as u32 / 16,
    })
}

fn taken_or_copied(
    list: &HostList,
    taken: Result<Bound, NotInPlace>,
    title: u64,
    n: u32,
    end: u32,
) -> Option<Bound> {
    match taken {
        Ok(bound) => {
            if bound.rows != 0 {
                said_often(
                    "direct constants: views taken in place with an offset of 1 to 15 rows (KELVAROQ_DIRECT_IN_PLACE)",
                    &SHIFTED,
                    &SHIFTED_HERE,
                );
            }
            Some(bound)
        }
        Err(why) => {
            match why {
                NotInPlace::Past => said(
                    "direct constants: views copied, their program reading past what their list shows \
                     (KELVAROQ_DIRECT_BINDINGS)",
                    &COPIED_PAST,
                ),
                NotInPlace::Off16 => said(
                    "direct constants: views copied, their address not on 16 bytes (KELVAROQ_DIRECT_BINDINGS)",
                    &COPIED_OFF_16,
                ),
                NotInPlace::Asked => {}
            }
            copied(list, title, n, end).map(Bound::at)
        }
    }
}

fn copied(list: &HostList, title: u64, n: u32, end: u32) -> Option<u64> {
    let (_, _, gpu, to) = list.scratch_view(u64::from(end))?;
    unsafe { std::ptr::write_bytes(to.add(n as usize), 0, (end - n) as usize) };
    if n > 0 {
        list.defer_fill(
            to,
            title as *const u8,
            n as usize,
            crate::host::StepFrom::FillTable,
        );
    }
    if COPIED.load(Relaxed) == 0 {
        tracing::debug!(
            title = format_args!("{title:#x}"),
            n,
            end,
            "direct constants: a view copied, its address not on 256 bytes or its reads past what its list shows \
             (KELVAROQ_DIRECT_BINDINGS)"
        );
    }
    said(
        "direct constants: views copied from title memory (KELVAROQ_DIRECT_BINDINGS)",
        &COPIED,
    );
    Some(gpu)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeapSource {
    InPlace,
    Card,
    Title,
}

fn heap_source(fits: bool, card_written: bool) -> HeapSource {
    if card_written {
        HeapSource::Card
    } else if fits {
        HeapSource::InPlace
    } else {
        HeapSource::Title
    }
}

fn on_card(list: &HostList, title: u64, n: u32, end: u32) -> Option<u64> {
    let fed = crate::memory::fed_heap::copy_holding(title, u64::from(n))?;
    let (buffer, at) = list.card_constants_reaching(fed, title, u64::from(n), u64::from(end))?;
    said(
        "direct constants: a view of bytes the card may have written, copied on the card (KELVAROQ_DIRECT_GUARDS)",
        &CARD,
    );
    Some(unsafe { buffer.GetGPUVirtualAddress() } + at)
}

fn said(what: &'static str, counter: &AtomicU64) {
    let n = counter.fetch_add(1, Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::info!(count = n, "{what}");
    }
}

thread_local! {
    static SHIFTED_HERE: Cell<u64> = const { Cell::new(0) };
}

const BATCH: u64 = 64;

fn said_often(
    what: &'static str,
    counter: &AtomicU64,
    here: &'static std::thread::LocalKey<Cell<u64>>,
) {
    let by = if counter.load(Relaxed) < BATCH {
        1
    } else {
        let kept = here.get() + 1;
        if kept < BATCH {
            here.set(kept);
            return;
        }
        here.set(0);
        kept
    };
    let was = counter.fetch_add(by, Relaxed);
    let power = 1u64 << (was + by).ilog2();
    if power > was {
        tracing::info!(count = power, "{what}");
    }
}
