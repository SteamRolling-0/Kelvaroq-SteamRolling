// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

static RECORD_ONLY: AtomicBool = AtomicBool::new(false);

pub fn record_only(on: bool) {
    RECORD_ONLY.store(on, Ordering::Relaxed);
    if on {
        tracing::info!(
            "pipelines: the prepare pass records the title's pipelines; none is made but compute pipelines, at \
             their first dispatch, and draws without their pipeline are dropped"
        );
    } else {
        tracing::info!("pipelines: the prepare pass makes the title's pipelines as a normal start does");
    }
}

pub(crate) fn recording_only() -> bool {
    RECORD_ONLY.load(Ordering::Relaxed)
}

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

static CREATED: AtomicU64 = AtomicU64::new(0);
static LAST_NEW_MS: AtomicU64 = AtomicU64::new(u64::MAX);

static WATCHED: OnceLock<HashSet<String>> = OnceLock::new();
static SEEN: AtomicU64 = AtomicU64::new(0);

pub(super) fn created(key: &str) {
    CREATED.fetch_add(1, Ordering::Relaxed);
    let ms = u64::try_from(epoch().elapsed().as_millis()).unwrap_or(u64::MAX - 1);
    LAST_NEW_MS.store(ms, Ordering::Relaxed);
    if WATCHED.get().is_some_and(|keys| keys.contains(key)) {
        SEEN.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn watch(manifest: &super::manifest::Manifest) -> Option<usize> {
    let keys: HashSet<String> = manifest.listed().iter().map(super::created::Listed::key).collect();
    let n = keys.len();
    super::created::noted_keys(|noted| {
        let seen = noted.iter().filter(|key| keys.contains(key.as_str())).count();
        WATCHED.set(keys).ok()?;
        SEEN.store(seen as u64, Ordering::Relaxed);
        Some(n)
    })
}

#[derive(Clone, Copy, Debug)]
pub struct Signals {
    pub created: u64,
    pub since_creation: Option<Duration>,
    pub seen: u64,
    pub frames: u64,
    pub holding_input: bool,
}

pub fn signals() -> Signals {
    let last = LAST_NEW_MS.load(Ordering::Relaxed);
    let now = epoch().elapsed();
    Signals {
        created: CREATED.load(Ordering::Relaxed),
        since_creation: (last != u64::MAX).then(|| now.saturating_sub(Duration::from_millis(last))),
        seen: SEEN.load(Ordering::Relaxed),
        frames: crate::submission::frame::current(),
        holding_input: super::holding_input(),
    }
}

static DRAWS_BEFORE: AtomicU64 = AtomicU64::new(0);
static MOST_DRAWS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn presented(draws_so_far: u64) {
    let frame = draws_so_far.saturating_sub(DRAWS_BEFORE.swap(draws_so_far, Ordering::Relaxed));
    MOST_DRAWS.fetch_max(frame, Ordering::Relaxed);
}

pub fn take_most_draws() -> u64 {
    MOST_DRAWS.swap(0, Ordering::Relaxed)
}

pub fn save() -> std::io::Result<(usize, usize)> {
    super::blobs::end();
    match super::created::save() {
        Some(saved) => saved,
        None => {
            let dir = super::blobs::dir().ok_or_else(|| std::io::Error::other("no pipeline cache folder"))?;
            Ok((0, super::created::recorded_pipeline_count(dir)?))
        }
    }
}
