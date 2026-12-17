// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::{
    CONSOLE_BRANCHES, FIRST_FORCED, GS_ALLOC_REQ, LOCAL_ANY, LOCAL_WAVES, LdsLeft, Lower, MADE,
    Made, MaskData, Meetings, Parts, QUAD_MASK, Readers, Why, all_lane_blocks, early_depth,
    first_lane_on, first_lane_unproven, group_limit, group_memory, half_lane, half_outputs,
    host_uses_wave32, implicit_derivatives, lane_constant_masks, lane_uniform, lds_left_out,
    lds_meetings, need, own_loop_tests, reads_mask_as_data, round16, rounds_off, scalar_made,
    select_lane_masks, thread_ticket, writes_a_uav,
};
use crate::emit::alike::{self, Alike};
use crate::emit::by_hash;
use crate::emit::container::SigElement;
use crate::emit::fired;
use crate::emit::own_bits::{self, OwnBits};
use crate::emit::shader::{HOST_GROUP_DWORDS, Mesh, Shader, flags};
use crate::gfx10::Fields;
use crate::io::Interp;
use crate::ir::{Inst, Program, Value};
use crate::native::{ComputeIo, HwStage, MeshIo, StageIo};
use crate::resource::{Role, Site};
use crate::structure::{Reordered, Structured};

#[derive(Default)]
struct GroupPlan {
    console_lanes: bool,
    split_lds: bool,
    exchange: Option<(u32, bool, Vec<bool>)>,
    rounds: Vec<bool>,
    batch_slots: Option<(u32, u32)>,
    halves: Option<u32>,
    halves_rounded: bool,
    ticket: Option<u32>,
    together_blocks: Option<Vec<bool>>,
    lds_guest: u32,
    gone_slot: Option<u32>,
    meetings: Option<(Vec<bool>, Vec<Meetings>)>,
    lds_left: Option<LdsLeft>,
    alike: Option<Alike>,
}

