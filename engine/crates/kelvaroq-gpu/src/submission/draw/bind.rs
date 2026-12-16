// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_shader::RootType;
use windows::Win32::Graphics::Direct3D12::ID3D12DescriptorHeap;
use windows::core::Interface;

use crate::device::object::This;
use crate::host::HostList;
use crate::pipeline::host::HostPipeline;

use super::memo::Asker;
use super::roots::{Arg, root_srv_at, root_view, view_bias};
use super::{CAST_USE, CastUse, Root, STORES, State};

mod table_offsets;

impl State {
    pub(crate) fn bind(&mut self, list: &HostList, p: &HostPipeline, compute: bool) -> bool {
        let _zone = kelvaroq_tracy::zone_fine!("draw: bind (pipeline, roots, tables)");
        if list.pass_state_left() {
            self.set_again(list);
        }
        if crate::diag::gpu_markers::on() {
            crate::diag::gpu_markers::phase(list);
        }
        if crate::diag::card_time::read_profile_mode().is_some() {
            crate::diag::card_time::mark_pass(
                list,
                p.pso.as_raw() as u64,
                self.targets_key,
                compute,
                || crate::diag::card_time::pipeline(p),
                || self.targets_name(),
            );
        } else if compute || crate::diag::card_time::splits_draws_by_pipeline() {
            crate::diag::card_time::mark(list, p.pso.as_raw() as u64, || crate::diag::card_time::pipeline(p));
        } else {
            crate::diag::card_time::mark(list, self.targets_key | 2, || self.targets_name());
        }
        let l = &list.list;
        CAST_USE.with_borrow_mut(CastUse::clear);
        #[cfg(feature = "diagnostics")]
        self.watch_picks(p, compute);
        if self.host_heaps != self.heaps {
            let heaps = self.heaps.iter().filter(|&&h| h != 0)
                .filter_map(|&h| crate::submission::descriptor::heap(h as This).host())
                .map(|h| Some(h.heap.clone()));
            if crate::submission::tablefill::plan::enabled() {
                let mut pair = [None, None];
                let mut n = 0;
                for heap in heaps {
                    pair[n] = heap;
                    n += 1;
                }
                pair[..n].iter().flatten().for_each(|h| list.keep(h));
                l.set_heaps(&pair[..n], true);
            } else {
                let heaps: Vec<Option<ID3D12DescriptorHeap>> = heaps.collect();
                heaps.iter().flatten().for_each(|h| list.keep(h));
                l.set_heaps(&heaps, false);
            }
            self.host_heaps = self.heaps;
            self.host_roots = [0; 2];
        }
        let root = p.root.as_raw() as usize;
        if self.host_roots[usize::from(compute)] != root {
            if compute {
                l.set_compute_root(&p.root);
            } else {
                l.set_graphics_root(&p.root);
                if let Some(param) = p.zero_word {
                    l.set_graphics_word(param, 0, 0);
                }
            }
            self.host_roots[usize::from(compute)] = root;
            self.sent.begin(compute);
        }
        if self.host_pipeline != p.pso.as_raw() as usize {
            if compute {
                l.compute_pipeline(&p.pso);
            } else if p.mesh {
                l.mesh_pipeline(&p.pso);
            } else {
                if let Some(barrier) = super::indirect::window_barrier(|| {
                    p.stages.first().map(|stage| stage.shader.hash.as_str())
                }) {
                    list.list7.global_barrier(barrier);
                }
                l.graphics_pipeline(&p.pso);
            }
            self.host_pipeline = p.pso.as_raw() as usize;
            list.keep_pipeline(&p.pso, &p.root, &p.name);
        }
        for stage in &p.stages {
            let t = stage.translated();
            let plan = &stage.plan;
            #[cfg(feature = "diagnostics")]
            if plan.memory || plan.structures {
                crate::raytracing::bvh::walker_bound(&stage.shader.hash);
            }
            if stage.walks_listed {
                crate::raytracing::structures::walks_bound(&stage.shader.hash);
            }
            if stage.heap_structures && !crate::raytracing::structures::heap_structures(list, &stage.shader.hash) {
                return false;
            }
            if plan.memory && !plan.structures {
                let heap = stage.heap_structures;
                if crate::raytracing::structures::walks_unbuilt(&stage.shader.hash, heap) {
                    return false;
                }
                if crate::raytracing::bvh::skip_binning(
                    &stage.shader.hash, compute, plan.memory, plan.structures, stage.heap_structures,
                    crate::pipeline::amd::skip_walk(),
                ) {
                    return false;
                }
            }
            STORES.set(t.stores);
            #[cfg(feature = "diagnostics")]
            crate::diag::null_views::begin_stage_bind();
            let mut made = std::mem::take(&mut self.scratch.made);
            made.clear();
            let list_view = if plan.lists {
                match self.table_lists(list, t, plan, compute, &mut made) {
                    Some(view) => Some(view),
                    None => {
                        made.clear();
                        made.push((0, u32::MAX));
                        None
                    }
                }
            } else {
                #[cfg(feature = "diagnostics")]
                if !plan.table_used.is_empty() {
                    crate::submission::descriptor::host::drawstat::add(crate::submission::descriptor::host::drawstat::LIST_NONE, 1);
                }
                self.sampler_tables(list, &plan.table_used, compute);
                None
            };
            #[cfg(feature = "diagnostics")]
            crate::diag::null_views::end(stage.shader.stage, &stage.shader.hash);
            STORES.set(true);
            if made.iter().any(|m| m.1 == u32::MAX) {
                once!(
                    "draw: dropped, its tables' lists could not be made (a table nothing described, no scratch memory or \
                     no free slot)"
                );
                return false;
            }
            for (register, &param) in stage.direct_cbvs.iter().enumerate() {
                let gpu = match self.scratch.direct.get(register).copied().unwrap_or(0) {
                    super::tables::direct::UNMADE => None,
                    0 => crate::memory::shadow::zeros(),
                    gpu => Some(gpu),
                };
                let Some(gpu) = gpu else {
                    once!("draw: dropped, a constant view of its tables read directly found no scratch memory for its copy");
                    return false;
                };
                unsafe { self.sent.set(list, compute, param, Arg::Cbv, gpu) };
            }
            let writes = t.stores;
            let memory = if plan.memory {
                let writes = writes && t.stores_by_address;
                let Some(ready) = self.memory_ready(list, compute, writes) else {
                    once!("draw: dropped, its shader reads title memory by address and no view heap holds its views");
                    return false;
                };
                Some(ready)
            } else {
                None
            };
            if let Some((param, dwords)) = stage.user_data {
                let mut values = std::mem::take(&mut self.scratch.values);
                values.clear();
                values.resize(dwords as usize, 0);
                let indexed = table_offsets::enabled();
                for u in &t.host.user_data {
                    if u.root == RootType::Other(kelvaroq_shader::emit::USER_VIEW_BIAS) {
                        let roots = if compute { &self.compute } else { &self.graphics };
                        values[u.index as usize] = view_bias(roots, &self.upload_blocks, u.slot, |a| {
                            self.memo.find(a, 1, Asker::ViewBias).map(|s| s.offset(a))
                        });
                        continue;
                    }
                    if let RootType::Other(kind) = u.root {
                        values[u.index as usize] =
                            self.host_word(compute, kind, u.slot, u.dword, memory.as_ref());
                        continue;
                    }
                    let listed =
                        table_offsets::lookup(&made, u.slot, u.root == RootType::Table, indexed);
                    values[u.index as usize] = match listed {
                        Some(offset) => offset,
                        None => self.user_value(compute, u.slot, u.root, u.dword),
                    };
                }
                unsafe { self.sent.constants(list, compute, param, &values) };
                self.scratch.values = values;
            }
            self.scratch.made = made;
            let mut arrays = [None; kelvaroq_shader::emit::sites::RTAS_VIEWS as usize];
            let tabled_srv =
                |slot: u8| crate::pipeline::host::tabled_root_view(false, slot, crate::pipeline::host::bounded_root_srvs());
            for (views, srv) in [(&stage.root_cbvs, false), (&stage.root_srvs, true)] {
                for &(slot, param) in views {
                    if srv && slot == kelvaroq_shader::emit::SLOT_MEMORY {
                        if let Some(m) = &memory {
                            unsafe { self.sent.set(list, compute, param, Arg::Srv, m.directory) };
                        }
                        continue;
                    }
                    if srv && kelvaroq_shader::emit::sites::is_rtas_slot(slot) {
                        let k = u32::from(slot - kelvaroq_shader::emit::sites::SLOT_RTAS);
                        let title = plan.structure_user[k as usize]
                            .and_then(|(slot, dword)| self.resolve_structure_address(compute, slot, dword));
                        let Some((gpu, array)) = crate::raytracing::structures::structure(list, title, &stage.shader.hash, k) else {
                            return false;
                        };
                        arrays[k as usize] = Some(array);
                        unsafe { self.sent.set(list, compute, param, Arg::Srv, gpu) };
                        continue;
                    }
                    if srv && slot == kelvaroq_shader::emit::SLOT_TABLES {
                        if let Some(handle) = list_view {
                            unsafe { self.sent.set(list, compute, param, Arg::Table, handle.ptr) };
                        }
                        continue;
                    }
                    if srv && slot == kelvaroq_shader::emit::SLOT_STRIDES {
                        match self.heap_buffers(list) {
                            Some(gpu) => unsafe { self.sent.set(list, compute, param, Arg::Srv, gpu) },
                            None => once!("view heap: a shader picks buffers from one that is not set"),
                        }
                        continue;
                    }
                    if srv && slot == kelvaroq_shader::emit::SLOT_VIEW_ADDRESSES {
                        match self.view_addresses(list) {
                            Some(gpu) => unsafe { self.sent.set(list, compute, param, Arg::Srv, gpu) },
                            None => once!("view heap: a shader takes view addresses from one that is not set"),
                        }
                        continue;
                    }
                    if srv && slot == kelvaroq_shader::emit::SLOT_SHIFTS {
                        match self.view_shifts(list) {
                            Some(gpu) => unsafe { self.sent.set(list, compute, param, Arg::Srv, gpu) },
                            None => once!("view heap: a shader reads buffers through one that is not set"),
                        }
                        continue;
                    }
                    let Some(&Root::View(address, size)) = self.roots_ref(compute).get(usize::from(slot))
                    else {
                        once!(slot, "root view: a shader reads one the title did not set");
                        let bound = if !srv {
                            true
                        } else if tabled_srv(slot) {
                            self.root_srv_table(list, None, 0, param, compute, false)
                        } else {
                            root_srv_at(&mut self.sent, list, None, param, compute)
                        };
                        if !bound {
                            return false;
                        }
                        continue;
                    };
                    if srv {
                        #[cfg(feature = "diagnostics")]
                        crate::diag::null_views::clear();
                        let biased = plan.biased(slot);
                        let bound = if tabled_srv(slot) {
                            self.root_srv_table(list, Some(address), size, param, compute, biased)
                        } else {
                            let gpu = self.root_srv(list, address, size, biased);
                            root_srv_at(&mut self.sent, list, gpu, param, compute)
                        };
                        if !bound {
                            return false;
                        }
                        #[cfg(feature = "diagnostics")]
                        crate::diag::null_views::count_null_root(stage.shader.stage, &stage.shader.hash);
                        continue;
                    }
                    let block = self
                        .upload_view(list, address)
                        .map(|(_, _, gpu, _)| gpu)
                        .filter(|gpu| gpu % 256 == 0);
                    let Some(gpu) = block.or_else(|| root_view(list, &mut self.memo, address, size)) else {
                        continue;
                    };
                    unsafe { self.sent.set(list, compute, param, Arg::Cbv, gpu) };
                }
            }
            for &(slot, param) in &stage.root_uavs {
                if crate::raytracing::structures::is_positions_slot(slot) {
                    let gpu = match crate::raytracing::structures::instances_view(slot) {
                        Some(k) => arrays[k],
                        None => crate::raytracing::structures::pool(),
                    };
                    let Some(gpu) = gpu else {
                        once!(slot, "dispatch: dropped, its shader reads positions the host side does not have (or its structure view is not bound)");
                        return false;
                    };
                    unsafe { self.sent.set(list, compute, param, Arg::Uav, gpu) };
                    continue;
                }
                if slot == kelvaroq_shader::emit::sites::SLOT_RT_COUNTS {
                    let Some(gpu) = crate::raytracing::structures::counters() else { return false };
                    unsafe { self.sent.set(list, compute, param, Arg::Uav, gpu) };
                    continue;
                }
                if slot == kelvaroq_shader::emit::SLOT_FAULTS {
                    if let Some(m) = &memory {
                        unsafe { self.sent.set(list, compute, param, Arg::Uav, m.faults) };
                    }
                    continue;
                }
                let address = match self.roots_ref(compute).get(usize::from(slot)) {
                    Some(&Root::View(address, _)) => Some(address),
                    _ => {
                        once!(slot, "root view: a shader writes through one the title did not set");
                        None
                    }
                };
                #[cfg(feature = "diagnostics")]
                crate::diag::null_views::clear();
                if !self.root_uav(list, address, param, compute, writes) {
                    return false;
                }
                #[cfg(feature = "diagnostics")]
                crate::diag::null_views::count_null_root(stage.shader.stage, &stage.shader.hash);
            }
            #[cfg(feature = "diagnostics")]
            if stage.plan.lists {
                self.trace_diffuse(list, stage, compute);
            }
        }
        #[cfg(feature = "diagnostics")]
        if CAST_USE.with_borrow(|c| c.both) {
            crate::textures::views::format::both_ways(&p.name);
        }
        true
    }

