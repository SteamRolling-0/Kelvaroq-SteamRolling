// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU8, Ordering};

use super::super::SLOT_STRIDES_COUNT;
use super::super::bitcode::{Attr, Bin, Term, V, pred};
use super::{Lower, Why};
use crate::resource::{Site, Source};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IntelProfile(u8);

impl IntelProfile {
    const TABLE_ATOMICS: u8 = 1;

    pub fn select(table_atomics: bool) -> Self {
        Self(if table_atomics {
            Self::TABLE_ATOMICS
        } else {
            0
        })
    }

    pub fn key(self) -> u8 {
        self.0
    }

    pub fn table_atomics(self) -> bool {
        self.0 & Self::TABLE_ATOMICS != 0
    }
}

pub const VIEW_INT32: u32 = 1;

pub const VIEW_SIGNED: u32 = 2;

static PROFILE: AtomicU8 = AtomicU8::new(0);

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_PROFILE: std::cell::Cell<Option<IntelProfile>> =
        const { std::cell::Cell::new(None) };
}

pub fn set_intel_profile(profile: IntelProfile) {
    PROFILE.store(profile.0, Ordering::Relaxed);
}

pub fn intel_profile() -> IntelProfile {
    #[cfg(test)]
    if let Some(profile) = TEST_PROFILE.get() {
        return profile;
    }
    IntelProfile(PROFILE.load(Ordering::Relaxed))
}

pub fn intel_sources() -> &'static [u8; 32] {
    const WITH_INTEL: [u8; 32] = include!(concat!(env!("OUT_DIR"), "/intel_sources.rs"));
    &WITH_INTEL
}

pub(super) fn atomic(
    l: &mut Lower,
    (site, src): (Site, &Source),
    guard: Option<V>,
    op: u32,
    (raw, off): (V, V),
    (vals, old): (&[V], V),
) -> Result<Option<V>, Why> {
    if !intel_profile().table_atomics() {
        return Ok(None);
    }
    let Some((int, signed)) = marks(l, src)? else {
        return Ok(None);
    };
    super::super::fired("ARC-TABLE-ATOMIC");
    let c = l.cur;
    let two = l.s.m.i32(2);
    let element = l.s.m.bin(c, Bin::LShr, off, two);
    let iu = l.s.m.undef(l.s.t.i32);
    let at = l.begin_guarded(guard);
    let [typed, on_uint, on_sint, on_raw, join] = [(); 5].map(|()| l.s.m.new_block());
    l.s.m.terminate(l.cur, Term::CondBr(int, typed, on_raw));
    l.s.m
        .terminate(typed, Term::CondBr(signed, on_sint, on_uint));
    let mut ends = Vec::new();
    for (block, component) in [(on_uint, 0x105), (on_sint, 0x104)] {
        l.cur = block;
        let h = l.handle(site, src, false, (10 | 0x1000, component))?;
        let r = emit(l, op, h, [element, iu, iu], vals);
        ends.push((r, l.cur));
        l.s.m.terminate(l.cur, Term::Br(join));
    }
    l.cur = on_raw;
    let r = emit(l, op, raw, [off, iu, iu], vals);
    ends.push((r, l.cur));
    l.s.m.terminate(l.cur, Term::Br(join));
    l.cur = join;
    let i32t = l.s.t.i32;
    let phi = l.s.m.phi(join, i32t);
    l.s.m.set_phi(phi, ends);
    Ok(Some(l.end_guarded(at, &[(phi, old)])[0]))
}

fn emit(l: &mut Lower, op: u32, h: V, coords: [V; 3], vals: &[V]) -> V {
    let i32t = l.s.t.i32;
    let mut args = vec![h];
    if op == u32::MAX {
        args.extend(coords);
        args.extend([vals[1], vals[0]]);
        l.s.op(
            l.cur,
            "atomicCompareExchange.i32",
            Attr::NoUnwind,
            i32t,
            79,
            &args,
        )
    } else {
        args.push(l.s.m.i32(op));
        args.extend(coords);
        args.push(vals[0]);
        l.s.op(l.cur, "atomicBinOp.i32", Attr::NoUnwind, i32t, 78, &args)
    }
}

fn marks(l: &mut Lower, src: &Source) -> Result<Option<(V, V)>, Why> {
    let index = match src {
        Source::Built { .. } | Source::Constant(_) => return Ok(None),
        Source::Loaded { load, first } => l.heap_index(*load, *first, false)?,
        Source::Phi { block, args } => l.descriptor_phi(*block, args, false, 8)?,
        Source::Select { scc, args } => l.select_index(*scc, args, false)?,
        Source::Fetched { .. } | Source::Lanes { .. } | Source::LanePhi { .. } => {
            l.lane_heap_index(src, false)?
        }
    };
    let c = l.cur;
    let i32t = l.s.t.i32;
    let last = l.s.m.i32(SLOT_STRIDES_COUNT - 1);
    let slot =
        l.s.op(c, "binary.i32", Attr::ReadNone, i32t, 40, &[index, last]);
    let half = l.s.m.i32(SLOT_STRIDES_COUNT);
    let word = l.s.m.bin(c, Bin::Add, slot, half);
    let two = l.s.m.i32(2);
    let byte = l.s.m.bin(c, Bin::Shl, word, two);
    let h = l.s.root_srv_handle(super::super::SLOT_SHIFTS);
    let iu = l.s.m.undef(i32t);
    let mask = l.s.m.i8(1);
    let align = l.s.m.i32(4);
    let r = l.s.op(
        c,
        "rawBufferLoad.f32",
        Attr::ReadOnly,
        l.s.t.res_ret,
        139,
        &[h, byte, iu, mask, align],
    );
    let f = l.s.m.extract(c, r, 0);
    let marks = l.as_int(f);
    let zero = l.s.m.i32(0);
    let int_bit = l.s.m.i32(VIEW_INT32);
    let int = l.s.m.bin(c, Bin::And, marks, int_bit);
    let mut int = l.s.m.cmp(c, pred::NE, int, zero);
    let signed_bit = l.s.m.i32(VIEW_SIGNED);
    let signed = l.s.m.bin(c, Bin::And, marks, signed_bit);
    let signed = l.s.m.cmp(c, pred::NE, signed, zero);
    if l.through_tables(src, false) {
        let (in_heap, _, _) = l.in_heap(index);
        let no = l.s.m.bool(false);
        int = l.s.m.select(c, in_heap, no, int);
    }
    Ok(Some((int, signed)))
}

#[cfg(test)]
#[path = "intel_tests.rs"]
mod tests;
