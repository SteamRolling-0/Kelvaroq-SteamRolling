// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::dlss::lighting::pass::{compute, texture, views};
use super::{Frame, ffx, sdk};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, Result};

const RGBA: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
const Z: DXGI_FORMAT = DXGI_FORMAT_R32_FLOAT;
const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
const WRITE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
type Kernel = (ID3D12RootSignature, ID3D12PipelineState);

pub(super) struct Pass {
    split: Kernel,
    compose: Kernel,
    depth: [ID3D12Resource; 2],
    motion: ID3D12Resource,
    noisy: [ID3D12Resource; 2],
    pub(super) clean: [ID3D12Resource; 2],
    pub output: ID3D12Resource,
}

pub(super) struct Inputs<'a> {
    pub textures: [&'a ID3D12Resource; 3],
    pub formats: [DXGI_FORMAT; 3],
    pub guides: &'a [ID3D12Resource; 3],
}

impl Pass {
    pub(super) fn new(device: &ID3D12Device, size: [u32; 2]) -> Result<Self> {
        let rgba = || texture(device, size, RGBA);
        Ok(Self {
            split: compute(device, include_str!("split.hlsl"), 9, 6, 4)?,
            compose: compute(device, include_str!("compose.hlsl"), 2, 10, 1)?,
            depth: [texture(device, size, Z)?, texture(device, size, Z)?],
            motion: rgba()?,
            noisy: [rgba()?, rgba()?],
            clean: [rgba()?, rgba()?],
            output: rgba()?,
        })
    }

    pub(super) fn tables(
        &self,
        device: &ID3D12Device,
        input: &Inputs<'_>,
        slot: usize,
    ) -> Result<[ID3D12DescriptorHeap; 2]> {
        let [color, depth, motion] = input.textures;
        let [c, z, v] = input.formats;
        let [d, s, n] = input.guides;
        Ok([
            views(
                device,
                [color, depth, motion, d, s, &self.depth[1 - slot]],
                [c, z, v, RGBA, RGBA, Z],
                [
                    &self.depth[slot],
                    &self.motion,
                    &self.noisy[0],
                    &self.noisy[1],
                ],
            )?,
            views(
                device,
                [
                    color,
                    d,
                    s,
                    n,
                    &self.depth[slot],
                    &self.motion,
                    &self.noisy[0],
                    &self.noisy[1],
                    &self.clean[0],
                    &self.clean[1],
                ],
                [c, RGBA, RGBA, RGBA, Z, RGBA, RGBA, RGBA, RGBA, RGBA],
                [&self.output],
            )?,
        ])
    }

    pub(super) fn record(
        &self,
        list: &ID3D12GraphicsCommandList,
        input: &Inputs<'_>,
        tables: &[ID3D12DescriptorHeap; 2],
        now: &Frame,
        previous: Option<&Frame>,
        dispatch: impl FnOnce(&ffx::Header) -> u32,
    ) -> u32 {
        let slot = now.index as usize & 1;
        let [w, h] = now.size;
        let run = |(root, pipeline): &Kernel, table: &ID3D12DescriptorHeap, words: &[u32]| unsafe {
            list.SetDescriptorHeaps(&[Some(table.clone())]);
            list.SetComputeRootSignature(root);
            list.SetPipelineState(pipeline);
            list.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, table.GetGPUDescriptorHandleForHeapStart());
            list.Dispatch(w.div_ceil(8), h.div_ceil(8), 1);
        };
        let begin = |t: &ID3D12Resource| crate::host::transition(t, READ, WRITE);
        let end = |t: &ID3D12Resource| crate::host::transition(t, WRITE, READ);
        let depth = &self.depth[slot];
        let split = [depth, &self.motion, &self.noisy[0], &self.noisy[1]];
        let projection = now.matrices.view_to_clip;
        let old = previous.unwrap_or(now);
        let f = f32::to_bits;
        let words = [
            w,
            h,
            f(projection[2][2]),
            f(projection[3][2]),
            f(1.0 / w as f32),
            f(1.0 / h as f32),
            f(now.jitter[0] - old.jitter[0]),
            f(now.jitter[1] - old.jitter[1]),
            u32::from(previous.is_some()),
        ];
        unsafe {
            list.ResourceBarrier(&split.map(begin));
            run(&self.split, &tables[0], &words);
            list.ResourceBarrier(&split.map(end));
            list.ResourceBarrier(&self.clean.each_ref().map(begin));
        }
        let signals = sdk::Signals {
            guides: input.guides,
            depth,
            motion: &self.motion,
            noisy: &self.noisy,
            clean: &self.clean,
        };
        let rc = sdk::evaluate(list.as_raw(), signals, now, previous, dispatch);
        unsafe {
            list.ResourceBarrier(&self.clean.each_ref().map(end));
            if rc == ffx::OK {
                list.ResourceBarrier(&[begin(&self.output)]);
                run(&self.compose, &tables[1], &now.size);
                list.ResourceBarrier(&[end(&self.output)]);
            }
        }
        rc
    }
}
