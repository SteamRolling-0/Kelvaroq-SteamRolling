// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet};

use super::by_hash::{TileRole, WIDE_TILES, code_key};
use crate::gfx10::{self, Fields, Flow, Instruction, Operand};
use crate::wide_tiles::{fields, old_fields, old_word, word};

pub const FLAGS: [u32; 24] = [
    0x0001, 0x0003, 0x0005, 0x0009, 0x0011, 0x0021, 0x0041, 0x0081, 0x0101, 0x0201, 0x0401, 0x0801,
    0x1001, 0x2001, 0x4001, 0x8001, 0xFFFF, 0x2005, 0x7FFF, 0xAAAB, 0x5555, 0x0A41, 0x8E2D, 0x4C07,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    NotListed,
    Proven {
        role: TileRole,
        ranges: usize,
        inputs: u64,
    },
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Reg {
    S(u8),
    V(u8),
}

impl std::fmt::Display for Reg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reg::S(c) => write!(f, "s{c}"),
            Reg::V(r) => write!(f, "v{r}"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    regs: BTreeMap<Reg, u32>,
    scc: Option<bool>,
}

fn regs_of(op: &Operand) -> Vec<Reg> {
    match *op {
        Operand::Scalar { code, dwords } => {
            (0..dwords).map(|k| Reg::S(code.wrapping_add(k))).collect()
        }
        Operand::Vector { reg, dwords } => {
            (0..dwords).map(|k| Reg::V(reg.wrapping_add(k))).collect()
        }
        _ => Vec::new(),
    }
}

fn reads_writes(inst: &Instruction, wave64: bool) -> (Vec<Reg>, Vec<Reg>) {
    let name = inst.name().unwrap_or("");
    let stores = ["_store", "_atomic"].iter().any(|s| name.contains(s));
    let (mut r, mut w) = (Vec::new(), Vec::new());
    let mut read = |o: &Operand| r.extend(regs_of(o));
    match inst.fields(wave64) {
        Fields::Sop { dst, src, .. } => {
            src.iter().for_each(&mut read);
            if let Some(d) = dst {
                if name.starts_with("s_cmp") || name.starts_with("s_bitcmp") {
                    read(&d);
                } else {
                    w.extend(regs_of(&d));
                }
            }
        }
        Fields::Sopp { .. } => {}
        Fields::Exp { src, .. } => src.iter().flatten().for_each(&mut read),
        Fields::Vintrp { dst, src, .. } => {
            read(&src);
            w.extend(regs_of(&dst));
        }
        Fields::Smem {
            data,
            base,
            soffset,
            ..
        } => {
            read(&base);
            read(&soffset);
            if let Some(d) = data {
                if stores {
                    read(&d)
                } else {
                    w.extend(regs_of(&d))
                }
            }
        }
        Fields::Valu(v) => {
            v.src.iter().for_each(&mut read);
            if let Some(d) = v.dst {
                if name.starts_with("v_cmpx") || name.starts_with("v_cmp") {
                    w.extend(regs_of(&d));
                } else {
                    w.extend(regs_of(&d));
                    if v.sdwa.is_some_and(|s| s.dst_sel != 6 && s.dst_unused == 2)
                        || v.opsel & 8 != 0
                    {
                        r.extend(regs_of(&d));
                    }
                }
            }
            if let Some(c) = v.carry {
                w.extend(regs_of(&c));
            }
        }
        Fields::Ds {
            dst, addr, data, ..
        } => {
            addr.iter().for_each(&mut read);
            data.iter().for_each(&mut read);
            if let Some(d) = dst {
                w.extend(regs_of(&d));
            }
        }
        Fields::Buffer {
            data,
            addr,
            rsrc,
            soffset,
            ..
        } => {
            read(&addr);
            read(&rsrc);
            read(&soffset);
            if let Some(d) = data {
                if stores {
                    read(&d)
                } else {
                    w.extend(regs_of(&d))
                }
            }
        }
        Fields::Image {
            data,
            addr,
            rsrc,
            sampler,
            ..
        } => {
            addr.iter().for_each(&mut read);
            read(&rsrc);
            sampler.iter().for_each(&mut read);
            if stores {
                read(&data)
            } else {
                w.extend(regs_of(&data))
            }
        }
        Fields::Flat {
            dst,
            addr,
            data,
            saddr,
            ..
        } => {
            addr.iter()
                .chain(data.iter())
                .chain(saddr.iter())
                .for_each(&mut read);
            if let Some(d) = dst {
                w.extend(regs_of(&d));
            }
        }
    }
    (r, w)
}

fn value(s: &State, op: &Operand) -> Option<u32> {
    match *op {
        Operand::Scalar { dwords: 1, code } => s.regs.get(&Reg::S(code)).copied(),
        Operand::Vector { dwords: 1, reg } => s.regs.get(&Reg::V(reg)).copied(),
        Operand::Const(c @ 128..=192) => Some(u32::from(c - 128)),
        Operand::Const(c @ 193..=208) => Some((-(i32::from(c) - 192)) as u32),
        Operand::Literal(v) => Some(v),
        _ => None,
    }
}

fn dst_reg(op: &Option<Operand>) -> Option<Reg> {
    match op {
        Some(Operand::Scalar { code, dwords: 1 }) => Some(Reg::S(*code)),
        Some(Operand::Vector { reg, dwords: 1 }) => Some(Reg::V(*reg)),
        _ => None,
    }
}

fn sdwa_sel(v: u32, sel: u8, sext: bool) -> Option<u32> {
    if sext {
        return None;
    }
    Some(match sel {
        0..=3 => (v >> (8 * u32::from(sel))) & 0xFF,
        4 | 5 => (v >> (16 * u32::from(sel - 4))) & 0xFFFF,
        6 => v,
        _ => return None,
    })
}

fn step(inst: &Instruction, s: &mut State, wave64: bool) -> Result<(), String> {
    let name = inst.name().unwrap_or("?");
    let at = inst.offset;
    let bad = |what: &str| format!("{at:#x} {name}: {what}");
    match inst.fields(wave64) {
        Fields::Sopp { .. } if name == "s_nop" => Ok(()),
        Fields::Sop {
            dst,
            src,
            imm: None,
        } => {
            let get = |k: usize| {
                src.get(k)
                    .and_then(|o| value(s, o))
                    .ok_or_else(|| bad("a source not set"))
            };
            let d = dst_reg(&dst).ok_or_else(|| bad("a destination not modelled"))?;
            let (v, scc) = match name {
                "s_mov_b32" => (get(0)?, None),
                "s_bfe_u32" => {
                    let (x, f) = (get(0)?, get(1)?);
                    let (off, width) = (f & 31, (f >> 16) & 0x7F);
                    let mask = if width >= 32 {
                        u32::MAX
                    } else {
                        (1u32 << width) - 1
                    };
                    let v = (x >> off) & mask;
                    (v, Some(v != 0))
                }
                "s_lshr_b32" => {
                    let v = get(0)? >> (get(1)? & 31);
                    (v, Some(v != 0))
                }
                "s_lshl_b32" => {
                    let v = get(0)? << (get(1)? & 31);
                    (v, Some(v != 0))
                }
                "s_or_b32" => {
                    let v = get(0)? | get(1)?;
                    (v, Some(v != 0))
                }
                _ => return Err(bad("not modelled")),
            };
            s.regs.insert(d, v);
            if scc.is_some() {
                s.scc = scc;
            }
            Ok(())
        }
        Fields::Valu(v) => {
            if v.neg | v.abs | v.opsel | v.neg_hi != 0
                || v.clamp
                || v.omod != 0
                || v.dpp.is_some()
                || v.carry.is_some()
            {
                return Err(bad("modifiers not modelled"));
            }
            let mut src = Vec::with_capacity(v.src.len());
            for (k, o) in v.src.iter().enumerate() {
                let x = value(s, o).ok_or_else(|| bad("a source not set"))?;
                let x = match v.sdwa {
                    Some(sd) if k < 2 => sdwa_sel(x, sd.src_sel[k], (sd.sext >> k) & 1 != 0)
                        .ok_or_else(|| bad("SDWA"))?,
                    _ => x,
                };
                src.push(x);
            }
            if v.sdwa.is_some_and(|sd| sd.dst_sel != 6) {
                return Err(bad("an SDWA destination not modelled"));
            }
            let g = |k: usize| src.get(k).copied().ok_or_else(|| bad("a source missing"));
            let d = dst_reg(&v.dst)
                .filter(|r| matches!(r, Reg::V(_)))
                .ok_or_else(|| bad("a destination not modelled"))?;
            let r = match name {
                "v_mov_b32" => g(0)?,
                "v_bfe_u32" => {
                    let (x, off, width) = (g(0)?, g(1)? & 31, g(2)? & 31);
                    if width == 0 {
                        0
                    } else {
                        (x >> off) & (u32::MAX >> (32 - width))
                    }
                }
                "v_lshrrev_b32" => g(1)? >> (g(0)? & 31),
                "v_lshlrev_b32" => g(1)? << (g(0)? & 31),
                "v_and_b32" => g(0)? & g(1)?,
                "v_or_b32" => g(0)? | g(1)?,
                "v_add_nc_u32" => g(0)?.wrapping_add(g(1)?),
                "v_lshl_or_b32" => (g(0)? << (g(1)? & 31)) | g(2)?,
                "v_lshl_add_u32" => (g(0)? << (g(1)? & 31)).wrapping_add(g(2)?),
                "v_or3_b32" => g(0)? | g(1)? | g(2)?,
                _ => return Err(bad("not modelled")),
            };
            s.regs.insert(d, r);
            Ok(())
        }
        _ => Err(bad("not modelled")),
    }
}

fn run(insts: &[&Instruction], start: &State, wave64: bool) -> Result<State, String> {
    let mut s = start.clone();
    for i in insts {
        step(i, &mut s, wave64)?;
    }
    Ok(s)
}

fn patched(code: &[u8], entries: &[&super::by_hash::Code]) -> Vec<u8> {
    let mut out = code.to_vec();
    for e in entries {
        let words = e
            .words
            .iter()
            .copied()
            .chain(std::iter::repeat(0xBF80_0000));
        for (at, w) in (e.from..e.to).step_by(4).zip(words) {
            out[at..at + 4].copy_from_slice(&w.to_le_bytes());
        }
    }
    out
}

fn range(
    map: &BTreeMap<usize, Instruction>,
    from: usize,
    to: usize,
) -> Result<Vec<&Instruction>, String> {
    let v: Vec<&Instruction> = map.range(from..to).map(|(_, i)| i).collect();
    let end = v.last().map(|i| i.offset + 4 * i.words.len());
    if v.first().map(|i| i.offset) != Some(from) || end != Some(to) {
        return Err(format!(
            "the range {from:#x}..{to:#x} is not whole instructions"
        ));
    }
    Ok(v)
}

fn inputs(insts: &[&Instruction], wave64: bool) -> BTreeSet<Reg> {
    let mut set = BTreeSet::new();
    let mut written = BTreeSet::new();
    for i in insts {
        let (r, w) = reads_writes(i, wave64);
        set.extend(r.into_iter().filter(|x| !written.contains(x)));
        written.extend(w);
    }
    set
}

struct Read;

impl Read {
    fn constant(
        map: &BTreeMap<usize, Instruction>,
        at: usize,
        code: u8,
        wave64: bool,
    ) -> Option<u32> {
        for (_, i) in map.range(..at).rev().take(64) {
            let name = i.name().unwrap_or("");
            if matches!(i.encoding, gfx10::Encoding::Sopp) && name.contains("branch") {
                return None;
            }
            let (_, w) = reads_writes(i, wave64);
            if w.contains(&Reg::S(code)) {
                return match (name, i.fields(wave64)) {
                    ("s_mov_b32", Fields::Sop { src, .. }) => match src.first() {
                        Some(Operand::Const(c @ 128..=192)) => Some(u32::from(c - 128)),
                        Some(Operand::Literal(v)) => Some(*v),
                        _ => None,
                    },
                    ("s_movk_i32", Fields::Sop { imm: Some(k), .. }) => {
                        Some(k as i16 as i32 as u32)
                    }
                    _ => None,
                };
            }
        }
        None
    }

    fn same(
        map: &BTreeMap<usize, Instruction>,
        inst: &Instruction,
        held: Reg,
        wave64: bool,
    ) -> bool {
        let name = inst.name().unwrap_or("");
        let Fields::Valu(v) = inst.fields(wave64) else {
            return false;
        };
        let Some(sd) = v.sdwa else { return false };
        if !matches!(name, "v_and_b32" | "v_lshrrev_b32") || v.src.len() != 2 {
            return false;
        }
        let Reg::V(w) = held else { return false };
        if v.src[1] != (Operand::Vector { reg: w, dwords: 1 }) || sd.src_sel[1] != 5 || sd.sext != 0
        {
            return false;
        }
        let Some(Operand::Scalar { code, dwords: 1 }) = v.src.first().copied() else {
            return false;
        };
        let Some(k) = Self::constant(map, inst.offset, code, wave64) else {
            return false;
        };
        let f = |x: u32| match name {
            "v_and_b32" => k & (x >> 16),
            _ => (x >> 16) >> (k & 31),
        };
        (0..256).all(|x| {
            (0..256).step_by(5).all(|y| {
                FLAGS
                    .iter()
                    .all(|&fl| f(old_word(x, y, fl)) == f(word(x, y, fl)))
            })
        })
    }
}

fn dead_after(
    places: &Places<'_>,
    from: usize,
    regs: &BTreeSet<Reg>,
    word: Option<Reg>,
    wave64: bool,
) -> Result<(), String> {
    let (map, len) = (places.old, places.len);
    for &reg in regs {
        let mut seen = BTreeSet::new();
        let mut todo = vec![from];
        while let Some(at) = todo.pop() {
            if !seen.insert(at) {
                continue;
            }
            let Some(inst) = map.get(&at) else {
                return Err(format!("{reg}: no instruction at {at:#x}"));
            };
            let name = inst.name().unwrap_or("");
            if name.starts_with("v_movrel") || name.starts_with("s_movrel") {
                return Err(format!(
                    "{reg}: {at:#x} {name} reaches registers its operands do not name"
                ));
            }
            let inside = places.spans.iter().any(|&(f, t)| (f..t).contains(&at));
            let (r, w) = reads_writes(inst, wave64);
            if r.contains(&reg)
                && !inside
                && !(Some(reg) == word && Read::same(map, inst, reg, wave64))
            {
                return Err(format!(
                    "{reg} read at {at:#x} ({name}) before it is written"
                ));
            }
            if w.contains(&reg) {
                continue;
            }
            let next = at + 4 * inst.words.len();
            match gfx10::control(inst, len, |p| map.range(..p).next_back().map(|(_, i)| i)) {
                Ok(Flow::Next) => todo.push(next),
                Ok(Flow::Stop) => {}
                Ok(Flow::Jump(t)) => todo.push(t),
                Ok(Flow::Branch(t)) => {
                    todo.push(t);
                    todo.push(next);
                }
                Err(e) => return Err(format!("{reg}: {e}")),
            }
        }
    }
    Ok(())
}

const LISTS: i32 = 0x780;

pub fn role_by_code(code: &[u8], wave64: bool) -> Option<TileRole> {
    let insts = gfx10::decode(code).ok()?;
    let mut lists: BTreeSet<Reg> = BTreeSet::new();
    for (k, i) in insts.iter().enumerate() {
        let name = i.name().unwrap_or("");
        match i.fields(wave64) {
            Fields::Smem {
                data: Some(d),
                base: Operand::Scalar { code: 4, dwords: 2 },
                offset,
                ..
            } if name == "s_load_dwordx4" && offset == LISTS => {
                lists.extend(regs_of(&d));
            }
            Fields::Buffer {
                data: Some(d),
                rsrc,
                ..
            } if !regs_of(&rsrc).is_empty() && regs_of(&rsrc).iter().all(|r| lists.contains(r)) => {
                if name == "buffer_load_format_x"
                    && decodes_y(&insts[k + 1..], &regs_of(&d), wave64)
                {
                    return Some(TileRole::Reader);
                }
                if name == "buffer_store_format_xyzw"
                    && packs(&insts[..k], regs_of(&d).first().copied(), wave64)
                {
                    return Some(TileRole::Writer);
                }
            }
            _ => {
                let (_, w) = reads_writes(i, wave64);
                for r in w {
                    lists.remove(&r);
                }
            }
        }
    }
    None
}

fn decodes_y(after: &[Instruction], word: &[Reg], wave64: bool) -> bool {
    let mut held: BTreeSet<Reg> = word.iter().copied().collect();
    for i in after.iter().take(48) {
        let name = i.name().unwrap_or("");
        let (r, w) = reads_writes(i, wave64);
        let reads = r.iter().any(|x| held.contains(x));
        match (name, i.fields(wave64)) {
            ("s_bfe_u32", Fields::Sop { src, .. })
                if reads && src.get(1) == Some(&Operand::Literal(0x0008_0008)) =>
            {
                return true;
            }
            ("v_bfe_u32", Fields::Valu(v))
                if reads
                    && v.src.get(1) == Some(&Operand::Const(0x88))
                    && v.src.get(2) == Some(&Operand::Const(0x88)) =>
            {
                return true;
            }
            ("v_readfirstlane_b32", _) if reads => held.extend(w),
            _ => {
                for x in w {
                    held.remove(&x);
                }
            }
        }
    }
    false
}

fn packs(before: &[Instruction], stored: Option<Reg>, wave64: bool) -> bool {
    let Some(stored) = stored else { return false };
    let shifted = |by: u8, reg: Reg| {
        before.iter().rev().take(96).any(|i| {
            i.name() == Some("v_lshlrev_b32")
                && matches!(i.fields(wave64), Fields::Valu(v) if v.src.first() == Some(&Operand::Const(0x80 + by)) && dst_reg(&v.dst) == Some(reg))
        })
    };
    before.iter().rev().take(96).any(|i| {
        let Fields::Valu(v) = i.fields(wave64) else {
            return false;
        };
        i.name() == Some("v_or3_b32")
            && dst_reg(&v.dst) == Some(stored)
            && v.src.iter().flat_map(regs_of).any(|r| shifted(8, r))
            && v.src.iter().flat_map(regs_of).any(|r| shifted(16, r))
    })
}

const EVERY_Y: std::ops::Range<u32> = 0..256;

pub fn check(code: &[u8], wave64: bool) -> Outcome {
    let (len, fnv) = (code.len(), code_key(code));
    let entries: Vec<_> = WIDE_TILES
        .iter()
        .filter(|t| t.code.len == len && t.code.fnv == fnv)
        .collect();
    let Some(role) = entries.first().map(|t| t.role) else {
        return Outcome::NotListed;
    };
    if entries.iter().any(|t| t.role != role) {
        return Outcome::Failed("patches of both roles name the program".into());
    }
    let ys: Vec<u32> = EVERY_Y.collect();
    match prove(
        code,
        wave64,
        role,
        &entries.iter().map(|t| &t.code).collect::<Vec<_>>(),
        &ys,
    ) {
        Ok(inputs) => Outcome::Proven {
            role,
            ranges: entries.len(),
            inputs,
        },
        Err(why) => Outcome::Failed(why),
    }
}

pub(crate) fn prove(
    code: &[u8],
    wave64: bool,
    role: TileRole,
    entries: &[&super::by_hash::Code],
    ys: &[u32],
) -> Result<u64, String> {
    let old: BTreeMap<usize, Instruction> = gfx10::decode(code)
        .map_err(|e| format!("the code: {e}"))?
        .into_iter()
        .map(|i| (i.offset, i))
        .collect();
    let new_code = patched(code, entries);
    let new: BTreeMap<usize, Instruction> = gfx10::decode(&new_code)
        .map_err(|e| format!("the patched code: {e}"))?
        .into_iter()
        .map(|i| (i.offset, i))
        .collect();
    let mut spans: Vec<(usize, usize)> = entries.iter().map(|e| (e.from, e.to)).collect();
    spans.sort_unstable();
    let mut ranges = Vec::new();
    for &(f, t) in &spans {
        let (a, b) = (range(&old, f, t)?, range(&new, f, t)?);
        ranges.push((a, b));
    }
    let last = spans.last().map_or(0, |s| s.1);
    let at = Places {
        old: &old,
        len: code.len(),
        spans: &spans,
        last,
    };
    match role {
        TileRole::Reader => prove_reader(&at, &ranges, ys, wave64),
        TileRole::Writer => prove_writer(&at, &ranges, ys, wave64),
    }
}

struct Places<'a> {
    old: &'a BTreeMap<usize, Instruction>,
    len: usize,
    spans: &'a [(usize, usize)],
    last: usize,
}

