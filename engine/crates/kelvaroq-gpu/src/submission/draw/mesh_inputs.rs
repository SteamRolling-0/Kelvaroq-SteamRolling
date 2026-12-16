// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::roots::{raw_window, srv_key};
use super::{Root, State};
use crate::diag::gpu_markers::ListMarkers;
use crate::host::mesh_trail::{self, Mesh, Source};
use crate::pipeline::host::{HostPipeline, bounded_root_srvs, tabled_root_view, title_root_view};
use crate::submission::descriptor::host::raw_srv_elements;

impl State {
    pub(super) fn mesh_inputs(
        &self,
        p: &HostPipeline,
        groups: u32,
        markers: &ListMarkers,
    ) -> Option<Mesh> {
        if !mesh_trail::enabled() {
            return None;
        }
        let mut mesh = Mesh::new(&p.name, groups, markers);
        for stage in &p.stages {
            for &(slot, _) in &stage.root_srvs {
                if title_root_view(slot) {
                    mesh.add(self.mesh_source(slot, stage.plan.biased(slot)));
                }
            }
        }
        Some(mesh)
    }

    fn mesh_source(&self, slot: u8, biased: bool) -> Option<Source> {
        if !tabled_root_view(false, slot, bounded_root_srvs()) {
            return None;
        }
        let &Root::View(address, _) = self.graphics.get(usize::from(slot))? else {
            return None;
        };
        let key = srv_key(self.heaps[0], address, biased);
        let (index, Some(copy)) = self.root_uav_slots.get(&key)? else {
            return None;
        };
        let (base, _) = copy.span();
        let (start, bytes) = srv_span(
            copy.gpu(base),
            copy.offset(address),
            copy.left(address),
            biased,
        )?;
        Some(Source {
            slot,
            index: *index,
            address,
            start,
            bytes,
        })
    }
}

fn srv_span(base: u64, offset: u64, left: u64, biased: bool) -> Option<(u64, u64)> {
    let (first, len) = raw_window(offset, left, biased)?;
    Some((
        base.checked_add(first)?,
        u64::from(raw_srv_elements(len)) * 4,
    ))
}
