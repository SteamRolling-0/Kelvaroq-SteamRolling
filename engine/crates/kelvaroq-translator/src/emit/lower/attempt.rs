// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::half_ops::mode_after;
use super::{
    HAZARDS, LANE_PAIRS, LOOP_MEET, Lower, Lowered, MEETING_MODE, MaskData, QUAD_MASK, Stop, Val,
    group_memory, own_loop_tests, unsupported,
};
use crate::emit::bitcode::Attr;
use crate::emit::counted::Counted;
use crate::emit::shader::{Mesh, USER_QUAD_MASK};
use crate::ir::{EXEC, Reg};
use crate::native::RootType;

impl Lower<'_> {
    pub(super) fn run(mut self) -> Result<Lowered, Stop> {
        self.exec_traps()?;
        self.direct = self.direct_places();
        self.halves_only = self.places_read_as_halves();
        let order = crate::ir::reverse_postorder(&self.x.p.blocks);
        for (rank, &b) in order.iter().enumerate() {
            self.rpo[b] = rank;
        }
        for (k, &b) in order.iter().enumerate() {
            self.block[b] = Some(if k == 0 {
                self.s.entry
            } else {
                self.s.m.new_block()
            });
        }
        self.count_headers(&order);
        self.nest_removed_branches();
        self.prologue()?;
        self.early = self.plan_early_outputs();
        for &b in &order {
            self.lower_block(b)?;
        }
        debug_assert!(
            self.counted_ahead.is_empty(),
            "a latch counted ahead never went back"
        );
        self.fill_phis()?;
        self.settle_left()?;
        self.barriers_together()?;
        if self.joins_waiting() {
            return Err(unsupported(0, "a join made after the joins were filled"));
        }
        self.note_loop_meetings();
        if LANE_PAIRS.get() {
            self.s
                .pair_lanes(MEETING_MODE)
                .map_err(|why| unsupported(0, why))?;
        }
        self.write_module()
    }

    fn count_headers(&mut self, order: &[usize]) {
        let p = self.x.p;
        let mut counted: Option<Counted> = None;
        for &b in order {
            let (block, rpo) = (&self.block, &self.rpo);
            let back = |q: usize| block[q].is_some() && rpo[b] <= rpo[q];
            if !p.blocks[b].preds.iter().any(|&q| back(q)) {
                continue;
            }
            if counted
                .get_or_insert_with(|| Counted::new(p))
                .passes(b, back)
                .is_some()
            {
                continue;
            }
            let (start, i32t) = (self.block[b].expect("a reachable header"), self.s.t.i32);
            let count = self.s.m.phi(start, i32t);
            self.counters.insert(b, (count, Vec::new()));
        }
    }

    fn nest_removed_branches(&mut self) {
        if self.left.is_empty() {
            return;
        }
        for (k, site) in self.left.iter().enumerate() {
            let rank = self.rpo[site.block];
            if rank == usize::MAX {
                continue;
            }
            for (b, &inside) in site.region.iter().enumerate() {
                if inside && self.inner[b].is_none_or(|j| self.rpo[self.left[j].block] < rank) {
                    self.inner[b] = Some(k);
                }
            }
        }
        self.ways = crate::ir::ways(self.x.p);
    }

    fn prologue(&mut self) -> Result<(), Stop> {
        self.cur = self.s.entry;
        self.find_sections();
        self.load_inputs()?;
        if self.s.pixel && QUAD_MASK.get() {
            self.kill_outside_quad_mask();
        }
        match self.s.mesh {
            Some(mesh) => self.start_mesh(mesh),
            None => Ok(()),
        }
    }

    fn kill_outside_quad_mask(&mut self) {
        let Some(position) = self.s.inputs.iter().position(|e| e.kind == 3) else {
            panic!("the quad-mask variant without the SV_Position Lower::new adds")
        };
        let mask = self.host_word(RootType::Other(USER_QUAD_MASK), 0, 0);
        let entry = self.s.entry;
        self.s.kill_by_quad_mask(entry, position, mask);
    }

    fn start_mesh(&mut self, mesh: Mesh) -> Result<(), Stop> {
        self.open_mesh(mesh).map_err(|why| unsupported(0, why))?;
        self.block[0] = Some(self.cur);
        Ok(())
    }

    fn lower_block(&mut self, b: usize) -> Result<(), Stop> {
        let p = self.x.p;
        self.cur = self.block[b].expect("a block in reverse postorder is reachable");
        self.cur_ir = b;
        self.exported[b] = self.enters_exported(b);
        self.open_phis(b);
        self.meet_lds(b, false);
        if b == 0 {
            self.early_after(0, super::early_outputs::ENTRY)?;
        }
        self.mode16 = self.entry_modes[b];
        let insts = &p.blocks[b].insts;
        let mut i = 0;
        while i < insts.len() {
            let inst = &insts[i];
            if LANE_PAIRS.get() && group_memory(inst) {
                let mode = self.s.m.i32(8);
                let (c, void) = (self.cur, self.s.t.void);
                self.s
                    .op(c, "barrier", Attr::NoDuplicate, void, 80, &[mode]);
            }
            self.inst(b, i)?;
            self.early_after(b, i)?;
            self.mode16 = mode_after(inst, self.mode16);
            let Some(end) = self
                .sections
                .get(&b)
                .and_then(|of| of.get(&i))
                .map(|section| section.end)
            else {
                i += 1;
                continue;
            };
            self.close_span();
            for (j, step) in insts.iter().enumerate().take(end).skip(i + 1) {
                self.section_step(b, i, j);
                self.mode16 = mode_after(step, self.mode16);
            }
            i = end;
        }
        self.close_span();
        self.early_check()?;
        self.mask_as_data = self.mask_data == MaskData::Console;
        self.meet_lds(b, true);
        self.tail[b] = Some(self.cur);
        self.exit(b)
    }

    fn enters_exported(&self, b: usize) -> bool {
        let mut preds = self.x.p.blocks[b]
            .preds
            .iter()
            .filter(|&&q| self.block[q].is_some())
            .peekable();
        preds.peek().is_some() && preds.all(|&q| self.exported[q] || self.holds_final_export(q))
    }

    pub(super) fn holds_final_export(&self, b: usize) -> bool {
        self.exports
            .values()
            .any(|e| e.done && e.site.0 == b && e.site.1 < self.x.p.blocks[b].insts.len())
    }

    pub(super) fn joins_waiting(&self) -> bool {
        [
            self.pending_masks.len(),
            self.made_phis.len(),
            self.data_phis.len(),
            self.free_phis.len(),
        ]
        .iter()
        .any(|&waiting| waiting > 0)
    }

    fn open_phis(&mut self, b: usize) {
        let p = self.x.p;
        let (c, i1, i32t) = (self.cur, self.s.t.i1, self.s.t.i32);
        for (i, phi) in p.blocks[b].phis.iter().enumerate() {
            let v = phi.value;
            let val = if matches!(phi.reg, Reg::S(r) if r == EXEC || r == EXEC + 1) {
                Val::Missing("a lane mask")
            } else if let Some(&why) = self.missing_phis.get(&v) {
                Val::Missing(why)
            } else if phi.reg == Reg::Scc {
                let x = self.s.m.phi(c, i1);
                self.data_phis.push((x, b, i));
                Val::Bit(x)
            } else {
                let x = self.s.m.phi(c, i32t);
                self.data_phis.push((x, b, i));
                Val::I32(x)
            };
            if self.from_scalars.makes.contains(&v) {
                let number = self.s.m.phi(c, i32t);
                self.made_phis.push((number, b, i));
                self.made.insert(v, number);
            }
            self.vals.insert(v, val);
            if self.replayed.needed.contains(&v) && !self.missing_phis.contains_key(&v) {
                let replay = self.s.m.phi(c, i32t);
                self.free_phis.push((replay, b, i));
                self.free.insert(v, replay);
            }
        }
    }

    fn meet_lds(&mut self, b: usize, at_exit: bool) {
        let Some(m) = self
            .meetings
            .as_ref()
            .and_then(|(_, by_block)| by_block.get(b))
        else {
            return;
        };
        if !(if at_exit { m.exit } else { m.start }) {
            return;
        }
        let skipped = self.lds_left.as_ref().is_some_and(|l| {
            let of = if at_exit { &l.exit } else { &l.start };
            of.get(b).copied().unwrap_or(false)
        });
        self.lds_meeting_count[usize::from(skipped)] += 1;
        if !skipped {
            self.lds_meeting();
        }
    }

    fn note_loop_meetings(&self) {
        if self.halves.is_none() || self.meets.is_empty() {
            return;
        }
        let Some(tests) = own_loop_tests(self.x.st) else {
            return;
        };
        if self
            .meets
            .iter()
            .any(|&b| tests.get(b).copied().unwrap_or(false))
        {
            HAZARDS.set(HAZARDS.get() | LOOP_MEET);
        }
    }

    fn write_module(mut self) -> Result<Lowered, Stop> {
        let user_data = self.user_reads.values().copied().collect();
        self.s.samplers = self.samplers.len() as u32;
        let root_cbvs = self.s.root_cbvs.iter().map(|r| r.0).collect();
        let root_srvs = self.s.root_srvs.iter().map(|r| r.0).collect();
        let root_uavs = self.s.root_uavs.iter().map(|r| r.0).collect();
        let (cmp_samplers, wave_size) = (self.s.cmp_samplers, self.s.wave_size);
        crate::emit::mesh_prune::leave_out(&mut self.s).map_err(|why| unsupported(0, why))?;
        if self.s.pixel && crate::io::interp_halves() {
            self.s.one_mode_per_row();
        }
        let group_dwords = self.s.group_dwords();
        let direct_cbvs = self.direct_cbvs();
        let dxil = {
            let _zone = kelvaroq_tracy::zone!("shader: write DXIL");
            self.s.finish()
        };
        Ok(Lowered {
            dxil,
            cmp_samplers,
            root_cbvs,
            root_srvs,
            root_uavs,
            half_views: self.half_views.into_iter().collect(),
            half_accesses: self.half_accesses,
            constant_reads: self
                .constant_reads
                .into_iter()
                .map(|((slot, dword), (end, computed))| (slot, dword, end, computed))
                .collect(),
            slot_views: self.slot_entries.into_iter().collect(),
            direct_cbvs,
            lds_meetings: self.lds_meeting_count,
            user_data,
            samplers: self.samplers,
            wave_size,
            group_dwords,
        })
    }
}
