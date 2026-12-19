// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::{VIEW_TAG, View, view_at};
use crate::host::host;

pub(crate) fn raw_srv_elements(len: u64) -> u32 {
    (len / 4).clamp(1, u64::from(u32::MAX)) as u32
}

pub(crate) struct HostHeap {
    pub(crate) heap: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    count: u32,
    dynamic: u32,
    dynamic_base: u32,
    sampler: bool,
    heap_view: ([std::sync::atomic::AtomicU64; 2], Mutex<bool>),
    heap_view_gpu: std::sync::atomic::AtomicU64,
    constant_places: Box<[[std::sync::atomic::AtomicU64; 3]]>,
    made: made_keys::MadeKeys,
    kept: Vec<Mutex<Option<ID3D12Resource>>>,
    ring: super::dynamic_slots::SlotRing,
    strides: Option<(ID3D12Resource, u64, usize)>,
    shifts: Option<std::sync::Arc<Mapped<Shifts>>>,
    addresses: Option<std::sync::Arc<Mapped<Addresses>>>,
    buffers: slot_sets::BufferSets,
    parked: super::slot_waits::Parked,
    stale: super::slot_waits::Pending,
    #[cfg(feature = "diagnostics")]
    null_why: Vec<std::sync::atomic::AtomicU8>,
}

const STALE_KEY: u64 = u32::MAX as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    Write,
    Draw,
    Drain,
}

pub(crate) fn is_texture_view(view: &View) -> bool {
    match view {
        View::Placed(false, resource, _) => resource[0] != 1,
        View::Shader(r, _) => crate::textures::resource::buffer_bytes(*r as crate::device::object::This).is_none(),
        _ => false,
    }
}

pub(crate) static REFUSED_VIEWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn device_removed() -> Option<String> {
    let host = host()?;
    let reason = unsafe { host.device.GetDeviceRemovedReason() };
    reason.err().map(|e| e.to_string())
}

pub(crate) static PLACED_TEXTURE_SLOTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(crate) static OBJECT_TEXTURE_SLOTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) static FREED_SLOTS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

fn view_stride(view: &View) -> Option<u32> {
    const BUFFER: u32 = 1;
    let (words, unordered): (&[u32; 10], bool) = match view {
        View::Shader(_, Some(d)) if d[1] == BUFFER => (d, false),
        View::Unordered(_, _, Some(d)) if d[1] == BUFFER => (d, true),
        View::Placed(unordered, resource, d) if resource[0] == BUFFER => {
            (d[..10].try_into().ok()?, *unordered)
        }
        _ => return None,
    };
    let (stride, raw, format) = unsafe {
        if unordered {
            let d = decode_uav(words);
            let b = d.Anonymous.Buffer;
            (b.StructureByteStride, b.Flags.0 & D3D12_BUFFER_UAV_FLAG_RAW.0 != 0, d.Format)
        } else {
            let d = decode_srv(words);
            let b = d.Anonymous.Buffer;
            (b.StructureByteStride, b.Flags.0 & D3D12_BUFFER_SRV_FLAG_RAW.0 != 0, d.Format)
        }
    };
    Some(if stride > 0 {
        stride
    } else if raw {
        1
    } else {
        crate::textures::resource::element(format.0 as u32).map_or(0, |(bytes, _)| bytes as u32)
    })
}

static HEAP_SPANS: Mutex<Vec<(u64, u64, u64, bool)>> = Mutex::new(Vec::new());

pub(crate) fn near_heaps(va: u64) -> String {
    let ranges = HEAP_SPANS.lock().unwrap_or_else(|e| e.into_inner());
    let mut text = String::new();
    for &(start, bytes, step, sampler) in ranges.iter() {
        let kind = if sampler { "sampler" } else { "view" };
        let place = if va < start {
            format!("{:#x} below", start - va)
        } else if va < start + bytes {
            format!("inside, slot {}", (va - start) / step)
        } else {
            format!("{:#x} past its end (slot {})", va - start - bytes, (va - start) / step)
        };
        text.push_str(&format!("; {kind} heap {start:#x}+{bytes:#x}: {place}"));
    }
    text
}

const VIEW_HEAP_CAP: u32 = 1_000_000;

pub(crate) fn probe_view_limit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if host().is_none() {
            return;
        }
        let views = view_heap_size();
        tracing::info!(
            views,
            "host view heaps: hold {views} views, view indices are clamped to the null slot at the end from the first \
             shader on"
        );
        crate::pipeline::translator::set_view_heap_limit(views - 1);
        let end = title_end(views);
        tracing::debug!(
            title_slots = end,
            "descriptor tables as lists of view slots: the title's slots end at {end}, a null slot; {SINGLES} single \
             slots and {STAGED} staged views follow"
        );
        crate::pipeline::translator::set_view_title_limit(end);
    });
}

pub(crate) const fn view_heap_size() -> u32 {
    VIEW_HEAP_CAP
}

const SINGLES: u32 = 1 << 17;

const STAGED: u32 = 1 << 18;

pub(crate) fn title_end(size: u32) -> u32 {
    size.saturating_sub(2 + SINGLES + STAGED)
}

#[cfg(feature = "diagnostics")]
pub(crate) static DEVICE_WRITES: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

const SAMPLERS: u32 = 2048;

impl HostHeap {
    pub(crate) fn new(sampler: bool, count: u32) -> Option<Self> {
        let host = host()?;
        let kind = if sampler {
            D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER
        } else {
            D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV
        };
        let make = |count: u32| -> windows::core::Result<ID3D12DescriptorHeap> {
            if !sampler {
                host.log_video_memory(&format!("right before a view heap of {count} is made"));
            }
            let heap = unsafe {
                host.device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: kind,
                        NumDescriptors: count,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        NodeMask: 0,
                    })
            };
            if !sampler {
                host.log_video_memory("right after that view heap is made");
            }
            heap
        };
        let extra = if sampler { 0 } else { 1 + SINGLES + STAGED };
        if !sampler {
            probe_view_limit();
        }
        let null = if sampler {
            0
        } else {
            crate::pipeline::translator::chosen().view_heap_limit()
        };
        let (heap, count, size) = if sampler {
            let size = count.max(SAMPLERS);
            match make(size) {
                Ok(heap) => {
                    unsafe {
                        let start = heap.GetCPUDescriptorHandleForHeapStart().ptr;
                        let step = host.device.GetDescriptorHandleIncrementSize(kind) as usize;
                        let plain = D3D12_SAMPLER_DESC {
                            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
                            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                            MaxLOD: f32::MAX,
                            MaxAnisotropy: 1,
                            ..Default::default()
                        };
                        for i in count..size {
                            host.device.CreateSampler(
                                &plain,
                                D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start + i as usize * step },
                            );
                        }
                    }
                    (heap, count, size)
                }
                Err(e) => {
                    tracing::warn!(error = %e, count, sampler, "host descriptor heap: not made");
                    return None;
                }
            }
        } else if null == 0 {
            match make(count + extra) {
                Ok(heap) => (heap, count, count + extra),
                Err(e) => {
                    tracing::warn!(error = %e, count, sampler, "host descriptor heap: not made");
                    return None;
                }
            }
        } else {
            let size = null + 1;
            let end = title_end(size);
            if count > end {
                tracing::warn!(count, end, "host view heap: title slots past {end} read a null slot");
            }
            let fitted = count.min(end);
            match make(size) {
                Ok(heap) => (heap, fitted, size),
                Err(e) => {
                    tracing::warn!(error = %e, count, size, "host view heap: not made");
                    return None;
                }
            }
        };
        let (cpu, step) = unsafe {
            (
                heap.GetCPUDescriptorHandleForHeapStart().ptr,
                host.device.GetDescriptorHandleIncrementSize(kind),
            )
        };
        tracing::debug!(count, sampler, "host descriptor heap: made");
        let gpu = unsafe { heap.GetGPUDescriptorHandleForHeapStart().ptr };
        HEAP_SPANS.lock().unwrap_or_else(|e| e.into_inner()).push((
            gpu,
            u64::from(size) * u64::from(step),
            u64::from(step),
            sampler,
        ));
        let table = |what: &'static str, per_slot: u64| {
            (!sampler)
                .then(|| {
                    let bytes = u64::from(kelvaroq_shader::emit::SLOT_STRIDES_COUNT) * per_slot;
                    let (buffer, data) = host.upload_buffer(crate::memory::host_pools::Pool::Bind, bytes)?;
                    let gpu = unsafe {
                        std::ptr::write_bytes(data, 0, bytes as usize);
                        buffer.GetGPUVirtualAddress()
                    };
                    crate::host::name(&buffer, || what.to_owned());
                    Some((buffer, gpu, data as usize))
                })
                .flatten()
        };
        let strides = table("element strides by view heap slot", 4);
        let marked = crate::pipeline::intel::table_atomics();
        let per_slot = if marked { 8 } else { 4 };
        let shifts =
            table("raw view shifts by view heap slot", per_slot).map(|(buffer, gpu, data)| {
                let card = data as *mut u32;
                let words = if marked {
                    Shifts::marked(card)
                } else {
                    Shifts::new(card)
                };
                std::sync::Arc::new(Mapped::new(buffer, gpu, words))
            });
        let addresses = table("view addresses by view heap slot", 8).map(|(buffer, gpu, data)| {
            std::sync::Arc::new(Mapped::new(buffer, gpu, Addresses::new(data as *mut u64)))
        });
        let (dynamic, dynamic_base) = if sampler {
            (0, count)
        } else {
            let end = if null == 0 { count } else { title_end(size) };
            (SINGLES, end + 1)
        };
        let slots_end = if sampler { count } else { dynamic_base + SINGLES + STAGED };
        let fixed = if crate::pipeline::translator::chosen().loop_report() { 2 } else { 1 };
        let h = HostHeap {
            heap,
            cpu,
            gpu,
            step,
            count,
            dynamic,
            dynamic_base,
            sampler,
            heap_view: Default::default(),
            heap_view_gpu: Default::default(),
            constant_places: (0..dynamic).map(|_| Default::default()).collect(),
            made: made_keys::MadeKeys::new(count as usize, STALE_KEY),
            kept: (0..slots_end).map(|_| Mutex::new(None)).collect(),
            ring: super::dynamic_slots::SlotRing::new(dynamic, fixed),
            strides,
            shifts,
            addresses,
            buffers: slot_sets::BufferSets::new(if sampler { 0 } else { count }),
            parked: super::slot_waits::Parked::new(count),
            stale: Default::default(),
            #[cfg(feature = "diagnostics")]
            null_why: (0..if sampler { 0 } else { slots_end })
                .map(|_| std::sync::atomic::AtomicU8::new(0))
                .collect(),
        };
        let started = std::time::Instant::now();
        if let Err(e) = h.fill_null(kind, size) {
            tracing::warn!(error = %e, "host descriptor heap: its slots not made null");
        }
        tracing::debug!(ms = started.elapsed().as_millis(), "host descriptor heap: its slots made null");
        if !sampler {
            let (shifts, addresses) = (h.shifts.clone(), h.addresses.clone());
            super::stage::use_region(&h.heap, h.cpu, h.step, dynamic_base + SINGLES, STAGED, shifts, addresses);
            #[cfg(feature = "diagnostics")]
            crate::diag::view_targets::register_view_heap(h.cpu, h.step, [dynamic_base, dynamic_base + SINGLES, slots_end]);
            crate::diag::translated_loops::bind_loop_report(&h, dynamic_base);
        }
        Some(h)
    }

    fn fill_null(&self, kind: D3D12_DESCRIPTOR_HEAP_TYPE, total: u32) -> windows::core::Result<()> {
        const BLOCK: u32 = 1 << 16;
        let Some(host) = host() else { return Ok(()) };
        unsafe {
            let block: ID3D12DescriptorHeap =
                host.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: BLOCK,
                    ..Default::default()
                })?;
            let start = block.GetCPUDescriptorHandleForHeapStart();
            let at = |i: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: start.ptr + (i * self.step) as usize,
            };
            if self.sampler {
                null_sampler(start);
            } else {
                null_view(start);
            }
            let mut filled = 1;
            while filled < BLOCK {
                let n = filled.min(BLOCK - filled);
                host.device.CopyDescriptorsSimple(n, at(filled), start, kind);
                filled += n;
            }
            let mut done = 0;
            while done < total {
                let n = BLOCK.min(total - done);
                host.device.CopyDescriptorsSimple(n, self.cpu(done), start, kind);
                done += n;
            }
        }
        Ok(())
    }

    fn null_sampler(&self, index: u32) {
        null_sampler(self.cpu(index));
    }
}

fn null_sampler(at: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let Some(host) = host() else { return };
    let desc = D3D12_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_MIP_POINT,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
        ..Default::default()
    };
    unsafe { host.device.CreateSampler(&desc, at) };
}

mod made_keys;

mod slot_sets;

#[cfg(feature = "diagnostics")]
pub(crate) mod drawstat {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    pub(crate) const TABLES: usize = 0;
    pub(crate) const TABLES_T: usize = 1;
    pub(crate) const LOOKED: usize = 2;
    pub(crate) const MADE: usize = 3;
    pub(crate) const MADE_BUFFERS: usize = 4;
    pub(crate) const MADE_T: usize = 5;
    pub(crate) const LOCK_WAITS: usize = 6;
    pub(crate) const LOCK_T: usize = 7;
    pub(crate) const READABLE: usize = 8;
    pub(crate) const READABLE_T: usize = 9;
    pub(crate) const BUFFER_OWNED: usize = 10;
    pub(crate) const BUFFER_REFRESH: usize = 11;
    pub(crate) const BUFFER_NONE: usize = 12;
    pub(crate) const TEXTURE: usize = 13;
    pub(crate) const TEXTURE_UNORDERED: usize = 15;
    pub(crate) const OTHER: usize = 16;
    pub(crate) const FIND_ROOT_SRV: usize = 17;
    pub(crate) const SLOTS_ROOT_UAVS: usize = 18;
    pub(crate) const LIST_BINDS: usize = 19;
    pub(crate) const LIST_T: usize = 20;
    pub(crate) const LIST_NONE: usize = 21;
    pub(crate) const LIST_DROPPED: usize = 22;
    pub(crate) const LIST_TABLES: usize = 23;
    pub(crate) const LIST_STAGED: usize = 24;
    pub(crate) const LIST_CONSTANT: usize = 25;
    pub(crate) const LIST_SINGLE: usize = 26;
    pub(crate) const LIST_NULL: usize = 27;
    pub(crate) const LIST_ELSEWHERE: usize = 28;
    pub(crate) const LIST_SINGLES: usize = 29;
    pub(crate) const FINDS: usize = 30;
    pub(crate) const FIND_KINDS: usize = 8;
    pub(crate) const RESOLVED_STAGED: usize = 38;
    pub(crate) const RESOLVED_MEMO: usize = 39;
    pub(crate) const CHECK_COMPARED: usize = 40;
    pub(crate) const CHECK_DIFFERENT: usize = 41;
    pub(crate) const CHECK_DIFFERENT_TOLD: usize = 42;
    pub(crate) const TEXTURE_RESOLVED: usize = 43;
    pub(crate) const TEXTURE_CHECK_COMPARED: usize = 44;
    pub(crate) const TEXTURE_CHECK_DIFFERENT: usize = 45;
    pub(crate) const TARGETS_NOTED: usize = 46;
    pub(crate) const TARGETS_SKIPPED: usize = 47;
    pub(crate) const TARGETS_COMPARED: usize = 48;
    pub(crate) const TARGETS_DIFFERENT: usize = 49;
    pub(crate) const REFRESHES: usize = 53;
    pub(crate) const COPIES_HELD: usize = 54;
    pub(crate) const COPIES_HELD_AGAIN: usize = 55;
    pub(crate) const REPEAT_COMPARED: usize = 56;
    pub(crate) const REPEAT_DIFFERENT: usize = 57;
    pub(crate) const SIGHTS: usize = 58;
    pub(crate) const CONSTANTS_OFF_256: usize = 64;
    pub(crate) const CONSTANTS_NOT_VIEWED: usize = 65;
    pub(crate) const CONSTANTS_FILLED: usize = 66;
    pub(crate) const CONSTANTS_MADE: usize = 67;
    pub(crate) const CONSTANTS_OTHER_RECORD: usize = 68;
    pub(crate) const CONSTANTS_OTHER_KIND: usize = 69;
    pub(crate) const CONSTANTS_NULL: usize = 70;
    pub(crate) const OWNED_FIRST: usize = 71;
    pub(crate) const OWNED_AGAIN: usize = 72;
    pub(crate) const OWNED_OBJECT: usize = 73;
    pub(crate) const UNORDERED_DECLARED: usize = 74;
    pub(crate) const RESOLVED_FED: usize = 75;
    pub(crate) const TEXTURE_KEPT: usize = 76;
    const N: usize = 77;

