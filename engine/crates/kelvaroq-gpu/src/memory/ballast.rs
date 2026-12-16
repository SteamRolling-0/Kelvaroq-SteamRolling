// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

const PIECE: u64 = 256 << 20;

const GONE: &str = "KELVAROQ_CARD_BALLAST_MB";

pub fn refuse_gone() -> Result<(), String> {
    match std::env::var_os(GONE) {
        Some(_) => Err(format!("{GONE} is gone: use KELVAROQ_CARD_EMULATE_MB (a card of that many MB, its ballast sized from the card's free memory)")),
        None => Ok(()),
    }
}

pub(crate) fn emulated() -> u64 {
    static EMULATED: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *EMULATED.get_or_init(|| {
        std::env::var("KELVAROQ_CARD_EMULATE_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0) << 20
    })
}

pub(crate) fn effective_size() -> u64 {
    let physical = crate::host::dedicated_memory();
    match emulated() {
        0 => physical,
        cap => physical.min(cap),
    }
}

pub(crate) fn small_card() -> bool {
    static SMALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::host::made().is_some()
        && *SMALL.get_or_init(|| (1..super::card_budget::CAP_UNDER).contains(&effective_size()))
}

const RESERVE: u64 = 512 << 20;

pub(crate) fn card_memory() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    type Proc = unsafe extern "system" fn() -> isize;
    type Init = unsafe extern "C" fn() -> i32;
    type ByIndex = unsafe extern "C" fn(u32, *mut *mut std::ffi::c_void) -> i32;
    type Memory = unsafe extern "C" fn(*mut std::ffi::c_void, *mut [u64; 3]) -> i32;
    static NVML: std::sync::OnceLock<Option<(usize, Memory)>> = std::sync::OnceLock::new();
    let &(device, memory) = NVML
        .get_or_init(|| {
            let name: Vec<u16> = "nvml.dll\0".encode_utf16().collect();
            unsafe {
                let module = LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
                if module.is_null() {
                    return None;
                }
                let init = std::mem::transmute::<Proc, Init>(GetProcAddress(module, c"nvmlInit_v2".as_ptr().cast())?);
                let by_index =
                    std::mem::transmute::<Proc, ByIndex>(GetProcAddress(module, c"nvmlDeviceGetHandleByIndex_v2".as_ptr().cast())?);
                let memory = std::mem::transmute::<Proc, Memory>(GetProcAddress(module, c"nvmlDeviceGetMemoryInfo".as_ptr().cast())?);
                if init() != 0 {
                    return None;
                }
                let mut device = std::ptr::null_mut();
                if by_index(0, &mut device) != 0 {
                    return None;
                }
                Some((device as usize, memory))
            }
        })
        .as_ref()?;
    let mut m = [0u64; 3];
    (unsafe { memory(device as *mut std::ffi::c_void, &mut m) } == 0).then_some((m[0], m[2]))
}

fn wanted(host: &crate::host::Host) -> u64 {
    let n = emulated();
    if n == 0 {
        return 0;
    }
    let [budget, ours, ..] = host.video_memory().unwrap_or_default();
    let room = match card_memory() {
        Some((total, used)) => total.saturating_sub(used.saturating_sub(ours)).saturating_sub(RESERVE),
        None => budget,
    };
    let ballast = room.saturating_sub(n);
    tracing::info!(
        emulated_mb = n >> 20,
        room_mb = room >> 20,
        ours_mb = ours >> 20,
        ballast_mb = ballast >> 20,
        nvml = card_memory().is_some(),
        "card ballast: sized for a card that gives the title the emulated size (KELVAROQ_CARD_EMULATE_MB)"
    );
    ballast
}

static MADE: AtomicU64 = AtomicU64::new(0);

const STEP_MOST: u64 = 4;

