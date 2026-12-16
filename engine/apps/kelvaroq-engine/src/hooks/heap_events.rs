// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering, fence};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};

use kelvaroq_game::hooks::{GuestFunction, HeapWriteEvents};
use kelvaroq_hle::memory::fed_heap::{self, Event};

static BUILD_TABLE: OnceLock<(HeapWriteEvents, usize)> = OnceLock::new();

static TRAMPOLINES: [AtomicUsize; 18] = [const { AtomicUsize::new(0) }; 18];
const ROW_WRITE_BACK: usize = 0;
const ROW_FLIP: usize = 1;
const ROW_LISTS_ENQUEUE: usize = 2;
const ROW_BATCH_ENQUEUE: usize = 3;
const ROW_KICK: usize = 4;
const ROW_ASYNC_KICK: usize = 5;
const ROW_PHASE_END: usize = 6;
const ROW_MATERIAL_CREATE: usize = 7;
const ROW_PARAM_SET: usize = 8;
const ROW_TEXTURE_SET: usize = 9;
const ROW_TEXTURES_REBUILD: usize = 10;
const ROW_MATERIAL_BIND: usize = 11;
const ROW_RECORD_REBUILD: usize = 12;
const ROW_DRAW_RECORD: usize = 13;
const ROW_BATCH_DISCARD: usize = 14;
const ROW_VIEW_FINISH: usize = 15;
const ROW_PARAM_COPY: usize = 16;
#[cfg(feature = "diagnostics")]
const ROW_HIT_RECORD: usize = 17;

unsafe fn fetch_trampoline<F: Copy>(row: usize) -> F {
    let at = TRAMPOLINES[row].load(Ordering::Acquire);
    unsafe { std::mem::transmute_copy(&at) }
}

unsafe fn read_guest<T: Copy>(address: usize) -> T {
    unsafe { (address as *const T).read_unaligned() }
}

unsafe fn read_guest_global<T: Copy>(address: usize) -> T {
    unsafe { (address as *const T).read_volatile() }
}

static ANOMALY_COUNTS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
const COUNT_CUT_WALKS: usize = 0;
const COUNT_STRAY_PAGES: usize = 1;
const COUNT_OLD_MARKS: usize = 2;
const COUNT_KICK_DROP: usize = 3;
const COUNT_PHASE_END_DROP: usize = 4;
const COUNT_ASYNC_KICK_BYTES: usize = 5;
const COUNT_CONTENDED_BINDS: usize = 6;
const COUNT_BLOCKED_BINDS: usize = 7;

fn count_anomaly(what: usize, n: u64) {
    ANOMALY_COUNTS[what].fetch_add(n, Ordering::Relaxed);
}

const FLIPS_BETWEEN_REPORTS: u64 = 300;
static FLIP_COUNT: AtomicU64 = AtomicU64::new(0);

const WALK_STEP_LIMIT: usize = 1 << 16;

struct TransientPool {
    base: usize,
    page: usize,
    marks: Box<[AtomicUsize]>,
}

impl TransientPool {
    fn mark_slot(&self, memory: usize) -> Option<&AtomicUsize> {
        let offset = memory.wrapping_sub(self.base);
        if offset % self.page != 0 {
            return None;
        }
        self.marks.get(offset / self.page)
    }
}

struct PageMarks {
    heaps: Mutex<[(usize, usize); 3]>,
    pool: OnceLock<TransientPool>,
}

static PAGE_MARKS: PageMarks = PageMarks { heaps: Mutex::new([(0, 0); 3]), pool: OnceLock::new() };

impl PageMarks {
    fn note_job_flush(&self, i: usize, base: usize, end: usize) {
        self.heaps.lock().unwrap_or_else(PoisonError::into_inner)[i] = (base, end);
    }

    fn take_job_end(&self, i: usize, base: usize) -> Option<usize> {
        let (of, end) = std::mem::take(&mut self.heaps.lock().unwrap_or_else(PoisonError::into_inner)[i]);
        (of == base && base != 0).then_some(end)
    }

    fn transient_pool(&self, t: &HeapWriteEvents, image: usize) -> Option<&TransientPool> {
        if let Some(pool) = self.pool.get() {
            return Some(pool);
        }
        let tp = &t.transient;
        let (base, page, count) = unsafe {
            (
                read_guest_global::<usize>(image + tp.pool_base),
                read_guest_global::<u32>(image + tp.page_size) as usize,
                read_guest_global::<u32>(image + tp.page_count) as usize,
            )
        };
        if base == 0 || page == 0 || count == 0 {
            return None;
        }
        let marks = (0..count).map(|_| AtomicUsize::new(0)).collect();
        let _ = self.pool.set(TransientPool { base, page, marks });
        self.pool.get()
    }
}

