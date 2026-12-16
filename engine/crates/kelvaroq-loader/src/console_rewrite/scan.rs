// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use iced_x86::{
    Code, Decoder, DecoderOptions, FlowControl, Instruction, OpKind, Register, RflagsBits,
};

const ARITH_FLAGS: u32 = RflagsBits::OF
    | RflagsBits::SF
    | RflagsBits::ZF
    | RflagsBits::AF
    | RflagsBits::CF
    | RflagsBits::PF;
const HANDLERS: u8 = 1 | 2;
const UNW_FLAG_CHAININFO: u8 = 4;
const JMP_LEN: u32 = 5;

pub(crate) struct Section<'a> {
    pub rva: u32,
    pub bytes: &'a [u8],
    pub execute: bool,
}

pub(crate) struct Image<'a> {
    pub base: u64,
    pub sections: Vec<Section<'a>>,
    pub functions: Vec<(u32, u32, u32)>,
    pub absolute: Vec<u32>,
}

impl<'a> Image<'a> {
    fn section(&self, rva: u32) -> Option<&Section<'a>> {
        self.sections
            .iter()
            .find(|s| s.rva <= rva && u64::from(rva) < u64::from(s.rva) + s.bytes.len() as u64)
    }

    pub fn bytes(&self, rva: u32, len: usize) -> Option<&'a [u8]> {
        let s = self.section(rva)?;
        let at = (rva - s.rva) as usize;
        s.bytes.get(at..at.checked_add(len)?)
    }

    pub fn bytes_upto(&self, rva: u32, len: usize) -> &'a [u8] {
        let Some(s) = self.section(rva) else {
            return &[];
        };
        let at = (rva - s.rva) as usize;
        let end = at.saturating_add(len).min(s.bytes.len());
        s.bytes.get(at..end).unwrap_or(&[])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    InsertqImmediate {
        dst: u8,
        src: u8,
        len: u8,
        index: u8,
    },
    InsertqRegister {
        dst: u8,
        src: u8,
    },
    Clzero {
        addr32: bool,
    },
    Monitorx {
        addr32: bool,
    },
    Mwaitx,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Insertq,
    Clzero,
    Wait,
}

impl Kind {
    pub fn class(self) -> Class {
        match self {
            Kind::InsertqImmediate { .. } | Kind::InsertqRegister { .. } => Class::Insertq,
            Kind::Clzero { .. } => Class::Clzero,
            Kind::Monitorx { .. } | Kind::Mwaitx => Class::Wait,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::InsertqImmediate { .. } | Kind::InsertqRegister { .. } => "insertq",
            Kind::Clzero { .. } => "clzero",
            Kind::Monitorx { .. } => "monitorx",
            Kind::Mwaitx => "mwaitx",
        }
    }
}

pub(crate) struct CodeRun {
    pub start: u32,
    pub unwind: Option<u32>,
    pub code: Vec<Instruction>,
}

