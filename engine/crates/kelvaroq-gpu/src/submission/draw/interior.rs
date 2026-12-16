// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use kelvaroq_shader::{ResourceType, RootType};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::{Root, State};
use crate::device::object::This;
use crate::host::{self, HostList};
use crate::pipeline::{host::Stage, translator};
use crate::submission::descriptor::{self, View};
use crate::textures::resource;

mod pass;

const RESOLVE: &str = "34fb51b8a0312e82";
type Entry = (u8, u32);
const UNPACKED: Entry = (1, 176);
const PACKED: Entry = (1, 184);
const DEPTH: Entry = (0, 688);
const PARAMETERS: Entry = (1, 224);

fn requested(value: Option<&str>, uniform_level: Option<f32>) -> bool {
    uniform_level.is_none() && value.is_some_and(|s| s.trim() == "1")
}

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        requested(
            std::env::var("KELVAROQ_NORT_INTERIOR_FIX").ok().as_deref(),
            crate::raytracing::absent::light_level(),
        )
    })
}

fn eligible(hash: &str, queries: bool, separate_queue: bool, replaced: bool) -> bool {
    hash == RESOLVE && !queries && !separate_queue && !replaced
}

fn signature(kind: impl Fn(Entry) -> Option<ResourceType>) -> bool {
    kind(PACKED) == Some(ResourceType::Uav)
        && kind(UNPACKED) == Some(ResourceType::Uav)
        && kind(DEPTH) == Some(ResourceType::Srv)
        && kind(PARAMETERS) == Some(ResourceType::Cbv)
}

fn covers([w, h]: [u32; 2], groups: [u32; 3]) -> bool {
    (1..=pass::MAX_SIDE).contains(&w)
        && (1..=pass::MAX_SIDE).contains(&h)
        && groups == [w.div_ceil(8), h.div_ceil(4), 1]
}

fn texture_size(desc: &D3D12_RESOURCE_DESC, format: DXGI_FORMAT) -> Option<[u32; 2]> {
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.Format != format
        || desc.SampleDesc.Count != 1
        || desc.DepthOrArraySize != 1
    {
        return None;
    }
    Some([desc.Width.try_into().ok()?, desc.Height])
}

fn diffuse(view: View) -> Option<usize> {
    let View::Unordered(id, 0, words) = view else {
        return None;
    };
    if let Some(w) = words
        && ((w[0] != 0 && w[0] != DXGI_FORMAT_R32_UINT.0 as u32)
            || w[1] != D3D12_UAV_DIMENSION_TEXTURE2D.0 as u32
            || w[2] != 0
            || w[3] != 0)
    {
        return None;
    }
    (id != 0).then_some(id)
}

fn depth(view: View) -> Option<usize> {
    let View::Shader(id, Some(w)) = view else {
        return None;
    };
    (id != 0
        && w[0] == DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS.0 as u32
        && w[1] == D3D12_SRV_DIMENSION_TEXTURE2D.0 as u32
        && w[4] == 0
        && w[6] == 0)
        .then_some(id)
}

fn parameters(word: u32, heap_slot: u32) -> Option<(u32, u32)> {
    use kelvaroq_shader::emit::{CONSTANTS_IN_HEAP, CONSTANTS_REACH};
    if word & CONSTANTS_IN_HEAP == 0 {
        return Some((word, 0));
    }
    let offset = (word ^ CONSTANTS_IN_HEAP).checked_mul(16)?;
    (u64::from(offset) + 48 <= CONSTANTS_REACH).then_some((heap_slot, offset))
}

impl State {
    fn resolve_views(&self, groups: [u32; 3]) -> Option<pass::Bindings> {
        let table = |slot: u8| match self.roots_ref(true).get(usize::from(slot))? {
            Root::Table(handle) => Some(*handle),
            _ => None,
        };
        let heap = self.heap_of(table(1)?)?;
        if heap.samplers() || !std::ptr::eq(heap, self.heap_of(table(0)?)?) {
            return None;
        }
        let view = |(slot, dword): Entry| {
            let at = table(slot)?.checked_add(u64::from(dword) * 4)?;
            heap.index(at)?;
            descriptor::view(at)
        };
        let output = diffuse(view(PACKED)?)?;
        if diffuse(view(UNPACKED)?)? != output {
            return None;
        }
        let z = depth(view(DEPTH)?)?;
        let copy = resource::host_copy_made(output as This)?;
        let plane = resource::host_copy_made(z as This)?;
        let (color_desc, z_desc) = unsafe { (copy.texture.GetDesc(), plane.texture.GetDesc()) };
        let size = texture_size(&color_desc, DXGI_FORMAT_R32_UINT)?;
        if !covers(size, groups)
            || texture_size(&z_desc, DXGI_FORMAT_R32G8X24_TYPELESS)? != size
            || !matches!(view(PARAMETERS)?, View::Constant(1.., 48..))
        {
            return None;
        }
        let host = heap.host()?;
        let tr = translator::chosen();
        let handle = |slot: u32| {
            (slot < tr.view_heap_limit() && slot != host.title_null())
                .then(|| host.gpu_handle(slot))
        };
        let word = |(slot, dword): Entry| self.listed_word(true, slot, dword / 8);
        let (constants, offset) = parameters(word(PARAMETERS)?, tr.heap_view_slot())?;
        Some(pass::Bindings {
            size,
            offset,
            parameters: handle(constants)?,
            depth: handle(word(DEPTH)?)?,
            diffuse: handle(word(PACKED)?)?,
        })
    }

    pub(super) fn limit_diffuse(&mut self, list: &HostList, stage: &Stage, groups: [u32; 3]) {
        let hash = &stage.shader.hash;
        if hash != RESOLVE || !stage.plan.lists || !enabled() {
            return;
        }
        let t = stage.translated();
        if !eligible(
            hash,
            translator::chosen().host_queries(),
            host::compute_queue::enabled(),
            t.replaced,
        ) || !signature(|(slot, offset)| {
            t.used
                .iter()
                .find(|u| {
                    u.root == RootType::Table && u.slot == slot && u.table_offset_dwords == offset
                })
                .map(|u| u.kind)
        }) {
            return;
        }
        let Some(bindings) = self.resolve_views(groups) else {
            return;
        };
        static PASS: OnceLock<Option<pass::Pass>> = OnceLock::new();
        let Some(pass) = PASS.get_or_init(|| {
            pass::Pass::new(&host::host()?.device)
                .inspect_err(|error| tracing::warn!(%error, "diffuse history filter unavailable"))
                .ok()
        }) else {
            return;
        };
        list.list.call(move |cmd| pass.record(cmd, bindings));
        self.host_roots[1] = 0;
        self.host_pipeline = 0;
    }
}
