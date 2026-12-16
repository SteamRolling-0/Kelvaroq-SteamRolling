// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{NULL, ds_pair, moved, moves_nothing, source, sreg, vreg};
use crate::gfx10::isa::Opcode;
use crate::gfx10::{Cache, Encoding, Fields, Instruction, bit, bits};

const COORDINATES: [u8; 8] = [1, 2, 3, 3, 2, 3, 3, 4];
const GRADIENTS: [u8; 8] = [1, 2, 3, 2, 1, 2, 2, 2];

pub(super) fn scalar(inst: &Instruction, name: &str, entry: Option<&Opcode>) -> Fields {
    let (w0, w1) = (inst.word(0), inst.word(1));
    let (_, width) = moved(entry);
    let base_width = if name.starts_with("s_buffer_") { 4 } else { 2 };
    Fields::Smem {
        data: (!moves_nothing(entry)).then(|| sreg(bits(w0, 6, 12), width)),
        base: sreg(bits(w0, 0, 5) * 2, base_width),
        offset: ((bits(w1, 0, 20) << 11) as i32) >> 11,
        soffset: sreg(bits(w1, 25, 31), 1),
        cache: Cache { glc: bit(w0, 16), slc: false, dlc: bit(w0, 14) },
    }
}

pub(super) fn shared(inst: &Instruction, name: &str, entry: Option<&Opcode>) -> Fields {
    let (w0, w1) = (inst.word(0), inst.word(1));
    let (returned, width) = moved(entry);
    let pair = ds_pair(name);
    let returns = name.contains("read")
        || name.contains("_rtn")
        || matches!(
            name,
            "ds_swizzle_b32"
                | "ds_permute_b32"
                | "ds_bpermute_b32"
                | "ds_append"
                | "ds_consume"
                | "ds_ordered_count"
        );
    let addressed = !(name.starts_with("ds_gws")
        || name.contains("addtid")
        || matches!(name, "ds_nop" | "ds_append" | "ds_consume"));
    let data_count = if name.contains("read")
        || name.contains("src2")
        || matches!(
            name,
            "ds_swizzle_b32"
                | "ds_nop"
                | "ds_append"
                | "ds_consume"
                | "ds_ordered_count"
                | "ds_gws_sema_v"
                | "ds_gws_sema_p"
                | "ds_gws_sema_release_all"
        ) {
        0
    } else if pair || name.contains("cmpst") || name.contains("mskor") {
        2
    } else {
        1
    };
    Fields::Ds {
        dst: returns.then(|| vreg(bits(w1, 24, 31), returned)),
        addr: addressed.then(|| vreg(bits(w1, 0, 7), 1)),
        data: (0..data_count).map(|i| vreg(bits(w1, 8 + 8 * i, 15 + 8 * i), width)).collect(),
        offset0: bits(w0, 0, 7) as u8,
        offset1: bits(w0, 8, 15) as u8,
        gds: bit(w0, 17),
    }
}

pub(super) fn buffer(inst: &Instruction, entry: Option<&Opcode>) -> Fields {
    let (w0, w1) = (inst.word(0), inst.word(1));
    let typed = inst.encoding == Encoding::Mtbuf;
    let (offen, idxen, tfe) = (bit(w0, 12), bit(w0, 13), bit(w1, 23));
    let width = moved(entry).1 + u8::from(tfe);
    Fields::Buffer {
        data: (!moves_nothing(entry)).then(|| vreg(bits(w1, 8, 15), width)),
        addr: vreg(bits(w1, 0, 7), 1 + u8::from(offen && idxen)),
        rsrc: sreg(bits(w1, 16, 20) * 4, 4),
        soffset: source(bits(w1, 24, 31), 1, 0),
        offset: bits(w0, 0, 11) as u16,
        offen,
        idxen,
        format: typed.then_some(bits(w0, 19, 25) as u8),
        lds: !typed && bit(w0, 16),
        tfe,
        cache: Cache { glc: bit(w0, 14), slc: bit(w1, 22), dlc: bit(w0, 15) },
    }
}

