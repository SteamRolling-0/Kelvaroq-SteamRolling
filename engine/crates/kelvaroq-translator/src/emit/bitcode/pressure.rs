// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Module, Op, Term, Ty, TypeDef, V, for_each_operand};

#[derive(Clone, PartialEq, Eq)]
struct Bits(Vec<u64>);

impl Bits {
    fn new(n: usize) -> Self {
        Bits(vec![0; n.div_ceil(64)])
    }

    fn set(&mut self, i: u32) -> bool {
        let (w, b) = (i as usize / 64, 1u64 << (i % 64));
        let was = self.0[w] & b != 0;
        self.0[w] |= b;
        !was
    }

    fn clear(&mut self, i: u32) -> bool {
        let (w, b) = (i as usize / 64, 1u64 << (i % 64));
        let was = self.0[w] & b != 0;
        self.0[w] &= !b;
        was
    }

    fn union(&mut self, o: &Bits) -> bool {
        let mut changed = false;
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            let n = *a | b;
            changed |= n != *a;
            *a = n;
        }
        changed
    }

    fn members(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().enumerate().flat_map(|(w, &x)| {
            (0..64).filter(move |b| x >> b & 1 != 0).map(move |b| (w * 64 + b) as u32)
        })
    }
}

impl Module {
    fn dwords(&self, t: Ty) -> u32 {
        match &self.types[t.0 as usize] {
            TypeDef::Void | TypeDef::Func(..) => 0,
            TypeDef::Int(1) => 0,
            TypeDef::Int(bits) => bits.div_ceil(32),
            TypeDef::Double => 2,
            TypeDef::Float | TypeDef::Ptr(..) => 1,
            TypeDef::Struct(_, fields) => fields.iter().map(|&f| self.dwords(f)).sum(),
            TypeDef::Array(n, e) => n * self.dwords(*e),
        }
    }

    pub(crate) fn peak_live(&self) -> u32 {
        let reached = self.reached();
        let n = self.insts.len();
        let used = self.live();
        let weight: Vec<u32> = (0..n).map(|i| if used[i] { self.dwords(self.insts[i].ty) } else { 0 }).collect();
        let counted = |v: V| match v {
            V::Inst(j) if weight[j as usize] > 0 => Some(j),
            _ => None,
        };
        let blocks = self.blocks.len();
        let succ = |b: usize| -> Vec<usize> {
            match self.blocks[b].term {
                Some(Term::Br(t)) => vec![t],
                Some(Term::CondBr(_, t, f)) => vec![t, f],
                Some(Term::Ret) | None => Vec::new(),
            }
        };
        let mut reads = vec![Bits::new(n); blocks];
        let mut makes = vec![Bits::new(n); blocks];
        let mut out_joins = vec![Bits::new(n); blocks];
        for b in (0..blocks).filter(|&b| reached[b]) {
            let blk = &self.blocks[b];
            for &p in &blk.phis {
                makes[b].set(p);
                if let Op::Phi(incoming) = &self.insts[p as usize].op
                    && used[p as usize]
                {
                    for &(v, from) in incoming {
                        if let Some(j) = counted(v)
                            && from < blocks
                        {
                            out_joins[from].set(j);
                        }
                    }
                }
            }
            let (made, read) = (&mut makes[b], &mut reads[b]);
            let mut first_read = |v: V, made: &Bits| {
                if let Some(j) = counted(v)
                    && made.0[j as usize / 64] >> (j % 64) & 1 == 0
                {
                    read.set(j);
                }
            };
            for &i in &blk.body {
                for_each_operand(&self.insts[i as usize].op, |v| first_read(v, made));
                made.set(i);
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                first_read(c, made);
            }
        }
        let mut live_in = vec![Bits::new(n); blocks];
        let mut live_out = vec![Bits::new(n); blocks];
        let mut changed = true;
        while changed {
            changed = false;
            for b in (0..blocks).rev().filter(|&b| reached[b]) {
                let mut out = out_joins[b].clone();
                for s in succ(b) {
                    let mut through = live_in[s].clone();
                    for &p in &self.blocks[s].phis {
                        through.clear(p);
                    }
                    out.union(&through);
                }
                let mut inn = out.clone();
                for j in makes[b].members() {
                    inn.clear(j);
                }
                inn.union(&reads[b]);
                changed |= live_out[b] != out || live_in[b] != inn;
                live_out[b] = out;
                live_in[b] = inn;
            }
        }
        let mut peak = 0u32;
        for b in (0..blocks).filter(|&b| reached[b]) {
            let blk = &self.blocks[b];
            let mut live = live_out[b].clone();
            let mut total: u32 = live.members().map(|j| weight[j as usize]).sum();
            if let Some(Term::CondBr(c, ..)) = blk.term
                && let Some(j) = counted(c)
                && live.set(j)
            {
                total += weight[j as usize];
            }
            for &i in blk.body.iter().rev() {
                peak = peak.max(total);
                if live.clear(i) {
                    total -= weight[i as usize];
                }
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let Some(j) = counted(v)
                        && live.set(j)
                    {
                        total += weight[j as usize];
                    }
                });
            }
            peak = peak.max(total);
        }
        peak
    }
}