extern "system" fn seal_write_back(address: usize, len: usize) -> u64 {
    let original: extern "system" fn(usize, usize) -> u64 = unsafe { fetch_trampoline(ROW_WRITE_BACK) };
    if !fed_heap::on() {
        return original(address, len);
    }
    if let Some((t, image)) = BUILD_TABLE.get() {
        if len > 0 {
            fed_heap::written(address, len, Event::WriteBack);
        }
        let f = &t.frame_heaps;
        for (i, &heap) in f.written_back.iter().enumerate() {
            let base: usize = unsafe { read_guest_global(image + f.base + size_of::<u64>() * heap) };
            if base != 0 && base == address {
                PAGE_MARKS.note_job_flush(i, base, address + len);
            }
        }
    }
    original(address, len)
}

extern "system" fn seal_on_flip() -> u64 {
    let original: extern "system" fn() -> u64 = unsafe { fetch_trampoline(ROW_FLIP) };
    kelvaroq_hle::reflex::frame_built();
    if !fed_heap::on() {
        return original();
    }
    if let Some((t, image)) = BUILD_TABLE.get() {
        unsafe { seal_flip_gaps(t, *image) };
        let flips = FLIP_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
        if flips % FLIPS_BETWEEN_REPORTS == 0 {
            log_anomalies();
        }
    }
    original()
}

unsafe fn seal_flip_gaps(t: &HeapWriteEvents, image: usize) {
    let f = &t.frame_heaps;
    for (i, &heap) in f.written_back.iter().enumerate() {
        let (base, state) = unsafe {
            (
                read_guest_global::<usize>(image + f.base + size_of::<u64>() * heap),
                read_guest_global::<u64>(image + f.state + size_of::<u64>() * heap),
            )
        };
        let start = PAGE_MARKS.take_job_end(i, base).unwrap_or(base);
        let end = base + (state as u32) as usize;
        if base != 0 && end > start {
            fed_heap::written(start, end - start, Event::Flip);
        }
    }
    let mut cards = Vec::with_capacity(f.cards.len() * f.buffer_slots);
    for &heap in &f.cards {
        unsafe {
            let count = (read_guest_global::<u32>(image + f.counts + size_of::<u32>() * heap) as usize).min(f.buffer_slots);
            let size = read_guest_global::<u32>(image + f.sizes + size_of::<u32>() * heap) as usize;
            for slot in 0..count {
                let buffer: usize = read_guest_global(image + f.buffers + f.buffer_stride * heap + size_of::<u64>() * slot);
                if buffer != 0 && size != 0 {
                    cards.push((buffer, buffer + size));
                }
            }
        }
    }
    fed_heap::cards_own(&cards);
    fed_heap::flipped();
}

fn log_anomalies() {
    let n = |i: usize| ANOMALY_COUNTS[i].load(Ordering::Relaxed);
    tracing::debug!(
        "heap events: since the start: page walks stopped at the pool's length {}, pages or cursors outside the \
         pool {}, marks of a page's earlier lifetime {}; bytes below the trimmed cursor at the nested enqueue: \
         kicks {}, ends of phase {}; transient bytes allocated inside an async kick {}; material binds ended while a \
         material setter ran {}, waiting for a setter of the bound material {}",
        n(COUNT_CUT_WALKS),
        n(COUNT_STRAY_PAGES),
        n(COUNT_OLD_MARKS),
        n(COUNT_KICK_DROP),
        n(COUNT_PHASE_END_DROP),
        n(COUNT_ASYNC_KICK_BYTES),
        n(COUNT_CONTENDED_BINDS),
        n(COUNT_BLOCKED_BINDS),
    );
}

unsafe fn visit_freed_pages(t: &HeapWriteEvents, image: usize, batch: usize, each: impl FnMut(Option<&TransientPool>, usize, usize)) {
    let tp = &t.transient;
    unsafe { visit_page_chains(t, image, batch, tp.entry_freed_at, tp.page_next_at, each) };
}

unsafe fn visit_page_chains(
    t: &HeapWriteEvents,
    image: usize,
    batch: usize,
    head_at: usize,
    next_at: usize,
    mut each: impl FnMut(Option<&TransientPool>, usize, usize),
) {
    let tp = &t.transient;
    let pool = PAGE_MARKS.transient_pool(t, image);
    let page = pool.map_or_else(|| unsafe { read_guest_global::<u32>(image + tp.page_size) } as usize, |p| p.page);
    if batch == 0 || page == 0 {
        return;
    }
    let most = pool.map_or(WALK_STEP_LIMIT, |p| p.marks.len());
    let (mut entries, mut pages) = (0, 0);
    unsafe {
        let mut entry: usize = read_guest(batch + tp.batch_entries_at);
        while entry != 0 {
            entries += 1;
            if entries > WALK_STEP_LIMIT {
                count_anomaly(COUNT_CUT_WALKS, 1);
                return;
            }
            let mut record: usize = read_guest(entry + head_at);
            while record != 0 {
                pages += 1;
                if pages > most {
                    count_anomaly(COUNT_CUT_WALKS, 1);
                    return;
                }
                each(pool, read_guest(record + tp.page_memory_at), page);
                record = read_guest(record + next_at);
            }
            entry = read_guest(entry + tp.entry_next_at);
        }
    }
}

