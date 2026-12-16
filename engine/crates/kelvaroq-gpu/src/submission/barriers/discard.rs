use super::{
    DecodedCall, HostList, LAYOUT_RENDER_TARGET, LAYOUT_SHADER_RESOURCE, LAYOUT_UNDEFINED,
    TextureBarrier,
};
use crate::submission::keep_contents::{FLAG_DISCARD, subresources};
use crate::textures::resource::HostTexture;
use std::sync::OnceLock;
use windows::Win32::Graphics::Direct3D12::*;

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("KELVAROQ_ALIAS_DISCARD_ZERO").is_ok_and(|s| s.trim() == "0"))
}

fn discarded(shared: bool, layout: [u32; 2], flags: u32) -> bool {
    shared && layout == [LAYOUT_UNDEFINED, LAYOUT_SHADER_RESOURCE] && flags & FLAG_DISCARD != 0
}

#[derive(Clone, Copy)]
pub(super) struct Target(D3D12_RESOURCE_DESC);

pub(super) fn target(copy: &HostTexture, layout: [u32; 2], flags: u32) -> Option<Target> {
    if !discarded(copy.shared(), layout, flags) || !enabled() || copy.shape()[2] != 1 {
        return None;
    }
    Target::new(unsafe { copy.texture.GetDesc() })
}

impl Target {
    fn new(desc: D3D12_RESOURCE_DESC) -> Option<Self> {
        let typed = matches!(desc.Format.0,
            2..=4 | 6..=8 | 10..=14 | 16..=18 | 24..=26 | 28..=32 | 34..=38 |
            41..=43 | 49..=52 | 54 | 56..=59 | 61..=65 | 85..=89 | 91 | 93 | 115
        );
        (typed
            && desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET)
            && matches!(
                desc.Dimension,
                D3D12_RESOURCE_DIMENSION_TEXTURE1D
                    | D3D12_RESOURCE_DIMENSION_TEXTURE2D
                    | D3D12_RESOURCE_DIMENSION_TEXTURE3D
            ))
        .then_some(Self(desc))
    }

    fn views(self, sub: [u32; 6]) -> impl Iterator<Item = D3D12_RENDER_TARGET_VIEW_DESC> {
        let d = self.0;
        let mips = u32::from(d.MipLevels).max(1);
        let volume = d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D;
        let slices = if volume {
            1
        } else {
            u32::from(d.DepthOrArraySize)
        };
        subresources([mips, slices, 1], sub)
            .into_iter()
            .map(move |index| {
                let (mip, slice) = (index % mips, index / mips);
                let mut view = D3D12_RENDER_TARGET_VIEW_DESC {
                    Format: d.Format,
                    ..Default::default()
                };
                if volume {
                    view.ViewDimension = D3D12_RTV_DIMENSION_TEXTURE3D;
                    view.Anonymous.Texture3D = D3D12_TEX3D_RTV {
                        MipSlice: mip,
                        FirstWSlice: 0,
                        WSize: (u32::from(d.DepthOrArraySize) >> mip).max(1),
                    };
                } else if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE1D {
                    view.ViewDimension = D3D12_RTV_DIMENSION_TEXTURE1DARRAY;
                    view.Anonymous.Texture1DArray = D3D12_TEX1D_ARRAY_RTV {
                        MipSlice: mip,
                        FirstArraySlice: slice,
                        ArraySize: 1,
                    };
                } else if d.SampleDesc.Count > 1 {
                    view.ViewDimension = D3D12_RTV_DIMENSION_TEXTURE2DMSARRAY;
                    view.Anonymous.Texture2DMSArray = D3D12_TEX2DMS_ARRAY_RTV {
                        FirstArraySlice: slice,
                        ArraySize: 1,
                    };
                } else {
                    view.ViewDimension = D3D12_RTV_DIMENSION_TEXTURE2DARRAY;
                    view.Anonymous.Texture2DArray = D3D12_TEX2D_ARRAY_RTV {
                        MipSlice: mip,
                        FirstArraySlice: slice,
                        ArraySize: 1,
                        PlaneSlice: 0,
                    };
                }
                view
            })
    }

    fn clear(
        self,
        list: &ID3D12GraphicsCommandList7,
        sub: [u32; 6],
        mut rtv: impl FnMut(&D3D12_RENDER_TARGET_VIEW_DESC) -> D3D12_CPU_DESCRIPTOR_HANDLE,
    ) {
        for view in self.views(sub) {
            unsafe { list.ClearRenderTargetView(rtv(&view), &[0.0; 4], None) };
        }
    }
}

fn split(barrier: TextureBarrier) -> [TextureBarrier; 2] {
    let mut enter = barrier;
    let mut leave = barrier;
    enter.layout[1] = LAYOUT_RENDER_TARGET;
    enter.sync[1] = D3D12_BARRIER_SYNC_RENDER_TARGET.0 as u32;
    enter.access[1] = D3D12_BARRIER_ACCESS_RENDER_TARGET.0 as u32;
    leave.layout[0] = enter.layout[1];
    leave.sync[0] = enter.sync[1];
    leave.access[0] = enter.access[1];
    leave.flags = 0;
    [enter, leave]
}

pub(super) fn record(list: &HostList, read: &DecodedCall) {
    let mut globals = read.kept.as_slice();
    let mut first = 0;
    for &(index, target) in &read.clears {
        list.list.require_direct();
        list.list.barriers(globals, &read.textures[first..index]);
        globals = &[];
        let [enter, leave] = split(read.textures[index]);
        let texture = read.copies[read.says[index].0].texture.clone();
        let sub = enter.sub;
        list.list.barriers(&[], &[enter]);
        list.list.call(move |commands| {
            let Some(host) = crate::host::host() else {
                return;
            };
            target.clear(commands, sub, |view| {
                host.rtv(0, Some(&texture), Some(view))
            });
        });
        list.list.barriers(&[], &[leave]);
        first = index + 1;
    }
    list.list.barriers(globals, &read.textures[first..]);
}