    static SUMS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
    static MIN_FREE_SLOTS: AtomicU64 = AtomicU64::new(u64::MAX);
    thread_local! {
        static THREAD_COUNTS: [Cell<u64>; N] = const { [const { Cell::new(0) }; N] };
    }
    static TICK_ORIGIN: std::sync::OnceLock<(std::time::Instant, u64)> = std::sync::OnceLock::new();

    pub(crate) fn ticks() -> u64 {
        #[allow(unused_unsafe)]
        unsafe {
            core::arch::x86_64::_rdtsc()
        }
    }

    pub(crate) fn add(what: usize, n: u64) {
        THREAD_COUNTS.with(|l| l[what].set(l[what].get() + n));
    }

    pub(crate) fn free_left(free: u32) {
        MIN_FREE_SLOTS.fetch_min(u64::from(free), Relaxed);
    }

    pub(crate) struct Span(usize, usize, u64);

    pub(crate) fn span(count: usize, time: usize) -> Span {
        Span(count, time, ticks())
    }

    impl Drop for Span {
        fn drop(&mut self) {
            let t = ticks().wrapping_sub(self.2);
            add(self.0, 1);
            add(self.1, t);
            if self.0 == TABLES && THREAD_COUNTS.with(|l| l[TABLES].get()) >= 256 {
                flush();
            }
        }
    }

    fn flush() {
        TICK_ORIGIN.get_or_init(|| (std::time::Instant::now(), ticks()));
        THREAD_COUNTS.with(|l| {
            for (cell, total) in l.iter().zip(&SUMS) {
                let n = cell.replace(0);
                if n != 0 {
                    total.fetch_add(n, Relaxed);
                }
            }
        });
    }

    pub(crate) fn line(frames: f64) {
        let v: Vec<f64> = SUMS.iter().map(|c| c.swap(0, Relaxed) as f64 / frames).collect();
        let per_tick = TICK_ORIGIN.get().map_or(0.0, |(at, t)| {
            let ticks = ticks().wrapping_sub(*t).max(1) as f64;
            at.elapsed().as_secs_f64() * 1e3 / ticks
        });
        let ms = |i: usize| v[i] * per_tick;
        tracing::debug!(
            "  views for draws per frame, all recording threads: {:.0} binds' tables {:.1} ms; {:.0} entries looked at in the title's slots, {:.0} of them made anew ({:.0} buffer views, {:.1} ms), {:.0} waits for the heap's lock {:.1} ms; {:.0} asks that a view's memory be readable {:.1} ms: buffer views of memory the layer owns {:.0}, with a refresh step {:.0}, with no host copy {:.0}, texture views {:.0}, unordered texture views {:.0}, others {:.0}",
            v[TABLES],
            ms(TABLES_T),
            v[LOOKED],
            v[MADE],
            v[MADE_BUFFERS],
            ms(MADE_T),
            v[LOCK_WAITS],
            ms(LOCK_T),
            v[READABLE],
            ms(READABLE_T),
            v[BUFFER_OWNED],
            v[BUFFER_REFRESH],
            v[BUFFER_NONE],
            v[TEXTURE],
            v[TEXTURE_UNORDERED],
            v[OTHER],
        );
        tracing::debug!(
            "  texture reads on the bind path per frame: {:.0} with their host side found; {:.0} asks answered by a \
             staged view's kept texture; check: {:.0} kept textures \
             compared with what a use finds now, {:.1} different; targets noted as used at {:.0} draws, not at {:.0} \
             (their list's last uses unchanged); check: {:.0} compared, {:.1} different",
            v[TEXTURE_RESOLVED],
            v[TEXTURE_KEPT],
            v[TEXTURE_CHECK_COMPARED],
            v[TEXTURE_CHECK_DIFFERENT],
            v[TARGETS_NOTED],
            v[TARGETS_SKIPPED],
            v[TARGETS_COMPARED],
            v[TARGETS_DIFFERENT],
        );
        let fewest = match MIN_FREE_SLOTS.swap(u64::MAX, Relaxed) {
            u64::MAX => "none were taken".to_owned(),
            free => format!("the fewest free were {free}"),
        };
        tracing::debug!(
            "  dynamic slots taken per frame: {:.0} by the one-view tables of root UAVs; since the last report {fewest}",
            v[SLOTS_ROOT_UAVS],
        );
        tracing::debug!(
            "  descriptor tables as lists of view slots per frame: {:.0} stage binds through lists {:.1} ms, {:.0} binds of \
             stages that name table entries and read none through lists, {:.0} binds dropped (a table nothing described, \
             no scratch memory or single slot); {:.0} view tables bound at them; entries built or walked again: {:.0} \
             staged views, {:.0} constant views, {:.0} other single slots, {:.0} null ({:.0} staged views of a view heap \
             without the staged region); {:.0} single slots taken",
            v[LIST_BINDS],
            ms(LIST_T),
            v[LIST_NONE],
            v[LIST_DROPPED],
            v[LIST_TABLES],
            v[LIST_STAGED],
            v[LIST_CONSTANT],
            v[LIST_SINGLE],
            v[LIST_NULL],
            v[LIST_ELSEWHERE],
            v[LIST_SINGLES],
        );
        crate::submission::tablefill::line(frames);
        tracing::debug!(
            "  tables' constant views per frame: {:.0} entries built or walked again; {:.0} with no address or no bytes, read as zeros; \
             {:.0} read by a raw view made at a single slot ({:.0} of them filled into scratch memory at submission, the \
             rest read in a copy on the card), the others in the heap view by offset, {:.0} of those not on 256 bytes; \
             {:.0} in the fed heap that the heap view does not show or off 16 bytes; entries named as constants with \
             another view's record {:.1}, constant views in the heap view named as another kind {:.1}",
            v[LIST_CONSTANT],
            v[CONSTANTS_NULL],
            v[CONSTANTS_MADE],
            v[CONSTANTS_FILLED],
            v[CONSTANTS_OFF_256],
            v[CONSTANTS_NOT_VIEWED],
            v[CONSTANTS_OTHER_RECORD],
            v[CONSTANTS_OTHER_KIND],
        );
        let finds = &v[FINDS..FINDS + FIND_KINDS];
        tracing::debug!(
            "  host copies by address on the bind path per frame: {:.0} answered by a staged view's resolved copy, {:.0} by \
             a draw state's memo, {:.0} by the fed heap's one copy; {:.0} asked of the copies' table (vertex buffers {:.0}, index \
             buffers {:.0}, root constant views {:.0}, root shader resource views {:.0}, root view biases {:.0}, tables' \
             constant views {:.0}, indirect \
             arguments and counts {:.0}, tables' buffer views resolved again {:.0} and buffer views staged {:.0}, one to \
             three finds each); check: {:.0} compared, {:.1} different with no change told \
             since the answer's stamp that meets it, {:.1} different after such a change",
            v[RESOLVED_STAGED],
            v[RESOLVED_MEMO],
            v[RESOLVED_FED],
            finds.iter().sum::<f64>() + v[FIND_ROOT_SRV],
            finds[0],
            finds[1],
            finds[2],
            v[FIND_ROOT_SRV],
            finds[3],
            finds[4],
            finds[5],
            finds[6],
            finds[7],
            v[CHECK_COMPARED],
            v[CHECK_DIFFERENT],
            v[CHECK_DIFFERENT_TOLD],
        );
        let sights = &v[SIGHTS..SIGHTS + 6];
        tracing::debug!(
            "  views at a bind per frame (staged entries of tables' lists): {:.0} answered by the kept views' table, {:.0} \
             by the slot their record carried, {:.0} by the fallback (the thread's views of per-frame memory made at a \
             bind, views of placed memory kept by address), {:.0} made now; {:.0} first sights in their list, {:.0} \
             repeat sights; refresh steps asked {:.0} (asked again after the list's refreshes are emptied); asks for a \
             buffer view of \
             memory the layer owns (a table's entry once per list and view) {:.0} with the list's hold of their copy \
             new, {:.0} with it held already, {:.0} of them reads of a buffer object's copy (a table's entry again \
             after a write lock on an object opens); {:.0} unordered views through a copy whose writes do not stay \
             (asked at every use); host copies held by lists (every asker) {:.0} first, \
             {:.0} again; check: {:.0} entries named with no more work compared, {:.1} \
             whose refresh, copy hold or open-lock note the list did not have",
            sights[0],
            sights[1],
            sights[2],
            sights[3],
            sights[4],
            sights[5],
            v[REFRESHES],
            v[OWNED_FIRST],
            v[OWNED_AGAIN],
            v[OWNED_OBJECT],
            v[UNORDERED_DECLARED],
            v[COPIES_HELD],
            v[COPIES_HELD_AGAIN],
            v[REPEAT_COMPARED],
            v[REPEAT_DIFFERENT],
        );
        let [highest, past] = super::DEVICE_WRITES.each_ref().map(|c| c.load(Relaxed));
        tracing::debug!(
            "  title slots device calls wrote, since the start: the highest {} (the host's title slots end at {}), {past} writes at or past that end",
            highest.saturating_sub(1),
            crate::pipeline::translator::chosen().view_title_limit(),
        );
    }
}

