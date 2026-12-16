// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Bin, Module, Op, Rmw, Term, TypeDef, V, map_operands, pred, successors};

fn taken_off(m: &Module, i: u32) -> Option<(V, V)> {
    let Op::AtomicRmw(op, p, v) = m.insts[i as usize].op else {
        return None;
    };
    let TypeDef::Ptr(_, 3) = m.types[m.type_of(p).0 as usize] else {
        return None;
    };
    let x = match op {
        Rmw::Sub => v,
        Rmw::Add => {
            let V::Inst(d) = v else { return None };
            match m.insts[d as usize].op {
                Op::Bin(Bin::Sub, zero, x) if m.int_value(zero) == Some(0) => x,
                _ => return None,
            }
        }
        _ => return None,
    };
    (!matches!(x, V::Const(_))).then_some((p, x))
}

#[cfg(test)]
pub(crate) fn refused(m: &Module) -> usize {
    m.blocks.iter().flat_map(|b| b.body.iter()).filter(|&&i| taken_off(m, i).is_some()).count()
}

pub(crate) fn run(m: &mut Module) -> u32 {
    let mut done = 0;
    let mut b = 0;
    while b < m.blocks.len() {
        let found = m.blocks[b].body.iter().enumerate().find_map(|(at, &i)| Some((at, i, taken_off(m, i)?)));
        let Some((at, atomic, (p, x))) = found else {
            b += 1;
            continue;
        };
        let rest = m.new_block();
        let tail = m.blocks[b].body.split_off(at + 1);
        m.blocks[b].body.pop();
        m.blocks[rest].body = tail;
        m.blocks[rest].term = m.blocks[b].term.take();
        for &t in successors(m.blocks[rest].term).iter() {
            for &phi in &m.blocks[t].phis.clone() {
                if let Op::Phi(incoming) = &mut m.insts[phi as usize].op {
                    for e in incoming.iter_mut().filter(|e| e.1 == b) {
                        e.1 = rest;
                    }
                }
            }
        }
        let ty = m.insts[atomic as usize].ty;
        let first = m.load(b, p);
        let lp = m.new_block();
        m.terminate(b, Term::Br(lp));
        let old = m.phi(lp, ty);
        let new = m.bin(lp, Bin::Sub, old, x);
        let seen = m.cmpxchg(lp, p, old, new);
        let swapped = m.cmp(lp, pred::EQ, seen, old);
        m.set_phi(old, vec![(first, b), (seen, lp)]);
        m.terminate(lp, Term::CondBr(swapped, rest, lp));
        let gone = V::Inst(atomic);
        let ids: Vec<u32> = m.blocks.iter().flat_map(|b| b.phis.iter().chain(b.body.iter()).copied()).collect();
        for i in ids {
            map_operands(&mut m.insts[i as usize].op, |v| {
                if *v == gone {
                    *v = old;
                }
            });
        }
        done += 1;
    }
    done
}
