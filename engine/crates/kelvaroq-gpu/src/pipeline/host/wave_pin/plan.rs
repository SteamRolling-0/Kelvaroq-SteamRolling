// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Retry {
    Unpinned,
    Lanes32,
    Nothing(&'static str),
}

pub(crate) fn retry(pinned: u32, waves: Option<(u32, u32)>) -> Retry {
    let Some((min, max)) = waves else {
        return Retry::Nothing("the host does not say the sizes of its waves");
    };
    if (min, max) == (pinned, pinned) {
        Retry::Unpinned
    } else if pinned == 64 && (min..=max).contains(&32) {
        Retry::Lanes32
    } else if !(min..=max).contains(&pinned) {
        Retry::Nothing("the host runs no waves of that size, and the program has no exact form of the sizes it runs")
    } else {
        Retry::Nothing("the host runs waves of other sizes too, and the program has no exact form of another size")
    }
}
