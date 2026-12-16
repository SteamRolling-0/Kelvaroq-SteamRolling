// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use super::lists::Prelude;
use super::submit::FINISHED;

mod mip_plan;
mod mip_slots;

pub(crate) fn texture_send_lean() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_TEXTURE_SEND_LEAN").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "texture events: the drain meets textures through hashed sets, reads the uploads the texture thread had \
             not reached on the wide pool (one texture's in order), and leaves the mip handles' look to the next \
             submission when their lock is held (KELVAROQ_TEXTURE_SEND_LEAN=0: as before)"
        );
        on
    })
}

pub(crate) fn prologue_in_call() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_PROLOGUE_IN_CALL").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "submissions: the prologue's texture uploads and readback objects' bytes go in the submission's next call \
             to the graphics queue, ahead of its lists, their call's end recorded in them (KELVAROQ_PROLOGUE_IN_CALL=0: \
             a call each, as before)"
        );
        on
    })
}

thread_local! {
    static HELD: std::cell::RefCell<Option<Vec<ID3D12CommandList>>> = const { std::cell::RefCell::new(None) };
}

static HELD_COUNTS: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

pub(super) struct Holding<'a> {
    host: &'a Host,
    on: bool,
}

impl Host {
    pub(super) fn hold_prologue(&self, queue: usize) -> Holding<'_> {
        #[cfg(feature = "diagnostics")]
        let timed = super::submit::timing_run();
        #[cfg(not(feature = "diagnostics"))]
        let timed = false;
        let on = queue == crate::submission::queue::host_queues::GRAPHICS
            && prologue_in_call()
            && !timed
            && !crate::diag::card_time::on()
            && !holding();
        if on {
            HELD.with_borrow_mut(|held| *held = Some(Vec::new()));
        }
        Holding { host: self, on }
    }

    pub(super) fn flush_held_prologue(&self) {
        if held_pending() {
            HELD_COUNTS[2].fetch_add(1, Ordering::Relaxed);
            unsafe { self.execute_lists(crate::submission::queue::host_queues::GRAPHICS, &[]) };
            self.card_sent(crate::submission::queue::host_queues::GRAPHICS);
        }
    }
}

impl Drop for Holding<'_> {
    fn drop(&mut self) {
        if self.on {
            self.host.flush_held_prologue();
            HELD.with_borrow_mut(|held| *held = None);
        }
    }
}

pub(super) fn held_pending() -> bool {
    HELD.with_borrow(|held| held.as_ref().is_some_and(|h| !h.is_empty()))
}

fn holding() -> bool {
    HELD.with_borrow(Option::is_some)
}

pub(super) fn hold(list: ID3D12CommandList) {
    HELD.with_borrow_mut(|held| {
        if let Some(held) = held {
            held.push(list);
        }
    });
    HELD_COUNTS[0].fetch_add(1, Ordering::Relaxed);
}

pub(super) fn take_held() -> Vec<ID3D12CommandList> {
    let taken = HELD.with_borrow_mut(|held| held.as_mut().map(std::mem::take).unwrap_or_default());
    if !taken.is_empty() {
        HELD_COUNTS[1].fetch_add(1, Ordering::Relaxed);
    }
    taken
}

/// # Safety
/// `list` is open; each buffer is alive and in the copy destination state in it.
pub(super) unsafe fn end_of_call(list: &ID3D12GraphicsCommandList, buffers: &[&ID3D12Resource]) {
    let barriers = end_of_call_barriers(buffers);
    unsafe { list.ResourceBarrier(&barriers) };
}

fn end_of_call_barriers(buffers: &[&ID3D12Resource]) -> Vec<D3D12_RESOURCE_BARRIER> {
    let mut barriers: Vec<D3D12_RESOURCE_BARRIER> = buffers
        .iter()
        .map(|b| transition(b, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON))
        .collect();
    barriers.push(D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() });
    barriers.push(D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_ALIASING, ..Default::default() });
    barriers
}

