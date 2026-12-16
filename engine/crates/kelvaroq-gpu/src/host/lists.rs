// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use super::deferred::Deferred;
use super::scratch::{ListScratch, recycle_blocks};
use super::states::TEXTURE_WRITE_MASK;
#[cfg(feature = "diagnostics")]
use super::submit::timing;
#[cfg(feature = "diagnostics")]
use super::video_memory::private_bytes;

pub(in crate::host) mod finish;
mod kept_lately;
mod markers;
pub(in crate::host) mod touched;
mod used_lately;

use kept_lately::keep_lately;
pub(super) use markers::MarkerNotes;

pub(crate) fn issue_id() -> u64 {
    static ID_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    ID_COUNTER.fetch_add(1, Ordering::Relaxed)
}

pub(crate) static ALIVE: [std::sync::atomic::AtomicU64; 8] = [const { std::sync::atomic::AtomicU64::new(0) }; 8];

pub(crate) static LISTS: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

const HOLD_CACHE_SLOTS: usize = 8;

pub(crate) struct HostList {
    pub(crate) hair_trace: crate::diag::hair_trace::ListTrace,
    pub(crate) list: super::compute_queue::Recording<ID3D12GraphicsCommandList>,
    pub(crate) list7: super::compute_queue::Recording<ID3D12GraphicsCommandList7>,
    pub(super) deferred: Mutex<Deferred>,
    held_lately: [std::sync::atomic::AtomicUsize; HOLD_CACHE_SLOTS],
    pub(super) scratch: Mutex<ListScratch>,
    pub(super) named: Mutex<FastMap<usize, ListTexture>>,
    used_lately: used_lately::UsedLately,
    entries: Mutex<Vec<(std::sync::Arc<crate::textures::resource::HostTexture>, [u32; 6], u32)>>,
    starts: Mutex<Vec<(std::sync::Arc<crate::textures::resource::HostTexture>, [u32; 6], u32, u32)>>,
    away: Mutex<Vec<(std::sync::Arc<crate::textures::resource::HostTexture>, u32)>>,
    pub(super) twins: Mutex<FastMap<usize, std::sync::Arc<crate::textures::resource::Twin>>>,
    pub(super) twin_proofs: Mutex<crate::submission::barriers::twin_scope::Proofs>,
    pub(super) pass_state: std::sync::atomic::AtomicBool,
    close_failed: std::sync::atomic::AtomicBool,
    uses_changed: std::sync::atomic::AtomicU64,
    texture_writes: std::sync::atomic::AtomicU64,
    behind: OnceLock<Option<ID3D12GraphicsCommandList>>,
    leases: Mutex<[Option<crate::submission::allocators::Lease>; 2]>,
    pub(super) pipelines: Mutex<PipelineNames>,
    pipelines_lately: kept_lately::KeptLately,
    pub(super) budget: OnceLock<Option<(ID3D12Resource, usize)>>,
    pub(super) card_budget: OnceLock<Option<ID3D12Resource>>,
    pub(super) indirect_args: Mutex<Option<(ID3D12Resource, u64)>>,
    pub(super) card_constants: Mutex<Option<(ID3D12Resource, u64, bool)>>,
    pub(super) card_reads: Mutex<Vec<(usize, usize, usize)>>,
    pub(super) copied_into: Mutex<Vec<usize>>,
    pub(super) structures: Mutex<super::structure_access::StructureAccess>,
    repeat: std::sync::atomic::AtomicU8,
    pub(super) card_declared: Mutex<Vec<(std::sync::Arc<crate::memory::shadow::Shadow>, usize, usize)>>,
    pub(super) card_closed: Mutex<Vec<(std::sync::Arc<crate::memory::shadow::Shadow>, usize, usize, std::sync::Arc<crate::memory::shadow::Shadow>)>>,
    id: std::sync::atomic::AtomicU64,
    fixed_key: std::sync::atomic::AtomicU64,
    pub(super) refresh_epoch: std::sync::atomic::AtomicU64,
    pub(super) title_writes: std::sync::atomic::AtomicU64,
    heap_pass_due: std::sync::atomic::AtomicU64,
    heap_pass_relied: std::sync::atomic::AtomicU64,
    heap_pass_ran: std::sync::atomic::AtomicU64,
    gather_recovery: std::sync::atomic::AtomicBool,
    arc_units: std::sync::atomic::AtomicU64,
    touched: std::sync::atomic::AtomicU16,
    _alive: LiveListGuard,
    queries: crate::submission::query::OnList,
    pub(crate) zones: crate::diag::card_time::ListTiming,
    pub(crate) markers: crate::diag::gpu_markers::ListMarkers,
    pub(super) notes: Mutex<MarkerNotes>,
    pub(crate) mesh_trace: Option<std::sync::Arc<super::mesh_lifetime::Trace>>,
    #[cfg(feature = "diagnostics")]
    stamps: OnceLock<Option<(ID3D12QueryHeap, ID3D12Resource)>>,
    #[cfg(feature = "diagnostics")]
    barrier_marks: Mutex<crate::submission::barriers::Marks>,
}

pub(super) type Prelude = (ID3D12CommandAllocator, ID3D12GraphicsCommandList);

const LEASE_OWN: usize = 0;
const LEASE_READBACK: usize = 1;

#[cfg(feature = "diagnostics")]
pub(crate) const STAMPS: u32 = 4096;

#[derive(Clone, Copy, Default)]
pub(crate) struct Repeat {
    pub(crate) syncs: bool,
    pub(crate) again: bool,
    pub(crate) worked: bool,
}