unsafe fn seal_freed_pages(t: &HeapWriteEvents, image: usize, batch: usize) {
    unsafe { visit_freed_pages(t, image, batch, seal_released_page) };
}

#[derive(Clone, Copy, Default)]
struct HeldPages {
    kept: usize,
    left: Option<(usize, usize)>,
}

static KEPT_BY_CONTEXT: Mutex<BTreeMap<usize, (usize, usize)>> = Mutex::new(BTreeMap::new());

unsafe fn seal_enqueued_pages(t: &HeapWriteEvents, image: usize, batch: usize, held: HeldPages) {
    let tp = &t.transient;
    let mut freed = Vec::new();
    unsafe {
        visit_freed_pages(t, image, batch, |pool, memory, page| {
            freed.push(memory);
            seal_released_page(pool, memory, page);
        });
        visit_page_chains(t, image, batch, tp.entry_taken_at, tp.page_next_taken_at, |_, memory, page| {
            if memory != 0 && memory != held.kept && !freed.contains(&memory) {
                fed_heap::written(memory, page, Event::TransientRetired);
            }
        });
    }
    if let Some((memory, cursor)) = held.left
        && cursor > memory
        && let Some(mark) = PAGE_MARKS.transient_pool(t, image).and_then(|p| p.mark_slot(memory))
        && mark.load(Ordering::Acquire) == cursor
    {
        fed_heap::written(memory, cursor - memory, Event::TransientRetired);
    }
}

fn seal_released_page(pool: Option<&TransientPool>, memory: usize, page: usize) {
    if memory == 0 {
        count_anomaly(COUNT_STRAY_PAGES, 1);
        return;
    }
    let end = memory + page;
    let mark = match pool.and_then(|p| p.mark_slot(memory)) {
        Some(mark) => mark.swap(0, Ordering::AcqRel),
        None => {
            count_anomaly(COUNT_STRAY_PAGES, 1);
            0
        }
    };
    let top = match mark {
        0 => end,
        m if (memory..=end).contains(&m) => m,
        _ => {
            count_anomaly(COUNT_OLD_MARKS, 1);
            end
        }
    };
    if top > memory {
        fed_heap::written(memory, top - memory, Event::TransientRelease);
    }
}

#[derive(Clone, Copy)]
struct PageSnapshot {
    record: usize,
    memory: usize,
    cursor: usize,
    left: usize,
}

unsafe fn read_page_snapshot(t: &HeapWriteEvents, cmdbuf: usize) -> PageSnapshot {
    let tp = &t.transient;
    unsafe {
        let record: usize = read_guest(cmdbuf + tp.page_at);
        PageSnapshot {
            record,
            memory: if record == 0 { 0 } else { read_guest(record + tp.page_memory_at) },
            cursor: read_guest(cmdbuf + tp.cursor_at),
            left: read_guest::<u32>(cmdbuf + tp.left_at) as usize,
        }
    }
}

fn trim_cursor(t: &HeapWriteEvents, state: PageSnapshot) -> usize {
    state.cursor - (state.cursor % t.transient.trim).min(state.left)
}

unsafe fn seal_kept_page(t: &HeapWriteEvents, image: usize, cmdbuf: usize) -> Option<PageSnapshot> {
    let state = unsafe { read_page_snapshot(t, cmdbuf) };
    if state.record == 0 {
        return None;
    }
    let pool = PAGE_MARKS.transient_pool(t, image)?;
    let end = state.memory + pool.page;
    if state.memory == 0 || !(state.memory..=end).contains(&state.cursor) {
        count_anomaly(COUNT_STRAY_PAGES, 1);
        return None;
    }
    let previous = match pool.mark_slot(state.memory) {
        Some(mark) => mark.swap(state.cursor, Ordering::AcqRel),
        None => {
            count_anomaly(COUNT_STRAY_PAGES, 1);
            0
        }
    };
    let top = match previous {
        0 => end,
        m if (state.cursor..=end).contains(&m) => m,
        _ => {
            count_anomaly(COUNT_OLD_MARKS, 1);
            end
        }
    };
    if top > state.cursor {
        fed_heap::written(state.cursor, top - state.cursor, Event::TransientKick);
    }
    Some(state)
}

#[derive(Clone, Copy)]
struct PendingKick {
    cmdbuf: usize,
    entry: PageSnapshot,
    below_trim: usize,
}

