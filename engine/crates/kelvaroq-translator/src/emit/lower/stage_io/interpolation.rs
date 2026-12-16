// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::{Eval, Lower, Val, Why, input_packs, packed_half};
use super::interp_mode;
use crate::emit::bitcode::{Bin, V};
use crate::gfx10::{Fields, Operand};
use crate::io::{Attribute, Barycentric, Interp};
use crate::ir::{Inst, Reg};
use crate::native::StageIo;
use crate::resource::Site;

const NO_FORM: Why = "an interpolation";
const NO_HALF: Why = "a packed input half no element holds";
const ONE: u32 = 0x3F80_0000;

struct Operands {
    dst: u8,
    coordinate: Option<Operand>,
    accumulator: Option<Operand>,
}

#[derive(Clone, Copy)]
struct ChannelRecipe {
    eval: Eval,
    addend: Option<V>,
}

struct Packing {
    two_rows: bool,
    pairs: Vec<(u8, Option<u8>)>,
}

impl Lower<'_> {
    pub(in crate::emit::lower) fn lower_interpolation(
        &mut self,
        inst: &Inst,
        site: Site,
    ) -> Result<(), Why> {
        let plan = *self
            .interps
            .get(&site)
            .ok_or("the first half of an interpolation")?;
        let operands = operands_of(inst)?;
        let how = self.interp_evaluation(inst, site, plan, &operands)?;
        let x = self.interpolation_dword(inst, operands.dst, attribute_of(plan), how)?;
        self.write(inst, Reg::V(operands.dst), x, None);
        Ok(())
    }

    fn interp_evaluation(
        &mut self,
        inst: &Inst,
        site: Site,
        plan: &Interp,
        operands: &Operands,
    ) -> Result<ChannelRecipe, Why> {
        let plain = |eval| ChannelRecipe { eval, addend: None };
        match *plan {
            Interp::Interpolated {
                attribute,
                barycentric,
                ..
            } => {
                let mode = interp_mode(barycentric).ok_or("pull-model interpolation")?;
                if !self.interp_weighed_per_vertex(site, plan, attribute.row) {
                    return Ok(plain(Eval::Mode(mode)));
                }
                let i = self.barycentric_float(barycentric, 0)?;
                let j = self.barycentric_float(barycentric, 1)?;
                Ok(plain(Eval::Weights {
                    p0: true,
                    i: Some(i),
                    j: Some(j),
                }))
            }
            Interp::Vertex { vertex: 2, .. } => Ok(plain(Eval::Mode(1))),
            Interp::Vertex { attribute, vertex } if self.interpolated(attribute.row) => {
                let one = self.s.m.f32(ONE);
                let (i, j) = if vertex == 0 {
                    (Some(one), None)
                } else {
                    (None, Some(one))
                };
                Ok(plain(Eval::Weights { p0: false, i, j }))
            }
            Interp::Vertex { .. } => Err("a non-provoking vertex value"),
            Interp::Weighted { .. } if inst.name().starts_with("v_interp_p1") => {
                let i = self.interp_operand_float(inst, operands.coordinate)?;
                Ok(plain(Eval::Weights {
                    p0: true,
                    i: Some(i),
                    j: None,
                }))
            }
            Interp::Weighted { .. } => {
                let old = self.interp_operand_float(inst, operands.accumulator)?;
                let j = self.interp_operand_float(inst, operands.coordinate)?;
                Ok(ChannelRecipe {
                    eval: Eval::Weights {
                        p0: false,
                        i: None,
                        j: Some(j),
                    },
                    addend: Some(old),
                })
            }
        }
    }

    fn interp_weighed_per_vertex(&mut self, site: Site, plan: &Interp, row: u8) -> bool {
        if !crate::io::interp_halves() {
            return self.per_vertex(row);
        }
        let rows = self.interp_rows(site, plan);
        let by_vertex = self.vertex_rows();
        rows.iter().any(|r| by_vertex.contains(r))
    }

    fn barycentric_float(&mut self, kind: Barycentric, index: u8) -> Result<V, Why> {
        match self.barycentric(kind, index) {
            Val::I32(x) => Ok(self.as_float(x)),
            Val::Missing(why) => Err(why),
            Val::Bit(_) => unreachable!("a barycentric is loaded as a dword"),
        }
    }

    fn interp_operand_float(&mut self, inst: &Inst, op: Option<Operand>) -> Result<V, Why> {
        let op = op.ok_or("an interpolation operand")?;
        let x = self.operand(inst, &op)?;
        Ok(self.as_float(x))
    }

    fn interpolation_dword(
        &mut self,
        inst: &Inst,
        dst: u8,
        attribute: Attribute,
        how: ChannelRecipe,
    ) -> Result<V, Why> {
        let name = inst.name();
        let narrow = name.ends_with("_f16");
        let Some(packing) = self.input_packing(attribute.row) else {
            if narrow || attribute.high {
                return Err("a 16-bit read of a 32-bit input");
            }
            let f = self.input_channel_total(attribute.row, attribute.channel, how)?;
            return Ok(self.as_int(f));
        };
        let low_half = 2 * attribute.channel;
        let named_half = low_half + u8::from(attribute.high);
        if name == "v_interp_p1ll_f16" {
            let f = self
                .input_half_value(&packing, attribute.row, named_half, how)?
                .ok_or(NO_HALF)?;
            return Ok(self.as_int(f));
        }
        if narrow {
            let f = self
                .input_half_value(&packing, attribute.row, named_half, how)?
                .ok_or(NO_HALF)?;
            let bits = self.f16_narrow(f);
            return Ok(self.replace_low_half(inst, dst, bits));
        }
        if matches!(how.eval, Eval::Mode(1)) {
            let zero = self.s.m.i32(0);
            let low = self.input_half_rounded(&packing, attribute.row, low_half, how)?;
            let low = low.unwrap_or(zero);
            let high = self.input_half_rounded(&packing, attribute.row, low_half + 1, how)?;
            let high = high.unwrap_or(zero);
            let sixteen = self.s.m.i32(16);
            let c = self.cur;
            let upper = self.s.m.bin(c, Bin::Shl, high, sixteen);
            return Ok(self.s.m.bin(c, Bin::Or, low, upper));
        }
        Err("32-bit interpolation of a 16-bit input")
    }

    fn input_packing(&self, row: u8) -> Option<Packing> {
        let io = &self.x.native.io;
        let StageIo::Ps { inputs, .. } = io else {
            return None;
        };
        let input = inputs.iter().find(|i| i.row == row && i.fp16)?;
        let pairs = if input.pack2 {
            input_packs(io, &self.s.inputs)
        } else {
            Vec::new()
        };
        Some(Packing {
            two_rows: input.pack2,
            pairs,
        })
    }

    fn input_half_value(
        &mut self,
        packing: &Packing,
        row: u8,
        half: u8,
        how: ChannelRecipe,
    ) -> Result<Option<V>, Why> {
        let source = if packing.two_rows {
            packed_half(&self.s.inputs, &packing.pairs, row, half)
        } else {
            half.is_multiple_of(2).then_some((row, half / 2))
        };
        match source {
            Some((row, channel)) => self.input_channel_total(row, channel, how).map(Some),
            None => Ok(None),
        }
    }

    fn input_half_rounded(
        &mut self,
        packing: &Packing,
        row: u8,
        half: u8,
        how: ChannelRecipe,
    ) -> Result<Option<V>, Why> {
        let value = self.input_half_value(packing, row, half, how)?;
        Ok(value.map(|f| self.f16_narrow(f)))
    }

    fn input_channel_total(&mut self, row: u8, channel: u8, how: ChannelRecipe) -> Result<V, Why> {
        let bits = self.eval_channel(row, channel, how.eval)?;
        let f = self.as_float(bits);
        let Some(addend) = how.addend else {
            return Ok(f);
        };
        let c = self.cur;
        Ok(self.s.m.bin(c, Bin::Add, addend, f))
    }
}

fn operands_of(inst: &Inst) -> Result<Operands, Why> {
    let (dst, coordinate, accumulator) = match &inst.fields {
        Fields::Vintrp { dst, src, .. } => (*dst, Some(*src), Some(*dst)),
        Fields::Valu(v) => {
            if v.abs != 0 || v.neg != 0 {
                return Err("interpolation operand modifiers");
            }
            let dst = v.dst.ok_or(NO_FORM)?;
            (dst, v.src.get(1).copied(), v.src.get(2).copied())
        }
        _ => unreachable!("only VINTRP and VOP3 interpolations come here"),
    };
    let Operand::Vector { reg, .. } = dst else {
        return Err(NO_FORM);
    };
    Ok(Operands {
        dst: reg,
        coordinate,
        accumulator,
    })
}

fn attribute_of(plan: &Interp) -> Attribute {
    match plan {
        Interp::Interpolated { attribute, .. }
        | Interp::Vertex { attribute, .. }
        | Interp::Weighted { attribute } => *attribute,
    }
}
