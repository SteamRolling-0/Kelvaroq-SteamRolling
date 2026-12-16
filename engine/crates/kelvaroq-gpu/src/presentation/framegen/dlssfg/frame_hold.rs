// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::any::Any;
use std::collections::VecDeque;
use std::fmt::Write;
use std::sync::{Arc, LazyLock, Mutex, Once, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Fence;
use windows::core::HRESULT;

use crate::overlay::bench::drain::{self, Work};
use super::card_pace::{Card, Pending};
use super::{GenerationNames, Generator, Presenting, Shown, held};

const GENERATED: u32 = 5;
const HISTORY_LEN: usize = 2 * (GENERATED as usize + 1);

fn enabled(value: Option<&str>) -> bool {
    value == Some("1")
}

fn selected(generator: Generator, each: u32, own_queue: bool) -> bool {
    own_queue && generator == Generator::Dlss && each == GENERATED
}

pub(super) fn wanted(generator: Generator, each: u32, own_queue: bool) -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| enabled(std::env::var("KELVAROQ_PRESENT_FRAME_HOLD").ok().as_deref()));
    selected(generator, each, own_queue) && *ON
}

pub(super) fn retire(
    names: GenerationNames,
    hold: bool,
    retire: impl FnOnce(Box<dyn Any + Send>),
) -> Option<Arc<GenerationNames>> {
    if !hold {
        retire(drain::boxed(Work::Generation, names));
        return None;
    }
    let names = Arc::new(names);
    retire(drain::boxed(Work::Generation, names.clone()));
    Some(names)
}

pub(super) struct Probe<'a> {
    names: &'a Arc<GenerationNames>,
    frame: u64,
    slot: usize,
    catch_up: bool,
    written: u64,
}

impl<'a> Probe<'a> {
    pub(super) fn new(pending: &'a Pending, catch_up: bool) -> Option<Self> {
        Some(Self {
            names: pending.hold.as_ref()?,
            frame: pending.frame,
            slot: match pending.shown {
                Shown::Generated(i) => i + 1,
                Shown::Kept => GENERATED as usize + 1,
            },
            catch_up,
            written: pending.written,
        })
    }

    pub(super) fn present(
        self,
        fence: &ID3D12Fence,
        card: &Card<'_>,
        present: impl FnOnce() -> HRESULT,
    ) -> HRESULT {
        let history = HISTORY.get_or_init(|| {
            tracing::info!("present hold: tracking paced DLSS 6x frames");
            History::default()
        });
        history.record(self, fence, card, present)
    }
}

struct Sample {
    frame: u64,
    slot: usize,
    catch_up: bool,
    owners: usize,
    waiting: usize,
    graphics: (u64, u64),
    display: (u64, u64),
    result: Option<i32>,
}

#[derive(Default)]
struct History(Mutex<VecDeque<Sample>>);

static HISTORY: OnceLock<History> = OnceLock::new();

impl History {
    fn record(
        &self,
        probe: Probe<'_>,
        fence: &ID3D12Fence,
        card: &Card<'_>,
        present: impl FnOnce() -> HRESULT,
    ) -> HRESULT {
        let sample = Sample {
            frame: probe.frame,
            slot: probe.slot,
            catch_up: probe.catch_up,
            owners: Arc::strong_count(probe.names),
            waiting: card
                .waiting
                .iter()
                .take_while(|p| p.frame == probe.frame)
                .count(),
            graphics: (unsafe { fence.GetCompletedValue() }, probe.written),
            display: (card.queue.completed(), card.shown_at),
            result: None,
        };
        {
            let mut calls = held(&self.0);
            if calls.len() == HISTORY_LEN {
                calls.pop_front();
            }
            calls.push_back(sample);
        }
        let result = present();
        if let Some(last) = held(&self.0).back_mut() {
            last.result = Some(result.0);
        }
        result
    }

    fn append(&self, details: &mut String) {
        let Ok(calls) = self.0.try_lock() else { return };
        for call in &*calls {
            let _ = write!(
                details,
                "\npresent hold: frame={} slot={} catch_up={} owners={} waiting={} graphics={}/{} display={}/{} result=",
                call.frame,
                call.slot,
                call.catch_up,
                call.owners,
                call.waiting,
                call.graphics.0,
                call.graphics.1,
                call.display.0,
                call.display.1,
            );
            match call.result {
                Some(result) => {
                    let _ = write!(details, "{result:#010x}");
                }
                None => details.push_str("pending"),
            }
        }
    }

    fn clear(&self) -> bool {
        let mut calls = held(&self.0);
        let any = !calls.is_empty();
        calls.clear();
        any
    }
}

pub(crate) fn append_present_history(details: &mut String) {
    if let Some(history) = HISTORY.get() {
        history.append(details);
    }
}

#[derive(Debug)]
pub(super) enum Drain {
    GenerationOff,
    Resize,
}

pub(super) fn drained(p: &Presenting, reason: Drain) {
    let Some(card) = &p.card else { return };
    if !HISTORY.get().is_some_and(History::clear) {
        return;
    }
    let graphics = unsafe { p.fence.GetCompletedValue() };
    let display_completed = card.queue.completed();
    let complete = reached(graphics, p.sent) && reached(display_completed, card.sent);
    static STOP: Once = Once::new();
    static RESIZE: Once = Once::new();
    static INCOMPLETE: Once = Once::new();
    let notice = match (complete, &reason) {
        (false, _) => &INCOMPLETE,
        (_, Drain::GenerationOff) => &STOP,
        (_, Drain::Resize) => &RESIZE,
    };
    notice.call_once(|| {
        tracing::info!(
            ?reason,
            complete,
            graphics,
            written = p.sent,
            display = display_completed,
            sent = card.sent,
            "present hold: queue progress after wait"
        );
    });
}

fn reached(completed: u64, sent: u64) -> bool {
    completed != u64::MAX && completed >= sent
}
