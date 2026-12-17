// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::{ID3D12Fence, ID3D12GraphicsCommandList};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use super::{
    DROPPED, GenerationNames, LATE, OwnList, PRESENTING, Pictures, Presenting, Shown, Turn, WAITING,
    frame_hold, held,
};
use crate::host::{Host, PresentQueue};

pub(super) struct Card<'queue> {
    pub(super) queue: &'queue PresentQueue,
    lists: Vec<OwnList>,
    pub(super) sent: u64,
    pub(super) shown_at: u64,
    retiring: Vec<(u64, u64, Box<dyn std::any::Any + Send>)>,
    pub(super) waiting: VecDeque<Pending>,
    pub(super) spare: Option<Arc<Pictures>>,
    pub(super) frame: u64,
    start: Option<Start>,
    // How long the first picture of a series took from its present to the card's finish, smoothed: the later
    // pictures are presented that much early, so they reach the screen a step after it.
    lag: Duration,
}

pub(super) struct Pending {
    pub(super) due: Due,
    pub(super) shown: Shown,
    pub(super) pictures: Arc<Pictures>,
    pub(super) hold: Option<Arc<GenerationNames>>,
    pub(super) written: u64,
    pub(super) frame: u64,
}

#[derive(Clone, Copy)]
pub(super) enum Due {
    First,
    Step { after: Duration, at: Instant },
}

#[derive(Clone, Copy)]
struct Start {
    frame: u64,
    value: u64,
    at: Option<Instant>,
    called: Instant,
}

const LEAD_MOST: Duration = Duration::from_millis(6);

fn lead_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("KELVAROQ_FG_PACE_LEAD").is_ok_and(|v| v.trim() == "0");
        tracing::info!(
            on,
            "frame generation pace: a series' later pictures are presented early by the time its first picture took \
             from its present to the card's finish ({} ms at most, half a step at most), so they reach the screen a \
             step after it (KELVAROQ_FG_PACE_LEAD=0: presented a step after the first picture's finish, as before)",
            LEAD_MOST.as_millis()
        );
        on
    })
}

impl<'queue> Card<'queue> {
    pub(super) fn new(queue: &'queue PresentQueue) -> Self {
        Card {
            queue,
            lists: Vec::new(),
            sent: 0,
            shown_at: 0,
            retiring: Vec::new(),
            waiting: VecDeque::new(),
            spare: None,
            frame: 0,
            start: None,
            lag: Duration::ZERO,
        }
    }

    fn note_lag(&mut self, took: Duration) {
        let took = took.min(LEAD_MOST);
        self.lag = if self.lag.is_zero() { took } else { (self.lag * 3 + took) / 4 };
    }

    fn lead(&self, began: Instant, after: Duration) -> Instant {
        let lead = if lead_on() { self.lag.min(after / 2) } else { Duration::ZERO };
        began + after - lead
    }

    pub(super) fn retire(&mut self, graphics: u64, thing: Box<dyn std::any::Any + Send>) {
        self.retiring.push((graphics, self.sent, thing));
    }

    pub(super) fn passed(&mut self, graphics: u64) {
        let here = self.queue.completed();
        self.retiring.retain(|(on_graphics, on_queue, _)| *on_graphics > graphics || *on_queue > here);
    }

    pub(super) fn queue_frame(
        &mut self,
        pictures: &Arc<Pictures>,
        written: u64,
        each: u32,
        step: Duration,
        now: Instant,
        hold: Option<Arc<GenerationNames>>,
    ) {
        let frame = self.frame;
        let pending = |due: Due, shown: Shown| Pending {
            due,
            shown,
            pictures: pictures.clone(),
            hold: hold.clone(),
            written,
            frame,
        };
        self.waiting.push_back(pending(Due::First, Shown::Generated(0)));
        for k in 1..each {
            self.waiting.push_back(pending(Due::Step { after: step * k, at: now + step * k }, Shown::Generated(k as usize)));
        }
        self.waiting.push_back(pending(Due::Step { after: step * each, at: now + step * each }, Shown::Kept));
    }

    pub(super) fn take_late(&mut self, before: u64) -> Option<Pending> {
        while self.waiting.front().is_some_and(|p| p.frame < before) {
            let next = self.waiting.pop_front()?;
            if next.shown == Shown::Kept {
                return Some(next);
            }
            DROPPED.fetch_add(1, Relaxed);
        }
        None
    }

    pub(super) fn forget(&mut self) {
        DROPPED.fetch_add(self.waiting.len() as u64, Relaxed);
        self.waiting.clear();
        self.start = None;
    }
}

impl OwnList {
    fn new(host: &Host) -> windows::core::Result<OwnList> {
        use windows::Win32::Graphics::Direct3D12::{D3D12_COMMAND_LIST_TYPE_DIRECT, ID3D12CommandAllocator};
        unsafe {
            let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
            let list: ID3D12GraphicsCommandList = host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
            list.Close()?;
            Ok(OwnList { allocator, list, sent: 0 })
        }
    }
}

