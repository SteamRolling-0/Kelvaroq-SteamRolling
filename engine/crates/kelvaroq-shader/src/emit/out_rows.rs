// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeSet;

use super::container::SigElement;

pub(crate) fn interp_rows() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_INTERP_ROWS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_INTERP_ROWS").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_INTERP_ROWS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn packs(kind: u8) -> bool {
    matches!(kind, 0 | 4..=7)
}

pub(crate) fn one_mode_per_row(elements: &mut [SigElement]) -> usize {
    let rows: BTreeSet<u32> = elements.iter().filter(|e| packs(e.kind)).filter_map(|e| e.row).collect();
    let mut changed = 0;
    for r in rows {
        let in_row = |e: &SigElement| packs(e.kind) && e.row == Some(r);
        let modes: BTreeSet<u8> = elements.iter().filter(|e| in_row(e)).map(|e| e.interp).collect();
        if modes.len() < 2 {
            continue;
        }
        let mode = if elements.iter().any(|e| in_row(e) && e.comp != 9) {
            1
        } else {
            elements.iter().filter(|e| in_row(e)).min_by_key(|e| e.col).map_or(1, |e| e.interp)
        };
        for e in elements.iter_mut().filter(|e| in_row(e) && e.interp != mode) {
            e.interp = mode;
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(name: &str, index: u32, comp: u8, interp: u8, row: u32, col: u8, cols: u8) -> SigElement {
        SigElement {
            name: name.into(),
            index,
            kind: 0,
            comp,
            interp,
            row: Some(row),
            col,
            cols,
            usage: 0,
            half: false,
        }
    }

    #[test]
    fn a_row_with_an_integer_is_constant_and_one_of_floats_takes_its_first_mode() {
        let mut e = vec![
            SigElement { kind: 3, interp: 4, ..el("SV_Position", 0, 9, 4, 0, 0, 4) },
            el("TEXCOORD", 7, 9, 2, 8, 0, 4),
            el("TEXCOORD", 8, 5, 1, 9, 0, 3),
            el("TEXCOORD", 11, 9, 2, 9, 3, 1),
            el("TEXCOORD", 12, 9, 3, 10, 2, 2),
            el("TEXCOORD", 13, 9, 2, 10, 0, 2),
        ];
        let modes = |e: &[SigElement]| e.iter().map(|e| e.interp).collect::<Vec<_>>();
        assert_eq!(modes(&e), [4, 2, 1, 2, 3, 2], "BREAK: rows 9 and 10 hold two modes");
        assert_eq!(one_mode_per_row(&mut e), 2);
        assert_eq!(modes(&e), [4, 2, 1, 1, 2, 2]);
        assert_eq!(one_mode_per_row(&mut e), 0);
    }
}
