// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

use super::{Attr, Bin, Fields, Lower, NULL, Operand, QUAD_MASK, Reg, RootType, Site, V, Val, flags};
use crate::ir::{EXEC, Value};

const DISCARD: i64 = 82;

const DEPTH: u32 = 16;

#[derive(Default)]
pub(super) struct Uniform {
    words: HashMap<(Site, u8, bool), Option<V>>,
    proven: HashMap<Value, Option<bool>>,
    made: HashMap<Value, V>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    Pixel,
    #[cfg(test)]
    AnyStage,
    #[cfg(test)]
    Unproven,
}

pub(crate) fn mode() -> Mode {
    #[cfg(test)]
    if let Some(mode) = TEST_UNIFORM_HEAP.get() {
        return mode;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("KELVAROQ_UNIFORM_HEAP").is_none_or(|v| v != "0")) {
        Mode::Pixel
    } else {
        Mode::Off
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_UNIFORM_HEAP: std::cell::Cell<Option<Mode>> = const { std::cell::Cell::new(None) };
}

impl<'a> Lower<'a> {
    pub(super) fn uniform_word(&mut self, load: Site, first: u8, sampler: bool) -> Option<V> {
        let stage = match mode() {
            Mode::Off => return None,
            Mode::Pixel => self.s.pixel,
            #[cfg(test)]
            Mode::AnyStage => true,
            #[cfg(test)]
            Mode::Unproven => return None,
        };
        if !stage || QUAD_MASK.get() || self.x.res.waterfall.loads.contains(&load) {
            return None;
        }
        let key = (load, first, sampler);
        if let Some(&word) = self.heap_words.words.get(&key) {
            return word;
        }
        let word = self.entry_word(load, first, sampler);
        self.heap_words.words.insert(key, word);
        if word.is_some() {
            crate::emit::fired("MV-UNIFORM-HEAP");
        }
        word
    }

    fn entry_word(&mut self, load: Site, first: u8, sampler: bool) -> Option<V> {
        let entry = self.s.entry;
        if self.s.m.block_calls(entry, DISCARD) {
            return None;
        }
        let a = *self.scalar.get(&load)?;
        let root = self.x.native.layout.get(a.param)?.root;
        if !matches!(root, RootType::Table | RootType::ResourceHeap | RootType::SamplerHeap) {
            return None;
        }
        let p = self.x.p;
        let li = &p.blocks[load.0].insts[load.1];
        let Fields::Smem { base, offset, soffset, .. } = &li.fields else {
            return None;
        };
        let Operand::Scalar { code, .. } = *base else {
            return None;
        };
        let base = li.read(Reg::S(code))?;
        let mut k = (*offset as u32).wrapping_add(4 * u32::from(first));
        let added = match *soffset {
            Operand::Scalar { code: NULL, .. } => None,
            Operand::Scalar { code, .. } => Some(li.read(Reg::S(code))?),
            Operand::Const(c) => {
                k = k.wrapping_add(crate::resource::inline(c)?);
                None
            }
            Operand::Literal(x) => {
                k = k.wrapping_add(x);
                None
            }
            _ => return None,
        };
        let varies = self.proven(base, DEPTH)?;
        let varies = match added {
            Some(v) => self.proven(v, DEPTH)? || varies,
            None => varies,
        };
        if root != RootType::Table && !varies {
            return None;
        }
        let here = std::mem::replace(&mut self.cur, entry);
        let word = self.word_at_entry(base, added, k, root, sampler);
        self.cur = here;
        word
    }

    fn word_at_entry(&mut self, base: Value, added: Option<Value>, k: u32, root: RootType, sampler: bool) -> Option<V> {
        let entry = self.cur;
        let mut addr = self.made_at_entry(base)?;
        let k = self.s.m.i32(k);
        addr = self.s.m.bin(entry, Bin::Add, addr, k);
        if let Some(v) = added {
            let so = self.made_at_entry(v)?;
            addr = self.s.m.bin(entry, Bin::Add, addr, so);
        }
        let word = self.heap_slot(root, addr, sampler);
        if self.s.m.int_value(word).is_some() {
            return None;
        }
        self.s.flags |= flags::WAVE_OPS;
        let i32t = self.s.t.i32;
        Some(self.s.op(entry, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[word]))
    }

    fn proven(&mut self, v: Value, depth: u32) -> Option<bool> {
        if let Some(&known) = self.heap_words.proven.get(&v) {
            return known;
        }
        let known = self.prove(v, depth);
        self.heap_words.proven.insert(v, known);
        known
    }

    fn prove(&mut self, v: Value, depth: u32) -> Option<bool> {
        if let Some(&(param, _)) = self.params.get(&v) {
            return match self.x.native.layout[param].root {
                RootType::Constants | RootType::Table => Some(true),
                RootType::ResourceHeap | RootType::SamplerHeap => Some(false),
                _ => None,
            };
        }
        if depth == 0 || self.is_mask_value(v) {
            return None;
        }
        let (inst, k) = self.scalar_def(v)?;
        let name = inst.name();
        salu(name, k)?;
        let Fields::Sop { src, imm: None, .. } = &inst.fields else {
            return None;
        };
        let mut varies = false;
        for op in src {
            match *op {
                _ if name == "s_mov_b64" && !matches!(op, Operand::Scalar { code, .. } if *code != NULL) => return None,
                Operand::Scalar { code: NULL, .. } | Operand::Literal(_) => {}
                Operand::Const(c) => {
                    crate::resource::inline(c)?;
                }
                Operand::Scalar { code, .. } if code == EXEC || code == EXEC + 1 => return None,
                Operand::Scalar { code, .. } => {
                    let dword = if name == "s_mov_b64" { k as u8 } else { 0 };
                    varies |= self.proven(inst.read(Reg::S(code + dword))?, depth - 1)?;
                }
                _ => return None,
            }
        }
        Some(varies)
    }

    fn made_at_entry(&mut self, v: Value) -> Option<V> {
        if let Some(&x) = self.heap_words.made.get(&v) {
            return Some(x);
        }
        let x = if self.params.contains_key(&v) {
            match self.get(v).ok()? {
                Val::I32(x) => x,
                _ => return None,
            }
        } else {
            let (inst, k) = self.scalar_def(v)?;
            let name = inst.name();
            let Fields::Sop { src, .. } = &inst.fields else {
                return None;
            };
            let mut ops = Vec::with_capacity(src.len());
            for op in src {
                ops.push(match *op {
                    Operand::Scalar { code: NULL, .. } => self.s.m.i32(0),
                    Operand::Scalar { code, .. } => {
                        let dword = if name == "s_mov_b64" { k as u8 } else { 0 };
                        self.made_at_entry(inst.read(Reg::S(code + dword))?)?
                    }
                    Operand::Const(c) => self.s.m.i32(crate::resource::inline(c)?),
                    Operand::Literal(x) => self.s.m.i32(x),
                    _ => return None,
                });
            }
            self.salu_at_entry(salu(name, k)?, &ops)?
        };
        self.heap_words.made.insert(v, x);
        Some(x)
    }

    fn salu_at_entry(&mut self, op: Salu, ops: &[V]) -> Option<V> {
        let e = self.s.entry;
        let m = &mut self.s.m;
        Some(match (op, ops) {
            (Salu::Move, &[a, ..]) => a,
            (Salu::Bin(bin), &[a, b, ..]) => m.bin(e, bin, a, b),
            (Salu::Shift(bin), &[a, b, ..]) => {
                let k31 = m.i32(31);
                let b = m.bin(e, Bin::And, b, k31);
                m.bin(e, bin, a, b)
            }
            (Salu::ShiftAdd(n), &[a, b, ..]) => {
                let k = m.i32(n);
                let t = m.bin(e, Bin::Shl, a, k);
                m.bin(e, Bin::Add, t, b)
            }
            _ => return None,
        })
    }

    fn scalar_def(&self, v: Value) -> Option<(&'a crate::ir::Inst, usize)> {
        let p: &'a crate::ir::Program = self.x.p;
        let &b = self.def_block.get(&v)?;
        let inst = p.blocks[b].insts.iter().find(|i| i.writes.iter().any(|w| w.1 == v))?;
        let k = inst.writes.iter().position(|w| w.1 == v)?;
        matches!(inst.writes[k].0, Reg::S(c) if c != EXEC && c != EXEC + 1).then_some((inst, k))
    }

    fn is_mask_value(&self, v: Value) -> bool {
        self.x.st.masks.contains_key(&v) || self.x.st.highs.contains_key(&v) || self.x.st.scc_some.contains_key(&v)
    }

    #[cfg(test)]
    pub(super) fn unproven_word(&mut self, load: Site, word: V) -> V {
        if mode() != Mode::Unproven || self.x.res.waterfall.loads.contains(&load) || self.s.m.int_value(word).is_some() {
            return word;
        }
        self.s.flags |= flags::WAVE_OPS;
        let i32t = self.s.t.i32;
        self.s.op(self.cur, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[word])
    }
}

#[derive(Debug, Clone, Copy)]
enum Salu {
    Move,
    Bin(Bin),
    Shift(Bin),
    ShiftAdd(u32),
}

fn salu(name: &str, k: usize) -> Option<Salu> {
    Some(match (name, k) {
        ("s_mov_b64", 0 | 1) | ("s_mov_b32", 0) => Salu::Move,
        (_, 0) => match name {
            "s_add_u32" | "s_add_i32" => Salu::Bin(Bin::Add),
            "s_sub_u32" | "s_sub_i32" => Salu::Bin(Bin::Sub),
            "s_mul_i32" => Salu::Bin(Bin::Mul),
            "s_and_b32" => Salu::Bin(Bin::And),
            "s_or_b32" => Salu::Bin(Bin::Or),
            "s_xor_b32" => Salu::Bin(Bin::Xor),
            "s_lshl_b32" => Salu::Shift(Bin::Shl),
            "s_lshr_b32" => Salu::Shift(Bin::LShr),
            "s_ashr_i32" => Salu::Shift(Bin::AShr),
            "s_lshl1_add_u32" => Salu::ShiftAdd(1),
            "s_lshl2_add_u32" => Salu::ShiftAdd(2),
            "s_lshl3_add_u32" => Salu::ShiftAdd(3),
            "s_lshl4_add_u32" => Salu::ShiftAdd(4),
            _ => return None,
        },
        _ => return None,
    })
}