impl CodeRun {
    pub fn at(&self, rva: u32) -> Option<usize> {
        self.code
            .binary_search_by_key(&u64::from(rva), Instruction::ip)
            .ok()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Site {
    pub rva: u32,
    pub len: u32,
    pub kind: Kind,
    pub region: usize,
}

pub(crate) struct Scan {
    pub sites: Vec<Site>,
    pub regions: Vec<CodeRun>,
}

fn decode_at(image: &Image<'_>, rva: u32) -> Option<Instruction> {
    let bytes = image.bytes_upto(rva, 15);
    let mut decoder = Decoder::with_ip(64, bytes, u64::from(rva), DecoderOptions::NONE);
    let ins = decoder.decode();
    (!ins.is_invalid()).then_some(ins)
}

fn xmm(reg: Register) -> Option<u8> {
    (reg.is_xmm() && reg.number() < 16).then(|| reg.number() as u8)
}

fn classify_insn(ins: &Instruction) -> Option<Kind> {
    let regs = || Some((xmm(ins.op0_register())?, xmm(ins.op1_register())?));
    Some(match ins.code() {
        Code::Insertq_xmm_xmm_imm8_imm8 => {
            let (dst, src) = regs()?;
            Kind::InsertqImmediate {
                dst,
                src,
                len: ins.immediate8(),
                index: ins.immediate8_2nd(),
            }
        }
        Code::Insertq_xmm_xmm => {
            let (dst, src) = regs()?;
            Kind::InsertqRegister { dst, src }
        }
        Code::Clzeroq => Kind::Clzero { addr32: false },
        Code::Clzerod => Kind::Clzero { addr32: true },
        Code::Monitorxq => Kind::Monitorx { addr32: false },
        Code::Monitorxd => Kind::Monitorx { addr32: true },
        Code::Mwaitx => Kind::Mwaitx,
        _ => return None,
    })
}

fn bounds(image: &Image<'_>, s: &Section<'_>, rva: u32) -> (u32, u32, Option<u32>) {
    let section_end = s.rva + s.bytes.len() as u32;
    let after = image.functions.partition_point(|f| f.0 <= rva);
    if let Some(&(begin, end, unwind)) = after.checked_sub(1).and_then(|i| image.functions.get(i))
        && rva < end
    {
        return (begin, end.min(section_end), Some(unwind));
    }
    let start = after
        .checked_sub(1)
        .and_then(|i| image.functions.get(i))
        .map_or(s.rva, |f| f.1)
        .max(s.rva);
    let end = image
        .functions
        .get(after)
        .map_or(section_end, |f| f.0)
        .min(section_end);
    (start, end, None)
}

fn decode_region(image: &Image<'_>, start: u32, end: u32, unwind: Option<u32>) -> CodeRun {
    let bytes = image.bytes_upto(start, (end - start) as usize);
    let mut decoder = Decoder::with_ip(64, bytes, u64::from(start), DecoderOptions::NONE);
    let mut code = Vec::new();
    let mut ins = Instruction::default();
    while decoder.can_decode() {
        decoder.decode_out(&mut ins);
        code.push(ins);
    }
    CodeRun {
        start,
        unwind,
        code,
    }
}

fn find_candidates(bytes: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let n = bytes.len();
    for p in 0..n.saturating_sub(2) {
        if bytes[p] != 0x0F {
            continue;
        }
        match bytes[p + 1] {
            0x01 if matches!(bytes[p + 2], 0xFA..=0xFC) => {
                out.push(p);
                if p >= 1 && bytes[p - 1] == 0x67 {
                    out.push(p - 1);
                }
            }
            0x78 | 0x79 => {
                if p >= 1 && bytes[p - 1] == 0xF2 {
                    out.push(p - 1);
                }
                if p >= 2 && bytes[p - 2] == 0xF2 && (0x40..=0x4F).contains(&bytes[p - 1]) {
                    out.push(p - 2);
                }
            }
            _ => {}
        }
    }
    out
}

pub(crate) fn find_sites(image: &Image<'_>) -> Scan {
    let mut scan = Scan {
        sites: Vec::new(),
        regions: Vec::new(),
    };
    for s in image.sections.iter().filter(|s| s.execute) {
        for p in find_candidates(s.bytes) {
            let rva = s.rva + p as u32;
            let Some(kind) = decode_at(image, rva).as_ref().and_then(classify_insn) else {
                continue;
            };
            let (start, end, unwind) = bounds(image, s, rva);
            let region = match scan.regions.iter().position(|r| r.start == start) {
                Some(i) => i,
                None => {
                    scan.regions.push(decode_region(image, start, end, unwind));
                    scan.regions.len() - 1
                }
            };
            let r = &scan.regions[region];
            let Some(ins) = r.at(rva).map(|i| r.code[i]) else {
                continue;
            };
            if classify_insn(&ins) != Some(kind) || scan.sites.iter().any(|x| x.rva == rva) {
                continue;
            }
            scan.sites.push(Site {
                rva,
                len: ins.len() as u32,
                kind,
                region,
            });
        }
    }
    scan.sites.sort_by_key(|x| x.rva);
    scan
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Plan {
    Own,
    Loop {
        limit: u8,
        end: u32,
    },
    Moved {
        moved: Vec<u32>,
        end: u32,
        keep_flags: bool,
    },
    Nop,
}

impl Plan {
    pub fn end(&self, site: &Site) -> u32 {
        match self {
            Plan::Own | Plan::Nop => site.rva + site.len,
            Plan::Loop { end, .. } | Plan::Moved { end, .. } => *end,
        }
    }

    pub fn inner(&self, site: &Site, region: &CodeRun) -> Vec<u32> {
        match self {
            Plan::Own | Plan::Nop => Vec::new(),
            Plan::Loop { end, .. } => {
                let mut out = Vec::new();
                let mut i = region.at(site.rva).map_or(region.code.len(), |i| i + 1);
                while let Some(ins) = region.code.get(i).filter(|x| x.ip() < u64::from(*end)) {
                    out.push(ins.ip() as u32);
                    i += 1;
                }
                out
            }
            Plan::Moved { moved, .. } => moved.clone(),
        }
    }
}

fn match_zero_loop(region: &CodeRun, i: usize, site: u32) -> Option<(u8, u32)> {
    let [add, cmp, jb] = region.code.get(i + 1..i + 4)? else {
        return None;
    };
    let adds = matches!(
        add.code(),
        Code::Add_rm64_imm8 | Code::Add_rm64_imm32 | Code::Add_RAX_imm32
    ) && add.op0_kind() == OpKind::Register
        && add.op0_register() == Register::RAX
        && add.try_immediate(1).is_ok_and(|v| v == 64);
    let compares = matches!(cmp.code(), Code::Cmp_rm64_r64 | Code::Cmp_r64_rm64)
        && cmp.op0_kind() == OpKind::Register
        && cmp.op1_kind() == OpKind::Register
        && cmp.op0_register() == Register::RAX
        && cmp.op1_register().is_gpr64()
        && !matches!(cmp.op1_register(), Register::RAX | Register::RSP);
    let loops = matches!(jb.code(), Code::Jb_rel8_64 | Code::Jb_rel32_64)
        && jb.near_branch_target() == u64::from(site);
    (adds && compares && loops).then(|| (cmp.op1_register().number() as u8, jb.next_ip() as u32))
}

fn movable(ins: &Instruction) -> bool {
    match ins.flow_control() {
        FlowControl::Next => !ins.is_invalid(),
        FlowControl::ConditionalBranch => ins.is_jcc_short_or_near(),
        FlowControl::UnconditionalBranch => ins.code().is_jmp_short_or_near(),
        _ => false,
    }
}

pub(crate) fn plan_site(scan: &Scan, site: &Site, nop_monitor: bool) -> Result<Plan, &'static str> {
    let region = &scan.regions[site.region];
    let i = region.at(site.rva).ok_or("not decoded")?;
    match site.kind {
        Kind::InsertqImmediate { .. } | Kind::InsertqRegister { .. } if site.len >= JMP_LEN => {
            return Ok(Plan::Own);
        }
        Kind::Monitorx { .. } if nop_monitor => return Ok(Plan::Nop),
        Kind::Clzero { addr32: false } => {
            if let Some((limit, end)) = match_zero_loop(region, i, site.rva) {
                return Ok(Plan::Loop { limit, end });
            }
        }
        _ => {}
    }
    let mut moved = Vec::new();
    let mut end = site.rva + site.len;
    let mut next = i + 1;
    while end - site.rva < JMP_LEN {
        let ins = region
            .code
            .get(next)
            .filter(|x| x.ip() == u64::from(end))
            .ok_or("the code ends before the jump does")?;
        if scan.sites.iter().any(|x| u64::from(x.rva) == ins.ip()) {
            return Err("another site follows");
        }
        if !movable(ins) {
            return Err("the next instruction cannot move (a call, a return, a computed jump)");
        }
        if ins.flow_control() != FlowControl::Next
            && ins.next_ip() - u64::from(site.rva) < u64::from(JMP_LEN)
        {
            return Err("a branch before the jump's end");
        }
        moved.push(ins.ip() as u32);
        end = ins.next_ip() as u32;
        next += 1;
    }
    let keep_flags = match site.kind {
        Kind::Clzero { .. } => !region.code.get(i + 1).is_some_and(|n| {
            n.rflags_read() & ARITH_FLAGS == 0 && n.rflags_modified() & ARITH_FLAGS == ARITH_FLAGS
        }),
        _ => false,
    };
    Ok(Plan::Moved {
        moved,
        end,
        keep_flags,
    })
}

fn function_of(region: &CodeRun, i: usize) -> &[Instruction] {
    if region.unwind.is_some() {
        return &region.code;
    }
    let pad = |x: &Instruction| x.code() == Code::Int3;
    let start = region.code[..i].iter().rposition(pad).map_or(0, |p| p + 1);
    let end = region.code[i..]
        .iter()
        .position(pad)
        .map_or(region.code.len(), |p| i + p);
    &region.code[start..end]
}

pub(crate) fn region_movable(
    image: &Image<'_>,
    region: &CodeRun,
    site: u32,
) -> Result<(), &'static str> {
    let i = region.at(site).ok_or("not decoded")?;
    if function_of(region, i)
        .iter()
        .any(|x| x.flow_control() == FlowControl::IndirectBranch)
    {
        return Err("the function has a computed jump");
    }
    let mut unwind = region.unwind;
    for _ in 0..32 {
        let Some(at) = unwind else { return Ok(()) };
        let Some(&[head, _, count, _]) = image.bytes(at, 4).and_then(|b| b.first_chunk::<4>())
        else {
            return Err("the function's unwind info cannot be read");
        };
        let flags = head >> 3;
        if flags & HANDLERS != 0 {
            return Err("the function has an exception handler");
        }
        if flags & UNW_FLAG_CHAININFO == 0 {
            return Ok(());
        }
        let codes = u32::from(count).next_multiple_of(2) * 2;
        unwind = image
            .bytes(at + 4 + codes + 8, 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    }
    Err("the function's unwind chain is too long")
}

pub(crate) fn find_entered(image: &Image<'_>, inner: &[u32]) -> Vec<u32> {
    let Some((&low, &high)) = inner.first().zip(inner.last()) else {
        return Vec::new();
    };
    let hit = |t: i64| -> Option<u32> {
        let t = u32::try_from(t).ok()?;
        (low <= t && t <= high && inner.binary_search(&t).is_ok()).then_some(t)
    };
    let mut out = Vec::new();
    for s in &image.sections {
        let b = s.bytes;
        let base = i64::from(s.rva);
        if s.execute {
            for p in 0..b.len().saturating_sub(1) {
                let at = base + p as i64;
                let target = match b[p] {
                    0x70..=0x7F | 0xEB | 0xE0..=0xE3 => at + 2 + i64::from(b[p + 1] as i8),
                    0xE8 | 0xE9 if p + 5 <= b.len() => {
                        at + 5
                            + i64::from(i32::from_le_bytes([
                                b[p + 1],
                                b[p + 2],
                                b[p + 3],
                                b[p + 4],
                            ]))
                    }
                    0x0F if p + 6 <= b.len() && b[p + 1] & 0xF0 == 0x80 => {
                        at + 6
                            + i64::from(i32::from_le_bytes([
                                b[p + 2],
                                b[p + 3],
                                b[p + 4],
                                b[p + 5],
                            ]))
                    }
                    _ => continue,
                };
                out.extend(hit(target));
            }
        }
        let skip = (4 - s.rva % 4) % 4;
        for word in b.get(skip as usize..).unwrap_or(&[]).chunks_exact(4) {
            out.extend(hit(i64::from(u32::from_le_bytes([
                word[0], word[1], word[2], word[3],
            ]))));
        }
    }
    for &at in &image.absolute {
        if let Some(b) = image.bytes(at, 8).and_then(|b| b.first_chunk::<8>()) {
            out.extend(hit(u64::from_le_bytes(*b).wrapping_sub(image.base) as i64));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

pub(crate) fn moved_bytes(
    image: &Image<'_>,
    rva: u32,
    at: u64,
    site: u32,
    entry: u64,
) -> Option<Vec<u8>> {
    let bytes = image.bytes_upto(rva, 15);
    let mut decoder = Decoder::with_ip(64, bytes, u64::from(rva), DecoderOptions::NONE);
    let ins = decoder.decode();
    if ins.is_invalid() {
        return None;
    }
    let own = bytes.get(..ins.len())?;
    let aim = |target: u64| {
        if target == u64::from(site) {
            entry
        } else {
            image.base + target
        }
    };
    let rel = |to: u64, end: u64| i32::try_from(to as i64 - end as i64).ok();
    if ins.is_jcc_short_or_near() {
        let opcode = if ins.is_jcc_short() {
            own[own.len() - 2]
        } else {
            own[own.len() - 5]
        };
        let cc = opcode & 0x0F;
        let mut out = vec![0x0F, 0x80 | cc];
        out.extend(rel(aim(ins.near_branch_target()), at + 6)?.to_le_bytes());
        return Some(out);
    }
    if ins.code().is_jmp_short_or_near() {
        let mut out = vec![0xE9];
        out.extend(rel(aim(ins.near_branch_target()), at + 5)?.to_le_bytes());
        return Some(out);
    }
    let mut out = own.to_vec();
    if ins.is_ip_rel_memory_operand() {
        let offsets = decoder.get_constant_offsets(&ins);
        let field = offsets.displacement_offset();
        if offsets.displacement_size() != 4 {
            return None;
        }
        let disp = rel(
            image.base + ins.ip_rel_memory_address(),
            at + out.len() as u64,
        )?;
        out.get_mut(field..field + 4)?
            .copy_from_slice(&disp.to_le_bytes());
    }
    Some(out)
}

pub(crate) fn moved_len(image: &Image<'_>, rva: u32) -> Option<usize> {
    let ins = decode_at(image, rva)?;
    Some(if ins.is_jcc_short_or_near() {
        6
    } else if ins.code().is_jmp_short_or_near() {
        5
    } else {
        ins.len()
    })
}
