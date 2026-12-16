// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::{self, Display, Write};

use super::isa::{EXPORT_TARGETS, GS_OPERATIONS, HARDWARE_REGISTERS, MESSAGES, OPERAND_CODES};
use super::operands::ds_pair;
use super::{Cache, Dpp, Encoding, Fields, Instruction, NULL, Operand, Valu, bits};

const LAST_REGISTER: u8 = 127;

const DIMENSIONS: [&str; 8] =
    ["1D", "2D", "3D", "CUBE", "1D_ARRAY", "2D_ARRAY", "2D_MSAA", "2D_MSAA_ARRAY"];

const SELECTIONS: [&str; 8] =
    ["BYTE_0", "BYTE_1", "BYTE_2", "BYTE_3", "WORD_0", "WORD_1", "DWORD", "?"];
const UNUSED: [&str; 4] = ["UNUSED_PAD", "UNUSED_SEXT", "UNUSED_PRESERVE", "?"];

const BUFFER_LAYOUTS: [(&str, u8); 14] = [
    ("8", 6),
    ("16", 7),
    ("8_8", 6),
    ("32", 3),
    ("16_16", 7),
    ("10_11_11", 7),
    ("11_11_10", 7),
    ("10_10_10_2", 6),
    ("2_10_10_10", 6),
    ("8_8_8_8", 6),
    ("32_32", 3),
    ("16_16_16_16", 7),
    ("32_32_32", 3),
    ("32_32_32_32", 3),
];
const BUFFER_NUMBERS: [&str; 7] =
    ["UNORM", "SNORM", "USCALED", "SSCALED", "UINT", "SINT", "FLOAT"];

impl Instruction {
    pub fn text(&self, wave64: bool) -> String {
        let name = self.name().unwrap_or("?");
        let operands = match self.fields(wave64) {
            Fields::Sop { dst, src, imm } => self.scalar_text(name, dst, &src, imm),
            Fields::Sopp { imm } => self.program_text(name, imm),
            Fields::Smem { data, base, offset, soffset, cache } => {
                let mut out = data.map_or_else(String::new, |data| {
                    let shown = offset as u32 & 0x1F_FFFF;
                    match (soffset, offset) {
                        (_, 0) => format!("{data}, {base}, {soffset}"),
                        (Operand::Scalar { code: NULL, .. }, _) => {
                            format!("{data}, {base}, 0x{shown:06x}")
                        }
                        _ => format!("{data}, {base}, {soffset} offset:0x{shown:06x}"),
                    }
                });
                push_cache(&mut out, cache, false);
                out
            }
            Fields::Valu(valu) => self.vector_text(name, &valu),
            Fields::Vintrp { dst, src, attr } => {
                let parameter = match src {
                    Operand::Const(code) if name == "v_interp_mov_f32" => {
                        ["p10", "p20", "p0"].get(usize::from(code)).unwrap_or(&"p?").to_string()
                    }
                    _ => src.to_string(),
                };
                format!("{dst}, {parameter}, {attr}")
            }
            Fields::Ds { dst, addr, data, offset0, offset1, gds } => {
                let listed: Vec<Operand> = dst.into_iter().chain(addr).chain(data).collect();
                let mut out = join(&listed);
                if ds_pair(name) {
                    if offset0 != 0 {
                        let _ = write!(out, " offset0:{offset0}");
                    }
                    if offset1 != 0 {
                        let _ = write!(out, " offset1:{offset1}");
                    }
                } else {
                    let offset = u32::from(offset1) << 8 | u32::from(offset0);
                    if offset != 0 {
                        let _ = write!(out, " offset:{offset}");
                    }
                }
                if gds {
                    out.push_str(" gds");
                }
                out
            }
            Fields::Buffer {
                data,
                addr,
                rsrc,
                soffset,
                offset,
                offen,
                idxen,
                format,
                lds,
                tfe,
                cache,
            } => {
                let mut out = String::new();
                if let Some(data) = data {
                    let _ = write!(out, "{data}, {addr}, {rsrc}, {soffset}");
                    flag(&mut out, idxen, "idxen");
                    flag(&mut out, offen, "offen");
                    if offset != 0 {
                        let _ = write!(out, " offset:{offset}");
                    }
                    if let Some(format) = format {
                        let _ = write!(out, " format:[{}]", buffer_format(format));
                    }
                }
                push_cache(&mut out, cache, false);
                flag(&mut out, lds, "lds");
                flag(&mut out, tfe, "tfe");
                out
            }
            Fields::Image {
                data,
                addr,
                rsrc,
                sampler,
                dmask,
                dim,
                unorm,
                r128,
                a16,
                d16,
                tfe,
                lwe,
                cache,
            } => {
                let addresses = match addr.as_slice() {
                    [one] => one.to_string(),
                    many => {
                        let each: Vec<String> = many.iter().map(Operand::to_string).collect();
                        format!("[{}]", each.join(","))
                    }
                };
                let mut out = format!("{data}, {addresses}, {rsrc}");
                if let Some(sampler) = sampler {
                    let _ = write!(out, ", {sampler}");
                }
                if dmask != 1 {
                    let _ = write!(out, " dmask:0x{dmask:x}");
                }
                let _ = write!(out, " dim:SQ_RSRC_IMG_{}", DIMENSIONS[usize::from(dim & 7)]);
                flag(&mut out, r128, "r128");
                flag(&mut out, unorm, "unorm");
                push_cache(&mut out, cache, true);
                flag(&mut out, a16, "a16");
                flag(&mut out, d16, "d16");
                flag(&mut out, tfe, "tfe");
                flag(&mut out, lwe, "lwe");
                out
            }
            Fields::Flat { dst, addr, data, saddr, offset, lds, cache } => {
                let address = addr.map_or_else(|| "off".to_string(), |a| a.to_string());
                let mut parts: Vec<String> = dst.iter().map(Operand::to_string).collect();
                parts.push(address);
                parts.extend(data.iter().chain(&saddr).map(Operand::to_string));
                let mut out = parts.join(", ");
                if offset != 0 {
                    let _ = write!(out, " inst_offset:{offset}");
                }
                push_cache(&mut out, cache, false);
                flag(&mut out, lds, "lds");
                out
            }
            Fields::Exp { target, src, compr, done, vm } => {
                let target = match named(EXPORT_TARGETS, u32::from(target)) {
                    Some(name) => name.to_string(),
                    None => format!("<target {target}>"),
                };
                let mut out = target;
                for source in src {
                    let _ = match source {
                        Some(source) => write!(out, ", {source}"),
                        None => write!(out, ", off"),
                    };
                }
                flag(&mut out, done, "done");
                flag(&mut out, compr, "compr");
                flag(&mut out, vm, "vm");
                out
            }
        };
        if operands.is_empty() {
            name.to_string()
        } else {
            format!("{name} {operands}")
        }
    }

