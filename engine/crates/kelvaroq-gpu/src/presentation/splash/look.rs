// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

const CHECK_PERIOD: u64 = 6;
const GRID_SIDE: u32 = 4;
const SAMPLE_STRIDE: u64 = 512;
const BRIGHT: u8 = 40;
const LIT: u32 = 2;
const IN_A_ROW: u32 = 2;

static READBACK_BUFFER: Mutex<Option<ID3D12Resource>> = Mutex::new(None);
static ROW: AtomicU32 = AtomicU32::new(0);
static PICTURE_LIT: AtomicBool = AtomicBool::new(false);

pub(crate) fn is_picture_lit() -> bool {
    PICTURE_LIT.load(Ordering::Acquire)
}

pub(crate) fn wanted(frame: u64) -> bool {
    frame.is_multiple_of(CHECK_PERIOD) && !is_picture_lit() && super::is_holding() && !crate::pipeline::holding_input()
}

pub(crate) struct PictureCheck {
    buffer: ID3D12Resource,
    format: DXGI_FORMAT,
    pq_white: Option<f32>,
}

pub(crate) fn record(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    area: [u32; 4],
) -> Option<PictureCheck> {
    let d = unsafe { back.GetDesc() };
    if !matches!(
        d.Format,
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_R10G10B10A2_UNORM | DXGI_FORMAT_R16G16B16A16_FLOAT
    ) {
        return None;
    }
    let buffer = {
        let mut kept = READBACK_BUFFER.lock().unwrap_or_else(|e| e.into_inner());
        if kept.is_none() {
            *kept = create_readback(device);
        }
        kept.clone()?
    };
    let [left, top] = [area[0].min(d.Width as u32 - 1), area[1].min(d.Height - 1)];
    let [width, height] = [area[2].clamp(1, d.Width as u32 - left), area[3].clamp(1, d.Height - top)];
    for i in 0..GRID_SIDE * GRID_SIDE {
        let (x, y) = (
            left + ((2 * (i % GRID_SIDE) + 1) as u64 * u64::from(width) / u64::from(2 * GRID_SIDE)) as u32,
            top + (2 * (i / GRID_SIDE) + 1) * height / (2 * GRID_SIDE),
        );
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: unsafe { std::mem::transmute_copy(&buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: SAMPLE_STRIDE * u64::from(i),
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: d.Format,
                        Width: 1,
                        Height: 1,
                        Depth: 1,
                        RowPitch: D3D12_TEXTURE_DATA_PITCH_ALIGNMENT,
                    },
                },
            },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: unsafe { std::mem::transmute_copy(back) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let pixel = D3D12_BOX { left: x, top: y, front: 0, right: x + 1, bottom: y + 1, back: 1 };
        unsafe { list.CopyTextureRegion(&to, 0, 0, 0, &from, Some(&pixel)) };
    }
    Some(PictureCheck { buffer, format: d.Format, pq_white: crate::diag::capture::pq_white(d.Format) })
}

fn create_readback(device: &ID3D12Device) -> Option<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: SAMPLE_STRIDE * u64::from(GRID_SIDE * GRID_SIDE),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let mut buffer: Option<ID3D12Resource> = None;
    unsafe {
        device
            .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut buffer)
            .map_err(|e| tracing::warn!(error = %e, "launch window: no read-back buffer to look at the title's picture"))
            .ok()?;
    }
    let buffer = buffer?;
    crate::memory::host_pools::committed(crate::memory::host_pools::Pool::ReadBack, &heap, &buffer);
    Some(buffer)
}

pub(crate) fn read(look: &PictureCheck) {
    let mut data = std::ptr::null_mut();
    let lit = unsafe {
        if look.buffer.Map(0, None, Some(&mut data)).is_err() {
            return;
        }
        let bytes = std::slice::from_raw_parts(data.cast::<u8>(), (SAMPLE_STRIDE * u64::from(GRID_SIDE * GRID_SIDE)) as usize);
        let lit = bytes.chunks(SAMPLE_STRIDE as usize).filter(|pixel| measure_brightness(pixel, look.format, look.pq_white) >= BRIGHT).count() as u32;
        look.buffer.Unmap(0, None);
        lit
    };
    if lit < LIT {
        ROW.store(0, Ordering::Relaxed);
        return;
    }
    if ROW.fetch_add(1, Ordering::Relaxed) + 1 >= IN_A_ROW && !PICTURE_LIT.swap(true, Ordering::AcqRel) {
        tracing::info!(lit, of = GRID_SIDE * GRID_SIDE, "launch window: the title's picture is not black");
    }
}

fn measure_brightness(pixel: &[u8], format: DXGI_FORMAT, pq_white: Option<f32>) -> u8 {
    if let (DXGI_FORMAT_R10G10B10A2_UNORM, Some(white)) = (format, pq_white) {
        let [r, g, b] = crate::diag::capture::pq_texel(u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]), white);
        return r.max(g).max(b);
    }
    match format {
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            let v = u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]);
            let most = (v & 0x3ff).max((v >> 10) & 0x3ff).max((v >> 20) & 0x3ff);
            (most * 255 / 1023) as u8
        }
        DXGI_FORMAT_R16G16B16A16_FLOAT => {
            let most = (0..3)
                .map(|c| decode_half(u16::from_le_bytes([pixel[2 * c], pixel[2 * c + 1]])))
                .fold(0.0f32, f32::max)
                .clamp(0.0, 1.0);
            (most.powf(1.0 / 2.2) * 255.0) as u8
        }
        _ => pixel[0].max(pixel[1]).max(pixel[2]),
    }
}

fn decode_half(h: u16) -> f32 {
    let exp = i32::from((h >> 10) & 0x1f);
    if exp == 0 || exp == 0x1f || h & 0x8000 != 0 {
        return 0.0;
    }
    let mantissa = f32::from(h & 0x3ff) / 1024.0;
    (1.0 + mantissa) * 2f32.powi(exp - 15)
}
