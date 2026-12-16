// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

use crate::host::HostList;
use crate::submission::record_lean::{self, Count, Piece};

pub(super) fn on() -> bool {
    record_lean::on(Piece::State)
}

pub(super) trait FixedTarget {
    fn fixed_key(&self) -> u64;
    fn send_topology(&self, host: i32);
    fn send_viewports(&self, viewports: &[D3D12_VIEWPORT]);
    fn send_scissors(&self, rects: &[RECT]);
    fn send_blend_factor(&self, factor: Option<&[f32; 4]>);
    fn send_stencil_ref(&self, reference: u32);
    fn send_depth_bounds(&self, min: f32, max: f32);
}

impl FixedTarget for HostList {
    fn fixed_key(&self) -> u64 {
        HostList::fixed_key(self)
    }

    fn send_topology(&self, host: i32) {
        self.list.topology(host);
    }

    fn send_viewports(&self, viewports: &[D3D12_VIEWPORT]) {
        crate::submission::draw::viewports(self, viewports);
    }

    fn send_scissors(&self, rects: &[RECT]) {
        crate::submission::draw::scissors(self, rects);
    }

    fn send_blend_factor(&self, factor: Option<&[f32; 4]>) {
        crate::submission::draw::blend_factor(self, factor);
    }

    fn send_stencil_ref(&self, reference: u32) {
        crate::submission::draw::stencil_ref(self, reference);
    }

    fn send_depth_bounds(&self, min: f32, max: f32) {
        crate::submission::draw::depth_bounds(self, min, max);
    }
}

pub(super) struct TitleFixed<'a> {
    pub(super) topology: Option<i32>,
    pub(super) viewports: &'a [D3D12_VIEWPORT],
    pub(super) scissors: &'a [RECT],
    pub(super) blend: Option<[f32; 4]>,
    pub(super) stencil: Option<u32>,
    pub(super) depth_bounds: Option<[f32; 2]>,
}

#[derive(Default)]
pub(crate) struct Posed {
    key: u64,
    known: u8,
    topology: i32,
    viewports: Vec<[u32; 6]>,
    scissors: Vec<[i32; 4]>,
    blend: Option<[u32; 4]>,
    stencil: u32,
    depth_bounds: [u32; 2],
}

const TOPOLOGY: u8 = 1;
const VIEWPORTS: u8 = 2;
const SCISSORS: u8 = 4;
const BLEND: u8 = 8;
const STENCIL: u8 = 16;
const DEPTH_BOUNDS: u8 = 32;

fn viewport_bits(v: &D3D12_VIEWPORT) -> [u32; 6] {
    [
        v.TopLeftX, v.TopLeftY, v.Width, v.Height, v.MinDepth, v.MaxDepth,
    ]
    .map(f32::to_bits)
}

fn rect_bits(r: &RECT) -> [i32; 4] {
    [r.left, r.top, r.right, r.bottom]
}

impl Posed {
    pub(crate) fn forget(&mut self) {
        self.known = 0;
    }

    fn must_go(&mut self, key: u64, state: u8, same: impl FnOnce(&Self) -> bool) -> bool {
        if self.key != key {
            self.key = key;
            self.known = 0;
        }
        let goes = (self.known & state) == 0 || !same(self);
        self.known |= state;
        record_lean::count(
            if goes {
                Count::StateSent
            } else {
                Count::StateFiltered
            },
            1,
        );
        goes
    }

    pub(super) fn topology_to(&mut self, list: &impl FixedTarget, host: i32) -> bool {
        let goes = self.must_go(list.fixed_key(), TOPOLOGY, |p| p.topology == host);
        if goes {
            self.topology = host;
            list.send_topology(host);
        }
        goes
    }

    pub(super) fn viewports_to(
        &mut self,
        list: &impl FixedTarget,
        viewports: &[D3D12_VIEWPORT],
    ) -> bool {
        let same = |p: &Self| {
            p.viewports.len() == viewports.len()
                && p.viewports
                    .iter()
                    .zip(viewports)
                    .all(|(a, b)| *a == viewport_bits(b))
        };
        let goes = self.must_go(list.fixed_key(), VIEWPORTS, same);
        if goes {
            self.viewports.clear();
            self.viewports.extend(viewports.iter().map(viewport_bits));
            list.send_viewports(viewports);
        }
        goes
    }

    pub(super) fn scissors_to(&mut self, list: &impl FixedTarget, rects: &[RECT]) -> bool {
        let same = |p: &Self| {
            p.scissors.len() == rects.len()
                && p.scissors
                    .iter()
                    .zip(rects)
                    .all(|(a, b)| *a == rect_bits(b))
        };
        let goes = self.must_go(list.fixed_key(), SCISSORS, same);
        if goes {
            self.scissors.clear();
            self.scissors.extend(rects.iter().map(rect_bits));
            list.send_scissors(rects);
        }
        goes
    }

    pub(super) fn blend_factor_to(
        &mut self,
        list: &impl FixedTarget,
        factor: Option<&[f32; 4]>,
    ) -> bool {
        let bits = factor.map(|f| f.map(f32::to_bits));
        let goes = self.must_go(list.fixed_key(), BLEND, |p| p.blend == bits);
        if goes {
            self.blend = bits;
            list.send_blend_factor(factor);
        }
        goes
    }

    pub(super) fn stencil_ref_to(&mut self, list: &impl FixedTarget, reference: u32) -> bool {
        let goes = self.must_go(list.fixed_key(), STENCIL, |p| p.stencil == reference);
        if goes {
            self.stencil = reference;
            list.send_stencil_ref(reference);
        }
        goes
    }

    pub(super) fn depth_bounds_to(&mut self, list: &impl FixedTarget, min: f32, max: f32) -> bool {
        let bits = [min.to_bits(), max.to_bits()];
        let goes = self.must_go(list.fixed_key(), DEPTH_BOUNDS, |p| p.depth_bounds == bits);
        if goes {
            self.depth_bounds = bits;
            list.send_depth_bounds(min, max);
        }
        goes
    }

    pub(super) fn replay_to(&mut self, list: &impl FixedTarget, title: &TitleFixed) {
        record_lean::count(Count::StateReplays, 1);
        self.forget();
        if let Some(host) = title.topology {
            self.topology_to(list, host);
        }
        if !title.viewports.is_empty() {
            self.viewports_to(list, title.viewports);
        }
        if !title.scissors.is_empty() {
            self.scissors_to(list, title.scissors);
        }
        if let Some(factor) = title.blend {
            self.blend_factor_to(list, Some(&factor));
        }
        if let Some(reference) = title.stencil {
            self.stencil_ref_to(list, reference);
        }
        if let Some([min, max]) = title.depth_bounds {
            self.depth_bounds_to(list, min, max);
        }
    }
}