type Ranges<'a> = [(Vec<&'a Instruction>, Vec<&'a Instruction>)];

fn prove_reader(
    at: &Places<'_>,
    ranges: &Ranges<'_>,
    ys: &[u32],
    wave64: bool,
) -> Result<u64, String> {
    let mut word = None;
    let mut written = BTreeSet::new();
    for (a, b) in ranges {
        for i in a.iter().chain(b.iter()) {
            written.extend(reads_writes(i, wave64).1);
        }
        let (ia, ib) = (inputs(a, wave64), inputs(b, wave64));
        if ia.len() != 1 || !ib.is_subset(&ia) {
            return Err(format!(
                "a range reads {} registers, not the word alone",
                ia.len()
            ));
        }
        let w = *ia.iter().next().expect("one");
        if word.is_some_and(|x| x != w) {
            return Err("the ranges read different words".into());
        }
        word = Some(w);
    }
    let word = word.ok_or("no range")?;
    let input_only = |s: &mut State| {
        if !written.contains(&word) {
            s.regs.remove(&word);
        }
    };
    let mut n = 0u64;
    for &y in ys {
        for &f in &FLAGS {
            let mut below: Vec<Vec<State>> = Vec::with_capacity(256);
            for x in 0..512 {
                let mut outs = Vec::new();
                for (a, b) in ranges {
                    let sb = run(
                        b,
                        &State {
                            regs: [(word, crate::wide_tiles::word(x, y, f))].into(),
                            scc: None,
                        },
                        wave64,
                    )?;
                    if x < 256 {
                        let sa = run(
                            a,
                            &State {
                                regs: [(word, old_word(x, y, f))].into(),
                                scc: None,
                            },
                            wave64,
                        )?;
                        let (mut ka, mut kb) = (sa.clone(), sb.clone());
                        input_only(&mut ka);
                        input_only(&mut kb);
                        if ka != kb {
                            return Err(format!(
                                "tile ({x}, {y}), flags {f:#x}: the range at {:#x} leaves {ka:?} in the title's form, {kb:?} patched",
                                a[0].offset
                            ));
                        }
                    }
                    n += 1;
                    outs.push(sb);
                }
                if x >= 256 {
                    let low = &below[(x - 256) as usize];
                    for (hi, lo) in outs.iter().zip(low) {
                        let differ: Vec<(Reg, u32, u32)> = hi
                            .regs
                            .iter()
                            .filter(|(r, _)| **r != word || written.contains(&word))
                            .filter_map(|(r, v)| {
                                lo.regs.get(r).filter(|l| *l != v).map(|l| (*r, *l, *v))
                            })
                            .collect();
                        let ok = hi.scc == lo.scc
                            && (differ.is_empty()
                                || differ.len() == 1
                                    && [256u32, 4096]
                                        .contains(&differ[0].2.wrapping_sub(differ[0].1)));
                        if !ok {
                            return Err(format!(
                                "tile ({x}, {y}), flags {f:#x}: against tile ({}, {y}): {differ:?}",
                                x - 256
                            ));
                        }
                    }
                } else {
                    below.push(outs);
                }
            }
        }
    }
    let first = at.spans[0].0;
    let mut regs: BTreeSet<Reg> = [word].into();
    let (vector, copied) = match word {
        Reg::V(_) => (word, None),
        Reg::S(c) => {
            let (k, i) = at
                .old
                .range(..first)
                .rev()
                .take(16)
                .find(|(_, i)| {
                    i.name() == Some("v_readfirstlane_b32")
                        && reads_writes(i, wave64).1 == [Reg::S(c)]
                })
                .ok_or("no v_readfirstlane_b32 of the word before the range")?;
            let v = *reads_writes(i, wave64)
                .0
                .first()
                .ok_or("v_readfirstlane_b32 reads nothing")?;
            regs.insert(v);
            (v, Some(*k))
        }
    };
    let load = at
        .old
        .range(..copied.unwrap_or(first))
        .rev()
        .take(32)
        .find(|(_, i)| reads_writes(i, wave64).1.contains(&vector))
        .map(|(&k, _)| k)
        .ok_or("no load of the word before its decode")?;
    for (&k, i) in at.old.range(load + 1..first) {
        let r = reads_writes(i, wave64).0;
        if Some(k) != copied && (r.contains(&vector) || r.contains(&word)) {
            return Err(format!("the word read at {k:#x}, before its decode"));
        }
    }
    dead_after(at, first, &regs, Some(word), wave64)?;
    Ok(n)
}

