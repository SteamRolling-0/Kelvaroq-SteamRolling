// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(feature = "diagnostics")]
use std::sync::atomic::Ordering;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, ID3D12Resource,
};

use crate::device::object::This;
use crate::diag::refresh_asks::{Ask, Who};
use crate::host::HostList;
use crate::host::compute_queue::RootView as View;
use crate::submission::descriptor::DynamicRun;

#[cfg(feature = "diagnostics")]
use super::UPLOAD_VIEWS;
use super::memo::{Asker, Memo};
use super::{Root, State, UploadBlock};

pub(super) fn srv_key(heap: usize, address: u64, biased: bool) -> (usize, u64, u64) {
    (heap, address, 1 + u64::from(biased))
}

impl State {
    pub(crate) fn upload_block(&mut self, at: u64, len: u64) {
        if len > 0 {
            self.upload_blocks.push(UploadBlock { start: at, len, copy: None });
        }
    }

    fn upload_blocks_contain(&self, address: u64) -> bool {
        self.upload_blocks.iter().any(|b| b.start <= address && address - b.start < b.len)
    }

    pub(super) fn upload_view(&mut self, list: &HostList, address: u64) -> Option<(ID3D12Resource, u64, u64, u64)> {
        let block = self.upload_blocks.iter_mut().find(|b| b.start <= address && address - b.start < b.len)?;
        if block.copy.is_none() {
            let (buffer, offset, gpu, to) = list.scratch_view(block.len)?;
            list.defer_fill(to, block.start as *const u8, block.len as usize, crate::host::StepFrom::FillUpload);
            block.copy = Some((buffer.to_owned(), offset, gpu));
        }
        let (buffer, offset, gpu) = block.copy.as_ref()?;
        let into = address - block.start;
        #[cfg(feature = "diagnostics")]
        {
            UPLOAD_VIEWS[0].fetch_add(1, Ordering::Relaxed);
            UPLOAD_VIEWS[1].fetch_add(block.len - into, Ordering::Relaxed);
        }
        Some((buffer.clone(), offset + into, gpu + into, block.len - into))
    }

    pub(super) fn root_uav(&mut self, list: &HostList, address: Option<u64>, param: u32, compute: bool, writes: bool) -> bool {
        const UAV_ALLOWED: i32 = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0;
        let find = |a: u64| {
            let s = crate::memory::shadow::find(a, 1)?;
            let flags = s.host_shape().1;
            if flags.0 & UAV_ALLOWED == 0 {
                once!("root UAV: of a buffer whose host copy shaders cannot write");
                return None;
            }
            Some(s)
        };
        let ready = |a: u64, s: &std::sync::Arc<crate::memory::shadow::Shadow>| {
            let len = s.left(a);
            #[cfg(feature = "diagnostics")]
            crate::device::root_size::used(true, a, 0, len, s.left(a));
            s.refresh(list, a, len, Ask::sizeless(Who::RootUav));
            crate::memory::census_paths::bound(s, a, len);
            if writes {
                s.gpu_writes(list, a, len);
            }
        };
        let heap = match self.heaps[0] {
            0 => None,
            h => Some(crate::submission::descriptor::heap(h as This)),
        };
        let Some((heap, host)) = heap.and_then(|h| Some((h, h.host()?))) else {
            once!("draw: dropped, a root UAV without a bound view heap");
            return false;
        };
        let key = (std::ptr::from_ref(heap) as usize, address.unwrap_or(0), 0);
        let (index, shadow) = match self.root_uav_slots.get(&key) {
            Some((index, shadow)) => (*index, address.zip(shadow.clone())),
            None => {
                let shadow = address.and_then(|a| find(a).map(|s| (a, s)));
                let Some(index) = host.dynamic(1) else {
                    return false;
                };
                #[cfg(feature = "diagnostics")]
                crate::submission::descriptor::host::drawstat::add(crate::submission::descriptor::host::drawstat::SLOTS_ROOT_UAVS, 1);
                self.dynamic.push(DynamicRun::new(key.0, host, index, 1));
                if let Some((a, s)) = &shadow {
                    let offset = s.offset(*a);
                    let bias = offset & 15;
                    let len = s.left(*a);
                    host.raw_uav_at(index, &s.buffer, offset - bias, len + bias);
                }
                if shadow.is_none() {
                    host.null_raw_uav_at(index);
                    #[cfg(feature = "diagnostics")]
                    if let Some(a) = address {
                        use crate::submission::descriptor::host::buffer_null as w;
                        crate::diag::null_views::path(crate::diag::null_views::BUILT_AS_ROOT);
                        crate::diag::null_views::count_null_buffer(if crate::memory::shadow::find(a, 1).is_some() { w::NOT_WRITABLE } else { w::NO_COPY });
                    }
                }
                self.root_uav_slots
                    .insert(key, (index, shadow.as_ref().map(|(_, s)| s.clone())));
                (index, shadow)
            }
        };
        if let Some((a, s)) = &shadow {
            ready(*a, s);
        }
        let handle = host.gpu_handle(index);
        unsafe { self.sent.set(list, compute, param, Arg::Table, handle.ptr) };
        true
    }

