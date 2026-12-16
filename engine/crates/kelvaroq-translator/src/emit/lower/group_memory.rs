// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod lds;

use super::{Lower, Val, Why};
use crate::emit::bitcode::{Attr, Bin, V, pred};
use crate::emit::container::{MESH_OUTPUT_LIMIT, SigElement, mesh_output_bytes};
use crate::emit::shader::{Mesh, Shader, flags};
use crate::gfx10::{Fields, Operand};
use crate::io::Input;
use crate::ir::Inst;
use crate::native::StageIo;

const THREAD_ID_IN_GROUP: u32 = 95;
const FLATTENED_THREAD_ID_IN_GROUP: u32 = 96;
const WAVE_GET_LANE_INDEX: u32 = 111;
const WAVE_READ_LANE_FIRST: u32 = 118;
const QUAD_READ_LANE_AT: u32 = 122;
const QUAD_OP: u32 = 123;
const SET_MESH_OUTPUT_COUNTS: u32 = 168;
const EMIT_INDICES: u32 = 169;

const ONE_ROW_USER_DATA: u32 = 20;
const MESH_THREADS: u32 = 128;
const MESH_OUTPUTS: u32 = 256;

#[derive(Default)]
pub(super) struct LaneState {
    pub(super) mesh_index: Option<V>,
}

