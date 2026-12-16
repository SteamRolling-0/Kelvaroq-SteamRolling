// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Control, Line};
use crate::overlay::limiter::Limit;

pub(super) fn needs_layout(
    lines: &mut [Line],
    fresh: bool,
    read: impl FnOnce() -> Option<Limit>,
) -> bool {
    let row = lines.iter_mut().find_map(|line| match &line.control {
        Control::Limiter(words) => Some((&mut line.value, words)),
        _ => None,
    });
    if let Some((value, words)) = row
        && let Some(limit) = read()
        && *value != words[limit.index()]
    {
        value.clone_from(&words[limit.index()]);
        return true;
    }
    !fresh
}
