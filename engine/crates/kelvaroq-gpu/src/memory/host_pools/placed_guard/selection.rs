// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(super) fn without_pieces<T: Clone, P: Copy>(
    objects: &[T],
    priorities: &[P],
    enabled: bool,
    placed: impl Fn(&T) -> bool,
) -> Option<(Vec<T>, Vec<P>)> {
    debug_assert_eq!(objects.len(), priorities.len());
    if !enabled {
        return None;
    }
    let first = objects.iter().position(&placed)?;
    let mut kept = objects[..first].to_vec();
    let mut levels = priorities[..first].to_vec();
    for (object, &priority) in objects[first + 1..].iter().zip(&priorities[first + 1..]) {
        if !placed(object) {
            kept.push(object.clone());
            levels.push(priority);
        }
    }
    Some((kept, levels))
}