impl HostHeap {
    pub(crate) fn dynamic(&self, n: u32) -> Option<u32> {
        let _zone = kelvaroq_tracy::zone_fine!("tables: take dynamic slots");
        if self.sampler || n == 0 || n > self.dynamic {
            return None;
        }
        #[cfg(feature = "diagnostics")]
        let started = std::time::Instant::now();
        #[cfg(feature = "diagnostics")]
        crate::diag::copy_counts::add(crate::diag::copy_counts::C::DynamicAsked, 1);
        let Some(first) = self.ring.take(n) else {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tracing::warn!(n, "dynamic descriptor slots: no free run, what asked for it is not made"));
            #[cfg(feature = "diagnostics")]
            {
                use crate::diag::copy_counts::{C, add};
                add(C::DynamicRefused, 1);
                add(C::DynamicNs, started.elapsed().as_nanos() as u64);
            }
            return None;
        };
        #[cfg(feature = "diagnostics")]
        {
            use crate::diag::copy_counts::{C, add};
            add(C::DynamicNs, started.elapsed().as_nanos() as u64);
            drawstat::free_left(self.ring.free());
        }
        for place in self.constant_places.iter().skip(first as usize).take(n as usize) {
            place[0].store(0, std::sync::atomic::Ordering::Relaxed);
        }
        Some(self.dynamic_base + first)
    }

    pub(crate) fn heap_view(&self, address: u64, size: u32) -> Option<u32> {
        use std::sync::atomic::Ordering::{Acquire, Release};
        let (range, tried) = &self.heap_view;
        let within = |start: u64, end: u64| {
            (address >= start && address + u64::from(size) <= end && (address - start).is_multiple_of(16))
                .then(|| ((address - start) / 16) as u32)
        };
        let end = range[1].load(Acquire);
        let start = range[0].load(Acquire);
        if end != 0 {
            return within(start, end);
        }
        if start == u64::MAX {
            return None;
        }
        if self.sampler || self.dynamic == 0 {
            return None;
        }
        if self.dynamic_base != crate::pipeline::translator::chosen().heap_view_slot() {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                tracing::warn!(
                    "heap view: none in a view heap whose first dynamic slot {} is not the slot shaders read it at ({}), \
                     its tables' constants are read through views made at each bind",
                    self.dynamic_base,
                    crate::pipeline::translator::chosen().heap_view_slot()
                );
            });
            return None;
        }
        let mut tried = tried.lock().unwrap_or_else(|e| e.into_inner());
        if *tried {
            let (end, start) = (range[1].load(Acquire), range[0].load(Acquire));
            return if end != 0 { within(start, end) } else { None };
        }
        let Some((buffer, from, len)) = crate::memory::fed_heap::card_buffer() else {
            return None;
        };
        *tried = true;
        let len = len.min(kelvaroq_shader::emit::CONSTANTS_REACH);
        self.raw_at(self.dynamic_base, &buffer, 0, len);
        self.heap_view_gpu.store(unsafe { buffer.GetGPUVirtualAddress() }, Release);
        tracing::debug!(
            "heap view: a raw view of {from:#x}+{len:#x} of the title's graphics heap fed in the card's memory at \
             view heap slot {}; tables' constants there are read through it by offset",
            self.dynamic_base
        );
        range[0].store(from, Release);
        range[1].store(from + len, Release);
        within(from, from + len)
    }

    pub(crate) fn heap_view_place(&self, units: u32) -> Option<(u64, u64, u64)> {
        use std::sync::atomic::Ordering::Acquire;
        let (range, _) = &self.heap_view;
        let end = range[1].load(Acquire);
        let start = range[0].load(Acquire);
        let gpu = self.heap_view_gpu.load(Acquire);
        let at = u64::from(units) * 16;
        (end != 0 && gpu != 0 && start + at < end).then(|| (gpu + at, start + at, end - start - at))
    }

    #[cfg(test)]
    pub(crate) fn show_heap_view_for_test(&self, gpu: u64, start: u64, len: u64) {
        use std::sync::atomic::Ordering::Release;
        let (range, _) = &self.heap_view;
        self.heap_view_gpu.store(gpu, Release);
        range[0].store(start, Release);
        range[1].store(start + len, Release);
    }

    pub(crate) fn note_constants(&self, index: u32, gpu: u64, address: u64, size: u32) {
        use std::sync::atomic::Ordering::Relaxed;
        if let Some(place) = index.checked_sub(self.dynamic_base).and_then(|k| self.constant_places.get(k as usize)) {
            place[0].store(gpu, Relaxed);
            place[1].store(address, Relaxed);
            place[2].store(u64::from(size), Relaxed);
        }
    }

    pub(crate) fn constants_at(&self, index: u32) -> Option<(u64, u64, u32)> {
        use std::sync::atomic::Ordering::Relaxed;
        let place = self.constant_places.get(index.checked_sub(self.dynamic_base)? as usize)?;
        let gpu = place[0].load(Relaxed);
        (gpu != 0).then(|| (gpu, place[1].load(Relaxed), place[2].load(Relaxed) as u32))
    }

    pub(crate) fn title_null(&self) -> u32 {
        self.dynamic_base - 1
    }

    pub(crate) fn count(&self) -> u32 {
        self.count
    }

    pub(crate) fn strides_gpu(&self) -> Option<u64> {
        self.strides.as_ref().map(|s| s.1)
    }

    pub(crate) fn shifts_gpu(&self) -> Option<u64> {
        self.shifts.as_ref().map(|s| s.gpu())
    }

    pub(crate) fn shifts_buffer(&self) -> Option<&ID3D12Resource> {
        self.shifts.as_ref().map(|s| s.buffer())
    }

    pub(crate) fn set_shift(&self, index: u32, shift: u32) {
        write_shift(self.shifts.as_deref().map(Mapped::table), index, shift);
    }

    fn unmark(&self, index: u32) {
        unmark_structure(self.shifts.as_deref().map(Mapped::table), index);
    }

    pub(crate) fn addresses_gpu(&self) -> Option<u64> {
        self.addresses.as_ref().map(|a| a.gpu())
    }

    pub(crate) fn addresses_buffer(&self) -> Option<&ID3D12Resource> {
        self.addresses.as_ref().map(|a| a.buffer())
    }

    pub(crate) fn set_address(&self, index: u32, address: u64) {
        write_address(self.addresses.as_deref().map(Mapped::table), index, address);
    }

    pub(crate) fn strides_buffer(&self) -> Option<&ID3D12Resource> {
        self.strides.as_ref().map(|s| &s.0)
    }

    pub(crate) fn unmake_shown(&self, index: u32, handle: u64, texture: &ID3D12Resource) -> bool {
        use windows::core::Interface;
        let mut made = self.made.lock(index as usize);
        let shows = self.kept.get(index as usize).is_some_and(|k| {
            k.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|kept| kept.as_raw() == texture.as_raw())
        });
        if !shows {
            return false;
        }
        if !crate::textures::events::linger_over(handle) {
            #[cfg(feature = "diagnostics")]
            super::RECORDS[super::LINGER_REFUSED].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return false;
        }
        #[cfg(feature = "diagnostics")]
        {
            let [tag, i, generation] = super::read_record::<3>(handle);
            crate::textures::events::nulled_naming((tag == VIEW_TAG).then(|| view_at(i, generation)).flatten().as_ref());
        }
        self.reset_slot(&mut made, index);
        true
    }

    pub(crate) fn keeps(&self, index: u32) -> bool {
        self.kept.get(index as usize).is_some_and(|k| k.lock().unwrap_or_else(|e| e.into_inner()).is_some())
    }

    pub(crate) fn apart<R>(&self, index: u32, f: impl FnOnce() -> R) -> R {
        let _made = match self.made.try_lock(index as usize) {
            Ok(made) => made,
            Err(_) => {
                #[cfg(feature = "diagnostics")]
                super::RECORDS[super::EVENT_WRITES_WAITED].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.made.lock(index as usize)
            }
        };
        f()
    }

    fn reset_slot(&self, made: &mut made_keys::MadeGuard<'_>, index: u32) {
        let Some(key) = made.take(index as usize) else {
            return;
        };
        if key == 0 {
            return;
        }
        self.unmark(index);
        match view_at(key as u32, (key >> 32) as u32) {
            Some(view) => null_for(&view, self.cpu(index)),
            None => null_view(self.cpu(index)),
        }
        self.keep(index, None);
    }

    pub(crate) fn buffer_slots(&self) -> Vec<u32> {
        self.buffers.slots()
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn buffer_slots_from(&self, from: u32, most: usize) -> Vec<u32> {
        self.buffers.slots_from(from, most)
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn buffer_slot_count(&self) -> usize {
        self.buffers.count()
    }

    pub(crate) fn buffer_changes(&self) -> Vec<u32> {
        self.buffers.take_written()
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn buffer_changed(&self, index: u32) -> bool {
        self.buffers.is_written(index)
    }

    pub(crate) fn buffer_slot_freed(&self, index: u32) {
        use std::sync::atomic::Ordering::Relaxed;
        crate::diag::ui_image::forget(self.serial(), index);
        FREED_SLOTS[0].fetch_add(1, Relaxed);
        if self.buffers.holds(index) {
            FREED_SLOTS[1].fetch_add(1, Relaxed);
            self.parked.park(index);
            self.buffers.written(index);
        }
    }

    pub(crate) fn returned(&self, index: u32) -> bool {
        crate::diag::ui_image::forget(self.serial(), index);
        self.parked.unpark(index)
    }

    fn track_buffer_slot(&self, index: u32, view: Option<&View>) {
        if self.sampler {
            return;
        }
        match view {
            Some(View::Placed(false, resource, _)) if resource[0] != 1 => {
                PLACED_TEXTURE_SLOTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            Some(View::Shader(r, _)) if crate::textures::resource::buffer_bytes(*r as crate::device::object::This).is_none() => {
                OBJECT_TEXTURE_SLOTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            _ => {}
        }
        self.set_address(index, view.map_or(0, view_address));
        let stride = view.and_then(view_stride);
        if let Some((_, _, data)) = &self.strides
            && index < kelvaroq_shader::emit::SLOT_STRIDES_COUNT
        {
            unsafe { (*data as *mut u32).add(index as usize).write_volatile(stride.unwrap_or(0)) };
        }
        self.buffers.track(index, stride.is_some());
    }

    pub(crate) fn serial(&self) -> u64 {
        self.ring.serial()
    }

    pub(crate) fn release(&self, serial: u64, first: u32, n: u32) {
        let Some(at) = first.checked_sub(self.dynamic_base) else {
            return;
        };
        let base = self.dynamic_base as usize;
        let parked = self
            .kept
            .get(base..base + self.dynamic as usize)
            .unwrap_or_default();
        for old in self.ring.give_back(serial, at, n, parked) {
            crate::host::retire(old);
        }
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn null_why(&self, index: u32) -> u8 {
        self.null_why.get(index as usize).map_or(0, |w| w.load(std::sync::atomic::Ordering::Relaxed))
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn set_null_why(&self, index: u32, why: u8) {
        if let Some(w) = self.null_why.get(index as usize) {
            w.store(why, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub(crate) fn make_null(&self, index: u32) {
        self.unmark(index);
        if self.sampler {
            self.null_sampler(index);
        } else {
            null_view(self.cpu(index));
        }
        self.set_shift(index, 0);
        self.set_address(index, 0);
        #[cfg(feature = "diagnostics")]
        self.set_null_why(index, 0);
        if !self.held_by_lists(index) {
            self.keep(index, None);
        }
    }

    pub(crate) fn unmake_stale(&self, index: u32, handle: u64) -> bool {
        let made = self.made.lock(index as usize);
        let [tag, i, generation] = super::read_record::<3>(handle);
        let key = u64::from(generation) << 32 | u64::from(i);
        let view = (tag == VIEW_TAG).then(|| view_at(i, generation)).flatten();
        if view.is_none() || made.get(index as usize) != Some(key) {
            return false;
        }
        let started = crate::host::started();
        self.stale.decide(super::slot_waits::Clear { slot: index, key, started });
        true
    }

    pub(crate) fn unmake_due(&self) {
        for clear in self.stale.due(crate::host::finished()) {
            let index = clear.slot;
            let mut made = self.made.lock(index as usize);
            if made.get(index as usize) != Some(clear.key) || self.parked.parked(index) {
                continue;
            }
            made.set(index as usize, 0);
            self.unmark(index);
            match view_at(clear.key as u32, (clear.key >> 32) as u32) {
                Some(view) => null_for(&view, self.cpu(index)),
                None => null_view(self.cpu(index)),
            }
            self.set_shift(index, 0);
            self.set_address(index, 0);
            #[cfg(feature = "diagnostics")]
            self.set_null_why(index, 0);
            self.keep(index, None);
        }
    }

    fn held_by_lists(&self, index: u32) -> bool {
        index >= self.count
    }

    pub(crate) fn make_held(&self, index: u32, view: &View) -> Option<ID3D12Resource> {
        #[cfg(feature = "diagnostics")]
        {
            crate::diag::null_views::clear();
            crate::diag::null_views::path(crate::diag::null_views::BUILT_FOR_LIST);
        }
        let kept = if sampler_in_views(view, self.sampler, view_heap_samplers_made(), "a list's slot") {
            None
        } else {
            make(view, self.cpu(index))
        };
        if kept.is_none() {
            null_for(view, self.cpu(index));
        }
        self.set_shift(index, kept.as_ref().map_or(0, |k| k.1));
        self.set_address(index, view_address(view));
        let kept = kept.map(|k| k.0);
        #[cfg(feature = "diagnostics")]
        self.set_null_why(index, crate::diag::null_views::last_null_reason());
        #[cfg(feature = "diagnostics")]
        if let Some(Some(resource)) = &kept {
            crate::host::shown_after_let_go(resource, index, "held by a list");
        }
        kept.flatten()
    }

    pub(crate) fn make_null_for(&self, index: u32, view: &View) {
        null_for(view, self.cpu(index));
        self.set_shift(index, 0);
        self.set_address(index, view_address(view));
    }

    fn keep(&self, index: u32, resource: Option<ID3D12Resource>) {
        #[cfg(feature = "diagnostics")]
        if let Some(resource) = &resource {
            crate::host::shown_after_let_go(resource, index, "kept by the slot");
        }
        if let Some(slot) = self.kept.get(index as usize) {
            let old = std::mem::replace(&mut *slot.lock().unwrap_or_else(|e| e.into_inner()), resource);
            if let Some(old) = old {
                crate::host::retire(old);
            }
        }
    }

    fn keep_shown(&self, index: u32, resource: &ID3D12Resource) {
        use windows::core::Interface;
        #[cfg(feature = "diagnostics")]
        crate::host::shown_after_let_go(resource, index, "kept by the slot");
        if let Some(slot) = self.kept.get(index as usize) {
            let mut kept = slot.lock().unwrap_or_else(|e| e.into_inner());
            if kept.as_ref().is_some_and(|k| k.as_raw() == resource.as_raw()) {
                return;
            }
            let old = kept.replace(resource.clone());
            drop(kept);
            if let Some(old) = old {
                crate::host::retire(old);
            }
        }
    }

    pub(crate) fn raw_at(&self, index: u32, buffer: &ID3D12Resource, offset: u64, len: u64) {
        let Some(host) = host() else { return };
        let elements = raw_srv_elements(len);
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV {
                    FirstElement: offset / 4,
                    NumElements: elements,
                    StructureByteStride: 0,
                    Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                },
            },
        };
        crate::textures::views::byte_offset::srv(&host.device, buffer, &desc, 4, self.cpu(index));
        self.set_shift(index, 0);
        self.set_address(index, 0);
        self.keep_shown(index, buffer);
    }

    pub(crate) fn null_raw_at(&self, index: u32) {
        null_buffer_view(self.cpu(index));
        self.set_shift(index, 0);
        self.set_address(index, 0);
        self.keep(index, None);
    }

    pub(crate) fn raw_uav_at(&self, index: u32, buffer: &ID3D12Resource, offset: u64, len: u64) {
        let Some(host) = host() else { return };
        let elements = (len / 4).clamp(1, u64::from(u32::MAX)) as u32;
        let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_UAV {
                    FirstElement: offset / 4,
                    NumElements: elements,
                    StructureByteStride: 0,
                    CounterOffsetInBytes: 0,
                    Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                },
            },
        };
        unsafe {
            host.device.CreateUnorderedAccessView(
                buffer,
                None::<&ID3D12Resource>,
                Some(&desc),
                self.cpu(index),
            );
            crate::diag::view_targets::record_descriptor_write(self.cpu(index), Some(buffer), "as a root view's raw buffer view")
        };
        self.set_shift(index, 0);
        self.set_address(index, 0);
        self.keep_shown(index, buffer);
    }

    pub(crate) fn null_raw_uav_at(&self, index: u32) {
        self.keep(index, None);
        self.set_shift(index, 0);
        self.set_address(index, 0);
        let Some(host) = host() else { return };
        let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_UAV {
                    NumElements: 1,
                    Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                    ..Default::default()
                },
            },
        };
        unsafe {
            host.device.CreateUnorderedAccessView(
                None::<&ID3D12Resource>,
                None::<&ID3D12Resource>,
                Some(&desc),
                self.cpu(index),
            )
        };
        crate::diag::view_targets::record_descriptor_write(self.cpu(index), None, "null");
    }

    pub(crate) fn gpu_handle(&self, index: u32) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        D3D12_GPU_DESCRIPTOR_HANDLE {
            ptr: self.gpu + u64::from(index) * u64::from(self.step),
        }
    }

    pub(crate) fn cpu(&self, index: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu + index as usize * self.step as usize,
        }
    }

    pub(crate) fn remake(&self, index: u32, handle: u64, by: By) {
        #[cfg(feature = "diagnostics")]
        super::RECORDS[super::REMADE].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let _ = self.make_from(index, handle, by, true);
    }

    pub(crate) fn mirror(&self, index: u32, handle: u64, for_draw: bool) -> Option<View> {
        self.mirror_by(index, handle, if for_draw { By::Draw } else { By::Write })
    }

    pub(crate) fn mirror_by(&self, index: u32, handle: u64, by: By) -> Option<View> {
        self.make_from(index, handle, by, false)
    }

    fn make_from(&self, index: u32, handle: u64, by: By, again: bool) -> Option<View> {
        let _zone = kelvaroq_tracy::zone_fine!("views: mirror a title slot");
        let for_draw = by == By::Draw;
        #[cfg(feature = "diagnostics")]
        if !for_draw {
            use std::sync::atomic::Ordering::Relaxed;
            DEVICE_WRITES[0].fetch_max(u64::from(index) + 1, Relaxed);
            if index >= self.count {
                DEVICE_WRITES[1].fetch_add(1, Relaxed);
            }
        }
        if index >= self.count {
            static TOP_SLOT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if TOP_SLOT.fetch_max(index, std::sync::atomic::Ordering::Relaxed) < index {
                tracing::warn!(
                    index,
                    count = self.count,
                    for_draw,
                    "host view heap: a title slot past its end, not made"
                );
            }
            return None;
        }
        if by == By::Draw && !again {
            let [tag, i, generation] = super::read_record::<3>(handle);
            if tag == VIEW_TAG
                && self.made.finished(index as usize, u64::from(generation) << 32 | u64::from(i))
                && let Some(view) = view_at(i, generation)
            {
                #[cfg(feature = "diagnostics")]
                drawstat::add(drawstat::LOOKED, 1);
                return Some(view);
            }
        }
        #[cfg(not(feature = "diagnostics"))]
        let mut made = self.made.lock(index as usize);
        #[cfg(feature = "diagnostics")]
        let mut made = {
            let free = if for_draw {
                drawstat::add(drawstat::LOOKED, 1);
                self.made.try_lock(index as usize).ok()
            } else {
                None
            };
            free.unwrap_or_else(|| {
                let _blocked = for_draw.then(|| drawstat::span(drawstat::LOCK_WAITS, drawstat::LOCK_T));
                self.made.lock(index as usize)
            })
        };
        let [tag, i, generation] = super::read_record::<3>(handle);
        let key = u64::from(generation) << 32 | u64::from(i);
        let view = (tag == VIEW_TAG).then(|| view_at(i, generation)).flatten();
        if by == By::Write && self.stale.cancel(index) {
            made.set(index as usize, STALE_KEY);
        }
        let current = if view.is_some() { key } else { 0 };
        if (again || made.key(index as usize) != current) && crate::textures::events::freed_held(handle, view.as_ref(), for_draw) {
            return view;
        }
        let Some(view) = view else {
            if self.parked.parked(index) {
                return None;
            }
            crate::diag::ui_image::forget(self.serial(), index);
            if made.key(index as usize) != 0 {
                #[cfg(feature = "diagnostics")]
                {
                    let buffer = self.buffers.holds(index);
                    let was = made.key(index as usize);
                    let what = || match view_at(was as u32, (was >> 32) as u32) {
                        _ if was == STALE_KEY => "a record that named another texture since".to_string(),
                        Some(View::Shader(0, _)) | Some(View::Unordered(0, _, _)) => {
                            "a view of no resource (a null view of the title's)".to_string()
                        }
                        Some(View::Shader(r, _)) | Some(View::Unordered(r, _, _)) => {
                            format!("a view of an object, {}", crate::textures::resource::shape(r as crate::device::object::This))
                        }
                        Some(View::Placed(_, resource, _)) => format!(
                            "a placed view: resource dimension {} {}x{} format {}",
                            resource[0], resource[4], resource[6], resource[8]
                        ),
                        Some(_) => "a view of another kind".to_string(),
                        None => "a view that has ended".to_string(),
                    };
                    let showed = crate::submission::slotfree::nulled(handle, buffer, what, || {
                        let kept =
                            self.kept.get(index as usize).is_some_and(|k| k.lock().unwrap_or_else(|e| e.into_inner()).is_some());
                        let from = match view_at(was as u32, (was >> 32) as u32) {
                            _ if was == STALE_KEY => "a record that named another texture since".to_string(),
                            Some(View::Placed(buffer, resource, desc)) => {
                                let at = u64::from(desc[10]) | u64::from(desc[11]) << 32;
                                format!(
                                    "a placed view (buffer {buffer}, resource dimension {}, view dimension {}) at {at:#x}, \
                                     a mip handle {}",
                                    resource[0],
                                    desc[1],
                                    crate::textures::mips::is_handle(at)
                                )
                            }
                            Some(View::Shader(_, desc)) => {
                                format!("a view of an object, view dimension {:?}", desc.map(|d| d[1]))
                            }
                            Some(_) => "a view of another kind".to_string(),
                            None => "a view that has ended".to_string(),
                        };
                        format!(
                            "by {by:?}{}, made from {from}; a host resource kept {kept}; its null reason before {}",
                            if again { " (made again)" } else { "" },
                            self.null_why(index)
                        )
                    });
                    let kept = self
                        .kept
                        .get(index as usize)
                        .and_then(|k| k.lock().unwrap_or_else(|e| e.into_inner()).clone());
                    if let (Some(showed), Some(texture)) = (showed, kept) {
                        crate::host::let_go_at_null(&texture, index, handle, &showed, || {
                            use windows::core::Interface;
                            let mut first = Vec::new();
                            let mut n = 0;
                            for (i, k) in self.kept.iter().enumerate() {
                                if i != index as usize
                                    && k.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|k| k.as_raw() == texture.as_raw())
                                {
                                    n += 1;
                                    if first.len() < 8 {
                                        first.push(i as u32);
                                    }
                                }
                            }
                            (n, first)
                        });
                    }
                }
                made.set(index as usize, 0);
                self.make_null(index);
                self.track_buffer_slot(index, None);
                crate::textures::events::not_shown(handle);
            } else if for_draw {
                self.track_buffer_slot(index, None);
            } else {
                crate::textures::events::not_held(handle);
            }
            return None;
        };
        if !again && made.key(index as usize) == key {
            if !for_draw {
                crate::textures::events::record_as_made(handle);
            }
        } else {
            let event = crate::textures::events::takes(&view);
            let mut making = None;
            let mut judged = None;
            if event {
                match crate::textures::events::hold(handle, key, &view, for_draw) {
                    crate::textures::events::Hold::Keep => {
                        if again && made.key(index as usize) == key {
                            made.set(index as usize, STALE_KEY);
                            #[cfg(feature = "diagnostics")]
                            super::RECORDS[super::REMADE_KEPT].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                        return Some(view);
                    }
                    crate::textures::events::Hold::Make(m, found) => (making, judged) = (m, Some(found)),
                }
            } else {
                if view.is_buffer() && made.key(index as usize) == 0 {
                    crate::textures::events::not_held(handle);
                } else {
                    crate::textures::events::not_shown(handle);
                }
            }
            self.track_buffer_slot(index, Some(&view));
            let waiting = if for_draw { None } else { view.waiting_texture() };
            let waiting = waiting.filter(|&texture| {
                let object = texture as crate::device::object::This;
                if !crate::textures::resource::title_fills(object) || !crate::textures::events::object_told(object) {
                    return true;
                }
                if by == By::Drain {
                    super::stated_late(texture);
                }
                #[cfg(feature = "diagnostics")]
                super::MAKINGS[if by == By::Drain { super::COPY_LEFT_BY_DRAIN } else { super::COPY_AT_WRITE }]
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                by == By::Drain
            });
            if let Some(texture) = waiting {
                super::wait_for(texture, handle);
                let object = texture as crate::device::object::This;
                if by != By::Drain && crate::textures::resource::title_fills(object) && crate::textures::events::object_told(object) {
                    super::stated_late(texture);
                }
            }
            let later = !for_draw && (view.is_buffer() || waiting.is_some());
            made.set(index as usize, if later { 0 } else { key });
            #[cfg(feature = "diagnostics")]
            let _making = for_draw.then(|| {
                drawstat::add(drawstat::MADE_BUFFERS, u64::from(view.is_buffer()));
                drawstat::span(drawstat::MADE, drawstat::MADE_T)
            });
            #[cfg(feature = "diagnostics")]
            {
                use crate::diag::null_views as n;
                n::clear();
                n::path(if for_draw { n::BUILT_FOR_DRAW } else { n::BUILT_ON_GUEST_WRITE });
            }
            let structure = if later {
                None
            } else {
                super::structure_address(&view)
            };
            if structure.is_none() {
                self.unmark(index);
            }
            let kept = if later {
                None
            } else if let Some(title) = structure {
                crate::raytracing::structures::show(handle, title, self.cpu(index))
                    .map(|k| (Some(k), STRUCTURE_SHOWN))
            } else if let Some(found) = judged {
                let event = build_event_view_from(self.cpu(index), found.take());
                match (&event, making) {
                    (None, _) => {
                        made.set(index as usize, 0);
                        crate::textures::events::unshown(handle);
                    }
                    (Some(_), Some(m)) => crate::textures::events::slot_made(m),
                    (Some(_), None) => {}
                }
                event.map(|(kept, _)| (kept, 0))
            } else if sampler_in_views(&view, self.sampler, view_heap_samplers_made(), "a title slot") {
                None
            } else {
                make(&view, self.cpu(index))
            };
            if kept.is_none() && !self.sampler {
                self.unmark(index);
                null_for(&view, self.cpu(index));
            }
            #[cfg(feature = "diagnostics")]
            if by == By::Write && !event && matches!(&view, View::Placed(false, resource, _) if resource[0] != 1) {
                use std::sync::atomic::Ordering::Relaxed;
                super::MAKINGS[super::PLACED_AT_WRITE].fetch_add(1, Relaxed);
                if kept.is_none() {
                    super::MAKINGS[super::PLACED_AT_WRITE_NULL].fetch_add(1, Relaxed);
                }
            }
            self.set_shift(index, kept.as_ref().map_or(0, |k| k.1));
            let kept = kept.map(|k| k.0);
            #[cfg(feature = "diagnostics")]
            self.set_null_why(index, Some(crate::diag::null_views::last_null_reason()).filter(|&w| w != crate::diag::null_views::TEX_NOT_UPLOADED).unwrap_or(0));
            let built = kept.is_some();
            self.keep(index, kept.flatten());
            crate::diag::ui_image::written(
                self.serial(),
                index,
                key,
                &view,
                waiting.is_some(),
                built,
            );
        }
        Some(view)
    }

    pub(crate) fn slot_shows_now(&self, index: u32, buffer: usize) -> Option<bool> {
        let kept = self.kept.get(index as usize)?.try_lock().ok()?;
        Some(
            kept.as_ref()
                .is_some_and(|r| windows::core::Interface::as_raw(r) as usize == buffer),
        )
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn shows(&self, index: u32, buffer: &ID3D12Resource) -> Option<bool> {
        let kept = self.kept.get(index as usize)?.lock().unwrap_or_else(|e| e.into_inner());
        let shown = kept.as_ref()?;
        Some(windows::core::Interface::as_raw(shown) == windows::core::Interface::as_raw(buffer))
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn describe_slot(&self, index: u32) -> Option<String> {
        let key = self.made.lock(index as usize).get(index as usize)?;
        if key == 0 {
            return Some("null".into());
        }
        let view = view_at(key as u32, (key >> 32) as u32)?;
        let mut text: String = format!("{view:?}").chars().take(120).collect();
        if let Some((address, len)) = buffer_range(&view) {
            let host = crate::memory::shadow::find(address, len.max(1)).map(|s| s.gpu(address));
            text.push_str(&format!(" title {address:#x}+{len:#x} host {host:#x?}"));
        }
        Some(text)
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn pick_key(&self, index: u32, handle: Option<u64>) -> (u64, usize, u64, u8) {
        let end = crate::pipeline::translator::chosen().view_title_limit();
        if self.sampler || index >= self.count || (end != 0 && index >= end) {
            return (0, 0, 0, 4);
        }
        let made = self.made.lock(index as usize).key(index as usize);
        let kept = self
            .kept
            .get(index as usize)
            .and_then(|k| k.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|r| windows::core::Interface::as_raw(r) as usize))
            .unwrap_or(0);
        let title = handle.filter(|&h| h != 0).map_or(0, |h| {
            let [tag, i, generation] = super::read_record::<3>(h);
            if tag == VIEW_TAG { u64::from(generation) << 32 | u64::from(i) } else { 0 }
        });
        let ready = match view_at(title as u32, (title >> 32) as u32).filter(crate::textures::events::takes) {
            Some(view) => match crate::textures::events::peek_ready(&view) {
                Some(true) => 1,
                Some(false) => 2,
                None => 3,
            },
            None => 0,
        };
        (made, kept, title, ready)
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn describe_pick(&self, index: u32, handle: Option<u64>) -> String {
        use std::fmt::Write as _;
        if self.sampler {
            return "a sampler heap".to_owned();
        }
        let end = crate::pipeline::translator::chosen().view_title_limit();
        if end != 0 && index >= end {
            return format!(
                "CLAMPED: past the host's title slots (they end at {end}; the title's heap has {}): the program reads \
                 the null slot, zeros",
                self.count
            );
        }
        if index >= self.count {
            return format!(
                "past the title's {} slots: one of the host's own (the null slot ends the title's)",
                self.count
            );
        }
        let made = self.made.lock(index as usize).key(index as usize);
        let kept = self.kept.get(index as usize).and_then(|k| k.lock().unwrap_or_else(|e| e.into_inner()).clone());
        let mut text = String::new();
        match &kept {
            None => text.push_str("NULL (holds no resource: reads zeros)"),
            Some(resource) => {
                let d = unsafe { resource.GetDesc() };
                let _ = write!(
                    text,
                    "holds {:?} {}x{}x{} levels {} format {}",
                    d.Dimension, d.Width, d.Height, d.DepthOrArraySize, d.MipLevels, d.Format.0
                );
            }
        }
        let title = handle.filter(|&h| h != 0).map(|h| {
            let [tag, i, generation] = super::read_record::<3>(h);
            (tag == VIEW_TAG).then_some(u64::from(generation) << 32 | u64::from(i))
        });
        match made {
            0 => text.push_str("; made from nothing (never made, left null, or waiting)"),
            key => {
                let view = view_at(key as u32, (key >> 32) as u32);
                let words: String = view.map_or("a view gone since".to_owned(), |v| format!("{v:?}")).chars().take(200).collect();
                let _ = write!(text, "; made from {words}");
            }
        }
        match title {
            None => text.push_str("; no title slot"),
            Some(None) => text.push_str("; the title's slot holds no view of ours"),
            Some(Some(key)) if key == made => text.push_str("; the title's slot holds that view"),
            Some(Some(key)) => {
                let view = view_at(key as u32, (key >> 32) as u32);
                let words: String = view.map_or("a view gone since".to_owned(), |v| format!("{v:?}")).chars().take(200).collect();
                let _ = write!(text, "; the title's slot holds ANOTHER view: {words}");
            }
        }
        let why = self.null_why(index);
        if why == crate::diag::null_views::RAW_READ_OF_STRUCTURED {
            let _ = write!(text, "; {}", crate::diag::null_views::label_reason(why));
        } else if why != 0 {
            let _ = write!(text, "; reads nothing: {}", crate::diag::null_views::label_reason(why));
        }
        let current = title.flatten().and_then(|key| view_at(key as u32, (key >> 32) as u32));
        if let Some(view) = current.as_ref().filter(|v| crate::textures::events::takes(v)) {
            let _ = write!(
                text,
                "; registry texture: {}",
                match crate::textures::events::peek_ready(view) {
                    Some(true) => "first copy drained",
                    Some(false) => "first copy NOT drained",
                    None => "NO entry of that description at its address",
                }
            );
        }
        text
    }
}

macro_rules! once {
    ($($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!($($arg)*));
    }};
}

fn decode_srv(words: &[u32; 10]) -> D3D12_SHADER_RESOURCE_VIEW_DESC {
    let mut words = *words;
    words[0] = crate::textures::resource::pc_format(words[0]);
    unsafe {
        std::ptr::from_ref(&words)
            .cast::<D3D12_SHADER_RESOURCE_VIEW_DESC>()
            .read_unaligned()
    }
}

fn decode_uav(words: &[u32; 10]) -> D3D12_UNORDERED_ACCESS_VIEW_DESC {
    let mut words = *words;
    words[0] = crate::textures::resource::pc_format(words[0]);
    unsafe {
        std::ptr::from_ref(&words)
            .cast::<D3D12_UNORDERED_ACCESS_VIEW_DESC>()
            .read_unaligned()
    }
}

fn srv_element_bytes(desc: &D3D12_SHADER_RESOURCE_VIEW_DESC) -> u64 {
    let buffer = unsafe { desc.Anonymous.Buffer };
    if buffer.StructureByteStride > 0 {
        u64::from(buffer.StructureByteStride)
    } else if buffer.Flags.0 & D3D12_BUFFER_SRV_FLAG_RAW.0 != 0 {
        4
    } else {
        crate::textures::resource::element(desc.Format.0 as u32).map_or(0, |(bytes, _)| bytes)
    }
}

// Keep the backing range and descriptor together for one lookup. A placed
// buffer needs the end of this same read to decide whether to trim padding.
struct BufferView<'a> {
    base: u64,
    width: u64,
    words: &'a [u32; 10],
    unordered: bool,
    placed: bool,
}

impl<'a> BufferView<'a> {
    fn of(view: &'a View) -> Option<Self> {
        match view {
            View::Shader(r, Some(words)) | View::Unordered(r, _, Some(words)) => {
                let (data, width) = crate::textures::resource::buffer_bytes(*r as crate::device::object::This)?;
                Some(Self {
                    base: data as u64,
                    width,
                    words,
                    unordered: matches!(view, View::Unordered(..)),
                    placed: false,
                })
            }
            View::Placed(unordered, resource, desc) if resource[0] == 1 => Some(Self {
                base: u64::from(desc[10]) | u64::from(desc[11]) << 32,
                width: u64::from(resource[4]) | u64::from(resource[5]) << 32,
                words: desc.first_chunk()?,
                unordered: *unordered,
                placed: true,
            }),
            _ => None,
        }
    }

    fn range(&self) -> Option<(u64, u64)> {
        if self.unordered {
            return uav_byte_range(self.base, self.words);
        }
        let desc = decode_srv(self.words);
        let element = srv_element_bytes(&desc);
        let buffer = unsafe { desc.Anonymous.Buffer };
        Some((self.base + buffer.FirstElement * element, u64::from(buffer.NumElements) * element))
    }

    fn extent(&self, read_end: u64) -> (u64, u64) {
        let width = if self.placed {
            crate::memory::shadow::view_extent(self.base, self.width, read_end)
        } else {
            self.width
        };
        (self.base, width)
    }
}

pub(crate) fn buffer_range(view: &View) -> Option<(u64, u64)> {
    BufferView::of(view)?.range()
}

pub(crate) fn buffer_extent(view: &View) -> Option<(u64, u64)> {
    let buffer = BufferView::of(view)?;
    if !buffer.placed {
        return Some((buffer.base, buffer.width));
    }
    let (at, len) = buffer.range().unwrap_or((buffer.base, buffer.width));
    Some(buffer.extent(at.saturating_add(len)))
}

#[track_caller]
pub(crate) fn buffer_copy(view: &View) -> Option<(crate::memory::shadow::Found, u64, u64)> {
    buffer_copy_by(view).map(|(copy, _)| copy)
}

#[track_caller]
pub(crate) fn buffer_copy_by(view: &View) -> Option<((crate::memory::shadow::Found, u64, u64), (u64, u64))> {
    buffer_copy_watched(view)?.0
}

#[allow(clippy::type_complexity)]
#[track_caller]
pub(crate) fn buffer_copy_watched(
    view: &View,
) -> Option<(Option<((crate::memory::shadow::Found, u64, u64), (u64, u64))>, (u64, u64))> {
    let ask = buffer_ask(view)?;
    let (address, len) = ask.read;
    if let Some((base, width)) = ask.whole
        && let Some(shadow) = crate::memory::shadow::found(base, width)
    {
        return Some((Some(((shadow, address, len), (base, width))), ask.watch));
    }
    let found = crate::memory::shadow::found(address, len).map(|shadow| ((shadow, address, len), (address, len)));
    Some((found, ask.watch))
}

pub(crate) fn buffer_held(view: &View) -> Option<(bool, (u64, u64))> {
    let ask = buffer_ask(view)?;
    let (address, len) = ask.whole.unwrap_or(ask.read);
    Some((crate::memory::shadow::held(address, len), ask.watch))
}

struct BufferAsk {
    read: (u64, u64),
    whole: Option<(u64, u64)>,
    watch: (u64, u64),
}

fn buffer_ask(view: &View) -> Option<BufferAsk> {
    let buffer = BufferView::of(view)?;
    let (address, len) = buffer.range()?;
    if len == 0 {
        return None;
    }
    let end = address.saturating_add(len);
    let (base, width) = buffer.extent(end);
    let watch = (base.min(address), base.saturating_add(width.max(1)).max(end));
    let whole = (address >= base && address - base < width.max(1)).then_some((base, width));
    Some(BufferAsk {
        read: (address, len),
        whole,
        watch,
    })
}

#[cfg(test)]
mod buffer_tests {
    use super::*;

    const BASE: u64 = 0x1_0000_1234;

    fn placed(unordered: bool, first: u32, count: u32) -> View {
        let mut resource = [0; 14];
        resource[0] = 1;
        resource[4] = 64;
        let mut desc = [0; 16];
        desc[1] = 1;
        // D3D12_BUFFER_SRV starts at byte 16, D3D12_BUFFER_UAV at byte 8.
        let index = if unordered { 2 } else { 4 };
        desc[index] = first;
        desc[index + 2] = count;
        desc[index + 3] = 4;
        desc[10] = BASE as u32;
        desc[11] = (BASE >> 32) as u32;
        View::Placed(unordered, resource, desc)
    }

    #[test]
    fn placed_reads_keep_the_full_watch_range_and_use_byte_offsets() {
        for unordered in [false, true] {
            let ask = buffer_ask(&placed(unordered, 3, 2)).unwrap();
            assert_eq!(ask.read, (BASE + 12, 8));
            assert_eq!(ask.whole, Some((BASE, 64)));
            assert_eq!(ask.watch, (BASE, BASE + 64));

            let crossing = buffer_ask(&placed(unordered, 15, 2)).unwrap();
            assert_eq!(crossing.whole, Some((BASE, 64)));
            assert_eq!(crossing.watch, (BASE, BASE + 68));
            let past = buffer_ask(&placed(unordered, 16, 1)).unwrap();
            assert_eq!(past.whole, None);
            assert_eq!(past.watch, (BASE, BASE + 68));
            assert!(buffer_ask(&placed(unordered, 0, 0)).is_none());
        }
    }

    #[test]
    fn non_buffers_are_not_resolved_as_buffer_ranges() {
        for view in [View::Constant(0, 0), View::Shader(0, None), View::Placed(false, [0; 14], [0; 16])] {
            assert!(buffer_ask(&view).is_none());
        }
    }
}

fn uav_byte_range(base: u64, words: &[u32; 10]) -> Option<(u64, u64)> {
    let desc = decode_uav(words);
    let buffer = unsafe { desc.Anonymous.Buffer };
    let element = if buffer.StructureByteStride > 0 {
        u64::from(buffer.StructureByteStride)
    } else if buffer.Flags.0 & D3D12_BUFFER_UAV_FLAG_RAW.0 != 0 {
        4
    } else {
        crate::textures::resource::element(desc.Format.0 as u32)?.0
    };
    Some((
        base + buffer.FirstElement * element,
        u64::from(buffer.NumElements) * element,
    ))
}

pub(super) type Kept = Option<ID3D12Resource>;

fn raw_window(offset: u64, first: u64, count: u32, element: u32) -> Option<(u64, u32, u32)> {
    if element == 0 {
        return None;
    }
    let start = first.checked_mul(u64::from(element))?.checked_add(offset)?;
    let bytes = u64::from(count) * u64::from(element);
    if !start.is_multiple_of(4) || !bytes.is_multiple_of(4) {
        return None;
    }
    let shift = start % 16;
    let dwords = if bytes == 0 { 0 } else { u32::try_from((shift + bytes) / 4).ok()? };
    Some(((start - shift) / 4, dwords, shift as u32))
}

pub(crate) struct Mapped<T> {
    table: T,
    buffer: ID3D12Resource,
    gpu: u64,
}
unsafe impl<T: Send> Send for Mapped<T> {}
unsafe impl<T: Sync> Sync for Mapped<T> {}

impl<T> Mapped<T> {
    fn new(buffer: ID3D12Resource, gpu: u64, table: T) -> Self {
        Self { table, buffer, gpu }
    }

    pub(crate) fn table(&self) -> &T {
        &self.table
    }

    pub(crate) fn buffer(&self) -> &ID3D12Resource {
        &self.buffer
    }

    pub(crate) fn gpu(&self) -> u64 {
        self.gpu
    }
}

pub(crate) struct Shifts {
    card: *mut u32,
    held: Box<[std::sync::atomic::AtomicU8]>,
    marks: Option<Box<[std::sync::atomic::AtomicU8]>>,
}
unsafe impl Send for Shifts {}
unsafe impl Sync for Shifts {}

pub(crate) const STRUCTURE_SHOWN: u32 = 1 << 31;

const HELD_UNKNOWN: u8 = 0x7F;

fn held_code(word: u32) -> Option<u8> {
    let shift = word & !STRUCTURE_SHOWN;
    let mark = if word & STRUCTURE_SHOWN != 0 { 0x80 } else { 0 };
    (shift < u32::from(HELD_UNKNOWN)).then_some(shift as u8 | mark)
}

#[cfg(feature = "diagnostics")]
static SHIFT_WRITES: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

#[cfg(feature = "diagnostics")]
static STRUCTURE_MARKS: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

impl Shifts {
    fn new(card: *mut u32) -> Self {
        let held = (0..kelvaroq_shader::emit::SLOT_STRIDES_COUNT).map(|_| std::sync::atomic::AtomicU8::new(0)).collect();
        Self {
            card,
            held,
            marks: None,
        }
    }

    fn marked(card: *mut u32) -> Self {
        let marks = (0..kelvaroq_shader::emit::SLOT_STRIDES_COUNT)
            .map(|_| std::sync::atomic::AtomicU8::new(0))
            .collect();
        Self {
            marks: Some(marks),
            ..Self::new(card)
        }
    }
}

pub(crate) const INT32_VIEW: u32 = 1 << 29;

pub(crate) const SIGNED_VIEW: u32 = 1 << 28;

fn integer_marks(format: DXGI_FORMAT) -> u32 {
    if crate::pipeline::intel::table_atomics() {
        marks_of(format)
    } else {
        0
    }
}

fn marks_of(format: DXGI_FORMAT) -> u32 {
    match format {
        DXGI_FORMAT_R32_UINT => INT32_VIEW,
        DXGI_FORMAT_R32_SINT => INT32_VIEW | SIGNED_VIEW,
        _ => 0,
    }
}

fn card_marks(word: u32) -> u8 {
    let int = if word & INT32_VIEW != 0 {
        kelvaroq_shader::emit::VIEW_INT32
    } else {
        0
    };
    let signed = if word & SIGNED_VIEW != 0 {
        kelvaroq_shader::emit::VIEW_SIGNED
    } else {
        0
    };
    (int | signed) as u8
}

fn write_marks(shifts: &Shifts, index: u32, word: u32) {
    use std::sync::atomic::Ordering::Relaxed;
    let Some(held) = shifts.marks.as_ref().and_then(|m| m.get(index as usize)) else {
        return;
    };
    let marks = card_marks(word);
    if held.swap(marks, Relaxed) == marks {
        return;
    }
    let at = kelvaroq_shader::emit::SLOT_STRIDES_COUNT as usize + index as usize;
    unsafe { shifts.card.add(at).write_volatile(u32::from(marks)) };
}

pub(super) fn write_shift(shifts: Option<&Shifts>, index: u32, shift: u32) {
    use std::sync::atomic::Ordering::Relaxed;
    if let Some(table) = shifts {
        write_marks(table, index, shift);
    }
    let shift = shift & !(INT32_VIEW | SIGNED_VIEW);
    let Some((shifts, held)) = shifts.and_then(|s| Some((s, s.held.get(index as usize)?))) else {
        return;
    };
    let code = held_code(shift);
    let same = code == Some(held.load(Relaxed));
    #[cfg(feature = "diagnostics")]
    SHIFT_WRITES[usize::from(same)].fetch_add(1, Relaxed);
    if same {
        return;
    }
    held.store(code.unwrap_or(HELD_UNKNOWN), Relaxed);
    if shift & STRUCTURE_SHOWN != 0 {
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        #[cfg(feature = "diagnostics")]
        STRUCTURE_MARKS[0].fetch_add(1, Relaxed);
    }
    unsafe { shifts.card.add(index as usize).write_volatile(shift) };
}

pub(super) fn unmark_structure(shifts: Option<&Shifts>, index: u32) {
    use std::sync::atomic::Ordering::Relaxed;
    let Some((shifts, held)) = shifts.and_then(|s| Some((s, s.held.get(index as usize)?))) else {
        return;
    };
    if held.load(Relaxed) & 0x80 == 0 {
        return;
    }
    held.store(0, Relaxed);
    unsafe { shifts.card.add(index as usize).write_volatile(0) };
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
    #[cfg(feature = "diagnostics")]
    STRUCTURE_MARKS[1].fetch_add(1, Relaxed);
}

pub(crate) fn view_address(view: &View) -> u64 {
    buffer_range(view)
        .map(|range| range.0)
        .or_else(|| crate::raytracing::bvh::structure_view(view))
        .unwrap_or(0)
}

pub(crate) struct Addresses {
    card: *mut u64,
    held: Box<[std::sync::atomic::AtomicU64]>,
}
unsafe impl Send for Addresses {}
unsafe impl Sync for Addresses {}

impl Addresses {
    fn new(card: *mut u64) -> Self {
        let held = (0..kelvaroq_shader::emit::SLOT_STRIDES_COUNT).map(|_| std::sync::atomic::AtomicU64::new(0)).collect();
        Self { card, held }
    }
}

pub(super) fn write_address(addresses: Option<&Addresses>, index: u32, address: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    let Some((addresses, held)) = addresses.and_then(|a| Some((a, a.held.get(index as usize)?))) else {
        return;
    };
    if held.load(Relaxed) == address {
        return;
    }
    held.store(address, Relaxed);
    unsafe { addresses.card.add(index as usize).write_volatile(address) };
}

#[cfg(feature = "diagnostics")]
pub(super) fn shifts_line(frames: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    let [stored, same] = [0, 1].map(|i| SHIFT_WRITES[i].swap(0, Relaxed) as f64 / frames);
    tracing::debug!(
        "  raw view shifts per frame: {stored:.0} stored to the heap's table, {same:.0} left as the slot's shift was already"
    );
    let [on, off] = [0, 1].map(|i| STRUCTURE_MARKS[i].swap(0, Relaxed));
    if on + off > 0 {
        tracing::debug!(
            "  structure marks since the last report: {on} put on a slot that shows a host top level, {off} taken off before another view"
        );
    }
}

fn host_accepts_buffer_view(format: DXGI_FORMAT, first: u64, count: u32, stride: u32, raw: bool, width: u64) -> bool {
    use crate::textures::resource::family;
    let f = format.0 as u32;
    let element = if raw {
        if format != DXGI_FORMAT_R32_TYPELESS || stride != 0 || !first.is_multiple_of(4) {
            return false;
        }
        4
    } else if stride > 0 {
        if format != DXGI_FORMAT_UNKNOWN || stride > 2048 || !stride.is_multiple_of(4) {
            return false;
        }
        u64::from(stride)
    } else {
        let typeless = family(f) == f && family(f + 1) == f;
        match crate::textures::resource::element(f) {
            Some((bytes, 1)) if f != 0 && !typeless && bytes > 0 => bytes,
            _ => return false,
        }
    };
    count > 0
        && first
            .checked_add(u64::from(count))
            .and_then(|end| end.checked_mul(element))
            .is_some_and(|end| end <= width)
}

fn clamp_elements(first: u64, count: u32, element: u64, width: u64) -> u32 {
    let room = (width / element.max(1)).saturating_sub(first);
    match u32::try_from(room) {
        Ok(0) | Err(_) => count,
        Ok(room) => count.min(room),
    }
}

fn left_null(_why: u8, _unordered: bool, _address: u64, _len: u64, _element: u64, _first: u64) {
    #[cfg(feature = "diagnostics")]
    {
        type Seen = std::collections::BTreeMap<(u8, bool, u64), std::collections::HashSet<(u64, u64)>>;
        static SEEN: Mutex<Seen> = Mutex::new(Seen::new());
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        let views = seen.entry((_why, _unordered, _element)).or_default();
        if views.insert((_address, _len)) && views.len().is_power_of_two() {
            tracing::warn!(
                views = views.len(),
                unordered = _unordered,
                element = _element,
                first = _first,
                len = _len,
                address = format_args!("{_address:#x}"),
                "buffer views left null: {}",
                crate::diag::null_views::label_reason(_why)
            );
        }
    }
}

pub(crate) mod buffer_null {
    pub(crate) const NO_COPY: u8 = 10;
    pub(crate) const OFF_ELEMENT: u8 = 11;
    pub(crate) const OFF_ELEMENT_NO_ALIAS: u8 = 12;
    pub(crate) const TYPELESS: u8 = 13;
    pub(crate) const NO_ELEMENTS: u8 = 14;
    pub(crate) const PAST_END: u8 = 15;
    pub(crate) const RAW_REFUSED: u8 = 16;
    pub(crate) const REFUSED: u8 = 17;
    pub(crate) const NOT_WRITABLE: u8 = 18;
    #[cfg(feature = "diagnostics")]
    pub(crate) const STRUCTURED_OFF_16: u8 = 19;
    #[cfg(feature = "diagnostics")]
    pub(crate) const ROOT_OFF_16: u8 = 20;
}

fn null_buffer(_why: u8) {
    #[cfg(feature = "diagnostics")]
    crate::diag::null_views::count_null_buffer(_why);
}

#[cfg(feature = "diagnostics")]
fn misaligned_structured(offset: u64, first: u64, count: u32, stride: u32) -> bool {
    let bytes = u64::from(count) * u64::from(stride);
    stride != 0
        && bytes.is_multiple_of(4)
        && u32::try_from(bytes / 4).is_ok()
        && first
            .checked_mul(u64::from(stride))
            .and_then(|b| b.checked_add(offset))
            .is_some_and(|start| !start.is_multiple_of(16))
}

#[cfg(feature = "diagnostics")]
fn count_view_shape(unordered: bool, format: DXGI_FORMAT, title: (u64, u32, u32, bool), shift: Option<u32>, offset: u64) {
    use crate::diag::null_views as n;
    let (first, count, stride, title_raw) = title;
    let how = if let Some(shift) = shift {
        let by = (shift / 4) as usize;
        if title_raw { n::VIEW_GUEST_RAW + by } else { n::VIEW_STRUCTURED_AS_RAW + by }
    } else if format == DXGI_FORMAT_UNKNOWN && stride > 0 {
        if misaligned_structured(offset, first, count, stride) {
            n::made(n::RAW_READ_OF_STRUCTURED);
            n::VIEW_STRUCTURED_UNALIGNED
        } else {
            n::VIEW_STRUCTURED_KEPT
        }
    } else {
        n::VIEW_TYPED
    };
    n::BUFFER_VIEW_KINDS[usize::from(unordered)][how].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn null_code(format: DXGI_FORMAT, first: u64, count: u32, raw: bool, unit: u64, width: u64) -> u8 {
    use buffer_null as w;
    let f = format.0 as u32;
    if count == 0 {
        w::NO_ELEMENTS
    } else if first.saturating_mul(unit.max(1)) >= width {
        w::PAST_END
    } else if raw {
        w::RAW_REFUSED
    } else if f != 0 && crate::textures::resource::family(f) == f && crate::textures::resource::family(f + 1) == f {
        w::TYPELESS
    } else {
        w::REFUSED
    }
}

fn float_of_typeless(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    Some(match format {
        DXGI_FORMAT_R32G32B32A32_TYPELESS => DXGI_FORMAT_R32G32B32A32_FLOAT,
        DXGI_FORMAT_R32G32B32_TYPELESS => DXGI_FORMAT_R32G32B32_FLOAT,
        DXGI_FORMAT_R32G32_TYPELESS => DXGI_FORMAT_R32G32_FLOAT,
        DXGI_FORMAT_R32_TYPELESS => DXGI_FORMAT_R32_FLOAT,
        _ => return None,
    })
}

fn make_buffer_srv(
    address: u64,
    len: u64,
    desc: D3D12_SHADER_RESOURCE_VIEW_DESC,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Option<(Kept, u32)> {
    let Some(shadow) = crate::memory::shadow::found(address, len) else {
        null_buffer(buffer_null::NO_COPY);
        return None;
    };
    let (on_grid, shift) = make_buffer_srv_over(&shadow, address, len, desc, at)?;
    Some((Some(on_grid.unwrap_or_else(|| shadow.buffer.clone())), shift))
}

pub(super) enum NotFed {
    Typed,
    Outside,
}

pub(super) fn fed_bytes(resource: &[u32; 14], desc: &[u32; 16]) -> Result<(u64, u32), NotFed> {
    let words: &[u32; 10] = desc[..10].try_into().unwrap_or(&[0; 10]);
    let desc_host = decode_srv(words);
    let b = unsafe { desc_host.Anonymous.Buffer };
    let raw = desc_host.Format == DXGI_FORMAT_R32_TYPELESS && b.Flags.0 & D3D12_BUFFER_SRV_FLAG_RAW.0 != 0;
    let structured = desc_host.Format == DXGI_FORMAT_UNKNOWN && b.StructureByteStride > 0;
    if !raw && !structured {
        return Err(NotFed::Typed);
    }
    let base = u64::from(desc[10]) | u64::from(desc[11]) << 32;
    let width = u64::from(resource[4]) | u64::from(resource[5]) << 32;
    let element = srv_element_bytes(&desc_host);
    let read = base.checked_add(b.FirstElement.saturating_mul(element)).unwrap_or(u64::MAX);
    let bytes = u64::from(b.NumElements) * element;
    match u32::try_from(bytes) {
        Ok(len)
            if len > 0
                && crate::memory::fed_heap::copy_holding(base, width.max(1)).is_some()
                && crate::memory::fed_heap::holds(read, bytes) =>
        {
            Ok((read, len))
        }
        _ => Err(NotFed::Outside),
    }
}

fn make_buffer_srv_over(
    shadow: &crate::memory::shadow::Shadow,
    address: u64,
    len: u64,
    mut desc: D3D12_SHADER_RESOURCE_VIEW_DESC,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Option<(Option<ID3D12Resource>, u32)> {
    use buffer_null as w;
    let offset = shadow.offset(address);
    #[cfg(feature = "diagnostics")]
    let title_format = desc.Format;
    let structured = unsafe { desc.Anonymous.Buffer };
    let title_raw = desc.Format == DXGI_FORMAT_R32_TYPELESS && structured.Flags.0 & D3D12_BUFFER_SRV_FLAG_RAW.0 != 0;
    let element = match () {
        () if title_raw => 4,
        () if desc.Format == DXGI_FORMAT_UNKNOWN => structured.StructureByteStride,
        () => 0,
    };
    let window = raw_window(offset, structured.FirstElement, structured.NumElements, element);
    if let Some((first, count, _)) = window {
        desc.Format = DXGI_FORMAT_R32_TYPELESS;
        desc.Anonymous.Buffer = D3D12_BUFFER_SRV {
            FirstElement: first,
            NumElements: count,
            StructureByteStride: 0,
            Flags: D3D12_BUFFER_SRV_FLAG_RAW,
        };
    }
    let shift = window.map_or(0, |w| w.2);
    let typed = window.is_none() && {
        let b = unsafe { desc.Anonymous.Buffer };
        b.StructureByteStride == 0 && b.Flags.0 & D3D12_BUFFER_SRV_FLAG_RAW.0 == 0
    };
    if typed && let Some(float) = float_of_typeless(desc.Format) {
        desc.Format = float;
        #[cfg(feature = "diagnostics")]
        crate::diag::null_views::TYPED_BUFFER_BUILDS[crate::diag::null_views::TYPELESS_AS_FLOAT].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    let element = srv_element_bytes(&desc);
    let buffer = unsafe { &mut desc.Anonymous.Buffer };
    let mut on_grid: Option<(ID3D12Resource, u64)> = None;
    if window.is_none() {
        let mut start = offset;
        if element == 0 || offset % element != 0 {
            let grid = (element > 0).then(|| shadow.on_element(address, element)).flatten();
            let Some((grid, at, bytes)) = grid else {
                if shadow.has_grids() {
                    once!(
                        offset,
                        element,
                        "buffer view: off the elements of the fed heap's copy and on no line's grid, left null"
                    );
                } else {
                    once!(offset, element, "buffer view: not on an element of its host copy, left null");
                }
                let why = match () {
                    () if element == 0 => w::REFUSED,
                    () if shadow.has_grids() => w::OFF_ELEMENT_NO_ALIAS,
                    () => w::OFF_ELEMENT,
                };
                left_null(why, false, address, len, element, buffer.FirstElement);
                null_buffer(why);
                return None;
            };
            #[cfg(feature = "diagnostics")]
            {
                use crate::diag::null_views::{TYPED_BUFFER_BUILDS, TYPED_ON_ELEMENT_ALIAS, TYPED_ON_ELEMENT_ALIAS_12};
                TYPED_BUFFER_BUILDS[TYPED_ON_ELEMENT_ALIAS].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                TYPED_BUFFER_BUILDS[TYPED_ON_ELEMENT_ALIAS_12].fetch_add(u64::from(element == 12), std::sync::atomic::Ordering::Relaxed);
            }
            start = at;
            on_grid = Some((grid, bytes));
        }
        buffer.FirstElement += start / element;
    }
    let width = on_grid.as_ref().map_or_else(|| shadow.host_shape().0, |g| g.1);
    let unit = if window.is_some() { 4 } else { element };
    buffer.NumElements = clamp_elements(buffer.FirstElement, buffer.NumElements, unit, width);
    let (first, count, stride) = (buffer.FirstElement, buffer.NumElements, buffer.StructureByteStride);
    let raw = buffer.Flags.0 & D3D12_BUFFER_SRV_FLAG_RAW.0 != 0;
    if !host_accepts_buffer_view(desc.Format, first, count, stride, raw, width) {
        REFUSED_VIEWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let why = null_code(desc.Format, first, count, raw, unit, width);
        left_null(why, false, address, len, element, first);
        null_buffer(why);
        once!(
            format = desc.Format.0,
            first,
            count,
            stride,
            raw,
            width,
            "buffer view: the host would refuse it, left null"
        );
        return None;
    }
    if !raw && stride == 0 && buffer_formats_checked() {
        let f = desc.Format.0 as u32;
        match typed_buffer_format(f, host_reads_buffers) {
            Some(made) => desc.Format = DXGI_FORMAT(made as i32),
            None => {
                REFUSED_VIEWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                left_null(w::REFUSED, false, address, len, element, first);
                null_buffer(w::REFUSED);
                once!(format = f, "buffer view: typed in a format the host reads no buffers in, left null");
                return None;
            }
        }
    }
    if desc.Shader4ComponentMapping != D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING {
        desc.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
    }
    let host = host()?;
    let on_grid = on_grid.map(|g| g.0);
    let bytes = match () {
        () if raw => 4,
        () if stride > 0 => u64::from(stride),
        () => crate::textures::resource::element(desc.Format.0 as u32).map_or(0, |e| e.0),
    };
    crate::textures::views::byte_offset::srv(&host.device, on_grid.as_ref().unwrap_or(&shadow.buffer), &desc, bytes, at);
    #[cfg(feature = "diagnostics")]
    count_view_shape(
        false,
        title_format,
        (structured.FirstElement, structured.NumElements, structured.StructureByteStride, title_raw),
        window.map(|w| w.2),
        offset,
    );
    Some((on_grid, shift))
}

fn buffer_uav(
    address: u64,
    len: u64,
    mut desc: D3D12_UNORDERED_ACCESS_VIEW_DESC,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Option<(Kept, u32)> {
    use buffer_null as w;
    let Some(shadow) = crate::memory::shadow::found(address, len) else {
        null_buffer(w::NO_COPY);
        return None;
    };
    let flags = shadow.host_shape().1;
    if flags.0 & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0 == 0 {
        once!("unordered buffer view: shaders cannot write its host copy, left null");
        null_buffer(w::NOT_WRITABLE);
        return None;
    }
    #[cfg(feature = "diagnostics")]
    let title_format = desc.Format;
    #[cfg(feature = "diagnostics")]
    let title = unsafe { desc.Anonymous.Buffer };
    let format = desc.Format;
    let buffer = unsafe { &mut desc.Anonymous.Buffer };
    let title_raw = format == DXGI_FORMAT_R32_TYPELESS && buffer.Flags.0 & D3D12_BUFFER_UAV_FLAG_RAW.0 != 0;
    let element = if buffer.StructureByteStride > 0 {
        u64::from(buffer.StructureByteStride)
    } else if buffer.Flags.0 & D3D12_BUFFER_UAV_FLAG_RAW.0 != 0 {
        4
    } else {
        crate::textures::resource::element(desc.Format.0 as u32).map_or(0, |(bytes, _)| bytes)
    };
    let offset = shadow.offset(address);
    let untyped = match () {
        () if title_raw => 4,
        () if format == DXGI_FORMAT_UNKNOWN => buffer.StructureByteStride,
        () => 0,
    };
    let window = raw_window(offset, buffer.FirstElement, buffer.NumElements, untyped);
    let shift = window.map_or_else(|| integer_marks(format), |w| w.2);
    if let Some((first, count, _)) = window {
        buffer.FirstElement = first;
        buffer.NumElements = count;
        buffer.StructureByteStride = 0;
        buffer.Flags = D3D12_BUFFER_UAV_FLAG_RAW;
    } else {
        if element == 0 || offset % element != 0 {
            once!(offset, element, "unordered buffer view: not on an element of its host copy, left null");
            left_null(w::OFF_ELEMENT, true, address, len, element, buffer.FirstElement);
            null_buffer(w::OFF_ELEMENT);
            return None;
        }
        buffer.FirstElement += offset / element;
    }
    buffer.CounterOffsetInBytes = 0;
    let width = shadow.host_shape().0;
    let unit = if window.is_some() { 4 } else { element };
    buffer.NumElements = clamp_elements(buffer.FirstElement, buffer.NumElements, unit, width);
    let (first, count, stride) = (buffer.FirstElement, buffer.NumElements, buffer.StructureByteStride);
    let raw = buffer.Flags.0 & D3D12_BUFFER_UAV_FLAG_RAW.0 != 0;
    if window.is_some() {
        desc.Format = DXGI_FORMAT_R32_TYPELESS;
    }
    if !host_accepts_buffer_view(desc.Format, first, count, stride, raw, width) {
        REFUSED_VIEWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let why = null_code(desc.Format, first, count, raw, unit, width);
        left_null(why, true, address, len, element, first);
        null_buffer(why);
        once!(
            format = desc.Format.0,
            first,
            count,
            stride,
            raw,
            width,
            "unordered buffer view: the host would refuse it, left null"
        );
        return None;
    }
    let host = host()?;
    unsafe {
        host.device
            .CreateUnorderedAccessView(&shadow.buffer, None::<&ID3D12Resource>, Some(&desc), at)
    };
    crate::diag::view_targets::record_descriptor_write(at, Some(&shadow.buffer), "as an unordered buffer view");
    #[cfg(feature = "diagnostics")]
    count_view_shape(
        true,
        title_format,
        (title.FirstElement, title.NumElements, title.StructureByteStride, title_raw),
        window.map(|w| w.2),
        offset,
    );
    Some((Some(shadow.buffer.clone()), shift))
}

pub(crate) fn in_texture(texture: &ID3D12Resource, words: &[u32; 10], at: usize, unordered: bool) -> bool {
    let d = unsafe { texture.GetDesc() };
    let mips = u32::from(d.MipLevels).max(1);
    let depth = u32::from(d.DepthOrArraySize).max(1);
    let within = |first: u32, count: u32, of: u32| first < of && (count == u32::MAX || (count > 0 && count <= of - first));
    let dimension = words[1];
    let ok = if unordered {
        let mip = words[at];
        match dimension {
            2 | 4 => mip < mips,
            3 | 5 => mip < mips && within(words[at + 1], words[at + 2], depth),
            8 => mip < mips && within(words[at + 1], words[at + 2], (depth >> mip.min(31)).max(1)),
            _ => true,
        }
    } else {
        match dimension {
            2 | 4 | 8 | 9 => within(words[at], words[at + 1], mips),
            3 | 5 => within(words[at], words[at + 1], mips) && within(words[at + 2], words[at + 3], depth),
            _ => true,
        }
    };
    if !ok {
        static NOTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if NOTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 64 {
            tracing::warn!(
                unordered,
                view = ?words,
                width = d.Width,
                height = d.Height,
                depth_or_array = d.DepthOrArraySize,
                mips = d.MipLevels,
                format = d.Format.0,
                "texture view: of a mip or slice its host texture does not have, left null"
            );
        }
    }
    ok
}

pub(crate) fn view_words<T>(desc: &T) -> [u32; 10] {
    let mut words = [0u32; 10];
    let n = std::mem::size_of::<T>().min(40);
    unsafe { std::ptr::copy_nonoverlapping(std::ptr::from_ref(desc).cast::<u8>(), words.as_mut_ptr().cast::<u8>(), n) };
    words
}

fn format_ok(texture: &ID3D12Resource, mut format: Option<&mut DXGI_FORMAT>, unordered: bool, casts: &[u32]) -> bool {
    use crate::textures::resource::{DEPTH_FORMATS, family};
    let d = unsafe { texture.GetDesc() };
    let allowed = if unordered {
        d.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0 != 0
    } else {
        d.Flags.0 & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE.0 == 0
    };
    let own = d.Format.0 as u32;
    if !allowed || DEPTH_FORMATS.iter().any(|&(typed, _)| typed == own) {
        if unordered {
            crate::textures::resource::DEPTH_UNORDERED[3].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        once!(
            unordered,
            format = own,
            flags = d.Flags.0,
            "texture view: the host does not allow it for its texture, not made"
        );
        return false;
    }
    let typeless = family(own) == own && family(own + 1) == own;
    if let Some(format) = format.as_deref_mut()
        && unordered
        && let Some(&(_, linear)) = crate::textures::resource::SRGB
            .iter()
            .find(|&&(s, _)| s == format.0 as u32)
    {
        format.0 = linear as i32;
    }
    let view = format.as_ref().map_or(0, |f| f.0 as u32);
    if view == 0 {
        return !typeless && stores(own, unordered);
    }
    if view != own && casts.contains(&view) {
        return stores(view, unordered);
    }
    if view != own && crate::textures::resource::target_format(view) == own {
        if let Some(format) = format {
            *format = d.Format;
        }
        return stores(own, unordered);
    }
    if family(view) != family(own) {
        crate::textures::views::format::add(crate::textures::views::format::N::OtherFamily, 1);
        once!(view, own, "texture view: its format is of another family than its texture's, not made");
        return false;
    }
    if let Some(format) = format
        && !typeless
    {
        #[cfg(feature = "diagnostics")]
        if view != own {
            crate::textures::views::format::same_family(own, view);
        }
        *format = d.Format;
        return stores(own, unordered);
    }
    stores(view, unordered)
}

fn typed_buffer_format(format: u32, reads: impl Fn(u32) -> bool) -> Option<u32> {
    if reads(format) {
        return Some(format);
    }
    crate::textures::resource::SRGB
        .iter()
        .find(|&&(srgb, _)| srgb == format)
        .map(|&(_, linear)| linear)
        .filter(|&linear| reads(linear))
}

fn reads_buffers(device: &ID3D12Device, format: u32) -> Option<bool> {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: DXGI_FORMAT(format as i32),
        ..Default::default()
    };
    unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32)
    }
    .ok()
    .map(|()| support.Support1.0 & D3D12_FORMAT_SUPPORT1_BUFFER.0 != 0)
}

fn host_reads_buffers(format: u32) -> bool {
    static KNOWN: Mutex<Vec<(u32, bool)>> = Mutex::new(Vec::new());
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, ok)) = known.iter().find(|(f, _)| *f == format) {
        return ok;
    }
    let ok = host().and_then(|h| reads_buffers(&h.device, format)).unwrap_or(true);
    known.push((format, ok));
    ok
}

fn buffer_formats_checked() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_BUFFER_SRV_FORMAT_CHECK").is_none_or(|v| v.to_str().map(str::trim) != Some("0"));
        tracing::info!(
            on,
            "buffer views: a typed one in a format the host reads no buffers in is made in its sRGB form's linear twin,              else left null (KELVAROQ_BUFFER_SRV_FORMAT_CHECK=0: made as the title gives it, as before)"
        );
        on
    })
}

