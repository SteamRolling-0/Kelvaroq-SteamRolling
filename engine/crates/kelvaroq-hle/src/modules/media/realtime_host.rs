// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::{Cell, RefCell};
use std::mem::ManuallyDrop;
use std::sync::OnceLock;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU64};

use super::priority::{self, Admission, Role};
use super::realtime::{self, JoinFn, Joined, LeaveFn, Membership};

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = realtime::switch_on(std::env::var_os("KELVAROQ_AUDIO_REALTIME"));
        tracing::info!(
            on,
            "audio: the XMA decoder and the title's output thread in MMCSS's Pro Audio task, the decoder time critical \
             (KELVAROQ_AUDIO_REALTIME)"
        );
        on
    })
}

static JOINED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static MISSING: AtomicBool = AtomicBool::new(false);

fn avrt() -> Option<(JoinFn, LeaveFn)> {
    static AVRT: OnceLock<Option<(usize, usize)>> = OnceLock::new();
    let (join, leave) = (*AVRT.get_or_init(|| {
        let found = crate::host::function("avrt.dll", "AvSetMmThreadCharacteristicsW").zip(
            crate::host::function("avrt.dll", "AvRevertMmThreadCharacteristics"),
        );
        if found.is_none() {
            MISSING.store(true, Relaxed);
            tracing::warn!(
                "audio: no MMCSS functions in avrt.dll; the audio threads keep their priority"
            );
        }
        found
    }))?;
    Some(unsafe {
        (
            std::mem::transmute::<usize, JoinFn>(join),
            std::mem::transmute::<usize, LeaveFn>(leave),
        )
    })
}

static RANK_REFUSED: AtomicU64 = AtomicU64::new(0);
const RETRY_NS: u64 = 1_000_000_000;

fn set_rank(member: &Membership, role: Role) -> bool {
    static SET: OnceLock<Option<realtime::RankFn>> = OnceLock::new();
    let set = SET.get_or_init(|| {
        crate::host::function("avrt.dll", "AvSetMmThreadPriority")
            .map(|address| unsafe { std::mem::transmute::<usize, realtime::RankFn>(address) })
    });
    set.is_some_and(|f| member.set_rank(f, role.rank()))
}

pub(super) struct Task {
    who: &'static str,
    role: Role,
    protected: bool,
    member: Option<Membership>,
    retry_at: u64,
}

impl Task {
    fn new(who: &'static str, role: Role, protected: bool) -> Self {
        let mut task = Self {
            who,
            role,
            protected,
            member: None,
            retry_at: 0,
        };
        task.retry();
        task
    }

    pub(super) fn retry(&mut self) {
        if self.retry_at == u64::MAX {
            return;
        }
        if !on() {
            self.retry_at = u64::MAX;
            return;
        }
        self.try_at(
            realtime::now_ns(),
            || realtime::join(avrt(), realtime::TASK),
            set_rank,
        );
    }

    fn try_at(
        &mut self,
        now: u64,
        join: impl FnOnce() -> Joined,
        rank: impl FnOnce(&Membership, Role) -> bool,
    ) {
        if now < self.retry_at {
            return;
        }
        self.retry_at = u64::MAX;
        let who = self.who;
        match join() {
            Joined::Member(member) => {
                if self.protected
                    && !rank(&member, self.role)
                    && RANK_REFUSED.fetch_add(1, Relaxed) == 0
                {
                    tracing::warn!(thread = who, "audio: MMCSS kept the default task priority");
                }
                if JOINED.fetch_add(1, Relaxed) < 8 {
                    tracing::info!(
                        thread = who,
                        task = realtime::TASK,
                        "audio: a thread joins its MMCSS task"
                    );
                }
                if self.role == Role::Mixer {
                    MIXER_JOINED.fetch_add(1, Relaxed);
                }
                self.member = Some(member);
            }
            Joined::Missing => {}
            Joined::Refused(error) => {
                if REFUSED.fetch_add(1, Relaxed) == 0 {
                    tracing::warn!(
                        thread = who,
                        ?error,
                        "audio: MMCSS refused a thread; it keeps its priority"
                    );
                }
                if self.protected {
                    self.retry_at = now.saturating_add(RETRY_NS);
                }
            }
        }
    }