impl<'a> Lower<'a> {
    pub(super) fn new(
        x: &'a Parts<'a>,
        missing_phis: &'a HashMap<Value, Why>,
        ask: &'a HashSet<usize>,
        together: &'a HashSet<usize>,
        wavewise: &'a HashSet<usize>,
    ) -> Self {
        let (p, st) = (x.p, x.st);
        let n = p.blocks.len();
        let phi_at = phi_positions(p);
        let mut s = open_shader(x);
        let writes_uav = p.blocks.iter().flat_map(|b| &b.insts).any(writes_a_uav);
        let removed = crate::ir::left(p);
        let mut plan = GroupPlan::default();
        let mut quiet_barriers = HashSet::new();
        match &x.native.io {
            StageIo::Cs(cs) => {
                plan = plan_group(x, cs, &mut s, crate::ir::gone_on() && !removed.is_empty())
            }
            StageIo::Ms(ms) => {
                s.prims = x.prims.clone();
                s.threads = Some([ms.threads, 1, 1]);
                s.lds_dwords = ms.lds_bytes.div_ceil(4);
                plan.lds_guest = s.lds_dwords;
                s.mesh = Some(Mesh {
                    max_vertices: ms.max_vertices,
                    max_primitives: ms.max_primitives,
                    topology: ms.topology,
                });
                quiet_barriers = quiet_mesh_barriers(p, ms);
            }
            _ => {}
        }

        let local_waves = LOCAL_WAVES.get();
        let deep = matches!(plan.exchange, Some((_, false, _))) && !local_waves;
        let every_lane: &[bool] = plan.exchange.as_ref().map_or(&[], |e| e.2.as_slice());
        let own_bits = if deep {
            own_bits::find(p, st)
        } else {
            OwnBits::default()
        };
        let from_scalars = if deep && CONSOLE_BRANCHES.get() {
            let mut per_lane = x.res.waterfall.reads.clone();
            per_lane.extend(own_bits.totals.iter().copied());
            per_lane.extend(own_bits.alike.iter().copied());
            scalar_made(p, st, every_lane, &per_lane)
        } else {
            Made::default()
        };
        let replayed = if deep && MADE.get() {
            crate::emit::made::find(p, st, every_lane)
        } else {
            Default::default()
        };
        let uniform_values = if deep {
            lane_uniform(p, st, every_lane)
        } else {
            HashSet::new()
        };
        let alike = if deep { plan.alike.take() } else { None };
        let batch_slots = if local_waves { None } else { plan.batch_slots };
        let local = plan.exchange.is_some() && local_waves;

        Lower {
            s,
            x,
            cur: 0,
            cur_ir: 0,
            block: vec![None; n],
            tail: vec![None; n],
            rpo: vec![usize::MAX; n],
            edges: HashMap::new(),
            def_block: defining_blocks(p),
            phi_at,
            readers: Readers::of(p, x.res),
            rules: by_hash::current(),
            vals: HashMap::new(),
            floats: HashMap::new(),
            bools: HashMap::new(),
            reordered: Reordered::new(&st.bools),
            src0: None,
            mode16: Some(0),
            entry_modes: round16(p),
            missing_phis,
            lane_bits: HashMap::new(),
            lane_bit_failures: HashMap::new(),
            mask_as_data: false,
            mask_consumer: false,
            local_any: LOCAL_ANY.get(),
            site: (0, 0),
            unguarded: false,
            live_guards: HashMap::new(),
            ballots: HashMap::new(),
            balloting: HashSet::new(),
            pending_masks: Vec::new(),
            data_phis: Vec::new(),
            read_phis: HashSet::new(),
            made: HashMap::new(),
            made_phis: Vec::new(),
            free: HashMap::new(),
            free_phis: Vec::new(),
            stale: HashSet::new(),
            mask_joins: HashMap::new(),
            free_mode: false,
            free_masks: HashSet::new(),
            params: x
                .res
                .params
                .iter()
                .map(|&(v, param, dword)| (v, (param, dword)))
                .collect(),
            user_data: None,
            user_reads: BTreeMap::new(),
            dynamic_rows: x.native.stage != HwStage::Cs && crate::emit::user_data_dynamic_row(),
            zero_word: None,
            constant_reads: BTreeMap::new(),
            slot_entries: BTreeSet::new(),
            direct: BTreeMap::new(),
            direct_rows: [None; crate::emit::shader::DIRECT_CBVS],
            halves_only: BTreeSet::new(),
            half_views: BTreeSet::new(),
            half_accesses: 0,
            descriptors: x
                .res
                .descriptors
                .iter()
                .map(|d| ((d.site, d.role == Role::Sampler), &d.source))
                .collect(),
            scalar: x.res.scalar.iter().copied().collect(),
            strides: HashMap::new(),
            shifts: HashMap::new(),
            constants: HashMap::new(),
            samplers: Vec::new(),
            vertex_rows: None,
            exports: x.io.exports.iter().map(|e| (e.site, e)).collect(),
            early: Default::default(),
            interps: interpolations(x),
            exported: vec![false; n],
            half_outputs: half_outputs(&x.native.io, &x.outputs),
            console_lanes: plan.console_lanes,
            split_lds: plan.split_lds,
            exchange: plan.exchange,
            rounds: plan.rounds,
            local,
            batch_slots,
            lane_batch: HashMap::new(),
            halves: plan.halves,
            halves_rounded: plan.halves_rounded,
            ticket: plan.ticket,
            wave_base: None,
            clane: None,
            pair: None,
            has_upper: None,
            together_blocks: plan.together_blocks,
            lds_guest: plan.lds_guest,
            meets: Vec::new(),
            syncs: Vec::new(),
            apart: 0,
            writes_uav,
            quiet_barriers,
            meetings: plan.meetings,
            lds_left: plan.lds_left,
            lds_meeting_count: [0; 2],
            uniform_values,
            alike,
            own_bits,
            from_scalars,
            replayed,
            mask_data: match x.native.stage {
                HwStage::Cs => MaskData::Console,
                HwStage::Ps | HwStage::Vs => MaskData::Host,
                _ => MaskData::None,
            },
            sections: HashMap::new(),
            counters: HashMap::new(),
            abandon: None,
            counted_ahead: HashMap::new(),
            ways: Vec::new(),
            every: if removed.is_empty() {
                None
            } else {
                all_lane_blocks(st)
            },
            left: if crate::ir::gone_on() {
                removed
            } else {
                Vec::new()
            },
            inner: vec![None; n],
            gone: HashMap::new(),
            ask,
            together,
            wavewise,
            gone_slot: plan.gone_slot,
            gone_own: None,
            span: None,
            voted: HashMap::new(),
            quad_live: HashMap::new(),
            quad_live_on: HashSet::new(),
            quad_whole: None,
            quad_pos: None,
            quad_every: None,
            ray_queries: HashMap::new(),
            heap_words: Default::default(),
            integer_state: Default::default(),
            descriptor_state: Default::default(),
            lane_state: Default::default(),
            stage_state: Default::default(),
        }
    }
}

fn open_shader(x: &Parts) -> Shader {
    let mut s = Shader::new(matches!(x.native.stage, HwStage::Ps));
    s.flush_denormals();
    s.inputs.clone_from(&x.inputs);
    s.outputs.clone_from(&x.outputs);
    mark_pixel_entry(&mut s, x);
    s.ordered_views = by_hash::current_lowering().ordered_views;
    s
}

