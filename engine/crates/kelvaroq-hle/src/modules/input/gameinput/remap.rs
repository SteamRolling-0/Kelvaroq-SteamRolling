// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::settings::padmap::{self, Button, PadMap, Pulled};
use crate::settings::profile;

use super::{KeyState, PADS, PadState, Rumbler, Source};

const _: () = {
    let ours = [
        (Button::A, super::A),
        (Button::B, super::B),
        (Button::X, super::X),
        (Button::Y, super::Y),
        (Button::LB, super::LEFT_SHOULDER),
        (Button::RB, super::RIGHT_SHOULDER),
        (Button::LS, super::LEFT_STICK),
        (Button::RS, super::RIGHT_STICK),
        (Button::View, super::VIEW),
        (Button::Menu, super::MENU),
        (Button::DPadUp, super::UP),
        (Button::DPadDown, super::DOWN),
        (Button::DPadLeft, super::LEFT),
        (Button::DPadRight, super::RIGHT),
    ];
    let mut i = 0;
    while i < ours.len() {
        assert!(ours[i].0.bit() == ours[i].1);
        i += 1;
    }
    assert!(padmap::GUIDE_BIT == super::GUIDE);
};

static BUTTONS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];
static DOWN: [AtomicU32; PADS] = [const { AtomicU32::new(0) }; PADS];
static PRESENT: AtomicU32 = AtomicU32::new(0);

struct Remapped {
    inner: Box<dyn Source>,
    map: PadMap,
    pulled: [Pulled; PADS],
}

pub(super) fn mapped(map: &PadMap, raw: PadState, pulls: &mut Pulled) -> (PadState, [bool; 2]) {
    let triggers = [raw.left_trigger, raw.right_trigger];
    let pulled = pulls.update(triggers);
    let (buttons, [left_trigger, right_trigger]) = padmap::apply(map, raw.buttons, triggers, pulled);
    let pad = PadState {
        buttons,
        left_trigger,
        right_trigger,
        ..raw
    };
    (pad, pulled)
}

impl Source for Remapped {
    fn pad(&mut self, slot: usize) -> Option<PadState> {
        if slot == 0 {
            self.map = if *profile::PAD_FIXED { PadMap::default() } else { profile::current().pad };
        }
        let Some(raw) = self.inner.pad(slot) else {
            self.pulled[slot] = Pulled::default();
            BUTTONS[slot].store(0, Ordering::Relaxed);
            DOWN[slot].store(0, Ordering::Relaxed);
            PRESENT.fetch_and(!(1 << slot), Ordering::Relaxed);
            return None;
        };
        let (pad, pulled) = mapped(&self.map, raw, &mut self.pulled[slot]);
        BUTTONS[slot].store((u64::from(raw.buttons) << 32) | u64::from(pad.buttons), Ordering::Relaxed);
        DOWN[slot].store(padmap::down(raw.buttons, pulled), Ordering::Relaxed);
        PRESENT.fetch_or(1 << slot, Ordering::Relaxed);
        Some(pad)
    }

    fn keys(&mut self) -> Vec<KeyState> {
        self.inner.keys()
    }

    fn rumbler(&self) -> Rumbler {
        self.inner.rumbler()
    }
}

pub(super) fn wrap(inner: Box<dyn Source>) -> Box<dyn Source> {
    Box::new(Remapped {
        inner,
        map: PadMap::default(),
        pulled: [Pulled::default(); PADS],
    })
}

pub(super) fn navigation(slot: usize, buttons: u32) -> u32 {
    let both = BUTTONS[slot].load(Ordering::Relaxed);
    let (pressed, rearranged) = ((both >> 32) as u32, both as u32);
    pressed | (buttons & !rearranged)
}

pub(super) fn played_by(map: &PadMap, console: u32) -> u32 {
    if console == 0 {
        return 0;
    }
    Button::ALL
        .into_iter()
        .filter(|&p| map.target(p).bit() & console != 0)
        .fold(console, |all, p| all | p.bit())
}

pub(crate) fn down() -> u32 {
    DOWN.iter().fold(0, |all, d| all | d.load(Ordering::Relaxed))
}

pub(crate) fn any_pad() -> bool {
    PRESENT.load(Ordering::Relaxed) != 0
}