thread_local! {
    static PENDING_KICK: Cell<Option<PendingKick>> = const { Cell::new(None) };
}

struct PendingKickGuard(Option<PendingKick>);

impl PendingKickGuard {
    fn new(keeping: PendingKick) -> Self {
        PendingKickGuard(PENDING_KICK.replace(Some(keeping)))
    }
}

impl Drop for PendingKickGuard {
    fn drop(&mut self) {
        PENDING_KICK.set(self.0);
    }
}

unsafe fn note_pending_kick(t: &HeapWriteEvents, cmdbuf: usize, below_trim: usize) -> PendingKickGuard {
    PendingKickGuard::new(PendingKick { cmdbuf, entry: unsafe { read_page_snapshot(t, cmdbuf) }, below_trim })
}

unsafe fn seal_kept_at_enqueue(t: &HeapWriteEvents, image: usize, keeping: PendingKick) -> HeldPages {
    let now = unsafe { seal_kept_page(t, image, keeping.cmdbuf) };
    let mut last = KEPT_BY_CONTEXT.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(now) = now else {
        last.remove(&keeping.cmdbuf);
        return HeldPages::default();
    };
    let before = last.insert(keeping.cmdbuf, (now.memory, now.cursor));
    drop(last);
    if now.record == keeping.entry.record {
        let expected = trim_cursor(t, keeping.entry);
        if now.cursor < expected {
            count_anomaly(keeping.below_trim, (expected - now.cursor) as u64);
        }
    }
    HeldPages { kept: now.memory, left: before.filter(|b| b.0 != now.memory) }
}

extern "system" fn seal_lists_enqueue(batch: usize, b: usize, c: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { fetch_trampoline(ROW_LISTS_ENQUEUE) };
    if !fed_heap::on() {
        return original(batch, b, c);
    }
    if let Some((t, image)) = BUILD_TABLE.get() {
        let held = PENDING_KICK.take().map_or_else(HeldPages::default, |keeping| unsafe { seal_kept_at_enqueue(t, *image, keeping) });
        unsafe { seal_enqueued_pages(t, *image, batch, held) };
    }
    original(batch, b, c)
}

extern "system" fn seal_batch_enqueue(queue: usize, batch: usize, c: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { fetch_trampoline(ROW_BATCH_ENQUEUE) };
    if !fed_heap::on() {
        return original(queue, batch, c);
    }
    if let Some((t, image)) = BUILD_TABLE.get() {
        unsafe { seal_freed_pages(t, *image, batch) };
    }
    original(queue, batch, c)
}

extern "system" fn unmark_discarded_batch(queue: usize, batch: usize) -> u64 {
    let original: extern "system" fn(usize, usize) -> u64 = unsafe { fetch_trampoline(ROW_BATCH_DISCARD) };
    if !fed_heap::on() {
        return original(queue, batch);
    }
    if let Some((t, image)) = BUILD_TABLE.get() {
        unsafe {
            visit_freed_pages(t, *image, batch, |pool, memory, _| {
                if let Some(mark) = pool.and_then(|p| p.mark_slot(memory)) {
                    mark.store(0, Ordering::Release);
                }
            })
        };
    }
    original(queue, batch)
}

extern "system" fn note_kick(cmdbuf: usize, token: usize, ctx: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { fetch_trampoline(ROW_KICK) };
    if !fed_heap::on() {
        return original(cmdbuf, token, ctx);
    }
    let _note = BUILD_TABLE.get().map(|(t, _)| unsafe { note_pending_kick(t, cmdbuf, COUNT_KICK_DROP) });
    original(cmdbuf, token, ctx)
}

extern "system" fn note_phase_end(ctx: usize) -> u64 {
    let original: extern "system" fn(usize) -> u64 = unsafe { fetch_trampoline(ROW_PHASE_END) };
    if !fed_heap::on() {
        return original(ctx);
    }
    let _note = BUILD_TABLE.get().and_then(|(t, _)| {
        let tp = &t.transient;
        unsafe {
            (read_guest::<u8>(ctx + tp.submit_flag_at) == tp.submit_flag)
                .then(|| note_pending_kick(t, ctx + tp.context_cmdbuf_at, COUNT_PHASE_END_DROP))
        }
    });
    original(ctx)
}

