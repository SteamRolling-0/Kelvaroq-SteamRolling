// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsStr;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use super::super::{Change, Family, PADS, PadState, last_family, lock};
use super::{Hands, Pictures, PromptStyle, pictures_for};

pub(super) fn enabled() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| enabled_from(std::env::var_os("KELVAROQ_PROMPT_AUTO").as_deref()));
    *ON
}

fn enabled_from(value: Option<&OsStr>) -> bool {
    !value.is_some_and(|s| s == "0" || s.eq_ignore_ascii_case("off"))
}

const SETTLE: Duration = Duration::from_millis(160);

struct Choice {
    wanted: Pictures,
    since: Option<Instant>,
    first_poll: bool,
}

impl Choice {
    const fn new() -> Self {
        Self {
            wanted: Pictures::Keyboard,
            since: None,
            first_poll: true,
        }
    }

    fn request(&mut self, next: Pictures, now: Instant) {
        if self.wanted != next {
            self.wanted = next;
            self.since = Some(now);
        }
    }

    fn pressed(&mut self, hands: Hands, family: Family, now: Instant) {
        self.request(pictures_for(PromptStyle::Auto, hands, family, true), now);
    }

    fn changed(
        &mut self,
        changes: &[Change],
        families: &[Family; PADS],
        slots: &[Option<PadState>; PADS],
        now: Instant,
    ) {
        let pad = |i: usize| pictures_for(PromptStyle::Auto, Hands::Pad, families[i], true);
        for &change in changes.iter().rev() {
            if let Change::Came(slot, _) = change {
                self.request(pad(slot), now);
                return;
            }
        }
        let mut remaining = (0..PADS).filter(|&i| slots[i].is_some()).map(pad);
        if self.wanted != Pictures::Keyboard && !remaining.clone().any(|p| p == self.wanted) {
            self.request(remaining.next().unwrap_or(Pictures::Keyboard), now);
        }
    }

    fn ready(&mut self, now: Instant) -> Option<Pictures> {
        if !self.first_poll && now.saturating_duration_since(self.since?) < SETTLE {
            return None;
        }
        self.first_poll = false;
        self.since = None;
        Some(self.wanted)
    }
}

static CHOICE: Mutex<Choice> = Mutex::new(Choice::new());
static VISIBLE: AtomicU8 = AtomicU8::new(Pictures::Keyboard as u8);

pub(super) fn pressed(hands: Hands) {
    if enabled() {
        lock(&CHOICE).pressed(hands, last_family(), Instant::now());
    }
}

pub(in super::super) fn pads_changed(
    changes: &[Change],
    families: &[Family; PADS],
    slots: &[Option<PadState>; PADS],
) {
    if enabled() {
        lock(&CHOICE).changed(changes, families, slots, Instant::now());
    }
}

pub(super) fn poll() {
    if enabled()
        && let Some(next) = lock(&CHOICE).ready(Instant::now())
    {
        VISIBLE.store(next as u8, Ordering::Relaxed);
    }
}

pub(super) fn visible() -> Pictures {
    match VISIBLE.load(Ordering::Relaxed) {
        n if n == Pictures::Title as u8 => Pictures::Title,
        n if n == Pictures::PlayStation as u8 => Pictures::PlayStation,
        _ => Pictures::Keyboard,
    }
}