    pub(super) fn user_value(&self, compute: bool, slot: u8, root: RootType, dword: u32) -> u32 {
        match (self.roots_ref(compute).get(usize::from(slot)), root) {
            (Some(Root::Table(handle)), RootType::Table) => match self.heap_of(*handle) {
                Some(heap) => (handle - heap.start) as u32,
                None => {
                    once!(
                        handle = format_args!("{handle:#x}"),
                        "descriptor table: outside the bound heaps, read as 0"
                    );
                    0
                }
            },
            (Some(Root::Constants(c)), RootType::Constants) => {
                c.get(dword as usize).copied().unwrap_or(0)
            }
            (_, RootType::Other(_)) => 0,
            _ => {
                once!(
                    slot,
                    ?root,
                    "root argument: a shader reads one the title did not set, it reads 0"
                );
                0
            }
        }
    }

    fn resolve_structure_address(&self, compute: bool, slot: u8, dword: u32) -> Option<u64> {
        let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(slot)) else {
            return None;
        };
        crate::submission::descriptor::view(table + u64::from(dword) * 4).as_ref().and_then(crate::raytracing::bvh::structure_view)
    }

    pub(super) fn host_word(
        &self,
        compute: bool,
        kind: u32,
        slot: u8,
        dword: u32,
        memory: Option<&crate::memory::by_address::Ready>,
    ) -> u32 {
        use kelvaroq_shader::emit::{
            USER_DIRECT_ROWS, USER_GROUP_BASE, USER_MEMORY_BASE, USER_QUAD_MASK, USER_VIEW_ADDRESS,
            USER_VIEW_BIAS,
        };
        if kind == USER_GROUP_BASE {
            return 0;
        }
        if kind == USER_DIRECT_ROWS {
            return self.direct_rows();
        }
        if kind == USER_QUAD_MASK {
            return self.quad_bits;
        }
        if kind == USER_MEMORY_BASE {
            return memory.map_or(0, |m| m.base);
        }
        if kind == USER_VIEW_BIAS {
            return view_bias(self.roots_ref(compute), &self.upload_blocks, slot, |a| crate::memory::shadow::find(a, 1).map(|s| s.offset(a)));
        }
        if kind.wrapping_sub(kelvaroq_shader::emit::sites::USER_RTAS) < u32::from(kelvaroq_shader::emit::sites::RTAS_VIEWS) {
            return 0;
        }
        if kind != USER_VIEW_ADDRESS && kind != USER_VIEW_ADDRESS + 1 {
            once!(kind, "host value: a shader reads one this build does not know, it reads 0");
            return 0;
        }
        let view = match self.roots_ref(compute).get(usize::from(slot)) {
            Some(&Root::Table(table)) => crate::submission::descriptor::view(table + u64::from(dword) * 4),
            _ => None,
        };
        let address = view
            .as_ref()
            .and_then(|view| {
                crate::submission::descriptor::host::buffer_range(view)
                    .map(|range| range.0)
                    .or_else(|| crate::raytracing::bvh::structure_view(view))
            })
            .unwrap_or(0);
        if address == 0 {
            once!(slot, dword, view = ?view, "buffer view address: a shader takes it of a view that is not there, it reads 0");
        }
        if kind == USER_VIEW_ADDRESS {
            address as u32
        } else {
            (address >> 32) as u32
        }
    }

    fn memory_ready(
        &mut self,
        list: &HostList,
        compute: bool,
        writes: bool,
    ) -> Option<crate::memory::by_address::Ready> {
        let heap = match self.heaps[0] {
            0 => None,
            h => crate::submission::descriptor::heap(h as This).host(),
        }?;
        let mut addresses = std::mem::take(&mut self.scratch.addresses);
        let mut constants = std::mem::take(&mut self.scratch.constants);
        addresses.clear();
        constants.clear();
        for root in self.roots_ref(compute) {
            match root {
                Root::View(address, _) => addresses.push(*address),
                Root::Constants(values) => constants.extend_from_slice(values),
                _ => {}
            }
        }
        let ready = crate::memory::by_address::ready(list, heap, &addresses, &constants, writes);
        self.scratch.addresses = addresses;
        self.scratch.constants = constants;
        ready
    }
}
