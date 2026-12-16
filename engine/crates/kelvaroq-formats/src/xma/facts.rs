// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::hex_facts::decode_hex;

pub(super) const BAND_EDGES: usize = 28;
pub(super) const RUN_LEVEL_FIRST: usize = 2;

#[derive(Clone, Copy)]
pub(super) enum Code {
    ScaleDifferences,
    ScaleRuns,
    CoefficientsZero,
    CoefficientsOne,
    FourValues,
    TwoValues,
    SingleValues,
}

const SYMBOLS: [usize; 7] = [121, 120, 272, 244, 127, 137, 101];
const MAGIC: &[u8; 8] = b"KVXMTBL1";
const FILE_BYTES: usize = 8596;
const ENTRY_BYTES: usize = 5;

const EDGES_AT: usize = MAGIC.len();
const CODES_AT: usize = EDGES_AT + 2 * BAND_EDGES;
const COLUMNS_AT: usize = code_at(SYMBOLS.len());
const FOUR_VALUES_AT: usize = columns_at(Code::FourValues as usize);
const TWO_VALUES_AT: usize = FOUR_VALUES_AT + 2 * (SYMBOLS[Code::FourValues as usize] - 1);

const FILE: [u8; FILE_BYTES] = decode_hex(include_str!("../xma-tables.hex"));

const _: () = {
    let mut k = 0;
    while k < MAGIC.len() {
        assert!(FILE[k] == MAGIC[k], "xma-tables.hex: not an XMA2 fact file");
        k += 1;
    }
    let mut code = 0;
    while code < SYMBOLS.len() {
        assert!(
            u16_at(code_at(code)) as usize == SYMBOLS[code],
            "xma-tables.hex: symbol count"
        );
        code += 1;
    }
    let two_values = SYMBOLS[Code::TwoValues as usize] - 1;
    assert!(
        TWO_VALUES_AT + two_values == FILE_BYTES,
        "xma-tables.hex: file length"
    );
};

const fn u16_at(at: usize) -> u16 {
    u16::from_le_bytes([FILE[at], FILE[at + 1]])
}

const fn code_at(index: usize) -> usize {
    let mut at = CODES_AT;
    let mut k = 0;
    while k < index {
        at += 2 + ENTRY_BYTES * SYMBOLS[k];
        k += 1;
    }
    at
}

const fn column_rows(index: usize) -> usize {
    SYMBOLS[index] - RUN_LEVEL_FIRST
}

const fn columns_at(index: usize) -> usize {
    let mut at = COLUMNS_AT;
    let mut k = Code::ScaleRuns as usize;
    while k < index {
        at += 2 * 2 * column_rows(k);
        k += 1;
    }
    at
}

pub(super) fn band_edge_hz(index: usize) -> u32 {
    u32::from(u16_at(EDGES_AT + 2 * index))
}

pub(super) fn code_words(code: Code) -> impl Iterator<Item = (u32, u8)> {
    let start = code_at(code as usize) + 2;
    FILE[start..start + ENTRY_BYTES * SYMBOLS[code as usize]]
        .chunks_exact(ENTRY_BYTES)
        .map(|e| (u32::from_le_bytes([e[0], e[1], e[2], e[3]]), e[4]))
}

pub(super) fn run_levels(code: Code) -> impl Iterator<Item = (u16, u16)> {
    let rows = column_rows(code as usize);
    let at = columns_at(code as usize);
    (0..rows).map(move |row| (u16_at(at + 2 * row), u16_at(at + 2 * (rows + row))))
}

pub(super) fn four_values() -> impl Iterator<Item = u16> {
    (0..SYMBOLS[Code::FourValues as usize] - 1).map(|row| u16_at(FOUR_VALUES_AT + 2 * row))
}

pub(super) fn two_values() -> impl Iterator<Item = u8> {
    FILE[TWO_VALUES_AT..].iter().copied()
}
