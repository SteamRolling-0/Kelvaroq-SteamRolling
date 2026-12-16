// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::host::host;
use crate::memory::host_pools::Pool;

const STRIDE: usize = kelvaroq_shader::emit::LOOP_REPORT_DWORDS as usize;

const REPORT_DWORDS: usize = kelvaroq_shader::emit::LOOP_REPORT_ENTRIES as usize * STRIDE;

struct LoopReportBuffer {
    buffer: ID3D12Resource,
    data: usize,
}

unsafe impl Send for LoopReportBuffer {}
unsafe impl Sync for LoopReportBuffer {}

static LOOP_REPORT_BUFFER: OnceLock<Option<LoopReportBuffer>> = OnceLock::new();

fn made() -> Option<&'static LoopReportBuffer> {
    LOOP_REPORT_BUFFER.get_or_init(|| {
        let (buffer, data) = host()?.shared_buffer(Pool::Diagnostics, REPORT_DWORDS as u64 * 4)?;
        crate::host::name(&buffer, || "loop report".into());
        tracing::debug!(
            slot = crate::pipeline::translator::chosen().loop_report_slot(),
            "loop report: translated loops stopped by the iteration limit are named (KELVAROQ_LOOP_REPORT)"
        );
        if crate::pipeline::translator::chosen().loop_caps() {
            tracing::info!(
                slot = crate::pipeline::translator::chosen().loop_report_slot(),
                "loop caps (KELVAROQ_LOOP_CAPS): the lanes the translator's per-stage iteration caps stop are counted \
                 by loop (pixel 128, then the pixel is discarded; vertex and mesh 256; compute 4096)"
            );
        }
        Some(LoopReportBuffer { buffer, data: data as usize })
    })
    .as_ref()
}

pub(crate) fn bind_loop_report(heap: &crate::submission::descriptor::host::HostHeap, first_dynamic: u32) {
    if !crate::pipeline::translator::chosen().loop_report() {
        return;
    }
    let slot = crate::pipeline::translator::chosen().loop_report_slot();
    if first_dynamic + 1 != slot {
        tracing::warn!(first_dynamic, slot, "loop report: not shown in a view heap whose slots lie elsewhere");
        return;
    }
    if let Some(made) = made() {
        heap.raw_uav_at(slot, &made.buffer, 0, REPORT_DWORDS as u64 * 4);
    }
}

static LOOPS_FOUND: Mutex<BTreeMap<(u64, u32), u64>> = Mutex::new(BTreeMap::new());

unsafe fn dword(data: *mut u32, entry: usize, i: usize) -> *mut u32 {
    unsafe { data.add(entry * STRIDE + i) }
}

#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn log_stopped_loops() {
    let Some(Some(made)) = LOOP_REPORT_BUFFER.get() else { return };
    let data = made.data as *mut u32;
    let mut found = LOOPS_FOUND.lock().unwrap_or_else(|e| e.into_inner());
    let (mut again, mut torn) = (0u64, 0u64);
    for entry in 0..REPORT_DWORDS / STRIDE {
        let d: [u32; 4] = std::array::from_fn(|i| unsafe { dword(data, entry, i).read_volatile() });
        if d == [0; 4] {
            continue;
        }
        for i in 0..4 {
            unsafe { dword(data, entry, i).write_volatile(0) };
        }
        let Some((hash, offset)) = crate::pipeline::translator::chosen().loop_report_read(d) else {
            torn += 1;
            continue;
        };
        let reports = found.entry((hash, offset)).or_insert(0);
        *reports += 1;
        if *reports == 1 {
            tracing::warn!(
                hash = format_args!("{hash:016x}"),
                loop_at = format_args!("{offset:#x}"),
                "loop report: a translated loop was stopped by the iteration limit (said once per loop)"
            );
        } else {
            again += 1;
        }
    }
    let programs = found.keys().map(|k| k.0).collect::<std::collections::BTreeSet<_>>().len();
    tracing::debug!(
        loops = found.len(),
        programs,
        stopped_again = again,
        torn_entries = torn,
        "  loop report: loops stopped by the iteration limit since the start, their programs, those found again \
         since the last report, entries read in the middle of a store"
    );
}

