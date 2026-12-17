// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::group_memory::LaneState;
use super::scalar_memory::DescriptorState;
use super::scalar_ops::IntegerState;
use super::stage_io::StageState;
use super::{LdsLeft, Made, MaskData, Meetings, Readers, Val, Why, rayquery, uniform_heap};
use crate::ShaderError;
use crate::emit::UserData;
use crate::emit::alike::Alike;
use crate::emit::bitcode::V;
use crate::emit::by_hash::Rules;
use crate::emit::container::SigElement;
use crate::emit::own_bits::OwnBits;
use crate::emit::shader::Shader;
use crate::emit::wave::Section;
use crate::io::{Export, Interp, Io};
use crate::ir::{Left, Program, Value, Way};
use crate::native::NativeProgram;
use crate::resource::{Address, Resources, Site, Source};
use crate::structure::{Bool, Reordered, Structured};

pub(crate) struct Parts<'a> {
    pub(in crate::emit) native: &'a NativeProgram,
    pub(in crate::emit) p: &'a Program,
    pub(in crate::emit) st: &'a Structured,
    pub(in crate::emit) io: &'a Io,
    pub(in crate::emit) res: &'a Resources,
    pub(in crate::emit) inputs: Vec<SigElement>,
    pub(in crate::emit) outputs: Vec<SigElement>,
    pub(in crate::emit) prims: Vec<SigElement>,
    pub(in crate::emit) mesh_stride: u32,
}

pub(crate) struct Lowered {
    pub(in crate::emit) dxil: Vec<u8>,
    pub(in crate::emit) cmp_samplers: u64,
    pub(in crate::emit) root_cbvs: Vec<u8>,
    pub(in crate::emit) root_srvs: Vec<u8>,
    pub(in crate::emit) root_uavs: Vec<u8>,
    pub(in crate::emit) half_views: Vec<(u8, u32)>,
    pub(in crate::emit) half_accesses: u32,
    pub(in crate::emit) constant_reads: Vec<(u8, u32, u32, u32)>,
    pub(in crate::emit) slot_views: Vec<(u8, u32)>,
    pub(in crate::emit) direct_cbvs: Vec<(u8, u32, u32)>,
    pub(in crate::emit) lds_meetings: [u32; 2],
    pub(in crate::emit) user_data: Vec<UserData>,
    pub(in crate::emit) samplers: Vec<[u32; 4]>,
    pub(in crate::emit) wave_size: Option<u32>,
    pub(in crate::emit) group_dwords: u32,
}

pub(super) enum Stop {
    Retry(Value, Why),
    Ask(Vec<usize>, Vec<usize>, Vec<usize>),
    Fail(ShaderError),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Gone {
    pub(super) leaves: V,
    pub(super) stays: V,
    pub(super) gone: V,
    pub(super) live: V,
    pub(super) ended: bool,
}

pub(super) struct Span {
    pub(super) head: usize,
    pub(super) join: usize,
    pub(super) written: Vec<(Value, V)>,
}

pub(super) struct Lower<'a> {
    pub(super) x: &'a Parts<'a>,
    pub(super) s: Shader,
    pub(super) rules: Rules,
    pub(super) readers: Readers,
    pub(super) def_block: HashMap<Value, usize>,
    pub(super) phi_at: HashMap<Value, (usize, usize)>,
    pub(super) mask_data: MaskData,

    pub(super) cur: usize,
    pub(super) cur_ir: usize,
    pub(super) rpo: Vec<usize>,
    pub(super) block: Vec<Option<usize>>,
    pub(super) tail: Vec<Option<usize>>,
    pub(super) edges: HashMap<(usize, usize), usize>,
    pub(super) counters: HashMap<usize, (V, Vec<(V, usize)>)>,
    pub(super) counted_ahead: HashMap<usize, V>,
    pub(super) abandon: Option<usize>,
    pub(super) ways: Vec<Option<Way>>,
    pub(super) sections: HashMap<usize, HashMap<usize, Section>>,

    pub(super) vals: HashMap<Value, Val>,
    pub(super) floats: HashMap<Value, V>,
    pub(super) made: HashMap<Value, V>,
    pub(super) free: HashMap<Value, V>,
    pub(super) stale: HashSet<Value>,
    pub(super) missing_phis: &'a HashMap<Value, Why>,
    pub(super) entry_modes: Vec<Option<u8>>,

    pub(super) site: Site,
    pub(super) mode16: Option<u8>,
    pub(super) src0: Option<V>,
    pub(super) mask_as_data: bool,
    pub(super) mask_consumer: bool,
    pub(super) unguarded: bool,
    pub(super) free_mode: bool,

