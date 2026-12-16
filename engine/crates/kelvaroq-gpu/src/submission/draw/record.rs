// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(feature = "diagnostics")]
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_INDEX_BUFFER_VIEW, D3D12_VERTEX_BUFFER_VIEW, ID3D12GraphicsCommandList6,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Interface;

use crate::device::object::This;
use crate::diag::hair_trace::{Call, Dispatch};
use crate::diag::refresh_asks::{Ask, Who};
use crate::host::HostList;
use crate::pipeline::host::HostPipeline;

use super::indirect::locate_group_base;
#[cfg(feature = "diagnostics")]
use super::listing::dropped;
use super::memo::Asker;
use super::{DROPPED, RECTANGLES, State};

#[cfg(feature = "diagnostics")]
static INPUT_BUFFER_BINDS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

#[cfg(feature = "diagnostics")]
pub(crate) fn input_report(frames: f64) {
    let n = |k: usize| INPUT_BUFFER_BINDS[k].swap(0, Ordering::Relaxed) as f64 / frames;
    tracing::debug!(
        "vertex and index buffers per frame: draws that recorded them on their host list {:.0}, draws that found them as \
         recorded {:.0}",
        n(0),
        n(1)
    );
}

impl State {
    pub(super) fn prepare(&mut self, list: &HostList, indexed: bool) -> bool {
        self.prepare_raster(list, indexed, false)
    }

    pub(super) fn prepare_raster(&mut self, list: &HostList, indexed: bool, mesh: bool) -> bool {
        self.prepare_raster_with(list, indexed, mesh, |_, _| {})
    }