fn decays(buffer: &ID3D12Resource) -> bool {
    let mut heap = D3D12_HEAP_PROPERTIES::default();
    match unsafe { buffer.GetHeapProperties(Some(&mut heap), None) } {
        Ok(()) => !matches!(heap.Type, D3D12_HEAP_TYPE_UPLOAD | D3D12_HEAP_TYPE_READBACK) && heap.Type.0 != 5,
        Err(_) => true,
    }
}

pub(crate) fn prologue_line(frames: f64) {
    static SUMMED: Mutex<Option<(std::time::Instant, f64)>> = Mutex::new(None);
    if !prologue_in_call() {
        return;
    }
    let frames = {
        let mut summed = SUMMED.lock().unwrap_or_else(|e| e.into_inner());
        let (since, counted) = summed.get_or_insert((std::time::Instant::now(), 0.0));
        *counted += frames;
        if since.elapsed() < std::time::Duration::from_secs(5) || *counted < 1.0 {
            return;
        }
        let counted = *counted;
        *summed = Some((std::time::Instant::now(), 0.0));
        counted
    };
    let [held, carried, alone] = HELD_COUNTS.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "the prologue's lists per frame over {frames:.0} frames: {held:.2} held for their submission's call, carried \
         by {carried:.2} calls, {alone:.3} sent alone ahead of tile mappings (KELVAROQ_PROLOGUE_IN_CALL)"
    );
}

enum Met {
    Hashed(FastSet<usize>),
    Ordered(std::collections::BTreeSet<usize>),
}

impl Met {
    fn new() -> Met {
        if texture_send_lean() {
            Met::Hashed(FastSet::default())
        } else {
            Met::Ordered(std::collections::BTreeSet::new())
        }
    }

    fn first(&mut self, key: usize) -> bool {
        match self {
            Met::Hashed(set) => set.insert(key),
            Met::Ordered(set) => set.insert(key),
        }
    }
}

pub(super) type Small = (crate::submission::allocators::Lease, ID3D12GraphicsCommandList);

type PooledPrologue = (
    u64,
    Option<crate::submission::allocators::Lease>,
    ID3D12GraphicsCommandList,
    Vec<std::sync::Arc<crate::memory::shadow::Shadow>>,
);
static PROLOGUE_POOL: Mutex<Vec<PooledPrologue>> = Mutex::new(Vec::new());

pub(super) fn park_prologue(number: u64, (lease, list): Small, held: Vec<std::sync::Arc<crate::memory::shadow::Shadow>>) {
    lease.closed();
    PROLOGUE_POOL.lock().unwrap_or_else(|e| e.into_inner()).push((number, Some(lease), list, held));
}

impl mip_plan::MipTexture for std::sync::Arc<crate::textures::events::Hosted> {
    type Made = ID3D12Resource;

    fn key(&self) -> usize {
        std::sync::Arc::as_ptr(self) as usize
    }

    fn meet(&self) -> Option<(ID3D12Resource, D3D12_RESOURCE_STATES)> {
        let texture = self.texture(crate::textures::events::Maker::Drain)?.clone();
        Some((texture, if self.ready() { crate::textures::events::Hosted::rest(self) } else { D3D12_RESOURCE_STATE_COPY_DEST }))
    }

    fn rest(&self) -> D3D12_RESOURCE_STATES {
        crate::textures::events::Hosted::rest(self)
    }
}

impl mip_plan::MipOp for crate::textures::mips::Op {
    type Texture = std::sync::Arc<crate::textures::events::Hosted>;

    fn planned(&self) -> mip_plan::Planned<'_, Self::Texture> {
        use crate::textures::mips::Op;
        match self {
            Op::Upload { into, .. } => mip_plan::Planned::Upload { into },
            Op::Copy { from, into, subresources } => mip_plan::Planned::Copy { from, into, subresources },
            Op::Shows { handle, change, hosted } => mip_plan::Planned::Shows { handle: *handle, change: *change, hosted },
        }
    }
}