pub(super) struct ListTexture {
    _copy: std::sync::Arc<crate::textures::resource::HostTexture>,
    last: u32,
    seen: u32,
    pub(super) write: bool,
}

impl ListTexture {
    pub(super) fn of(copy: &std::sync::Arc<crate::textures::resource::HostTexture>) -> ListTexture {
        ListTexture { _copy: copy.clone(), last: 0, seen: 0, write: false }
    }
}

struct LiveListGuard {
    fresh: std::sync::atomic::AtomicBool,
}

impl LiveListGuard {
    fn new() -> LiveListGuard {
        ALIVE[0].fetch_add(1, Ordering::Relaxed);
        LISTS[3].fetch_add(1, Ordering::Relaxed);
        LiveListGuard {
            fresh: std::sync::atomic::AtomicBool::new(true),
        }
    }

    fn used(&self) {
        if self.fresh.swap(false, Ordering::Relaxed) {
            LISTS[3].fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl Drop for LiveListGuard {
    fn drop(&mut self) {
        ALIVE[0].fetch_sub(1, Ordering::Relaxed);
        self.used();
    }
}

pub(crate) const REUSE_CAP_BYTES: usize = 256 << 10;

pub(crate) type KeyHashBuilder = std::hash::BuildHasherDefault<crate::submission::descriptor::stage::KeyHasher>;
pub(crate) type FastMap<K, V> = std::collections::HashMap<K, V, KeyHashBuilder>;
pub(crate) type FastSet<K> = std::collections::HashSet<K, KeyHashBuilder>;

#[derive(Default)]
pub(crate) struct PipelineNames {
    seen: FastSet<usize>,
    names: std::collections::BTreeSet<String>,
    spare: Vec<String>,
}

const SPARE_NAMES: usize = 64;

impl PipelineNames {
    fn add(&mut self, pso: usize, name: &str) {
        if pso != 0 && !self.seen.insert(pso) {
            return;
        }
        if !self.names.contains(name) {
            let owned = match self.spare.pop() {
                Some(mut kept) => {
                    kept.clear();
                    kept.push_str(name);
                    kept
                }
                None => name.to_owned(),
            };
            self.names.insert(owned);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.clear_keeping(crate::room::keep_room());
    }

    fn clear_keeping(&mut self, keep: bool) {
        self.seen.reuse();
        if keep && !self.names.is_empty() {
            let room = SPARE_NAMES.saturating_sub(self.spare.len());
            let names = std::mem::take(&mut self.names);
            self.spare.extend(names.into_iter().take(room));
        } else {
            self.names.clear();
        }
    }
}

impl std::ops::Deref for PipelineNames {
    type Target = std::collections::BTreeSet<String>;

    fn deref(&self) -> &Self::Target {
        &self.names
    }
}

impl std::fmt::Debug for PipelineNames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.names.fmt(f)
    }
}

pub(crate) fn record_lean() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_RECORD_LEAN").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "recording: a pipeline a list already binds is found by its object, with no name compared or copied              (KELVAROQ_RECORD_LEAN=0: by its name, as before)"
        );
        on
    })
}

pub(crate) trait Reuse {
    fn reuse(&mut self);
}

impl<T> Reuse for Vec<T> {
    fn reuse(&mut self) {
        if self.capacity().saturating_mul(std::mem::size_of::<T>()) > REUSE_CAP_BYTES {
            *self = Vec::new();
        } else {
            self.clear();
        }
    }
}

impl<K, V, S: Default> Reuse for std::collections::HashMap<K, V, S> {
    fn reuse(&mut self) {
        if self.capacity().saturating_mul(std::mem::size_of::<(K, V)>()) > REUSE_CAP_BYTES {
            *self = Self::default();
        } else {
            self.clear();
        }
    }
}

impl<K, S: Default> Reuse for std::collections::HashSet<K, S> {
    fn reuse(&mut self) {
        if self.capacity().saturating_mul(std::mem::size_of::<K>()) > REUSE_CAP_BYTES {
            *self = Self::default();
        } else {
            self.clear();
        }
    }
}

impl Host {
    #[track_caller]
    pub(crate) fn new_list(&self) -> windows::core::Result<HostList> {
        self.create_host_list(true)
    }

    #[track_caller]
    pub(crate) fn new_closed_list(&self) -> windows::core::Result<HostList> {
        self.create_host_list(false)
    }

    #[track_caller]
    fn create_host_list(&self, open: bool) -> windows::core::Result<HostList> {
        crate::diag::objects_made::at("host list", 0);
        #[cfg(feature = "diagnostics")]
        let started = std::time::Instant::now();
        #[cfg(feature = "diagnostics")]
        let before = private_bytes();
        let list = self.build_host_list(open);
        LISTS[0].fetch_add(1, Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        LISTS[2].fetch_add(private_bytes().wrapping_sub(before), Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        {
            use crate::diag::copy_counts::{C, add};
            add(C::HostLists, 1);
            add(C::HostListNs, started.elapsed().as_nanos() as u64);
        }
        list
    }

    #[track_caller]
    pub(super) fn own_pair(&self) -> Option<Prelude> {
        crate::diag::objects_made::at("allocator and list", 0);
        let made: windows::core::Result<Prelude> = unsafe {
            (|| {
                let allocator: ID3D12CommandAllocator =
                    self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                let list: ID3D12GraphicsCommandList =
                    self.device
                        .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                list.Close()?;
                Ok((allocator, list))
            })()
        };
        match made {
            Ok(pair) => Some(pair),
            Err(e) => {
                tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "copies in the card's memory: no allocator and list");
                None
            }
        }
    }

    #[track_caller]
    pub(super) fn closed_list(&self, kind: usize) -> Option<ID3D12GraphicsCommandList> {
        crate::diag::objects_made::at(if kind == crate::submission::allocators::COPY { "copy list" } else { "list" }, 0);
        match crate::submission::allocators::closed_list(kind, &self.device) {
            Ok(list) => Some(list),
            Err(e) => {
                tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "host lists: no list of our own");
                None
            }
        }
    }