    pub(super) reordered: Reordered,
    pub(super) bools: HashMap<(usize, bool, Bool), V>,
    pub(super) live_guards: HashMap<(usize, V), V>,
    pub(super) mask_joins: HashMap<Value, V>,
    pub(super) lane_bits: HashMap<Value, V>,
    pub(super) lane_bit_failures: HashMap<Value, Why>,
    pub(super) free_masks: HashSet<Value>,
    pub(super) ballots: HashMap<Value, (V, V)>,
    pub(super) balloting: HashSet<Value>,
    pub(super) local_any: bool,

    pub(super) pending_masks: Vec<(V, usize, usize)>,
    pub(super) data_phis: Vec<(V, usize, usize)>,
    pub(super) made_phis: Vec<(V, usize, usize)>,
    pub(super) free_phis: Vec<(V, usize, usize)>,
    pub(super) read_phis: HashSet<Value>,

    pub(super) params: HashMap<Value, (usize, u32)>,
    pub(super) user_reads: BTreeMap<u32, UserData>,
    pub(super) user_data: Option<V>,
    pub(super) dynamic_rows: bool,
    pub(super) zero_word: Option<V>,
    pub(super) constant_reads: BTreeMap<(u8, u32), (u32, u32)>,
    pub(super) slot_entries: BTreeSet<(u8, u32)>,
    pub(super) direct: BTreeMap<(u8, u32), super::direct::Direct>,
    pub(super) direct_rows: [Option<V>; crate::emit::shader::DIRECT_CBVS],
    pub(super) halves_only: BTreeSet<(u8, u32)>,
    pub(super) half_views: BTreeSet<(u8, u32)>,
    pub(super) half_accesses: u32,
    pub(super) descriptors: HashMap<(Site, bool), &'a Source>,
    pub(super) scalar: HashMap<Site, Address>,
    pub(super) strides: HashMap<(usize, Site, u8), V>,
    pub(super) shifts: HashMap<(usize, Site, u8), V>,
    pub(super) constants: HashMap<(usize, Site, u8), (V, V)>,
    pub(super) samplers: Vec<[u32; 4]>,

    pub(super) exports: HashMap<Site, &'a Export>,
    pub(super) early: super::early_outputs::EarlyOutputs,
    pub(super) interps: HashMap<Site, &'a Interp>,
    pub(super) exported: Vec<bool>,
    pub(super) half_outputs: HashMap<u8, (bool, Option<u8>)>,
    pub(super) vertex_rows: Option<HashSet<u8>>,

    pub(super) console_lanes: bool,
    pub(super) exchange: Option<(u32, bool, Vec<bool>)>,
    pub(super) local: bool,
    pub(super) split_lds: bool,
    pub(super) rounds: Vec<bool>,
    pub(super) batch_slots: Option<(u32, u32)>,
    pub(super) lane_batch: HashMap<(usize, usize), V>,
    pub(super) halves: Option<u32>,
    pub(super) halves_rounded: bool,
    pub(super) ticket: Option<u32>,
    pub(super) wave_base: Option<V>,
    pub(super) clane: Option<V>,
    pub(super) pair: Option<V>,
    pub(super) has_upper: Option<V>,
    pub(super) together_blocks: Option<Vec<bool>>,
    pub(super) lds_guest: u32,
    pub(super) meets: Vec<usize>,
    pub(super) syncs: Vec<(Option<usize>, bool, bool)>,
    pub(super) apart: u32,
    pub(super) writes_uav: bool,
    pub(super) quiet_barriers: HashSet<usize>,
    pub(super) meetings: Option<(Vec<bool>, Vec<Meetings>)>,
    pub(super) lds_left: Option<LdsLeft>,
    pub(super) lds_meeting_count: [u32; 2],
    pub(super) uniform_values: HashSet<Value>,
    pub(super) alike: Option<Alike>,
    pub(super) own_bits: OwnBits,
    pub(super) from_scalars: Made,
    pub(super) replayed: crate::emit::made::Made,

    pub(super) left: Vec<Left>,
    pub(super) inner: Vec<Option<usize>>,
    pub(super) gone: HashMap<usize, Gone>,
    pub(super) ask: &'a HashSet<usize>,
    pub(super) together: &'a HashSet<usize>,
    pub(super) wavewise: &'a HashSet<usize>,
    pub(super) gone_slot: Option<u32>,
    pub(super) gone_own: Option<V>,
    pub(super) every: Option<Vec<bool>>,
    pub(super) span: Option<Span>,
    pub(super) voted: HashMap<usize, V>,

    pub(super) quad_live: HashMap<Value, V>,
    pub(super) quad_live_on: HashSet<Value>,
    pub(super) quad_whole: Option<Option<Vec<bool>>>,
    pub(super) quad_pos: Option<V>,
    pub(super) quad_every: Option<Option<Vec<bool>>>,
    pub(super) ray_queries: HashMap<u32, rayquery::OpenQuery>,
    pub(super) heap_words: uniform_heap::Uniform,

    pub(super) integer_state: IntegerState,
    pub(super) descriptor_state: DescriptorState,
    pub(super) lane_state: LaneState,
    pub(super) stage_state: StageState,
}