    pub(super) fn root_srv_table(
        &mut self,
        list: &HostList,
        address: Option<u64>,
        size: u64,
        param: u32,
        compute: bool,
        biased: bool,
    ) -> bool {
        let heap = match self.heaps[0] {
            0 => None,
            h => Some(crate::submission::descriptor::heap(h as This)),
        };
        let Some((heap, host)) = heap.and_then(|h| Some((h, h.host()?))) else {
            once!("draw: dropped, a root SRV without a bound view heap");
            return false;
        };
        let key = srv_key(
            std::ptr::from_ref(heap) as usize,
            address.unwrap_or(0),
            biased,
        );
        let (index, shadow) = match self.root_uav_slots.get(&key) {
            Some((index, shadow)) => (*index, address.zip(shadow.clone())),
            None => {
                let Some(index) = host.dynamic(1) else {
                    return false;
                };
                self.dynamic.push(DynamicRun::new(key.0, host, index, 1));
                let bytes = address.and_then(|a| self.root_srv_bytes(list, a, biased));
                let shadow = match bytes {
                    Some((buffer, first, len, shadow)) => {
                        host.raw_at(index, &buffer, first, len);
                        shadow
                    }
                    None => {
                        host.null_raw_at(index);
                        None
                    }
                };
                self.root_uav_slots.insert(key, (index, shadow.clone()));
                (index, address.zip(shadow))
            }
        };
        if let Some((a, s)) = &shadow {
            refresh_srv_mirror(list, s, *a, size, s.left(*a));
            if !compute && let Some(trace) = &list.mesh_trace {
                trace.bound(list, host, (key.0, index), s, || {
                    let (first, len) = raw_window(s.offset(*a), s.left(*a), biased)?;
                    Some((s.gpu(*a).checked_sub(s.offset(*a) - first)?, len))
                });
            }
        }
        let handle = host.gpu_handle(index);
        unsafe { self.sent.set(list, compute, param, Arg::Table, handle.ptr) };
        true
    }

    fn root_srv_bytes(
        &mut self,
        list: &HostList,
        address: u64,
        biased: bool,
    ) -> Option<(ID3D12Resource, u64, u64, Option<std::sync::Arc<crate::memory::shadow::Shadow>>)> {
        #[cfg(feature = "diagnostics")]
        let null = |why: u8| {
            crate::diag::null_views::path(crate::diag::null_views::BUILT_AS_ROOT);
            crate::diag::null_views::count_null_buffer(why);
        };
        #[cfg(feature = "diagnostics")]
        use crate::submission::descriptor::host::buffer_null;
        if crate::memory::shadow::in_null_page(address) {
            return None;
        }
        let (buffer, offset, len, shadow) = if self.upload_blocks_contain(address) {
            let Some((buffer, offset, _, len)) = self.upload_view(list, address) else {
                #[cfg(feature = "diagnostics")]
                null(buffer_null::NO_COPY);
                return None;
            };
            (buffer, offset, len, None)
        } else {
            let Some(s) = self.memo.find(address, 1, Asker::RootSrv) else {
                #[cfg(feature = "diagnostics")]
                null(buffer_null::NO_COPY);
                return None;
            };
            (s.buffer.clone(), s.offset(address), s.left(address), Some(s.into_arc()))
        };
        let Some((first, len)) = raw_window(offset, len, biased) else {
            once!(address = format_args!("{address:#x}"), "root SRV: not on 16 bytes, it reads zeros");
            #[cfg(feature = "diagnostics")]
            null(buffer_null::ROOT_OFF_16);
            return None;
        };
        Some((buffer, first, len, shadow))
    }