    #[track_caller]
    pub(super) fn behind_list(&self) -> Option<ID3D12GraphicsCommandList> {
        LISTS[1].fetch_add(1, Ordering::Relaxed);
        self.closed_list(crate::submission::allocators::DIRECT)
    }

    fn build_host_list(&self, open: bool) -> windows::core::Result<HostList> {
        let _zone = kelvaroq_tracy::zone!("host list made");
        let (lease, list) = if open {
            let (lease, list) = crate::submission::allocators::create(crate::submission::allocators::DIRECT, &self.device)?;
            (Some(lease), list)
        } else {
            (None, crate::submission::allocators::closed_list(crate::submission::allocators::DIRECT, &self.device)?)
        };
        {
            #[cfg(feature = "diagnostics")]
            crate::passes::watch(&list);
            let list7 = list.cast::<ID3D12GraphicsCommandList7>()?;
            let (list, list7) = super::compute_queue::Recording::pair(list, list7, self.compute_queue.as_ref().map(|_| &self.device));
            let built = HostList {
                hair_trace: Default::default(),
                list,
                list7,
                deferred: Mutex::default(),
                held_lately: Default::default(),
                scratch: Mutex::default(),
                named: Mutex::default(),
                used_lately: Default::default(),
                entries: Mutex::default(),
                starts: Mutex::default(),
                away: Mutex::default(),
                twins: Mutex::default(),
                twin_proofs: Mutex::default(),
                pass_state: std::sync::atomic::AtomicBool::new(false),
                close_failed: std::sync::atomic::AtomicBool::new(false),
                uses_changed: std::sync::atomic::AtomicU64::new(0),
                texture_writes: std::sync::atomic::AtomicU64::new(0),
                behind: OnceLock::new(),
                leases: Mutex::new([lease, None]),
                pipelines: Mutex::default(),
                pipelines_lately: kept_lately::KeptLately::default(),
                budget: OnceLock::new(),
                card_budget: OnceLock::new(),
                indirect_args: Mutex::default(),
                card_constants: Mutex::default(),
                card_reads: Mutex::default(),
                copied_into: Mutex::default(),
                structures: Mutex::default(),
                repeat: std::sync::atomic::AtomicU8::new(0),
                card_declared: Mutex::default(),
                card_closed: Mutex::default(),
                id: std::sync::atomic::AtomicU64::new(issue_id()),
                fixed_key: std::sync::atomic::AtomicU64::new(issue_id()),
                refresh_epoch: std::sync::atomic::AtomicU64::new(0),
                title_writes: std::sync::atomic::AtomicU64::new(0),
                heap_pass_due: std::sync::atomic::AtomicU64::new(0),
                heap_pass_relied: std::sync::atomic::AtomicU64::new(0),
                heap_pass_ran: std::sync::atomic::AtomicU64::new(0),
                gather_recovery: std::sync::atomic::AtomicBool::new(false),
                arc_units: std::sync::atomic::AtomicU64::new(0),
                touched: std::sync::atomic::AtomicU16::new(0),
                _alive: LiveListGuard::new(),
                queries: crate::submission::query::OnList::default(),
                zones: crate::diag::card_time::ListTiming::default(),
                markers: crate::diag::gpu_markers::ListMarkers::default(),
                notes: Mutex::default(),
                mesh_trace: super::mesh_lifetime::enabled(self).then(Default::default),
                #[cfg(feature = "diagnostics")]
                stamps: OnceLock::new(),
                #[cfg(feature = "diagnostics")]
                barrier_marks: Mutex::default(),
            };
            if open {
                built.markers_opened();
            }
            Ok(built)
        }
    }
}

