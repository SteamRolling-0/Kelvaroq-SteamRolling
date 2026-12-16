// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use super::behind_flights::{CARD_COPIES, CARD_ORDER, MirrorCopy, PLANNED, Planned};

pub(crate) static PREPARING: [std::sync::atomic::AtomicU64; 2] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StepFrom {
    CopyRegion,
    CopyResource,
    FillTable,
    FillRoot,
    FillUpload,
    FillFootprint,
}

impl StepFrom {
    #[cfg(feature = "diagnostics")]
    pub(crate) const N: usize = 6;
    #[cfg(feature = "diagnostics")]
    pub(crate) const ALL: [StepFrom; Self::N] =
        [Self::CopyRegion, Self::CopyResource, Self::FillTable, Self::FillRoot, Self::FillUpload, Self::FillFootprint];

    #[cfg(feature = "diagnostics")]
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::CopyRegion => "title buffer-region copies",
            Self::CopyResource => "title whole-buffer copies",
            Self::FillTable => "fills for table constant views",
            Self::FillRoot => "fills for root constant views not on 256 bytes",
            Self::FillUpload => "fills of upload blocks",
            Self::FillFootprint => "fills of texture copy footprints",
        }
    }
}

pub(super) enum Step {
    Copy(usize, usize, usize, StepFrom),
    Fill(usize, usize, usize, StepFrom),
    Refresh(std::sync::Arc<crate::memory::shadow::Shadow>, usize, usize, Ask),
    Run(Box<dyn Fn() + Send>),
    Host(Box<dyn Fn() + Send>),
    HostRead(usize, usize, Box<dyn Fn() + Send>),
    GpuWrite(std::sync::Arc<crate::memory::shadow::Shadow>, usize, usize),
    Exact(std::sync::Arc<crate::memory::shadow::Shadow>, usize, usize, Ask),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IndexedViews {
    Reader(u64),
    Refresh(u64),
}

#[derive(Default)]
pub(super) struct Deferred {
    pub(super) copies: Vec<Step>,
    pub(super) uploads: Vec<ID3D12Resource>,
    upload_bytes: u64,
    pub(super) kept: Vec<windows::core::IUnknown>,
    pub(super) kept_ids: FastSet<usize>,
    pub(super) copies_held: FastMap<usize, std::sync::Arc<crate::memory::shadow::Shadow>>,
    pub(super) held: Vec<Box<dyn std::any::Any + Send>>,
    pub(super) refreshed: FastSet<(usize, usize, usize)>,
    pub(super) textures: FastSet<usize>,
    pub(super) indexed: Option<IndexedViews>,
    pub(super) writes: Vec<(usize, crate::submission::queue::Written, usize)>,
    pub(super) backs: Vec<super::read_back_ring::Rows>,
    pub(super) wrote: FastMap<usize, std::sync::Arc<crate::textures::resource::HostTexture>>,
    pub(super) texture_backs: Vec<crate::memory::copy_back::Back>,
    readbacks: Vec<(std::sync::Arc<crate::memory::shadow::Shadow>, crate::memory::copy_back::readbacks::Ranges)>,
    pub(super) readback_backs: Vec<crate::memory::copy_back::readbacks::Back>,
    pub(super) budget_zeroed: bool,
    pub(super) indirect_used: u64,
    pub(super) indirect_inputs: Vec<indirect::Inputs>,
    pub(super) open_uses: Vec<std::sync::Arc<crate::memory::buffer_objects::Object>>,
    pub(super) at_close: crate::submission::fills_at_close::AtClose,
    #[cfg(feature = "diagnostics")]
    pub(super) heap_constants: crate::diag::heap_constants::HeapConstantSnapshot,
    pub(super) ends_at_write: bool,
}

impl Deferred {
    pub(super) fn hold_upload(&mut self, buffer: ID3D12Resource, size: u64) {
        ALIVE[6].fetch_add(1, Ordering::Relaxed);
        ALIVE[7].fetch_add(size, Ordering::Relaxed);
        self.upload_bytes += size;
        self.uploads.push(buffer);
    }
}

impl Deferred {
    pub(super) fn clear(&mut self) {
        let Deferred {
            copies,
            uploads,
            upload_bytes,
            kept,
            kept_ids,
            copies_held,
            held,
            refreshed,
            textures,
            indexed,
            writes,
            backs,
            wrote,
            texture_backs,
            readbacks,
            readback_backs,
            budget_zeroed,
            indirect_used,
            indirect_inputs,
            open_uses,
            at_close,
            #[cfg(feature = "diagnostics")]
            heap_constants,
            ends_at_write,
        } = self;
        ALIVE[6].fetch_sub(uploads.len() as u64, Ordering::Relaxed);
        ALIVE[7].fetch_sub(*upload_bytes, Ordering::Relaxed);
        copies.reuse();
        uploads.reuse();
        *upload_bytes = 0;
        kept.reuse();
        kept_ids.reuse();
        copies_held.reuse();
        held.reuse();
        refreshed.reuse();
        let reclaim =
            crate::overlay::bench::drain::texture_table(|| (textures.len(), textures.capacity()));
        textures.reuse();
        *indexed = None;
        if let Some(sequence) = reclaim {
            tracing::info!(sequence, "benchmark stage: texture table released");
        }
        writes.reuse();
        backs.reuse();
        wrote.reuse();
        texture_backs.reuse();
        readbacks.reuse();
        readback_backs.reuse();
        *budget_zeroed = false;
        *indirect_used = 0;
        indirect_inputs.reuse();
        open_uses.reuse();
        at_close.reuse();
        #[cfg(feature = "diagnostics")]
        heap_constants.reuse();
        *ends_at_write = false;
    }
}

impl Drop for Deferred {
    fn drop(&mut self) {
        ALIVE[6].fetch_sub(self.uploads.len() as u64, Ordering::Relaxed);
        ALIVE[7].fetch_sub(self.upload_bytes, Ordering::Relaxed);
    }
}

impl HostList {
    pub(super) fn deferred(&self) -> std::sync::MutexGuard<'_, Deferred> {
        self.deferred.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn begin_indexed_views(&self, table: u64) -> bool {
        let mut work = self.deferred();
        if work.indexed.is_some() {
            return false;
        }
        work.indexed = Some(IndexedViews::Reader(table));
        true
    }

