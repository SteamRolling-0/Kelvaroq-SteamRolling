// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod dpp;
mod floats;
mod integers;
mod lanes;

use super::{LANE_MASK, Lower, Val, Why};
use crate::emit::bitcode::{Bin, V, pred};
use crate::gfx10::{Fields, Operand, Valu};
use crate::ir::{Inst, Reg};

use floats::{Accumulate, Cube, Division, Fused, Mix, OneSource, Pair, ThreeWay, ToFloat, ToInt};
use integers::{Relative, Shift64};
use lanes::Permute;

pub(super) const NEGATIVE_ZERO: u32 = 0x8000_0000;
pub(super) const ONE: u32 = 0x3F80_0000;

pub(super) mod dx {
    pub(in crate::emit::lower) const FABS: u32 = 6;
    pub(in crate::emit::lower) const SATURATE: u32 = 7;
    pub(in crate::emit::lower) const COS: u32 = 12;
    pub(in crate::emit::lower) const SIN: u32 = 13;
    pub(in crate::emit::lower) const EXP: u32 = 21;
    pub(in crate::emit::lower) const FRC: u32 = 22;
    pub(in crate::emit::lower) const LOG: u32 = 23;
    pub(in crate::emit::lower) const SQRT: u32 = 24;
    pub(in crate::emit::lower) const RSQRT: u32 = 25;
    pub(in crate::emit::lower) const ROUND_NE: u32 = 26;
    pub(in crate::emit::lower) const ROUND_NI: u32 = 27;
    pub(in crate::emit::lower) const ROUND_PI: u32 = 28;
    pub(in crate::emit::lower) const ROUND_Z: u32 = 29;
    pub(in crate::emit::lower) const FIRSTBIT_HI: u32 = 33;
    pub(in crate::emit::lower) const FIRSTBIT_SHI: u32 = 34;
    pub(in crate::emit::lower) const FMAX: u32 = 35;
    pub(in crate::emit::lower) const FMIN: u32 = 36;
    pub(in crate::emit::lower) const WAVE_GET_LANE_INDEX: u32 = 111;
    pub(in crate::emit::lower) const LEGACY_F16_TO_F32: u32 = 131;
}

