// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

use kelvaroq_shader::wave_skip::{self, Mode};
use kelvaroq_shader::{HwStage, NativeProgram, emit, ir, spill};

use super::Tally;
use super::counts::Accumulate;

pub(super) fn count_regions(native: &NativeProgram, t: &mut Tally, label: &dyn Fn() -> String) {
    let Some(program) = before_pass(native) else {
        return;
    };
    let (taken, refused) = wave_skip::census(&program);
    if taken.is_empty() && refused.is_empty() {
        return;
    }
    let loads: usize = taken.iter().map(|skip| skip.loads).sum();
    if !taken.is_empty() {
        t.wave_skip.accumulate([1, taken.len(), loads]);
    }
    let mut reasons = BTreeMap::new();
    for (_, why) in &refused {
        *reasons.entry(why.name()).or_insert(0) += 1;
    }
    if t.list {
        let refusals: String = if reasons.is_empty() {
            " none".to_owned()
        } else {
            reasons
                .iter()
                .map(|(why, n)| format!(" {why} {n}"))
                .collect()
        };
        t.lines.push(format!(
            "{}  execz skips: {} taken ({loads} scalar loads), refused{refusals}",
            label(),
            taken.len()
        ));
    }
    t.wave_skip_refused.accumulate(reasons);
}

pub(super) fn compare_container(
    bytes: &[u8],
    programs: &[NativeProgram],
    t: &mut Tally,
    site: &dyn Fn() -> String,
) {
    let emitted = programs.iter().find(|native| translates(native.stage));
    let taken = emitted
        .and_then(before_pass)
        .is_some_and(|program| !wave_skip::find(&program).is_empty());
    let with = emit::translate(bytes);
    let without = wave_skip::with_mode(Mode::Off, || emit::translate(bytes));
    emit::take_fired();
    let same = with == without;
    let (slot, shown) = match (same, taken) {
        (true, false) => (0, None),
        (true, true) => (3, Some("the same")),
        (false, true) => (1, Some("changed")),
        (false, false) => (1, Some("CHANGED WITHOUT A REGION")),
    };
    t.wave_skip_changed[slot] += 1;
    if !same && !taken {
        t.wave_skip_changed[2] += 1;
    }
    if t.list
        && let Some(shown) = shown
    {
        t.lines.push(format!("{}  execz exact: {shown}", site()));
    }
}

fn translates(stage: HwStage) -> bool {
    matches!(stage, HwStage::Vs | HwStage::Ps | HwStage::Cs | HwStage::Ms)
}

fn before_pass(native: &NativeProgram) -> Option<ir::Program> {
    if !wave_skip::mode().takes(native.stage) {
        return None;
    }
    wave_skip::with_mode(Mode::Off, || spill::build(native)).ok()
}