pub(crate) fn second() {
    static FOLLOW: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("KELVAROQ_CARD_EMULATE_FOLLOW").as_deref().map(str::trim) == Ok("1"));
    let n = emulated();
    if n == 0 || !*FOLLOW {
        return;
    }
    let Some(host) = crate::host::host() else { return };
    let now = BUFFERS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|b| b.len() as u64 * PIECE);
    let Some(now) = now else { return };
    let (Some((total, used)), Some([_, ours, ..])) = (card_memory(), host.video_memory()) else { return };
    let others = used.saturating_sub(ours);
    let want = total.saturating_sub(others).saturating_sub(RESERVE).saturating_sub(n);
    let free = total.saturating_sub(used).saturating_sub(RESERVE);
    let grow = if want >= now + PIECE { ((want - now) / PIECE).min(free / PIECE).min(STEP_MOST) } else { 0 };
    let more = if grow > 0 { pieces(host, grow) } else { Vec::new() };
    let mut buffers = BUFFERS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(made) = buffers.as_mut() else { return };
    let change = if !more.is_empty() {
        let grew = more.len() as i64;
        made.extend(more);
        grew
    } else if want + PIECE <= now {
        let fewer = (((now - want) / PIECE).min(STEP_MOST) as usize).min(made.len());
        made.truncate(made.len() - fewer);
        -(fewer as i64)
    } else {
        0
    };
    if change == 0 {
        return;
    }
    let bytes = made.len() as u64 * PIECE;
    MADE.store(bytes, Relaxed);
    tracing::info!(
        "card ballast: {} MB now ({:+} pieces of {} MB): the other programs hold {} MB of the card, {} MB free past the \
         reserve, the emulated card stays {} MB (KELVAROQ_CARD_EMULATE_MB)",
        bytes >> 20,
        change,
        PIECE >> 20,
        others >> 20,
        free >> 20,
        n >> 20
    );
}

static BUFFERS: Mutex<Option<Vec<ID3D12Resource>>> = Mutex::new(None);

pub(crate) fn bytes() -> u64 {
    if emulated() == 0 {
        return 0;
    }
    let mut buffers = BUFFERS.lock().unwrap_or_else(|e| e.into_inner());
    if buffers.is_none() {
        let Some(host) = crate::host::host() else {
            return 0;
        };
        *buffers = Some(make(host));
    }
    MADE.load(Relaxed)
}

fn pieces(host: &crate::host::Host, count: u64) -> Vec<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: PIECE,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut made = Vec::new();
    for _ in 0..count {
        let mut buffer: Option<ID3D12Resource> = None;
        let ok = unsafe {
            host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut buffer)
        };
        match (ok, buffer) {
            (Ok(()), Some(b)) => made.push(b),
            (r, _) => {
                tracing::warn!(error = ?r.err(), pieces = made.len(), "card ballast: a buffer could not be made; the ballast stops there");
                break;
            }
        }
    }
    if let Some(device) = crate::memory::host_pools::device1() {
        let objects: Vec<Option<ID3D12Pageable>> =
            made.iter().filter_map(|b| windows::core::Interface::cast(b).ok()).map(Some).collect();
        let priorities = vec![D3D12_RESIDENCY_PRIORITY_MAXIMUM; objects.len()];
        if !objects.is_empty()
            && let Err(e) = unsafe { device.SetResidencyPriority(objects.len() as u32, objects.as_ptr(), priorities.as_ptr()) }
        {
            tracing::warn!(error = %e, "card ballast: its maximum residency priority was refused");
        }
    }
    made
}

fn make(host: &crate::host::Host) -> Vec<ID3D12Resource> {
    let began = std::time::Instant::now();
    let made = pieces(host, wanted(host).div_ceil(PIECE));
    let bytes = made.len() as u64 * PIECE;
    MADE.store(bytes, Relaxed);
    tracing::info!(
        "card ballast: {} MB held on the card for the run, never used (KELVAROQ_CARD_EMULATE_MB; a test of a smaller card), made in {} ms; \
         the card budget's figures leave it out",
        bytes >> 20,
        began.elapsed().as_millis()
    );
    made
}