fn mark_pixel_entry(s: &mut Shader, x: &Parts) {
    if s.pixel && QUAD_MASK.get() {
        if s.inputs.iter().all(|e| e.kind != 3) {
            let row = s
                .inputs
                .iter()
                .filter_map(|e| e.row)
                .map(|r| r + 1)
                .max()
                .unwrap_or(0);
            s.inputs.push(SigElement {
                name: "SV_Position".into(),
                index: 0,
                kind: 3,
                comp: 9,
                interp: 4,
                row: Some(row),
                col: 0,
                cols: 4,
                usage: 0,
                half: false,
            });
        }
    } else if early_depth(&x.native.io, &x.outputs) {
        s.flags |= flags::EARLY_DEPTH;
    }
}

fn phi_positions(p: &Program) -> HashMap<Value, (usize, usize)> {
    p.blocks
        .iter()
        .enumerate()
        .flat_map(|(b, block)| {
            block
                .phis
                .iter()
                .enumerate()
                .map(move |(i, phi)| (phi.value, (b, i)))
        })
        .collect()
}

fn defining_blocks(p: &Program) -> HashMap<Value, usize> {
    let mut def = HashMap::new();
    for (b, block) in p.blocks.iter().enumerate() {
        for &(_, v) in block.insts.iter().flat_map(|i| &i.writes) {
            def.insert(v, b);
        }
        for phi in &block.phis {
            def.insert(phi.value, b);
        }
    }
    def
}

