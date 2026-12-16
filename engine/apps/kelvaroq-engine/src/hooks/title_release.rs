// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod snapshot;

use std::ffi::OsStr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use kelvaroq_game::free_list::{self, ReleaseSites};
use windows_sys::Win32::Foundation::{GetLastError, SetLastError};

use snapshot::{Block, Pool, Sample, State};

struct Sites {
    base: usize,
    layout: ReleaseSites,
}

static SITES: OnceLock<Sites> = OnceLock::new();
static READY: AtomicBool = AtomicBool::new(false);
static BUDGET: Budget = Budget::new();

struct Budget {
    calls: AtomicU64,
    anomalies: AtomicU64,
    incomplete: AtomicU64,
    residual: AtomicU64,
}

impl Budget {
    const fn new() -> Self {
        Self {
            calls: AtomicU64::new(0),
            anomalies: AtomicU64::new(0),
            incomplete: AtomicU64::new(0),
            residual: AtomicU64::new(0),
        }
    }

    fn select(&self, sample: Option<&Sample>) -> (u64, bool) {
        let seq = self.calls.fetch_add(1, Ordering::Relaxed) + 1;
        let selected = match sample.map(|s| s.state) {
            Some(State::Idle | State::Linked) => seq <= 4,
            Some(State::Limit) | None => self.incomplete.fetch_add(1, Ordering::Relaxed) < 4,
            Some(_) => self.anomalies.fetch_add(1, Ordering::Relaxed) < 16,
        };
        (seq, selected)
    }
}

fn preserving_error<T>(f: impl FnOnce() -> T) -> T {
    unsafe {
        let saved = GetLastError();
        let result = f();
        SetLastError(saved);
        result
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Phase {
    Begin,
    Returned(Option<Block>),
}

fn observe(
    budget: &Budget,
    sample: Option<&Sample>,
    original: impl FnOnce(),
    returned: impl FnOnce() -> Option<Block>,
    mut report: impl FnMut(u64, Phase),
) {
    let (seq, selected) = budget.select(sample);
    if selected {
        preserving_error(|| report(seq, Phase::Begin));
    }
    original();
    preserving_error(|| {
        let after = returned();
        if selected
            || (after.is_none_or(|b| !b.detached())
                && budget.residual.fetch_add(1, Ordering::Relaxed) < 4)
        {
            report(seq, Phase::Returned(after));
        }
    });
}

extern "system" fn release<const SLOT: usize>(node: u32, row: usize, offset: usize) {
    let sites = SITES.get().expect("sites published before the calls");
    let original: extern "system" fn(u32) =
        unsafe { std::mem::transmute(sites.base + sites.layout.release) };
    if !READY.load(Ordering::Acquire) {
        return original(node);
    }
    let node_id = node as u16;
    let pool = Pool::read(sites);
    let sample = preserving_error(|| pool.sample(row, offset, SLOT, node_id));
    observe(
        &BUDGET,
        sample.as_ref(),
        || original(node),
        || pool.block(node_id),
        |seq, phase| {
            tracing::info!(
                "title release {seq} {phase:x?}: slot={SLOT} node={node:#x} before={sample:?}"
            );
        },
    );
}

fn stub(hook: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0x89, 0xFA, 0x4D, 0x89, 0xF0, 0x48, 0xB8];
    code.extend_from_slice(&hook.to_le_bytes());
    code.extend_from_slice(&[0xFF, 0xE0]);
    code
}

fn original_call(site: usize, target: usize) -> [u8; 5] {
    let mut call = [0xE8; 5];
    call[1..].copy_from_slice(&((target - site - 5) as u32).to_le_bytes());
    call
}

fn wanted(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v == "1")
}

pub fn install(hash: &str, base: usize) {
    if !wanted(std::env::var_os("KELVAROQ_TITLE_RELEASE_ORDER").as_deref()) {
        return;
    }
    let Some(layout) = free_list::release_sites(hash) else {
        tracing::warn!("title release: unknown build");
        return;
    };
    let hooks = [release::<0> as *const (), release::<1> as *const ()];
    for site in layout.last_owner_calls {
        let bytes = unsafe { std::slice::from_raw_parts((base + site) as *const u8, 5) };
        if bytes != original_call(site, layout.release) {
            tracing::warn!("title release: unexpected call at {site:#x}");
            return;
        }
    }
    if SITES.set(Sites { base, layout }).is_err() {
        return;
    }
    for (site, hook) in layout.last_owner_calls.into_iter().zip(hooks) {
        let call = original_call(site, layout.release);
        if let Err(e) =
            unsafe { kelvaroq_loader::call_stub(base + site, &call, &stub(hook as usize)) }
        {
            tracing::warn!("title release: observation disabled at {site:#x}: {e}");
            return;
        }
    }
    READY.store(true, Ordering::Release);
    tracing::info!("title release: observing both final-owner calls");
}
