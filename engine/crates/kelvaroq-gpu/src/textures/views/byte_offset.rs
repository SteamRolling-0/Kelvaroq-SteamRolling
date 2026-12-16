// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

const IID_DEVICE15: GUID = GUID::from_u128(0x76cff76f_1e9b_4450_8cdc_34f1af788e5b);
const FEATURE_OPTIONS22: D3D12_FEATURE = D3D12_FEATURE(65);
const SRV_DIMENSION_BYTE_OFFSET: D3D12_SRV_DIMENSION = D3D12_SRV_DIMENSION(12);

#[repr(C)]
struct ByteOffsetViewDesc {
    format: DXGI_FORMAT,
    dimension: D3D12_SRV_DIMENSION,
    mapping: u32,
    offset: u64,
    size: u64,
    stride: u32,
    flags: D3D12_BUFFER_SRV_FLAGS,
}
const _: () = assert!(size_of::<ByteOffsetViewDesc>() == size_of::<D3D12_SHADER_RESOURCE_VIEW_DESC>());

type TryCreateViewFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *const ByteOffsetViewDesc, D3D12_CPU_DESCRIPTOR_HANDLE) -> HRESULT;

struct ByteOffsetViews {
    device: IUnknown,
    create: TryCreateViewFn,
}
unsafe impl Send for ByteOffsetViews {}
unsafe impl Sync for ByteOffsetViews {}

fn query_byte_offset_views(device: &ID3D12Device) -> Option<&'static ByteOffsetViews> {
    static BYTE_OFFSET_SUPPORT: OnceLock<Option<ByteOffsetViews>> = OnceLock::new();
    BYTE_OFFSET_SUPPORT
        .get_or_init(|| {
            let mut options = [0i32; 4];
            let asked =
                unsafe { device.CheckFeatureSupport(FEATURE_OPTIONS22, options.as_mut_ptr().cast(), size_of_val(&options) as u32) };
            let supported = asked.is_ok() && options[1] != 0;
            let mut raw: *mut c_void = std::ptr::null_mut();
            let device15 = unsafe { device.query(&IID_DEVICE15, &mut raw) }
                .ok()
                .ok()
                .filter(|()| !raw.is_null())
                .map(|()| unsafe { IUnknown::from_raw(raw) });
            tracing::info!(
                device15 = device15.is_some(),
                asked = ?asked.as_ref().err(),
                supported,
                "buffer views by byte offset (ID3D12Device15, D3D12_OPTIONS22): without them a view ending past a \
                 buffer's first 4 GiB is refused by Microsoft's runtime, which removes the device"
            );
            let device = device15.filter(|_| supported)?;
            let index = size_of::<ID3D12Device14_Vtbl>() / size_of::<usize>() + 2;
            let create = unsafe { *(*device.as_raw().cast::<*const TryCreateViewFn>()).add(index) };
            Some(ByteOffsetViews { device, create })
        })
        .as_ref()
}

pub(crate) fn available(device: &ID3D12Device) -> bool {
    query_byte_offset_views(device).is_some()
}

pub(crate) fn srv(
    device: &ID3D12Device,
    buffer: &ID3D12Resource,
    desc: &D3D12_SHADER_RESOURCE_VIEW_DESC,
    element: u64,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    let Some(by_offset) = query_byte_offset_views(device).filter(|_| element > 0) else {
        unsafe { device.CreateShaderResourceView(buffer, Some(desc), at) };
        crate::diag::view_targets::record_descriptor_write(at, Some(buffer), "as a buffer view");
        return;
    };
    let view = unsafe { desc.Anonymous.Buffer };
    let by_bytes = ByteOffsetViewDesc {
        format: desc.Format,
        dimension: SRV_DIMENSION_BYTE_OFFSET,
        mapping: desc.Shader4ComponentMapping,
        offset: view.FirstElement * element,
        size: u64::from(view.NumElements) * element,
        stride: view.StructureByteStride,
        flags: view.Flags,
    };
    let made = unsafe { (by_offset.create)(by_offset.device.as_raw(), buffer.as_raw(), &by_bytes, at) };
    if made.is_ok() {
        crate::diag::view_targets::record_descriptor_write(at, Some(buffer), "as a buffer view");
    }
    if made.is_err() {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                error = %windows::core::Error::from(made),
                format = desc.Format.0,
                offset = format_args!("{:#x}", by_bytes.offset),
                size = format_args!("{:#x}", by_bytes.size),
                stride = by_bytes.stride,
                flags = by_bytes.flags.0,
                "buffer view by byte offset: refused, its slot is left as it was"
            );
        });
    }
}