extern "system" fn seal_async_kick(cmdbuf: usize, token: usize, cctx: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { fetch_trampoline(ROW_ASYNC_KICK) };
    if !fed_heap::on() {
        return original(cmdbuf, token, cctx);
    }
    let Some((t, image)) = BUILD_TABLE.get() else {
        return original(cmdbuf, token, cctx);
    };
    let entry = unsafe { seal_kept_page(t, *image, cmdbuf) };
    let result = original(cmdbuf, token, cctx);
    if let Some(entry) = entry {
        let now = unsafe { read_page_snapshot(t, cmdbuf) };
        let expected = trim_cursor(t, entry);
        if now.record == entry.record && now.cursor < expected {
            fed_heap::written(now.cursor, entry.cursor - now.cursor, Event::TransientKick);
            if let Some(mark) = PAGE_MARKS.transient_pool(t, *image).and_then(|p| p.mark_slot(entry.memory)) {
                mark.store(now.cursor, Ordering::Release);
            }
            count_anomaly(COUNT_ASYNC_KICK_BYTES, (expected - now.cursor) as u64);
        }
    }
    result
}

struct MaterialInstances {
    shader: usize,
    handles: usize,
    blocks: usize,
    slots: usize,
}

unsafe fn read_material_instances(t: &HeapWriteEvents, material: usize) -> Option<MaterialInstances> {
    let m = &t.materials;
    if material == 0 {
        return None;
    }
    unsafe {
        let p: usize = read_guest(material);
        if p == 0 {
            return None;
        }
        let shader: usize = read_guest(p);
        if shader == 0 {
            return None;
        }
        Some(MaterialInstances {
            shader,
            handles: read_guest(material + m.handles_at),
            blocks: usize::from(read_guest::<u8>(shader + m.block_count_at)),
            slots: usize::from(read_guest::<u8>(p + m.table_slots_at)),
        })
    }
}

fn locate_handle(t: &HeapWriteEvents, of: &MaterialInstances, i: usize) -> usize {
    of.handles + t.materials.handle * i
}

unsafe fn read_stamp(t: &HeapWriteEvents, of: &MaterialInstances, i: usize) -> u64 {
    unsafe { read_guest(locate_handle(t, of, i) + t.materials.stamp_at) }
}

unsafe fn seal_block(t: &HeapWriteEvents, of: &MaterialInstances, k: usize) {
    if k >= of.blocks {
        return;
    }
    unsafe {
        let sizes: usize = read_guest(of.shader + t.materials.block_sizes_at);
        if sizes == 0 {
            return;
        }
        let size = usize::from(read_guest::<u16>(sizes + size_of::<u16>() * k));
        let ptr: usize = read_guest(locate_handle(t, of, k));
        if ptr != 0 && size != 0 {
            fed_heap::written(ptr, size, Event::Material);
        }
    }
}

unsafe fn seal_index_table(t: &HeapWriteEvents, of: &MaterialInstances) {
    if of.slots == 0 {
        return;
    }
    let ptr: usize = unsafe { read_guest(locate_handle(t, of, of.blocks)) };
    if ptr != 0 {
        fed_heap::written(ptr, t.materials.table_slot * of.slots, Event::Material);
    }
}

struct RunningSetters {
    materials: Mutex<Vec<usize>>,
    done: Condvar,
}

static RUNNING_SETTERS: RunningSetters = RunningSetters { materials: Mutex::new(Vec::new()), done: Condvar::new() };

static SETTER_COUNT: AtomicUsize = AtomicUsize::new(0);

struct SetterGuard(usize);

impl SetterGuard {
    fn new(material: usize) -> Self {
        let mut materials = RUNNING_SETTERS.materials.lock().unwrap_or_else(PoisonError::into_inner);
        materials.push(material);
        SETTER_COUNT.fetch_add(1, Ordering::SeqCst);
        SetterGuard(material)
    }
}

impl Drop for SetterGuard {
    fn drop(&mut self) {
        let mut materials = RUNNING_SETTERS.materials.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(i) = materials.iter().position(|&m| m == self.0) {
            materials.swap_remove(i);
        }
        SETTER_COUNT.fetch_sub(1, Ordering::SeqCst);
        drop(materials);
        RUNNING_SETTERS.done.notify_all();
    }
}

fn wait_for_setters(material: usize) {
    count_anomaly(COUNT_CONTENDED_BINDS, 1);
    let mut materials = RUNNING_SETTERS.materials.lock().unwrap_or_else(PoisonError::into_inner);
    if !materials.contains(&material) {
        return;
    }
    count_anomaly(COUNT_BLOCKED_BINDS, 1);
    while materials.contains(&material) {
        materials = RUNNING_SETTERS.done.wait(materials).unwrap_or_else(PoisonError::into_inner);
    }
}

fn seal_material(material: usize, blocks: bool, table: bool) {
    let Some((t, _)) = BUILD_TABLE.get() else {
        return;
    };
    unsafe {
        let Some(of) = read_material_instances(t, material).filter(|of| of.handles != 0) else {
            return;
        };
        if blocks {
            for k in 0..of.blocks {
                seal_block(t, &of, k);
            }
        }
        if table {
            seal_index_table(t, &of);
        }
    }
}

