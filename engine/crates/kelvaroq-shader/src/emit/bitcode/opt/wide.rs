// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Bin, Const, Effect, Module, Op, RANGE_DEPTH, V, for_each_operand};
use crate::emit::shader::{
    ROOT_CBV_SPACE, SLOT_MEMORY, SLOT_SHIFTS, SLOT_STRIDES, SLOT_VIEW_ADDRESSES,
};

const UNBOUNDED: [u8; 4] = [SLOT_VIEW_ADDRESSES, SLOT_SHIFTS, SLOT_MEMORY, SLOT_STRIDES];

const TERMS_DEPTH: u32 = 6;

struct Read {
    inst: u32,
    func: u32,
    handle: V,
    align: V,
    terms: Vec<V>,
    offset: u64,
    width: u32,
}

impl Module {
    fn raw_width(&self, i: u32) -> Option<(u32, u32, &[V])> {
        let Op::Call(f, args) = &self.insts.get(i as usize)?.op else {
            return None;
        };
        let name = self.funcs[*f as usize].name.as_str();
        if !matches!(name, "dx.op.rawBufferLoad.f32" | "dx.op.rawBufferLoad.i32") {
            return None;
        }
        let [_, _, _, element, mask, align] = args[..] else {
            return None;
        };
        let undef =
            matches!(element, V::Const(c) if matches!(self.consts[c as usize].1, Const::Undef));
        if !undef || self.int_k(align).is_none() {
            return None;
        }
        let width = match self.int_k(mask)? {
            (8, 1) => 1,
            (8, 3) => 2,
            (8, 7) => 3,
            _ => return None,
        };
        Some((*f, width, args.as_slice()))
    }

    fn unbounded_table(&self, h: V) -> bool {
        let Some(("dx.op.annotateHandle", &[_, made, _])) = self.call_of(h) else {
            return false;
        };
        let Some(("dx.op.createHandleFromBinding", &[_, V::Const(bind), index, _])) =
            self.call_of(made)
        else {
            return false;
        };
        let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
            return false;
        };
        let field =
            |k: usize| fields.get(k).and_then(|&c| self.int_k(V::Const(c))).map(|(_, x)| x);
        let register = field(0);
        register.is_some_and(|r| UNBOUNDED.iter().any(|&t| u64::from(t) == r))
            && field(1) == register
            && self.int_k(index).map(|(_, x)| x) == register
            && field(2) == Some(u64::from(ROOT_CBV_SPACE))
            && field(3) == Some(0)
    }

    fn byte_terms(&self, at: V, depth: u32, terms: &mut Vec<V>, offset: &mut u64) {
        if let Some((32, k)) = self.int_k(at) {
            *offset += k;
            return;
        }
        if depth > 0
            && let V::Inst(i) = at
        {
            let next = depth - 1;
            let max = |v: V| self.range(v, RANGE_DEPTH).max;
            match &self.insts[i as usize].op {
                &Op::Bin(Bin::Add, a, b) if max(a) + max(b) <= u64::from(u32::MAX) => {
                    self.byte_terms(a, next, terms, offset);
                    return self.byte_terms(b, next, terms, offset);
                }
                &Op::Bin(Bin::Or, a, b) => {
                    if let Some((32, k)) = self.int_k(b)
                        && (self.range(a, RANGE_DEPTH).bits & k) == 0
                    {
                        *offset += k;
                        return self.byte_terms(a, next, terms, offset);
                    }
                }
                Op::Call(f, args) if self.umin(*f, args) => {
                    for (x, limit) in [(args[1], args[2]), (args[2], args[1])] {
                        if let Some((32, k)) = self.int_k(limit)
                            && max(x) <= k
                        {
                            return self.byte_terms(x, next, terms, offset);
                        }
                    }
                }
                _ => {}
            }
        }
        terms.push(at);
    }

    fn wide_candidate(&self, i: u32) -> Option<Read> {
        let (func, width, args) = self.raw_width(i)?;
        let (handle, at, align) = (args[1], args[2], args[5]);
        if !self.unbounded_table(handle) {
            return None;
        }
        let mut terms = Vec::new();
        let mut offset = 0;
        self.byte_terms(at, TERMS_DEPTH, &mut terms, &mut offset);
        terms.sort_unstable();
        Some(Read {
            inst: i,
            func,
            handle,
            align,
            terms,
            offset,
            width,
        })
    }

    pub(super) fn wide_reads(&mut self) -> bool {
        let effects = self.effects();
        let mut whole = vec![false; self.insts.len()];
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                let op = &self.insts[i as usize].op;
                if let Op::Extract(V::Inst(r), lane) = *op
                    && self.raw_width(r).is_some_and(|(_, width, _)| lane < width)
                {
                    continue;
                }
                for_each_operand(op, |v| {
                    if let V::Inst(j) = v {
                        whole[j as usize] = true;
                    }
                });
            }
        }
        let mut lanes: Vec<Option<(u32, u32)>> = vec![None; self.insts.len()];
        let mut merged = false;
        for b in 0..self.blocks.len() {
            let mut group = Vec::<Read>::new();
            for k in 0..self.blocks[b].body.len() {
                let i = self.blocks[b].body[k];
                if let Some(read) = self.wide_candidate(i).filter(|_| !whole[i as usize]) {
                    let width: u32 = group.iter().map(|r| r.width).sum();
                    let follows = group.first().is_some_and(|first| {
                        first.func == read.func
                            && first.handle == read.handle
                            && first.align == read.align
                            && first.terms == read.terms
                            && first.offset + 4 * u64::from(width) == read.offset
                            && width + read.width <= 4
                    });
                    if !follows {
                        merged |= self.widen(&mut group, &mut lanes);
                    }
                    group.push(read);
                } else if self.class(&effects, i) == Effect::Writes {
                    merged |= self.widen(&mut group, &mut lanes);
                }
            }
            merged |= self.widen(&mut group, &mut lanes);
        }
        if !merged {
            return false;
        }
        for b in 0..self.blocks.len() {
            self.blocks[b].body.retain(|&i| lanes[i as usize].is_none());
            for k in 0..self.blocks[b].body.len() {
                let i = self.blocks[b].body[k] as usize;
                if let Op::Extract(V::Inst(r), lane) = &mut self.insts[i].op
                    && let Some((first, base)) = lanes[*r as usize]
                {
                    *r = first;
                    *lane += base;
                }
            }
        }
        true
    }

    fn widen(&mut self, group: &mut Vec<Read>, lanes: &mut [Option<(u32, u32)>]) -> bool {
        let merged = group.len() > 1;
        if merged {
            let first = group[0].inst;
            let mut width = 0;
            for read in group.iter() {
                if read.inst != first {
                    lanes[read.inst as usize] = Some((first, width));
                }
                width += read.width;
            }
            let mask = self.i8((1u8 << width) - 1);
            if let Op::Call(_, args) = &mut self.insts[first as usize].op {
                args[4] = mask;
            }
        }
        group.clear();
        merged
    }
}