impl Lower<'_> {
    pub(super) fn lower_valu(&mut self, inst: &Inst, b: usize, i: usize) -> Result<(), Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("the vector ALU entry reached without vector ALU fields")
        };
        if self.x.res.waterfall.compares.contains(&(b, i)) {
            self.constant_compare(inst, Some(true));
            return Ok(());
        }
        let name = inst.name();
        if let Some(rest) = name
            .strip_prefix("v_cmp_")
            .or_else(|| name.strip_prefix("v_cmpx_"))
        {
            return self.lower_vector_compare(inst, v, (b, i), rest);
        }
        let mut guard = self.guard(b, i)?;
        if let Some(d) = v.dpp {
            let (x, enable) = self.dpp(inst, d)?;
            guard = match (guard, enable) {
                (Some(g), Some(e)) => {
                    let c = self.cur;
                    Some(self.s.m.bin(c, Bin::And, g, e))
                }
                (g, e) => g.or(e),
            };
            self.src0 = Some(x);
        }
        self.free_mode = self.replays_result(inst);
        let lowered = self.lower_valu_by_name(inst, v, guard);
        self.free_mode = false;
        self.src0 = None;
        lowered
    }

    fn lower_vector_compare(
        &mut self,
        inst: &Inst,
        v: &Valu,
        site: (usize, usize),
        rest: &str,
    ) -> Result<(), Why> {
        let replay = self.replayed.compares.contains(&site) && self.reads_replayed(inst);
        self.free_mode = replay;
        let compared = match v.dpp {
            Some(_) => Err("a compare with DPP"),
            None => self.lower_compare(inst, rest),
        };
        self.free_mode = false;
        match compared {
            Ok(()) => {
                if replay
                    && let Some(Operand::Scalar { code, .. }) = v.dst
                    && let Some(low) = inst.write(Reg::S(code))
                {
                    self.free_masks.insert(low);
                }
            }
            Err(why) => {
                for &(_, written) in &inst.writes {
                    self.lane_bit_failures.insert(written, why);
                }
            }
        }
        compared
    }

    fn reads_replayed(&self, inst: &Inst) -> bool {
        crate::emit::made::operands(self.x.p, inst)
            .into_iter()
            .all(|reg| match reg {
                Reg::V(_) => inst.read(reg).is_some_and(|v| self.free.contains_key(&v)),
                _ => true,
            })
    }

    fn replays_result(&self, inst: &Inst) -> bool {
        match inst.writes[..] {
            [(Reg::V(_), written)] => {
                self.replayed.needed.contains(&written) && self.reads_replayed(inst)
            }
            _ => false,
        }
    }

    fn lower_valu_by_name(&mut self, inst: &Inst, v: &Valu, guard: Option<V>) -> Result<(), Why> {
        let name = inst.name();
        if let Some(lowered) = self.lower_half(inst, name, guard) {
            return lowered;
        }
        if let Some(rest) = name.strip_prefix("v_pk_") {
            return self.lower_packed(inst, rest, guard);
        }
        let start = self.cur;
        match name {
            "v_mad_u64_u32" => self.lower_mad_u64(inst, v, guard),
            "v_lshlrev_b64" => self.lower_shift64(inst, v, Shift64::Left, guard),
            "v_lshrrev_b64" => self.lower_shift64(inst, v, Shift64::Logical, guard),
            "v_ashrrev_i64" => self.lower_shift64(inst, v, Shift64::Arithmetic, guard),
            "v_ffbh_u32" => self.lower_first_bit_high(inst, false, guard),
            "v_ffbh_i32" => self.lower_first_bit_high(inst, true, guard),
            "v_mov_b32" => self.lower_vector_move(inst, v, guard),
            "v_swap_b32" => self.lower_vector_swap(inst, v, guard),
            "v_movrels_b32" => self.lower_relative_move(inst, v, Relative::Source, guard),
            "v_movreld_b32" => self.lower_relative_move(inst, v, Relative::Destination, guard),
            "v_movrelsd_b32" => self.lower_relative_move(inst, v, Relative::Both, guard),
            "v_add_co_u32" | "v_sub_co_u32" | "v_subrev_co_u32" | "v_add_co_ci_u32"
            | "v_sub_co_ci_u32" | "v_subrev_co_ci_u32" => {
                self.lower_vector_carry(inst, v, start, guard)
            }
            "v_cndmask_b32" => self.lower_mask_select(inst, v, start, guard),
            "v_add_f32" => self.lower_float_pair(inst, Pair::Add, guard),
            "v_sub_f32" => self.lower_float_pair(inst, Pair::Sub, guard),
            "v_subrev_f32" => self.lower_float_pair(inst, Pair::SubRev, guard),
            "v_mul_f32" => self.lower_float_pair(inst, Pair::Mul, guard),
            "v_mul_legacy_f32" => self.lower_float_pair(inst, Pair::Legacy, guard),
            "v_max_f32" => self.lower_float_pair(inst, Pair::Max, guard),
            "v_min_f32" => self.lower_float_pair(inst, Pair::Min, guard),
            "v_fma_f32" | "v_fmaak_f32" | "v_fmamk_f32" => {
                self.lower_float_fma(inst, Fused::Fma, guard)
            }
            "v_mad_f32" | "v_madak_f32" | "v_madmk_f32" => {
                self.lower_float_fma(inst, Fused::Mad, guard)
            }
            "v_mad_legacy_f32" => self.lower_float_fma(inst, Fused::MadLegacy, guard),
            "v_fmac_f32" => self.lower_float_accumulate(inst, v, Accumulate::Fmac, guard),
            "v_mac_f32" => self.lower_float_accumulate(inst, v, Accumulate::Mac, guard),
            "v_mac_legacy_f32" => {
                self.lower_float_accumulate(inst, v, Accumulate::MacLegacy, guard)
            }
            "v_max3_f32" => self.lower_float_three_way(inst, ThreeWay::Max, guard),
            "v_min3_f32" => self.lower_float_three_way(inst, ThreeWay::Min, guard),
            "v_med3_f32" => self.lower_float_three_way(inst, ThreeWay::Median, guard),
            "v_div_scale_f32" => self.lower_division_step(inst, v, Division::Scale, start, guard),
            "v_div_fmas_f32" => self.lower_division_step(inst, v, Division::Fmas, start, guard),
            "v_div_fixup_f32" => self.lower_division_step(inst, v, Division::Fixup, start, guard),
            "v_cubeid_f32" => self.lower_cube_coordinate(inst, Cube::Face, guard),
            "v_cubesc_f32" => self.lower_cube_coordinate(inst, Cube::S, guard),
            "v_cubetc_f32" => self.lower_cube_coordinate(inst, Cube::T, guard),
            "v_cubema_f32" => self.lower_cube_coordinate(inst, Cube::Major, guard),
            "v_rcp_f32" => self.lower_vector_reciprocal(inst, true, guard),
            "v_rcp_iflag_f32" => self.lower_vector_reciprocal(inst, false, guard),
            "v_rsq_f32" => self.lower_float_unary(inst, OneSource::Dx(dx::RSQRT), guard),
            "v_sqrt_f32" => self.lower_float_unary(inst, OneSource::Dx(dx::SQRT), guard),
            "v_log_f32" => self.lower_float_unary(inst, OneSource::Dx(dx::LOG), guard),
            "v_exp_f32" => self.lower_float_unary(inst, OneSource::Dx(dx::EXP), guard),
            "v_trunc_f32" => self.lower_float_unary(inst, OneSource::Dx(dx::ROUND_Z), guard),
            "v_floor_f32" => self.lower_float_unary(inst, OneSource::Dx(dx::ROUND_NI), guard),
            "v_ceil_f32" => self.lower_float_unary(inst, OneSource::Dx(dx::ROUND_PI), guard),
            "v_rndne_f32" => self.lower_float_unary(inst, OneSource::Dx(dx::ROUND_NE), guard),
            "v_fract_f32" => self.lower_float_unary(inst, OneSource::Fraction, guard),
            "v_sin_f32" => self.lower_float_unary(inst, OneSource::Turns { cosine: false }, guard),
            "v_cos_f32" => self.lower_float_unary(inst, OneSource::Turns { cosine: true }, guard),
            "v_cvt_i32_f32" => self.lower_float_to_int(inst, ToInt::Signed, guard),
            "v_cvt_u32_f32" => self.lower_float_to_int(inst, ToInt::Unsigned, guard),
            "v_cvt_flr_i32_f32" => self.lower_float_to_int(inst, ToInt::Floor, guard),
            "v_cvt_rpi_i32_f32" => self.lower_float_to_int(inst, ToInt::Nearest, guard),
            "v_cvt_f32_i32" => self.lower_to_float(inst, ToFloat::Signed, guard),
            "v_cvt_f32_u32" => self.lower_to_float(inst, ToFloat::Unsigned, guard),
            "v_cvt_f32_ubyte0" => self.lower_to_float(inst, ToFloat::Byte(0), guard),
            "v_cvt_f32_ubyte1" => self.lower_to_float(inst, ToFloat::Byte(1), guard),
            "v_cvt_f32_ubyte2" => self.lower_to_float(inst, ToFloat::Byte(2), guard),
            "v_cvt_f32_ubyte3" => self.lower_to_float(inst, ToFloat::Byte(3), guard),
            "v_cvt_f32_f64" => self.lower_to_float(inst, ToFloat::Double, guard),
            "v_fma_mix_f32" => self.lower_mixed_fma(inst, v, Mix::Single, guard),
            "v_fma_mixlo_f16" => self.lower_mixed_fma(inst, v, Mix::Low, guard),
            "v_fma_mixhi_f16" => self.lower_mixed_fma(inst, v, Mix::High, guard),
            "v_cvt_pkrtz_f16_f32" => self.lower_pack_toward_zero(inst, guard),
            "v_pack_b32_f16" => self.lower_pack_halves(inst, v, guard),
            "v_permlane16_b32" => self.lower_lane_permute(inst, Permute::Row, guard),
            "v_permlanex16_b32" => self.lower_lane_permute(inst, Permute::OtherRow, guard),
            "v_readlane_b32" => self.lower_lane_read(inst, guard),
            "v_writelane_b32" => self.lower_lane_write(inst, v, start, guard),
            "v_readfirstlane_b32" => self.lower_first_lane_read(inst, v, guard),
            _ => {
                let x = self.lower_vector_int(inst, name)?;
                self.write_int(inst, x, guard)
            }
        }
    }

    fn record_carry_bit(&mut self, inst: &Inst, v: &Valu, carry: V) {
        if let Some(Operand::Scalar { code, .. }) = v.carry
            && let Some(low) = inst.write(Reg::S(code))
        {
            self.lane_bits.insert(low, carry);
        }
        self.leave_mask_dwords_missing(inst);
    }

    fn leave_mask_dwords_missing(&mut self, inst: &Inst) {
        for &(_, written) in &inst.writes {
            self.vals.entry(written).or_insert(Val::Missing(LANE_MASK));
        }
    }

    fn read_or_zero(&mut self, inst: &Inst, reg: Reg) -> Result<V, Why> {
        match inst.read(reg) {
            Some(held) => self.i32_of(held),
            None => Ok(self.s.m.i32(0)),
        }
    }

    pub(super) fn flip_float_sign(&mut self, f: V) -> V {
        let negative_zero = self.s.m.f32(NEGATIVE_ZERO);
        let c = self.cur;
        self.s.m.bin(c, Bin::Sub, negative_zero, f)
    }

    pub(super) fn is_nan_f32(&mut self, f: V) -> V {
        let [low_31, infinity] = [0x7FFF_FFFF, 0x7F80_0000].map(|k| self.s.m.i32(k));
        let bits = self.as_int(f);
        let c = self.cur;
        let magnitude = self.s.m.bin(c, Bin::And, bits, low_31);
        self.s.m.cmp(c, pred::IUGT, magnitude, infinity)
    }

    pub(super) fn fraction_below_one(&mut self, a: V, threshold: u32, fallback: u32) -> V {
        let fraction = self.unary(dx::FRC, a);
        let limit = self.s.m.f32(threshold);
        let below = self.s.m.f32(fallback);
        let c = self.cur;
        let reached = self.s.m.cmp(c, pred::OGE, fraction, limit);
        self.s.m.select(c, reached, below, fraction)
    }

    pub(super) fn sine_of_turns(&mut self, x: V, cosine: bool) -> V {
        let (wave, node) = if cosine {
            (dx::COS, 0x3E80_0000)
        } else {
            (dx::SIN, 0x3F00_0000)
        };
        let zero = self.s.m.f32(0);
        let part = self.part_of_turn(x, zero);
        let radians = self.s.m.f32(super::TWO_PI.to_bits());
        let c = self.cur;
        let angle = self.s.m.bin(c, Bin::Mul, part, radians);
        let value = self.unary(wave, angle);
        let node = self.s.m.f32(node);
        let distance = self.unary(dx::FABS, part);
        let on_node = self.s.m.cmp(c, pred::OEQ, distance, node);
        self.s.m.select(c, on_node, zero, value)
    }

    fn part_of_turn(&mut self, x: V, zero: V) -> V {
        let whole = self.unary(dx::ROUND_NE, x);
        let (c, m) = (self.cur, &mut self.s.m);
        let within = m.bin(c, Bin::Sub, x, whole);
        let signed_zero = m.cmp(c, pred::OEQ, x, zero);
        m.select(c, signed_zero, x, within)
    }

    fn legacy_product(&mut self, inst: &Inst, a: V, b: V) -> V {
        let square = self.same_float_sources(inst, 0, 1);
        let c = self.cur;
        let product = self.s.m.bin(c, Bin::Mul, a, if square { a } else { b });
        if square {
            return product;
        }
        let zero = self.s.m.f32(0);
        let [a_zero, b_zero] = [a, b].map(|x| self.s.m.cmp(c, pred::OEQ, x, zero));
        let either = self.s.m.bin(c, Bin::Or, a_zero, b_zero);
        self.s.m.select(c, either, zero, product)
    }
}
