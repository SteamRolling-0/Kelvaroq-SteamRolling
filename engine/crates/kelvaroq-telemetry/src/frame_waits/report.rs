// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cmp::Reverse;
use std::fmt;

use super::places::{self, PlaceSums, Spot};
use super::{CALL_TIMES, DRAW_SLOTS, EXECUTE_SLOTS, WAITS_SLEPT, fences};
use crate::counters::PerFrame;

const TARGET: &str = "kelvaroq_gpu::diag::frame_waits";

const NAMED_PLACES: usize = 12;

const CALL_WORDS: [&str; 6] = [
    "ExecuteCommandLists",
    "a queue's Signal",
    "a queue's Wait",
    "the present",
    "polls of a frame event",
    "blocking waits for a frame event",
];

pub(super) fn log(frames: f64) {
    let per = PerFrame(frames);
    let lines = [sleep_line(per), slot_line(per), call_line(per)];
    for line in lines.into_iter().flatten() {
        tracing::info!(target: TARGET, "{line}");
    }
}

fn sleep_line(per: PerFrame) -> Option<String> {
    let mut called = places::take_places();
    if called.is_empty() {
        return None;
    }
    called.sort_by_key(|place| Reverse(place.weight_ns()));
    let all_ns: u64 = called.iter().map(PlaceSums::weight_ns).sum();
    let named: Vec<String> = called
        .iter()
        .take(NAMED_PLACES)
        .map(|place| {
            format!(
                "{} Sleep({}) {:.1} calls, {:.3} ms asleep, {:.3} ms between the calls of a loop",
                place.spot,
                place.most_ms,
                per.of(place.calls),
                ms_of_ns(per, place.asleep_ns),
                ms_of_ns(per, place.between_ns)
            )
        })
        .collect();
    Some(format!(
        "the title's own Sleep calls (KELVAROQ_CARD_TIMES), per frame over {:.0} frames, by the \
         place in the title's image that called (the return address; the heaviest of {} places, \
         {:.2} ms in all of them, threads added up): {}",
        per.0,
        called.len(),
        ms_of_ns(per, all_ns),
        named.join("; ")
    ))
}

impl fmt::Display for Spot {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Spot::Image(at) => write!(out, "+{at:#x}"),
            Spot::Below => out.write_str("below the title's image"),
            Spot::Further => out.write_str("further places"),
        }
    }
}

fn slot_line(per: PerFrame) -> Option<String> {
    let draws = DRAW_SLOTS.take_all();
    let executes = EXECUTE_SLOTS.take_all();
    if draws.iter().all(|&n| n == 0) {
        return None;
    }
    Some(format!(
        "the title's frame by the millisecond after its present (KELVAROQ_CARD_TIMES), per frame \
         over {:.0} frames, from the first millisecond on (the 48th has all that came later): \
         draws and dispatches recorded: {}; ExecuteCommandLists begun: {}",
        per.0,
        slot_list(per, &draws, 0),
        slot_list(per, &executes, 1)
    ))
}

fn slot_list(per: PerFrame, slots: &[u64], decimals: usize) -> String {
    let empty_tail = slots.iter().rev().take_while(|&&n| n == 0).count();
    let counted = &slots[..slots.len() - empty_tail];
    let shown: Vec<String> =
        counted.iter().map(|&n| format!("{:.*}", decimals, per.of(n))).collect();
    shown.join(" ")
}

fn call_line(per: PerFrame) -> Option<String> {
    let times = CALL_TIMES.each_ref().map(|spread| spread.take());
    let [waits, waited_us] = WAITS_SLEPT.take_all();
    let mut arrivals = fences::take_arrivals();
    if times.iter().all(|&[count, ..]| count == 0) && arrivals.is_empty() {
        return None;
    }
    let calls: Vec<String> = CALL_WORDS
        .iter()
        .zip(times)
        .filter(|(_, [count, ..])| *count > 0)
        .map(|(words, [count, total_us, most_us])| {
            format!(
                "{words} {:.2} ({:.1}, {:.2})",
                per.ms(total_us),
                per.of(count),
                most_us as f64 / 1e3
            )
        })
        .collect();
    let delays = if arrivals.is_empty() {
        "none signalled".to_owned()
    } else {
        arrivals.sort_by_key(|fence| Reverse(fence.count));
        let shown: Vec<String> = arrivals
            .iter()
            .map(|fence| {
                format!(
                    "{:#x} {:.1} a frame, {:.2} ms on average, {:.2} at most",
                    fence.fence,
                    per.of(fence.count),
                    fence.total_us as f64 / 1e3 / fence.count.max(1) as f64,
                    fence.most_us as f64 / 1e3
                )
            })
            .collect();
        shown.join("; ")
    };
    Some(format!(
        "the title's frame in the layer (KELVAROQ_CARD_TIMES), per frame over {:.0} frames: its \
         calls as ms inside (calls a frame, the longest in ms): {}; of the waits for a frame \
         event {:.1} a frame slept, {:.2} ms; from the title's signal of a fence to the fence's \
         value: {}",
        per.0,
        calls.join("; "),
        per.of(waits),
        per.ms(waited_us),
        delays
    ))
}

fn ms_of_ns(per: PerFrame, ns: u64) -> f64 {
    ns as f64 / 1e6 / per.0
}
