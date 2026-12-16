// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::register_set::{RegisterSet, slot};
use super::{EXEC, Inst, M0, PARKED, Program, Reg, VCC};
use crate::ShaderError;
use crate::gfx10::{Encoding, Fields, Instruction, NULL, Operand, Valu};

pub(super) type RegisterLists = (Vec<Reg>, Vec<Reg>);

const VCCZ: u8 = 251;
const EXECZ: u8 = 252;
const SCC_SOURCE: u8 = 253;
const LDS_DIRECT: u8 = 254;

pub(super) fn effects(
    inst: &Instruction,
    fields: &Fields,
    name: &'static str,
    lanes: u8,
    vgprs: u16,
) -> Result<Option<RegisterLists>, ShaderError> {
    if has_no_effect(name) {
        return Ok(None);
    }
    let mut lists = Collector::new(inst.offset, lanes, vgprs, true);
    lists.record(inst.encoding, fields, name)?;
    Ok(Some((lists.reads, lists.writes)))
}

pub(crate) fn operand_reads(p: &Program, inst: &Inst) -> Vec<Reg> {
    let lanes = 1 + u8::from(p.wave64);
    if let Some(site) = crate::emit::sites::Synthetic::of(&inst.machine) {
        return site.operand_reads(lanes);
    }
    let name = inst.name();
    if has_no_effect(name) {
        return Vec::new();
    }
    let mut lists = Collector::new(inst.machine.offset, lanes, p.vgprs, false);
    match lists.record(inst.machine.encoding, &inst.fields, name) {
        Ok(()) => lists.reads,
        Err(_) => Vec::new(),
    }
}

fn has_no_effect(name: &str) -> bool {
    matches!(
        name,
        "s_nop"
            | "s_waitcnt"
            | "s_waitcnt_vscnt"
            | "s_waitcnt_vmcnt"
            | "s_waitcnt_expcnt"
            | "s_waitcnt_lgkmcnt"
            | "s_waitcnt_depctr"
            | "s_wait_idle"
            | "s_inst_prefetch"
            | "s_clause"
            | "s_setprio"
            | "s_sleep"
            | "s_ttracedata"
            | "s_ttracedata_imm"
            | "s_incperflevel"
            | "s_decperflevel"
            | "v_nop"
            | "v_pipeflush"
            | "v_clrexcp"
    )
}

fn sets_scc(encoding: Encoding, name: &str) -> bool {
    match encoding {
        Encoding::Sopc => true,
        Encoding::Sopk => name.starts_with("s_cmpk_") || name == "s_addk_i32",
        _ => {
            name.contains("saveexec")
                || name.contains("wrexec")
                || matches!(
                    name.split('_').nth(1),
                    Some(
                        "add"
                            | "sub"
                            | "addc"
                            | "subb"
                            | "min"
                            | "max"
                            | "and"
                            | "or"
                            | "xor"
                            | "andn2"
                            | "orn2"
                            | "nand"
                            | "nor"
                            | "xnor"
                            | "lshl"
                            | "lshr"
                            | "ashr"
                            | "bfe"
                            | "absdiff"
                            | "lshl1"
                            | "lshl2"
                            | "lshl3"
                            | "lshl4"
                            | "not"
                            | "wqm"
                            | "bcnt0"
                            | "bcnt1"
                            | "quadmask"
                            | "abs"
                    )
                )
        }
    }
}

