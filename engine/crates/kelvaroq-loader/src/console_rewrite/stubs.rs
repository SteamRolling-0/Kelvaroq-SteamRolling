// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StubCode {
    pub bytes: Vec<u8>,
    pub entry: usize,
}

pub const RAX: u8 = 0;
pub const RCX: u8 = 1;
pub const RDX: u8 = 2;
pub const RSP: u8 = 4;

pub fn nop(len: usize) -> Option<&'static [u8]> {
    match len {
        3 => Some(&[0x0F, 0x1F, 0x00]),
        4 => Some(&[0x0F, 0x1F, 0x40, 0x00]),
        _ => None,
    }
}
pub const UD2: [u8; 2] = [0x0F, 0x0B];

pub const POLL_TICKS: u32 = 1 << 22;
pub const PAUSE_TICKS: u32 = 1 << 12;
pub const UMWAIT_TICKS: u32 = POLL_TICKS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    Umwait { cap: u32 },
    Poll { address: u32, hash: u32 },
    Pause,
}

struct Asm {
    b: Vec<u8>,
}

impl Asm {
    fn new() -> Self {
        Asm {
            b: Vec::with_capacity(160),
        }
    }

    fn put(&mut self, bytes: &[u8]) {
        self.b.extend_from_slice(bytes);
    }

    fn at(&self) -> usize {
        self.b.len()
    }

    fn rex(&mut self, w: bool, reg: u8, rm: u8) {
        let rex = 0x40 | u8::from(w) << 3 | (reg >> 3 & 1) << 2 | (rm >> 3 & 1);
        if rex != 0x40 {
            self.b.push(rex);
        }
    }

    fn sse_rr(&mut self, prefix: u8, op: u8, reg: u8, rm: u8) {
        self.b.push(prefix);
        self.rex(false, reg, rm);
        self.put(&[0x0F, op, 0xC0 | (reg & 7) << 3 | (rm & 7)]);
    }

    fn sse_rsp(&mut self, prefix: u8, op: u8, reg: u8, disp: i8) {
        self.b.push(prefix);
        self.rex(false, reg, 0);
        self.put(&[0x0F, op, 0x44 | (reg & 7) << 3, 0x24, disp as u8]);
    }

    fn sse_rip(&mut self, prefix: u8, op: u8, reg: u8, target: usize) {
        self.b.push(prefix);
        self.rex(false, reg, 0);
        self.put(&[0x0F, op, (reg & 7) << 3 | 5]);
        let end = self.at() + 4;
        let disp = target as i64 - end as i64;
        self.put(&(disp as i32).to_le_bytes());
    }

    fn sse_shift(&mut self, ext: u8, rm: u8, imm: u8) {
        self.b.push(0x66);
        self.rex(false, 0, rm);
        self.put(&[0x0F, 0x73, 0xC0 | ext << 3 | (rm & 7), imm]);
    }

    fn lea_rsp(&mut self, disp: i8) {
        self.put(&[0x48, 0x8D, 0x64, 0x24, disp as u8]);
    }

    fn save_xmm(&mut self, xmm: u8, disp: i8) {
        self.sse_rsp(0xF3, 0x7F, xmm, disp);
    }

    fn load_xmm(&mut self, xmm: u8, disp: i8) {
        self.sse_rsp(0xF3, 0x6F, xmm, disp);
    }

    fn save_gpr(&mut self, r: u8, disp: i8) {
        self.put(&[0x48, 0x89, 0x44 | r << 3, 0x24, disp as u8]);
    }

    fn load_gpr(&mut self, r: u8, disp: i8) {
        self.put(&[0x48, 0x8B, 0x44 | r << 3, 0x24, disp as u8]);
    }

    fn line_of_rax(&mut self, rs: u8, addr32: bool) {
        if !addr32 {
            self.b.push(0x48);
        }
        self.put(&[0x89, 0xC0 | rs]);
        self.put(&[0x48, 0x83, 0xE0 | rs, 0xC0]);
    }

    fn zero_line(&mut self, rs: u8) {
        self.put(&[0x66, 0x0F, 0x7F, rs]);
        for disp in [16u8, 32, 48] {
            self.put(&[0x66, 0x0F, 0x7F, 0x40 | rs, disp]);
        }
    }

    fn tsc(&mut self) {
        self.put(&[0x0F, 0x31, 0x48, 0xC1, 0xE2, 0x20, 0x48, 0x09, 0xD0]);
    }

    fn timeout(&mut self, saved_rcx: i8, cap: u32) {
        self.b.push(0xBA);
        self.put(&cap.to_le_bytes());
        self.put(&[0xF6, 0x44, 0x24, saved_rcx as u8, 0x02, 0x74, 0x05]);
        self.put(&[0x39, 0xD3, 0x0F, 0x42, 0xD3]);
    }

