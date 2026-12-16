// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod native;
mod plan;

use std::cell::RefCell;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use windows::Win32::Graphics::Direct3D12::*;

pub(super) use plan::Region;

const ASYNC_COMMANDS: D3D12_FEATURE = D3D12_FEATURE(63);
const NOT_SUPPORTED: i32 = 0;
const FALLBACK: i32 = 1;
const NATIVE: i32 = 2;
const DEFAULT_LIMIT: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Legacy,
    Diagnostic,
    Native,
}

#[derive(Clone, Copy)]
pub(in crate::host) struct Policy {
    implementation: Option<i32>,
    mode: Mode,
    limit: usize,
}

impl Policy {
    pub(in crate::host) fn query(device: &ID3D12Device) -> Self {
        let mut implementation = 0i32;
        let result = unsafe {
            device.CheckFeatureSupport(
                ASYNC_COMMANDS,
                (&raw mut implementation).cast(),
                size_of_val(&implementation) as u32,
            )
        };
        Self::choose(
            result.ok().map(|()| implementation),
            std::env::var("KELVAROQ_BATCH_COPIES").ok().as_deref(),
            std::env::var("KELVAROQ_BATCH_COPY_LIMIT").ok().as_deref(),
        )
    }

    fn choose(implementation: Option<i32>, request: Option<&str>, bound: Option<&str>) -> Self {
        let mode = match (request, implementation) {
            (Some("1"), Some(NATIVE)) => Mode::Native,
            (Some("diag"), _) => Mode::Diagnostic,
            _ => Mode::Legacy,
        };
        let limit = bound
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|&n| n > 0)
            .map_or(DEFAULT_LIMIT, |n| n as usize);
        Self {
            implementation,
            mode,
            limit,
        }
    }

    pub(in crate::host) fn count_prologue(self, copies: usize) {
        if self.mode == Mode::Diagnostic {
            PROLOGUE.fetch_add(copies as u64, Ordering::Relaxed);
        }
    }
}

impl fmt::Display for Policy {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let support = match self.implementation {
            Some(NOT_SUPPORTED) => "NOT_SUPPORTED",
            Some(FALLBACK) => "FALLBACK",
            Some(NATIVE) => "NATIVE",
            Some(_) => "UNKNOWN",
            None => "UNANSWERED",
        };
        let path = match self.mode {
            Mode::Legacy => "legacy",
            Mode::Diagnostic => "diag (legacy)",
            Mode::Native => "CopyBufferRegions",
        };
        write!(
            out,
            "async commands {support} -> {path} (limit {})",
            self.limit
        )
    }
}

pub(super) struct List {
    pub(super) raw: ID3D12GraphicsCommandList,
    policy: Policy,
    native: Option<native::Native>,
}

#[derive(Default)]
struct Scratch {
    planner: plan::Planner,
    args: native::Arguments,
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::default();
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Counts {
    regions: u64,
    batches: u64,
    barriers: u64,
}

impl Counts {
    pub(super) fn for_regions(n: usize) -> Self {
        Self {
            regions: n as u64,
            ..Self::default()
        }
    }
}

impl List {
    pub(super) fn new(raw: ID3D12GraphicsCommandList, mut policy: Policy) -> Self {
        let mut native = None;
        if policy.mode == Mode::Native {
            native = native::Native::query(&raw);
            if native.is_none() {
                policy.mode = Mode::Legacy;
                static WARNED: std::sync::Once = std::sync::Once::new();
                WARNED.call_once(|| {
                    tracing::warn!(target: "kelvaroq_gpu::host",
                        "copy list without ID3D12GraphicsCommandList12, using legacy copies");
                });
            }
        }
        Self {
            raw,
            policy,
            native,
        }
    }

    pub(super) fn legacy(&self) -> bool {
        self.policy.mode == Mode::Legacy
    }

    /// # Safety
    /// The list is open. The regions are valid, nonempty ranges in the indexed buffers.
    /// Distinct indices name non-aliasing buffers, kept alive through execution.
    pub(super) unsafe fn record(&self, buffers: &[ID3D12Resource], regions: &[Region]) -> Counts {
        let mut counts = Counts::for_regions(regions.len());
        if !self.legacy() {
            SCRATCH.with_borrow_mut(|Scratch { planner, args }| {
                planner.visit(
                    regions,
                    buffers.len(),
                    self.policy.limit,
                    |batch, barrier| {
                        counts.batches += 1;
                        counts.barriers += u64::from(barrier);
                        if let Some(native) = &self.native {
                            unsafe { native.record(args, buffers, batch, barrier) };
                        }
                    },
                );
            });
        }
        if self.native.is_none() {
            for r in regions {
                unsafe {
                    self.raw.CopyBufferRegion(
                        &buffers[r.to as usize],
                        r.at,
                        &buffers[r.from as usize],
                        r.offset,
                        r.len,
                    );
                }
            }
        }
        counts
    }

    pub(super) fn recorded(&self, counts: Counts, elapsed: Duration) {
        RECORD_NS.fetch_add(elapsed.as_nanos() as u64, Ordering::Relaxed);
        if self.native.is_none() {
            LEGACY.fetch_add(counts.regions, Ordering::Relaxed);
        }
        let counters = match self.policy.mode {
            Mode::Native => &ACTUAL,
            Mode::Diagnostic => &POTENTIAL,
            Mode::Legacy => return,
        };
        for (sum, n) in counters
            .iter()
            .zip([counts.regions, counts.batches, counts.barriers])
        {
            sum.fetch_add(n, Ordering::Relaxed);
        }
    }
}

static RECORD_NS: AtomicU64 = AtomicU64::new(0);
static SUBMIT_NS: AtomicU64 = AtomicU64::new(0);
static LEGACY: AtomicU64 = AtomicU64::new(0);
static ACTUAL: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static POTENTIAL: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static PROLOGUE: AtomicU64 = AtomicU64::new(0);

pub(in crate::host) fn submitted(elapsed: Duration) {
    SUBMIT_NS.fetch_add(elapsed.as_nanos() as u64, Ordering::Relaxed);
}

pub(super) fn line(frames: f64, title_ms: f64) {
    let ms = |sum: &AtomicU64| sum.swap(0, Ordering::Relaxed) as f64 / 1e6 / frames;
    let per = |n: u64| n as f64 / frames;
    let take = |sum: &AtomicU64| sum.swap(0, Ordering::Relaxed);
    let [regions, batches, barriers] = ACTUAL.each_ref().map(take);
    let [possible, groups, waits] = POTENTIAL.each_ref().map(take);
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "copy batches per frame over {frames:.0} frames: record_ms={:.4} copy_submit_ms={:.4} \
         title_submit_ms={title_ms:.4} legacy={:.2} replaced={:.2} calls_saved={:.2} batches={:.2} \
         regions_per_batch={:.2} barriers={:.2} diag_regions={:.2} diag_saved={:.2} \
         diag_batches={:.2} diag_regions_per_batch={:.2} diag_barriers={:.2} diag_prologue={:.2}",
        ms(&RECORD_NS), ms(&SUBMIT_NS), per(take(&LEGACY)), per(regions), per(regions.saturating_sub(batches)),
        per(batches), regions as f64 / batches.max(1) as f64, per(barriers),
        per(possible), per(possible.saturating_sub(groups)), per(groups),
        possible as f64 / groups.max(1) as f64, per(waits), per(take(&PROLOGUE)),
    );
}
