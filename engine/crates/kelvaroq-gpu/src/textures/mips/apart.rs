// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::mpsc::{SyncSender, TrySendError};

use super::Mips;
use crate::host::vendor_profile::{self, Lever};

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = on_of(
            std::env::var(Lever::EvacuationApart.switch()).ok().as_deref(),
            vendor_profile::vendor(),
        );
        tracing::info!(
            on,
            "mip evacuation: the sparse streamed heaps' pass runs {} (KELVAROQ_EVACUATION_APART=0: in the \
             submission where it falls due, as before)",
            if on {
                "on a thread of its own, woken by the submission where it falls due"
            } else {
                "in the submission where it falls due"
            }
        );
        on
    })
}

fn on_of(value: Option<&str>, vendor: u32) -> bool {
    vendor_profile::state(Lever::EvacuationApart, value, vendor) == Some(true)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Inline,
    Woken,
    TrimIfFree,
    Trim,
}

struct Apart {
    asked: AtomicBool,
}

impl Apart {
    const fn new() -> Self {
        Apart { asked: AtomicBool::new(false) }
    }

    fn route(&self, on: bool, due: impl FnOnce() -> bool, wake: impl FnOnce() -> bool) -> Route {
        if !on {
            return Route::Inline;
        }
        if self.asked.load(Acquire) {
            return Route::TrimIfFree;
        }
        if !due() {
            return Route::Trim;
        }
        self.asked.store(true, Release);
        if wake() {
            Route::Woken
        } else {
            self.asked.store(false, Release);
            Route::Inline
        }
    }

    fn done(&self) {
        self.asked.store(false, Release);
    }
}

static APART: Apart = Apart::new();

static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

struct Over(&'static Apart);

impl Drop for Over {
    fn drop(&mut self) {
        self.0.done();
    }
}

fn queue() -> Option<&'static SyncSender<()>> {
    static QUEUE: OnceLock<Option<SyncSender<()>>> = OnceLock::new();
    QUEUE
        .get_or_init(|| {
            let (wake, woken) = std::sync::mpsc::sync_channel::<()>(1);
            let started = std::thread::Builder::new()
                .name("kelvaroq-mip-evacuation".to_owned())
                .spawn(move || {
                    for () in woken {
                        let _over = Over(&APART);
                        super::with_mips(super::look);
                        COUNTS[1].fetch_add(1, Relaxed);
                    }
                });
            match started {
                Ok(_) => Some(wake),
                Err(error) => {
                    tracing::warn!(
                        %error,
                        "mip evacuation: no thread of its own; the pass stays in the submission \
                         (KELVAROQ_EVACUATION_APART)"
                    );
                    None
                }
            }
        })
        .as_ref()
}

fn wake() -> bool {
    let Some(queue) = queue() else {
        return false;
    };
    match queue.try_send(()) {
        Ok(()) | Err(TrySendError::Full(())) => {
            COUNTS[0].fetch_add(1, Relaxed);
            true
        }
        Err(TrySendError::Disconnected(())) => false,
    }
}

fn trim(m: &mut Mips) {
    m.store.trim();
}

fn look_has_nothing() -> bool {
    super::look_once()
        && super::look_skips(
            super::STORE_SEEN.load(Acquire),
            crate::submission::frame::current(),
            crate::textures::heap::draining(),
        )
}

pub(super) fn submission() -> bool {
    match APART.route(on(), super::evacuate_due, wake) {
        Route::Inline => false,
        Route::Woken => {
            super::made_ahead();
            true
        }
        Route::TrimIfFree => {
            if look_has_nothing() {
                super::made_ahead();
            } else if super::try_with_mips(trim).is_none() {
                COUNTS[2].fetch_add(1, Relaxed);
                super::made_ahead();
            }
            true
        }
        Route::Trim => {
            if look_has_nothing() {
                super::made_ahead();
            } else {
                super::look_now(crate::host::texture_send_lean(), trim);
            }
            true
        }
    }
}

pub(super) fn line() {
    if !on() {
        return;
    }
    let [asked, ran, skipped] = COUNTS.each_ref().map(|c| c.load(Relaxed));
    tracing::info!(
        asked,
        ran,
        skipped,
        "mip evacuation apart (KELVAROQ_EVACUATION_APART): since the start, passes handed to its thread, run \
         there, and submissions whose trim was left to a pass holding the lock"
    );
}
