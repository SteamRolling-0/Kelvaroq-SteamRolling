// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::graph::reverse_postorder;
use super::register_set::{RegisterSet, SLOTS, reg_at, slot};
use super::{Block, NONE, Phi, Program, Value};

const CUT_OFF: &str = "IR-CUT-OFF";

pub(super) fn rename(mut blocks: Vec<Block>, wave64: bool, vgprs: u16) -> Program {
    let order = reverse_postorder(&blocks);
    let live = Liveness::of(&blocks, &order);
    let mut count = 0u32;
    let mut fresh = || {
        let value = Value(count);
        count += 1;
        value
    };
    let mut inputs = Vec::new();
    let mut leaving: Vec<Vec<(u16, Value)>> = vec![Vec::new(); blocks.len()];
    let mut current = [NONE; SLOTS];
    for &b in &order {
        current.fill(NONE);
        let inflow = match blocks[b].preds.as_slice() {
            [] => Inflow::Entry,
            &[from] => Inflow::Single(from),
            _ => Inflow::Join,
        };
        for at in live.entry[b].slots() {
            current[at] = match inflow {
                Inflow::Entry => {
                    let value = fresh();
                    inputs.push((reg_at(at), value));
                    value
                }
                Inflow::Single(from) => value_leaving(&leaving[from], at),
                Inflow::Join => {
                    let value = fresh();
                    blocks[b].phis.push(Phi { reg: reg_at(at), value, args: Vec::new() });
                    value
                }
            };
        }
        for inst in &mut blocks[b].insts {
            for (reg, value) in &mut inst.reads {
                *value = current[slot(*reg)];
            }
            for (reg, value) in &mut inst.writes {
                *value = fresh();
                current[slot(*reg)] = *value;
            }
        }
        leaving[b] = live.exit[b].slots().map(|at| (at as u16, current[at])).collect();
    }
    for block in &mut blocks {
        let Block { preds, phis, .. } = block;
        for phi in phis.iter_mut() {
            let at = slot(phi.reg);
            phi.args = preds.iter().map(|&from| value_leaving(&leaving[from], at)).collect();
        }
    }
    let mut folding = Folding::new(count);
    folding.settle(&blocks, &order);
    for block in &mut blocks {
        block.phis.retain(|phi| !folding.folded(phi.value));
        for phi in &mut block.phis {
            for arg in &mut phi.args {
                *arg = folding.find(*arg);
            }
        }
        for inst in &mut block.insts {
            for (_, value) in &mut inst.reads {
                *value = folding.find(*value);
            }
        }
    }
    if folding.cut_off {
        crate::emit::fired(CUT_OFF);
    }
    Program { wave64, vgprs, blocks, inputs }
}

#[derive(Clone, Copy)]
enum Inflow {
    Entry,
    Single(usize),
    Join,
}

fn value_leaving(leaving: &[(u16, Value)], at: usize) -> Value {
    leaving.binary_search_by_key(&(at as u16), |&(slot, _)| slot).map_or(NONE, |k| leaving[k].1)
}

struct Liveness {
    entry: Vec<RegisterSet>,
    exit: Vec<RegisterSet>,
}

impl Liveness {
    fn of(blocks: &[Block], order: &[usize]) -> Self {
        let n = blocks.len();
        let mut exposed = vec![RegisterSet::default(); n];
        let mut written = vec![RegisterSet::default(); n];
        for &b in order {
            let (reads_first, writes) = (&mut exposed[b], &mut written[b]);
            for inst in &blocks[b].insts {
                for &(reg, _) in &inst.reads {
                    let at = slot(reg);
                    if !writes.contains(at) {
                        reads_first.insert(at);
                    }
                }
                for &(reg, _) in &inst.writes {
                    writes.insert(slot(reg));
                }
            }
        }
        let mut entry = vec![RegisterSet::default(); n];
        let mut exit = vec![RegisterSet::default(); n];
        let mut moved = true;
        while moved {
            moved = false;
            for &b in order.iter().rev() {
                let mut out = RegisterSet::default();
                for to in blocks[b].exit.targets() {
                    out.add_all(&entry[to]);
                }
                let mut live_in = out.without(&written[b]);
                live_in.add_all(&exposed[b]);
                exit[b] = out;
                if entry[b] != live_in {
                    entry[b] = live_in;
                    moved = true;
                }
            }
        }
        Liveness { entry, exit }
    }
}

struct Folding {
    into: Vec<u32>,
    cut_off: bool,
}

impl Folding {
    fn new(count: u32) -> Self {
        Folding { into: (0..count).collect(), cut_off: false }
    }

    fn folded(&self, value: Value) -> bool {
        self.into.get(value.0 as usize).is_some_and(|&to| to != value.0)
    }

    fn find(&mut self, value: Value) -> Value {
        let mut at = value.0 as usize;
        if at >= self.into.len() {
            self.cut_off = true;
            return NONE;
        }
        while self.into[at] as usize != at {
            let up = self.into[at] as usize;
            self.into[at] = self.into[up];
            at = self.into[at] as usize;
        }
        Value(at as u32)
    }

    fn settle(&mut self, blocks: &[Block], order: &[usize]) {
        let mut folded_any = true;
        while folded_any {
            folded_any = false;
            for &b in order {
                for phi in &blocks[b].phis {
                    if self.folded(phi.value) {
                        continue;
                    }
                    if let Some(other) = self.sole_other(phi) {
                        self.into[phi.value.0 as usize] = other.0;
                        folded_any = true;
                    }
                }
            }
        }
    }

    fn sole_other(&mut self, phi: &Phi) -> Option<Value> {
        let mut other = None;
        for &arg in &phi.args {
            let value = self.find(arg);
            if value == phi.value || value == NONE || other == Some(value) {
                continue;
            }
            if other.is_some() {
                return None;
            }
            other = Some(value);
        }
        other
    }
}