fn typed_store(format: u32) -> bool {
    static KNOWN: Mutex<Vec<(u32, bool)>> = Mutex::new(Vec::new());
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, ok)) = known.iter().find(|(f, _)| *f == format) {
        return ok;
    }
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: DXGI_FORMAT(format as i32),
        ..Default::default()
    };
    let ok = host().is_some_and(|h| {
        unsafe {
            h.device.CheckFeatureSupport(
                D3D12_FEATURE_FORMAT_SUPPORT,
                (&raw mut support).cast(),
                size_of_val(&support) as u32,
            )
        }
        .is_ok()
            && support.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0
    });
    known.push((format, ok));
    ok
}

fn stores(format: u32, unordered: bool) -> bool {
    if !unordered || typed_store(format) {
        return true;
    }
    once!(format, "unordered texture view: in a format the host cannot store, its writes are dropped");
    false
}

fn make_twin_uav(
    twin: &ID3D12Resource,
    desc: Option<&D3D12_UNORDERED_ACCESS_VIEW_DESC>,
) -> Option<D3D12_UNORDERED_ACCESS_VIEW_DESC> {
    let d = unsafe { twin.GetDesc() };
    let mut desc = desc.cloned().unwrap_or_else(|| {
        let mut all = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        if d.DepthOrArraySize > 1 {
            all.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE2DARRAY;
            all.Anonymous.Texture2DArray = D3D12_TEX2D_ARRAY_UAV {
                ArraySize: u32::from(d.DepthOrArraySize),
                ..Default::default()
            };
        }
        all
    });
    if d.Format.0 == 60 {
        let mut plane = 0;
        match desc.ViewDimension {
            D3D12_UAV_DIMENSION_TEXTURE2D => {
                let mut view = unsafe { desc.Anonymous.Texture2D };
                plane = std::mem::take(&mut view.PlaneSlice);
                desc.Anonymous.Texture2D = view;
            }
            D3D12_UAV_DIMENSION_TEXTURE2DARRAY => {
                let mut view = unsafe { desc.Anonymous.Texture2DArray };
                plane = std::mem::take(&mut view.PlaneSlice);
                desc.Anonymous.Texture2DArray = view;
            }
            _ => {}
        }
        if plane != 1 && !matches!(desc.Format.0, 22 | 47) {
            return None;
        }
        desc.Format.0 = 62;
        return Some(desc);
    }
    desc.Format.0 = match (desc.Format.0, d.Format.0) {
        (0 | 53 | 55 | 19..=21 | 44..=46, 53) => 56,
        (0 | 39 | 40 | 19..=21 | 44..=46, 39) => 41,
        (other, _) => other,
    };
    Some(desc)
}

