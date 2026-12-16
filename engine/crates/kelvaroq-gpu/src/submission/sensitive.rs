use std::ffi::c_void;
use std::sync::{OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

pub(crate) const KEEP: u64 = 8;
const PRUNE: usize = 64;

struct Noted {
    presents: u64,
    at: Vec<(usize, u64)>,
}

impl Noted {
    const fn new() -> Self {
        Self { presents: 0, at: Vec::new() }
    }

    fn note(&mut self, raw: usize) {
        let now = self.presents;
        if let Some(entry) = self.at.iter_mut().find(|(r, _)| *r == raw) {
            entry.1 = now;
            return;
        }
        if self.at.len() >= PRUNE {
            self.at.retain(|&(_, at)| now - at < KEEP);
        }
        self.at.push((raw, now));
    }

    fn current(&self, raw: usize) -> bool {
        self.at.iter().any(|&(r, at)| r == raw && at == self.presents)
    }

    fn holds(&self, raw: usize) -> bool {
        self.at.iter().any(|&(r, at)| r == raw && self.presents - at < KEEP)
    }
}

static NOTED: RwLock<Noted> = RwLock::new(Noted::new());

fn read() -> RwLockReadGuard<'static, Noted> {
    NOTED.read().unwrap_or_else(|e| e.into_inner())
}

fn write() -> RwLockWriteGuard<'static, Noted> {
    NOTED.write().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_DEFERRED_SENSITIVE").map_or(true, |v| v.trim() != "0"))
}

pub(crate) fn presented<'a>(pictures: impl IntoIterator<Item = &'a ID3D12Resource>) {
    if !crate::submission::record_workers::enabled() {
        return;
    }
    let mut noted = write();
    noted.presents += 1;
    for picture in pictures {
        noted.note(picture.as_raw() as usize);
    }
}

pub(crate) fn upscaler_output(output: &ID3D12Resource) {
    if !crate::submission::record_workers::enabled() {
        return;
    }
    let raw = output.as_raw() as usize;
    if read().current(raw) {
        return;
    }
    write().note(raw);
}

pub(crate) fn any(written: impl IntoIterator<Item = *mut c_void>) -> bool {
    let noted = read();
    !noted.at.is_empty() && written.into_iter().any(|r| !r.is_null() && noted.holds(r as usize))
}

pub(crate) fn writes_state(state: D3D12_RESOURCE_STATES) -> bool {
    const WRITES: [D3D12_RESOURCE_STATES; 9] = [
        D3D12_RESOURCE_STATE_RENDER_TARGET,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_DEPTH_WRITE,
        D3D12_RESOURCE_STATE_STREAM_OUT,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_STATE_RESOLVE_DEST,
        D3D12_RESOURCE_STATE_VIDEO_DECODE_WRITE,
        D3D12_RESOURCE_STATE_VIDEO_PROCESS_WRITE,
        D3D12_RESOURCE_STATE_VIDEO_ENCODE_WRITE,
    ];
    WRITES.iter().any(|w| state.0 & w.0 != 0)
}

pub(crate) fn writes_layout(layout: u32, access: u32) -> bool {
    const LAYOUTS: [D3D12_BARRIER_LAYOUT; 12] = [
        D3D12_BARRIER_LAYOUT_RENDER_TARGET,
        D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS,
        D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE,
        D3D12_BARRIER_LAYOUT_COPY_DEST,
        D3D12_BARRIER_LAYOUT_RESOLVE_DEST,
        D3D12_BARRIER_LAYOUT_VIDEO_DECODE_WRITE,
        D3D12_BARRIER_LAYOUT_VIDEO_PROCESS_WRITE,
        D3D12_BARRIER_LAYOUT_VIDEO_ENCODE_WRITE,
        D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_UNORDERED_ACCESS,
        D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COPY_DEST,
        D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_UNORDERED_ACCESS,
        D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_COPY_DEST,
    ];
    const ACCESSES: [D3D12_BARRIER_ACCESS; 10] = [
        D3D12_BARRIER_ACCESS_RENDER_TARGET,
        D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
        D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE,
        D3D12_BARRIER_ACCESS_STREAM_OUTPUT,
        D3D12_BARRIER_ACCESS_COPY_DEST,
        D3D12_BARRIER_ACCESS_RESOLVE_DEST,
        D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE,
        D3D12_BARRIER_ACCESS_VIDEO_DECODE_WRITE,
        D3D12_BARRIER_ACCESS_VIDEO_PROCESS_WRITE,
        D3D12_BARRIER_ACCESS_VIDEO_ENCODE_WRITE,
    ];
    let no_access = access == D3D12_BARRIER_ACCESS_NO_ACCESS.0 as u32;
    !no_access && (LAYOUTS.iter().any(|l| l.0 as u32 == layout) || ACCESSES.iter().any(|a| access & a.0 as u32 != 0))
}