fn interpolations<'a>(x: &'a Parts<'a>) -> HashMap<Site, &'a Interp> {
    let mut by_site: HashMap<Site, &'a Interp> =
        x.io.interps
            .iter()
            .map(|(site, interp)| (*site, interp))
            .collect();
    for (_, interp) in &x.io.interps {
        if let Interp::Interpolated { first, .. } = interp {
            for &site in first {
                by_site.entry(site).or_insert(interp);
            }
        }
    }
    by_site
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LaneNeed {
    Free,
    Numbered,
    Across,
}

fn lane_need(st: &Structured, inst: &Inst) -> LaneNeed {
    let name = inst.name();
    let lane_moves = ["v_readlane_b32", "v_writelane_b32"].contains(&name);
    let numbering = ["v_mbcnt", "ds_permute"]
        .iter()
        .any(|&start| name.starts_with(start));
    if lane_moves || numbering || reads_mask_as_data(st, inst) {
        return LaneNeed::Across;
    }
    let dpp = matches!(&inst.fields, Fields::Valu(v) if v.dpp.is_some());
    let swizzles = name.starts_with("ds_swizzle") || name.contains("permute");
    if dpp || swizzles || implicit_derivatives(name) {
        return LaneNeed::Numbered;
    }
    LaneNeed::Free
}

fn plan_group(x: &Parts, cs: &ComputeIo, s: &mut Shader, removed: bool) -> GroupPlan {
    let (p, st) = (x.p, x.st);
    let group: u32 = cs.threads.iter().product();
    let own_cap = by_hash::current_lowering().own_barriers;
    let mut plan = GroupPlan::default();
    s.threads = Some(cs.threads);
    let mut dwords = cs.lds_bytes() / 4;
    if let Some(cap) = own_cap {
        dwords = dwords.min(cap);
    }
    plan.lds_guest = dwords;
    let own_barriers = own_cap.is_some() && LOCAL_WAVES.get();

    let insts = || p.blocks.iter().flat_map(|b| &b.insts);
    let mut console = insts().any(|i| lane_need(st, i) >= LaneNeed::Numbered)
        || lane_constant_masks(st)
        || !st.wide.is_empty();
    let selects = select_lane_masks(st, insts());
    if selects && !console {
        fired("ALU-5");
    }
    console |= selects;
    let first = !console && first_lane_on() && first_lane_unproven(p, st, x.res);
    if first {
        fired("FIRSTLANE");
        FIRST_FORCED.set(true);
    }
    console |= first;

    let mut wave = if x.native.wave64 { 64 } else { 32 };
    let one_wave = group <= wave;
    if wave == 64 && host_uses_wave32() && (console || one_wave && dwords > 0) {
        let mut crosses = insts().any(|i| lane_need(st, i) == LaneNeed::Across)
            || lane_constant_masks(st)
            || !st.wide.is_empty();
        if selects && !crosses {
            fired("ALU-5");
        }
        crosses = crosses || selects || first;
        if !crosses && (dwords == 0 || group <= 32)
            || split_waves(&mut plan, x, group, &mut dwords, crosses, own_barriers)
        {
            wave = 32;
        }
    }

    if wave == 32 && x.native.wave64 {
        plan.halves = Some(dwords);
        if group_limit() && dwords >= HOST_GROUP_DWORDS && cs.threads[1..] == [1, 1] {
            plan.halves_rounded = true;
            fired("TGSM-ROUND");
        } else {
            dwords += 1;
        }
    } else if wave == 32 && console && group > 32 && thread_ticket() && dwords < HOST_GROUP_DWORDS {
        plan.ticket = Some(dwords);
        dwords += 1;
    }
    if group > 32 && removed {
        plan.gone_slot = Some(dwords);
        dwords += group.div_ceil(32);
    }
    if console || one_wave && dwords > 0 {
        s.wave_size = Some(wave);
    }
    s.lds_dwords = dwords;
    plan.console_lanes = console;
    plan
}

fn split_waves(
    plan: &mut GroupPlan,
    x: &Parts,
    group: u32,
    dwords: &mut u32,
    crosses: bool,
    own_barriers: bool,
) -> bool {
    let (p, st) = (x.p, x.st);
    let rules = by_hash::current_lowering();
    let found = if rules.alike {
        alike::find(p, st, &x.res.waterfall.reads)
    } else {
        None
    };
    let Some(all) = found
        .as_ref()
        .map(|a| a.all.clone())
        .or_else(|| all_lane_blocks(st))
    else {
        return false;
    };
    let holds_lds = |of: &[bool]| {
        p.blocks.iter().enumerate().all(|(b, block)| {
            !block.insts.iter().any(group_memory) || of.get(b).copied().unwrap_or(false)
        })
    };
    let cut = *dwords > 0 && group > 32;
    let mut lds_ok = !cut || holds_lds(&all);
    let tests = own_loop_tests(st).unwrap_or_default();
    let once: Vec<bool> = all
        .iter()
        .enumerate()
        .map(|(b, &a)| a && !tests.get(b).copied().unwrap_or(false))
        .collect();
    if group > 32 && found.is_none() && !LOCAL_WAVES.get() && !rounds_off() {
        plan.rounds = all.iter().zip(&once).map(|(&a, &o)| a && !o).collect();
    }
    plan.together_blocks = Some(if found.is_some() || rounds_off() {
        all.clone()
    } else {
        once.clone()
    });
    if cut && !own_barriers && !holds_lds(&once) {
        let lane = half_lane(p, x.native);
        let place = |plan: &mut GroupPlan, of: &[bool]| match lds_meetings(p, st, of, lane) {
            Ok(m) => {
                plan.meetings = Some((of.to_vec(), m));
                true
            }
            Err(tag) => {
                if let Some(tag) = tag {
                    fired(tag);
                }
                false
            }
        };
        if place(plan, &once) || !lds_ok && place(plan, &all) {
            lds_ok = true;
        }
    }
    if !lds_ok && !own_barriers {
        for (b, block) in p.blocks.iter().enumerate() {
            if !all.get(b).copied().unwrap_or(false) && block.insts.iter().any(group_memory) {
                need(b);
            }
        }
    }
    if !lds_ok && !own_barriers {
        return false;
    }
    plan.split_lds = cut && !own_barriers;
    if plan.split_lds {
        plan.lds_left = Some(match &plan.meetings {
            Some((of, m)) => lds_left_out(p, st, of, Some(m)),
            None => lds_left_out(p, st, &all, None),
        });
    }
    if crosses {
        let waves = group.div_ceil(64);
        plan.exchange = Some((*dwords, group <= 32, all));
        if !own_barriers {
            *dwords += 2 * waves;
        }
        if rules.batch && group > 32 {
            let most = p
                .blocks
                .iter()
                .map(|b| {
                    b.insts
                        .iter()
                        .filter(|i| i.name() == "v_readlane_b32")
                        .count()
                })
                .max()
                .unwrap_or(0) as u32;
            if most > 1 {
                plan.batch_slots = Some((*dwords, most));
                *dwords += most * waves;
            }
        }
    }
    plan.alike = found;
    true
}

fn quiet_mesh_barriers(p: &Program, ms: &MeshIo) -> HashSet<usize> {
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut rank = vec![usize::MAX; p.blocks.len()];
    for (k, &b) in order.iter().enumerate() {
        rank[b] = k;
    }
    let idom = crate::ir::idoms(&p.blocks, &order, &rank);
    let allocates = |b: usize| {
        p.blocks[b].insts.iter().any(|i| {
            i.name() == "s_sendmsg"
                && matches!(i.fields, Fields::Sopp { imm } if imm & 0xF == GS_ALLOC_REQ)
        })
    };
    let under_allocation = |b: usize| {
        let mut at = b;
        loop {
            if allocates(at) {
                return true;
            }
            let up = idom[at];
            if up == at || up == usize::MAX {
                return false;
            }
            at = up;
        }
    };
    order
        .into_iter()
        .filter(|&b| ms.lds_bytes == 0 || under_allocation(b))
        .collect()
}
