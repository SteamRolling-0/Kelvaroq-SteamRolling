// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{LOOP_LIMIT, Lower, Stop, Val, unsupported};
use crate::emit::bitcode::{Attr, Bin, Term, V, pred};
use crate::emit::by_hash;
use crate::emit::fired;
use crate::emit::shader::LoopStage;
use crate::structure::{Atom, Bool, LaneExit};

impl Lower<'_> {
    pub(super) fn exit(&mut self, b: usize) -> Result<(), Stop> {
        let (p, st) = (self.x.p, self.x.st);
        let block = &p.blocks[b];
        let offset = block
            .insts
            .last()
            .map_or(block.offset, |i| i.machine.offset);
        let term = match st.exits[b] {
            LaneExit::Jump(t) => self.jump(b, t),
            LaneExit::Branch {
                when,
                taken,
                not_taken,
            } => self.branch_exit(b, when, taken, not_taken, offset)?,
            LaneExit::End => {
                if !self.exported[b] && !self.holds_final_export(b) {
                    let c = self.cur;
                    self.discard_pixel(c);
                }
                Term::Ret
            }
            LaneExit::Indirect => return Err(unsupported(offset, "an indirect jump")),
        };
        if crate::emit::loop_report() {
            self.tail[b] = Some(self.cur);
        }
        let c = self.cur;
        self.s.m.terminate(c, term);
        Ok(())
    }

    fn jump(&mut self, b: usize, t: usize) -> Term {
        let target = self.block[t].expect("a jump target is reachable");
        if !self.counted_back(b, t) {
            let c = self.cur;
            self.start_count(t, c);
            return Term::Br(target);
        }
        if let Some(next) = self.counted_ahead.remove(&b) {
            let c = self.cur;
            self.counter_entry(t, next, c);
            return Term::Br(target);
        }
        let more = self.count_iteration(t, pred::IULT);
        let abandon = self.abandon_block();
        Term::CondBr(more, target, abandon)
    }

    fn branch_exit(
        &mut self,
        b: usize,
        when: Bool,
        taken: usize,
        not_taken: usize,
        offset: usize,
    ) -> Result<Term, Stop> {
        let st = self.x.st;
        let c = self.cur;
        let (tested, taken_ir, not_taken_ir) = if st.wide.contains(&b) {
            (self.wave_wide(b, when), taken, not_taken)
        } else if let Some((atom, Bool::TRUE, Bool::FALSE)) = st.bools.node(when) {
            (self.atom(atom, c), not_taken, taken)
        } else {
            (self.boolean(when, c), taken, not_taken)
        };
        let mut cond = tested.map_err(|why| unsupported(offset, why))?;
        cond = self.leave_empty_wave(b, when, taken, taken_ir, cond, offset)?;

        let back_taken = self.counted_back(b, taken_ir);
        let back_not_taken = self.counted_back(b, not_taken_ir);
        if back_taken {
            let more = self.count_iteration(taken_ir, pred::IULT);
            let c = self.cur;
            cond = self.s.m.bin(c, Bin::And, cond, more);
        } else if back_not_taken {
            let stop = self.count_iteration(not_taken_ir, pred::IUGE);
            let c = self.cur;
            cond = self.s.m.bin(c, Bin::Or, cond, stop);
        } else if let Some((latch, head)) = self.limit_at_branch(b, taken_ir, not_taken_ir) {
            fired("MV-LOOP-EXIT");
            let into_latch = latch == taken_ir;
            let predicate = if into_latch { pred::IULT } else { pred::IUGE };
            let (next, limit) = self.next_round(head, predicate, Some((cond, into_latch)));
            self.counted_ahead.insert(latch, next);
            let c = self.cur;
            cond = self
                .s
                .m
                .bin(c, if into_latch { Bin::And } else { Bin::Or }, cond, limit);
        }

        let to_taken = self.edge_target(b, taken_ir);
        let to_not_taken = self.edge_target(b, not_taken_ir);
        for (side, target, back) in [
            (taken_ir, to_taken, back_taken),
            (not_taken_ir, to_not_taken, back_not_taken),
        ] {
            if !back {
                let source = if self.block[side] == Some(target) {
                    self.cur
                } else {
                    target
                };
                self.start_count(side, source);
            }
        }
        Ok(Term::CondBr(cond, to_taken, to_not_taken))
    }

    fn leave_empty_wave(
        &mut self,
        b: usize,
        when: Bool,
        taken: usize,
        taken_ir: usize,
        cond: V,
        offset: usize,
    ) -> Result<V, Stop> {
        let Some(way) = self.ways.get(b).copied().flatten() else {
            return Ok(cond);
        };
        let rank = |l: &Self, k: usize| l.rpo[l.left[k].block];
        let Some(k) = (0..self.left.len())
            .filter(|&k| {
                let site = &self.left[k];
                site.region[b] && site.region[way.header] && rank(self, k) != usize::MAX
            })
            .max_by_key(|&k| rank(self, k))
        else {
            return Ok(cond);
        };
        let alone = self.alone(k);
        let Some(g) = self
            .gone_site(k)
            .map_err(|why| unsupported(offset, why))?
            .filter(|g| !g.ended || alone)
        else {
            return Ok(cond);
        };
        if way.against && !(alone && self.left[k].ends) {
            return Err(unsupported(
                offset,
                "a loop a lane outside its masks cannot leave by them",
            ));
        }
        let out = if alone { g.leaves } else { g.gone };
        self.force_scc(b, when, way.to == taken, out);
        let c = self.cur;
        if way.to == taken_ir {
            return Ok(self.s.m.bin(c, Bin::Or, cond, out));
        }
        let yes = self.s.m.bool(true);
        let stay = self.s.m.bin(c, Bin::Xor, out, yes);
        Ok(self.s.m.bin(c, Bin::And, cond, stay))
    }

    fn force_scc(&mut self, b: usize, when: Bool, to_taken: bool, out: V) {
        let Some((Atom::Uniform(scc), lo, hi)) = self.x.st.bools.node(when) else {
            return;
        };
        if !matches!(
            (lo, hi),
            (Bool::FALSE, Bool::TRUE) | (Bool::TRUE, Bool::FALSE)
        ) {
            return;
        }
        if self.def_block.get(&scc) != Some(&b) || self.phi_at.contains_key(&scc) {
            return;
        }
        let Some(Val::Bit(x)) = self.vals.get(&scc).copied() else {
            return;
        };
        let set = self.s.m.bool((hi == Bool::TRUE) == to_taken);
        let c = self.cur;
        let forced = self.s.m.select(c, out, set, x);
        self.vals.insert(scc, Val::Bit(forced));
    }

    fn counted_back(&self, b: usize, t: usize) -> bool {
        self.counters.contains_key(&t) && self.rpo[t] <= self.rpo[b]
    }

    fn start_count(&mut self, t: usize, source: usize) {
        if self.counters.contains_key(&t) {
            let zero = self.s.m.i32(0);
            self.counter_entry(t, zero, source);
        }
    }

    fn counter_entry(&mut self, t: usize, value: V, from: usize) {
        if let Some((_, incoming)) = self.counters.get_mut(&t) {
            incoming.push((value, from));
        }
    }

    fn next_round(&mut self, to: usize, predicate: u8, start: Option<(V, bool)>) -> (V, V) {
        let c = self.cur;
        let count = self.counters[&to].0;
        let one = self.s.m.i32(1);
        let next = self.s.m.bin(c, Bin::Add, count, one);
        let limit = match crate::emit::loop_limit() {
            LOOP_LIMIT if self.s.pixel => 128,
            LOOP_LIMIT if self.s.mesh.is_some() || self.s.threads.is_none() => 256,
            LOOP_LIMIT => 4096,
            other => other,
        };
        let bound = self.s.m.i32(limit);
        let over = self.s.m.cmp(c, predicate, next, bound);
        if crate::emit::loop_report() {
            let mut stop = if predicate == pred::IUGE {
                over
            } else {
                self.s.m.cmp(c, pred::IUGE, next, bound)
            };
            match start {
                Some((cond, true)) => stop = self.s.m.bin(c, Bin::And, cond, stop),
                Some((cond, false)) => {
                    let no = self.s.m.bool(false);
                    stop = self.s.m.select(c, cond, no, stop);
                }
                None => {}
            }
            let at = self.begin_guarded(Some(stop));
            let stage = if self.s.pixel {
                LoopStage::Pixel
            } else if self.s.mesh.is_some() {
                LoopStage::Mesh
            } else if self.s.threads.is_none() {
                LoopStage::Vertex
            } else {
                LoopStage::Compute
            };
            let header = self.x.p.blocks[to].offset as u32;
            let report = self.cur;
            self.s
                .report_loop(report, by_hash::current_hash(), header, limit, stage);
            self.end_guarded(at, &[]);
        }
        (next, over)
    }

    fn count_iteration(&mut self, to: usize, predicate: u8) -> V {
        let (next, over) = self.next_round(to, predicate, None);
        let c = self.cur;
        self.counter_entry(to, next, c);
        over
    }

    fn abandon_block(&mut self) -> usize {
        match self.abandon {
            Some(made) => made,
            None => {
                let out = self.s.m.new_block();
                self.discard_pixel(out);
                self.s.m.terminate(out, Term::Ret);
                *self.abandon.insert(out)
            }
        }
    }

    fn discard_pixel(&mut self, block: usize) {
        if !self.s.pixel {
            return;
        }
        let always = self.s.m.bool(true);
        let void = self.s.t.void;
        self.s
            .op(block, "discard", Attr::NoUnwind, void, 82, &[always]);
    }

    fn edge_target(&mut self, from: usize, to: usize) -> usize {
        let start = self.block[to].expect("a branch target is reachable");
        if self.is_critical(from, to) {
            self.place_on_edge(from, to, start)
        } else {
            start
        }
    }

    fn is_critical(&self, from: usize, to: usize) -> bool {
        let reachable_entries = self.x.p.blocks[to]
            .preds
            .iter()
            .filter(|&&q| self.block[q].is_some());
        self.rpo[from] < self.rpo[to] && reachable_entries.count() >= 2
    }

    fn place_on_edge(&mut self, from: usize, to: usize, start: usize) -> usize {
        let on_edge = self.s.m.new_block();
        self.s.m.terminate(on_edge, Term::Br(start));
        self.edges.insert((from, to), on_edge);
        on_edge
    }
}
