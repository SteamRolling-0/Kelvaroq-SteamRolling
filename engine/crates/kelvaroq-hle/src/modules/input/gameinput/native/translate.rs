// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::names::{self, Axis, Way};
use super::table::Table;
use crate::settings::bindings::Action;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Console {
    pub buttons: u32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub left: [f32; 2],
    pub right: [f32; 2],
}

pub(crate) const BUTTON_BITS: [(Action, u32); 14] = [
    (Action::Menu, 0x1),
    (Action::View, 0x2),
    (Action::A, 0x4),
    (Action::B, 0x8),
    (Action::X, 0x10),
    (Action::Y, 0x20),
    (Action::DpadUp, 0x40),
    (Action::DpadDown, 0x80),
    (Action::DpadLeft, 0x100),
    (Action::DpadRight, 0x200),
    (Action::LeftShoulder, 0x400),
    (Action::RightShoulder, 0x800),
    (Action::LeftStickClick, 0x1000),
    (Action::RightStickClick, 0x2000),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Named {
    pub left: Vec<(u16, Way, Axis)>,
    pub right: Vec<(u16, Way, Axis)>,
    pub pressure: Vec<u16>,
    pub missing: Vec<&'static str>,
}

impl Named {
    pub(crate) fn of(table: &Table) -> Named {
        let mut missing = Vec::new();
        let mut find = |name: &'static str| {
            let found = table.actions.of(name);
            if found.is_none() && !missing.contains(&name) {
                missing.push(name);
            }
            found
        };
        let mut stick = |list: &'static [(&'static str, Way, Axis)]| {
            list.iter()
                .filter_map(|&(n, w, a)| find(n).map(|i| (i, w, a)))
                .collect::<Vec<_>>()
        };
        let left = stick(names::LEFT_STICK);
        let right = stick(names::RIGHT_STICK);
        let pressure = names::PRESSURE.iter().filter_map(|n| find(n)).collect();
        Named {
            left,
            right,
            pressure,
            missing,
        }
    }
}

pub(crate) fn stick_value(stick: [f32; 2], way: Way, axis: Axis) -> f32 {
    let [x, y] = stick.map(|v| v.clamp(-1.0, 1.0));
    let (along, toward) = match way {
        Way::Up => (y, y),
        Way::Down => (y, -y),
        Way::Right => (x, x),
        Way::Left => (x, -x),
    };
    match axis {
        Axis::Full(sign) => f32::from(sign) * along,
        Axis::Half => toward.max(0.0),
        Axis::Press => f32::from(u8::from(toward >= 0.5)),
    }
}

pub(crate) fn values(
    table: &Table,
    named: &Named,
    console: &Console,
    level: f32,
) -> Vec<(u16, f32)> {
    let mut out: Vec<(u16, f32)> = Vec::new();
    let held = |b: Action| match b {
        Action::LeftTrigger => console.left_trigger > 0.0,
        Action::RightTrigger => console.right_trigger > 0.0,
        _ => BUTTON_BITS
            .iter()
            .any(|&(a, bit)| a == b && console.buttons & bit != 0),
    };
    let level = level.clamp(0.0, 1.0);
    for (button, list) in &table.buttons {
        if !held(*button) {
            continue;
        }
        let pull = match button {
            Action::LeftTrigger => console.left_trigger,
            Action::RightTrigger => console.right_trigger,
            _ => 1.0,
        };
        for &index in list {
            let reads_pressure = matches!(button, Action::LeftTrigger | Action::RightTrigger)
                && named.pressure.contains(&index);
            out.push((index, if reads_pressure { pull * level } else { pull }));
        }
    }
    for chord in &table.chords {
        if held(chord.first) && held(chord.second) {
            out.push((chord.index, 1.0));
        }
    }
    for (list, stick) in [(&named.left, console.left), (&named.right, console.right)] {
        if stick == [0.0, 0.0] {
            continue;
        }
        for &(index, way, axis) in list {
            out.push((index, stick_value(stick, way, axis)));
        }
    }
    let mut merged: Vec<(u16, f32)> = Vec::with_capacity(out.len());
    for (i, v) in out {
        match merged.iter_mut().find(|(j, _)| *j == i) {
            Some((_, w)) => *w = super::values::further(*w, v),
            None => merged.push((i, v)),
        }
    }
    merged.retain(|(_, v)| *v != 0.0);
    merged
}
