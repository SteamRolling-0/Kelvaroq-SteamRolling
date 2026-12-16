// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{This, c_void};
use crate::host::HostList;
use crate::submission::barriers::{
    self, ACCESS_SHADER_RESOURCE, LAYOUT_UNORDERED_ACCESS, TextureBarrier,
};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D,
    D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE,
};
use windows::core::Interface;

#[derive(Debug, PartialEq, Eq)]
enum Access {
    Omit,
    Read,
    Transition,
}

fn access(desc: &D3D12_RESOURCE_DESC, render: [u32; 2], alias: bool, layout: u32) -> Access {
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.MipLevels != 1
        || desc.DepthOrArraySize != 1
        || desc.SampleDesc.Count != 1
        || render.contains(&0)
        || desc.Width < u64::from(render[0])
        || desc.Height < render[1]
        || desc
            .Flags
            .contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
    {
        return Access::Omit;
    }
    if alias || barriers::layout_permits(layout, ACCESS_SHADER_RESOURCE) {
        Access::Read
    } else if layout == LAYOUT_UNORDERED_ACCESS {
        Access::Transition
    } else {
        Access::Omit
    }
}

pub(super) struct Mask<'a> {
    pub(super) resource: Option<*mut c_void>,
    list: &'a HostList,
    back: Option<TextureBarrier>,
}

impl Drop for Mask<'_> {
    fn drop(&mut self) {
        if let Some(back) = self.back.take() {
            barriers::record_textures(&self.list.list, &[back]);
        }
    }
}

pub(super) fn bind(list: &HostList, resource: This, render: [u32; 2]) -> Mask<'_> {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var_os("KELVAROQ_DLSS_MASK_LAYOUT").is_none_or(|v| v != "0")
    });
    let mut mask = Mask {
        list,
        resource: None,
        back: None,
    };
    if !*ON {
        mask.resource = super::input(list, resource);
        return mask;
    }
    let Some((texture, alias)) = super::resolved_input(list, resource) else {
        return mask;
    };
    let Some(copy) = crate::textures::resource::host_copy_made(resource) else {
        return mask;
    };
    if copy.texture.as_raw() != texture.as_raw() {
        return mask;
    }
    let desc = unsafe { texture.GetDesc() };
    let layout = list.layout_here(&copy, 0);
    match access(&desc, render, alias, layout) {
        Access::Omit => return mask,
        Access::Read => {}
        Access::Transition => {
            let [there, back] =
                barriers::around(texture, barriers::WHOLE, layout, ACCESS_SHADER_RESOURCE);
            barriers::record_textures(&list.list, &[there]);
            mask.back = Some(back);
        }
    }
    mask.resource = Some(texture.as_raw());
    mask
}