fn constant_view_size(size: u32) -> u32 {
    const CONSTANT_VIEW_MAX: u32 = 64 << 10;
    size.min(CONSTANT_VIEW_MAX).next_multiple_of(256)
}

pub(super) fn make(view: &View, at: D3D12_CPU_DESCRIPTOR_HANDLE) -> Option<(Kept, u32)> {
    let host = host()?;
    let device = &host.device;
    match view {
        &View::Constant(address, size) => {
            let shadow = crate::memory::shadow::find(address, u64::from(size))?;
            let gpu = shadow.gpu(address);
            if gpu % 256 != 0 {
                once!(
                    address = format_args!("{address:#x}"),
                    "constant view: not on 256 bytes on the host, not made"
                );
                return None;
            }
            let desc = D3D12_CONSTANT_BUFFER_VIEW_DESC {
                BufferLocation: gpu,
                SizeInBytes: constant_view_size(size),
            };
            unsafe { device.CreateConstantBufferView(Some(&desc), at) };
            crate::diag::view_targets::record_descriptor_write(at, Some(&shadow.buffer), "as a constant view");
            Some((Some(shadow.buffer.clone()), 0))
        }
        View::Shader(resource, desc) => {
            let resource = *resource as crate::device::object::This;
            let copy = crate::memory::alias_pool::rules::touching(crate::memory::alias_pool::rules::Touch::Read, || {
                crate::textures::resource::host_copy(resource)
            });
            if let Some(copy) = copy {
                let texture = &copy.texture;
                #[cfg(feature = "diagnostics")]
                {
                    let own = unsafe { texture.GetDesc() }.Format.0;
                    if matches!(own, 19..=22 | 44..=47) {
                        static SEEN: Mutex<Vec<(i32, Option<[u32; 10]>)>> = Mutex::new(Vec::new());
                        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
                        if seen.len() < 64 && !seen.contains(&(own, *desc)) {
                            seen.push((own, *desc));
                            tracing::debug!(
                                ?resource,
                                texture_format = own,
                                view = ?desc,
                                "shader view: of a depth-stencil texture"
                            );
                        }
                    }
                }
                let mut desc = desc.as_ref().map(decode_srv);
                if !format_ok(texture, desc.as_mut().map(|d| &mut d.Format), false, copy.casts()) {
                    return None;
                }
                if let Some(d) = &desc
                    && !in_texture(texture, &view_words(d), 4, false)
                {
                    return None;
                }
                unsafe {
                    device.CreateShaderResourceView(
                        texture,
                        desc.as_ref().map(std::ptr::from_ref),
                        at,
                    )
                };
                crate::diag::view_targets::record_descriptor_write(at, Some(texture), "as a shader view of an object");
                Some((Some(texture.clone()), 0))
            } else if let (Some((data, len)), Some(desc)) =
                (crate::textures::resource::buffer_bytes(resource), desc)
            {
                make_buffer_srv(data as u64, len, decode_srv(desc), at)
            } else {
                None
            }
        }
        View::Unordered(resource, _counter, desc) => {
            let resource = *resource as crate::device::object::This;
            let texture = crate::memory::alias_pool::rules::touching(crate::memory::alias_pool::rules::Touch::Unordered, || {
                crate::textures::resource::host_resource(resource)
            });
            let Some(texture) = texture else {
                return match (crate::textures::resource::buffer_bytes(resource), desc) {
                    (Some((data, len)), Some(desc)) => {
                        buffer_uav(data as u64, len, decode_uav(desc), at)
                    }
                    _ => None,
                };
            };
            if crate::textures::resource::depth_and_unordered(resource) {
                static NOTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                if NOTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 512 {
                    tracing::debug!(
                        ?resource,
                        view = ?desc,
                        "unordered texture view: of a depth texture"
                    );
                }
            }
            let mut desc = desc.as_ref().map(decode_uav);
            let twin = crate::textures::resource::twin_resource(resource)
                .and_then(|twin| Some((twin, make_twin_uav(twin, desc.as_ref())?)))
                .or_else(|| {
                    let twin = crate::textures::resource::twin_plane_resource(resource)?;
                    Some((twin, make_twin_uav(twin, desc.as_ref())?))
                });
            let texture = match twin {
                Some((twin, view)) => {
                    desc = Some(view);
                    twin
                }
                None => texture,
            };
            if !format_ok(texture, desc.as_mut().map(|d| &mut d.Format), true, &[]) {
                return None;
            }
            if let Some(d) = &desc
                && !in_texture(texture, &view_words(d), 2, true)
            {
                return None;
            }
            unsafe {
                device.CreateUnorderedAccessView(
                    texture,
                    None::<&ID3D12Resource>,
                    desc.as_ref().map(std::ptr::from_ref),
                    at,
                )
            };
            crate::diag::view_targets::record_descriptor_write(at, Some(texture), "as an unordered view of an object");
            Some((Some(texture.clone()), 0))
        }
        View::Sampler(words) => {
            let desc = unsafe {
                std::ptr::from_ref(words)
                    .cast::<D3D12_SAMPLER_DESC>()
                    .read_unaligned()
            };
            let desc = crate::textures::anisotropy::host_sampler(desc);
            unsafe { device.CreateSampler(&desc, at) };
            Some((None, 0))
        }
        View::ConsoleSampler(words) => {
            let desc =
                crate::textures::anisotropy::host_sampler(crate::device::sampler::console(words));
            unsafe { device.CreateSampler(&desc, at) };
            Some((None, 0))
        }
        View::Placed(unordered, resource, desc) => {
            if crate::textures::events::takes(view) {
                return build_event_view(view, at).map(|(kept, _)| (kept, 0));
            }
            if let Some(view) = resolve_placed(view, true) {
                let made = make(&view, at);
                #[cfg(feature = "diagnostics")]
                if made.is_none()
                    && let View::Shader(r, _) = view
                {
                    crate::diag::null_views::made(if crate::textures::resource::host_resource(r as crate::device::object::This).is_none() {
                        crate::diag::null_views::OBJECT_NO_HOST_TEXTURE
                    } else {
                        crate::diag::null_views::OBJECT_HOST_REJECTED
                    });
                }
                return made;
            }
            const BUFFER: u32 = 1;
            #[cfg(feature = "diagnostics")]
            if !*unordered && resource[0] != BUFFER {
                crate::diag::null_views::made(crate::diag::null_views::OBJECT_NO_RESOURCE);
            }
            if resource[0] != BUFFER {
                once!(dimension = resource[0], "unordered texture view: of a texture the title placed, not mirrored, not made");
                return None;
            }
            let (address, len) = buffer_extent(view)?;
            let words: &[u32; 10] = desc[..10].try_into().unwrap_or(&[0; 10]);
            if *unordered {
                buffer_uav(address, len, decode_uav(words), at)
            } else {
                make_buffer_srv(address, len, decode_srv(words), at)
            }
        }
    }
}