struct MipList<'a> {
    list: &'a ID3D12GraphicsCommandList,
    barriers: Vec<D3D12_RESOURCE_BARRIER>,
    buffers: Vec<ID3D12Resource>,
    shows: Vec<(u64, Option<u64>, std::sync::Arc<crate::textures::events::Hosted>)>,
    kept: Vec<(u64, std::sync::Arc<crate::textures::events::Hosted>, std::sync::Arc<crate::textures::events::Hosted>)>,
}

impl mip_plan::MipRecord<crate::textures::mips::Op> for MipList<'_> {
    fn transition(&mut self, made: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES) {
        self.barriers.push(transition(made, before, after));
    }

    fn flush(&mut self) {
        if !self.barriers.is_empty() {
            unsafe { self.list.ResourceBarrier(&self.barriers) };
            self.barriers.clear();
        }
    }

    fn upload(&mut self, op: &crate::textures::mips::Op, into: Option<&ID3D12Resource>) {
        let crate::textures::mips::Op::Upload { buffer, copies, .. } = op else { return };
        self.buffers.push(buffer.clone());
        let Some(into) = into else { return };
        for &crate::textures::mips::UploadCopy { subresource, z, footprint } in copies {
            unsafe {
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(into),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: subresource },
                };
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(buffer),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
                };
                self.list.CopyTextureRegion(&to, 0, 0, z, &from, None);
            }
        }
    }

    fn copy(&mut self, from: &ID3D12Resource, into: &ID3D12Resource, subresources: &[(u32, u32)]) {
        for &(source, destination) in subresources {
            unsafe {
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(into),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: destination },
                };
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(from),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: source },
                };
                self.list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
            }
        }
    }

    fn shows(&mut self, handle: u64, change: Option<u64>, hosted: &std::sync::Arc<crate::textures::events::Hosted>) {
        self.shows.push((handle, change, hosted.clone()));
    }

    fn kept(
        &mut self,
        handle: u64,
        _change: Option<u64>,
        hosted: &std::sync::Arc<crate::textures::events::Hosted>,
        from: &std::sync::Arc<crate::textures::events::Hosted>,
    ) {
        self.kept.push((handle, hosted.clone(), from.clone()));
    }
}

