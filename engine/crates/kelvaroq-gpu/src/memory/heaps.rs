// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

use crate::host::vendor_profile::{self, Lever};

const HEAP: u64 = 128 << 20;
const MOST: u64 = 32 << 20;
const STEP: u64 = 64 << 10;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Kind {
    Card = 0,
    Upload = 1,
    ReadBack = 2,
    Shared = 3,
    PcTiles = 4,
}

const KINDS: usize = 5;

impl Kind {
    fn mapped(self) -> bool {
        matches!(self, Self::Upload | Self::ReadBack | Self::Shared)
    }

    fn place(self) -> crate::memory::host_pools::Place {
        place_of_kind(self as usize)
    }

    fn in_card_upload(self) -> bool {
        self == Kind::Upload && crate::host::gpu_upload::chosen()
    }
}

fn place_of_kind(kind: usize) -> crate::memory::host_pools::Place {
    let card = kind == Kind::Card as usize
        || (kind == Kind::Upload as usize && crate::host::gpu_upload::chosen());
    if card {
        crate::memory::host_pools::Place::Card
    } else {
        crate::memory::host_pools::Place::Pc
    }
}

mod activity;
mod allocation;
mod growth;
mod pool;
pub(crate) use activity::{dedicated, dedicated_back, tracking};
use allocation::take;
pub(crate) use growth::{Wait, enabled as join_uploads};
use pool::{Heap, Pool};

static POOLS: Mutex<[Pool; KINDS]> = Mutex::new([const { Pool::EMPTY }; KINDS]);

static COUNT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn pools() -> std::sync::MutexGuard<'static, [Pool; KINDS]> {
    POOLS.lock().unwrap_or_else(|e| e.into_inner())
}

static PC_TILES_REFUSED: AtomicU64 = AtomicU64::new(0);

fn pc_tiles_refused(len: u64) {
    if PC_TILES_REFUSED.fetch_add(1, Ordering::Relaxed) == 0 {
        let room = crate::memory::commit::room();
        tracing::info!(
            piece_mb = len >> 20,
            available_mb = room.available_mb,
            margin_mb = room.margin_mb,
            "PC heaps: no heap of the PC's tiles, the PC's room leaves too little; the card grows past its target instead \
             (said once)"
        );
    }
}

fn pc_tiles_heap() -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_CUSTOM,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE,
        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
        ..Default::default()
    }
}

fn geometry_in_pc() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = geometry_in_pc_for(std::env::var("KELVAROQ_CARD_CAP_GEOMETRY_PC").ok().as_deref());
        tracing::info!(
            on,
            "card heaps: refused by the growth gate, geometry's tiles {} (KELVAROQ_CARD_CAP_GEOMETRY_PC=0 keeps them \
             on the card)",
            if on { "go to a heap in the PC's memory" } else { "stay on the card" }
        );
        on
    })
}

fn geometry_in_pc_for(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn give(kind: usize, heap: usize, at: u64, len: u64) {
    put_back(kind, heap, at, len);
    COUNT[1].fetch_add(1, Ordering::Relaxed);
}

fn put_back(kind: usize, heap: usize, at: u64, len: u64) {
    let released = pools()[kind].put(heap, at, len, crate::host::now_ms);
    if let Some(h) = released {
        retire(kind, h);
    }
}

fn release(kind: usize, h: Heap) {
    crate::memory::host_pools::heap_of_pieces_gone(place_of_kind(kind), h.size);
    if kind == Kind::Upload as usize && crate::host::gpu_upload::chosen() {
        crate::memory::host_pools::gpu_upload(h.size, false);
    }
    activity::released(kind, h.size);
    COUNT[3].fetch_add(1, Ordering::Relaxed);
    drop(h);
}

const RELEASE_WAITING_MOST: u64 = 256 << 20;

static RELEASE_WAITING: AtomicU64 = AtomicU64::new(0);

const RELEASE_QUEUE: usize = 8;

fn release_thread() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = release_thread_for(
            std::env::var(Lever::HeapReleaseThread.switch()).ok().as_deref(),
            vendor_profile::vendor(),
        );
        tracing::info!(
            on,
            waiting_most_mb = RELEASE_WAITING_MOST >> 20,
            "placed buffer heaps: an empty heap is released {} (KELVAROQ_HEAP_RELEASE_THREAD=0 releases it where it \
             empties)",
            if on {
                "on a thread of its own (where it empties with the card's use at or past the target)"
            } else {
                "on the thread that empties it"
            }
        );
        on
    })
}