    pub(super) fn root_srv(&mut self, list: &HostList, address: u64, size: u64, biased: bool) -> Option<u64> {
        #[cfg(feature = "diagnostics")]
        let null = |why: u8| {
            crate::diag::null_views::path(crate::diag::null_views::BUILT_AS_ROOT);
            crate::diag::null_views::count_null_buffer(why);
        };
        #[cfg(feature = "diagnostics")]
        use crate::submission::descriptor::host::buffer_null;
        if crate::memory::shadow::in_null_page(address) {
            return None;
        }
        let (gpu, offset) = if self.upload_blocks_contain(address) {
            let Some((_, offset, gpu, _)) = self.upload_view(list, address) else {
                #[cfg(feature = "diagnostics")]
                null(buffer_null::NO_COPY);
                return None;
            };
            (gpu, offset)
        } else {
            let Some(s) = self.memo.find(address, 1, Asker::RootSrv) else {
                #[cfg(feature = "diagnostics")]
                null(buffer_null::NO_COPY);
                return None;
            };
            refresh_srv_mirror(list, &s, address, size, s.left(address));
            (s.gpu(address), s.offset(address))
        };
        match (biased, offset & 15) {
            (true, bias) => Some(gpu - bias),
            (false, 0) => Some(gpu),
            (false, _) => {
                once!(address = format_args!("{address:#x}"), "root SRV: not on 16 bytes, it reads zeros");
                #[cfg(feature = "diagnostics")]
                null(buffer_null::ROOT_OFF_16);
                None
            }
        }
    }
}

pub(super) fn raw_window(offset: u64, len: u64, biased: bool) -> Option<(u64, u64)> {
    let bias = offset & 15;
    match (biased, bias) {
        (true, _) => Some((offset - bias, len + bias)),
        (false, 0) => Some((offset, len)),
        (false, _) => None,
    }
}

pub(super) fn root_view(list: &HostList, memo: &mut Memo, address: u64, size: u64) -> Option<u64> {
    if crate::memory::shadow::in_null_page(address) {
        return crate::memory::shadow::zeros();
    }
    let shadow = memo.find(address, 1, Asker::RootCbv)?;
    let len = shadow.left(address).min(1 << 16);
    let gpu = shadow.gpu(address);
    let ask = if size != 0 { Ask::sized(Who::RootCbv, size) } else { Ask::sizeless(Who::RootCbv) };
    if gpu % 256 == 0 {
        crate::memory::census_paths::root(&shadow, address, size, len);
        shadow.refresh(list, address, len, ask);
        return Some(gpu);
    }
    if shadow.owned() {
        shadow.refresh(list, address, len, ask);
        if let Some(gpu) = list.card_constants(&shadow, address, len) {
            crate::host::CARD_CONSTANTS.add(6, 1);
            return Some(gpu);
        }
        crate::memory::regions::refused(crate::memory::regions::Refused::Constants, address as usize, len as usize);
    }
    let (gpu, to) = list.scratch(len)?;
    list.defer_fill(to, address as *const u8, len as usize, crate::host::StepFrom::FillRoot);
    Some(gpu)
}

pub(super) fn view_bias(
    roots: &[Root],
    blocks: &[UploadBlock],
    slot: u8,
    offset_of: impl FnOnce(u64) -> Option<u64>,
) -> u32 {
    let Some(&Root::View(address, _)) = roots.get(usize::from(slot)) else {
        return 0;
    };
    if blocks.iter().any(|b| b.start <= address && address - b.start < b.len) {
        return (address & 15) as u32;
    }
    offset_of(address).map_or(0, |offset| (offset & 15) as u32)
}

fn refresh_srv_mirror(list: &HostList, shadow: &std::sync::Arc<crate::memory::shadow::Shadow>, address: u64, size: u64, len: u64) {
    crate::memory::census_paths::root(shadow, address, size, len);
    let left = shadow.left(address);
    if size != 0 {
        let len = size.min(left);
        #[cfg(feature = "diagnostics")]
        {
            crate::device::root_size::used(false, address, size, len, left);
            crate::memory::finals::view_bound(address as usize, len as usize);
        }
        shadow.refresh_exact(list, address, len, Ask::sized(Who::RootSrvSized, size));
        return;
    }
    #[cfg(feature = "diagnostics")]
    crate::device::root_size::used(false, address, size, len, left);
    shadow.refresh(list, address, len, Ask::sizeless(Who::RootSrv));
}