impl HostList {
    #[cfg(feature = "diagnostics")]
    fn stamps(&self) -> Option<&(ID3D12QueryHeap, ID3D12Resource)> {
        if !timing() {
            return None;
        }
        self.stamps
            .get_or_init(|| {
                let device = &host()?.device;
                let mut heap: Option<ID3D12QueryHeap> = None;
                let mut back: Option<ID3D12Resource> = None;
                let readback = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: u64::from(STAMPS) * 8,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                };
                unsafe {
                    device
                        .CreateQueryHeap(
                            &D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: STAMPS, NodeMask: 0 },
                            &mut heap,
                        )
                        .ok()?;
                    device
                        .CreateCommittedResource(
                            &readback,
                            D3D12_HEAP_FLAG_NONE,
                            &desc,
                            D3D12_RESOURCE_STATE_COPY_DEST,
                            None,
                            &mut back,
                        )
                        .ok()?;
                }
                crate::memory::host_pools::committed(Pool::Diagnostics, &readback, back.as_ref()?);
                Some((heap?, back?))
            })
            .as_ref()
    }

    #[cfg(feature = "diagnostics")]
    pub(super) fn slowest(&self, frequency: u64, n: usize) -> Vec<(f64, String)> {
        let notes = self.notes.lock().unwrap_or_else(|e| e.into_inner());
        let (Some((_, back)), count) = (self.stamps(), notes.len().min(STAMPS as usize - 1)) else {
            return Vec::new();
        };
        let mut data = std::ptr::null_mut();
        let range = D3D12_RANGE { Begin: 0, End: (count + 1) * 8 };
        let stamps: Vec<u64> = unsafe {
            if back.Map(0, Some(&range), Some(&mut data)).is_err() {
                return Vec::new();
            }
            let s = std::slice::from_raw_parts(data.cast::<u64>(), count + 1).to_vec();
            back.Unmap(0, None);
            s
        };
        let mut times: Vec<(f64, String)> = (0..count)
            .map(|i| {
                let ticks = stamps[i + 1].saturating_sub(stamps[i]);
                let full = &notes[i].0;
                let mut text: String = full.chars().take(300).collect();
                if text.len() < full.len()
                    && let Some(at) = full.rfind(" {mem ")
                {
                    text.push_str(&full[at..]);
                }
                (ticks as f64 * 1e3 / frequency.max(1) as f64, text)
            })
            .collect();
        times.sort_by(|a, b| b.0.total_cmp(&a.0));
        times.truncate(n);
        times
    }

    pub(crate) fn close(&self) {
        if let Err(refusal) = self.close_with(|| self.list.close()) {
            fail(format_args!("{refusal}"));
        }
    }

    fn close_with(
        &self,
        close: impl FnOnce() -> windows::core::Result<()>,
    ) -> Result<(), finish::Refusal> {
        if let Some(trace) = &self.list.finish {
            trace.epilogue();
        }
        self.list.park_mesh();
        crate::submission::query::close(self);
        self.card_budget_out();
        self.deferred().at_close.run(true);
        self.rest_owned_textures();
        crate::diag::card_time::close(self);
        #[cfg(feature = "diagnostics")]
        if let Some((heap, back)) = self.stamps() {
            let count = (self.notes.lock().unwrap_or_else(|e| e.into_inner()).len() as u32).min(STAMPS - 1);
            unsafe {
                self.list.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, count);
                self.list.ResolveQueryData(heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, count + 1, back, 0);
            }
        }
        if crate::diag::gpu_markers::on() {
            self.markers.closing(&self.list7);
        }
        let closer = self.leases.lock().unwrap_or_else(|e| e.into_inner())[LEASE_OWN]
            .as_ref()
            .map(|lease| Box::new(lease.closer()) as Box<dyn FnOnce() + Send>);
        if self.list.close_deferred(closer) {
            return Ok(());
        }
        if let Err(e) = close() {
            if !super::close_refused(&e, "a host command list") {
                return Err(finish::Refusal::new(self, e));
            }
            self.close_failed.store(true, Ordering::Relaxed);
        }
        self.closed_side(LEASE_OWN);
        Ok(())
    }

    pub(crate) fn given_up(&self) -> bool {
        self.close_failed.load(Ordering::Relaxed) || self.list.deferred_close_failed()
    }

    pub(super) fn waiting_commands(&self) -> usize {
        self.list.waiting_commands()
    }

    pub(super) fn help_recording(&self) {
        self.list.help();
    }

    pub(super) fn join_recording(&self) {
        if self.list.join() { self.closed_side(LEASE_OWN); }
    }

    pub(crate) fn reset(&self) {
        #[cfg(feature = "diagnostics")]
        let started = std::time::Instant::now();
        self.clear(false);
        self.open();
        #[cfg(feature = "diagnostics")]
        crate::diag::copy_counts::add(crate::diag::copy_counts::C::ResetNs, started.elapsed().as_nanos() as u64);
    }

    pub(crate) fn open(&self) {
        self.list.settle();
        self.arc_units.store(0, Ordering::Relaxed);
        self.fixed_state_lost();
        if let Err(e) = self.open_side(LEASE_OWN, self.list.lifecycle()) {
            fail(format_args!("a host command list did not reset ({e})"));
        }
        self.markers_opened();
    }

    pub(crate) fn add_arc_units(&self, units: u64) -> u64 {
        self.arc_units.fetch_add(units, Ordering::Relaxed) + units
    }

    pub(crate) fn arc_units(&self) -> u64 {
        self.arc_units.load(Ordering::Relaxed)
    }

    pub(crate) fn release(&self) {
        self.clear(true);
        *self.leases.lock().unwrap_or_else(|e| e.into_inner()) = [None, None];
    }

    pub(crate) fn released(&self) -> bool {
        self.leases.lock().unwrap_or_else(|e| e.into_inner())[LEASE_OWN].is_none()
    }

    pub(super) fn open_side(&self, side: usize, list: &ID3D12GraphicsCommandList) -> windows::core::Result<()> {
        let mut leases = self.leases.lock().unwrap_or_else(|e| e.into_inner());
        leases[side] = None;
        let lease = crate::diag::submit_zones::time_engine_call(|| crate::submission::allocators::open(crate::submission::allocators::DIRECT, list))?;
        leases[side] = Some(lease);
        Ok(())
    }

    fn markers_opened(&self) {
        if crate::diag::gpu_markers::on() {
            self.markers.opened(&self.list7);
        } else {
            self.markers.cleared();
        }
    }

    pub(super) fn closed_side(&self, side: usize) {
        if let Some(lease) = &self.leases.lock().unwrap_or_else(|e| e.into_inner())[side] {
            lease.closed();
        }
    }

    pub(in crate::host) fn touch(&self, bits: u16) {
        touched::mark(&self.touched, bits);
    }

    #[cfg(test)]
    pub(in crate::host) fn touch_lock<'a, T>(
        &'a self,
        bits: u16,
        field: &'a Mutex<T>,
    ) -> std::sync::MutexGuard<'a, T> {
        self.touch(bits);
        touched::lock(field)
    }

    pub(in crate::host) fn may_hold(&self, bit: u16) -> bool {
        !touched::lean().mask || self.touched.load(Ordering::Relaxed) & bit != 0
    }

    fn clear(&self, recycled: bool) {
        let [marked, emptied] = self.clear_with(touched::lean().mask);
        touched::count(recycled, marked, emptied);
    }

    fn clear_with(&self, lean: bool) -> [u16; 2] {
        if let Some(trace) = super::batch_lifetime::active() {
            trace.clearing(self.id());
        }
        self.list.clear();
        self.close_failed.store(false, Ordering::Relaxed);
        self._alive.used();
        self.id.store(issue_id(), Ordering::Relaxed);
        self.hair_trace.reset();
        self.heap_pass_due.store(0, Ordering::Relaxed);
        self.heap_pass_relied.store(0, Ordering::Relaxed);
        self.heap_pass_ran.store(0, Ordering::Relaxed);
        self.gather_recovery.store(false, Ordering::Relaxed);
        let marked = self.touched.swap(0, Ordering::Relaxed);
        let empty = touched::to_empty(marked, lean);
        {
            let mut deferred = self.deferred();
            let wipe = !lean || !deferred.copies_held.is_empty();
            deferred.clear();
            if wipe {
                for held in &self.held_lately {
                    held.store(0, Ordering::Relaxed);
                }
            }
        }
        #[cfg(feature = "diagnostics")]
        crate::diag::texture_faults::reset(std::ptr::from_ref(self) as usize);
        crate::submission::query::reset(self);
        self.zones.reset();
        if empty & touched::NAMED != 0 {
            touched::lock(&self.named).clear();
            self.used_lately.forget();
        }
        if empty & touched::ENTRIES != 0 {
            touched::lock(&self.entries).clear();
        }
        if empty & touched::STARTS != 0 {
            touched::lock(&self.starts).clear();
        }
        if empty & touched::AWAY != 0 {
            touched::lock(&self.away).clear();
        }
        if empty & touched::TWINS != 0 {
            touched::lock(&self.twins).clear();
        }
        self.pass_state.store(false, Ordering::Relaxed);
        if empty & touched::PIPELINES != 0 {
            touched::lock(&self.pipelines).clear();
        }
        if empty & touched::CARD_READS != 0 {
            touched::lock(&self.card_reads).clear();
        }
        if empty & touched::COPIED_INTO != 0 {
            touched::lock(&self.copied_into).clear();
        }
        if empty & touched::STRUCTURES != 0 {
            self.structures().clear();
        }
        self.repeat.store(0, Ordering::Relaxed);
        if empty & touched::CARD_CONSTANTS != 0
            && let Some(c) = touched::lock(&self.card_constants).as_mut()
        {
            (c.1, c.2) = (0, false);
        }
        if empty & touched::NOTES != 0 {
            touched::lock(&self.notes).clear();
        }
        if let Some(trace) = &self.mesh_trace {
            trace.clear();
        }
        if empty & touched::SCRATCH != 0 {
            let mut scratch = touched::lock(&self.scratch);
            (scratch.current, scratch.used) = (0, 0);
            recycle_blocks(std::mem::take(&mut scratch.chunks));
        }
        [marked, empty]
    }

    #[cfg_attr(feature = "diagnostics", track_caller)]
    pub(crate) fn uses(&self, resource: crate::device::object::This, copy: &std::sync::Arc<crate::textures::resource::HostTexture>, wanted: u32) -> bool {
        let legal = legal_for(copy.flags(), wanted);
        let address = std::sync::Arc::as_ptr(copy) as usize;
        let cacheable = copy.rest().is_none() && !crate::memory::copy_back::writes(legal);
        if cacheable && self.used_lately.holds(address, wanted) {
            return false;
        }
        if copy.rest().is_some() {
            self.own_use(copy, wanted);
        }
        if crate::memory::copy_back::writes(legal) {
            self.deferred().wrote.entry(resource as usize).or_insert_with(|| copy.clone());
            #[cfg(feature = "diagnostics")]
            copy.note_list_write();
        }
        let write = wanted & TEXTURE_WRITE_MASK != 0;
        if write && let Some(trace) = &copy.hair_trace {
            trace.write_use(self.id());
        }
        let class = use_class(wanted);
        let (before, _new) = {
            self.touch(touched::NAMED);
            let mut named = self.named.lock().unwrap_or_else(|e| e.into_inner());
            let n = named.entry(address).or_insert_with(|| ListTexture::of(copy));
            let noted = used_lately::note_use(&mut n.last, &mut n.seen, &mut n.write, wanted, write, class);
            self.used_lately.note(address, wanted, cacheable);
            noted
        };
        #[cfg(feature = "diagnostics")]
        if _new && copy.rest().is_none() {
            const UNORDERED_ACCESS: u32 = 0x8;
            let needed = if wanted == UNORDERED_ACCESS { wanted } else { legal };
            crate::submission::barriers::used(self, resource as usize, needed, std::panic::Location::caller());
        }
        if before == class {
            return false;
        }
        self.uses_changed.fetch_add(1, Ordering::Relaxed);
        if write && before != 0 {
            self.texture_writes.fetch_add(1, Ordering::Relaxed);
        }
        true
    }

    pub(crate) fn texture_writes(&self) -> u64 {
        self.texture_writes.load(Ordering::Relaxed)
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn last_use(&self, copy: &std::sync::Arc<crate::textures::resource::HostTexture>) -> Option<u32> {
        let named = self.named.lock().unwrap_or_else(|e| e.into_inner());
        named.get(&(std::sync::Arc::as_ptr(copy) as usize)).map(|n| n.last).filter(|&last| last != 0)
    }

    pub(crate) fn uses_key(&self) -> (u64, u64) {
        (self.id(), self.uses_changed.load(Ordering::Relaxed))
    }

    pub(crate) fn stated(&self, copy: &std::sync::Arc<crate::textures::resource::HostTexture>, sub: [u32; 6], layout: u32, written: bool) {
        self.touch(touched::NAMED | touched::ENTRIES);
        {
            let mut named = self.named.lock().unwrap_or_else(|e| e.into_inner());
            named.entry(std::sync::Arc::as_ptr(copy) as usize).or_insert_with(|| ListTexture::of(copy)).write |= written;
        }
        self.entries.lock().unwrap_or_else(|e| e.into_inner()).push((copy.clone(), sub, layout));
    }

    pub(crate) fn layout_here(&self, copy: &std::sync::Arc<crate::textures::resource::HostTexture>, index: u32) -> u32 {
        let shape = copy.shape();
        let submitted = copy
            .layouts()
            .into_iter()
            .find(|&(sub, _)| range_names(sub, shape, index))
            .map_or(crate::submission::barriers::LAYOUT_COMMON, |(_, layout)| layout);
        if !self.may_hold(touched::ENTRIES) {
            return submitted;
        }
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let own = entries.iter().filter(|(c, _, _)| std::sync::Arc::ptr_eq(c, copy)).map(|&(_, sub, layout)| (sub, layout));
        layout_after(submitted, own, shape, index)
    }

    pub(crate) fn stated_of(&self, copy: &std::sync::Arc<crate::textures::resource::HostTexture>) -> Vec<([u32; 6], u32)> {
        if !self.may_hold(touched::ENTRIES) {
            return Vec::new();
        }
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.iter().filter(|(c, _, _)| std::sync::Arc::ptr_eq(c, copy)).map(|&(_, sub, layout)| (sub, layout)).collect()
    }

    pub(crate) fn used(&self, copy: &std::sync::Arc<crate::textures::resource::HostTexture>) -> bool {
        let named = self.named.lock().unwrap_or_else(|e| e.into_inner());
        named.get(&(std::sync::Arc::as_ptr(copy) as usize)).is_some_and(|n| n.last != 0)
    }

    pub(crate) fn written(&self, copy: &std::sync::Arc<crate::textures::resource::HostTexture>) -> bool {
        let named = self.named.lock().unwrap_or_else(|e| e.into_inner());
        named.get(&(std::sync::Arc::as_ptr(copy) as usize)).is_some_and(|n| n.write)
    }

    pub(crate) fn kept_from_start(
        &self,
        copy: &std::sync::Arc<crate::textures::resource::HostTexture>,
        sub: [u32; 6],
        layout: u32,
        flags: u32,
    ) {
        self.touch(touched::STARTS);
        self.starts.lock().unwrap_or_else(|e| e.into_inner()).push((copy.clone(), sub, layout, flags));
    }

    pub(super) fn starts(&self) -> Vec<(std::sync::Arc<crate::textures::resource::HostTexture>, [u32; 6], u32, u32)> {
        if !self.may_hold(touched::STARTS) {
            return Vec::new();
        }
        self.starts.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(super) fn layouts_submitted(&self) {
        if !self.may_hold(touched::ENTRIES) {
            return;
        }
        for (copy, sub, layout) in self.entries.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            copy.stated(*sub, *layout);
        }
    }

    pub(super) fn own_use(&self, copy: &std::sync::Arc<crate::textures::resource::HostTexture>, wanted: u32) {
        let Some(rest) = copy.rest() else { return };
        let wanted = legal_for(copy.flags(), wanted);
        let to = if wanted & !rest == 0 { rest } else { wanted };
        let from = {
            self.touch(touched::AWAY);
            let mut away = self.away.lock().unwrap_or_else(|e| e.into_inner());
            let at = away.iter().position(|(c, _)| std::sync::Arc::ptr_eq(c, copy));
            let from = at.map_or(rest, |at| away[at].1);
            match at {
                _ if from == to => return,
                Some(at) if to == rest => drop(away.swap_remove(at)),
                Some(at) => away[at].1 = to,
                None => away.push((copy.clone(), to)),
            }
            from
        };
        self.list.transition(&copy.texture, D3D12_RESOURCE_STATES(from as i32), D3D12_RESOURCE_STATES(to as i32));
    }

    fn rest_owned_textures(&self) {
        let away = if self.may_hold(touched::AWAY) {
            std::mem::take(&mut *touched::lock(&self.away))
        } else {
            Vec::new()
        };
        let barriers: Vec<D3D12_RESOURCE_BARRIER> = away
            .iter()
            .filter_map(|(copy, state)| {
                let rest = copy.rest()?;
                Some(transition(&copy.texture, D3D12_RESOURCE_STATES(*state as i32), D3D12_RESOURCE_STATES(rest as i32)))
            })
            .collect();
        if let Some(trace) = &self.list.finish {
            trace.restoring(away.len(), barriers.len());
        }
        self.list.resource_barriers(&barriers);
    }

    pub(crate) fn mark(&self, repeat: Repeat) {
        let bits = u8::from(repeat.syncs) | (u8::from(repeat.again) << 1) | (u8::from(repeat.worked) << 2);
        self.repeat.store(bits, Ordering::Relaxed);
    }

    pub(super) fn repeat(&self) -> Repeat {
        let bits = self.repeat.load(Ordering::Relaxed);
        Repeat { syncs: bits & 1 != 0, again: bits & 2 != 0, worked: bits & 4 != 0 }
    }

    pub(crate) fn untouched(&self) -> bool {
        {
            let deferred = self.deferred();
            if !(deferred.copies.is_empty()
                && deferred.uploads.is_empty()
                && deferred.kept.is_empty()
                && deferred.copies_held.is_empty()
                && deferred.held.is_empty()
                && deferred.textures.is_empty()
                && deferred.indexed.is_none()
                && deferred.writes.is_empty()
                && deferred.backs.is_empty()
                && deferred.at_close.is_empty())
            {
                return false;
            }
        }
        !self.may_hold(touched::NAMED) || touched::lock(&self.named).is_empty()
    }

    pub(super) fn facts(&self) -> super::list_census::Facts {
        super::list_census::Facts {
            work: self.list.work_bits(),
            traces: !self.untouched(),
            ends_at_write: self.ends_at_write(),
            pipeline: !self.pipelines.lock().unwrap_or_else(|e| e.into_inner()).is_empty(),
        }
    }

    pub(crate) fn used_pipeline(&self, name: &str) {
        self.touch(touched::PIPELINES);
        self.pipelines.lock().unwrap_or_else(|e| e.into_inner()).add(0, name);
    }

    pub(crate) fn used_pipeline_state(&self, pso: usize, name: &str) {
        let pso = if record_lean() { pso } else { 0 };
        self.touch(touched::PIPELINES);
        self.pipelines.lock().unwrap_or_else(|e| e.into_inner()).add(pso, name);
    }

    pub(crate) fn keep_pipeline(&self, pso: &ID3D12PipelineState, root: &ID3D12RootSignature, name: &str) {
        let raw = pso.as_raw() as usize;
        if !(keep_lately() && record_lean()) {
            self.used_pipeline_state(raw, name);
            self.keep(pso);
            self.keep(root);
            return;
        }
        let id = self.id() as usize;
        kept_lately::keep_pipeline_in(&self.deferred, &self.pipelines_lately, id, pso, root, || {
            self.used_pipeline_state(raw, name);
        });
    }

    pub(crate) fn wrote(&self) -> Vec<(usize, std::sync::Arc<crate::textures::resource::HostTexture>)> {
        self.deferred().wrote.iter().map(|(&k, c)| (k, c.clone())).collect()
    }

    pub(crate) fn record_behind(&self, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> Option<ID3D12CommandList> {
        let list = self.behind.get_or_init(|| host().and_then(|h| h.behind_list())).as_ref()?;
        let recorded = unsafe {
            self.open_side(LEASE_READBACK, list).and_then(|()| {
                crate::diag::card_time::open_engine_list_timing(list, false, "layer: copies back behind the lists");
                record(list);
                crate::diag::card_time::close_engine_list_timing(list);
                list.Close()
            })
        };
        if let Err(e) = recorded {
            fail(format_args!("a host list of texture copies back did not record ({e})"));
        }
        self.closed_side(LEASE_READBACK);
        list.cast().ok()
    }

    pub(crate) fn end_at_write(&self) {
        self.deferred().ends_at_write = true;
    }

    pub(crate) fn ends_at_write(&self) -> bool {
        self.deferred().ends_at_write
    }

    pub(crate) fn note_open_use(&self, object: &std::sync::Arc<crate::memory::buffer_objects::Object>) -> bool {
        let mut d = self.deferred();
        if d.open_uses.iter().any(|o| std::sync::Arc::ptr_eq(o, object)) {
            return false;
        }
        d.open_uses.push(object.clone());
        drop(d);
        #[cfg(feature = "diagnostics")]
        crate::memory::buffer_objects::used_open(object);
        true
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn noted_open_use(&self, object: &std::sync::Arc<crate::memory::buffer_objects::Object>) -> bool {
        self.deferred().open_uses.iter().any(|o| std::sync::Arc::ptr_eq(o, object))
    }

    pub(crate) fn claim_open_uses(&self) -> Vec<std::sync::Arc<crate::memory::buffer_objects::Object>> {
        std::mem::take(&mut self.deferred().open_uses)
    }

    pub(crate) fn refresh_key(&self) -> (u64, u64) {
        (self.id(), self.refresh_epoch.load(Ordering::Relaxed))
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn refresh_asked(&self, shadow: &std::sync::Arc<crate::memory::shadow::Shadow>, address: usize, len: usize) -> bool {
        self.deferred().refreshed.contains(&(std::sync::Arc::as_ptr(shadow) as usize, address, len))
    }

    pub(crate) fn copies_into(&self, buffer: &ID3D12Resource) {
        let raw = buffer.as_raw() as usize;
        self.touch(touched::COPIED_INTO);
        let mut into = self.copied_into.lock().unwrap_or_else(|e| e.into_inner());
        if !into.contains(&raw) {
            into.push(raw);
        }
    }

    pub(super) fn structures(
        &self,
    ) -> std::sync::MutexGuard<'_, super::structure_access::StructureAccess> {
        self.structures.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn structure_read(&self, at: u64, len: u64) {
        if super::structure_access::ordered() {
            self.touch(touched::STRUCTURES);
            self.structures().read(at, len);
        }
    }

    pub(crate) fn structure_write(&self, at: u64, len: u64) {
        if super::structure_access::ordered() {
            self.touch(touched::STRUCTURES);
            self.structures().write(at, len);
        }
    }

    pub(crate) fn structure_reach(&self, under: &super::structure_access::Underlying) {
        if super::structure_access::ordered() {
            self.touch(touched::STRUCTURES);
            self.structures().reach(under);
        }
    }

    pub(crate) fn hold_copy(&self, shadow: &std::sync::Arc<crate::memory::shadow::Shadow>) -> bool {
        let copy = std::sync::Arc::as_ptr(shadow) as usize;
        let lately = &self.held_lately[(copy >> 6) % HOLD_CACHE_SLOTS];
        let first = if lately.load(Ordering::Relaxed) == copy {
            false
        } else {
            let mut deferred = self.deferred();
            let first = match deferred.copies_held.entry(copy) {
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(shadow.clone());
                    true
                }
                std::collections::hash_map::Entry::Occupied(_) => false,
            };
            lately.store(copy, Ordering::Relaxed);
            first
        };
        #[cfg(feature = "diagnostics")]
        {
            use crate::submission::descriptor::host::drawstat;
            drawstat::add(if first { drawstat::COPIES_HELD } else { drawstat::COPIES_HELD_AGAIN }, 1);
        }
        first
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn holds_copy(&self, shadow: &std::sync::Arc<crate::memory::shadow::Shadow>) -> bool {
        self.deferred().copies_held.contains_key(&(std::sync::Arc::as_ptr(shadow) as usize))
    }

    pub(crate) fn keep(&self, object: &impl Interface) {
        let mut deferred = self.deferred();
        if deferred.kept_ids.insert(object.as_raw() as usize)
            && let Ok(object) = object.cast::<windows::core::IUnknown>()
        {
            deferred.kept.push(object);
        }
    }

    pub(crate) fn first(&self, id: usize) -> bool {
        self.deferred().kept_ids.insert(id)
    }

    pub(crate) fn hold(&self, thing: Box<dyn std::any::Any + Send>) {
        self.deferred().held.push(thing);
    }

    pub(crate) fn queries(&self) -> &crate::submission::query::OnList {
        &self.queries
    }

    pub(crate) fn id(&self) -> u64 {
        self.id.load(Ordering::Relaxed)
    }

    pub(crate) fn fixed_key(&self) -> u64 {
        self.fixed_key.load(Ordering::Relaxed)
    }

    pub(crate) fn fixed_state_lost(&self) {
        self.fixed_key.store(issue_id(), Ordering::Relaxed);
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn barrier_marks(&self) -> std::sync::MutexGuard<'_, crate::submission::barriers::Marks> {
        self.barrier_marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn heap_pass_due(&self, stamp: u64) {
        self.heap_pass_due.fetch_max(stamp, Ordering::Relaxed);
    }

    pub(crate) fn heap_pass_due_stamp(&self) -> u64 {
        self.heap_pass_due.load(Ordering::Relaxed)
    }

    pub(crate) fn heap_pass_relied(&self, stamp: u64) {
        self.heap_pass_relied.fetch_max(stamp, Ordering::Relaxed);
    }

    pub(crate) fn heap_pass_relied_stamp(&self) -> u64 {
        self.heap_pass_relied.load(Ordering::Relaxed)
    }

    pub(crate) fn heap_pass_ran(&self, stamp: u64) {
        self.heap_pass_ran.fetch_max(stamp, Ordering::Relaxed);
    }

    pub(crate) fn heap_pass_ran_stamp(&self) -> u64 {
        self.heap_pass_ran.load(Ordering::Relaxed)
    }

    pub(crate) fn fresh(&self) -> bool {
        !self.released() && !self.repeat().again
    }

    pub(crate) fn require_gather_recovery(&self) {
        self.gather_recovery.store(true, Ordering::Relaxed);
    }

    pub(super) fn needs_gather_recovery(&self) -> bool {
        self.gather_recovery.load(Ordering::Relaxed)
    }

    pub(crate) fn first_use(&self, key: usize) -> bool {
        self.deferred().textures.insert(key)
    }
}

pub(crate) fn range_names(sub: [u32; 6], shape: [u32; 3], index: u32) -> bool {
    if sub[1] == 0 {
        return sub[0] == u32::MAX || sub[0] == index;
    }
    let (mips, slices) = (shape[0].max(1), shape[1].max(1));
    let (mip, slice, plane) = (index % mips, index / mips % slices, index / (mips * slices));
    let within = |at: u32, start: u32, count: u32| at >= start && at - start < count;
    within(mip, sub[0], sub[1]) && within(slice, sub[2], sub[3]) && within(plane, sub[4], sub[5])
}

fn layout_after(start: u32, entries: impl IntoIterator<Item = ([u32; 6], u32)>, shape: [u32; 3], index: u32) -> u32 {
    entries.into_iter().filter(|&(sub, _)| range_names(sub, shape, index)).last().map_or(start, |(_, layout)| layout)
}
