// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{GUID, Interface};

use super::plan::Region;

const IID_LIST12: GUID = GUID::from_u128(0x9524ea5e_c1b0_4fe5_a203_a75abc5d8e3a);
const COPY_SLOT: usize = size_of::<ID3D12GraphicsCommandList10_Vtbl>() / size_of::<usize>() + 2;

type CopyRegions = unsafe extern "system" fn(
    *mut c_void,
    u32,
    *const *mut c_void,
    *const u64,
    *const *mut c_void,
    *const u64,
    *const u64,
);

pub(super) struct Native {
    list: ID3D12GraphicsCommandList7,
    copy: CopyRegions,
}

#[derive(Default)]
pub(super) struct Arguments {
    destinations: Vec<*mut c_void>,
    at: Vec<u64>,
    sources: Vec<*mut c_void>,
    offsets: Vec<u64>,
    sizes: Vec<u64>,
}

impl Native {
    pub(super) fn query(list: &ID3D12GraphicsCommandList) -> Option<Self> {
        let mut raw = std::ptr::null_mut();
        unsafe { list.query(&IID_LIST12, &mut raw) }.ok().ok()?;
        if raw.is_null() {
            return None;
        }
        unsafe {
            let copy = *(*raw.cast::<*const CopyRegions>()).add(COPY_SLOT);
            Some(Self {
                list: ID3D12GraphicsCommandList7::from_raw(raw),
                copy,
            })
        }
    }

    /// # Safety
    /// The list is open. The nonempty batch names live buffers with valid ranges,
    /// independent of one another. A conflict with earlier work requires `barrier`.
    pub(super) unsafe fn record(
        &self,
        args: &mut Arguments,
        buffers: &[ID3D12Resource],
        regions: &[Region],
        barrier: bool,
    ) {
        if barrier {
            let access = D3D12_BARRIER_ACCESS_COPY_DEST | D3D12_BARRIER_ACCESS_COPY_SOURCE;
            let order = D3D12_GLOBAL_BARRIER {
                SyncBefore: D3D12_BARRIER_SYNC_COPY,
                SyncAfter: D3D12_BARRIER_SYNC_COPY,
                AccessBefore: access,
                AccessAfter: access,
            };
            unsafe {
                self.list.Barrier(&[D3D12_BARRIER_GROUP {
                    Type: D3D12_BARRIER_TYPE_GLOBAL,
                    NumBarriers: 1,
                    Anonymous: D3D12_BARRIER_GROUP_0 {
                        pGlobalBarriers: &order,
                    },
                }]);
            }
        }
        args.destinations.clear();
        args.at.clear();
        args.sources.clear();
        args.offsets.clear();
        args.sizes.clear();
        for r in regions {
            args.destinations.push(buffers[r.to as usize].as_raw());
            args.at.push(r.at);
            args.sources.push(buffers[r.from as usize].as_raw());
            args.offsets.push(r.offset);
            args.sizes.push(r.len);
        }
        unsafe {
            (self.copy)(
                self.list.as_raw(),
                regions.len() as u32,
                args.destinations.as_ptr(),
                args.at.as_ptr(),
                args.sources.as_ptr(),
                args.offsets.as_ptr(),
                args.sizes.as_ptr(),
            );
        }
    }
}

#[test]
fn list12_iid_and_first_slot_match_the_sdk() {
    assert_eq!(
        IID_LIST12,
        GUID::from_values(
            0x9524ea5e,
            0xc1b0,
            0x4fe5,
            [0xa2, 0x03, 0xa7, 0x5a, 0xbc, 0x5d, 0x8e, 0x3a]
        )
    );
    assert_eq!(COPY_SLOT, 88);
}