pub(super) fn image(inst: &Instruction, name: &str) -> Fields {
    let (w0, w1) = (inst.word(0), inst.word(1));
    let (dim, dmask) = (bits(w0, 3, 5), bits(w0, 8, 11));
    let (r128, tfe, lwe) = (bit(w0, 15), bit(w0, 16), bit(w0, 17));
    let (a16, d16) = (bit(w1, 30), bit(w1, 31));
    let mut channels = if name.starts_with("image_gather4") {
        4
    } else {
        dmask.count_ones().max(1) as u8
    };
    if d16 {
        channels = channels.div_ceil(2);
    }
    let count = address_count(name, dim, a16);
    let first = bits(w1, 0, 7);
    let addr = if bits(w0, 1, 2) == 0 {
        vec![vreg(first, count)]
    } else {
        (0..u32::from(count))
            .map(|i| match i.checked_sub(1) {
                None => vreg(first, 1),
                Some(k) => {
                    let word = inst.word(2 + (k / 4) as usize);
                    vreg(bits(word, 8 * (k % 4), 8 * (k % 4) + 7), 1)
                }
            })
            .collect()
    };
    let sampled = name.starts_with("image_sample")
        || name.starts_with("image_gather4")
        || name.starts_with("image_get_lod");
    Fields::Image {
        data: vreg(bits(w1, 8, 15), channels + u8::from(tfe || lwe)),
        addr,
        rsrc: sreg(bits(w1, 16, 20) * 4, if r128 { 4 } else { 8 }),
        sampler: sampled.then(|| sreg(bits(w1, 21, 25) * 4, 4)),
        dmask: dmask as u8,
        dim: dim as u8,
        unorm: bit(w0, 12),
        r128,
        a16,
        d16,
        tfe,
        lwe,
        cache: Cache { glc: bit(w0, 13), slc: bit(w0, 25), dlc: bit(w0, 7) },
    }
}

fn address_count(name: &str, dim: u32, a16: bool) -> u8 {
    match name {
        "image_bvh_intersect_ray" => return if a16 { 8 } else { 11 },
        "image_bvh64_intersect_ray" => return if a16 { 9 } else { 12 },
        "image_get_resinfo" => return 1,
        _ => {}
    }
    let dim = (dim & 7) as usize;
    let (mut whole, mut gradients, mut packable) = (0u8, 0u8, COORDINATES[dim]);
    match name.strip_prefix("image_sample").or_else(|| name.strip_prefix("image_gather4")) {
        Some(modifiers) => {
            for token in modifiers.split('_') {
                match token {
                    "o" | "b" | "c" => whole += 1,
                    "d" | "cd" => gradients = GRADIENTS[dim],
                    "l" | "cl" => packable += 1,
                    _ => {}
                }
            }
        }
        None if name.contains("_mip") => packable += 1,
        None => {}
    }
    if a16 {
        whole + 2 * gradients.div_ceil(2) + packable.div_ceil(2)
    } else {
        whole + 2 * gradients + packable
    }
}

pub(super) fn flat(inst: &Instruction, name: &str, entry: Option<&Opcode>) -> Fields {
    let (w0, w1) = (inst.word(0), inst.word(1));
    let segment = inst.encoding;
    let saddr = bits(w1, 16, 22);
    let vaddr = bits(w1, 0, 7);
    let alone = saddr == u32::from(NULL);
    let glc = bit(w0, 16);
    let (returned, width) = moved(entry);
    let load = name.contains("_load_");
    let atomic = name.contains("_atomic_");
    let (addr, saddr, offset) = match segment {
        Encoding::Flat => (Some(vreg(vaddr, 2)), None, bits(w0, 0, 10) as i16),
        Encoding::Global => {
            let addr = vreg(vaddr, 1 + u8::from(alone));
            (Some(addr), Some(sreg(saddr, 2)), signed_offset(w0))
        }
        _ => (alone.then(|| vreg(vaddr, 1)), Some(sreg(saddr, 1)), signed_offset(w0)),
    };
    Fields::Flat {
        dst: (load || (atomic && glc)).then(|| vreg(bits(w1, 24, 31), returned)),
        addr,
        data: (!load).then(|| vreg(bits(w1, 8, 15), width)),
        saddr,
        offset,
        lds: bit(w0, 13),
        cache: Cache { glc, slc: bit(w0, 17), dlc: bit(w0, 12) },
    }
}

fn signed_offset(w0: u32) -> i16 {
    (((bits(w0, 0, 11) << 20) as i32) >> 20) as i16
}

pub(super) fn export(inst: &Instruction) -> Fields {
    let (w0, w1) = (inst.word(0), inst.word(1));
    let compr = bit(w0, 10);
    let src = std::array::from_fn(|i| {
        let channel = i as u32;
        let byte = if compr { channel / 2 } else { channel };
        bit(w0, channel).then(|| vreg(bits(w1, 8 * byte, 8 * byte + 7), 1))
    });
    Fields::Exp { target: bits(w0, 4, 9) as u8, src, compr, done: bit(w0, 11), vm: bit(w0, 12) }
}