fn prove_writer(
    at: &Places<'_>,
    ranges: &Ranges<'_>,
    ys: &[u32],
    wave64: bool,
) -> Result<u64, String> {
    let [(a, b)] = ranges else {
        return Err("a writer has one range".into());
    };
    let shift_of = |by: u32| {
        a.iter().find_map(|i| match (i.name(), i.fields(wave64)) {
            (Some("v_lshlrev_b32"), Fields::Valu(v))
                if value(&State::default(), &v.src[0]) == Some(by) =>
            {
                dst_reg(&v.dst)
            }
            _ => None,
        })
    };
    let (Some(yr), Some(fr)) = (shift_of(8), shift_of(16)) else {
        return Err("no shift of y by 8 and of the flags by 16".into());
    };
    let or3 = a
        .iter()
        .find(|i| i.name() == Some("v_or3_b32"))
        .ok_or("no v_or3_b32")?;
    let Fields::Valu(v) = or3.fields(wave64) else {
        return Err("v_or3_b32".into());
    };
    let out = dst_reg(&v.dst).ok_or("v_or3_b32's destination")?;
    let xr = v
        .src
        .iter()
        .flat_map(regs_of)
        .find(|r| *r != yr && *r != fr)
        .ok_or("no x")?;
    let ins = inputs(a, wave64);
    if ins != BTreeSet::from([xr, yr, fr]) || !inputs(b, wave64).is_subset(&ins) {
        return Err(format!("the packing reads {ins:?}"));
    }
    let mut n = 0u64;
    let mut scratch = BTreeSet::new();
    for &y in ys {
        for &f in FLAGS.iter().chain(&[0x0002_0001, 0xFFFF_FFFF, 0x8001_4001]) {
            for x in 0..512 {
                let start = State {
                    regs: [(xr, x), (yr, y), (fr, f)].into(),
                    scc: None,
                };
                let sb = run(b, &start, wave64)?;
                let got = *sb.regs.get(&out).ok_or("no word packed")?;
                if fields(got) != (x, y, (f & 0xFFFF) | 1) || got != word(x, y, f & 0xFFFF) {
                    return Err(format!("tile ({x}, {y}), flags {f:#x}: packed {got:#x}"));
                }
                if x < 256 {
                    let sa = run(a, &start, wave64)?;
                    let old_got = *sa.regs.get(&out).ok_or("no word packed")?;
                    if old_fields(old_got) != fields(got) || sa.scc != sb.scc {
                        return Err(format!(
                            "tile ({x}, {y}), flags {f:#x}: {old_got:#x} in the title's form, {got:#x}"
                        ));
                    }
                    for (r, v) in &sb.regs {
                        if *r != out && sa.regs.get(r) != Some(v) {
                            scratch.insert(*r);
                        }
                    }
                    for r in sa.regs.keys() {
                        if *r != out && !sb.regs.contains_key(r) {
                            scratch.insert(*r);
                        }
                    }
                }
                n += 1;
            }
        }
    }
    dead_after(at, at.last, &scratch, None, wave64)?;
    Ok(n)
}