    fn keep(self) -> Option<Self> {
        (self.protected || self.member.is_some()).then_some(self)
    }
}

pub(super) fn decoder(who: &'static str, requested: i32) -> Task {
    let protected = requested == realtime::TIME_CRITICAL
        && priority::admission(Role::Decoder) == Admission::Protected;
    if !protected && requested != 0 {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
        unsafe { SetThreadPriority(GetCurrentThread(), requested) };
    }
    Task::new(who, Role::Decoder, protected)
}

thread_local! {
    static OUTPUT: RefCell<ManuallyDrop<Option<Task>>> = const { RefCell::new(ManuallyDrop::new(None)) };
    static OUTPUT_ASKED: Cell<bool> = const { Cell::new(false) };
    static OUTPUT_CHECK: Cell<u64> = const { Cell::new(u64::MAX) };
    static OUTPUT_ALLOWED: Cell<Option<bool>> = const { Cell::new(None) };
}

static OUTPUT_THREADS: AtomicU64 = AtomicU64::new(0);
pub(super) const MOST_OUTPUT_THREADS: u64 = 4;

fn legacy_output_allowed() -> bool {
    OUTPUT_ALLOWED.get().unwrap_or_else(|| {
        let allowed = OUTPUT_THREADS.fetch_add(1, Relaxed) < MOST_OUTPUT_THREADS;
        if !allowed {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    most = MOST_OUTPUT_THREADS,
                    "audio output: too many filling threads"
                );
            }
        }
        OUTPUT_ALLOWED.set(Some(allowed));
        allowed
    })
}

pub fn join_output_thread() {
    if OUTPUT_ASKED.replace(true)
        && (OUTPUT_CHECK.get() == u64::MAX || realtime::now_ns() < OUTPUT_CHECK.get())
    {
        return;
    }
    OUTPUT_CHECK.set(u64::MAX);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
        let priority = unsafe { GetThreadPriority(GetCurrentThread()) };
        tracing::info!(
            priority,
            "audio output: the title fills its stream from a thread of this priority"
        );
    }
    if !on() || MIXER.with_borrow(|held| held.is_some()) {
        return;
    }
    if let Some(mut task) = OUTPUT.with_borrow_mut(|held| held.take()) {
        task.retry();
        OUTPUT_CHECK.set(task.retry_at);
        OUTPUT.with_borrow_mut(|held| **held = Some(task));
        return;
    }
    let protected = match priority::admission(Role::Output) {
        Admission::Protected => true,
        Admission::Ineligible => {
            OUTPUT_CHECK.set(realtime::now_ns().saturating_add(RETRY_NS));
            return;
        }
        Admission::Legacy if legacy_output_allowed() => false,
        _ => return,
    };
    let task = Task::new("the title's output thread", Role::Output, protected);
    OUTPUT_CHECK.set(task.retry_at);
    OUTPUT.with_borrow_mut(|held| **held = task.keep());
}

pub fn leave_output_thread() {
    if !OUTPUT_ASKED.replace(false) {
        return;
    }
    if let Some(task) = OUTPUT.with_borrow_mut(|held| held.take()) {
        let protected = task.protected;
        drop(task);
        if protected {
            priority::leave_output();
            MIXER_CHECK.set(0);
        }
    }
}

fn mixer_switch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = realtime::switch_on(std::env::var_os("KELVAROQ_AUDIO_MIXER_MMCSS"));
        tracing::info!(
            on,
            "audio: the title's mixer in MMCSS's Pro Audio task (KELVAROQ_AUDIO_MIXER_MMCSS)"
        );
        on
    })
}

thread_local! {
    static MIXER: RefCell<ManuallyDrop<Option<Task>>> = const { RefCell::new(ManuallyDrop::new(None)) };
    static MIXER_CHECK: Cell<u64> = const { Cell::new(0) };
    static MIXER_CLOCK: Cell<realtime::TickClock> = const { Cell::new(realtime::TickClock::new()) };
}

static MIXER_JOINED: AtomicU64 = AtomicU64::new(0);
static MIXER_PLACES: AtomicU64 = AtomicU64::new(0);
static MIXER_TICKS: realtime::MixerTicks = realtime::MixerTicks::new();
static LAST_CONSUME: AtomicU64 = AtomicU64::new(0);

