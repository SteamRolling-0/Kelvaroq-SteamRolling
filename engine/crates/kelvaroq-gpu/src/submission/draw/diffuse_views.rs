// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DIMENSION_TEXTURE2D, ID3D12Resource};
use windows::core::Interface;

use crate::device::object::This;
use crate::submission::descriptor::View;

use super::{Root, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Via {
    Direct,
    Cast,
    Alias,
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ViewFacts {
    pub(crate) slot: u8,
    pub(crate) entry: u32,
    pub(crate) written: bool,
    pub(crate) via: Via,
    pub(crate) object: usize,
    pub(crate) address: u64,
    pub(crate) host: usize,
    pub(crate) format: u32,
    pub(crate) texture_format: u32,
    pub(crate) size: [u32; 2],
    pub(crate) flat: bool,
    pub(crate) mip: u32,
    pub(crate) plane: u32,
}

const VIEW_TEXTURE2D: u32 = 4;

pub(crate) fn described(words: Option<&[u32; 10]>, written: bool) -> (u32, u32, u32) {
    let Some(w) = words else { return (0, 0, 0) };
    let format = crate::textures::resource::pc_format(w[0]);
    if w[1] != VIEW_TEXTURE2D {
        return (format, u32::MAX, u32::MAX);
    }
    if written {
        (format, w[2], w[3])
    } else {
        (format, w[4], w[6])
    }
}

impl State {
    pub(crate) fn entry_facts(&self, compute: bool, slot: u8, entry: u32) -> Option<ViewFacts> {
        let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(slot)) else {
            return None;
        };
        use crate::textures::resource;
        let view = crate::submission::descriptor::view(table.checked_add(u64::from(entry) * 32)?)?;
        let shown = self
            .listed_slot(compute, slot, entry)
            .and_then(|index| {
                let heap = self.heap_of(table)?.host()?;
                crate::diag::view_targets::shown_object(heap.cpu(index).ptr)
            })
            .unwrap_or(0);
        let (written, via, object, address, words, copy) = match &view {
            View::Unordered(object, _, words) | View::Shader(object, words) => {
                let written = matches!(&view, View::Unordered(..));
                let copy = resource::host_copy_made(*object as This)
                    .filter(|c| c.texture.as_raw() as usize == shown);
                let via = if copy.is_some() {
                    Via::Direct
                } else {
                    Via::Nothing
                };
                let at = if *object == 0 {
                    0
                } else {
                    resource::trace_address(*object as This)
                };
                (written, via, *object, at, *words, copy)
            }
            View::Placed(written, resource, desc) => {
                let at = u64::from(desc[10]) | u64::from(desc[11]) << 32;
                let mut words: [u32; 10] = desc[..10].try_into().ok()?;
                if words[0] == 0 {
                    words[0] = resource[8];
                }
                let (object, via, copy) = match resource::trace_placed(at, resource, shown) {
                    Some((id, alias, copy)) => {
                        (id, if alias { Via::Alias } else { Via::Cast }, Some(copy))
                    }
                    None => (0, Via::Nothing, None),
                };
                (*written, via, object, at, Some(words), copy)
            }
            _ => return None,
        };
        let (format, mip, plane) = described(words.as_ref(), written);
        let (size, flat, texture_format) = copy
            .as_ref()
            .map_or(([0, 0], false, 0), |c| shape(&c.texture));
        Some(ViewFacts {
            slot,
            entry,
            written,
            via,
            object,
            address,
            host: shown,
            format: if format == 0 { texture_format } else { format },
            texture_format,
            size,
            flat,
            mip,
            plane,
        })
    }
}

impl State {
    pub(super) fn trace_diffuse(
        &self,
        list: &crate::host::HostList,
        stage: &crate::pipeline::host::Stage,
        compute: bool,
    ) {
        use crate::diag::capture::diffuse;
        use kelvaroq_shader::{ResourceType, RootType};
        let Some(frame) = diffuse::traced_frame() else {
            return;
        };
        let watched = diffuse::watched(&stage.shader.hash);
        if watched.is_none() && !diffuse::any_written() {
            return;
        }
        let t = stage.translated();
        let mut facts: Vec<ViewFacts> = Vec::new();
        let mut constants: Vec<u32> = Vec::new();
        for u in &t.used {
            match u.root {
                RootType::Table
                    if matches!(u.kind, ResourceType::Srv | ResourceType::Uav)
                        && u.table_offset_dwords.is_multiple_of(8) =>
                {
                    let entry = u.table_offset_dwords / 8;
                    if facts.iter().any(|f| f.slot == u.slot && f.entry == entry) {
                        continue;
                    }
                    if let Some(f) = self.entry_facts(compute, u.slot, entry) {
                        facts.push(f);
                    }
                }
                RootType::Constants if watched.is_some() && constants.is_empty() => {
                    if let Some(Root::Constants(words)) =
                        self.roots_ref(compute).get(usize::from(u.slot))
                    {
                        constants.extend(words.iter().take(16));
                    }
                }
                _ => {}
            }
        }
        match watched {
            Some(by) => {
                diffuse::producer(frame, list.id(), &stage.shader.hash, by, &facts, &constants)
            }
            None => diffuse::readers(
                frame,
                list.id(),
                &stage.shader.hash,
                stage.shader.stage,
                &facts,
            ),
        }
    }
}

fn shape(texture: &ID3D12Resource) -> ([u32; 2], bool, u32) {
    let d = unsafe { texture.GetDesc() };
    let flat = d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && d.SampleDesc.Count == 1
        && d.DepthOrArraySize == 1;
    (
        [u32::try_from(d.Width).unwrap_or(u32::MAX), d.Height],
        flat,
        d.Format.0 as u32,
    )
}
