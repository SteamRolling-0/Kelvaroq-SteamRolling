// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Lower, MEETING_MODE, MaskData, Stop, Val, Why, group_memory, unsupported};
use crate::emit::bitcode::Bin;
use crate::emit::sites::Synthetic;
use crate::gfx10::{Fields, Operand};
use crate::ir::{Inst, Reg};

impl Lower<'_> {
    pub(super) fn inst(&mut self, b: usize, i: usize) -> Result<(), Stop> {
        let p = self.x.p;
        let inst = &p.blocks[b].insts[i];
        let name = inst.name();
        let offset = inst.machine.offset;
        self.site = (b, i);
        self.mask_consumer = ["s_bcnt1_i32_", "s_ff1_i32_", "v_mbcnt_"]
            .iter()
            .any(|&start| name.starts_with(start));
        self.mask_as_data = match self.mask_data {
            MaskData::Console => true,
            MaskData::Host => {
                self.mask_consumer
                    || matches!(
                        name,
                        "s_cmp_eq_u32" | "s_cmp_lg_u32" | "s_cmp_eq_u64" | "s_cmp_lg_u64"
                    )
            }
            MaskData::None => self.uniform_test(inst),
        };
        let effect = is_effect(inst);

        let skippable = !self.left.is_empty()
            && !effect
            && match inst.fields {
                Fields::Smem { .. } | Fields::Buffer { .. } | Fields::Image { .. } => true,
                Fields::Flat { .. } => name.starts_with("global_load_"),
                Fields::Ds { .. } => name.starts_with("ds_read"),
                _ => false,
            };
        let live = if skippable {
            match self.gone(b).map_err(|why| unsupported(offset, why))? {
                Some(g) if !g.ended => Some(g.live),
                _ => None,
            }
        } else {
            None
        };
        let live = match self.wave_skip_vote(b, i).map_err(|why| unsupported(offset, why))? {
            Some(vote) => Some(match live {
                Some(l) => self.s.m.bin(self.cur, Bin::And, l, vote),
                None => vote,
            }),
            None => live,
        };

        let mut meet = false;
        if self.split_lds
            && group_memory(inst)
            && self
                .meetings
                .as_ref()
                .is_none_or(|(all, _)| all.get(b).copied().unwrap_or(false))
        {
            let skipped = self
                .lds_left
                .as_ref()
                .is_some_and(|l| l.reads.contains(&(b, i)));
            self.lds_meeting_count[usize::from(skipped)] += 1;
            meet = !skipped;
        }
        if live.is_none() || meet {
            self.close_span();
        }
        if meet {
            let c = self.cur;
            self.sync(c, b, MEETING_MODE, true);
        }

        if let Some(live) = live {
            if is_bvh(inst) {
                return self
                    .spanned(inst, live, |l| l.bvh(inst, b, i))
                    .map_err(|why| unsupported(offset, why));
            }
            if let Err(why) = self.spanned(inst, live, |l| l.lower_fields(inst, b, i)) {
                self.mark_missing(inst, why);
            }
            return Ok(());
        }
        if let Some(synthetic) = Synthetic::of(&inst.machine) {
            return self
                .synthetic(inst, b, i, synthetic)
                .map_err(|why| unsupported(offset, why));
        }
        let lowered = if self.from_scalars.evals.contains(&(b, i)) {
            self.evaluate_made(inst, b, i)
        } else if is_bvh(inst) {
            return self.bvh(inst, b, i).map_err(|why| unsupported(offset, why));
        } else {
            self.lower_fields(inst, b, i)
        };
        match lowered {
            Ok(()) => Ok(()),
            Err(why) if effect => Err(unsupported(offset, why)),
            Err(why) => {
                self.mark_missing(inst, why);
                Ok(())
            }
        }
    }

    fn lower_fields(&mut self, inst: &Inst, b: usize, i: usize) -> Result<(), Why> {
        let name = inst.name();
        match &inst.fields {
            Fields::Sop { .. } => self.lower_salu(inst),
            Fields::Sopp { .. } if name == "s_barrier" => {
                if !self.quiet_barriers.contains(&b) {
                    let mode = if self.writes_uav { 1 | 2 | 8 } else { 1 | 8 };
                    let c = self.cur;
                    self.sync(c, b, mode, false);
                }
                Ok(())
            }
            Fields::Sopp { .. } => Ok(()),
            Fields::Smem { .. } => self.lower_smem(inst, (b, i)),
            Fields::Valu(_) if name.starts_with("v_interp_") => {
                self.lower_interpolation(inst, (b, i))
            }
            Fields::Valu(_) => self.lower_valu(inst, b, i),
            Fields::Vintrp { .. } => self.lower_interpolation(inst, (b, i)),
            Fields::Image { .. } => self.lower_image(inst, b, i),
            Fields::Buffer { .. } => self.lower_buffer(inst, b, i),
            Fields::Exp { .. } => self.lower_export(b, i),
            Fields::Ds { .. } => self.lower_ds(inst, b, i),
            Fields::Flat { .. } if name.starts_with("global_") => self.lower_global(inst, b, i),
            Fields::Flat { .. } => Err("flat memory"),
        }
    }

    pub(super) fn mark_missing(&mut self, inst: &Inst, why: Why) {
        for &(_, w) in &inst.writes {
            self.vals.insert(w, Val::Missing(why));
            self.floats.remove(&w);
        }
    }

    fn evaluate_made(&mut self, inst: &Inst, b: usize, i: usize) -> Result<(), Why> {
        let guard = self.guard(b, i)?;
        let regs: Vec<u8> = match &inst.fields {
            Fields::Valu(v) => v
                .src
                .iter()
                .filter_map(|op| match *op {
                    Operand::Vector { reg, .. } => Some(reg),
                    _ => None,
                })
                .collect(),
            Fields::Buffer {
                addr: Operand::Vector { reg, dwords },
                offen,
                idxen,
                ..
            } if *offen || *idxen => (*reg..*reg + *dwords).collect(),
            Fields::Image { addr, .. } => addr
                .iter()
                .flat_map(|op| match *op {
                    Operand::Vector { reg, dwords } => reg..reg + dwords,
                    _ => 0..0,
                })
                .collect(),
            _ => Vec::new(),
        };
        let mut kept = Vec::new();
        for reg in regs {
            let Some(y) = inst.read(Reg::V(reg)) else {
                continue;
            };
            let Some(&number) = self.made.get(&y) else {
                continue;
            };
            if kept.iter().any(|&(z, _, _)| z == y) {
                continue;
            }
            let was = self.vals.insert(y, Val::I32(number));
            let float = self.floats.remove(&y);
            kept.push((y, was, float));
        }
        self.unguarded = true;
        let lowered = match inst.fields {
            Fields::Valu(_) => self.lower_valu(inst, b, i),
            Fields::Image { .. } => self.lower_image(inst, b, i),
            _ => self.lower_buffer(inst, b, i),
        };
        self.unguarded = false;
        for (y, was, float) in kept {
            if let Some(val) = was {
                self.vals.insert(y, val);
            } else {
                self.vals.remove(&y);
            }
            if let Some(f) = float {
                self.floats.insert(y, f);
            } else {
                self.floats.remove(&y);
            }
        }
        lowered?;
        for &(reg, w) in &inst.writes {
            let Some(&Val::I32(x)) = self.vals.get(&w) else {
                return Err("a value made of scalars without a number");
            };
            self.made.insert(w, x);
            let Some(g) = guard else { continue };
            let old = inst.read(reg);
            let was_read = old.is_some_and(|o| self.read_phis.contains(&o));
            let kept_value = match old.map(|o| self.i32_of(o)) {
                Some(Ok(value)) => value,
                _ => self.s.m.i32(0),
            };
            if let Some(o) = old
                && !was_read
            {
                self.read_phis.remove(&o);
            }
            let c = self.cur;
            let merged = self.s.m.select(c, g, x, kept_value);
            self.vals.insert(w, Val::I32(merged));
            self.floats.remove(&w);
        }
        Ok(())
    }
}

fn is_effect(inst: &Inst) -> bool {
    let name = inst.name();
    match inst.fields {
        Fields::Exp { .. } => true,
        Fields::Flat { .. } if !name.starts_with("global_load_") => true,
        Fields::Ds { .. }
            if !name.starts_with("ds_read")
                && !name.starts_with("ds_swizzle")
                && !name.contains("permute") =>
        {
            true
        }
        _ => name.contains("store") || name.contains("atomic") || name == "s_barrier",
    }
}

fn is_bvh(inst: &Inst) -> bool {
    matches!(inst.fields, Fields::Image { .. }) && inst.name().starts_with("image_bvh")
}
