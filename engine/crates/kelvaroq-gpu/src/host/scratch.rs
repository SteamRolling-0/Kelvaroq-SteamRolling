// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

mod slices;

pub(super) use slices::copy_sources;

pub(super) struct ScratchBlock {
    pub(super) buffer: ID3D12Resource,
    pub(super) data: usize,
    gpu: u64,
}

unsafe impl Send for ScratchBlock {}

#[derive(Default)]
pub(super) struct ListScratch {
    pub(super) chunks: Vec<(ScratchBlock, u64)>,
    pub(super) current: usize,
    pub(super) used: u64,
}

unsafe impl Send for ListScratch {}

impl Drop for ListScratch {
    fn drop(&mut self) {
        recycle_blocks(std::mem::take(&mut self.chunks));
    }
}

const BLOCK_BYTES: u64 = 4 << 20;
const FIRST_BLOCK_BYTES: u64 = 256 << 10;
const IDLE_POOL_BUDGET: u64 = 128 << 20;

fn idle_budget() -> u64 {
    let caps = crate::memory::commit::caps();
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        crate::memory::commit::say_cap(
            "idle scratch upload chunks",
            &match caps {
                Some(c) => format!("{} MB kept (64 MB under pressure, else 128 MB)", c.idle_scratch >> 20),
                None => "128 MB kept, the fixed bound".to_owned(),
            },
        );
    });
    caps.map_or(IDLE_POOL_BUDGET, |c| c.idle_scratch)
}

#[track_caller]
fn create_scratch_buffer(host: &Host, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
    host.upload_buffer(Pool::Bind, size)
}

struct SizedPool<T> {
    kept: Vec<(T, u64)>,
    bytes: u64,
}

impl<T> SizedPool<T> {
    const fn new() -> Self {
        SizedPool { kept: Vec::new(), bytes: 0 }
    }

    fn take(&mut self, size: u64) -> Option<T> {
        let at = self.kept.iter().rposition(|(_, s)| *s == size)?;
        self.bytes -= size;
        Some(self.kept.remove(at).0)
    }

    fn give(&mut self, thing: T, size: u64, most: u64) -> Option<T> {
        if self.bytes + size > most {
            return Some(thing);
        }
        self.bytes += size;
        self.kept.push((thing, size));
        None
    }
}

static IDLE_BLOCKS: Mutex<SizedPool<ScratchBlock>> = Mutex::new(SizedPool::new());

fn acquire_block(host: &Host, size: u64) -> Option<(ScratchBlock, bool)> {
    if let Some(chunk) = IDLE_BLOCKS.lock().unwrap_or_else(|e| e.into_inner()).take(size)
    {
        ALIVE[3].fetch_sub(1, Ordering::Relaxed);
        ALIVE[4].fetch_sub(size, Ordering::Relaxed);
        ALIVE[5].fetch_add(1, Ordering::Relaxed);
        return Some((chunk, false));
    }
    let (buffer, data) = create_scratch_buffer(host, size)?;
    name(&buffer, || "list scratch".into());
    let gpu = unsafe { buffer.GetGPUVirtualAddress() };
    ALIVE[1].fetch_add(1, Ordering::Relaxed);
    ALIVE[2].fetch_add(size, Ordering::Relaxed);
    let chunk = ScratchBlock {
        buffer,
        data: data as usize,
        gpu,
    };
    Some((chunk, true))
}

pub(super) fn recycle_blocks(chunks: Vec<(ScratchBlock, u64)>) {
    if chunks.is_empty() {
        return;
    }
    let budget = idle_budget();
    let mut freed = Vec::new();
    {
        let mut spare = IDLE_BLOCKS.lock().unwrap_or_else(|e| e.into_inner());
        for (chunk, size) in chunks {
            match spare.give(chunk, size, budget) {
                None => {
                    ALIVE[3].fetch_add(1, Ordering::Relaxed);
                    ALIVE[4].fetch_add(size, Ordering::Relaxed);
                }
                Some(chunk) => {
                    ALIVE[1].fetch_sub(1, Ordering::Relaxed);
                    ALIVE[2].fetch_sub(size, Ordering::Relaxed);
                    freed.push(chunk);
                }
            }
        }
    }
    drop(freed);
}