    fn scalar_text(
        &self,
        name: &str,
        dst: Option<Operand>,
        src: &[Operand],
        imm: Option<u16>,
    ) -> String {
        let listed: Vec<Operand> = dst.into_iter().chain(src.iter().copied()).collect();
        let registers = join(&listed);
        let Some(imm) = imm else {
            return registers;
        };
        match name {
            "s_getreg_b32" => format!("{registers}, {}", hardware_register(imm)),
            "s_setreg_b32" | "s_setreg_imm32_b32" => {
                format!("{}, {registers}", hardware_register(imm))
            }
            "s_call_b64" => format!("{registers}, {}", self.label(imm)),
            _ if registers.is_empty() => format!("0x{imm:04x}"),
            _ => format!("{registers}, 0x{imm:04x}"),
        }
    }

    fn program_text(&self, name: &str, imm: u16) -> String {
        match name {
            "s_endpgm" | "s_barrier" | "s_code_end" | "s_endpgm_saved"
            | "s_endpgm_ordered_ps_done" | "s_wakeup" | "s_icache_inv" | "s_ttracedata" => {
                String::new()
            }
            "s_branch" => self.label(imm),
            _ if name.starts_with("s_cbranch_") => self.label(imm),
            "s_waitcnt" => wait_counts(imm),
            "s_sendmsg" | "s_sendmsghalt" => message(imm),
            _ => format!("0x{imm:04x}"),
        }
    }

    fn label(&self, imm: u16) -> String {
        let next = self.offset as i64 + 4 * self.words.len() as i64;
        format!("label_{:04X}", next + 4 * i64::from(imm as i16))
    }