extern "system" fn seal_created_material(material: usize) -> u64 {
    let original: extern "system" fn(usize) -> u64 = unsafe { fetch_trampoline(ROW_MATERIAL_CREATE) };
    if !fed_heap::on() {
        return original(material);
    }
    let result = original(material);
    seal_material(material, true, true);
    result
}

extern "system" fn seal_set_param(material: usize, param: usize, source: usize, size: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { fetch_trampoline(ROW_PARAM_SET) };
    if !fed_heap::on() {
        return original(material, param, source, size);
    }
    let _setting = SetterGuard::new(material);
    let result = original(material, param, source, size);
    let param = param & 0xff;
    if param != 0
        && let Some((t, _)) = BUILD_TABLE.get()
    {
        let m = &t.materials;
        unsafe {
            if let Some(of) = read_material_instances(t, material).filter(|of| of.handles != 0) {
                let params: usize = read_guest(of.shader + m.params_at);
                if params != 0 {
                    let k = read_guest::<u16>(params + m.param_stride * (param - 1) + m.param_block_at);
                    seal_block(t, &of, usize::from(k));
                }
            }
        }
    }
    result
}

extern "system" fn seal_copied_param(material: usize, param: usize, source: usize, source_param: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { fetch_trampoline(ROW_PARAM_COPY) };
    if !fed_heap::on() {
        return original(material, param, source, source_param);
    }
    let result = original(material, param, source, source_param);
    let param = param & 0xff;
    if param != 0
        && let Some((t, _)) = BUILD_TABLE.get()
    {
        let m = &t.materials;
        unsafe {
            if let Some(of) = read_material_instances(t, material).filter(|of| of.handles != 0) {
                let params: usize = read_guest(of.shader + m.params_at);
                if params != 0 {
                    let record = params + m.param_stride * (param - 1);
                    if read_guest::<u8>(record + m.param_kind_at) == m.param_constant {
                        seal_block(t, &of, usize::from(read_guest::<u16>(record + m.param_block_at)));
                    }
                }
            }
        }
    }
    result
}

extern "system" fn seal_set_texture_index(material: usize, slot: usize) -> u64 {
    let original: extern "system" fn(usize, usize) -> u64 = unsafe { fetch_trampoline(ROW_TEXTURE_SET) };
    if !fed_heap::on() {
        return original(material, slot);
    }
    let setting = SetterGuard::new(material);
    let result = original(material, slot);
    seal_material(material, false, true);
    drop(setting);
    result
}

extern "system" fn seal_rebuilt_texture_indices(material: usize) -> u64 {
    let original: extern "system" fn(usize) -> u64 = unsafe { fetch_trampoline(ROW_TEXTURES_REBUILD) };
    if !fed_heap::on() {
        return original(material);
    }
    let setting = SetterGuard::new(material);
    let result = original(material);
    seal_material(material, false, true);
    drop(setting);
    result
}

extern "system" fn seal_before_bind(material: usize, ctx: usize, descriptor: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { fetch_trampoline(ROW_MATERIAL_BIND) };
    if !fed_heap::on() || descriptor == 0 {
        return original(material, ctx, descriptor);
    }
    if let Some((t, _)) = BUILD_TABLE.get() {
        let m = &t.materials;
        unsafe {
            if let Some(of) = read_material_instances(t, material).filter(|of| of.handles != 0) {
                let root: u8 = read_guest(descriptor + m.bind_root_at);
                let view: u8 = read_guest(descriptor + m.bind_view_at);
                if (root != m.no_root_constant || view != 0) && of.slots != 0 {
                    #[cfg(feature = "diagnostics")]
                    count_table_slots(kelvaroq_hle::diag::table_slots::TABLE_AT_DRAW_BIND, material, &of);
                    if read_stamp(t, &of, of.blocks) == 0 {
                        seal_index_table(t, &of);
                    }
                }
                let textures = usize::from(read_guest::<u8>(descriptor + m.bind_textures_at));
                let blocks_at = descriptor + m.bind_textures_at + 1 + textures;
                let named = usize::from(read_guest::<u8>(blocks_at));
                for j in 0..named {
                    let k = usize::from(read_guest::<u8>(blocks_at + 1 + j));
                    if k < of.blocks && read_stamp(t, &of, k) == 0 {
                        seal_block(t, &of, k);
                    }
                }
            }
        }
    }
    let result = original(material, ctx, descriptor);
    fence(Ordering::SeqCst);
    if SETTER_COUNT.load(Ordering::Relaxed) != 0 {
        wait_for_setters(material);
    }
    result
}