    pub(crate) fn carries_indexed_refreshes(&self, table: u64) {
        self.deferred().indexed = Some(IndexedViews::Refresh(table));
    }

    pub(crate) fn defer_copy(&self, dst: *mut u8, src: *const u8, len: usize, from: StepFrom) {
        let mut deferred = self.deferred();
        deferred
            .copies
            .push(Step::Copy(dst as usize, src as usize, len, from));
        deferred.refreshed.clear();
        self.refresh_epoch.fetch_add(1, Ordering::Relaxed);
        self.title_writes.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn write_mark(&self) -> (usize, u64) {
        let deferred = self.deferred();
        (deferred.copies.len(), self.title_writes.load(Ordering::Relaxed))
    }

    pub(crate) fn title_writes(&self) -> u64 {
        self.title_writes.load(Ordering::Relaxed)
    }

    pub(crate) fn writes_since(
        &self,
        from: usize,
        ranges: &[(usize, usize)],
    ) -> Option<(usize, u64)> {
        let deferred = self.deferred();
        let meets = |at: usize, len: usize| {
            ranges
                .iter()
                .any(|&(r, n)| at < r.saturating_add(n) && r < at.saturating_add(len))
        };
        let since = deferred.copies.get(from..)?;
        let written = since.iter().any(|step| match step {
            Step::Copy(dst, _, len, _) => meets(*dst, *len),
            Step::GpuWrite(_, at, len) => meets(*at, *len),
            Step::Run(_) => true,
            _ => false,
        });
        (!written).then(|| (deferred.copies.len(), self.title_writes.load(Ordering::Relaxed)))
    }

    pub(crate) fn card_constants(&self, shadow: &crate::memory::shadow::Shadow, address: u64, len: u64) -> Option<u64> {
        let (buffer, at) = self.card_constants_at(shadow, address, len)?;
        Some(unsafe { buffer.GetGPUVirtualAddress() } + at)
    }

    pub(crate) fn card_constants_at(
        &self,
        shadow: &crate::memory::shadow::Shadow,
        address: u64,
        len: u64,
    ) -> Option<(ID3D12Resource, u64)> {
        self.card_constants_reaching(shadow, address, len, len)
    }

    pub(crate) fn card_constants_reaching(
        &self,
        shadow: &crate::memory::shadow::Shadow,
        address: u64,
        len: u64,
        reach: u64,
    ) -> Option<(ID3D12Resource, u64)> {
        const CONSTANT_POOL_BYTES: u64 = 1 << 20;
        let host = host()?;
        let offset = shadow.offset_in(address)?;
        if len == 0 || shadow.left(address) < len {
            return None;
        }
        let tail = reach.saturating_sub(len);
        let zeros = if tail == 0 {
            None
        } else if tail <= crate::memory::shadow::ZEROS_LEN {
            Some(crate::memory::shadow::zeros_buffer()?.clone())
        } else {
            return None;
        };
        let room = (len + tail).next_multiple_of(256);
        self.touch(super::lists::touched::CARD_CONSTANTS);
        let mut c = self.card_constants.lock().unwrap_or_else(|e| e.into_inner());
        if c.is_none() {
            let buffer = host.uav_buffer(Pool::Bind, CONSTANT_POOL_BYTES)?;
            name(&buffer, || "list constants on the card".into());
            *c = Some((buffer, 0, false));
        }
        let (buffer, used, readable) = c.as_mut()?;
        let buffer: &ID3D12Resource = buffer;
        if *used + room > CONSTANT_POOL_BYTES {
            return None;
        }
        let at = *used;
        *used += room;
        let constants = D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER
            | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE
            | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
        let (to, from, was_readable) = (buffer.clone(), shadow.buffer.clone(), *readable);
        let scoped = crate::submission::barriers::card_copy::scoped();
        self.list.call(move |l| unsafe {
            use crate::submission::barriers::card_copy;
            let sides =
                scoped.then(|| (card_copy::on_compute(l), Some(from.as_raw()), to.as_raw()));
            if let Some((compute, source, slab)) = sides {
                card_copy::record(
                    l,
                    &card_copy::before_copy(compute, source, slab, was_readable),
                );
            } else {
                if was_readable {
                    l.ResourceBarrier(&[transition(
                        &to,
                        constants,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                    )]);
                }
                l.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                    ..Default::default()
                }]);
            }
            l.CopyBufferRegion(&to, at, &from, offset, len);
            if let Some(zeros) = &zeros {
                l.CopyBufferRegion(&to, at + len, zeros, 0, tail);
            }
            if let Some((compute, source, slab)) = sides {
                card_copy::record(l, &card_copy::after_copy(compute, source, slab));
            } else {
                l.ResourceBarrier(&[transition(&to, D3D12_RESOURCE_STATE_COPY_DEST, constants)]);
            }
        });
        *readable = true;
        self.touch(super::lists::touched::CARD_READS);
        self.card_reads.lock().unwrap_or_else(|e| e.into_inner()).push((
            std::ptr::from_ref(shadow) as usize,
            address as usize,
            (address + len) as usize,
        ));
        Some((buffer.clone(), at))
    }

    fn queue_mirror_copy(
        &self,
        source: &std::sync::Arc<crate::memory::shadow::Shadow>,
        dest: &std::sync::Arc<crate::memory::shadow::Shadow>,
        dst: usize,
        src: usize,
        len: usize,
        batch: &mut Batch,
    ) {
        let (Some(from), Some(to)) = (source.offset_in(src as u64), dest.offset_in(dst as u64)) else {
            return;
        };
        batch.add(source, src, len, Ask::sized(Who::Fill, len as u64));
        batch.add(dest, dst, len, Ask::sized(Who::Fill, len as u64));
        batch.flush_one(dest);
        {
            let _phase = crate::diag::vm_calls::enter_phase(crate::diag::vm_calls::SubmissionPhase::Declare);
            dest.writing(dst, len);
        }
        self.card_declared.lock().unwrap_or_else(|e| e.into_inner()).push((dest.clone(), dst, len));
        CARD_COPIES.with(|c| {
            c.borrow_mut().push(MirrorCopy {
                src: source.clone(),
                from,
                dst: dest.clone(),
                to,
                len: len as u64,
            })
        });
    }

    pub(crate) fn defer_fill(&self, dst: *mut u8, src: *const u8, len: usize, from: StepFrom) {
        let src = crate::memory::streamed::card_pieces::readable(src as u64, len as u64, crate::memory::streamed::card_pieces::Reader::Fill) as *const u8;
        let mut deferred = self.deferred();
        if deferred.at_close.hold(dst as usize, src as usize, len, from) {
            return;
        }
        deferred.copies.push(Step::Fill(dst as usize, src as usize, len, from));
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn heap_constants(&self, address: u64, size: u32, pipeline: usize) {
        self.deferred().heap_constants.record_constant_range(address, size, pipeline);
    }

    pub(crate) fn defer_refresh(
        &self,
        shadow: &std::sync::Arc<crate::memory::shadow::Shadow>,
        address: usize,
        len: usize,
        ask: Ask,
    ) {
        let mut deferred = self.deferred();
        let key = (std::sync::Arc::as_ptr(shadow) as usize, address, len);
        if deferred.refreshed.insert(key) {
            deferred
                .copies
                .push(Step::Refresh(shadow.clone(), address, len, ask));
        }
    }

    pub(crate) fn defer_exact(
        &self,
        shadow: &std::sync::Arc<crate::memory::shadow::Shadow>,
        address: usize,
        len: usize,
        ask: Ask,
    ) {
        let mut deferred = self.deferred();
        let key = (std::sync::Arc::as_ptr(shadow) as usize, address, len | 1 << 63);
        if deferred.refreshed.insert(key) {
            deferred.copies.push(Step::Exact(shadow.clone(), address, len, ask));
        }
    }

    pub(crate) fn defer_gpu_write(
        &self,
        shadow: &std::sync::Arc<crate::memory::shadow::Shadow>,
        address: usize,
        len: usize,
    ) {
        let mut deferred = self.deferred();
        deferred.copies.push(Step::GpuWrite(shadow.clone(), address, len));
        self.title_writes.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn defer_read_back(&self, rows: super::read_back_ring::Rows) {
        self.deferred().backs.push(rows);
    }

    pub(crate) fn defer_texture_backs(&self, backs: Vec<crate::memory::copy_back::Back>) {
        self.deferred().texture_backs.extend(backs);
    }

    pub(crate) fn note_readback(&self, shadow: &std::sync::Arc<crate::memory::shadow::Shadow>, address: usize, len: usize) {
        use crate::memory::copy_back::readbacks::{Ranges, apart};
        let end = address.saturating_add(len);
        let mut d = self.deferred();
        match d.readbacks.iter_mut().find(|(s, _)| std::sync::Arc::ptr_eq(s, shadow)) {
            Some((_, ranges)) => ranges.add(address, end, apart()),
            None => {
                let mut ranges = Ranges::default();
                ranges.add(address, end, apart());
                d.readbacks.push((shadow.clone(), ranges));
            }
        }
    }

    pub(crate) fn readback_writes(&self) -> Vec<(std::sync::Arc<crate::memory::shadow::Shadow>, crate::memory::copy_back::readbacks::Ranges)> {
        self.deferred().readbacks.clone()
    }

    pub(crate) fn defer_readback_backs(&self, backs: Vec<crate::memory::copy_back::readbacks::Back>) {
        self.deferred().readback_backs.extend(backs);
    }

    pub(crate) fn defer_write(&self, dst: *mut u8, what: crate::submission::queue::Written, bytes: usize) {
        self.deferred().writes.push((dst as usize, what, bytes));
    }

    pub(crate) fn defer(&self, work: impl Fn() + Send + 'static) {
        let mut deferred = self.deferred();
        deferred.copies.push(Step::Run(Box::new(work)));
        deferred.refreshed.clear();
        self.refresh_epoch.fetch_add(1, Ordering::Relaxed);
        self.title_writes.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn defer_host(&self, work: impl Fn() + Send + 'static) {
        self.deferred().copies.push(Step::Host(Box::new(work)));
    }

    pub(crate) fn defer_host_read(&self, src: *const u8, len: usize, work: impl Fn() + Send + 'static) {
        self.deferred()
            .copies
            .push(Step::HostRead(src as usize, len, Box::new(work)));
    }

    pub(super) fn run_deferred(&self, batch: &mut Batch) {
        #[cfg(feature = "diagnostics")]
        use crate::diag::copy_counts::{C, add};
        let _zone = kelvaroq_tracy::zone!("steps of a list");
        #[cfg(feature = "diagnostics")]
        crate::diag::texture_faults::stamp_list_binds(std::ptr::from_ref(self) as usize, started());
        {
            let mut deferred = self.deferred();
            deferred.at_close.run(false);
            #[cfg(feature = "diagnostics")]
            deferred.at_close.check();
            #[cfg(feature = "diagnostics")]
            deferred.heap_constants.take();
        }
        #[cfg(feature = "diagnostics")]
        crate::diag::pass_recorder::stamp_submitted_list(self);
        self.card_declared.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.card_closed.lock().unwrap_or_else(|e| e.into_inner()).clear();
        for step in &self.deferred().copies {
            let _zone = if kelvaroq_tracy::fine() {
                use kelvaroq_tracy::location as at;
                kelvaroq_tracy::Zone::at(match step {
                    Step::Copy(..) => at!("step: title buffer copy"),
                    Step::Fill(..) => at!("step: fill of upload memory"),
                    Step::Refresh(..) => at!("step: refresh"),
                    Step::Exact(..) => at!("step: exact refresh"),
                    Step::Run(_) => at!("step: work that may write title memory"),
                    Step::Host(_) | Step::HostRead(..) => at!("step: host work"),
                    Step::GpuWrite(..) => at!("step: shader writes declared"),
                })
            } else {
                kelvaroq_tracy::Zone::off()
            };
            let started = matches!(step, Step::Copy(..) | Step::Fill(..) | Step::Run(_) | Step::Host(_) | Step::HostRead(..))
                .then(std::time::Instant::now);
            let since = || started.map_or(0, |s| s.elapsed().as_micros() as u64);
            let copied = match step {
                &Step::Copy(dst, src, len, made) => {
                    #[cfg(feature = "diagnostics")]
                    {
                        add(C::Copies, 1);
                        add(C::CopyBytes, len as u64);
                    }
                    #[cfg(not(feature = "diagnostics"))]
                    let _ = made;
                    if let Some((source, dest, extra)) = PLANNED.with(|p| match p.borrow().get(&(step as *const Step as usize)) {
                        Some(Planned::Copy(a, b, _, _, extra)) => Some((a.clone(), b.clone(), extra.clone())),
                        _ => None,
                    }) {
                        self.queue_mirror_copy(&source, &dest, dst, src, len, batch);
                        CARD_ORDER[0].fetch_add(1, Ordering::Relaxed);
                        CARD_ORDER[1].fetch_add(len as u64, Ordering::Relaxed);
                        for (other, a, b) in &extra {
                            self.queue_mirror_copy(&source, other, *a, src + (a - dst), b - a, batch);
                            CARD_ORDER[8].fetch_add(1, Ordering::Relaxed);
                        }
                        #[cfg(feature = "diagnostics")]
                        crate::memory::safe_copy::count_step(made, crate::memory::safe_copy::how::CARD, len);
                        continue;
                    }
                    batch.flush_before_guest_write();
                    let _phase = crate::diag::vm_calls::enter_phase(crate::diag::vm_calls::SubmissionPhase::Steps);
                    let read = crate::memory::safe_copy::step();
                    copy_mapped(dst as *mut u8, src as *const u8, len, true);
                    #[cfg(feature = "diagnostics")]
                    crate::memory::safe_copy::count_step(made, read.how(), len);
                    drop(read);
                    crate::memory::watch::wrote(dst, len);
                    len
                }
                &Step::Fill(dst, src, len, made) => {
                    #[cfg(feature = "diagnostics")]
                    {
                        add(C::Copies, 1);
                        add(C::CopyBytes, len as u64);
                    }
                    #[cfg(not(feature = "diagnostics"))]
                    let _ = made;
                    let _phase = crate::diag::vm_calls::enter_phase(crate::diag::vm_calls::SubmissionPhase::Steps);
                    let read = crate::memory::safe_copy::step();
                    copy_mapped(dst as *mut u8, src as *const u8, len, false);
                    crate::host::fill_way(crate::host::FILL_ON_CPU);
                    #[cfg(feature = "diagnostics")]
                    crate::memory::safe_copy::count_step(made, read.how(), len);
                    drop(read);
                    len
                }
                Step::Refresh(shadow, address, len, ask) => {
                    #[cfg(feature = "diagnostics")]
                    {
                        add(C::Refreshes, 1);
                        add(C::RefreshBytes, *len as u64);
                    }
                    PLANNED.with(|p| {
                        if let Some(Planned::Refresh(pieces)) = p.borrow().get(&(step as *const Step as usize)) {
                            for (source, a, b) in pieces {
                                if let (Some(from), Some(to)) = (source.offset_in(*a as u64), shadow.offset_in(*a as u64)) {
                                    {
                                        let _phase = crate::diag::vm_calls::enter_phase(crate::diag::vm_calls::SubmissionPhase::Declare);
                                        shadow.closing(*a, b - a);
                                    }
                                    self.card_closed.lock().unwrap_or_else(|e| e.into_inner()).push((
                                        shadow.clone(),
                                        *a,
                                        b - a,
                                        source.clone(),
                                    ));
                                    CARD_COPIES.with(|c| {
                                        c.borrow_mut().push(MirrorCopy {
                                            src: source.clone(),
                                            from,
                                            dst: shadow.clone(),
                                            to,
                                            len: (b - a) as u64,
                                        })
                                    });
                                    CARD_ORDER[4].fetch_add((b - a) as u64, Ordering::Relaxed);
                                }
                            }
                            CARD_ORDER[3].fetch_add(1, Ordering::Relaxed);
                            if !shadow.carded() {
                                CARD_ORDER[9].fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    });
                    batch.add(shadow, *address, *len, *ask);
                    continue;
                }
                Step::Exact(shadow, address, len, ask) => {
                    #[cfg(feature = "diagnostics")]
                    {
                        add(C::Refreshes, 1);
                        add(C::RefreshBytes, *len as u64);
                    }
                    batch.gather_exact(shadow, *address, *len, *ask);
                    continue;
                }
                Step::Run(work) | Step::Host(work) | Step::HostRead(_, _, work) => {
                    if matches!(step, Step::Run(_)) {
                        batch.flush_before_guest_write();
                    }
                    let phase = crate::diag::vm_calls::enter_phase(crate::diag::vm_calls::SubmissionPhase::Steps);
                    work();
                    drop(phase);
                    if matches!(step, Step::Run(_)) {
                        crate::memory::watch::ask_once_end();
                    }
                    #[cfg(feature = "diagnostics")]
                    {
                        add(C::Runs, 1);
                        add(C::RunUs, since());
                    }
                    continue;
                }
                Step::GpuWrite(shadow, address, len) => {
                    if batch.has(shadow) {
                        let _phase = crate::diag::vm_calls::enter_phase(crate::diag::vm_calls::SubmissionPhase::RefreshOne);
                        batch.flush_one(shadow);
                    }
                    #[cfg(feature = "diagnostics")]
                    let snapshot = std::time::Instant::now();
                    let _phase = crate::diag::vm_calls::enter_phase(crate::diag::vm_calls::SubmissionPhase::Declare);
                    shadow.writing(*address, *len);
                    #[cfg(feature = "diagnostics")]
                    {
                        add(C::GpuWrites, 1);
                        add(C::SnapshotUs, snapshot.elapsed().as_micros() as u64);
                    }
                    continue;
                }
            };
            PREPARING[0].fetch_add(since(), Ordering::Relaxed);
            PREPARING[1].fetch_add(copied as u64, Ordering::Relaxed);
        }
    }
}

const PARALLEL_FLUSH_MIRRORS: usize = 4;

pub(super) static PARALLEL_FLUSH_COUNTERS: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];

#[derive(Default)]
pub(super) struct Batch {
    refreshes: Vec<MirrorRefresh>,
    index: std::collections::HashMap<usize, usize>,
}

struct MirrorRefresh {
    shadow: std::sync::Arc<crate::memory::shadow::Shadow>,
    from: usize,
    to: usize,
    exact: Vec<(usize, usize)>,
    #[cfg(feature = "diagnostics")]
    members: Vec<(usize, usize, Ask)>,
    #[cfg(feature = "diagnostics")]
    exact_members: Vec<(usize, usize, Ask)>,
}

impl Batch {
    fn entry(&mut self, shadow: &std::sync::Arc<crate::memory::shadow::Shadow>) -> &mut MirrorRefresh {
        let key = std::sync::Arc::as_ptr(shadow) as usize;
        let at = match self.index.get(&key) {
            Some(&at) => at,
            None => {
                self.index.insert(key, self.refreshes.len());
                self.refreshes.push(MirrorRefresh {
                    shadow: shadow.clone(),
                    from: usize::MAX,
                    to: 0,
                    exact: Vec::new(),
                    #[cfg(feature = "diagnostics")]
                    members: Vec::new(),
                    #[cfg(feature = "diagnostics")]
                    exact_members: Vec::new(),
                });
                self.refreshes.len() - 1
            }
        };
        &mut self.refreshes[at]
    }

    fn add(&mut self, shadow: &std::sync::Arc<crate::memory::shadow::Shadow>, address: usize, len: usize, ask: Ask) {
        let end = address + len;
        let r = self.entry(shadow);
        (r.from, r.to) = (r.from.min(address), r.to.max(end));
        #[cfg(feature = "diagnostics")]
        if crate::diag::refresh_asks::on() {
            r.members.push((address, len, ask));
        }
        #[cfg(not(feature = "diagnostics"))]
        let _ = ask;
    }

    fn gather_exact(&mut self, shadow: &std::sync::Arc<crate::memory::shadow::Shadow>, address: usize, len: usize, ask: Ask) {
        let r = self.entry(shadow);
        r.exact.push((address, address + len));
        #[cfg(feature = "diagnostics")]
        if crate::diag::refresh_asks::on() {
            r.exact_members.push((address, len, ask));
        }
        #[cfg(not(feature = "diagnostics"))]
        let _ = ask;
    }

    fn has(&self, shadow: &std::sync::Arc<crate::memory::shadow::Shadow>) -> bool {
        self.index.contains_key(&(std::sync::Arc::as_ptr(shadow) as usize))
    }

    fn flush_one(&mut self, shadow: &std::sync::Arc<crate::memory::shadow::Shadow>) {
        let Some(at) = self.index.remove(&(std::sync::Arc::as_ptr(shadow) as usize)) else {
            return;
        };
        let gathered = self.refreshes.swap_remove(at);
        if let Some(moved) = self.refreshes.get(at) {
            self.index.insert(std::sync::Arc::as_ptr(&moved.shadow) as usize, at);
        }
        Self::update(gathered);
    }

    fn update(gathered: MirrorRefresh) {
        let MirrorRefresh { shadow, from, to, .. } = &gathered;
        if from <= to {
            #[cfg(feature = "diagnostics")]
            let why = !gathered.members.is_empty();
            #[cfg(feature = "diagnostics")]
            if why {
                crate::diag::refresh_asks::open_unit();
            }
            let started = std::time::Instant::now();
            let copied = shadow.update(*from, to - from);
            let us = started.elapsed().as_micros() as u64;
            #[cfg(feature = "diagnostics")]
            if why {
                crate::diag::refresh_asks::end(shadow, *from, *to, &gathered.members, crate::diag::refresh_asks::RefreshPath::Update);
            }
            #[cfg(feature = "diagnostics")]
            crate::diag::copy_counts::record_refresh_span(*from, to - from, us, 0);
            PREPARING[0].fetch_add(us, Ordering::Relaxed);
            PREPARING[1].fetch_add(copied as u64, Ordering::Relaxed);
        }
        if !gathered.exact.is_empty() {
            let started = std::time::Instant::now();
            let (ranges, copied, busy) = shadow.take_exact(&gathered.exact);
            let us = started.elapsed().as_micros() as u64;
            #[cfg(feature = "diagnostics")]
            crate::device::root_size::taken_exact(ranges, copied as u64, busy as u64, us);
            #[cfg(not(feature = "diagnostics"))]
            let _ = (ranges, busy);
            #[cfg(feature = "diagnostics")]
            if !gathered.exact_members.is_empty() {
                let low = gathered.exact.iter().map(|r| r.0).min().unwrap_or(0);
                let high = gathered.exact.iter().map(|r| r.1).max().unwrap_or(0);
                crate::diag::refresh_asks::end(shadow, low, high, &gathered.exact_members, crate::diag::refresh_asks::RefreshPath::Exact);
            }
            PREPARING[0].fetch_add(us, Ordering::Relaxed);
            PREPARING[1].fetch_add(copied as u64, Ordering::Relaxed);
        }
    }

    fn flush_before_guest_write(&mut self) {
        self.flush();
    }

    pub(super) fn flush(&mut self) {
        let _zone = kelvaroq_tracy::zone!("flush: refreshes");
        self.index.clear();
        let _phase = crate::diag::vm_calls::enter_phase(if self.refreshes.len() >= PARALLEL_FLUSH_MIRRORS {
            crate::diag::vm_calls::SubmissionPhase::RefreshWide
        } else {
            crate::diag::vm_calls::SubmissionPhase::RefreshSmall
        });
        let ahead = self.refreshes.len() > 1;
        if ahead {
            let started = std::time::Instant::now();
            let ranges: Vec<(usize, usize)> = self
                .refreshes
                .iter()
                .filter(|r| r.from <= r.to && !r.shadow.unwatched())
                .map(|r| (r.from, r.to))
                .collect();
            crate::memory::watch::ask_ahead(&ranges);
            PREPARING[0].fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
        }
        if self.refreshes.len() >= PARALLEL_FLUSH_MIRRORS {
            let started = std::time::Instant::now();
            let before = PREPARING[0].load(Ordering::Relaxed);
            let me = std::thread::current().id();
            let times = std::sync::Arc::new([const { std::sync::atomic::AtomicU64::new(0) }; 3]);
            let n = self.refreshes.len() as u64;
            let jobs: Vec<Box<dyn FnOnce() + Send>> = self
                .refreshes
                .drain(..)
                .map(|gathered| {
                    let times = times.clone();
                    Box::new(move || {
                        let at = std::time::Instant::now();
                        Self::update(gathered);
                        let us = at.elapsed().as_micros() as u64;
                        times[0].fetch_add(us, Ordering::Relaxed);
                        times[1].fetch_max(us, Ordering::Relaxed);
                        if std::thread::current().id() == me {
                            times[2].fetch_add(us, Ordering::Relaxed);
                        }
                    }) as Box<dyn FnOnce() + Send>
                })
                .collect();
            crate::memory::shadow::wide_run(jobs);
            let wall = started.elapsed().as_micros() as u64;
            for (i, v) in [1, wall, n, times[0].load(Ordering::Relaxed), times[1].load(Ordering::Relaxed), times[2].load(Ordering::Relaxed)]
                .into_iter()
                .enumerate()
            {
                PARALLEL_FLUSH_COUNTERS[i].fetch_add(v, Ordering::Relaxed);
            }
            let summed = PREPARING[0].load(Ordering::Relaxed).saturating_sub(before);
            PREPARING[0].fetch_sub(summed.saturating_sub(started.elapsed().as_micros() as u64), Ordering::Relaxed);
        } else {
            for gathered in self.refreshes.drain(..) {
                Self::update(gathered);
            }
        }
        if ahead {
            crate::memory::watch::ask_ahead_done();
        }
    }
}
