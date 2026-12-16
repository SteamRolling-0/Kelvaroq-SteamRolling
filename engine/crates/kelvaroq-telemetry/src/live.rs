// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod naming;

use core::fmt;
use std::sync::atomic::AtomicU16;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use tracy_client::{Client, GpuContext, GpuContextType, Span};

use crate::switch::Switch;

pub(crate) use naming::{name_guest_thread, name_thread};

pub(crate) const ON: bool = true;

pub type Location = tracy_client::SpanLocation;

static FINE: Switch = Switch::new("KELVAROQ_TRACY_FINE", |value| value == "1");

const WAIT_STEP: Duration = Duration::from_millis(10);

#[inline(always)]
pub(crate) fn connected() -> bool {
    Client::is_connected()
}

#[inline(always)]
pub(crate) fn fine() -> bool {
    FINE.is_on()
}

#[inline(always)]
pub(crate) fn frame_mark() {
    if connected() {
        Client::start().frame_mark();
    }
}

pub(crate) fn wait_for_profiler() {
    let Some(seconds) = asked_wait() else { return };
    eprintln!(
        "kelvaroq-telemetry: waiting up to {seconds} s for a Tracy profiler on 127.0.0.1 \
         (KELVAROQ_TRACY_WAIT)"
    );
    let began = Instant::now();
    let limit = Duration::try_from_secs_f64(seconds.max(0.0)).ok();
    let end = limit.and_then(|limit| began.checked_add(limit));
    let mut joined = connected();
    while !joined && end.is_none_or(|end| Instant::now() < end) {
        std::thread::sleep(WAIT_STEP);
        joined = connected();
    }
    let waited = began.elapsed().as_secs_f64();
    if joined {
        eprintln!("kelvaroq-telemetry: a Tracy profiler connected after {waited:.1} s");
    } else {
        eprintln!("kelvaroq-telemetry: no Tracy profiler after {waited:.1} s; going on without");
    }
}

fn asked_wait() -> Option<f64> {
    std::env::var("KELVAROQ_TRACY_WAIT").ok()?.parse().ok()
}

pub(crate) struct ZoneInner {
    span: Option<Span>,
}

impl ZoneInner {
    #[inline(always)]
    pub(crate) fn idle() -> ZoneInner {
        ZoneInner { span: None }
    }

    #[inline(always)]
    pub(crate) fn at(site: &'static Location) -> ZoneInner {
        let span = connected().then(|| Client::start().span(site, 0));
        ZoneInner { span }
    }

    #[inline(always)]
    pub(crate) fn named(label: &str) -> ZoneInner {
        let span = connected().then(|| Client::start().span_alloc(Some(label), "", "", 0, 0));
        ZoneInner { span }
    }

    #[inline(always)]
    pub(crate) fn records(&self) -> bool {
        self.span.is_some()
    }

    #[inline(always)]
    pub(crate) fn attach_words(&self, words: fmt::Arguments<'_>) {
        self.with_span(|span| send_words(span, words));
    }

    #[inline(always)]
    pub(crate) fn attach_number(&self, number: u64) {
        self.with_span(|span| span.emit_value(number));
    }

    #[inline(always)]
    fn with_span(&self, act: impl FnOnce(&Span)) {
        if let Some(span) = &self.span {
            act(span);
        }
    }
}

#[inline(never)]
fn send_words(span: &Span, words: fmt::Arguments<'_>) {
    crate::text::with_text(words, |text| span.emit_text(text));
}

pub(crate) struct RowInner {
    context: GpuContext,
    next_query: AtomicU16,
}

impl RowInner {
    pub(crate) fn open(label: &str, ticks: i64, ns_per_tick: f32) -> Option<RowInner> {
        let kind = GpuContextType::Direct3D12;
        let made = Client::start().new_gpu_context(Some(label), kind, ticks, ns_per_tick);
        made.ok().map(|context| RowInner { context, next_query: AtomicU16::new(0) })
    }

    #[inline(always)]
    pub(crate) fn resync(&self, ticks: i64) {
        self.context.sync_gpu_time(ticks);
    }

    #[inline(always)]
    pub(crate) fn open_zone(&self, label: &str, ticks: i64) {
        self.stamped(ticks, |context, query| context.begin_span_alloc(label, "", "", 0, query));
    }

    #[inline(always)]
    pub(crate) fn close_zone(&self, ticks: i64) {
        self.stamped(ticks, |context, query| context.end_span(query));
    }

    #[inline(always)]
    fn stamped(&self, ticks: i64, mark: impl FnOnce(&GpuContext, u16)) {
        let query = self.next_query.fetch_add(1, Relaxed);
        mark(&self.context, query);
        self.context.upload_gpu_timestamp(query, ticks);
    }
}

pub mod macro_support {
    use core::fmt;

    use tracy_client::{Client, FrameName};

    use crate::Zone;

    pub use tracy_client;

    #[inline(always)]
    pub fn with_words(zone: Zone, words: fmt::Arguments<'_>) -> Zone {
        zone.text(words);
        zone
    }

    #[inline(always)]
    pub fn mark_frame(name: FrameName) {
        if super::connected() {
            Client::start().secondary_frame_mark(name);
        }
    }

    #[inline(never)]
    pub fn send_message(words: fmt::Arguments<'_>) {
        let client = Client::start();
        match words.as_str() {
            Some(literal) => client.message(literal, 0),
            None => client.message(&words.to_string(), 0),
        }
    }
}

#[doc(hidden)]
#[macro_export]
macro_rules! __for_build {
    (tracy: { $($tracy:tt)* } plain: { $($plain:tt)* }) => {
        { $($tracy)* }
    };
}