impl HostList {
    pub(crate) fn upload(&self, host: &Host, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
        let (buffer, data) = host.upload_buffer(Pool::Upload, size)?;
        name(&buffer, || format!("list upload {size:#x}"));
        self.deferred().hold_upload(buffer.clone(), size);
        Some((buffer, data))
    }

    pub(crate) fn scratch(&self, len: u64) -> Option<(u64, *mut u8)> {
        self.scratch_at(len, false, false).map(|(_, gpu, data)| (gpu, data))
    }

    #[allow(clippy::type_complexity)]
    pub(crate) fn scratch_view(&self, len: u64) -> Option<(windows::core::InterfaceRef<'_, ID3D12Resource>, u64, u64, *mut u8)> {
        let (place, gpu, data) = self.scratch_at(len, true, false)?;
        let (buffer, offset) = place?;
        Some((buffer, offset, gpu, data))
    }

    #[allow(clippy::type_complexity)]
    pub(crate) fn scratch_view_words(&self, len: u64) -> Option<(windows::core::InterfaceRef<'_, ID3D12Resource>, u64, u64, *mut u8)> {
        let (place, gpu, data) = self.scratch_at(len, true, words16())?;
        let (buffer, offset) = place?;
        Some((buffer, offset, gpu, data))
    }

    #[allow(clippy::type_complexity)]
    fn scratch_at(&self, len: u64, place: bool, words: bool) -> Option<(Option<(windows::core::InterfaceRef<'_, ID3D12Resource>, u64)>, u64, *mut u8)> {
        let lent = |buffer: &ID3D12Resource| unsafe {
            windows::core::InterfaceRef::from_raw(std::ptr::NonNull::new_unchecked(buffer.as_raw()))
        };
        let host = host()?;
        self.touch(super::lists::touched::SCRATCH);
        let mut s = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
        let (len, align) = reservation(len, words);
        if len > BLOCK_BYTES {
            let (buffer, data) = create_scratch_buffer(host, len)?;
            name(&buffer, || format!("list scratch {len:#x}"));
            let gpu = unsafe { buffer.GetGPUVirtualAddress() };
            let place = place.then(|| (lent(&buffer), 0));
            self.deferred().hold_upload(buffer, len);
            return Some((place, gpu, data));
        }
        let (chunk, at) = s.carve(len, align, |size| {
            acquire_block(host, size).map(|(chunk, _)| chunk)
        })?;
        let (data, gpu) = (s.chunks[chunk].0.data, s.chunks[chunk].0.gpu);
        let place = place.then(|| (lent(&s.chunks[chunk].0.buffer), at));
        Some((place, gpu + at, (data + at as usize) as *mut u8))
    }

    pub(crate) fn scratch_kept(&self) -> u64 {
        let scratch = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
        scratch.chunks.iter().map(|c| c.1).sum()
    }
}

const GRANULE: u64 = 256;

const WORD_GRANULE: u64 = 16;

fn reservation(len: u64, words: bool) -> (u64, u64) {
    let granule = if words { WORD_GRANULE } else { GRANULE };
    (len.max(1).next_multiple_of(granule), granule)
}

fn words16() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_SCRATCH_WORDS16").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "list scratch: the word lists take {} (KELVAROQ_SCRATCH_WORDS16{})",
            if on { "16-byte ranges, the constant views 256-byte ones" } else { "256-byte ranges, as the constant views" },
            if on { "=0: 256-byte ranges, as before" } else { "=0" }
        );
        on
    })
}

impl ListScratch {
    fn carve(
        &mut self,
        len: u64,
        align: u64,
        acquire: impl FnOnce(u64) -> Option<ScratchBlock>,
    ) -> Option<(usize, u64)> {
        while self.current < self.chunks.len()
            && self.used.next_multiple_of(align) + len > self.chunks[self.current].1
        {
            (self.current, self.used) = (self.current + 1, 0);
        }
        if self.current == self.chunks.len() {
            let size = if self.chunks.is_empty() && len <= FIRST_BLOCK_BYTES {
                FIRST_BLOCK_BYTES
            } else {
                BLOCK_BYTES
            };
            let chunk = acquire(size)?;
            self.chunks.push((chunk, size));
            self.used = 0;
        }
        let at = self.used.next_multiple_of(align);
        self.used = at + len;
        Some((self.current, at))
    }
}