fn release_thread_for(value: Option<&str>, vendor: u32) -> bool {
    vendor_profile::state(Lever::HeapReleaseThread, value, vendor) == Some(true)
}

struct Waiting {
    total: &'static AtomicU64,
    bytes: u64,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.total.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

fn reserve(total: &'static AtomicU64, bytes: u64, pressed: bool) -> Option<Waiting> {
    if pressed {
        return None;
    }
    total
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            n.checked_add(bytes).filter(|&sum| sum <= RELEASE_WAITING_MOST)
        })
        .ok()
        .map(|_| Waiting { total, bytes })
}

struct Retired {
    kind: usize,
    heap: Heap,
    waiting: Waiting,
}

impl Retired {
    fn release_here(self) {
        let Retired { kind, heap, waiting } = self;
        release(kind, heap);
        drop(waiting);
    }
}

fn release_queue() -> Option<&'static SyncSender<Retired>> {
    static QUEUE: std::sync::OnceLock<Option<SyncSender<Retired>>> = std::sync::OnceLock::new();
    QUEUE
        .get_or_init(|| {
            let (queue, handed) = std::sync::mpsc::sync_channel::<Retired>(RELEASE_QUEUE);
            let started = std::thread::Builder::new().name("kelvaroq-heap-release".to_owned()).spawn(move || {
                use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
                unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
                for retired in handed {
                    retired.release_here();
                }
            });
            match started {
                Ok(_) => Some(queue),
                Err(error) => {
                    tracing::warn!(
                        %error,
                        "placed buffer heaps: no release thread, an empty heap is released where it empties"
                    );
                    None
                }
            }
        })
        .as_ref()
}

fn release_pressed(kind: usize) -> bool {
    place_of_kind(kind) == crate::memory::host_pools::Place::Card
        && crate::memory::card_budget::figures().is_some_and(|f| f.used >= f.target())
}

fn retire(kind: usize, h: Heap) {
    let Some(queue) = release_thread().then(release_queue).flatten() else {
        release(kind, h);
        return;
    };
    let Some(waiting) = reserve(&RELEASE_WAITING, h.size, release_pressed(kind)) else {
        release(kind, h);
        return;
    };
    if let Err(TrySendError::Full(retired) | TrySendError::Disconnected(retired)) =
        queue.try_send(Retired { kind, heap: h, waiting })
    {
        retired.release_here();
    }
}

const SPARE_IDLE_MS: u64 = 5_000;

const MADE_AGAIN_MS: u64 = 10_000;

static SPARE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
const SPARE_MADE: usize = 0;
const SPARE_MADE_AGAIN: usize = 1;
const SPARE_GONE: usize = 2;
const SPARE_GONE_EVER: usize = 3;
static SPARE_GONE_MS: AtomicU64 = AtomicU64::new(0);

fn spare_let_go() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_CARD_SPARE_LET_GO").ok().is_none_or(|v| v.trim() != "0"))
}

fn spare_pressed(f: Option<crate::memory::card_budget::Figures>) -> bool {
    use crate::memory::card_budget::trim::{Tier, tier};
    f.is_some_and(|f| f.used >= f.target() || tier() >= Tier::Expected)
}

