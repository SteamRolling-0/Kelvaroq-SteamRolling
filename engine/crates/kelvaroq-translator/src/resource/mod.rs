// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod address;
mod descriptor;
mod graph;
mod per_lane;
mod tracer;
mod walk;
mod waterfall;

#[cfg(test)]
#[path = "waterfall_tests.rs"]
pub(crate) mod tests;

use crate::ir::{Program, Value};
use crate::structure::Structured;
use crate::{HwStage, RootParam, ShaderError};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resources {
    pub scalar: Vec<(Site, Address)>,
    pub descriptors: Vec<Descriptor>,
    pub root_indexed_views: Vec<RootIndexedView>,
    pub params: Vec<(Value, usize, u32)>,
    pub lane_copied: Vec<Site>,
    pub waterfall: Waterfall,
    pub bvh: Vec<(Site, BvhNodes)>,
}

pub type Site = (usize, usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Descriptor {
    pub site: Site,
    pub role: Role,
    pub source: Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Resource,
    Sampler,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Constant(Vec<u32>),
    Loaded {
        load: Site,
        first: u8,
    },
    Fetched {
        load: Site,
        first: u8,
    },
    Built {
        address: Address,
        bits: u32,
        words: [u32; 2],
    },
    Phi {
        block: usize,
        args: Vec<Source>,
    },
    LanePhi {
        block: usize,
        args: Vec<Option<Source>>,
    },
    Select {
        scc: Value,
        args: Vec<Source>,
    },
    Lanes {
        mask: Value,
        args: Vec<Source>,
    },
}

impl Source {
    pub fn leaves(&self) -> Vec<&Source> {
        let mut out = Vec::new();
        self.gather_leaves(&mut out);
        out
    }

    fn gather_leaves<'s>(&'s self, out: &mut Vec<&'s Source>) {
        match self {
            Source::Phi { args, .. } | Source::Select { args, .. } | Source::Lanes { args, .. } => {
                for arg in args {
                    arg.gather_leaves(out);
                }
            }
            Source::LanePhi { args, .. } => {
                for arg in args.iter().flatten() {
                    arg.gather_leaves(out);
                }
            }
            leaf => out.push(leaf),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Address {
    pub param: usize,
    pub offset: u32,
    pub dynamic: Option<Value>,
}

pub const CODE: usize = !0;

pub const MEMORY: usize = CODE - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RootIndexedView {
    pub table_slot: u8,
    pub constant_slot: u8,
    pub constant_dword: u32,
    pub byte_offset: u32,
    pub shift: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BvhNodes {
    Resource,
    Memory { word1: u32, word3: u32 },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Waterfall {
    pub compares: Vec<Site>,
    pub reads: Vec<Value>,
    pub loads: Vec<Site>,
}

pub fn track(
    p: &Program,
    layout: &[RootParam],
    stage: HwStage,
    lanes: Option<&Structured>,
) -> Result<Resources, ShaderError> {
    let _zone = kelvaroq_tracy::zone!("shader: resource tracking");
    let graph = graph::Graph::new(p, layout, stage)?;
    walk::run(&graph, lanes)
}

const INLINE_FLOATS: [f32; 8] = [0.5, -0.5, 1.0, -1.0, 2.0, -2.0, 4.0, -4.0];

const INLINE_INV_TWO_PI: u32 = 0x3E22_F983;

pub(crate) fn inline(code: u8) -> Option<u32> {
    match code {
        128..=192 => Some(u32::from(code - 128)),
        193..=208 => Some((192 - i32::from(code)) as u32),
        240..=247 => Some(INLINE_FLOATS[usize::from(code - 240)].to_bits()),
        248 => Some(INLINE_INV_TWO_PI),
        _ => None,
    }
}