fn returned(data: &Operand, name: &str) -> Operand {
    match *data {
        Operand::Vector { reg, dwords } if name.contains("cmpswap") => {
            Operand::Vector { reg, dwords: dwords / 2 }
        }
        other => other,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Read,
    Write,
}

struct Collector {
    at: usize,
    lanes: u8,
    vgprs: u16,
    keep_writes: bool,
    reads: Vec<Reg>,
    writes: Vec<Reg>,
    seen: RegisterSet,
}

impl Collector {
    fn new(at: usize, lanes: u8, vgprs: u16, keep_writes: bool) -> Self {
        Collector {
            at,
            lanes,
            vgprs,
            keep_writes,
            reads: Vec::with_capacity(16),
            writes: if keep_writes { Vec::with_capacity(8) } else { Vec::new() },
            seen: RegisterSet::default(),
        }
    }

    fn refuse(&self, name: &'static str) -> ShaderError {
        ShaderError::Unsupported { offset: self.at, what: name }
    }

    fn out_of_bounds(&self) -> ShaderError {
        ShaderError::Isa { offset: self.at, reason: "register range out of bounds" }
    }

    fn add(&mut self, reg: Reg, side: Side) {
        match side {
            Side::Read => {
                if self.seen.insert(slot(reg)) {
                    self.reads.push(reg);
                }
            }
            Side::Write => {
                if self.keep_writes {
                    self.writes.push(reg);
                }
            }
        }
    }

    fn mask(&mut self, low: u8, side: Side) {
        for k in 0..self.lanes {
            self.add(Reg::S(low + k), side);
        }
    }

    fn put(&mut self, op: &Operand, side: Side) -> Result<(), ShaderError> {
        match *op {
            Operand::Scalar { code: NULL, .. } => {}
            Operand::Scalar { code, dwords } => {
                let room: u16 = if code < PARKED { 128 } else { 256 };
                let end = u16::from(code) + u16::from(dwords);
                if end > room {
                    return Err(self.out_of_bounds());
                }
                for code in u16::from(code)..end {
                    self.add(Reg::S(code as u8), side);
                }
            }
            Operand::Vector { reg, dwords } => {
                let end = u16::from(reg) + u16::from(dwords);
                if end > 256 {
                    return Err(self.out_of_bounds());
                }
                for n in u16::from(reg)..end {
                    self.add(Reg::V(n as u8), side);
                }
            }
            Operand::Const(VCCZ) => self.mask(VCC, side),
            Operand::Const(EXECZ) => self.mask(EXEC, side),
            Operand::Const(SCC_SOURCE) => self.add(Reg::Scc, side),
            Operand::Const(LDS_DIRECT) => self.add(Reg::S(M0), side),
            Operand::Const(_) | Operand::Literal(_) | Operand::Attr { .. } => {}
        }
        Ok(())
    }

    fn put_relative(&mut self, op: &Operand, side: Side) -> Result<(), ShaderError> {
        match *op {
            Operand::Vector { reg, .. } if u16::from(reg) < self.vgprs => {
                for n in u16::from(reg)..self.vgprs.min(256) {
                    self.add(Reg::V(n as u8), side);
                }
                Ok(())
            }
            _ => Err(ShaderError::Isa {
                offset: self.at,
                reason: "relative VGPR base outside the program's VGPRs",
            }),
        }
    }

    fn place(&mut self, op: &Operand, side: Side, relative: bool) -> Result<(), ShaderError> {
        if relative { self.put_relative(op, side) } else { self.put(op, side) }
    }

    fn record(
        &mut self,
        encoding: Encoding,
        fields: &Fields,
        name: &'static str,
    ) -> Result<(), ShaderError> {
        match fields {
            Fields::Sop { dst, src, .. } => {
                return self.scalar_alu(encoding, name, dst.as_ref(), src);
            }
            Fields::Sopp { .. } => return self.program_control(name),
            Fields::Smem { data, base, soffset, .. } => {
                return self.scalar_memory(name, data.as_ref(), base, soffset);
            }
            Fields::Valu(valu) => self.vector_alu(name, valu)?,
            Fields::Vintrp { dst, src, .. } => {
                self.put(src, Side::Read)?;
                self.add(Reg::S(M0), Side::Read);
                self.put(dst, Side::Write)?;
            }
            Fields::Ds { dst, addr, data, gds, .. } => {
                if let Some(addr) = addr {
                    self.put(addr, Side::Read)?;
                }
                for op in data {
                    self.put(op, Side::Read)?;
                }
                if let Some(dst) = dst {
                    self.put(dst, Side::Write)?;
                }
                let ordered = matches!(name, "ds_ordered_count" | "ds_append" | "ds_consume");
                if *gds || ordered || name.starts_with("ds_gws") || name.contains("addtid") {
                    self.add(Reg::S(M0), Side::Read);
                }
            }
            Fields::Buffer { data, addr, rsrc, soffset, offen, idxen, lds, cache, .. } => {
                if *offen || *idxen {
                    self.put(addr, Side::Read)?;
                }
                self.put(rsrc, Side::Read)?;
                self.put(soffset, Side::Read)?;
                if *lds {
                    self.add(Reg::S(M0), Side::Read);
                }
                if let Some(data) = data {
                    self.buffer_data(name, data, *lds, cache.glc)?;
                }
            }
            Fields::Image { data, addr, rsrc, sampler, cache, .. } => {
                for op in addr {
                    self.put(op, Side::Read)?;
                }
                self.put(rsrc, Side::Read)?;
                if let Some(sampler) = sampler {
                    self.put(sampler, Side::Read)?;
                }
                if name.contains("_store") {
                    self.put(data, Side::Read)?;
                } else if name.contains("_atomic_") {
                    self.atomic(name, data, cache.glc)?;
                } else {
                    self.put(data, Side::Write)?;
                }
            }
            Fields::Flat { dst, addr, data, saddr, .. } => {
                for op in [addr, data, saddr].into_iter().flatten() {
                    self.put(op, Side::Read)?;
                }
                if let Some(dst) = dst {
                    self.put(dst, Side::Write)?;
                }
            }
            Fields::Exp { src, .. } => {
                for op in src.iter().flatten() {
                    self.put(op, Side::Read)?;
                }
            }
        }
        self.mask(EXEC, Side::Read);
        Ok(())
    }

    fn scalar_alu(
        &mut self,
        encoding: Encoding,
        name: &'static str,
        dst: Option<&Operand>,
        src: &[Operand],
    ) -> Result<(), ShaderError> {
        let indexed = name.starts_with("s_movrel") || name.starts_with("s_subvector_loop");
        if indexed || matches!(name, "s_call_b64" | "s_rfe_b64") {
            return Err(self.refuse(name));
        }
        for op in src {
            self.put(op, Side::Read)?;
        }
        if let Some(dst) = dst {
            self.put(dst, Side::Write)?;
            let keeps = name.starts_with("s_bitset") || name.starts_with("s_cmov");
            if keeps || matches!(name, "s_addk_i32" | "s_mulk_i32") {
                self.put(dst, Side::Read)?;
            }
        }
        let carry_in = matches!(name, "s_addc_u32" | "s_subb_u32" | "s_cmovk_i32");
        if carry_in || name.starts_with("s_cselect_") || name.starts_with("s_cmov_") {
            self.add(Reg::Scc, Side::Read);
        }
        if name.contains("saveexec") || name.contains("wrexec") {
            self.mask(EXEC, Side::Read);
            self.mask(EXEC, Side::Write);
        }
        if sets_scc(encoding, name) {
            self.add(Reg::Scc, Side::Write);
        }
        Ok(())
    }

    fn program_control(&mut self, name: &'static str) -> Result<(), ShaderError> {
        match name {
            "s_cbranch_scc0" | "s_cbranch_scc1" => self.add(Reg::Scc, Side::Read),
            "s_cbranch_vccz" | "s_cbranch_vccnz" => self.mask(VCC, Side::Read),
            "s_cbranch_execz" | "s_cbranch_execnz" => self.mask(EXEC, Side::Read),
            "s_sendmsg" | "s_sendmsghalt" => self.add(Reg::S(M0), Side::Read),
            "s_endpgm" | "s_endpgm_saved" | "s_endpgm_ordered_ps_done" | "s_code_end"
            | "s_branch" | "s_barrier" | "s_icache_inv" | "s_wakeup" | "s_round_mode"
            | "s_denorm_mode" => {}
            _ => return Err(self.refuse(name)),
        }
        Ok(())
    }

    fn scalar_memory(
        &mut self,
        name: &'static str,
        data: Option<&Operand>,
        base: &Operand,
        soffset: &Operand,
    ) -> Result<(), ShaderError> {
        let load = name.contains("_load_");
        match name {
            "s_memtime" | "s_memrealtime" | "s_get_waveid_in_workgroup" => {
                let data = data.ok_or_else(|| self.refuse(name))?;
                self.put(data, Side::Write)
            }
            "s_gl1_inv" | "s_dcache_inv" | "s_dcache_wb" => Ok(()),
            _ if load || name.contains("_store_") => {
                self.put(base, Side::Read)?;
                self.put(soffset, Side::Read)?;
                let data = data.ok_or_else(|| self.refuse(name))?;
                self.put(data, if load { Side::Write } else { Side::Read })
            }
            _ => Err(self.refuse(name)),
        }
    }

    fn vector_alu(&mut self, name: &'static str, valu: &Valu) -> Result<(), ShaderError> {
        let (relative_src, relative_dst) = match name {
            "v_movrels_b32" => (true, false),
            "v_movreld_b32" => (false, true),
            "v_movrelsd_b32" | "v_movrelsd_2_b32" | "v_swaprel_b32" => (true, true),
            _ => (false, false),
        };
        for (k, op) in valu.src.iter().enumerate() {
            self.place(op, Side::Read, k == 0 && relative_src)?;
        }
        if name.starts_with("v_cmpx") {
            self.mask(EXEC, Side::Write);
        } else if let Some(dst) = &valu.dst {
            self.place(dst, Side::Write, relative_dst)?;
        }
        if let Some(carry) = &valu.carry {
            self.put(carry, Side::Write)?;
        }
        if matches!(name, "v_swap_b32" | "v_swaprel_b32") {
            if let Some(first) = valu.src.first() {
                self.place(first, Side::Write, relative_src)?;
            }
            if let Some(dst) = &valu.dst {
                self.place(dst, Side::Read, relative_dst)?;
            }
        }
        if matches!(name, "v_div_fmas_f32" | "v_div_fmas_f64") {
            self.mask(VCC, Side::Read);
        }
        if relative_src || relative_dst || name.starts_with("v_interp_") {
            self.add(Reg::S(M0), Side::Read);
        }
        Ok(())
    }

    fn buffer_data(
        &mut self,
        name: &'static str,
        data: &Operand,
        lds: bool,
        glc: bool,
    ) -> Result<(), ShaderError> {
        if name.contains("_load_") {
            if !lds {
                self.put(data, Side::Write)?;
            }
            Ok(())
        } else if name.contains("_store_") {
            self.put(data, Side::Read)
        } else if name.contains("_atomic_") {
            self.atomic(name, data, glc)
        } else {
            Err(self.refuse(name))
        }
    }

    fn atomic(&mut self, name: &str, data: &Operand, glc: bool) -> Result<(), ShaderError> {
        self.put(data, Side::Read)?;
        if glc {
            self.put(&returned(data, name), Side::Write)?;
        }
        Ok(())
    }
}