#[derive(Default)]
struct Caps {
    counts: Vec<u32>,
    held: Vec<Option<Loop>>,
    total: BTreeMap<Loop, u64>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Loop {
    hash: u64,
    offset: u32,
    cap: u32,
    stage: u32,
}

static CAPS: Mutex<Option<Caps>> = Mutex::new(None);

const CAPS_SAID: usize = 40;

pub(crate) fn caps() {
    if !crate::pipeline::translator::chosen().loop_caps() {
        return;
    }
    let Some(Some(made)) = LOOP_REPORT_BUFFER.get() else { return };
    let data = made.data as *mut u32;
    let mut held = CAPS.lock().unwrap_or_else(|e| e.into_inner());
    let caps = held.get_or_insert_with(|| Caps {
        counts: vec![0; REPORT_DWORDS / STRIDE],
        held: vec![None; REPORT_DWORDS / STRIDE],
        total: BTreeMap::new(),
    });
    let mut now: BTreeMap<Loop, u64> = BTreeMap::new();
    let (mut handed, mut unknown) = (0u64, 0u64);
    for entry in 0..REPORT_DWORDS / STRIDE {
        let count = unsafe { dword(data, entry, kelvaroq_shader::emit::LOOP_REPORT_COUNT as usize).read_volatile() };
        let gained = count.wrapping_sub(caps.counts[entry]);
        if gained == 0 {
            continue;
        }
        caps.counts[entry] = count;
        let d: [u32; STRIDE] = std::array::from_fn(|i| unsafe { dword(data, entry, i).read_volatile() });
        let place = kelvaroq_shader::emit::LOOP_REPORT_PLACE as usize;
        let read = crate::pipeline::translator::chosen().loop_report_read([d[0], d[1], d[2], d[3]])
            .map(|(hash, offset)| Loop { hash, offset, cap: d[place], stage: d[place + 1] });
        let who = match (read, caps.held[entry]) {
            (Some(now), Some(before)) if now != before => {
                handed += 1;
                Some(now)
            }
            (Some(now), _) => Some(now),
            (None, before) => before,
        };
        caps.held[entry] = who;
        match who {
            Some(l) => *now.entry(l).or_insert(0) += u64::from(gained),
            None => unknown += u64::from(gained),
        }
    }
    for (&l, &n) in &now {
        let total = caps.total.entry(l).or_insert(0);
        let first = *total == 0;
        *total += n;
        if first {
            tracing::warn!(
                "loop caps (KELVAROQ_LOOP_CAPS): {} loop at {:#x} was stopped by its cap of {} iterations (said once per \
                 loop)",
                name(l),
                l.offset,
                l.cap
            );
        }
    }
    if caps.total.is_empty() && unknown == 0 {
        return;
    }
    let lanes: u64 = now.values().sum();
    let mut heaviest: Vec<(Loop, u64)> = now.into_iter().collect();
    heaviest.sort_by_key(|&(l, n)| (std::cmp::Reverse(n), l));
    let loops = heaviest.len();
    let said: Vec<String> = heaviest
        .into_iter()
        .take(CAPS_SAID)
        .map(|(l, n)| format!("{n} {} loop at {:#x} cap {}", name(l), l.offset, l.cap))
        .collect();
    let programs = caps.total.keys().map(|l| l.hash).collect::<std::collections::BTreeSet<_>>().len();
    tracing::info!(
        "loop caps (KELVAROQ_LOOP_CAPS): {lanes} lanes stopped by a cap since the last line, in {loops} loops ({unknown} \
         in entries without a loop's identity, {handed} entries that changed hands); since the start {} loops of \
         {programs} programs, {} lanes; by loop, the heaviest {} as lanes, program, loop and cap => {}",
        caps.total.len(),
        caps.total.values().sum::<u64>(),
        said.len(),
        said.join(" | ")
    );
}

fn name(l: Loop) -> String {
    let stage = kelvaroq_shader::emit::LoopStage::from_dword(l.stage).map_or("stage?", |s| s.name());
    let hash = format!("{:016x}", l.hash);
    let named = crate::diag::card_time::name_program(stage, &hash);
    if named.contains(&hash) { named.into_owned() } else { format!("{named} [{stage} {hash}]") }
}