    fn jcc8(&mut self, opcode: u8) -> usize {
        self.put(&[opcode, 0]);
        self.at() - 1
    }

    fn aim_jump(&mut self, at: usize) {
        let disp = self.at() as i64 - (at as i64 + 1);
        self.b[at] = disp as i8 as u8;
    }

    fn jcc8_back(&mut self, opcode: u8, target: usize) {
        let disp = target as i64 - (self.at() as i64 + 2);
        self.put(&[opcode, disp as i8 as u8]);
    }

    fn gs(&mut self, op: u8, reg: u8, offset: u32) {
        self.put(&[0x65, 0x48, op, 0x04 | reg << 3, 0x25]);
        self.put(&offset.to_le_bytes());
    }

    fn line_hash(&mut self, r: u8, base: u8) {
        self.put(&[0x48, 0x8B, r << 3 | base]);
        for k in 1..8u8 {
            self.put(&[0x48, 0x33, 0x40 | r << 3 | base, k * 8]);
        }
    }

    fn finish(self, entry: usize) -> StubCode {
        StubCode {
            bytes: self.b,
            entry,
        }
    }
}

fn spare_xmm<const N: usize>(busy: &[u8]) -> [u8; N] {
    let mut out = [0u8; N];
    let mut next = 0u8;
    for slot in &mut out {
        while busy.contains(&next) {
            next += 1;
        }
        *slot = next;
        next += 1;
    }
    out
}

pub fn make_field_mask(len: u8) -> u64 {
    match len & 63 {
        0 => u64::MAX,
        n => (1 << n) - 1,
    }
}

#[allow(dead_code)]
pub fn insertq_reference(dst: [u64; 2], src: [u64; 2], len: u8, index: u8) -> [u64; 2] {
    let mask = make_field_mask(len);
    let at = index & 63;
    [(dst[0] & !(mask << at)) | ((src[0] & mask) << at), 0]
}

pub fn insertq_immediate(dst: u8, src: u8, len: u8, index: u8) -> StubCode {
    let index = index & 63;
    let field = make_field_mask(len) << index;
    let [t] = spare_xmm::<1>(&[dst, src]);
    let mut a = Asm::new();
    a.put(&field.to_le_bytes());
    a.put(&[0; 8]);
    a.put(&(!field).to_le_bytes());
    a.put(&[0; 8]);
    let entry = a.at();
    a.lea_rsp(-16);
    a.save_xmm(t, 0);
    a.sse_rr(0xF3, 0x7E, t, src);
    if index != 0 {
        a.sse_shift(6, t, index);
    }
    a.sse_rip(0x66, 0xDB, t, 0);
    a.sse_rip(0x66, 0xDB, dst, 16);
    a.sse_rr(0x66, 0xEB, dst, t);
    a.load_xmm(t, 0);
    a.lea_rsp(16);
    a.finish(entry)
}

pub fn insertq_register(dst: u8, src: u8) -> StubCode {
    let [x, idx, cnt, m] = spare_xmm::<4>(&[dst, src]);
    let mut a = Asm::new();
    a.put(&63u64.to_le_bytes());
    a.put(&[0; 8]);
    let entry = a.at();
    a.lea_rsp(-64);
    for (k, r) in [x, idx, cnt, m].into_iter().enumerate() {
        a.save_xmm(r, 16 * k as i8);
    }
    a.sse_rr(0x66, 0x6F, x, src);
    a.sse_shift(3, x, 8);
    a.sse_rr(0x66, 0x6F, idx, x);
    a.sse_shift(2, idx, 8);
    a.sse_rip(0x66, 0xDB, idx, 0);
    a.sse_rip(0x66, 0xDB, x, 0);
    a.sse_rr(0x66, 0xEF, cnt, cnt);
    a.sse_rr(0x66, 0xFB, cnt, x);
    a.sse_rip(0x66, 0xDB, cnt, 0);
    a.sse_rr(0x66, 0x76, m, m);
    a.sse_rr(0x66, 0xF3, m, cnt);
    a.sse_rr(0x66, 0xD3, m, cnt);
    a.sse_rr(0x66, 0xF3, m, idx);
    a.sse_rr(0xF3, 0x7E, x, src);
    a.sse_rr(0x66, 0xF3, x, cnt);
    a.sse_rr(0x66, 0xD3, x, cnt);
    a.sse_rr(0x66, 0xF3, x, idx);
    a.sse_rr(0x66, 0xDF, m, dst);
    a.sse_rr(0x66, 0xEB, m, x);
    a.sse_rr(0xF3, 0x7E, dst, m);
    for (k, r) in [x, idx, cnt, m].into_iter().enumerate() {
        a.load_xmm(r, 16 * k as i8);
    }
    a.lea_rsp(64);
    a.finish(entry)
}