    fn vector_text(&self, name: &str, v: &Valu) -> String {
        let packed = self.encoding == Encoding::Vop3p;
        let lane = |mask: u8, i: usize| (mask >> i) & 1 == 1;
        let mut sources: Vec<String> = v
            .src
            .iter()
            .enumerate()
            .map(|(i, operand)| {
                let mut t = operand.to_string();
                if v.sdwa.is_some_and(|s| lane(s.sext, i)) {
                    t = format!("sext({t})");
                }
                if packed && name.starts_with("v_fma_mix") {
                    if lane(v.opsel_hi, i) {
                        let half = if lane(v.opsel, i) { "sel_hi" } else { "sel_lo" };
                        t = format!("{half}({t})");
                    }
                    if lane(v.neg_hi, i) {
                        t = format!("abs({t})");
                    }
                    if lane(v.neg, i) {
                        t = format!("-{t}");
                    }
                } else if packed {
                    if lane(v.neg, i) && lane(v.neg_hi, i) {
                        t = format!("-{t}");
                    }
                    t = match (lane(v.opsel, i), lane(v.opsel_hi, i)) {
                        (false, true) => t,
                        (false, false) => format!("sel_lo({t})"),
                        (true, true) => format!("sel_hi({t})"),
                        (true, false) => format!("sel_hi_lo({t})"),
                    };
                } else {
                    if lane(v.abs, i) {
                        t = format!("abs({t})");
                    }
                    if lane(v.neg, i) {
                        t = format!("-{t}");
                    }
                    if lane(v.opsel, i) && !name.starts_with("v_permlane") {
                        t = format!("sel_hi({t})");
                    }
                }
                t
            })
            .collect();
        if name.starts_with("v_interp_") && sources.len() >= 2 {
            sources.swap(0, 1);
        }
        let mut parts: Vec<String> = v.dst.iter().chain(&v.carry).map(Operand::to_string).collect();
        parts.append(&mut sources);
        let mut out = parts.join(", ");
        if matches!(v.src.first(), Some(Operand::Attr { high: true, .. })) {
            out.push_str(" high");
        }
        if name.starts_with("v_permlane") {
            flag(&mut out, lane(v.opsel, 0), "fi:1");
            flag(&mut out, lane(v.opsel, 1), "bound_ctrl:1");
        }
        let omod = match v.omod {
            1 => " mul:2",
            2 => " mul:4",
            3 => " div:2",
            _ => "",
        };
        match v.sdwa {
            Some(sdwa) => {
                flag(&mut out, v.clamp, "clamp");
                out.push_str(omod);
                if sdwa.dst_sel != 6 {
                    let _ = write!(out, " dst_sel:{}", SELECTIONS[usize::from(sdwa.dst_sel & 7)]);
                }
                if sdwa.dst_unused != 0 {
                    let unused = UNUSED[usize::from(sdwa.dst_unused & 3)];
                    let _ = write!(out, " dst_unused:{unused}");
                }
                for (i, select) in sdwa.src_sel.into_iter().enumerate() {
                    if select != 6 {
                        let _ = write!(out, " src{i}_sel:{}", SELECTIONS[usize::from(select & 7)]);
                    }
                }
            }
            None => {
                out.push_str(omod);
                flag(&mut out, v.clamp, "clamp");
            }
        }
        match v.dpp {
            Some(Dpp::Row { ctrl, row_mask, bank_mask, bound_ctrl, fi }) => {
                let _ = write!(out, " {}", row_pattern(ctrl));
                if row_mask != 0xF {
                    let _ = write!(out, " row_mask:0x{row_mask:x}");
                }
                if bank_mask != 0xF {
                    let _ = write!(out, " bank_mask:0x{bank_mask:x}");
                }
                flag(&mut out, bound_ctrl, "bound_ctrl:1");
                flag(&mut out, fi, "fi:1");
            }
            Some(Dpp::Lanes { sel, fi }) => {
                let lanes: Vec<String> =
                    (0..8).map(|i| bits(sel, 3 * i, 3 * i + 2).to_string()).collect();
                let _ = write!(out, " dpp8:[{}]", lanes.join(","));
                flag(&mut out, fi, "fi:1");
            }
            None => {}
        }
        out
    }
}

impl Display for Operand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Operand::Scalar { code, dwords: 1 } => f.write_str(register(code)),
            Operand::Scalar { code: 106, dwords: 2 } => f.write_str("vcc"),
            Operand::Scalar { code: 126, dwords: 2 } => f.write_str("exec"),
            Operand::Scalar { code: code @ 0..106, dwords } => span(f, "s", code, dwords),
            Operand::Scalar { code: code @ 108..=123, dwords } => {
                span(f, "ttmp", code - 108, dwords)
            }
            Operand::Scalar { code, .. } => f.write_str(register(code)),
            Operand::Vector { reg, dwords: 1 } => write!(f, "v{reg}"),
            Operand::Vector { reg, dwords } => span(f, "v", reg, dwords),
            Operand::Const(code) => match OPERAND_CODES.get(usize::from(code)) {
                Some(name) if code > LAST_REGISTER && !name.is_empty() => f.write_str(name),
                _ => write!(f, "<src {code}>"),
            },
            Operand::Literal(value) => write!(f, "lit(0x{value:08x})"),
            Operand::Attr { index, chan, .. } => {
                write!(f, "attr{index}.{}", ["x", "y", "z", "w"][usize::from(chan & 3)])
            }
        }
    }
}