pub fn mixer_consume() -> u64 {
    let now = realtime::now_ns();
    LAST_CONSUME.store(now, Relaxed);
    let mut clock = MIXER_CLOCK.get();
    if let Some(gap) = clock.consume(now) {
        MIXER_TICKS.tick(gap);
        serve_mixer(now);
    }
    MIXER_CLOCK.set(clock);
    now
}

pub fn last_mixer_consume() -> u64 {
    LAST_CONSUME.load(Relaxed)
}

fn legacy_mixer_allowed() -> bool {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
    let priority = unsafe { GetThreadPriority(GetCurrentThread()) };
    realtime::mixer_may_join(true, true, priority, false)
        && realtime::claim(&MIXER_PLACES, realtime::MOST_MIXER_THREADS)
}

fn serve_mixer(now: u64) {
    if now < MIXER_CHECK.get() {
        return;
    }
    MIXER_CHECK.set(u64::MAX);
    if !on() || !mixer_switch() || OUTPUT.with_borrow(|held| held.is_some()) {
        return;
    }
    if let Some(mut task) = MIXER.with_borrow_mut(|held| held.take()) {
        task.retry();
        MIXER_CHECK.set(task.retry_at);
        MIXER.with_borrow_mut(|held| **held = Some(task));
        return;
    }
    let protected = match priority::admission(Role::Mixer) {
        Admission::Protected => true,
        Admission::Ineligible => {
            MIXER_CHECK.set(now.saturating_add(RETRY_NS));
            return;
        }
        Admission::Legacy if legacy_mixer_allowed() => false,
        Admission::Legacy => return,
    };
    let task = Task::new("the title's mixer", Role::Mixer, protected);
    MIXER_CHECK.set(task.retry_at);
    MIXER.with_borrow_mut(|held| **held = task.keep());
}

pub fn take_mixer() -> String {
    realtime::mixer_words(&MIXER_TICKS.take(), MIXER_JOINED.load(Relaxed))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    OpusDecode,
    DspBlock,
    XmaConsume,
}

impl Caller {
    fn words(self) -> &'static str {
        match self {
            Caller::OpusDecode => "decodes its Opus packets (inside XApuEnqueueCommand)",
            Caller::DspBlock => "computes its DSP blocks (inside XDspSubmitCommand)",
            Caller::XmaConsume => "consumes its XMA rings (its mixer)",
        }
    }
}

thread_local! {
    static NOTED: Cell<u8> = const { Cell::new(0) };
}

const NOTES_MOST: u64 = 12;
static NOTES: AtomicU64 = AtomicU64::new(0);

pub fn note_caller(kind: Caller) {
    if kind != Caller::XmaConsume && MIXER_CHECK.get() != u64::MAX && priority::enabled() {
        serve_mixer(realtime::now_ns());
    }
    let bit = 1u8 << kind as u8;
    if NOTED.get() & bit != 0 {
        return;
    }
    NOTED.set(NOTED.get() | bit);
    if NOTES.fetch_add(1, Relaxed) >= NOTES_MOST {
        return;
    }
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetCurrentThreadId, GetThreadPriority,
    };
    let (priority, id) = unsafe { (GetThreadPriority(GetCurrentThread()), GetCurrentThreadId()) };
    let output = OUTPUT_ASKED.get();
    let mmcss = OUTPUT.with_borrow(|held| held.as_ref().is_some_and(|t| t.member.is_some()))
        || MIXER.with_borrow(|held| held.as_ref().is_some_and(|t| t.member.is_some()));
    tracing::info!(
        thread = id,
        priority,
        output_thread = output,
        mmcss,
        "audio: the title {} from a thread of priority {priority}{}",
        kind.words(),
        if output {
            ", the one that fills the output stream"
        } else {
            ", not the one that fills the output stream"
        }
    );
}

pub fn status() -> String {
    let mut state = realtime::realtime_words(
        on(),
        JOINED.load(Relaxed),
        REFUSED.load(Relaxed),
        MISSING.load(Relaxed),
    );
    if priority::enabled() {
        use std::fmt::Write;
        let _ = write!(
            state,
            ", priority changes deferred {}, rank refused {}",
            priority::DEFERRED.load(Relaxed),
            RANK_REFUSED.load(Relaxed)
        );
    }
    state
}