fn build_event_view(
    view: &View,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Option<(Kept, std::sync::Arc<crate::textures::events::Hosted>)> {
    build_event_view_from(at, crate::textures::events::lookup(view))
}

fn build_event_view_from(
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
    found: Result<(std::sync::Arc<crate::textures::events::Hosted>, [u32; 10]), crate::textures::events::Miss>,
) -> Option<(Kept, std::sync::Arc<crate::textures::events::Hosted>)> {
    let host = host()?;
    let (hosted, words) = match found {
        Ok(found) => found,
        Err(_miss) => {
            #[cfg(feature = "diagnostics")]
            crate::diag::null_views::made(match _miss {
                crate::textures::events::Miss::NoEntry => crate::diag::null_views::TEX_NO_TRACKER_ENTRY,
                crate::textures::events::Miss::Other => crate::diag::null_views::TEX_OTHER_DESCRIPTION,
                crate::textures::events::Miss::NoMemory => crate::diag::null_views::TEX_ADDRESS_ZERO,
                crate::textures::events::Miss::Creation => crate::diag::null_views::TEX_MIP_CREATION_VIEW,
            });
            return None;
        }
    };
    let Some(texture) = hosted.texture(crate::textures::events::Maker::Slot) else {
        #[cfg(feature = "diagnostics")]
        crate::diag::null_views::made(crate::diag::null_views::TEX_HOST_REJECTED);
        return None;
    };
    let mut desc = decode_srv(&words);
    if !format_ok(texture, Some(&mut desc.Format), false, &[]) || !in_texture(texture, &view_words(&desc), 4, false) {
        #[cfg(feature = "diagnostics")]
        crate::diag::null_views::made(crate::diag::null_views::TEX_HOST_REJECTED);
        return None;
    }
    #[cfg(feature = "diagnostics")]
    crate::diag::null_views::made(if hosted.ready() { 0 } else { crate::diag::null_views::TEX_NOT_UPLOADED });
    unsafe { host.device.CreateShaderResourceView(texture, Some(&desc), at) };
    crate::diag::view_targets::record_descriptor_write(at, Some(texture), "as a view of a placed texture");
    Some((Some(texture.clone()), hosted))
}

pub(crate) fn placed_texture(view: &View) -> Option<View> {
    resolve_placed(view, false)
}

fn resolve_placed(view: &View, making: bool) -> Option<View> {
    const BUFFER: u32 = 1;
    use crate::textures::views::format::{N, add};
    let View::Placed(false, resource, desc) = view else {
        return None;
    };
    if resource[0] == BUFFER || crate::textures::events::takes(view) {
        return None;
    }
    let address = u64::from(desc[10]) | u64::from(desc[11]) << 32;
    let words: Option<[u32; 10]> = desc[..10].try_into().ok();
    let format = if desc[0] != 0 { desc[0] } else { resource[8] };
    match crate::textures::resource::cast_at(address, resource, format) {
        Some(Ok((written, copy))) => {
            if making {
                add(N::Views, 1);
                copy.note_cast_view();
            }
            return Some(View::Shader(written as usize, words));
        }
        Some(Err(why)) if making => add(
            match why {
                crate::textures::resource::Left::Shape => N::LeftShape,
                crate::textures::resource::Left::NotCastable => N::LeftNotCastable,
            },
            1,
        ),
        _ => {}
    }
    let texture = crate::textures::resource::texture_at(address, resource)?;
    Some(View::Shader(texture as usize, words))
}

pub(crate) struct TextureUse {
    pub(crate) placed: Option<View>,
    pub(crate) side: TextureSide,
}

#[derive(Default)]
pub(crate) struct TextureSide {
    pub(crate) cast: bool,
    pub(crate) copy: Option<std::sync::Arc<crate::textures::resource::HostTexture>>,
    pub(crate) twin: Option<std::sync::Arc<crate::textures::resource::Twin>>,
    pub(crate) alias: Option<usize>,
}

impl TextureSide {
    pub(crate) fn of(view: &View, placed: bool) -> Self {
        match view {
            View::Shader(resource, _) => {
                let this = *resource as crate::device::object::This;
                let copy = crate::memory::alias_pool::rules::touching(crate::memory::alias_pool::rules::Touch::Read, || {
                    crate::textures::resource::host_side(this).map(|(copy, _)| copy)
                });
                TextureSide {
                    cast: placed && !crate::textures::resource::made_for_views(this),
                    copy,
                    twin: None,
                    alias: crate::textures::resource::alias_of(this).map(|source| source as usize),
                }
            }
            View::Unordered(resource, ..) => match crate::memory::alias_pool::rules::touching(crate::memory::alias_pool::rules::Touch::Unordered, || {
                crate::textures::resource::host_side(*resource as crate::device::object::This)
            }) {
                Some((copy, twin)) => TextureSide { copy: Some(copy), twin, ..TextureSide::default() },
                None => TextureSide::default(),
            },
            _ => TextureSide::default(),
        }
    }

    #[cfg(feature = "diagnostics")]
    fn same(&self, other: &TextureSide) -> bool {
        fn same<T>(a: &Option<std::sync::Arc<T>>, b: &Option<std::sync::Arc<T>>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        self.cast == other.cast
            && same(&self.copy, &other.copy)
            && same(&self.twin, &other.twin)
            && self.alias == other.alias
    }
}

pub(crate) fn texture_use(view: &View) -> Option<TextureUse> {
    const BUFFER: u32 = 1;
    let placed = placed_texture(view);
    let shown = placed.as_ref().unwrap_or(view);
    let texture = match shown {
        View::Shader(r, _) | View::Unordered(r, ..) => {
            *r != 0 && crate::textures::resource::buffer_bytes(*r as crate::device::object::This).is_none()
        }
        View::Placed(false, resource, _) => resource[0] != BUFFER,
        _ => false,
    };
    if !texture {
        return None;
    }
    let side = TextureSide::of(shown, placed.is_some());
    Some(TextureUse { placed, side })
}

#[cfg(feature = "diagnostics")]
pub(crate) mod texture_check {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use super::{TextureUse, View, drawstat};

    pub(crate) fn compare(view: &View, kept: &TextureUse) {
        drawstat::add(drawstat::TEXTURE_CHECK_COMPARED, 1);
        let fresh = super::texture_use(view);
        if fresh.as_ref().is_some_and(|f| f.placed == kept.placed && f.side.same(&kept.side)) {
            return;
        }
        drawstat::add(drawstat::TEXTURE_CHECK_DIFFERENT, 1);
        static WARNED: AtomicU64 = AtomicU64::new(0);
        if WARNED.fetch_add(1, Relaxed) < 16 {
            let describe = |t: Option<&TextureUse>| match t {
                Some(t) => format!(
                    "placed {:?}, cast {}, copy {:?}, twin {}, alias {:x?}",
                    t.placed,
                    t.side.cast,
                    t.side.copy.as_ref().map(std::sync::Arc::as_ptr),
                    t.side.twin.is_some(),
                    t.side.alias,
                ),
                None => "no texture".into(),
            };
            tracing::warn!(
                ?view,
                "bind path check: a staged view kept another texture than a use finds now: kept {}, found {} \
                 (the first 16 are said)",
                describe(Some(kept)),
                describe(fresh.as_ref()),
            );
        }
    }
}

fn sampler_in_views(view: &View, sampler_heap: bool, create: bool, place: &'static str) -> bool {
    if sampler_heap || create || !matches!(view, View::Sampler(_) | View::ConsoleSampler(_)) {
        return false;
    }
    static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seen = SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if seen <= 8 || seen.is_power_of_two() {
        tracing::warn!(seen, place, "host view heap: a sampler's record at a slot of views, a null view there instead");
    }
    true
}

fn view_heap_samplers_made() -> bool {
    static CREATE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CREATE.get_or_init(|| std::env::var("KELVAROQ_VIEW_HEAP_SAMPLER").is_ok_and(|v| v.trim() == "create"))
}

pub(super) fn null_for(view: &View, at: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let Some(host) = host() else { return };
    let is_buffer = |r: &usize| crate::textures::resource::buffer_bytes(*r as crate::device::object::This).is_some();
    let (buffer, dimension) = match view {
        View::Unordered(r, _, desc) => (
            is_buffer(r) || desc.is_some_and(|d| d[1] == 1),
            desc.map(|d| d[1]),
        ),
        View::Placed(true, resource, desc) => (resource[0] == 1, Some(desc[1])),
        View::Shader(r, desc) if is_buffer(r) || desc.is_some_and(|d| d[1] == 1) => {
            return null_buffer_view(at);
        }
        View::Placed(false, resource, _) if resource[0] == 1 => return null_buffer_view(at),
        View::Shader(_, Some(desc)) => return write_zero_srv(desc, at),
        View::Placed(false, _, desc) => {
            return write_zero_srv(desc[..10].try_into().unwrap_or(&[0; 10]), at);
        }
        View::Constant(..) => {
            let desc = D3D12_CONSTANT_BUFFER_VIEW_DESC::default();
            unsafe { host.device.CreateConstantBufferView(Some(&desc), at) };
            return crate::diag::view_targets::record_descriptor_write(at, None, "null");
        }
        _ => return null_view(at),
    };
    let desc = if buffer {
        D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_UINT,
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            ..Default::default()
        }
    } else {
        empty_uav_desc(dimension)
    };
    unsafe {
        host.device.CreateUnorderedAccessView(
            None::<&ID3D12Resource>,
            None::<&ID3D12Resource>,
            Some(&desc),
            at,
        )
    };
    crate::diag::view_targets::record_descriptor_write(at, None, "null");
}

fn empty_uav_desc(dimension: Option<u32>) -> D3D12_UNORDERED_ACCESS_VIEW_DESC {
    let mut desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: DXGI_FORMAT_R32_UINT,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        ..Default::default()
    };
    match dimension.map(|d| D3D12_UAV_DIMENSION(d as i32)) {
        Some(D3D12_UAV_DIMENSION_TEXTURE1D) => {
            desc.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE1D;
        }
        Some(D3D12_UAV_DIMENSION_TEXTURE1DARRAY) => {
            desc.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE1DARRAY;
            desc.Anonymous.Texture1DArray = D3D12_TEX1D_ARRAY_UAV {
                ArraySize: 1,
                ..Default::default()
            };
        }
        Some(D3D12_UAV_DIMENSION_TEXTURE2DARRAY) => {
            desc.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE2DARRAY;
            desc.Anonymous.Texture2DArray = D3D12_TEX2D_ARRAY_UAV {
                ArraySize: 1,
                ..Default::default()
            };
        }
        Some(D3D12_UAV_DIMENSION_TEXTURE3D) => {
            desc.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE3D;
            desc.Anonymous.Texture3D = D3D12_TEX3D_UAV {
                WSize: u32::MAX,
                ..Default::default()
            };
        }
        _ => {}
    }
    desc
}