impl Presenting {
    pub(super) fn run_on_own_queue(&mut self, host: &Host, written: u64, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> Option<Turn> {
        let card = self.card.as_mut()?;
        card.passed(unsafe { self.fence.GetCompletedValue() });
        let finished = card.queue.completed();
        let index = match card.lists.iter().position(|l| l.sent <= finished) {
            Some(i) => i,
            None => match OwnList::new(host) {
                Ok(list) => {
                    card.lists.push(list);
                    card.lists.len() - 1
                }
                Err(e) => {
                    tracing::warn!(error = %e, "frame generation: no host list");
                    return None;
                }
            },
        };
        let queue = card.queue;
        let own = &mut card.lists[index];
        let ran = unsafe {
            (|| -> windows::core::Result<(u64, Turn)> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                record(&own.list);
                own.list.Close()?;
                let turn = Turn::begin();
                let sent = queue.run_generated(&[(&self.fence, written)], &own.list, None)?;
                Ok((sent, turn))
            })()
        };
        match ran {
            Ok((value, turn)) => {
                own.sent = value;
                card.sent = value;
                Some(turn)
            }
            Err(e) => {
                tracing::warn!(error = %e, "frame generation: a list of ours did not run on the swap chain's own queue");
                None
            }
        }
    }

    pub(super) fn catch_up_card(&mut self, host: &Host, frame: u64) {
        while let Some(next) = self.card.as_mut().and_then(|card| card.take_late(frame)) {
            LATE.fetch_add(1, Relaxed);
            self.show_pending(host, next, true);
        }
    }

    fn show_pending(&mut self, host: &Host, pending: Pending, catch_up: bool) {
        let called = Instant::now();
        let probe = frame_hold::Probe::new(&pending, catch_up);
        let shown = self.show_from(
            host,
            &pending.pictures,
            pending.written,
            pending.shown,
            false,
            probe,
        );
        if shown
            && matches!(pending.due, Due::First)
            && let Some(card) = self.card.as_mut()
        {
            card.start = Some(Start { frame: pending.frame, value: card.shown_at, at: None, called });
        }
    }
}

const CARD_WAIT_MS: u32 = 50;

pub(super) fn pacer(host: &Host, queue: &PresentQueue) {
    enum Next {
        At(Instant),
        Written(ID3D12Fence, u64),
        Start(u64),
    }
    {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    }
    let event = unsafe { CreateEventW(None, false, false, None) }.ok();
    let mut presenting = held(&PRESENTING);
    loop {
        let now = Instant::now();
        let next = presenting.as_ref().and_then(|p| {
            let generated = unsafe { p.fence.GetCompletedValue() };
            let card = p.card.as_ref()?;
            let front = card.waiting.front()?;
            Some(match front.due {
                Due::First if generated >= front.written => Next::At(now),
                Due::First => Next::Written(p.fence.clone(), front.written),
                Due::Step { after, at } => match card.start {
                    Some(start) if start.frame == front.frame => match start.at {
                        Some(began) => Next::At(card.lead(began, after)),
                        None => Next::Start(start.value),
                    },
                    _ => Next::At(at),
                },
            })
        });
        presenting = match next {
            None => WAITING.wait(presenting).unwrap_or_else(|e| e.into_inner()),
            Some(Next::At(at)) if at > now => WAITING.wait_timeout(presenting, at - now).unwrap_or_else(|e| e.into_inner()).0,
            Some(Next::At(_)) => {
                if let Some(p) = presenting.as_mut()
                    && let Some(next) = p.card.as_mut().and_then(|card| card.waiting.pop_front())
                {
                    let _zone = kelvaroq_tracy::zone!("frame generation: show a waiting picture");
                    p.show_pending(host, next, false);
                }
                presenting
            }
            Some(Next::Written(fence, value)) => {
                drop(presenting);
                reached(&fence, value, event);
                held(&PRESENTING)
            }
            Some(Next::Start(value)) => {
                drop(presenting);
                let ran = reached(&queue.fence, value, event);
                let seen = Instant::now();
                let mut presenting = held(&PRESENTING);
                if ran && let Some(card) = presenting.as_mut().and_then(|p| p.card.as_mut()) {
                    let took = card
                        .start
                        .as_mut()
                        .filter(|start| start.value == value && start.at.is_none())
                        .map(|start| {
                            start.at = Some(seen);
                            seen.saturating_duration_since(start.called)
                        });
                    if let Some(took) = took {
                        card.note_lag(took);
                    }
                }
                presenting
            }
        };
    }
}

fn reached(fence: &ID3D12Fence, value: u64, event: Option<HANDLE>) -> bool {
    unsafe {
        if fence.GetCompletedValue() >= value {
            return true;
        }
        match event {
            Some(event) if fence.SetEventOnCompletion(value, event).is_ok() => {
                WaitForSingleObject(event, CARD_WAIT_MS);
            }
            _ => std::thread::sleep(Duration::from_micros(500)),
        }
        fence.GetCompletedValue() >= value
    }
}