#[cfg(feature = "diagnostics")]
unsafe fn count_table_slots(place: usize, material: usize, of: &MaterialInstances) {
    let Some((t, image)) = BUILD_TABLE.get() else {
        return;
    };
    if of.slots == 0 {
        return;
    }
    unsafe {
        let ptr: usize = read_guest(locate_handle(t, of, of.blocks));
        if ptr == 0 {
            return;
        }
        let base: u64 = read_guest_global(image + t.materials.view_index_base);
        let mut slots = [0u32; 256];
        for (i, slot) in slots[..of.slots].iter_mut().enumerate() {
            *slot = read_guest(ptr + t.materials.table_slot * i);
        }
        kelvaroq_hle::diag::table_slots::table(place, material, ptr, base, &slots[..of.slots]);
    }
}

#[cfg(feature = "diagnostics")]
extern "system" fn count_hit_record_slots(geometry: usize, record: usize, a3: usize, a4: usize, a5: usize, a6: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize, usize, usize, usize) -> u64 = unsafe { fetch_trampoline(ROW_HIT_RECORD) };
    let result = original(geometry, record, a3, a4, a5, a6);
    if let Some((t, _)) = BUILD_TABLE.get()
        && geometry != 0
        && record != 0
    {
        unsafe {
            if read_guest::<u32>(record + t.hit_table_at) != 0 {
                let material: usize = read_guest(geometry);
                if let Some(of) = read_material_instances(t, material).filter(|of| of.handles != 0) {
                    count_table_slots(kelvaroq_hle::diag::table_slots::TABLE_AT_HIT_RECORD, material, &of);
                }
            }
        }
    }
    result
}

extern "system" fn seal_rebuilt_record(set: usize) -> u64 {
    let original: extern "system" fn(usize) -> u64 = unsafe { fetch_trampoline(ROW_RECORD_REBUILD) };
    if !fed_heap::on() {
        return original(set);
    }
    let Some((t, image)) = BUILD_TABLE.get() else {
        return original(set);
    };
    let r = &t.record_pool;
    let writes = set != 0 && unsafe { read_guest::<i64>(set + r.rebuild_at) } < 0;
    let result = original(set);
    if writes {
        unsafe {
            let pool: usize = read_guest_global(image + r.pool);
            if pool != 0 {
                let records: usize = read_guest(pool + r.records_at);
                let stride = read_guest::<u32>(pool + r.stride_at) as usize;
                let index = (result & r.index_mask) as usize;
                if records != 0 {
                    fed_heap::written(records + index * stride, r.record, Event::RecordPool);
                }
            }
        }
    }
    result
}

extern "system" fn seal_draw_record(item: usize, model: usize, a: u64, b: u64, e: u64) -> u64 {
    let original: extern "system" fn(usize, usize, u64, u64, u64) -> u64 = unsafe { fetch_trampoline(ROW_DRAW_RECORD) };
    if !fed_heap::on() {
        return original(item, model, a, b, e);
    }
    let result = original(item, model, a, b, e);
    if item != 0
        && let Some((t, _)) = BUILD_TABLE.get()
    {
        let record: usize = unsafe { read_guest(item + t.draw_record_at) };
        if record != 0 {
            fed_heap::written(record, t.draw_record, Event::WriteBack);
        }
    }
    result
}

unsafe fn find_view_item(t: &HeapWriteEvents, entity: usize, view: u32) -> usize {
    let v = &t.view_items;
    unsafe {
        let count = (read_guest::<u32>(entity + v.item_count_at) as usize).min(v.items_most);
        for i in 0..count {
            let item: usize = read_guest(entity + v.items_at + size_of::<u64>() * i);
            if item == 0 {
                continue;
            }
            let key: u32 = read_guest(item + v.item_key_at);
            if key >> v.view_shift == view && (key >> v.sub_shift) & v.sub_mask == 0 {
                return item;
            }
        }
    }
    0
}

extern "system" fn seal_instance_lists(vis: usize) -> u64 {
    let original: extern "system" fn(usize) -> u64 = unsafe { fetch_trampoline(ROW_VIEW_FINISH) };
    if !fed_heap::on() {
        return original(vis);
    }
    let result = original(vis);
    let Some((t, image)) = BUILD_TABLE.get() else {
        return result;
    };
    if vis == 0 {
        return result;
    }
    let v = &t.view_items;
    unsafe {
        let view = read_guest::<i32>(vis + v.view_at);
        if view < 0 {
            return result;
        }
        let list = image + v.lists + v.list_stride * view as usize;
        let count = read_guest_global::<u32>(list + v.count_at) as usize;
        let entries: usize = read_guest_global(list + v.entries_at);
        if entries == 0 {
            return result;
        }
        let (mut last, mut told) = (0, 0);
        for i in 0..count.min(WALK_STEP_LIMIT) {
            let entity: usize = read_guest(entries + v.entry * i + v.entry_entity_at);
            if entity == 0 || entity == last || read_guest::<u8>(entity + v.skip_at) & v.skip_bit != 0 {
                continue;
            }
            last = entity;
            let item = find_view_item(t, entity, view as u32);
            if item == 0 || item == told {
                continue;
            }
            told = item;
            let record: usize = read_guest(item + t.draw_record_at);
            if record == 0 {
                continue;
            }
            let bytes = read_guest::<u32>(record + v.record_count_at) as usize * v.list_entry;
            for lod in 0..v.lods {
                let lod_list: usize = read_guest(item + v.lod_lists_at + size_of::<u64>() * lod);
                if lod_list != 0 && bytes != 0 {
                    fed_heap::written(lod_list, bytes, Event::InstanceLists);
                }
            }
        }
        if count > WALK_STEP_LIMIT {
            count_anomaly(COUNT_CUT_WALKS, 1);
        }
    }
    result
}

