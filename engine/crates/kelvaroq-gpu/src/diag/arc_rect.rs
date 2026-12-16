// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RTV_DIMENSION_TEXTURE2D,
    D3D12_RTV_DIMENSION_TEXTURE2DARRAY, D3D12_VIEWPORT, ID3D12Resource,
};
use windows::core::Interface;

use crate::host::compute_queue::TargetSet;

type Size = [u32; 2];

fn history() -> Option<&'static Mutex<History>> {
    static HISTORY: OnceLock<Option<Mutex<History>>> = OnceLock::new();
    HISTORY
        .get_or_init(|| {
            let mut value = [0u16; 2];
            let n = unsafe {
                windows_sys::Win32::System::Environment::GetEnvironmentVariableW(
                    windows_sys::core::w!("KELVAROQ_ARC_RECT_DIAG"),
                    value.as_mut_ptr(),
                    value.len() as u32,
                )
            };
            configured(value.get(..n as usize))
        })
        .as_ref()
}

fn configured(value: Option<&[u16]>) -> Option<Mutex<History>> {
    matches!(value, Some([c]) if *c == u16::from(b'1')).then(Mutex::default)
}

#[derive(Clone, Copy)]
pub(crate) struct Target {
    id: usize,
    size: Size,
    mip: u32,
    pub(crate) deferred: bool,
}

fn extent(texture: &ID3D12Resource, mip: u32) -> Option<Size> {
    let d = unsafe { texture.GetDesc() };
    if d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || mip >= u32::from(d.MipLevels).max(1) {
        return None;
    }
    mip_extent([u32::try_from(d.Width).ok()?, d.Height], mip)
}

fn mip_extent([w, h]: Size, mip: u32) -> Option<Size> {
    Some([w.checked_shr(mip)?.max(1), h.checked_shr(mip)?.max(1)])
}

pub(crate) fn target(set: &TargetSet) -> Option<Target> {
    history()?;
    let (texture, view) = set
        .colours
        .iter()
        .find_map(|(t, v)| t.as_ref().map(|texture| (texture, v.as_ref())))?;
    let mip = match view {
        None => 0,
        Some(v) if v.ViewDimension == D3D12_RTV_DIMENSION_TEXTURE2D => unsafe {
            v.Anonymous.Texture2D.MipSlice
        },
        Some(v) if v.ViewDimension == D3D12_RTV_DIMENSION_TEXTURE2DARRAY => unsafe {
            v.Anonymous.Texture2DArray.MipSlice
        },
        _ => return None,
    };
    Some(Target {
        id: texture.as_raw() as usize,
        size: extent(texture, mip)?,
        mip,
        deferred: false,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reconstruction {
    render: Size,
    output: Size,
    color_base: Size,
    output_base: Size,
    color_texture: Size,
    output_texture: Size,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Raster {
    render: Size,
    output: Size,
    view: Size,
    mip: u32,
    deferred_bind: bool,
    viewport_xywh: [f32; 4],
    scissor_ltrb: [i32; 4],
    counts: [usize; 2],
}

impl Raster {
    fn sample(
        sizes: Reconstruction,
        target: Target,
        viewports: &[D3D12_VIEWPORT],
        scissors: &[RECT],
    ) -> Option<Self> {
        let v = viewports.first()?;
        let r = scissors.first()?;
        Some(Self {
            render: sizes.render,
            output: sizes.output,
            view: target.size,
            mip: target.mip,
            deferred_bind: target.deferred,
            viewport_xywh: [v.TopLeftX, v.TopLeftY, v.Width, v.Height],
            scissor_ltrb: [r.left, r.top, r.right, r.bottom],
            counts: [viewports.len(), scissors.len()],
        })
    }

    fn budget(&self) -> usize {
        let [w, h] = self.view;
        let [x, _, width, _] = self.viewport_xywh;
        let [left, _, right, _] = self.scissor_ltrb;
        let quarter = w as f32 / 4.0;
        if [
            width,
            x + width,
            right as f32,
            (i64::from(right) - i64::from(left)) as f32,
        ]
        .contains(&quarter)
        {
            2
        } else if self.viewport_xywh == [0.0, 0.0, w as f32, h as f32]
            && self.scissor_ltrb == [0, 0, w as i32, h as i32]
        {
            0
        } else {
            1
        }
    }
}

const MAX_LAYOUTS: usize = 16;
const MAX_RASTERS: usize = 48;

#[derive(Default)]
struct History {
    last: Option<(Reconstruction, [usize; 2])>,
    layouts: Vec<Reconstruction>,
    rasters: [Vec<(usize, &'static str, Raster)>; 3],
    targets: Vec<usize>,
}

impl History {
    fn accept(&mut self, layout: Reconstruction, resources: [usize; 2]) -> bool {
        self.last = Some((layout, resources));
        if self.layouts.len() >= MAX_LAYOUTS || self.layouts.contains(&layout) {
            return false;
        }
        self.layouts.push(layout);
        true
    }

    fn observe(
        &mut self,
        target: Target,
        viewports: &[D3D12_VIEWPORT],
        scissors: &[RECT],
    ) -> Option<(usize, &'static str, Raster)> {
        let (sizes, [color, output]) = self.last?;
        let widths = [sizes.render[0], sizes.output[0]];
        let role = if target.id == color {
            "last XeSS input"
        } else if target.id == output {
            "last XeSS output"
        } else if widths.contains(&target.size[0].saturating_mul(4)) {
            "quarter-width target"
        } else if [
            sizes.render,
            sizes.output,
            sizes.color_texture,
            sizes.output_texture,
        ]
        .iter()
        .any(|s| target.size[0] == s[0] || target.size[1] == s[1])
        {
            "shared dimension"
        } else {
            return None;
        };
        let raster = Raster::sample(sizes, target, viewports, scissors)?;
        let seen = &mut self.rasters[raster.budget()];
        let key = (target.id, role, raster);
        if seen.len() >= MAX_RASTERS || seen.contains(&key) {
            return None;
        }
        seen.push(key);
        let index = self
            .targets
            .iter()
            .position(|&id| id == target.id)
            .unwrap_or_else(|| {
                self.targets.push(target.id);
                self.targets.len() - 1
            });
        Some((index, role, raster))
    }
}

pub(crate) fn reconstructed(
    color: &ID3D12Resource,
    out: &ID3D12Resource,
    render: Size,
    output: Size,
    color_base: Size,
    output_base: Size,
) {
    let Some(history) = history() else { return };
    let (Some(color_texture), Some(output_texture)) = (extent(color, 0), extent(out, 0)) else {
        return;
    };
    let layout = Reconstruction {
        render,
        output,
        color_base,
        output_base,
        color_texture,
        output_texture,
    };
    let resources = [color.as_raw() as usize, out.as_raw() as usize];
    if history
        .try_lock()
        .is_ok_and(|mut h| h.accept(layout, resources))
    {
        tracing::info!(?layout, "raster rectangles: XeSS dispatch (pixels)");
    }
}

pub(crate) fn draw(target: Target, viewports: &[D3D12_VIEWPORT], scissors: &[RECT]) {
    let Some(history) = history() else { return };
    let sample = history
        .try_lock()
        .ok()
        .and_then(|mut h| h.observe(target, viewports, scissors));
    if let Some((target, role, raster)) = sample {
        tracing::info!(
            target,
            role,
            ?raster,
            "raster rectangles: first draw (pixels, exclusive right and bottom)"
        );
    }
}