    fn prepare_raster_with(
        &mut self,
        list: &HostList,
        indexed: bool,
        mesh: bool,
        bound: impl FnOnce(&Self, &HostPipeline),
    ) -> bool {
        if crate::pipeline::is_skipped(self.pipeline as This) {
            return false;
        }
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            return false;
        };
        if p.compute || p.mesh != mesh {
            once!(mesh, "draw: a draw or mesh dispatch with another kind of pipeline is dropped");
            return false;
        }
        if p.rects && self.topology != RECTANGLES {
            once!("rectangle pipeline: drawn with another topology");
        }
        let p = &*self.quad_pipeline(p);
        if !self.bind(list, p, false) {
            return false;
        }
        if !self.bind_input_buffers(list, p.slots, indexed) {
            return false;
        }
        self.targets_used(list);
        if let Some(target) = self.rect_target.take() {
            crate::diag::arc_rect::draw(target, &self.viewports, &self.scissors);
        }
        bound(self, p);
        #[cfg(feature = "diagnostics")]
        {
            use std::hash::{Hash, Hasher};
            let mut key = std::collections::hash_map::DefaultHasher::new();
            (&self.target_handles, self.depth_handle).hash(&mut key);
            crate::submission::barriers::drawn(list, key.finish());
        }
        true
    }

    fn bind_input_buffers(&mut self, list: &HostList, slots: u32, indexed: bool) -> bool {
        let l = &list.list;
        let at = (list.refresh_key(), crate::submission::descriptor::stage::seq(), crate::submission::frame::current());
        let vertex_key = (at.0, at.1, at.2, slots);
        let index_key = (at.0, at.1, at.2, 0);
        let vertex_stands = self.input_vertex == Some(vertex_key);
        let index_stands = !indexed || self.input_index == Some(index_key);
        for (index, shadow, address, len) in &self.input_copies {
            let (stands, who) = if *index { (indexed && index_stands, Who::Index) } else { (vertex_stands, Who::Vertex) };
            if stands {
                shadow.used_by(list, *address, *len, Ask::sized(who, *len));
            }
        }
        #[cfg(feature = "diagnostics")]
        INPUT_BUFFER_BINDS[usize::from(vertex_stands && index_stands)].fetch_add(1, Ordering::Relaxed);
        if !vertex_stands {
            self.input_vertex = None;
            self.input_copies.retain(|c| c.0);
            let mut whole = true;
            let mut views = [D3D12_VERTEX_BUFFER_VIEW::default(); 32];
            let mut count = 0;
            for (slot, (view, &v)) in views.iter_mut().zip(&self.vertex).enumerate() {
                if slots & 1 << slot == 0 {
                    continue;
                }
                count = slot + 1;
                if v.address == 0 || v.size == 0 {
                    continue;
                }
                let Some(shadow) = self.memo.find(v.address, u64::from(v.size), Asker::Vertex) else {
                    whole = false;
                    continue;
                };
                shadow.refresh(list, v.address, u64::from(v.size), Ask::sized(Who::Vertex, u64::from(v.size)));
                crate::memory::census_paths::bound(&shadow, v.address, u64::from(v.size));
                *view = D3D12_VERTEX_BUFFER_VIEW {
                    BufferLocation: shadow.gpu(v.address),
                    SizeInBytes: v.size,
                    StrideInBytes: v.stride,
                };
                self.input_copies.push((false, shadow.into_arc(), v.address, u64::from(v.size)));
            }
            if count > 0 {
                l.vertex_buffers(0, &views[..count]);
            }
            if whole {
                self.input_vertex = Some(vertex_key);
            }
        }
        if !index_stands {
            self.input_index = None;
            self.input_copies.retain(|c| !c.0);
            let v = self.index;
            let Some(shadow) = self.memo.find(v.address, u64::from(v.size), Asker::Index) else {
                return false;
            };
            shadow.refresh(list, v.address, u64::from(v.size), Ask::sized(Who::Index, u64::from(v.size)));
            crate::memory::census_paths::bound(&shadow, v.address, u64::from(v.size));
            let view = D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: shadow.gpu(v.address),
                SizeInBytes: v.size,
                Format: DXGI_FORMAT(v.format as i32),
            };
            l.index_buffer(&view);
            self.input_copies.push((true, shadow.into_arc(), v.address, u64::from(v.size)));
            self.input_index = Some(index_key);
        }
        true
    }

    fn targets_used(&mut self, list: &HostList) {
        #[cfg(feature = "diagnostics")]
        use crate::submission::descriptor::host::drawstat;
        const RENDER_TARGET: u32 = 0x4;
        let depth_state = if self.depth == 0 { 0 } else { self.depth_state };
        if self.targets_noted == Some((list.uses_key(), depth_state)) {
            #[cfg(feature = "diagnostics")]
            {
                drawstat::add(drawstat::TARGETS_SKIPPED, 1);
                self.verify_target_uses(list, RENDER_TARGET, depth_state);
            }
            return;
        }
        for &t in &self.targets {
            crate::submission::list::uses(list, t as This, RENDER_TARGET);
        }
        if self.depth != 0 {
            crate::submission::list::uses(list, self.depth as This, depth_state);
        }
        self.targets_noted = Some((list.uses_key(), depth_state));
        #[cfg(feature = "diagnostics")]
        drawstat::add(drawstat::TARGETS_NOTED, 1);
    }

    #[cfg(feature = "diagnostics")]
    fn verify_target_uses(&self, list: &HostList, target_state: u32, depth_state: u32) {
        use crate::submission::descriptor::host::drawstat;
        let wanted = self
            .targets
            .iter()
            .map(|&t| (t, target_state))
            .chain((self.depth != 0).then_some((self.depth, depth_state)));
        for (t, state) in wanted {
            let Some(copy) = crate::textures::resource::host_copy_made(t as This) else { continue };
            drawstat::add(drawstat::TARGETS_COMPARED, 1);
            let want = crate::host::use_class(crate::host::legal_for(copy.flags(), state));
            let found = list.last_use(&copy);
            if found == Some(want) {
                continue;
            }
            drawstat::add(drawstat::TARGETS_DIFFERENT, 1);
            static SAID: AtomicU64 = AtomicU64::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 16 {
                tracing::warn!(
                    texture = format_args!("{t:#x}"),
                    wanted = format_args!("{want:#x}"),
                    found = ?found,
                    key = ?list.uses_key(),
                    "bind path check: a draw skipped the note of its targets with a target last used otherwise (the \
                     first 16 are said)"
                );
            }
        }
    }

    pub(crate) fn dispatch(&mut self, list: &HostList, x: u32, y: u32, z: u32, threads: bool) {
        let call = if threads { Call::Threads } else { Call::Groups };
        let mut hair = Dispatch::begin(list, self.pipeline as This, call, [x, y, z]);
        if crate::pipeline::is_skipped(self.pipeline as This) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
            #[cfg(feature = "diagnostics")]
            crate::pipeline::note_drop(self.pipeline as This);
            return;
        }
        if crate::pipeline::is_builder(self.pipeline as This) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
            once!("ray-tracing structure builder: a stage of the console's is dispatched (its calls are not hooked), not run");
            #[cfg(feature = "diagnostics")]
            crate::pipeline::note_why_of(
                self.pipeline as This,
                "a stage of the console's ray-tracing structure builder, which never runs".to_owned(),
            );
            return;
        }
        let Some(ref p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            hair.no_pipeline();
            once!(
                pipeline = format_args!("{:#x}", self.pipeline),
                "dispatch: dropped, no host pipeline"
            );
            DROPPED.fetch_add(1, Ordering::Relaxed);
            #[cfg(feature = "diagnostics")]
            {
                crate::pipeline::note_drop(self.pipeline as This);
                self.list_dropped_dispatch([x, y, z]);
            }
            return;
        };
        if !p.compute {
            once!("dispatch: dropped, with a graphics pipeline");
            return;
        }
        if !hair.bind(|| self.bind(list, p, true)) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
            return;
        }
        if let Some(stage) = p.stages.first() {
            crate::diag::pass_watch::note_dispatch(&stage.shader.hash);
            crate::host::arc::exposure::before_dispatch(list, &stage.shader.hash);
        }
        let asked = [x, y, z];
        let [x, y, z] = if threads { threads_to_groups(p, asked, &mut hair) } else { asked };
        #[cfg(feature = "diagnostics")]
        if threads {
            let all = |n: [u32; 3]| n.iter().map(|n| u64::from(*n)).product();
            crate::submission::list::note_dispatch_x(all(asked), all([x, y, z]));
        }
        #[cfg(feature = "diagnostics")]
        list.note_op(|| self.describe_command(format!("dispatch {x}x{y}x{z}"), true));
        #[cfg(not(feature = "diagnostics"))]
        list.note_program(|| self.summarize_program("dispatch"));
        #[cfg(feature = "diagnostics")]
        let op = crate::diag::capture::current_op_line();
        #[cfg(feature = "diagnostics")]
        let recorded = self.record_pass_inputs(list, true, || format!("dispatch {x}x{y}x{z}"));
        match locate_group_base(p) {
            Some((param, dword)) if x > crate::submission::indirect::GROUPS_PER_PART => {
                let mut base = 0;
                while base < x {
                    list.list.set_compute_word(param, base, dword);
                    list.list.dispatch_groups((x - base).min(crate::submission::indirect::GROUPS_PER_PART), y, z);
                    base += crate::submission::indirect::GROUPS_PER_PART;
                }
                list.list.set_compute_word(param, 0, dword);
                self.sent.forget(true, param);
            }
            _ => {
                list.list.dispatch_groups(x, y, z);
                if let [stage] = p.stages.as_slice() {
                    self.limit_diffuse(list, stage, [x, y, z]);
                }
            }
        }
        if let Some(barrier) = p
            .stages
            .first()
            .and_then(|stage| crate::host::arc::after_dispatch(&stage.shader.hash))
        {
            list.list7.global_barrier(barrier);
        }
        if let Some(word) = p
            .stages
            .first()
            .and_then(|stage| crate::raytracing::absent::uniform_light(&stage.shader.hash))
        {
            self.rayless_light(list, word);
        }
        hair.recorded();
        #[cfg(feature = "diagnostics")]
        crate::diag::pass_recorder::record_execution_outputs(list, recorded);
        #[cfg(feature = "diagnostics")]
        self.dump_after_dispatch(list, op);
        #[cfg(feature = "diagnostics")]
        self.note_views(list, true, None);
        #[cfg(feature = "diagnostics")]
        if let Some(stage) = p.stages.first() {
            crate::diag::capture::diffuse::dispatched(&stage.shader.hash, [x, y, z], "direct");
        }
        super::count_dispatched();
    }

    pub(crate) fn dispatch_mesh(&mut self, list: &HostList, x: u32) {
        if self.can_skip_draw() {
            return;
        }
        #[cfg(feature = "diagnostics")]
        self.trace("mesh", x, 0);
        if let Some(trace) = &list.mesh_trace {
            trace.begin();
        }
        let mut inputs = None;
        let ready = self.prepare_raster_with(list, false, true, |state, p| {
            inputs = state.mesh_inputs(p, x, &list.markers);
        });
        let ran = ready
            && match mesh_list(list) {
                Some(mesh) => {
                    #[cfg(feature = "diagnostics")]
                    list.note_mesh(|| self.describe_command(format!("mesh {x}"), false), inputs);
                    #[cfg(not(feature = "diagnostics"))]
                    list.note_mesh(|| self.summarize_program("mesh"), inputs);
                    if let Some(trace) = &list.mesh_trace {
                        trace.record(list, x);
                    }
                    #[cfg(feature = "diagnostics")]
                    self.dump_draw_bytes(list, None);
                    #[cfg(feature = "diagnostics")]
                    let cells = self.cells_before(list);
                    #[cfg(feature = "diagnostics")]
                    let recorded = self.record_pass_inputs(list, false, || format!("mesh {x}"));
                    mesh.dispatch(list, x);
                    #[cfg(feature = "diagnostics")]
                    crate::diag::pass_recorder::record_execution_outputs(list, recorded);
                    #[cfg(feature = "diagnostics")]
                    self.cells_after(list, cells);
                    #[cfg(feature = "diagnostics")]
                    self.note_views(list, false, None);
                    super::count_drawn();
                    true
                }
                None => false,
            };
        self.queried(list, ran);
        if !ran {
            if let Some(trace) = &list.mesh_trace {
                trace.cancel();
            }
            DROPPED.fetch_add(1, Ordering::Relaxed);
            #[cfg(feature = "diagnostics")]
            dropped(self.pipeline);
        }
    }

    pub(crate) fn interface_point(&self, list: &HostList, title: This) {
        if !crate::presentation::framegen::hudless::looking() {
            return;
        }
        if let ([target], 0) = (self.targets.as_slice(), self.depth) {
            crate::presentation::framegen::hudless::before_draw(list, title, *target, self.pipeline as This);
        }
    }

    pub(crate) fn draw(
        &mut self,
        list: &HostList,
        vertices: u32,
        instances: u32,
        first: u32,
        first_instance: u32,
    ) {
        if self.can_skip_draw() {
            return;
        }
        #[cfg(feature = "diagnostics")]
        self.trace("draw", vertices, first);
        let ready = self.prepare(list, false);
        let rects = self.topology == RECTANGLES && !self.has_rect_stage();
        let ran = ready && (!rects || self.rectangles(list, vertices, first));
        if rects {
            self.input_vertex = None;
        }
        if ran {
            let (count, from) = if rects {
                (vertices / 3 * 6, 0)
            } else {
                (vertices, first)
            };
            #[cfg(feature = "diagnostics")]
            list.note_op(|| self.describe_command(format!("draw {count}x{instances}"), false));
            #[cfg(not(feature = "diagnostics"))]
            list.note_program(|| self.summarize_program("draw"));
            #[cfg(feature = "diagnostics")]
            self.dump_draw_bytes(list, None);
            #[cfg(feature = "diagnostics")]
            let cells = self.cells_before(list);
            #[cfg(feature = "diagnostics")]
            let recorded =
                self.record_pass_inputs(list, false, || format!("draw {count}x{instances} from {from} instance {first_instance}"));
            list.list.draw(count, instances, from, first_instance);
            #[cfg(feature = "diagnostics")]
            crate::diag::pass_recorder::record_execution_outputs(list, recorded);
            #[cfg(feature = "diagnostics")]
            self.cells_after(list, cells);
            #[cfg(feature = "diagnostics")]
            self.note_views(list, false, None);
            super::count_drawn();
        }
        self.queried(list, ran);
        if !ran {
            DROPPED.fetch_add(1, Ordering::Relaxed);
            #[cfg(feature = "diagnostics")]
            dropped(self.pipeline);
        }
    }

    pub(crate) fn queried(&self, list: &HostList, ran: bool) {
        if !list.queries().open() {
            return;
        }
        crate::submission::query::drawn(list, ran, || match crate::pipeline::host_pipeline(self.pipeline as This) {
            Some(p) if ran => format!(
                "{}; {} colour targets, depth target {}",
                if p.state.is_empty() { "no state" } else { &p.state },
                self.targets.len(),
                self.depth != 0
            ),
            _ => "not drawn".to_owned(),
        });
    }

    fn has_rect_stage(&self) -> bool {
        crate::pipeline::host_pipeline(self.pipeline as This).is_some_and(|p| p.rects)
    }

    fn rectangles(&self, list: &HostList, count: u32, first: u32) -> bool {
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            return false;
        };
        let rects = u64::from(count / 3);
        for slot in 0..32 {
            let elements: Vec<(u32, u32)> = p
                .inputs
                .iter()
                .filter(|e| e.slot == slot && !e.per_instance)
                .map(|e| (e.offset, e.format))
                .collect();
            if elements.is_empty() {
                continue;
            }
            let v = self.vertex[slot as usize];
            let stride = u64::from(v.stride);
            let from = v.address + u64::from(first) * stride;
            if v.address == 0
                || stride == 0
                || u64::from(first + count) * stride > u64::from(v.size)
                || crate::memory::shadow::find(from, rects * 3 * stride).is_none()
            {
                once!(slot, "rectangles: vertices outside their buffer, not drawn");
                return false;
            }
            if crate::memory::regions::touches_owned(from as usize, (rects * 3 * stride) as usize) {
                crate::memory::regions::refused(crate::memory::regions::Refused::Rects, from as usize, (rects * 3 * stride) as usize);
                return false;
            }
            let Some((gpu, to)) = list.scratch(rects * 6 * stride) else {
                return false;
            };
            let address = from;
            let from = crate::memory::streamed::card_pieces::readable(from, rects * 3 * stride, crate::memory::streamed::card_pieces::Reader::Rects);
            if crate::memory::streamed::card_pieces::holds(from, 1) {
                once!(slot, "rectangles: vertices at a piece's address with no piece, not drawn");
                return false;
            }
            let system_copy = from != address;
            let (from, to, stride) = (from as usize, to as usize, stride as usize);
            let n = rects as usize;
            list.defer_host_read(from as *const u8, n * 3 * stride, move || {
                let _mapped = crate::memory::watch::title_memory_reading(from, n * 3 * stride);
                let dst = unsafe { std::slice::from_raw_parts_mut(to as *mut u8, n * 6 * stride) };
                if system_copy {
                    let mut src = vec![0u8; n * 3 * stride];
                    if crate::memory::safe_copy::copy_known(from as *const u8, src.as_mut_ptr(), src.len()) {
                        crate::device::primitive::expand_rects(&src, dst, stride, &elements);
                    } else {
                        dst.fill(0);
                        crate::memory::streamed::card_pieces::rects_gone();
                    }
                    return;
                }
                let src = unsafe { std::slice::from_raw_parts(from as *const u8, n * 3 * stride) };
                crate::device::primitive::expand_rects(src, dst, stride, &elements);
            });
            let view = D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: gpu,
                SizeInBytes: (rects * 6 * stride as u64) as u32,
                StrideInBytes: v.stride,
            };
            list.list.vertex_buffers(slot, &[view]);
        }
        true
    }

    pub(crate) fn draw_indexed(
        &mut self,
        list: &HostList,
        indices: u32,
        instances: u32,
        first: u32,
        base: i32,
        first_instance: u32,
    ) {
        if self.can_skip_draw() {
            return;
        }
        #[cfg(feature = "diagnostics")]
        self.trace("indexed", indices, first);
        let lost = self.topology == RECTANGLES && !self.has_rect_stage();
        if lost {
            once!("rectangles: indexed ones not drawn");
        }
        let ran = !lost && self.prepare(list, true);
        if ran {
            #[cfg(feature = "diagnostics")]
            list.note_op(|| self.describe_command(format!("indexed {indices}x{instances}"), false));
            #[cfg(not(feature = "diagnostics"))]
            list.note_program(|| self.summarize_program("indexed"));
            #[cfg(feature = "diagnostics")]
            self.dump_draw_bytes(list, None);
            #[cfg(feature = "diagnostics")]
            let cells = self.cells_before(list);
            #[cfg(feature = "diagnostics")]
            let recorded = self.record_pass_inputs(list, false, || {
                format!("indexed {indices}x{instances} from {first} base {base} instance {first_instance}")
            });
            list.list.draw_indexed(indices, instances, first, base, first_instance);
            #[cfg(feature = "diagnostics")]
            crate::diag::pass_recorder::record_execution_outputs(list, recorded);
            #[cfg(feature = "diagnostics")]
            self.cells_after(list, cells);
            #[cfg(feature = "diagnostics")]
            self.note_views(list, false, None);
            super::count_drawn();
        }
        self.queried(list, ran);
        if !ran {
            DROPPED.fetch_add(1, Ordering::Relaxed);
            #[cfg(feature = "diagnostics")]
            dropped(self.pipeline);
        }
    }
}

