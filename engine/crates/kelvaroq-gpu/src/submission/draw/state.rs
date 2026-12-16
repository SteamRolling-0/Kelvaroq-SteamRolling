// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::Ordering;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::{
    D3D12_DEPTH_STENCIL_VIEW_DESC, D3D12_DSV_FLAG_READ_ONLY_DEPTH, D3D12_DSV_FLAG_READ_ONLY_STENCIL,
    D3D12_VIEWPORT, ID3D12GraphicsCommandList1, ID3D12Resource,
};
use windows::core::Interface;

use crate::device::object::This;
use crate::host::HostList;
use crate::submission::tablefill::Described;

#[cfg(feature = "diagnostics")]
use super::CELLS_READ;
use super::fixed_states::{self, TitleFixed};
#[cfg(feature = "diagnostics")]
use super::quad::{QuadN, quad_count};
use super::tables::{Persistent, ROOM_KEPT, SlotTable, bound_room};
use super::{
    DEPTH_READ, DEPTH_WRITE, IndexView, LINE_LOOP, QUAD_STRIP, QUADS, RECTANGLES, Root, State,
    TRIANGLE_FAN, VertexView,
};

impl Drop for State {
    fn drop(&mut self) {
        for &run in &self.dynamic {
            crate::submission::descriptor::release_dynamic(run);
        }
        super::tables::room_counted(self.room_counted, 0);
    }
}

impl State {
    pub(crate) fn reset(&mut self, pipeline: This) {
        self.clear();
        self.begin_effects();
        self.pipeline = self.form_of(pipeline);
    }

    pub(crate) fn begin_effects(&mut self) {
        self.effects = crate::pipeline::screen_effects::in_force();
    }

    #[cfg(test)]
    pub(crate) fn bound_for_test(&self) -> This {
        self.pipeline as This
    }

    fn form_of(&self, pipeline: This) -> usize {
        if self.effects == 0 {
            pipeline as usize
        } else {
            crate::pipeline::with_effects(pipeline, self.effects) as usize
        }
    }

    pub(crate) fn clear(&mut self) {
        use crate::host::Reuse;
        let State {
            pipeline,
            effects,
            heaps,
            graphics,
            compute,
            vertex,
            index,
            targets,
            depth,
            targets_key,
            depth_state,
            targets_noted,
            rect_target,
            topology,
            topology_set,
            target_handles,
            depth_handle,
            targets_set,
            target_views,
            depth_view,
            viewports,
            scissors,
            blend,
            stencil,
            depth_bounds,
            quad_mask,
            quad_classed,
            quad_bits,
            #[cfg(feature = "diagnostics")]
            quad_unused,
            #[cfg(feature = "diagnostics")]
            views,
            host_pipeline,
            host_roots,
            sent: _,
            host_heaps,
            heap_tables,
            dynamic,
            held,
            live,
            seen,
            record_words,
            kept_lists,
            root_uav_slots,
            table_slots,
            persistent,
            lent,
            room_counted,
            singles,
            list_views,
            tables_gone,
            upload_blocks,
            part,
            scratch,
            memo,
            input_vertex,
            input_index,
            input_copies,
            posed,
        } = self;
        for &run in dynamic.iter() {
            crate::submission::descriptor::release_dynamic(run);
        }
        *pipeline = 0;
        *effects = 0;
        *heaps = [0; 2];
        graphics.reuse();
        compute.reuse();
        *vertex = [VertexView::default(); 32];
        *index = IndexView::default();
        targets.reuse();
        *depth = 0;
        *targets_key = 0;
        *depth_state = 0;
        *targets_noted = None;
        *rect_target = None;
        *topology = 0;
        *topology_set = false;
        target_handles.reuse();
        *depth_handle = 0;
        *targets_set = false;
        target_views.reuse();
        *depth_view = None;
        viewports.reuse();
        scissors.reuse();
        *blend = None;
        *stencil = None;
        *depth_bounds = None;
        *quad_mask = None;
        *quad_classed = None;
        *quad_bits = 0;
        #[cfg(feature = "diagnostics")]
        {
            *quad_unused = false;
        }
        #[cfg(feature = "diagnostics")]
        views.reuse();
        *host_pipeline = 0;
        *host_roots = [0; 2];
        *host_heaps = [0; 2];
        *heap_tables = [(0, 0); 3];
        dynamic.reuse();
        held.reuse();
        live.end();
        seen.clear();
        record_words.clear();
        kept_lists.clear();
        root_uav_slots.reuse();
        table_slots.iter_mut().flatten().for_each(SlotTable::forget);
        persistent.iter_mut().for_each(Persistent::unmake);
        let room = bound_room(table_slots, persistent, lent, ROOM_KEPT) as u64;
        super::tables::room_counted(*room_counted, room);
        *room_counted = room;
        singles.0 = 0;
        singles.1.reuse();
        list_views.reuse();
        *tables_gone = false;
        upload_blocks.reuse();
        *part = 0;
        scratch.clear();
        memo.clear();
        *input_vertex = None;
        *input_index = None;
        input_copies.clear();
        posed.forget();
    }