fn card_heap_made() {
    SPARE[SPARE_MADE].fetch_add(1, Ordering::Relaxed);
    let gone = SPARE_GONE_MS.load(Ordering::Relaxed);
    if gone != 0 && (crate::host::now_ms() + 1).saturating_sub(gone) < MADE_AGAIN_MS {
        SPARE[SPARE_MADE_AGAIN].fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) fn second() {
    activity::sample();
    pc_spares();
    if !spare_let_go() {
        return;
    }
    let figures = crate::memory::card_budget::figures();
    let now = crate::host::now_ms();
    let pressed = spare_pressed(figures);
    let gone = if crate::memory::card_budget::past_cap() {
        pools()[Kind::Card as usize].idle_spares_after(now, pressed, 0)
    } else {
        pools()[Kind::Card as usize].idle_spares(now, pressed)
    };
    for h in gone {
        SPARE[SPARE_GONE].fetch_add(1, Ordering::Relaxed);
        let ever = SPARE[SPARE_GONE_EVER].fetch_add(1, Ordering::Relaxed) + 1;
        SPARE_GONE_MS.store(now + 1, Ordering::Relaxed);
        tracing::info!(
            empty_s = now.saturating_sub(h.empty_ms.unwrap_or(now)) / 1000,
            used_mb = figures.map_or(0, |f| f.used >> 20),
            target_mb = figures.map_or(0, |f| f.target() >> 20),
            budget_mb = figures.map_or(0, |f| f.budget >> 20),
            since_the_start = ever,
            "card heaps: the spare heap of placed buffers ({} MB) goes back, empty that long with the card's use at or \
             past the target, at once past the ceiling (KELVAROQ_CARD_SPARE_LET_GO=0 keeps it)",
            h.size >> 20
        );
        release(Kind::Card as usize, h);
    }
}

pub(crate) fn spare_line() {
    pc_spare_line();
    let s: [u64; 3] = std::array::from_fn(|i| SPARE[i].swap(0, Ordering::Relaxed));
    if s.iter().all(|&n| n == 0) {
        return;
    }
    let now = crate::host::now_ms();
    let (held, spare) = {
        let pools = pools();
        let heaps = pools[Kind::Card as usize].heaps.iter().flatten();
        let held = heaps.clone().count();
        (held, heaps.filter(|h| h.empty()).filter_map(|h| h.empty_ms).map(|since| now.saturating_sub(since) / 1000).max())
    };
    tracing::info!(
        "card heaps of placed buffers since the last line (KELVAROQ_CARD_SPARE_LET_GO {}): {held} held now ({}), made {} \
         (of them within {} s of a spare let go {}), spares let go {} ({} since the start)",
        if spare_let_go() { "on" } else { "off" },
        spare.map_or_else(|| "no spare".to_owned(), |s| format!("the spare empty for {s} s")),
        s[SPARE_MADE],
        MADE_AGAIN_MS / 1000,
        s[SPARE_MADE_AGAIN],
        s[SPARE_GONE],
        SPARE[SPARE_GONE_EVER].load(Ordering::Relaxed),
    );
}

const PC_KINDS: [Kind; 4] = [Kind::Upload, Kind::ReadBack, Kind::Shared, Kind::PcTiles];

fn mapped_heap_size(kind: Kind, small: impl FnOnce() -> bool) -> u64 {
    if kind.mapped() && small() { MOST } else { HEAP }
}

pub(crate) fn pc_occupancy() -> [[u64; 3]; 4] {
    let pools = pools();
    PC_KINDS.map(|kind| pools[kind as usize].occupancy())
}

const PC_SPARE_IDLE_MS: u64 = 10_000;

static PC_SPARE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static PC_SPARE_GONE_MS: AtomicU64 = AtomicU64::new(0);

fn pc_spare_let_go() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_PC_SPARE_LET_GO").ok().is_none_or(|v| v.trim() != "0"))
}

#[cfg(test)]
fn pc_sweep<H: Clone>(pools: &mut [Pool<H>; KINDS], now: u64, tight: bool) -> Vec<(Kind, Heap<H>)> {
    pc_sweep_after(pools, now, tight, PC_SPARE_IDLE_MS)
}