fn null_buffer_view(at: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let Some(host) = host() else { return };
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_SRV {
                NumElements: 1,
                Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                ..Default::default()
            },
        },
    };
    unsafe {
        host.device
            .CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), at)
    };
    crate::diag::view_targets::record_descriptor_write(at, None, "null");
}

fn write_zero_srv(words: &[u32; 10], at: D3D12_CPU_DESCRIPTOR_HANDLE) {
    const TEXTURE_DIMENSIONS: std::ops::RangeInclusive<u32> = 2..=10;
    if !TEXTURE_DIMENSIONS.contains(&words[1]) {
        return null_view(at);
    }
    let Some(host) = host() else { return };
    let mut w = [0u32; 10];
    w[1] = words[1];
    match words[1] {
        6 => {}
        7 => w[5] = 1,
        3 | 5 | 10 => (w[5], w[7]) = (1, 1),
        _ => w[5] = 1,
    }
    let mut desc = decode_srv(&w);
    desc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    desc.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
    unsafe {
        host.device
            .CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), at)
    };
    crate::diag::view_targets::record_descriptor_write(at, None, "null");
}

pub(super) fn null_view(at: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let Some(host) = host() else { return };
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MipLevels: 1,
                ..Default::default()
            },
        },
    };
    unsafe {
        host.device
            .CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), at)
    };
    crate::diag::view_targets::record_descriptor_write(at, None, "null");
}
