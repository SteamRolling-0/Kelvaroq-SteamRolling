// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

use super::container::SigElement;
use super::shader::HOST_GROUP_DWORDS;
use super::{
    GROUP_OVER, HostShader, StaticSampler, by_hash, fired, lower, out_rows, psv_interps, signature,
};
use crate::dxbc::{Container, FourCC, u32_at};
use crate::native::{HwStage, NativeProgram, StageIo};
use crate::{ShaderError, io, ir, resource, structure};

mod mode {
    pub const UNDEFINED: u8 = 0;
    pub const CONSTANT: u8 = 1;
    pub const LINEAR: u8 = 2;
    pub const NO_PERSPECTIVE: u8 = 4;
    pub const NO_PERSPECTIVE_CENTROID: u8 = 5;
    pub const NO_PERSPECTIVE_SAMPLE: u8 = 7;
}

mod kind {
    pub const ARBITRARY: u8 = 0;
    pub const POSITION: u8 = 3;
    pub const CLIP_DISTANCE: u8 = 6;
    pub const CULL_DISTANCE: u8 = 7;
    pub const PRIMITIVE_ID: u8 = 10;
    pub const IS_FRONT_FACE: u8 = 13;
    pub const DEPTH_LESS_EQUAL: u8 = 18;
    pub const DEPTH_GREATER_EQUAL: u8 = 19;
    pub const BARYCENTRICS: u8 = 28;
    pub const CULL_PRIMITIVE: u8 = 30;
}

const COMPONENT_F32: u8 = 9;

const COMPARISON_REDUCTION: u32 = 1 << 7;

const PSV_THREADS_AT: usize = 4 + 36;
const PSV_INFO_WITH_THREADS: u32 = 48;

type ToldModes = HashMap<(bool, u32, u8, u8), u8>;

pub(super) fn emit_program_as(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<(HostShader, Option<u32>), ShaderError> {
    let pixel = native.stage == HwStage::Ps;
    let mut inputs = part_signature(c, FourCC::ISG1)?;
    let mut outputs = part_signature(c, FourCC::OSG1)?;
    let told = c.part(FourCC::PSV0).and_then(|psv| psv_interps(psv.data, pixel));
    give_modes(if pixel { &mut inputs } else { &mut outputs }, told.as_ref());
    let conservative =
        |e: &SigElement| matches!(e.kind, kind::DEPTH_LESS_EQUAL | kind::DEPTH_GREATER_EQUAL);
    if pixel && outputs.iter().any(conservative) {
        for e in inputs.iter_mut().filter(|e| e.kind == kind::POSITION) {
            if !matches!(e.interp, mode::NO_PERSPECTIVE_CENTROID | mode::NO_PERSPECTIVE_SAMPLE) {
                e.interp = mode::NO_PERSPECTIVE_CENTROID;
            }
        }
    }
    let mut prims = part_signature(c, FourCC::PSG1)?;
    prims.retain(|e| !matches!(e.kind, kind::PRIMITIVE_ID | kind::CULL_PRIMITIVE));
    for e in &mut prims {
        e.interp = mode::CONSTANT;
    }
    if !pixel && out_rows::interp_rows() && out_rows::one_mode_per_row(&mut outputs) > 0 {
        fired("OUT-2");
    }
    let mesh_stride = mesh_stride(c, native);
    let parts = lower::Parts { native, p, st, io, res, inputs, outputs, prims, mesh_stride };
    let idle_reads = by_hash::idle_lds_reads(c);
    let lowering = || lower::with_idle_lds_reads(idle_reads, || lower::lower(&parts));
    let (lowered, forced) = lower::noting_first_forced(lowering);
    let mut lowered = lowered?;
    let over = |l: &lower::Lowered| l.group_dwords > HOST_GROUP_DWORDS;
    if native.stage == HwStage::Cs && lower::group_limit() && over(&lowered) {
        let again = if forced { lower::without_first_lane(lowering).ok() } else { None };
        let under = again.filter(|l| !over(l));
        let Some(under) = under else {
            GROUP_OVER.set(true);
            return Err(ShaderError::Unsupported { offset: 0, what: lower::GROUP_MEMORY });
        };
        fired("TGSM-FIRSTLANE");
        fired("FIRSTLANE-FALLBACK");
        lowered = under;
    }
    let wave_size = lowered.wave_size;
    Ok((host_shader(native, res, lowered), wave_size))
}

fn part_signature(c: &Container, fourcc: FourCC) -> Result<Vec<SigElement>, ShaderError> {
    c.part(fourcc).map_or(Ok(Vec::new()), |part| signature(part.data))
}

fn give_modes(elements: &mut [SigElement], told: Option<&ToldModes>) {
    for e in elements {
        let key = match e.row {
            Some(row) => (true, row, e.col, 0),
            None => (false, 0, 0, e.kind),
        };
        let given = told.and_then(|t| t.get(&key).copied()).filter(|&m| m != mode::UNDEFINED);
        e.interp = given.unwrap_or_else(|| mode_of_kind(e.kind, e.comp));
    }
}

fn mode_of_kind(semantic: u8, comp: u8) -> u8 {
    match semantic {
        kind::POSITION => mode::NO_PERSPECTIVE,
        kind::IS_FRONT_FACE => mode::CONSTANT,
        kind::BARYCENTRICS => mode::LINEAR,
        kind::ARBITRARY | kind::CLIP_DISTANCE | kind::CULL_DISTANCE if comp == COMPONENT_F32 => {
            mode::LINEAR
        }
        kind::ARBITRARY => mode::CONSTANT,
        _ => mode::UNDEFINED,
    }
}

fn mesh_stride(c: &Container, native: &NativeProgram) -> u32 {
    let StageIo::Ms(ms) = &native.io else { return 0 };
    let told = c.part(FourCC::PSV0).and_then(|psv| {
        let info = u32_at(psv.data, 0).ok()?;
        if info < PSV_INFO_WITH_THREADS {
            return None;
        }
        u32_at(psv.data, PSV_THREADS_AT).ok()
    });
    match told {
        Some(threads) => threads.max(ms.max_vertices).max(ms.max_primitives),
        None => ms.threads,
    }
}

fn host_shader(native: &NativeProgram, res: &resource::Resources, l: lower::Lowered) -> HostShader {
    let lower::Lowered {
        dxil,
        cmp_samplers,
        root_cbvs,
        root_srvs,
        root_uavs,
        half_views,
        half_accesses,
        constant_reads,
        slot_views,
        direct_cbvs,
        lds_meetings,
        user_data,
        samplers,
        ..
    } = l;
    let decoded = |(n, &words): (u32, &[u32; 4])| {
        let mut s = StaticSampler::from_words(words);
        if (cmp_samplers >> n) & 1 != 0 {
            s.filter |= COMPARISON_REDUCTION;
        }
        s
    };
    let static_samplers = (0u32..).zip(&samplers).map(decoded).collect();
    HostShader {
        stage: native.stage,
        root_indexed_views: res.root_indexed_views.clone(),
        static_samplers,
        dxil,
        user_data,
        samplers,
        root_cbvs,
        root_srvs,
        root_uavs,
        half_views,
        half_accesses,
        lds_meetings,
        constant_reads,
        slot_views,
        direct_cbvs,
    }
}