fn pc_sweep_after<H: Clone>(
    pools: &mut [Pool<H>; KINDS],
    now: u64,
    tight: bool,
    idle_ms: u64,
) -> Vec<(Kind, Heap<H>)> {
    let mut out = Vec::new();
    for kind in PC_KINDS {
        let idle = pools[kind as usize].idle_spares_after(now, tight, idle_ms);
        out.extend(idle.into_iter().map(|h| (kind, h)));
    }
    out
}

fn pc_spare_hold() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_PC_SPARE_HOLD").ok().is_none_or(|v| v.trim() != "0"))
}

const PC_SHORT_AVAILABLE_MB: u64 = 4096;
const PC_SHORT_MARGIN_MB: u64 = 2048;
const PC_SPARE_IDLE_MOST_MS: u64 = 160_000;
static PC_SPARE_IDLE_NOW: AtomicU64 = AtomicU64::new(PC_SPARE_IDLE_MS);

fn pc_tight(small: bool, pressed: bool, available_mb: u64, margin_mb: u64, hold: bool) -> bool {
    let short = available_mb < PC_SHORT_AVAILABLE_MB || margin_mb < PC_SHORT_MARGIN_MB;
    small || if hold { short } else { pressed }
}

fn pc_idle_after_made_again(idle_ms: u64) -> u64 {
    idle_ms.saturating_mul(2).min(PC_SPARE_IDLE_MOST_MS)
}

fn pc_spare_idle_ms() -> u64 {
    if pc_spare_hold() { PC_SPARE_IDLE_NOW.load(Ordering::Relaxed) } else { PC_SPARE_IDLE_MS }
}

fn pc_heap_made() {
    PC_SPARE[SPARE_MADE].fetch_add(1, Ordering::Relaxed);
    let gone = PC_SPARE_GONE_MS.load(Ordering::Relaxed);
    if gone != 0 && (crate::host::now_ms() + 1).saturating_sub(gone) < MADE_AGAIN_MS {
        PC_SPARE[SPARE_MADE_AGAIN].fetch_add(1, Ordering::Relaxed);
        if pc_spare_hold() {
            let _ = PC_SPARE_IDLE_NOW.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |idle| {
                Some(pc_idle_after_made_again(idle))
            });
        }
    }
}

fn pc_spares() {
    if !pc_spare_let_go() {
        return;
    }
    let room = crate::memory::commit::room();
    let tight = pc_tight(
        room.small(crate::memory::commit::physical_budgets_on()),
        room.pressed(),
        room.available_mb,
        room.margin_mb,
        pc_spare_hold(),
    );
    let now = crate::host::now_ms();
    let gone = pc_sweep_after(&mut pools(), now, tight, pc_spare_idle_ms());
    for (kind, h) in gone {
        PC_SPARE[SPARE_GONE].fetch_add(1, Ordering::Relaxed);
        let ever = PC_SPARE[SPARE_GONE_EVER].fetch_add(1, Ordering::Relaxed) + 1;
        PC_SPARE_GONE_MS.store(now + 1, Ordering::Relaxed);
        tracing::info!(
            kind = kind as usize,
            empty_s = now.saturating_sub(h.empty_ms.unwrap_or(now)) / 1000,
            margin_mb = room.margin_mb,
            available_mb = room.available_mb,
            since_the_start = ever,
            "PC heaps: the spare heap of placed buffers ({} MB) goes back, empty that long on a small machine or with              the PC's memory pressed (KELVAROQ_PC_SPARE_LET_GO=0 keeps it)",
            h.size >> 20
        );
        release(kind as usize, h);
    }
}

