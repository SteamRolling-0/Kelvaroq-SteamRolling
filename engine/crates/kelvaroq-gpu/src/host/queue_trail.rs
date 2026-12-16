// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use windows::Win32::Graphics::Direct3D12::{ID3D12CommandQueue, ID3D12Fence};
use windows::core::Interface;

use super::Host;
use super::submit::STARTED;
use crate::submission::queue::host_queues::{COMPUTE, GRAPHICS};

pub(crate) const TILE_NOTES: usize = 32;

fn wanted(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = wanted(
            std::env::var("KELVAROQ_REMOVAL_QUEUE_TRAIL")
                .ok()
                .as_deref(),
        );
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "removal queue trail: a lost card's report gives the last tile mapping updates and, \
             per queue, the last signal, the last wait and the fence values last read \
             (KELVAROQ_REMOVAL_QUEUE_TRAIL=0: off)"
        );
        on
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Queue {
    Graphics = 0,
    Compute = 1,
    Copy = 2,
    Scatter = 3,
    Other = 4,
}

const QUEUES: usize = 5;

impl Queue {
    const ALL: [Queue; QUEUES] = [
        Queue::Graphics,
        Queue::Compute,
        Queue::Copy,
        Queue::Scatter,
        Queue::Other,
    ];

    fn name(self) -> &'static str {
        match self {
            Queue::Graphics => "the graphics queue",
            Queue::Compute => "the host compute queue",
            Queue::Copy => "the copy queue",
            Queue::Scatter => "the scatter queue",
            Queue::Other => "another queue",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Fence {
    Graphics = 0,
    Compute = 1,
    Copy = 2,
    Scatter = 3,
    Tiles = 4,
    Other = 5,
}

const FENCES: usize = 6;

impl Fence {
    const ALL: [Fence; FENCES] = [
        Fence::Graphics,
        Fence::Compute,
        Fence::Copy,
        Fence::Scatter,
        Fence::Tiles,
        Fence::Other,
    ];

    fn name(self) -> &'static str {
        match self {
            Fence::Graphics => "the graphics queue's fence",
            Fence::Compute => "the host compute queue's fence",
            Fence::Copy => "the copy queue's fence",
            Fence::Scatter => "the scatter queue's fence",
            Fence::Tiles => "the tile mappings' fence",
            Fence::Other => "another fence",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct TileNote {
    pub(crate) at: u64,
    pub(crate) started: u64,
    pub(crate) unmap: bool,
    pub(crate) calls: u32,
    pub(crate) regions: u32,
    pub(crate) tiles: u32,
    pub(crate) queue: Queue,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct FenceNote {
    at: u64,
    started: u64,
    fence: Fence,
    value: u64,
}

struct Ring {
    notes: [Option<TileNote>; TILE_NOTES],
    next: usize,
    len: usize,
}

impl Ring {
    const fn new() -> Ring {
        Ring {
            notes: [None; TILE_NOTES],
            next: 0,
            len: 0,
        }
    }

    fn push(&mut self, note: TileNote) {
        self.notes[self.next] = Some(note);
        self.next = (self.next + 1) % TILE_NOTES;
        self.len = (self.len + 1).min(TILE_NOTES);
    }

    fn newest_last(&self) -> impl Iterator<Item = TileNote> + '_ {
        let first = (self.next + TILE_NOTES - self.len) % TILE_NOTES;
        (0..self.len).filter_map(move |i| self.notes[(first + i) % TILE_NOTES])
    }
}

struct Trail {
    tiles: Ring,
    signals: [Option<FenceNote>; QUEUES],
    waits: [Option<FenceNote>; QUEUES],
}

impl Trail {
    const fn new() -> Trail {
        Trail {
            tiles: Ring::new(),
            signals: [None; QUEUES],
            waits: [None; QUEUES],
        }
    }
}

static TRAIL: Mutex<Trail> = Mutex::new(Trail::new());

fn trail() -> MutexGuard<'static, Trail> {
    TRAIL.lock().unwrap_or_else(|e| e.into_inner())
}

static READS: [[AtomicU64; 3]; FENCES] = [const { [const { AtomicU64::new(0) }; 3] }; FENCES];

fn queue_of(host: &Host, queue: &ID3D12CommandQueue) -> Queue {
    let raw = queue.as_raw() as usize;
    if raw == host.queues[GRAPHICS].as_raw() as usize {
        Queue::Graphics
    } else if raw == host.queues[COMPUTE].as_raw() as usize {
        Queue::Compute
    } else if raw == host.copy_queue.as_raw() as usize {
        Queue::Copy
    } else if super::copy_queue::scatter_raw().is_some_and(|(q, _)| q == raw) {
        Queue::Scatter
    } else {
        Queue::Other
    }
}

fn fence_of(host: &Host, fence: &ID3D12Fence) -> Fence {
    let raw = fence.as_raw() as usize;
    if raw == host.fences[GRAPHICS].as_raw() as usize {
        Fence::Graphics
    } else if raw == host.fences[COMPUTE].as_raw() as usize {
        Fence::Compute
    } else if raw == host.copy_fence.as_raw() as usize {
        Fence::Copy
    } else if raw == host.tiles_fence.as_raw() as usize {
        Fence::Tiles
    } else if super::copy_queue::scatter_raw().is_some_and(|(_, f)| f == raw) {
        Fence::Scatter
    } else {
        Fence::Other
    }
}

pub(crate) fn tiles(queue: &ID3D12CommandQueue, unmap: bool, calls: u32, regions: u32, tiles: u32) {
    if !on() {
        return;
    }
    let Some(host) = super::made() else { return };
    let note = TileNote {
        at: super::now_us(),
        started: STARTED.load(Ordering::Relaxed),
        unmap,
        calls,
        regions,
        tiles,
        queue: queue_of(host, queue),
    };
    trail().tiles.push(note);
}

pub(super) fn signal(host: &Host, queue: &ID3D12CommandQueue, fence: &ID3D12Fence, value: u64) {
    if !on() {
        return;
    }
    let note = note(host, fence, value);
    trail().signals[queue_of(host, queue) as usize] = Some(note);
}

pub(super) fn wait(host: &Host, queue: &ID3D12CommandQueue, fence: &ID3D12Fence, value: u64) {
    if !on() {
        return;
    }
    let note = note(host, fence, value);
    trail().waits[queue_of(host, queue) as usize] = Some(note);
}

fn note(host: &Host, fence: &ID3D12Fence, value: u64) -> FenceNote {
    FenceNote {
        at: super::now_us(),
        started: STARTED.load(Ordering::Relaxed),
        fence: fence_of(host, fence),
        value,
    }
}

pub(super) fn seen(host: &Host, fence: &ID3D12Fence, done: u64) {
    if !on() || done == u64::MAX {
        return;
    }
    let read = &READS[fence_of(host, fence) as usize];
    read[0].store(done, Ordering::Relaxed);
    read[1].store(super::now_us().max(1), Ordering::Relaxed);
    read[2].store(STARTED.load(Ordering::Relaxed), Ordering::Relaxed);
}

pub(crate) fn report() -> Option<String> {
    if !on() {
        return None;
    }
    let reads = READS.each_ref().map(|r| {
        let at = r[1].load(Ordering::Relaxed);
        (at != 0).then(|| {
            (
                r[0].load(Ordering::Relaxed),
                at,
                r[2].load(Ordering::Relaxed),
            )
        })
    });
    let now_read = super::made().map(|host| {
        let copy = unsafe { host.copy_fence.GetCompletedValue() };
        (
            copy,
            super::copy_queue::scatter_progress().map(|(done, _)| done),
        )
    });
    Some(say(&trail(), &reads, now_read, super::now_us()))
}

fn ago(now: u64, at: u64) -> f64 {
    now.saturating_sub(at) as f64 / 1000.0
}

fn read_now(value: u64) -> String {
    if value == u64::MAX {
        "lost".to_owned()
    } else {
        value.to_string()
    }
}

fn say(
    trail: &Trail,
    reads: &[Option<(u64, u64, u64)>; FENCES],
    now_read: Option<(u64, Option<u64>)>,
    now: u64,
) -> String {
    let mut text = String::new();
    if trail.tiles.len == 0 {
        text.push_str("tile mapping updates: none since the start");
    } else {
        let _ = write!(
            text,
            "tile mapping updates, newest last ({} kept of the last {TILE_NOTES}):",
            trail.tiles.len
        );
        for (i, n) in trail.tiles.newest_last().enumerate() {
            let _ = write!(
                text,
                "{} {:.1} ms before, submissions started {}: {} on {}, {} call(s), {} region(s), \
                 {} tile(s)",
                if i == 0 { "" } else { ";" },
                ago(now, n.at),
                n.started,
                if n.unmap { "unmap" } else { "map" },
                n.queue.name(),
                n.calls,
                n.regions,
                n.tiles
            );
        }
    }
    text.push_str("; per queue, the last signal and the last wait given:");
    let mut any = false;
    for q in Queue::ALL {
        let (signal, wait) = (trail.signals[q as usize], trail.waits[q as usize]);
        if signal.is_none() && wait.is_none() {
            continue;
        }
        let _ = write!(text, "{} {}:", if any { ";" } else { "" }, q.name());
        any = true;
        for (what, n) in [("signal", signal), ("wait", wait)] {
            match n {
                Some(n) => {
                    let _ = write!(
                        text,
                        " {what} {} at {} ({:.1} ms before, submissions started {})",
                        n.fence.name(),
                        n.value,
                        ago(now, n.at),
                        n.started
                    );
                }
                None => {
                    let _ = write!(text, " {what} none");
                }
            }
        }
    }
    if !any {
        text.push_str(" none since the start");
    }
    text.push_str("; the fences last read before the loss:");
    let mut any = false;
    for f in Fence::ALL {
        if let Some((value, at, started)) = reads[f as usize] {
            let _ = write!(
                text,
                "{} {} at {value} ({:.1} ms before, submissions started {started})",
                if any { ";" } else { "" },
                f.name(),
                ago(now, at)
            );
            any = true;
        }
    }
    if !any {
        text.push_str(" none");
    }
    if let Some((copy, scatter)) = now_read {
        let _ = write!(
            text,
            "; read now: the copy queue's fence {}",
            read_now(copy)
        );
        match scatter {
            Some(s) => {
                let _ = write!(text, ", the scatter queue's fence {}", read_now(s));
            }
            None => text.push_str(", no scatter queue"),
        }
    }
    text
}
