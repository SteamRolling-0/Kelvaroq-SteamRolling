// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Kind, MARKS, PAGE, State, decommit_where, state};

fn eligible(st: &State, a: usize, b: usize, writing: impl FnOnce(u32, usize) -> bool) -> bool {
    if b.saturating_sub(a) < PAGE {
        return false;
    }
    let Some(page) = st.page_of(a) else {
        return false;
    };
    let Some((&first, block)) = st.blocks.range(..=page).next_back() else {
        return false;
    };
    block.kind == Kind::Gpu
        && b <= st.address(first) + block.committed as usize * PAGE
        && !writing(first, block.order as usize)
}

pub(crate) fn give_up_large(pages: &[(usize, usize)]) -> (u64, Vec<(usize, usize)>) {
    let guard = state();
    let Some(st) = guard.as_ref().filter(|_| MARKS.get().is_some()) else {
        return (0, pages.to_vec());
    };
    decommit_where(pages, |a, b| {
        eligible(st, a, b, |first, order| st.written(first, order))
    })
}
