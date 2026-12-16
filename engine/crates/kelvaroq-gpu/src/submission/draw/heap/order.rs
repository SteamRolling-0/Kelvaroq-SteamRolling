// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::diag::refresh_asks::{Ask, Who};
use crate::host::HostList;

use super::Published;

const KEPT: usize = 8;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = wanted(std::env::var("KELVAROQ_HEAP_REFRESH_ORDER").ok().as_deref());
        tracing::info!(
            on,
            "heap pass refreshes: claimed ahead of the lists that skipped the pass when its own list comes later \
             (KELVAROQ_HEAP_REFRESH_ORDER=0: left to the pass's list)"
        );
        on
    })
}

fn wanted(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

struct Post<R> {
    stamp: u64,
    refreshes: Option<R>,
    sent: bool,
    claimed: bool,
}

struct Board<R> {
    posts: VecDeque<Post<R>>,
    dropped: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Marks {
    relied: u64,
    ran: u64,
    fresh: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct Met<R> {
    ahead: u64,
    claimed: Vec<R>,
    carrier: Option<usize>,
    covered: u64,
    left: u64,
}

impl<R: Clone> Board<R> {
    const fn new() -> Self {
        Board {
            posts: VecDeque::new(),
            dropped: 0,
        }
    }

    fn post(&mut self, stamp: u64, refreshes: Option<R>) {
        let post = Post {
            stamp,
            refreshes,
            sent: false,
            claimed: false,
        };
        match self.posts.iter().position(|p| p.stamp >= stamp) {
            Some(i) if self.posts[i].stamp == stamp => self.posts[i] = post,
            Some(i) => self.posts.insert(i, post),
            None => self.posts.push_back(post),
        }
        while self.posts.len() > KEPT {
            if let Some(old) = self.posts.pop_front() {
                self.dropped = self.dropped.max(old.stamp);
            }
        }
    }

    fn covering(&self, relied: u64) -> Option<usize> {
        if relied <= self.dropped {
            return None;
        }
        self.posts.iter().position(|p| p.stamp >= relied)
    }

    fn meet(&mut self, marks: &[Marks], claim: bool) -> Met<R> {
        let mut met = Met {
            ahead: 0,
            claimed: Vec::new(),
            carrier: None,
            covered: 0,
            left: 0,
        };
        let ran = marks.iter().map(|m| m.ran).max().unwrap_or(0);
        for stamp in marks.iter().map(|m| m.ran).filter(|&s| s != 0) {
            if let Some(post) = self.posts.iter_mut().find(|p| p.stamp == stamp) {
                post.sent = true;
                post.refreshes = None;
            }
        }
        let mut relied: Vec<u64> = marks.iter().map(|m| m.relied).filter(|&s| s != 0).collect();
        relied.sort_unstable();
        relied.dedup();
        let carries = carrier(marks);
        let mut seen: Option<usize> = None;
        for stamp in relied {
            if stamp <= self.dropped {
                continue;
            }
            let Some(i) = self.covering(stamp) else {
                met.ahead += 1;
                met.left += 1;
                continue;
            };
            if seen == Some(i) {
                continue;
            }
            seen = Some(i);
            let post = &mut self.posts[i];
            if post.sent || ran >= post.stamp {
                continue;
            }
            met.ahead += 1;
            if post.claimed {
                met.covered += 1;
                continue;
            }
            match (claim, carries, &post.refreshes) {
                (true, Some(at), Some(refreshes)) => {
                    met.claimed.push(refreshes.clone());
                    met.carrier = Some(at);
                    post.claimed = true;
                }
                _ => met.left += 1,
            }
        }
        met
    }
}

fn carrier(marks: &[Marks]) -> Option<usize> {
    marks.iter().position(|m| m.fresh)
}

static BOARD: Mutex<Board<Published<crate::memory::shadow::Shadow>>> = Mutex::new(Board::new());

fn board() -> MutexGuard<'static, Board<Published<crate::memory::shadow::Shadow>>> {
    BOARD.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn post(stamp: u64, spans: &Published<crate::memory::shadow::Shadow>) {
    let refreshes = on().then(|| spans.clone());
    board().post(stamp, refreshes);
}

static COUNTS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
const AHEAD: usize = 0;
const CLAIMED: usize = 1;
const RANGES: usize = 2;
const BYTES: usize = 3;
const WHOLE: usize = 4;
const COVERED: usize = 5;
const LEFT: usize = 6;
const MICROS: usize = 7;

pub(crate) fn ahead(runs: &[&HostList]) {
    if runs
        .iter()
        .all(|l| l.heap_pass_relied_stamp() == 0 && l.heap_pass_ran_stamp() == 0)
    {
        return;
    }
    let started = Instant::now();
    let marks: Vec<Marks> = runs
        .iter()
        .map(|l| Marks {
            relied: l.heap_pass_relied_stamp(),
            ran: l.heap_pass_ran_stamp(),
            fresh: l.fresh(),
        })
        .collect();
    let met = board().meet(&marks, on());
    let (mut ranges, mut bytes, mut whole) = (0u64, 0u64, 0u64);
    if let Some(list) = met.carrier.map(|at| runs[at]) {
        for refreshes in &met.claimed {
            for (shadow, from, to) in refreshes.iter() {
                let len = to - from;
                shadow.refresh(list, *from, len, Ask::sized(Who::HeapViews, len));
                ranges += 1;
                if !shadow.only_held() {
                    bytes += len;
                    if shadow.unwatched() {
                        whole += len;
                    }
                }
            }
        }
    }
    for (slot, n) in [
        (AHEAD, met.ahead),
        (CLAIMED, met.claimed.len() as u64),
        (RANGES, ranges),
        (BYTES, bytes),
        (WHOLE, whole),
        (COVERED, met.covered),
        (LEFT, met.left),
        (MICROS, started.elapsed().as_micros() as u64),
    ] {
        if n != 0 {
            COUNTS[slot].fetch_add(n, Ordering::Relaxed);
        }
    }
}

pub(super) fn line(frames: f64) {
    static WINDOW: Mutex<Option<(Instant, f64)>> = Mutex::new(None);
    let frames = {
        let mut window = WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        let (since, counted) = window.get_or_insert((Instant::now(), 0.0));
        *counted += frames;
        if since.elapsed() < Duration::from_secs(5) {
            return;
        }
        let counted = *counted;
        *window = Some((Instant::now(), 0.0));
        counted
    };
    let c = COUNTS.each_ref().map(|n| n.swap(0, Ordering::Relaxed));
    if c[AHEAD] == 0 {
        return;
    }
    let per = |n: u64| n as f64 / frames.max(1.0);
    if on() {
        tracing::info!(
            "heap pass refreshes per frame: {:.2} submissions sent lists ahead of the pass they skipped; {:.2} passes \
             claimed for them ({:.0} ranges, {:.2} MB, {:.2} MB of it copied whole), {:.2} covered by an earlier claim, \
             {:.2} left unclaimed; {:.0} us (KELVAROQ_HEAP_REFRESH_ORDER)",
            per(c[AHEAD]),
            per(c[CLAIMED]),
            per(c[RANGES]),
            per(c[BYTES]) / 1e6,
            per(c[WHOLE]) / 1e6,
            per(c[COVERED]),
            per(c[LEFT]),
            per(c[MICROS]),
        );
    } else {
        tracing::info!(
            "heap pass refreshes per frame: {:.2} submissions sent lists ahead of the pass they skipped, on copies the \
             pass had not refreshed yet (KELVAROQ_HEAP_REFRESH_ORDER=0)",
            per(c[AHEAD]),
        );
    }
}