pub(super) fn root_srv_at(sent: &mut Sent, list: &HostList, gpu: Option<u64>, param: u32, compute: bool) -> bool {
    let Some(gpu) = gpu.or_else(crate::memory::shadow::zeros) else {
        return false;
    };
    unsafe { sent.set(list, compute, param, Arg::Srv, gpu) };
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Arg {
    Srv = 1,
    Cbv,
    Uav,
    Table,
    Constants,
}

#[derive(Default)]
struct Had {
    kind: u8,
    value: u64,
    words: Vec<u32>,
}

#[derive(Default)]
pub(super) struct Sent {
    had: [Vec<Had>; 2],
}

impl Sent {
    pub(super) fn begin(&mut self, compute: bool) {
        self.had[usize::from(compute)].iter_mut().for_each(|h| h.kind = 0);
    }

    pub(super) fn forget(&mut self, compute: bool, param: u32) {
        if let Some(h) = self.had[usize::from(compute)].get_mut(param as usize) {
            h.kind = 0;
        }
    }

    fn at(&mut self, compute: bool, param: u32) -> &mut Had {
        let had = &mut self.had[usize::from(compute)];
        if had.len() <= param as usize {
            had.resize_with(param as usize + 1, Had::default);
        }
        &mut had[param as usize]
    }

    /// # Safety
    /// The list is open with the root signature of `param` set. An address must point into
    /// memory that lives until the list retires; a handle must lie in the bound heap.
    pub(super) unsafe fn set(&mut self, list: &HostList, compute: bool, param: u32, kind: Arg, value: u64) {
        use crate::submission::tablefill::{N, add};
        let table = kind == Arg::Table;
        let had = self.at(compute, param);
        if (had.kind, had.value) == (kind as u8, value) {
            add(if table { N::RootTablesSame } else { N::RootViewsSame }, 1);
            return;
        }
        (had.kind, had.value) = (kind as u8, value);
        add(if table { N::RootTables } else { N::RootViews }, 1);
        let l = &list.list;
        match (kind, compute) {
            (Arg::Srv, false) => l.set_graphics_view(View::Srv, param, value),
            (Arg::Srv, true) => l.set_compute_srv(param, value),
            (Arg::Cbv, false) => l.set_graphics_view(View::Cbv, param, value),
            (Arg::Cbv, true) => l.set_compute_cbv(param, value),
            (Arg::Uav, false) => l.set_graphics_view(View::Uav, param, value),
            (Arg::Uav, true) => l.set_compute_uav(param, value),
            (Arg::Table, false) => l.set_graphics_view(View::Table, param, value),
            (Arg::Table, true) => l.set_compute_table(param, value),
            (Arg::Constants, _) => unreachable!("constants are set whole (Sent::constants)"),
        }
    }

    /// # Safety
    /// The list is open with the root signature of `param` set, and `values` has the
    /// parameter's dword count.
    pub(super) unsafe fn constants(&mut self, list: &HostList, compute: bool, param: u32, values: &[u32]) {
        let l = &list.list;
        self.constants_into(compute, param, values, constants_span(), |words, at| {
            if compute {
                l.set_compute_constants(param, words, at);
            } else {
                l.set_graphics_constants(param, words, at);
            }
        });
    }

    pub(super) fn constants_into(&mut self, compute: bool, param: u32, values: &[u32], span: bool, send: impl FnOnce(&[u32], u32)) {
        use crate::submission::tablefill::{N, add};
        let had = self.at(compute, param);
        let known = had.kind == Arg::Constants as u8 && had.words.len() == values.len();
        if known && had.words == values {
            add(N::RootConstantsSame, 1);
            return;
        }
        let (first, end) = if span && known { changed_span(&had.words, values) } else { (0, values.len()) };
        had.kind = Arg::Constants as u8;
        had.words.clear();
        had.words.extend_from_slice(values);
        add(N::RootConstants, 1);
        send(&values[first..end], first as u32);
    }
}

fn changed_span(before: &[u32], now: &[u32]) -> (usize, usize) {
    let first = before.iter().zip(now).position(|(b, n)| b != n).unwrap_or(0);
    let end = before.iter().zip(now).rposition(|(b, n)| b != n).map_or(now.len(), |last| last + 1);
    (first, end)
}

fn constants_span() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_ROOT_CONSTANTS_SPAN").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::submission",
            on,
            "draws: root constants the list already holds are set again {} (KELVAROQ_ROOT_CONSTANTS_SPAN{})",
            if on { "only from the first word that changed to the last" } else { "whole" },
            if on { "=0: whole, as before" } else { "=0" }
        );
        on
    })
}