    pub(crate) fn let_list_room_go(&mut self) {
        self.record_words.let_room_go();
        self.kept_lists.let_room_go();
        let room = bound_room(&mut self.table_slots, &mut self.persistent, &mut self.lent, 0) as u64;
        super::tables::room_counted(self.room_counted, room);
        self.room_counted = room;
    }

    pub(crate) fn tables_done(&mut self) {
        self.memo.clear();
        self.input_vertex = None;
        self.input_index = None;
        self.input_copies.clear();
        self.live.end();
        if self.tables_gone && self.dynamic.is_empty() {
            return;
        }
        if self.tables_gone {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tracing::warn!("descriptor tables: a list ran again after they were given back"));
        }
        for run in self.dynamic.drain(..) {
            crate::submission::descriptor::release_dynamic(run);
        }
        self.held.clear();
        self.root_uav_slots.clear();
        self.table_slots.iter_mut().flatten().for_each(|s| s.built.made = false);
        self.persistent.iter_mut().for_each(Persistent::unmake);
        self.singles.1.clear();
        self.list_views.clear();
        self.tables_gone = true;
    }

    pub(crate) fn set_topology(&mut self, list: &HostList, topology: u32) {
        self.topology = topology;
        self.topology_set = true;
        let host = host_topology(topology);
        if fixed_states::on() {
            self.posed.topology_to(list, host);
            return;
        }
        list.list.topology(host);
    }

    pub(crate) fn set_pipeline(&mut self, pipeline: This) {
        self.pipeline = self.form_of(pipeline);
        #[cfg(feature = "diagnostics")]
        if std::mem::take(&mut self.quad_unused) {
            quad_count(QuadN::ResetUnused, 1);
        }
        self.quad_mask = None;
        self.quad_classed = None;
    }

    pub(crate) fn set_heaps(&mut self, heaps: &[This]) {
        self.heaps = [0; 2];
        for &h in heaps {
            if !h.is_null() {
                let samplers = crate::submission::descriptor::heap(h).samplers();
                self.heaps[usize::from(samplers)] = h as usize;
            }
        }
    }

    pub(super) fn heap_of(&self, handle: u64) -> Option<&'static crate::submission::descriptor::Heap> {
        self.heaps
            .iter()
            .filter(|&&h| h != 0)
            .map(|&h| crate::submission::descriptor::heap(h as This))
            .find(|h| h.index(handle).is_some())
    }

    fn roots(&mut self, compute: bool) -> &mut Vec<Root> {
        if compute {
            &mut self.compute
        } else {
            &mut self.graphics
        }
    }

    pub(super) fn roots_ref(&self, compute: bool) -> &Vec<Root> {
        if compute {
            &self.compute
        } else {
            &self.graphics
        }
    }

    pub(crate) fn set_table(&mut self, compute: bool, slot: u32, handle: u64) {
        let slots = &mut self.table_slots[usize::from(compute)];
        let s = slot as usize;
        if slots.len() <= s {
            slots.resize_with(s + 1, SlotTable::default);
        }
        let at = &mut slots[s];
        if let Some(layout) = crate::submission::tablefill::noted(handle) {
            at.built.prior = at.built.made;
            (at.table, at.described, at.built.made) = (handle, Described::Transient(layout), false);
        } else if at.table != handle || at.described == Described::None {
            (at.table, at.described, at.built.made) = (handle, crate::submission::tablefill::unfilled(handle), false);
        }
        set(self.roots(compute), slot, Root::Table(handle));
    }

    pub(crate) fn set_view(&mut self, compute: bool, slot: u32, address: u64, size: u64) {
        set(self.roots(compute), slot, Root::View(address, size));
    }

    pub(crate) fn set_constants(&mut self, compute: bool, slot: u32, values: &[u32], offset: u32) {
        let roots = self.roots(compute);
        let s = slot as usize;
        if !matches!(roots.get(s), Some(Root::Constants(_))) {
            set(roots, slot, Root::Constants(Vec::new()));
        }
        if let Root::Constants(c) = &mut roots[s] {
            let end = offset as usize + values.len();
            if c.len() < end {
                c.resize(end, 0);
            }
            c[offset as usize..end].copy_from_slice(values);
        }
    }

    pub(crate) fn set_vertex_buffers(&mut self, start: u32, views: &[VertexView]) {
        self.set_vertex_buffers_as(start, views, input_same());
    }

    fn set_vertex_buffers_as(&mut self, start: u32, views: &[VertexView], same: bool) {
        let mut changed = !same;
        for (i, v) in views.iter().enumerate() {
            if let Some(slot) = self.vertex.get_mut(start as usize + i) {
                changed |= *slot != *v;
                *slot = *v;
            }
        }
        if changed {
            self.input_vertex = None;
        }
    }

    pub(crate) fn clear_vertex_buffers(&mut self, start: u32, count: u32) {
        self.clear_vertex_buffers_as(start, count, input_same());
    }

    fn clear_vertex_buffers_as(&mut self, start: u32, count: u32, same: bool) {
        let mut changed = !same;
        for slot in self.vertex.iter_mut().skip(start as usize).take(count as usize) {
            changed |= *slot != VertexView::default();
            *slot = VertexView::default();
        }
        if changed {
            self.input_vertex = None;
        }
    }

    pub(crate) fn set_index_buffer(&mut self, view: Option<&IndexView>) {
        self.set_index_buffer_as(view, input_same());
    }

    fn set_index_buffer_as(&mut self, view: Option<&IndexView>, same: bool) {
        let view = view.copied().unwrap_or_default();
        if !same || self.index != view {
            self.input_index = None;
        }
        self.index = view;
    }

    pub(crate) fn set_targets(&mut self, list: &HostList, handles: &[u64], depth: u64) {
        if crate::host::host().is_none() {
            return;
        }
        self.target_handles.clear();
        self.target_handles.extend_from_slice(handles);
        self.depth_handle = depth;
        self.targets_set = true;
        self.target_views.clear();
        for &h in handles {
            match crate::submission::descriptor::rtv_record(h) {
                Some(record) => self.target_views.push(record),
                None => once!(
                    handle = format_args!("{h:#x}"),
                    "render target: no recorded view"
                ),
            }
        }
        self.depth_view = crate::submission::descriptor::dsv_record(depth);
        if self.depth_view.is_some_and(|record| crate::textures::resource::depth_and_unordered(record.resource)) {
            crate::textures::resource::DEPTH_UNORDERED[1].fetch_add(1, Ordering::Relaxed);
        }
        crate::presentation::upscale::rr::targets_set(&self.target_views, self.depth_view.as_ref());
        self.targets_viewed(list);
    }

    fn targets_viewed(&mut self, list: &HostList) {
        if crate::host::host().is_none() {
            return;
        }
        #[cfg(feature = "diagnostics")]
        CELLS_READ.with(|c| c.set((0, 0, 0)));
        self.targets_noted = None;
        self.targets.clear();
        let mut set = crate::host::compute_queue::TargetSet::default();
        for record in &self.target_views {
            let Some(texture) = crate::textures::resource::host_resource(record.resource) else {
                let null = record
                    .desc()
                    .filter(|d| d.Format.0 != 0 && d.ViewDimension.0 != 0);
                if let Some(desc) = null {
                    set.colours.push((None, Some(desc)));
                }
                continue;
            };
            self.targets.push(record.resource as usize);
            #[cfg(feature = "diagnostics")]
            crate::diag::capture::track_dumped_target(record.resource);
            set.colours.push((Some(texture.clone()), record.desc()));
        }
        self.depth = 0;
        self.depth_state = DEPTH_WRITE;
        let dsv = self.depth_view.and_then(|record| {
            let texture = crate::textures::resource::host_resource(record.resource)?;
            self.depth = record.resource as usize;
            self.depth_state = depth_state(texture, record.depth_desc().as_ref());
            #[cfg(feature = "diagnostics")]
            crate::diag::capture::track_dumped_target(record.resource);
            Some((texture.clone(), record.depth_desc()))
        });
        self.targets_key = self.targets.iter().fold(self.depth as u64, |key, &t| key.rotate_left(17) ^ t as u64) << 2 | 2;
        set.depth = dsv;
        self.rect_target = crate::diag::arc_rect::target(&set);
        let captured = list.list.targets(set);
        if let Some(target) = &mut self.rect_target {
            target.deferred = captured;
        }
    }

    pub(super) fn targets_name(&self) -> std::borrow::Cow<'static, str> {
        let first = self.targets.first().copied().or((self.depth != 0).then_some(self.depth));
        let Some(texture) = first.and_then(|t| crate::textures::resource::host_resource(t as crate::device::object::This)) else {
            return "draws, no target".into();
        };
        let desc = unsafe { texture.GetDesc() };
        let depth = if self.depth != 0 { " and depth" } else { "" };
        match self.targets.len() {
            0 => format!("draws {}x{}, depth only", desc.Width, desc.Height).into(),
            1 => format!("draws {}x{}, 1 target{depth}", desc.Width, desc.Height).into(),
            n => format!("draws {}x{}, {n} targets{depth}", desc.Width, desc.Height).into(),
        }
    }

    pub(crate) fn set_viewports(&mut self, list: &HostList, viewports: &[D3D12_VIEWPORT]) {
        self.viewports.clear();
        self.viewports.extend_from_slice(viewports);
        if fixed_states::on() {
            self.posed.viewports_to(list, viewports);
            return;
        }
        crate::submission::draw::viewports(list, viewports);
    }

    pub(crate) fn set_scissors(&mut self, list: &HostList, rects: &[RECT]) {
        self.scissors.clear();
        self.scissors.extend_from_slice(rects);
        if fixed_states::on() {
            self.posed.scissors_to(list, rects);
            return;
        }
        crate::submission::draw::scissors(list, rects);
    }

    pub(crate) fn set_blend_factor(&mut self, list: &HostList, factor: Option<&[f32; 4]>) {
        self.blend = factor.copied();
        if fixed_states::on() {
            self.posed.blend_factor_to(list, factor);
            return;
        }
        crate::submission::draw::blend_factor(list, factor);
    }

    pub(crate) fn set_stencil_ref(&mut self, list: &HostList, reference: u32) {
        self.stencil = Some(reference);
        if fixed_states::on() {
            self.posed.stencil_ref_to(list, reference);
            return;
        }
        crate::submission::draw::stencil_ref(list, reference);
    }

    pub(crate) fn set_depth_bounds(&mut self, list: &HostList, min: f32, max: f32) {
        self.depth_bounds = Some([min, max]);
        if fixed_states::on() {
            self.posed.depth_bounds_to(list, min, max);
            return;
        }
        crate::submission::draw::depth_bounds(list, min, max);
    }

    pub(crate) fn host_compute_lost(&mut self) {
        self.host_pipeline = 0;
        self.host_roots[1] = 0;
    }

    pub(crate) fn replay(&mut self, list: &HostList) {
        crate::diag::card_time::own(list, crate::diag::card_time::GUEST_LIST_OPENING);
        self.part += 1;
        for block in &mut self.upload_blocks {
            block.copy = None;
        }
        self.set_again(list);
    }

    pub(crate) fn after_foreign(&mut self, list: &HostList) {
        self.set_again(list);
    }

    pub(super) fn set_again(&mut self, list: &HostList) {
        self.host_pipeline = 0;
        self.host_roots = [0; 2];
        self.host_heaps = [0; 2];
        self.input_vertex = None;
        self.input_index = None;
        if fixed_states::on() {
            self.fixed_again(list);
            return;
        }
        if self.topology_set {
            self.set_topology(list, self.topology);
        }
        if self.targets_set {
            self.targets_viewed(list);
        } else {
            list.list.targets(crate::host::compute_queue::TargetSet::default());
        }
        if !self.viewports.is_empty() {
            crate::submission::draw::viewports(list, &self.viewports);
        }
        if !self.scissors.is_empty() {
            let rects = std::mem::take(&mut self.scissors);
            self.set_scissors(list, &rects);
        }
        if let Some(factor) = self.blend {
            crate::submission::draw::blend_factor(list, Some(&factor));
        }
        if let Some(reference) = self.stencil {
            crate::submission::draw::stencil_ref(list, reference);
        }
        if let Some([min, max]) = self.depth_bounds {
            crate::submission::draw::depth_bounds(list, min, max);
        }
    }

    fn fixed_again(&mut self, list: &HostList) {
        list.fixed_state_lost();
        self.posed.forget();
        if self.targets_set {
            self.targets_viewed(list);
        } else {
            list.list.targets(crate::host::compute_queue::TargetSet::default());
        }
        let title = TitleFixed {
            topology: self.topology_set.then(|| host_topology(self.topology)),
            viewports: &self.viewports,
            scissors: &self.scissors,
            blend: self.blend,
            stencil: self.stencil,
            depth_bounds: self.depth_bounds,
        };
        self.posed.replay_to(list, &title);
    }
}

