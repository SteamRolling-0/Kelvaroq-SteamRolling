// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod isa;
mod operands;
mod sp3;
mod walk;

pub use operands::{Cache, Dpp, Fields, NULL, Operand, Sdwa, Valu};
pub use walk::decode;
pub(crate) use walk::{Flow, control};

use crate::ShaderError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Encoding {
    Sop2,
    Sopk,
    Sop1,
    Sopc,
    Sopp,
    Smem,
    Vop2,
    Vop1,
    Vopc,
    Vop3,
    Vop3p,
    Vintrp,
    Ds,
    Mubuf,
    Mtbuf,
    Mimg,
    Exp,
    Flat,
    Global,
    Scratch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    pub offset: usize,
    pub encoding: Encoding,
    pub opcode: u16,
    pub words: Vec<u32>,
}

impl Instruction {
    pub fn name(&self) -> Option<&'static str> {
        isa::lookup(self.encoding, self.opcode).map(|entry| entry.name)
    }

    fn word(&self, index: usize) -> u32 {
        self.words.get(index).copied().unwrap_or(0)
    }

    fn end(&self) -> usize {
        self.offset.saturating_add(4 * self.words.len())
    }
}

const fn bits(word: u32, low: u32, high: u32) -> u32 {
    (word >> low) & (u32::MAX >> (31 - (high - low)))
}

const fn bit(word: u32, at: u32) -> bool {
    (word >> at) & 1 == 1
}

#[doc(hidden)]
pub fn read_flow(
    list: &[Instruction],
    index: usize,
    len: usize,
) -> Result<(u8, usize), ShaderError> {
    let before = |at: usize| list[..list.partition_point(|i| i.offset < at)].last();
    Ok(match control(&list[index], len, before)? {
        Flow::Next => (0, 0),
        Flow::Stop => (1, 0),
        Flow::Jump(target) => (2, target),
        Flow::Branch(target) => (3, target),
    })
}
