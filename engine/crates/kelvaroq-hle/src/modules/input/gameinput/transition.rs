// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use super::{FALLBACK, HISTORY, Hub, PadState, prompts::pad_held};

static ACTIVE: OnceLock<&'static Hub> = OnceLock::new();

pub(super) fn start(hub: &'static Hub) {
    let monitor = Monitor::from_setting(
        std::env::var("KELVAROQ_INPUT_TRANSITION_DIAG")
            .ok()
            .as_deref(),
    );
    let enabled = monitor.is_some();
    tracing::info!(enabled, "input: KELVAROQ_INPUT_TRANSITION_DIAG");
    if enabled {
        hub.state().transitions = monitor;
        let _ = ACTIVE.set(hub);
    }
}

pub(super) fn report() {
    if let Some(totals) = ACTIVE.get().and_then(|hub| finish(hub)) {
        tracing::info!(?totals, "input: pad transitions");
    }
}

fn finish(hub: &Hub) -> Option<Totals> {
    Some(hub.state.try_lock().ok()?.transitions.take()?.totals)
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Totals {
    routed_presses: u64,
    routed_releases: u64,
    delivered_presses: u64,
    delivered_releases: u64,
    skipped_readings: u64,
    mismatches: u64,
    lost_holds: u64,
    disconnects: u64,
}

#[derive(Default)]
struct Track {
    history: [u32; HISTORY],
    routed: u32,
    sequence: u64,
    expected: u32,
    delivered: u32,
}

#[derive(Default)]
pub(super) struct Monitor {
    pads: [Track; FALLBACK + 1],
    totals: Totals,
}

fn count(bits: u32) -> u64 {
    bits.count_ones().into()
}

impl Monitor {
    fn from_setting(value: Option<&str>) -> Option<Box<Self>> {
        (value.map(str::trim) == Some("1")).then(Box::default)
    }

    pub(super) fn routed(&mut self, index: usize, sequence: u64, pad: &PadState) {
        let track = &mut self.pads[index];
        let held = pad_held(pad);
        self.totals.routed_presses += count(held & !track.routed);
        self.totals.routed_releases += count(track.routed & !held);
        track.routed = held;
        track.history[sequence as usize % HISTORY] = held;
    }

    pub(super) fn disconnected(&mut self, index: usize, sequence: u64) {
        self.pads[index] = Track {
            sequence,
            ..Track::default()
        };
        self.totals.disconnects += 1;
    }

    pub(super) fn delivered(&mut self, index: usize, sequence: u64, pad: &PadState) {
        let track = &mut self.pads[index];
        if sequence <= track.sequence {
            return;
        }
        let expected = track.history[sequence as usize % HISTORY];
        let delivered = pad_held(pad);
        self.totals.skipped_readings += sequence - track.sequence - 1;
        self.totals.delivered_presses += count(delivered & !track.delivered);
        self.totals.delivered_releases += count(track.delivered & !delivered);
        self.totals.mismatches += u64::from(expected != delivered);
        let held = track.expected & expected & track.delivered;
        self.totals.lost_holds += count(held & !delivered);
        track.sequence = sequence;
        track.expected = expected;
        track.delivered = delivered;
    }
}