fn host_topology(topology: u32) -> i32 {
    let host = match topology {
        RECTANGLES => 4,
        TRIANGLE_FAN | LINE_LOOP | QUADS | QUAD_STRIP => {
            once!(
                topology,
                "topology: a console topology is drawn as a triangle list"
            );
            4
        }
        t => t,
    };
    host as i32
}

fn set(roots: &mut Vec<Root>, slot: u32, root: Root) {
    let slot = slot as usize;
    if roots.len() <= slot {
        roots.resize(slot + 1, Root::None);
    }
    roots[slot] = root;
}

fn depth_state(texture: &ID3D12Resource, desc: Option<&D3D12_DEPTH_STENCIL_VIEW_DESC>) -> u32 {
    const ONE_PLANE: [i32; 2] = [55, 40];
    let Some(desc) = desc else {
        return DEPTH_WRITE;
    };
    let format = if desc.Format.0 == 0 {
        unsafe { texture.GetDesc() }.Format.0
    } else {
        desc.Format.0
    };
    let mut needed = D3D12_DSV_FLAG_READ_ONLY_DEPTH.0;
    if !ONE_PLANE.contains(&format) {
        needed |= D3D12_DSV_FLAG_READ_ONLY_STENCIL.0;
    }
    if desc.Flags.0 & needed == needed {
        DEPTH_READ
    } else {
        DEPTH_WRITE
    }
}

