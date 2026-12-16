// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::container::SigElement;
use crate::ShaderError;
use crate::dxbc::u32_at;

const ELEMENT_BYTES: usize = 32;
const NO_REGISTER: u32 = u32::MAX;
const KIND_FRONT_FACE: u8 = 13;

const KINDS: [(u32, u8); 20] = [
    (0, 0),
    (1, 3),
    (2, 6),
    (3, 7),
    (4, 4),
    (5, 5),
    (6, 1),
    (7, 10),
    (8, 2),
    (9, 13),
    (10, 12),
    (23, 28),
    (25, 30),
    (64, 16),
    (65, 17),
    (66, 14),
    (67, 19),
    (68, 18),
    (69, 20),
    (70, 15),
];

fn unsupported(what: &'static str) -> ShaderError {
    ShaderError::Unsupported { offset: 0, what }
}

pub(super) fn signature(part: &[u8]) -> Result<Vec<SigElement>, ShaderError> {
    let count = u32_at(part, 0)? as usize;
    let first = u32_at(part, 4)? as usize;
    let mut elements = Vec::with_capacity(count.min(part.len() / ELEMENT_BYTES));
    for k in 0..count {
        elements.push(element(part, first + ELEMENT_BYTES * k)?);
    }
    Ok(elements)
}

fn element(part: &[u8], at: usize) -> Result<SigElement, ShaderError> {
    let name = name_at(part, u32_at(part, at + 4)? as usize)?;
    let mask = *part.get(at + 24).ok_or(ShaderError::Malformed("truncated"))?;
    if u32_at(part, at + 28)? != 0 {
        return Err(unsupported("a minimum-precision signature element"));
    }
    if u32_at(part, at)? != 0 {
        return Err(unsupported("a signature element of another stream"));
    }
    let system = u32_at(part, at + 12)?;
    let kind = KINDS
        .iter()
        .find(|&&(name, _)| name == system)
        .map(|&(_, kind)| kind)
        .ok_or_else(|| unsupported("a system value in the signature"))?;
    let raw = u32_at(part, at + 16)?;
    let comp = component_type(kind, raw)?;
    let register = u32_at(part, at + 20)?;
    let index = u32_at(part, at + 8)?;
    Ok(SigElement {
        name,
        index,
        kind,
        comp,
        interp: 0,
        row: (register != NO_REGISTER).then_some(register),
        col: mask.trailing_zeros().min(3) as u8,
        cols: mask.count_ones().max(1) as u8,
        usage: 0,
        half: (4..=6).contains(&raw),
    })
}

fn name_at(part: &[u8], at: usize) -> Result<String, ShaderError> {
    let rest = part.get(at..).ok_or(ShaderError::Malformed("signature name out of bounds"))?;
    let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
    Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
}

fn component_type(kind: u8, raw: u32) -> Result<u8, ShaderError> {
    if kind == KIND_FRONT_FACE {
        return Ok(5);
    }
    match raw {
        0 => Err(unsupported("a signature element of unknown type")),
        1 | 4 => Ok(5),
        2 | 5 => Ok(4),
        3 | 6 => Ok(9),
        _ => Err(unsupported("a 64-bit signature element")),
    }
}