fn threads_to_groups(p: &HostPipeline, threads: [u32; 3], hair: &mut Dispatch<'_>) -> [u32; 3] {
    let Some(stage) = p.stages.first() else { return threads };
    let Some(group) = stage.translated().threads.filter(|g| !g.contains(&0)) else {
        once!(
            pipeline = %p.name,
            "dispatch: counted in threads, of a program without a thread-group size; the counts are dispatched as \
             groups"
        );
        return threads;
    };
    hair.thread_group(group);
    std::array::from_fn(|d| threads[d].div_ceil(group[d]))
}

enum MeshList {
    Kept,
    Cast(ID3D12GraphicsCommandList6),
}

impl MeshList {
    fn dispatch(&self, list: &HostList, x: u32) {
        match self {
            Self::Kept => list.list.dispatch_mesh(x, 1, 1),
            Self::Cast(l6) => {
                list.list.mesh_ready();
                unsafe { l6.DispatchMesh(x, 1, 1) }
            }
        }
    }
}

fn mesh_list(list: &HostList) -> Option<MeshList> {
    if crate::submission::record_lean::on(crate::submission::record_lean::Piece::Mesh) {
        return Some(MeshList::Kept);
    }
    list.list.cast::<ID3D12GraphicsCommandList6>().ok().map(MeshList::Cast)
}