pub fn heap_events(blake3_hex: &str, base: usize) {
    let Some(events) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.heap_events) else {
        tracing::warn!("hook: none for this build (heap events); the graphics heap is not fed");
        return;
    };
    let _ = BUILD_TABLE.set((events, base));
    let e = &events;
    let detours: [(&str, &GuestFunction, usize, usize); 17] = [
        ("frame_gpuqueue_enqueue_lists", &e.enqueue_lists, seal_lists_enqueue as *const () as usize, ROW_LISTS_ENQUEUE),
        ("frame_gpuqueue_enqueue_batch", &e.enqueue_batch, seal_batch_enqueue as *const () as usize, ROW_BATCH_ENQUEUE),
        (
            "frame_gpuqueue_discard_batch_items_q",
            &e.discard_batch,
            unmark_discarded_batch as *const () as usize,
            ROW_BATCH_DISCARD,
        ),
        ("gctx_kick_q", &e.kick, note_kick as *const () as usize, ROW_KICK),
        ("gctx_end_phase_submit", &e.end_phase_submit, note_phase_end as *const () as usize, ROW_PHASE_END),
        ("cctx_kick_async_q", &e.kick_async, seal_async_kick as *const () as usize, ROW_ASYNC_KICK),
        ("frameheap_flip", &e.flip, seal_on_flip as *const () as usize, ROW_FLIP),
        ("xmem_cache_writeback_range", &e.writeback, seal_write_back as *const () as usize, ROW_WRITE_BACK),
        ("gbuf_material_cb_instances_create_q", &e.material_create, seal_created_material as *const () as usize, ROW_MATERIAL_CREATE),
        ("gbuf_material_set_cb_param_q", &e.material_set_param, seal_set_param as *const () as usize, ROW_PARAM_SET),
        (
            "gbuf_material_copy_param_q",
            &e.material_copy_param,
            seal_copied_param as *const () as usize,
            ROW_PARAM_COPY,
        ),
        (
            "gbuf_material_set_texture_index_q",
            &e.material_set_texture,
            seal_set_texture_index as *const () as usize,
            ROW_TEXTURE_SET,
        ),
        (
            "gbuf_material_rebuild_texture_indices_q",
            &e.material_rebuild_textures,
            seal_rebuilt_texture_indices as *const () as usize,
            ROW_TEXTURES_REBUILD,
        ),
        ("gbuf_material_bind_instances_q", &e.material_bind, seal_before_bind as *const () as usize, ROW_MATERIAL_BIND),
        ("gpupool_record48_rebuild_q", &e.record_rebuild, seal_rebuilt_record as *const () as usize, ROW_RECORD_REBUILD),
        ("drawpacket_build", &e.drawpacket_build, seal_draw_record as *const () as usize, ROW_DRAW_RECORD),
        ("frameheap_view_finish_fill_items", &e.view_finish, seal_instance_lists as *const () as usize, ROW_VIEW_FINISH),
    ];
    for (name, f, hook, row) in detours {
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &TRAMPOLINES[row]) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (heap events)", f.rva),
            Err(e) => {
                tracing::warn!(
                    "hook: {name} at title+{:#x} not placed: {e}; the hooks after it are not placed and the \
                     graphics heap is not fed (heap events)",
                    f.rva
                );
                return;
            }
        }
    }
    #[cfg(feature = "diagnostics")]
    {
        let f = &e.hit_record;
        match unsafe {
            kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, count_hit_record_slots as *const () as usize, &TRAMPOLINES[ROW_HIT_RECORD])
        } {
            Ok(()) => tracing::debug!("hook: the hit records' builder at title+{:#x} (material tables' slots)", f.rva),
            Err(e) => tracing::debug!("hook: the hit records' builder at title+{:#x} not placed: {e}", f.rva),
        }
    }
    fed_heap::hooked();
    tracing::debug!("hook: heap events: all 17 hooks in; the title's statements that a range of the graphics heap is written are heard");
}
