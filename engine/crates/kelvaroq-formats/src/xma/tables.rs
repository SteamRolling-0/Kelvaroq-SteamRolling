// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use super::bands::{BandLayout, REFERENCE_RATES};
use super::facts::{self, Code};
use super::prefix::PrefixCode;
use super::spectrum::Spectrum;

pub(super) struct Tables {
    pub(super) scale_differences: PrefixCode,
    pub(super) scale_runs: PrefixCode,
    pub(super) scale_run_levels: Vec<(usize, i32)>,
    pub(super) coefficient_runs: [PrefixCode; 2],
    pub(super) coefficient_run_levels: [Vec<(usize, f32)>; 2],
    pub(super) four_values: PrefixCode,
    pub(super) four_value_rows: Vec<[u32; 4]>,
    pub(super) two_values: PrefixCode,
    pub(super) two_value_rows: Vec<[u32; 2]>,
    pub(super) single_values: PrefixCode,
    pub(super) layouts: [BandLayout; REFERENCE_RATES.len()],
    pub(super) spectrum: Spectrum,
}

pub(super) fn shared() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(Tables::build)
}

fn code(code: Code) -> PrefixCode {
    PrefixCode::build(&facts::code_words(code).collect::<Vec<_>>())
}

impl Tables {
    fn build() -> Tables {
        let coefficient_levels = |code| -> Vec<(usize, f32)> {
            facts::run_levels(code)
                .map(|(skip, level)| (usize::from(skip), f32::from(level)))
                .collect()
        };
        Tables {
            scale_differences: code(Code::ScaleDifferences),
            scale_runs: code(Code::ScaleRuns),
            scale_run_levels: facts::run_levels(Code::ScaleRuns)
                .map(|(skip, level)| (usize::from(skip), i32::from(level)))
                .collect(),
            coefficient_runs: [code(Code::CoefficientsZero), code(Code::CoefficientsOne)],
            coefficient_run_levels: [
                coefficient_levels(Code::CoefficientsZero),
                coefficient_levels(Code::CoefficientsOne),
            ],
            four_values: code(Code::FourValues),
            four_value_rows: facts::four_values()
                .map(|row| [12, 8, 4, 0].map(|shift| u32::from(row >> shift) & 15))
                .collect(),
            two_values: code(Code::TwoValues),
            two_value_rows: facts::two_values()
                .map(|row| [4, 0].map(|shift| u32::from(row >> shift) & 15))
                .collect(),
            single_values: code(Code::SingleValues),
            layouts: REFERENCE_RATES.map(BandLayout::build),
            spectrum: Spectrum::build(),
        }
    }
}