fn register(code: u8) -> &'static str {
    OPERAND_CODES[usize::from(code.min(LAST_REGISTER))]
}

fn span(f: &mut fmt::Formatter<'_>, prefix: &str, first: u8, dwords: u8) -> fmt::Result {
    let first = u32::from(first);
    let last = (first + u32::from(dwords)).wrapping_sub(1);
    write!(f, "{prefix}[{first}:{last}]")
}

fn join(operands: &[Operand]) -> String {
    let each: Vec<String> = operands.iter().map(Operand::to_string).collect();
    each.join(", ")
}

fn flag(out: &mut String, set: bool, word: &str) {
    if set {
        out.push(' ');
        out.push_str(word);
    }
}

fn push_cache(out: &mut String, cache: Cache, dlc_first: bool) {
    flag(out, dlc_first && cache.dlc, "dlc");
    flag(out, cache.glc, "glc");
    flag(out, cache.slc, "slc");
    flag(out, !dlc_first && cache.dlc, "dlc");
    if out.starts_with(' ') {
        out.remove(0);
    }
}

fn named(values: &[(u16, &'static str)], value: u32) -> Option<&'static str> {
    values.iter().find(|(v, _)| u32::from(*v) == value).map(|(_, name)| *name)
}

fn hardware_register(imm: u16) -> String {
    let imm = u32::from(imm);
    let (id, offset, size) = (bits(imm, 0, 5), bits(imm, 6, 10), bits(imm, 11, 15) + 1);
    let name = named(HARDWARE_REGISTERS, id).map_or_else(|| id.to_string(), str::to_string);
    if offset == 0 && size == 32 {
        format!("hwreg({name})")
    } else {
        format!("hwreg({name}, {offset}, {size})")
    }
}

fn wait_counts(imm: u16) -> String {
    let imm = u32::from(imm);
    let vm = bits(imm, 0, 3) | bits(imm, 14, 15) << 4;
    let (exp, lgkm) = (bits(imm, 4, 6), bits(imm, 8, 13));
    let mut parts = Vec::new();
    if vm != 63 {
        parts.push(format!("vmcnt({vm})"));
    }
    if exp != 7 {
        parts.push(format!("expcnt({exp})"));
    }
    if lgkm != 63 {
        parts.push(format!("lgkmcnt({lgkm})"));
    }
    if parts.is_empty() || parts.len() == 3 {
        format!("0x{imm:04x}")
    } else {
        parts.join(" & ")
    }
}

fn message(imm: u16) -> String {
    let imm = u32::from(imm);
    let (id, operation, stream) = (bits(imm, 0, 3), bits(imm, 4, 6), bits(imm, 8, 9));
    let id_text = named(MESSAGES, id).map_or_else(|| id.to_string(), str::to_string);
    let operation_text =
        named(GS_OPERATIONS, operation).map_or_else(|| operation.to_string(), str::to_string);
    if id == 3 && operation == 0 {
        format!("sendmsg({id_text}, {operation_text})")
    } else {
        format!("sendmsg({id_text}, {operation_text}, {stream})")
    }
}

fn buffer_format(code: u8) -> String {
    if code == 0 {
        return "BUF_FMT_INVALID".to_string();
    }
    let mut number = 1;
    for (layout, kinds) in BUFFER_LAYOUTS {
        let numeric = match kinds {
            3 => &BUFFER_NUMBERS[4..],
            _ => &BUFFER_NUMBERS[..usize::from(kinds)],
        };
        for kind in numeric {
            if number == code {
                return format!("BUF_FMT_{layout}_{kind}");
            }
            number += 1;
        }
    }
    code.to_string()
}

fn row_pattern(ctrl: u16) -> String {
    let ctrl = u32::from(ctrl);
    let amount = bits(ctrl, 0, 3);
    match ctrl {
        0x000..=0x0FF => {
            let lanes: Vec<String> =
                (0..4).map(|i| bits(ctrl, 2 * i, 2 * i + 1).to_string()).collect();
            format!("quad_perm:[{}]", lanes.join(","))
        }
        0x101..=0x10F => format!("row_shl:{amount}"),
        0x111..=0x11F => format!("row_shr:{amount}"),
        0x121..=0x12F => format!("row_ror:{amount}"),
        0x140 => "row_mirror".to_string(),
        0x141 => "row_half_mirror".to_string(),
        0x150..=0x15F => format!("row_share:{amount}"),
        0x160..=0x16F => format!("row_xmask:{amount}"),
        _ => format!("dpp_ctrl:0x{ctrl:x}"),
    }
}