impl Host {
    pub(super) fn open_prologue_list(&self) -> Option<Small> {
        let finished = FINISHED.load(Ordering::Acquire);
        let (kept, ended) = {
            let mut pool = PROLOGUE_POOL.lock().unwrap_or_else(|e| e.into_inner());
            let leases = crate::submission::retire::finished_leases(&mut pool[..], finished, |(n, lease, ..)| (*n, lease));
            match pool.iter().position(|(n, ..)| *n <= finished).map(|i| pool.swap_remove(i)) {
                Some((_, _, list, held)) => (Some(list), (leases, held)),
                None => (None, (leases, Vec::new())),
            }
        };
        if !ended.0.is_empty() || !ended.1.is_empty() {
            crate::submission::retire::later(move || drop(ended));
        }
        let list = match kept {
            Some(list) => list,
            None => self.closed_list(crate::submission::allocators::DIRECT)?,
        };
        match crate::diag::submit_zones::time_engine_call(|| crate::submission::allocators::open(crate::submission::allocators::DIRECT, &list)) {
            Ok(lease) => Some((lease, list)),
            Err(e) => {
                tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "submissions: a list sent ahead of one did not open");
                None
            }
        }
    }

    pub(super) fn record_waits_again(&self, number: u64) -> Option<ID3D12CommandList> {
        let (lease, list) = self.open_prologue_list()?;
        crate::diag::card_time::open_engine_list_timing(&list, false, "layer: title's waits for earlier work, recorded again");
        let recorded = crate::submission::barriers::sync_on(&list).is_ok();
        if recorded {
            crate::diag::card_time::close_engine_list_timing(&list);
        }
        let closed = unsafe { list.Close() }.is_ok();
        let out = if recorded && closed { list.cast().ok() } else { None };
        park_prologue(number, (lease, list), Vec::new());
        out
    }

    pub(super) fn guides_ahead(&self, number: u64, list: &HostList) -> Option<ID3D12CommandList> {
        let ahead = crate::presentation::upscale::rr::ahead_of(list.id())?;
        let (lease, small) = self.open_prologue_list()?;
        crate::diag::card_time::open_engine_list_timing(&small, false, "layer: DLSS Ray Reconstruction's guides ahead of a title list");
        let recorded = crate::presentation::upscale::rr::record_ahead(&small, &ahead);
        if recorded {
            crate::diag::card_time::close_engine_list_timing(&small);
        }
        let closed = unsafe { small.Close() }.is_ok();
        let out = if recorded && closed { small.cast::<ID3D12CommandList>().ok() } else { None };
        park_prologue(number, (lease, small), Vec::new());
        out
    }

    pub(super) fn keep_ahead(&self, number: u64, list: &HostList) -> Option<ID3D12CommandList> {
        let starts = list.starts();
        if starts.is_empty() {
            return None;
        }
        let barriers = crate::submission::keep_contents::ahead(&starts);
        if barriers.is_empty() {
            return None;
        }
        let Some((lease, small)) = self.open_prologue_list() else {
            fail(format_args!("no host list to take kept ranges to their layouts ahead of a title list"));
        };
        crate::diag::card_time::open_engine_list_timing(&small, false, "layer: kept ranges to their layouts ahead of a title list");
        crate::submission::barriers::record_textures(&small, &barriers);
        crate::diag::card_time::close_engine_list_timing(&small);
        let closed = unsafe { small.Close() };
        let out = closed.ok().and_then(|()| small.cast::<ID3D12CommandList>().ok());
        park_prologue(number, (lease, small), Vec::new());
        match out {
            Some(out) => Some(out),
            None => fail(format_args!("the list taking kept ranges to their layouts ahead of a title list did not close")),
        }
    }

    pub(super) fn small_send_copies(&self, number: u64) -> Vec<crate::memory::shadow::OwnedSend> {
        let _zone = kelvaroq_tracy::zone!("small_send");
        let owned = if crate::memory::shadow::owned_sends_waiting() { crate::memory::shadow::owned_sends(number) } else { Vec::new() };
        if owned.is_empty() {
            return owned;
        }
        let (owned, up): (Vec<_>, Vec<_>) = owned.into_iter().partition(|send| send.copy.readback().is_some());
        if !up.is_empty() {
            let copies: Vec<CopyUp> = up
                .iter()
                .map(|send| CopyUp {
                    class: if send.copy.uploaded() { CopyClass::Object } else { CopyClass::Taken },
                    to: send.copy.buffer.clone(),
                    from: send.upload.clone(),
                    offset: send.offset,
                    at: 0,
                    len: send.len,
                })
                .collect();
            self.copy_send(number, &copies);
            for send in up {
                if send.own_buffer() {
                    retire(send.upload);
                }
                retire(send.copy);
            }
        }
        owned
    }

    pub(super) fn small_send_readbacks(&self, number: u64, owned: Vec<crate::memory::shadow::OwnedSend>) {
        if owned.is_empty() {
            return;
        }
        let _zone = kelvaroq_tracy::zone!("small_send: readback objects");
        self.batch_copies.count_prologue(owned.len());
        self.graphics_send(crate::submission::queue::host_queues::SEND_READBACK, |t| owned.iter().any(|send| t.names(std::sync::Arc::as_ptr(&send.copy) as usize)));
        let Some((lease, list)) = self.open_prologue_list() else {
            fail(format_args!("no host list to send readback objects' bytes up"));
        };
        crate::diag::card_time::open_engine_list_timing(&list, true, "layer: readback objects' bytes up");
        let in_call = holding();
        let sent = unsafe {
            (|| -> windows::core::Result<()> {
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }]);
                for send in &owned {
                    list.CopyBufferRegion(&send.copy.buffer, 0, &send.upload, send.offset, send.len);
                }
                if in_call {
                    let mut written: Vec<&ID3D12Resource> = Vec::new();
                    for send in &owned {
                        let buffer = &send.copy.buffer;
                        if decays(buffer) && !written.iter().any(|w| w.as_raw() == buffer.as_raw()) {
                            written.push(buffer);
                        }
                    }
                    end_of_call(&list, &written);
                }
                crate::diag::card_time::close_engine_list_timing(&list);
                crate::diag::submit_zones::time_engine_call(|| -> windows::core::Result<()> {
                    list.Close()?;
                    if in_call {
                        hold(list.cast()?);
                    } else {
                        self.execute_lists_from(super::frame_time::Origin::Small, crate::submission::queue::host_queues::GRAPHICS, &[Some(list.cast()?)]);
                    }
                    Ok(())
                })?;
                Ok(())
            })()
        };
        if let Err(e) = sent {
            fail(format_args!("readback objects' bytes could not be sent up ({e})"));
        }
        if !in_call {
            self.card_sent(crate::submission::queue::host_queues::GRAPHICS);
        }
        let mut held: Vec<std::sync::Arc<crate::memory::shadow::Shadow>> = Vec::new();
        for send in owned {
            if send.own_buffer() {
                retire(send.upload);
            }
            held.push(send.copy);
        }
        park_prologue(number, (lease, list), held);
    }

    pub(super) fn texture_send(&self, number: u64) {
        let _zone = kelvaroq_tracy::zone!("texture_send");
        self.mips_send(number);
        let defer = crate::textures::events::defer_detile() && super::issue::lining() && super::issue::records();
        if let Some(drained) = crate::textures::events::take(defer, |job| {
            super::issue::record(self, super::issue::Call::Detile(job));
        }) {
            self.texture_drain(number, drained);
        }
        let due = crate::textures::events::due();
        if !due.is_empty() {
            let began = std::time::Instant::now();
            for handle in due {
                crate::submission::descriptor::mirror_now(handle);
                crate::textures::events::tried(handle);
            }
            crate::textures::events::flips_took(began.elapsed().as_micros() as u64);
        }
        for (handle, hosted) in crate::textures::events::lingered(finished()) {
            if let Some(texture) = hosted.made()
                && crate::submission::descriptor::unmake_shown(handle, texture)
            {
                crate::submission::slotfree::nulled(
                    handle,
                    false,
                    || "a released texture of the registry".to_string(),
                    || "by the end of a linger".to_string(),
                );
                crate::textures::events::nulled();
            }
        }
    }

    fn texture_drain(&self, number: u64, drained: crate::textures::events::Drained) {
        for (handle, hosted) in drained.unbind {
            crate::textures::events::linger(handle, hosted, number);
        }
        if !drained.uploads.is_empty() {
            self.graphics_send(crate::submission::queue::host_queues::SEND_EVENT_TEXTURES, |_| false);
            let read = crate::textures::events::shader_read();
            let Some((lease, list)) = self.open_prologue_list() else {
                fail(format_args!("no host list for the texture events' uploads"));
            };
            crate::diag::card_time::open_engine_list_timing(&list, true, "layer: texture uploads");
            let in_call = holding();
            let mut seen = Met::new();
            let textures: Vec<(&crate::textures::events::Hosted, &ID3D12Resource)> = drained
                .uploads
                .iter()
                .map(|u| &*u.hosted)
                .filter(|h| seen.first(std::ptr::from_ref(*h) as usize))
                .filter_map(|h| Some((h, h.texture(crate::textures::events::Maker::Drain)?)))
                .collect();
            let to_copy: Vec<D3D12_RESOURCE_BARRIER> = textures
                .iter()
                .filter(|(h, _)| h.ready())
                .map(|(_, texture)| transition(texture, read, D3D12_RESOURCE_STATE_COPY_DEST))
                .collect();
            let to_read: Vec<D3D12_RESOURCE_BARRIER> =
                textures.iter().map(|(_, texture)| transition(texture, D3D12_RESOURCE_STATE_COPY_DEST, read)).collect();
            let sent = unsafe {
                (|| -> windows::core::Result<()> {
                    if !to_copy.is_empty() {
                        list.ResourceBarrier(&to_copy);
                    }
                    for upload in &drained.uploads {
                        let Some((buffer, copies)) = upload.copies() else { continue };
                        let Some(texture) = upload.hosted.made() else { continue };
                        for (subresource, footprint) in copies {
                            let to = D3D12_TEXTURE_COPY_LOCATION {
                                pResource: std::mem::transmute_copy(texture),
                                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: subresource },
                            };
                            let from = D3D12_TEXTURE_COPY_LOCATION {
                                pResource: std::mem::transmute_copy(buffer),
                                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
                            };
                            list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                        }
                    }
                    if !to_read.is_empty() {
                        list.ResourceBarrier(&to_read);
                    }
                    if in_call {
                        end_of_call(&list, &[]);
                    }
                    crate::diag::card_time::close_engine_list_timing(&list);
                    crate::diag::submit_zones::time_engine_call(|| -> windows::core::Result<()> {
                        list.Close()?;
                        if in_call {
                            hold(list.cast()?);
                        } else {
                            self.execute_lists_from(super::frame_time::Origin::Texture, crate::submission::queue::host_queues::GRAPHICS, &[Some(list.cast()?)]);
                        }
                        Ok(())
                    })?;
                    Ok(())
                })()
            };
            if let Err(e) = sent {
                fail(format_args!("the texture events' uploads could not be sent ({e})"));
            }
            for (h, _) in &textures {
                h.set_sent(number);
            }
            park_prologue(number, (lease, list), Vec::new());
            if !in_call {
                self.card_sent(crate::submission::queue::host_queues::GRAPHICS);
            }
        }
        for upload in drained.uploads {
            if let Some(buffer) = upload.buffer() {
                retire(buffer);
            }
        }
        for handle in drained.mirrors {
            crate::submission::descriptor::mirror_now(handle);
        }
    }

    fn mips_send(&self, number: u64) {
        let options = mip_slots::options();
        let began = options.timing.then(std::time::Instant::now);
        crate::textures::mips::submission();
        let ops = crate::textures::mips::take();
        if ops.is_empty() {
            if let Some(start) = began {
                mip_slots::Drain::default().report(number, start);
            }
            return;
        }
        let look = mip_slots::elapsed(began);
        let _zone = kelvaroq_tracy::zone!("mips: the handles' copies");
        self.graphics_send(crate::submission::queue::host_queues::SEND_MIP_HANDLES, |_| false);
        let Some((lease, list)) = self.open_prologue_list() else {
            fail(format_args!("no host list for the mip handles' copies"));
        };
        crate::diag::card_time::open_engine_list_timing(&list, true, "layer: mip handles' copies");
        let mut seen = mip_plan::MipTargets::new(mip_plan::mip_index());
        let mut record = MipList { list: &list, barriers: Vec::new(), buffers: Vec::new(), shows: Vec::new(), kept: Vec::new() };
        mip_plan::replay(&ops, &mut seen, &mut record);
        let MipList { buffers, mut shows, kept, .. } = record;
        let sent = unsafe {
            (|| -> windows::core::Result<()> {
                crate::diag::card_time::close_engine_list_timing(&list);
                crate::diag::submit_zones::time_engine_call(|| -> windows::core::Result<()> {
                    list.Close()?;
                    self.execute_lists_from(super::frame_time::Origin::Texture, crate::submission::queue::host_queues::GRAPHICS, &[Some(list.cast()?)]);
                    Ok(())
                })?;
                Ok(())
            })()
        };
        if let Err(e) = sent {
            fail(format_args!("the mip handles' copies could not be sent ({e})"));
        }
        for s in seen.met() {
            s.texture.drained();
        }
        for (handle, new, old) in kept {
            if crate::textures::events::handle_refused(handle, &new) {
                crate::textures::mips::copy_refused(handle, &new, &old);
            } else {
                shows.push((handle, None, new));
            }
        }
        let copied = mip_slots::elapsed(began);
        let mut streamed = 0;
        for (handle, change, hosted) in &shows {
            hosted.set_sent(number);
            if let Some(change) = change {
                streamed += 1;
                let in_pc = || hosted.made().is_some_and(crate::textures::heap::is_in_pc);
                crate::textures::mips::timing::resident(
                    *handle, *change, number, std::sync::Arc::as_ptr(hosted) as usize, in_pc,
                );
            }
            crate::textures::events::handle_sent(*handle, hosted);
            if mip_slots::notify_loaded(options.streamed, *change) {
                crate::textures::mips::sent(*handle);
            }
        }
        park_prologue(number, (lease, list), Vec::new());
        self.card_sent(crate::submission::queue::host_queues::GRAPHICS);
        for buffer in buffers {
            retire(buffer);
        }
        drop(seen);
        drop(ops);
        let before = mip_slots::elapsed(began);
        let count = shows.len();
        let (slots, batch) = mip_slots::rebuild(shows, options.wide);
        if let Some(start) = began {
            mip_slots::Drain {
                look,
                copied,
                before,
                switches: count,
                streamed,
                slots,
                batch,
            }
            .report(number, start);
        }
    }

    pub(super) fn object_send(&self, number: u64) {
        let _zone = kelvaroq_tracy::zone!("object_send");
        let preparing = crate::diag::load_stall::stamp();
        let uploads = crate::textures::events::take_objects();
        if uploads.is_empty() {
            return;
        }
        self.graphics_send(crate::submission::queue::host_queues::SEND_OBJECT_TEXTURES, |t| uploads.iter().any(|u| t.textures.contains_key(&(std::sync::Arc::as_ptr(&u.host) as usize))));
        let mut seen = Met::new();
        let mut to_copy = Vec::new();
        let mut back = Vec::new();
        for u in &uploads {
            if !seen.first(std::sync::Arc::as_ptr(&u.host) as usize) {
                continue;
            }
            crate::submission::barriers::bracket_into(
                &u.host,
                crate::submission::barriers::ACCESS_COPY_DEST,
                &mut to_copy,
                &mut back,
            );
        }
        let Some((lease, list)) = self.open_prologue_list() else {
            fail(format_args!("no host list for the texture events' uploads into texture objects"));
        };
        crate::diag::card_time::open_engine_list_timing(&list, true, "layer: uploads into texture objects");
        let sent = unsafe {
            (|| -> windows::core::Result<()> {
                crate::submission::barriers::record_textures(&list, &to_copy);
                for u in &uploads {
                    for &(subresource, footprint) in &u.copies {
                        let to = D3D12_TEXTURE_COPY_LOCATION {
                            pResource: std::mem::transmute_copy(&u.host.texture),
                            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: subresource },
                        };
                        let from = D3D12_TEXTURE_COPY_LOCATION {
                            pResource: std::mem::transmute_copy(&u.buffer),
                            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
                        };
                        list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                    }
                }
                crate::submission::barriers::record_textures(&list, &back);
                crate::diag::card_time::close_engine_list_timing(&list);
                crate::diag::submit_zones::time_engine_call(|| -> windows::core::Result<()> {
                    list.Close()?;
                    crate::diag::load_stall::object_prepared(preparing);
                    self.execute_lists_from(super::frame_time::Origin::Object, crate::submission::queue::host_queues::GRAPHICS, &[Some(list.cast()?)]);
                    Ok(())
                })?;
                Ok(())
            })()
        };
        if let Err(e) = sent {
            fail(format_args!("the texture events' uploads into texture objects could not be sent ({e})"));
        }
        park_prologue(number, (lease, list), Vec::new());
        self.card_sent(crate::submission::queue::host_queues::GRAPHICS);
        for u in uploads {
            retire(u.buffer);
            retire(u.host);
        }
    }

    pub(crate) fn read_now(
        &self,
        texture: &ID3D12Resource,
        parts: &[(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)],
        total: u64,
    ) -> Option<Vec<u8>> {
        struct Own {
            list: Prelude,
            fence: ID3D12Fence,
            event: HANDLE,
            sent: u64,
        }
        unsafe impl Send for Own {}
        static OWN: Mutex<Option<Own>> = Mutex::new(None);
        let _zone = kelvaroq_tracy::zone!("mips: a level read back");
        super::ahead::observe(super::ahead::Observe::Read);
        super::issue::drain(super::issue::Why::ReadNow);
        let mut own = OWN.lock().unwrap_or_else(|e| e.into_inner());
        if own.is_none() {
            let list = self.own_pair()?;
            *own = unsafe {
                let fence: ID3D12Fence = self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?;
                let event = CreateEventW(None, false, false, None).ok()?;
                Some(Own { list, fence, event, sent: 0 })
            };
        }
        let o = own.as_mut()?;
        let buffer = self.read_back_buffer(Pool::ReadBack, total)?;
        o.sent += 1;
        let ((allocator, list), fence, event, sent) = (&o.list, &o.fence, o.event, o.sent);
        let ran = unsafe {
            (|| -> windows::core::Result<()> {
                allocator.Reset()?;
                list.Reset(allocator, None)?;
                for (sub, footprint) in parts {
                    let to = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(&buffer),
                        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *footprint },
                    };
                    let from = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(texture),
                        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: *sub },
                    };
                    list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                }
                list.Close()?;
                let graphics = &self.queues[crate::submission::queue::host_queues::GRAPHICS];
                self.execute_lists_from(super::frame_time::Origin::ReadNow, crate::submission::queue::host_queues::GRAPHICS, &[Some(list.cast::<ID3D12CommandList>()?)]);
                super::issue::signal(graphics, fence, sent, "a level read back could not be followed by a signal")?;
                self.card_sent(crate::submission::queue::host_queues::GRAPHICS);
                fence.SetEventOnCompletion(sent, event)?;
                let _waiting = kelvaroq_tracy::zone!("wait: the card (a level read back)");
                WaitForSingleObject(event, INFINITE);
                Ok(())
            })()
        };
        if let Err(e) = ran {
            tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "mips: a level could not be read back from the card");
            return None;
        }
        let mut data = std::ptr::null_mut();
        let read = D3D12_RANGE { Begin: 0, End: total as usize };
        let written = D3D12_RANGE::default();
        unsafe {
            buffer.Map(0, Some(&raw const read), Some(&mut data)).ok()?;
            let bytes = std::slice::from_raw_parts(data.cast::<u8>(), total as usize).to_vec();
            buffer.Unmap(0, Some(&raw const written));
            Some(bytes)
        }
    }

    pub(crate) fn tiles_send(&self, unmaps: bool, send: Box<dyn FnOnce(&ID3D12CommandQueue) + Send>) {
        self.flush_held_prologue();
        if unmaps {
            self.graphics_send(crate::submission::queue::host_queues::SEND_TILES, |_| false);
        } else {
            self.sends_made.store(true, Ordering::Relaxed);
        }
        super::issue::put(self, super::issue::Call::Tiles(send));
    }

    pub(crate) fn geometry_tiles_sent(&self) {
        let value = self.tiles_sent.load(Ordering::Relaxed) + 1;
        let graphics = &self.queues[crate::submission::queue::host_queues::GRAPHICS];
        let failed = "the tile mappings' fence could not be signalled on the graphics queue";
        if let Err(e) = super::issue::signal(graphics, &self.tiles_fence, value, failed) {
            fail(format_args!("{failed} ({e})"));
        }
        self.tiles_sent.store(value, Ordering::Relaxed);
    }
}