pub fn clzero_line(addr32: bool, keep_flags: bool) -> StubCode {
    let mut a = Asm::new();
    a.lea_rsp(-32);
    a.save_xmm(0, 0);
    a.save_gpr(RCX, 16);
    if keep_flags {
        a.put(&[0x9C]);
    }
    a.line_of_rax(RCX, addr32);
    a.sse_rr(0x66, 0xEF, 0, 0);
    a.zero_line(RCX);
    if keep_flags {
        a.put(&[0x9D]);
    }
    a.load_xmm(0, 0);
    a.load_gpr(RCX, 16);
    a.lea_rsp(32);
    a.finish(0)
}

pub fn clzero_loop(limit: u8) -> Option<StubCode> {
    if limit == RAX || limit == RSP || limit > 15 {
        return None;
    }
    let s = if limit == RCX { RDX } else { RCX };
    let mut a = Asm::new();
    a.lea_rsp(-32);
    a.save_xmm(0, 0);
    a.save_gpr(s, 16);
    a.sse_rr(0x66, 0xEF, 0, 0);
    let top = a.at();
    a.line_of_rax(s, false);
    a.zero_line(s);
    a.put(&[0x48, 0x83, 0xC0, 0x40]);
    a.rex(true, limit, 0);
    a.put(&[0x39, 0xC0 | (limit & 7) << 3]);
    a.jcc8_back(0x72, top);
    a.load_xmm(0, 0);
    a.load_gpr(s, 16);
    a.lea_rsp(32);
    Some(a.finish(0))
}

pub fn monitorx(wait: Wait, addr32: bool) -> Option<StubCode> {
    let mut a = Asm::new();
    match wait {
        Wait::Umwait { .. } => {
            if addr32 {
                a.put(&[0x67]);
            }
            a.put(&[0xF3, 0x0F, 0xAE, 0xF0]);
        }
        Wait::Poll { address, hash } => {
            a.put(&[0x9C, 0x51, 0x52]);
            a.line_of_rax(RCX, addr32);
            a.line_hash(RDX, RCX);
            a.gs(0x89, RCX, address);
            a.gs(0x89, RDX, hash);
            a.put(&[0x5A, 0x59, 0x9D]);
        }
        Wait::Pause => return None,
    }
    Some(a.finish(0))
}

pub fn mwaitx(wait: Wait) -> StubCode {
    let mut a = Asm::new();
    match wait {
        Wait::Umwait { cap } => {
            a.put(&[0x9C, 0x50, 0x52, 0x51]);
            a.tsc();
            a.timeout(0, cap);
            a.put(&[0x48, 0x01, 0xD0]);
            a.put(&[0x48, 0x89, 0xC2, 0x48, 0xC1, 0xEA, 0x20]);
            a.put(&[0xB9, 1, 0, 0, 0]);
            a.put(&[0xF2, 0x0F, 0xAE, 0xF1]);
            a.put(&[0x59, 0x5A, 0x58, 0x9D]);
        }
        Wait::Poll { .. } | Wait::Pause => {
            a.put(&[0x9C, 0x50, 0x52, 0x51, 0x56, 0x57]);
            a.tsc();
            let cap = if wait == Wait::Pause {
                PAUSE_TICKS
            } else {
                POLL_TICKS
            };
            a.timeout(16, cap);
            a.put(&[0x48, 0x01, 0xD0]);
            a.put(&[0x48, 0x89, 0xC7]);
            let poll = match wait {
                Wait::Poll { address, hash } => Some((address, hash)),
                _ => None,
            };
            if let Some((address, _)) = poll {
                a.gs(0x8B, 6, address);
            }
            let top = a.at();
            a.put(&[0xF3, 0x90]);
            let mut changed = None;
            if let Some((_, hash)) = poll {
                a.put(&[0x48, 0x85, 0xF6]);
                let none = a.jcc8(0x74);
                a.line_hash(RAX, 6);
                a.gs(0x3B, RAX, hash);
                changed = Some(a.jcc8(0x75));
                a.aim_jump(none);
            }
            a.tsc();
            a.put(&[0x48, 0x39, 0xF8]);
            a.jcc8_back(0x72, top);
            if let Some(changed) = changed {
                a.aim_jump(changed);
            }
            if let Some((address, _)) = poll {
                a.gs(0xC7, 0, address);
                a.put(&[0; 4]);
            }
            a.put(&[0x5F, 0x5E, 0x59, 0x5A, 0x58, 0x9D]);
        }
    }
    a.finish(0)
}

pub fn jump(from: u64, to: u64) -> Option<[u8; 5]> {
    let disp = i32::try_from(to as i64 - (from as i64 + 5)).ok()?;
    let mut out = [0xE9, 0, 0, 0, 0];
    out[1..].copy_from_slice(&disp.to_le_bytes());
    Some(out)
}