pub(crate) fn viewports(list: &HostList, viewports: &[D3D12_VIEWPORT]) {
    list.list.viewports(viewports);
}

pub(crate) fn scissors(list: &HostList, rects: &[RECT]) {
    list.list.scissors(rects);
}

pub(crate) fn blend_factor(list: &HostList, factor: Option<&[f32; 4]>) {
    list.list.blend_factor(factor);
}

pub(crate) fn stencil_ref(list: &HostList, reference: u32) {
    #[cfg(feature = "diagnostics")]
    crate::diag::capture::op(std::ptr::from_ref(list) as usize, || format!("STENCIL REF {reference:#x}"));
    list.list.stencil_ref(reference);
}

pub(crate) fn depth_bounds(list: &HostList, min: f32, max: f32) {
    #[cfg(feature = "diagnostics")]
    crate::diag::capture::op(std::ptr::from_ref(list) as usize, || {
        format!("DEPTH BOUNDS {min}..{max}")
    });
    if !crate::host::host().is_some_and(|h| h.depth_bounds()) {
        return;
    }
    if crate::submission::record_lean::on(crate::submission::record_lean::Piece::Mesh) {
        list.list.depth_bounds(min, max);
    } else if let Ok(l1) = list.list.cast::<ID3D12GraphicsCommandList1>() {
        unsafe { l1.OMSetDepthBounds(min, max) };
    }
}

fn input_same() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_INPUT_SAME").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "draws: vertex and index buffers set again unchanged {} (KELVAROQ_INPUT_SAME)",
            if on { "stay bound" } else { "are bound again" }
        );
        on
    })
}
