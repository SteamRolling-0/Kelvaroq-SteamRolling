// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod bvh;
pub mod dxbc;
pub mod dxil;
pub mod emit;
pub mod gfx10;
pub mod io;
pub mod ir;
pub mod native;
pub mod resource;
#[path = "../../kelvaroq-shader/src/shadow_atlas.rs"]
mod shadow_atlas;
pub mod spill;
pub mod structure;
pub mod wave_skip;

pub use dxbc::{Container, FourCC, Part};
pub use dxil::{DxilProgram, ShaderKind, XboxExtras};
pub use native::{
    HwStage, NativeProgram, ResourceType, RootParam, RootType, UsedResource, native_programs,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ShaderError {
    #[error("not a DXBC container")]
    NotDxbc,
    #[error("malformed shader: {0}")]
    Malformed(&'static str),
    #[error("GFX10 code at {offset:#x}: {reason}")]
    Isa { offset: usize, reason: &'static str },
    #[error("GFX10 code at {offset:#x}: {what} is not supported")]
    Unsupported { offset: usize, what: &'static str },
}

pub fn sources() -> &'static [u8; 32] {
    const SOURCES: [u8; 32] = include!(concat!(env!("OUT_DIR"), "/sources.rs"));
    &SOURCES
}

pub const SWITCHES: &[&str] = &[
    "KELVAROQ_BUFSIZE_HANDLE",
    "KELVAROQ_COMPACT_EXPORTS",
    "KELVAROQ_DIRECT_BINDINGS",
    "KELVAROQ_EXACT",
    "KELVAROQ_EXECZ_WAVE_SKIP",
    "KELVAROQ_FIRSTLANE_OWN",
    "KELVAROQ_FP32_DENORM",
    "KELVAROQ_GROUP_LIMIT",
    "KELVAROQ_HANDLE_INDEX_KIND",
    "KELVAROQ_INTERP_HALVES",
    "KELVAROQ_INTERP_ROWS",
    "KELVAROQ_JOIN_EDGES",
    "KELVAROQ_KILL_EXITS",
    "KELVAROQ_LDS_BOUNDS",
    "KELVAROQ_LDS_LOCKSTEP",
    "KELVAROQ_LDS_NEGATED_ADD_CAS",
    "KELVAROQ_LOOP_CAPS",
    "KELVAROQ_LOOP_EXIT",
    "KELVAROQ_LOOP_REPORT",
    "KELVAROQ_MAD64_WORDS",
    "KELVAROQ_MESH_EARLY_OUTPUTS",
    "KELVAROQ_MESH_EDGE_FLAGS",
    "KELVAROQ_MESH_EXACT_COUNTS",
    "KELVAROQ_MIN_MAX_FORMS",
    "KELVAROQ_PAIRS_BALLOT_REGION",
    "KELVAROQ_PAIRS_LDS_SYNC",
    "KELVAROQ_POINT_ROUND",
    "KELVAROQ_RQ_BRANCH",
    "KELVAROQ_RQ_TMIN",
    "KELVAROQ_SCALAR_WAVE",
    "KELVAROQ_SCALAR_WAVE_PIXEL",
    "KELVAROQ_SELECT_MASK_LANES",
    "KELVAROQ_SHADER_FLOW",
    "KELVAROQ_SHADER_GUARDED_VALUES",
    "KELVAROQ_SHADER_HEAP_SIGN",
    "KELVAROQ_SHADER_LOOP_LIMIT",
    "KELVAROQ_SHADER_NATIVE_FLOAT",
    "KELVAROQ_SHADER_OPT",
    "KELVAROQ_SHADER_TABLE_BASE",
    "KELVAROQ_SHADER_WIDE_READS",
    "KELVAROQ_SHADOW_TILED_FORM",
    "KELVAROQ_SLOT_ADDRESSES",
    "KELVAROQ_SSR_PREPASS_FORM",
    "KELVAROQ_THREAD_TICKET",
    "KELVAROQ_TILE_LDS_FORM",
    "KELVAROQ_UNIFORM_HEAP",
    "KELVAROQ_USER_DATA_DYNAMIC_ROW",
    "KELVAROQ_WAVE32_LANE_NUMBER",
    "KELVAROQ_WAVE64_PAIRED",
    "KELVAROQ_WAVE_LOCAL",
    "KELVAROQ_WAVE_ZERO_MASK",
    "KELVAROQ_WIDE_BARRIER_GUARD",
    "KELVAROQ_ZERO_STRIDE_NULL",
];