fn pc_spare_line() {
    let s: [u64; 3] = std::array::from_fn(|i| PC_SPARE[i].swap(0, Ordering::Relaxed));
    if s.iter().all(|&n| n == 0) {
        return;
    }
    let (held, empty) = {
        let pools = pools();
        let heaps = PC_KINDS.iter().flat_map(|&k| pools[k as usize].heaps.iter().flatten());
        (heaps.clone().count(), heaps.filter(|h| h.empty()).map(|h| h.size).sum::<u64>())
    };
    tracing::info!(
        "PC heaps of placed buffers since the last line (KELVAROQ_PC_SPARE_LET_GO {}): {held} held now ({} MB of empty          spares), made {} (of them within {} s of a spare let go {}), spares let go {} ({} since the start)",
        if pc_spare_let_go() { "on" } else { "off" },
        empty >> 20,
        s[SPARE_MADE],
        MADE_AGAIN_MS / 1000,
        s[SPARE_MADE_AGAIN],
        s[SPARE_GONE],
        PC_SPARE[SPARE_GONE_EVER].load(Ordering::Relaxed),
    );
}

pub(super) mod census;
mod fresh;
mod recycle;
use fresh::fresh_back;
pub(crate) use fresh::{committed_small, fresh_buffer, fresh_line};

#[cfg(test)]
pub(crate) fn live_piece_bytes_for_test(fresh: bool) -> u64 {
    if fresh {
        return fresh::live_card_bytes_for_test();
    }
    pools()[Kind::Card as usize]
        .heaps
        .iter()
        .flatten()
        .map(|h| h.size - h.free_bytes)
        .sum()
}

#[repr(C)]
struct Piece {
    methods: &'static Methods,
    refs: AtomicU32,
    pool: crate::memory::host_pools::Pool,
    kind: Kind,
    heap: usize,
    at: u64,
    len: u64,
    origin: Origin,
}

enum Origin {
    Ordinary,
    Fresh,
    Recycled,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

static METHODS: Methods = Methods { query: Piece::query, add_ref: Piece::add_ref, release: Piece::release };

const KEY: GUID = GUID::from_u128(0x8f3a_2c51_6d0b_4e7a_9c14_5b2e_71d8_a6f3);

pub(crate) fn is_piece(object: &ID3D12Object) -> bool {
    let mut size = 0u32;
    let result = unsafe { object.GetPrivateData(&KEY, &mut size, None) };
    size != 0 && (result.is_ok() || result.is_err_and(|e| e.code() == windows::Win32::Graphics::Dxgi::DXGI_ERROR_MORE_DATA))
}

#[cfg(test)]
pub(crate) fn mark_piece_for_test(buffer: &ID3D12Resource) {
    let byte = 1u8;
    unsafe { buffer.SetPrivateData(&KEY, 1, Some((&raw const byte).cast())) }.expect("private data");
}

#[cfg(test)]
std::thread_local! {
    pub(crate) static FAIL_PIECE_MARK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAIL_PLACEMENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LAST_PLACEMENT: std::cell::Cell<Option<(usize, u64)>> = const { std::cell::Cell::new(None) };
}

fn mark_piece(buffer: &ID3D12Resource, owner: &IUnknown) -> windows::core::Result<()> {
    #[cfg(test)]
    if FAIL_PIECE_MARK.replace(false) {
        return Err(windows::Win32::Foundation::E_FAIL.into());
    }
    unsafe { buffer.SetPrivateDataInterface(&KEY, owner) }
}

impl Piece {
    fn attach(self, buffer: ID3D12Resource) -> Option<ID3D12Resource> {
        crate::memory::host_pools::piece(self.pool, self.kind.place(), self.len);
        let owner = unsafe { IUnknown::from_raw(Box::into_raw(Box::new(self)).cast()) };
        if mark_piece(&buffer, &owner).is_err() {
            if std::env::var("KELVAROQ_PLACED_MARK_FALLBACK").as_deref() != Ok("0") {
                drop(buffer);
                drop(owner);
                return None;
            }
            std::mem::forget(owner);
            COUNT[2].fetch_add(1, Ordering::Relaxed);
        }
        Some(buffer)
    }

    unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        unsafe {
            if !iid.is_null() && *iid == IUnknown::IID {
                Piece::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        unsafe { &*this.cast::<Piece>() }.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        let left = unsafe { &*this.cast::<Piece>() }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            let piece = unsafe { Box::from_raw(this.cast::<Piece>()) };
            crate::memory::host_pools::piece_back(piece.pool, piece.kind.place(), piece.len);
            match piece.origin {
                Origin::Fresh => fresh_back(piece.kind, piece.heap, piece.len),
                Origin::Recycled => recycle::returned(piece.heap, piece.at),
                Origin::Ordinary => give(piece.kind as usize, piece.heap, piece.at, piece.len),
            }
        }
        left
    }
}

#[track_caller]
pub(crate) fn buffer(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::memory::host_pools::Pool,
    size: u64,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
) -> Option<ID3D12Resource> {
    buffer_with(device, kind, pool, size, state, flags, Wait::Immediate)
}

#[track_caller]
pub(crate) fn buffer_with(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::memory::host_pools::Pool,
    size: u64,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
    wait: Wait,
) -> Option<ID3D12Resource> {
    let len = size.max(1).next_multiple_of(STEP);
    if len > MOST {
        return None;
    }
    let (heap, number, at, kind) = take(device, kind, len, false, wait)?;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let placed = place(device, &heap, at, &desc, state);
    let Ok(buffer) = placed else {
        give(kind as usize, number, at, len);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                error = ?placed.err(),
                size,
                kind = kind as usize,
                "a buffer could not be placed in a heap of ours: committed instead (said once)"
            );
        });
        return None;
    };
    let buffer = Piece {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool,
        kind,
        heap: number,
        at,
        len,
        origin: Origin::Ordinary,
    }
    .attach(buffer)?;
    #[cfg(test)]
    LAST_PLACEMENT.set(Some((number, at)));
    COUNT[0].fetch_add(1, Ordering::Relaxed);
    Some(buffer)
}

fn place(
    device: &ID3D12Device,
    heap: &ID3D12Heap,
    at: u64,
    desc: &D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> windows::core::Result<ID3D12Resource> {
    #[cfg(test)]
    if FAIL_PLACEMENT.replace(false) {
        return Err(windows::Win32::Foundation::E_OUTOFMEMORY.into());
    }
    let mut made = None;
    unsafe { device.CreatePlacedResource(heap, at, desc, state, None, &mut made) }?;
    made.ok_or_else(windows::core::Error::empty)
}

pub(crate) struct Tiles {
    heap: ID3D12Heap,
    number: usize,
    at: u64,
    len: u64,
    kind: Kind,
    pool: crate::memory::host_pools::Pool,
}

unsafe impl Send for Tiles {}
unsafe impl Sync for Tiles {}

impl Tiles {
    pub(crate) fn heap(&self) -> &ID3D12Heap {
        &self.heap
    }

    pub(crate) fn at(&self) -> u64 {
        self.at
    }
}

impl Drop for Tiles {
    fn drop(&mut self) {
        crate::memory::host_pools::piece_back(self.pool, self.kind.place(), self.len);
        put_back(self.kind as usize, self.number, self.at, self.len);
    }
}

pub(crate) fn tiles(device: &ID3D12Device, kind: Kind, pool: crate::memory::host_pools::Pool, len: u64) -> Option<Tiles> {
    if len == 0 || !len.is_multiple_of(STEP) || len > MOST {
        return None;
    }
    let geometry = pool == crate::memory::host_pools::Pool::Geometry;
    let (heap, number, at, kind) = take(device, kind, len, geometry, Wait::Immediate)?;
    crate::memory::host_pools::piece(pool, kind.place(), len);
    Some(Tiles { heap, number, at, len, kind, pool })
}

pub(crate) fn counts() -> [u64; 5] {
    let heaps = pools().iter().map(|p| p.heaps.iter().flatten().count() as u64).sum();
    [
        COUNT[0].load(Ordering::Relaxed),
        COUNT[1].load(Ordering::Relaxed),
        COUNT[2].load(Ordering::Relaxed),
        heaps,
        COUNT[3].load(Ordering::Relaxed),
    ]
}