impl Lower<'_> {
    pub(super) fn lower_ds(&mut self, inst: &Inst, b: usize, i: usize) -> Result<(), Why> {
        let Fields::Ds {
            dst,
            addr,
            data,
            offset0,
            offset1,
            gds,
        } = &inst.fields
        else {
            panic!("a group memory instruction without DS fields")
        };
        if *gds {
            return Err("GDS");
        }
        let guard = self.guard(b, i)?;
        let dst = match dst {
            Some(Operand::Vector { reg, .. }) => Some(*reg),
            _ => None,
        };
        let mut ds = lds::Ds {
            at: self.cur,
            l: self,
            inst,
            name: inst.name(),
            guard,
            offset: u32::from(*offset0) | (u32::from(*offset1) << 8),
            pair: (*offset0, *offset1),
            dst,
            addr: *addr,
            data,
        };
        match ds.name {
            "ds_swizzle_b32" => ds.swizzle(),
            "ds_bpermute_b32" => ds.permute(),
            _ => ds.memory(),
        }
    }

    pub(super) fn lane_index(&mut self) -> V {
        if self.s.mesh.is_some() {
            let flat = self.mesh_index();
            let last = self.s.m.i32(self.guest_wave() - 1);
            let e = self.s.entry;
            return self.s.m.bin(e, Bin::And, flat, last);
        }
        let (c, i32t) = (self.cur, self.s.t.i32);
        self.s.op(
            c,
            "waveGetLaneIndex",
            Attr::ReadOnly,
            i32t,
            WAVE_GET_LANE_INDEX,
            &[],
        )
    }

    pub(super) fn guest_wave(&self) -> u32 {
        32 << u32::from(self.x.native.wave64)
    }

    pub(super) fn lane_selector(&mut self, selector: V) -> V {
        let wave = self.guest_wave();
        if let Some(k) = self.s.m.int_value(selector) {
            let k = k as u32;
            if k < wave {
                return selector;
            }
            crate::emit::fired("ALU-9");
            return self.s.m.i32(k % wave);
        }
        crate::emit::fired("ALU-9");
        let last = self.s.m.i32(wave - 1);
        let c = self.cur;
        self.s.m.bin(c, Bin::And, selector, last)
    }

    pub(super) fn allow_cross_lane(&mut self, quad: bool) -> Result<(), Why> {
        let pixel_quad = quad && self.s.pixel;
        match (self.s.mesh, self.s.threads) {
            (Some(_), _) => Err("a cross-lane operation in a mesh shader"),
            (None, None) if !pixel_quad => Err("a cross-lane operation outside compute"),
            (None, threads) => {
                debug_assert!(
                    threads.is_none() || self.console_lanes,
                    "a compute program that reads other lanes keeps the guest's lane order"
                );
                self.s.flags |= flags::WAVE_OPS;
                Ok(())
            }
        }
    }

    pub(super) fn dispatch_id(&mut self, name: &str, opcode: u32, component: u8) -> Val {
        let which = self.s.m.i32(u32::from(component));
        let (e, i32t) = (self.s.entry, self.s.t.i32);
        Val::I32(self.s.op(e, name, Attr::ReadNone, i32t, opcode, &[which]))
    }

    pub(super) fn one_row_group(&self) -> bool {
        let native = self.x.native;
        let reads_group = |n: u8| {
            self.x
                .io
                .inputs
                .iter()
                .any(|&(_, input)| input == Input::GroupId(n))
        };
        let user_data_end = native
            .layout
            .iter()
            .map(|rp| u32::from(rp.user_data).saturating_add(rp.sgprs))
            .max()
            .unwrap_or(0);
        matches!(native.io, StageIo::Cs(_))
            && reads_group(0)
            && !reads_group(1)
            && !reads_group(2)
            && user_data_end <= ONE_ROW_USER_DATA
            && !crate::spill::is_spilled(native)
    }

    pub(super) fn thread_in_group(&mut self, component: u8) -> Val {
        if !self.console_lanes && !self.s.flat_group() {
            return self.dispatch_id("threadIdInGroup.i32", THREAD_ID_IN_GROUP, component);
        }
        let [width, height, _] = self.s.threads.expect("compute");
        let (e, i32t) = (self.s.entry, self.s.t.i32);
        let flat = if !self.console_lanes {
            flat_index(&mut self.s)
        } else if self.halves.is_some() || self.ticket.is_some() {
            let thread = self.console_thread();
            self.s.flags |= flags::WAVE_OPS;
            thread
        } else {
            let flat = flat_index(&mut self.s);
            let first = self.s.op(
                e,
                "waveReadLaneFirst.i32",
                Attr::NoUnwind,
                i32t,
                WAVE_READ_LANE_FIRST,
                &[flat],
            );
            let wave = self.s.wave_size.expect("set with console lanes");
            let below = self.s.m.i32(!(wave - 1));
            let base = self.s.m.bin(e, Bin::And, first, below);
            let lane = self.lane_index();
            let thread = self.s.m.bin(e, Bin::Add, base, lane);
            self.s.flags |= flags::WAVE_OPS;
            thread
        };
        let row = self.s.m.i32(width);
        let column = self.s.m.i32(height);
        let slice = self.s.m.i32(width.wrapping_mul(height));
        Val::I32(match component {
            0 => self.s.m.bin(e, Bin::URem, flat, row),
            1 => {
                let rows = self.s.m.bin(e, Bin::UDiv, flat, row);
                self.s.m.bin(e, Bin::URem, rows, column)
            }
            _ => self.s.m.bin(e, Bin::UDiv, flat, slice),
        })
    }

    pub(super) fn mesh_index(&mut self) -> V {
        if let Some(flat) = self.lane_state.mesh_index {
            return flat;
        }
        let flat = flat_index(&mut self.s);
        self.lane_state.mesh_index = Some(flat);
        flat
    }

    pub(super) fn quad_read_at(&mut self, x: V, lane: V) -> V {
        self.s.flags |= flags::WAVE_OPS;
        let c = self.cur;
        let three = self.s.m.i32(3);
        let place = self.s.m.bin(c, Bin::And, lane, three);
        (0..4).fold(x, |kept, n| {
            let k = self.s.m.i32(n);
            let read = read_quad_lane(&mut self.s, c, x, k);
            let named = self.s.m.cmp(c, pred::EQ, place, k);
            self.s.m.select(c, named, read, kept)
        })
    }

    pub(super) fn quad_read(&mut self, x: V, pick: [u32; 4]) -> V {
        self.s.flags |= flags::WAVE_OPS;
        let (c, i32t) = (self.cur, self.s.t.i32);
        if pick.iter().all(|&p| p == pick[0]) {
            let lane = self.s.m.i32(pick[0]);
            return read_quad_lane(&mut self.s, c, x, lane);
        }
        let mut swaps = [0usize; 4];
        for (p, swap) in (0u32..).zip(swaps.iter_mut()) {
            *swap = ((pick[p as usize] ^ p) & 3) as usize;
        }
        let mut reads = [Some(x), None, None, None];
        for &swap in &swaps {
            if reads[swap].is_none() {
                let kind = self.s.m.i8((swap - 1) as u8);
                let read = self
                    .s
                    .op(c, "quadOp.i32", Attr::NoUnwind, i32t, QUAD_OP, &[x, kind]);
                reads[swap] = Some(read);
            }
        }
        let read_of = |swap: usize| reads[swap].expect("every exchange taken is read");
        if swaps.iter().all(|&swap| swap == swaps[0]) {
            return read_of(swaps[0]);
        }
        let position = self.quad_position();
        let mut picked = read_of(swaps[0]);
        for (p, &swap) in (0u32..).zip(&swaps).skip(1) {
            if swap != swaps[0] {
                let k = self.s.m.i32(p);
                let here = self.s.m.cmp(c, pred::EQ, position, k);
                picked = self.s.m.select(c, here, read_of(swap), picked);
            }
        }
        picked
    }

    pub(super) fn open_mesh(&mut self, mesh: Mesh) -> Result<(), Why> {
        let threads = self.s.threads.expect("mesh")[0];
        if mesh.topology != 2 {
            return Err("a mesh shader not drawing triangles");
        }
        if threads > MESH_THREADS
            || mesh.max_vertices > MESH_OUTPUTS
            || mesh.max_primitives > MESH_OUTPUTS
        {
            return Err("a mesh shader beyond the host's limits");
        }
        let mut mesh = mesh;
        if !outputs_fit(&self.s, mesh) {
            mesh.max_vertices = mesh.max_vertices.min(threads);
            mesh.max_primitives = mesh.max_primitives.min(threads);
            self.s.mesh = Some(mesh);
        }
        let vertices = self.s.m.i32(mesh.max_vertices);
        let primitives = self.s.m.i32(mesh.max_primitives);
        let (e, void) = (self.s.entry, self.s.t.void);
        self.s.op(
            e,
            "setMeshOutputCounts",
            Attr::NoUnwind,
            void,
            SET_MESH_OUTPUT_COUNTS,
            &[vertices, primitives],
        );
        let flat = self.mesh_index();
        let zero = self.s.m.i32(0);
        let passes = mesh.max_primitives.div_ceil(threads.max(1));
        for pass in 0..passes {
            let c = self.cur;
            let index = if pass == 0 {
                flat
            } else {
                let step = self.s.m.i32(pass * threads);
                self.s.m.bin(c, Bin::Add, flat, step)
            };
            let guard = if (pass + 1) * threads > mesh.max_primitives {
                Some(self.s.m.cmp(c, pred::IULT, index, primitives))
            } else {
                None
            };
            let at = self.begin_guarded(guard);
            let inside = self.cur;
            self.s.op(
                inside,
                "emitIndices",
                Attr::NoUnwind,
                void,
                EMIT_INDICES,
                &[index, zero, zero, zero],
            );
            self.end_guarded(at, &[]);
        }
        Ok(())
    }
}

fn flat_index(s: &mut Shader) -> V {
    let (e, i32t) = (s.entry, s.t.i32);
    s.op(
        e,
        "flattenedThreadIdInGroup.i32",
        Attr::ReadNone,
        i32t,
        FLATTENED_THREAD_ID_IN_GROUP,
        &[],
    )
}

fn read_quad_lane(s: &mut Shader, c: usize, x: V, lane: V) -> V {
    let i32t = s.t.i32;
    s.op(
        c,
        "quadReadLaneAt.i32",
        Attr::NoUnwind,
        i32t,
        QUAD_READ_LANE_AT,
        &[x, lane],
    )
}

fn outputs_fit(s: &Shader, mesh: Mesh) -> bool {
    let prune = crate::emit::mesh_prune::pruned_outputs();
    let kept = |list: &[SigElement]| -> Vec<SigElement> {
        list.iter()
            .filter(|e| prune.as_ref().is_none_or(|p| !p.drops(e)))
            .cloned()
            .collect()
    };
    let (vertices, primitives) = (kept(&s.outputs), kept(&s.prims));
    mesh_output_bytes(
        &vertices,
        &primitives,
        mesh.max_vertices,
        mesh.max_primitives,
    ) <= MESH_OUTPUT_LIMIT
}
