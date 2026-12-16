// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering, Ordering::Relaxed, fence};

use crate::memory::finals::{Class, Ended};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Windows {
    pub cpu: usize,
    pub size: usize,
    pub gpu: usize,
}

impl Windows {
    pub(crate) fn bound(&self, at: usize) -> usize {
        if at >= self.cpu && at - self.cpu < self.size { at - self.cpu + self.gpu } else { at }
    }
}

struct Published {
    generation: AtomicU64,
    cpu: AtomicUsize,
    size: AtomicUsize,
    gpu: AtomicUsize,
}

impl Published {
    const fn new() -> Self {
        Self {
            generation: AtomicU64::new(0),
            cpu: AtomicUsize::new(0),
            size: AtomicUsize::new(0),
            gpu: AtomicUsize::new(0),
        }
    }

    fn try_read(&self) -> Option<Windows> {
        let before = self.generation.load(Ordering::Acquire);
        if before & 1 != 0 {
            return None;
        }
        let w = Windows {
            cpu: self.cpu.load(Relaxed),
            size: self.size.load(Relaxed),
            gpu: self.gpu.load(Relaxed),
        };
        fence(Ordering::Acquire);
        (self.generation.load(Relaxed) == before).then_some(w)
    }

    fn read(&self) -> Windows {
        loop {
            if let Some(w) = self.try_read() {
                return w;
            }
            std::hint::spin_loop();
        }
    }

    fn publish(&self, w: Windows) -> bool {
        if self.read() == w {
            return false;
        }
        let mut seen = self.generation.load(Relaxed);
        let held = loop {
            if seen & 1 == 0 {
                match self.generation.compare_exchange_weak(
                    seen,
                    seen + 1,
                    Ordering::Acquire,
                    Relaxed,
                ) {
                    Ok(_) => break seen,
                    Err(now) => seen = now,
                }
            } else {
                std::hint::spin_loop();
                seen = self.generation.load(Relaxed);
            }
        };
        let current = Windows {
            cpu: self.cpu.load(Relaxed),
            size: self.size.load(Relaxed),
            gpu: self.gpu.load(Relaxed),
        };
        let changed = current != w;
        if changed {
            fence(Ordering::Release);
            self.cpu.store(w.cpu, Relaxed);
            self.size.store(w.size, Relaxed);
            self.gpu.store(w.gpu, Relaxed);
        }
        self.generation.store(held + 2, Ordering::Release);
        changed
    }
}

static WINDOWS: Published = Published::new();

fn windows() -> Option<Windows> {
    let w = WINDOWS.read();
    (w.size != 0).then_some(w)
}

fn note_windows(w: Windows) {
    if !WINDOWS.publish(w) {
        return;
    }
    tracing::debug!(
        cpu = format_args!("{:#x}", w.cpu),
        gpu = format_args!("{:#x}", w.gpu),
        size = format_args!("{:#x}", w.size),
        "streamed chunks: the pager's windows (a chunk's range is kept at its window-B address, which the GPU is given)"
    );
}

pub(crate) fn alias(at: usize) -> Option<usize> {
    let w = windows()?;
    let bound = w.bound(at);
    (bound != at).then_some(bound)
}

#[cfg(feature = "diagnostics")]
static TOLD: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

pub fn placed(windows: Windows, chunks: &[(usize, usize)]) {
    let _zone = kelvaroq_tracy::zone_fine!("streamed: chunks placed");
    note_windows(windows);
    #[cfg(feature = "diagnostics")]
    TOLD[0].fetch_add(1, Relaxed);
    let chunks: Vec<(usize, usize)> = chunks.iter().copied().filter(|&(title, size)| title != 0 && size != 0).collect();
    let given = crate::textures::mips::placed_pages(&chunks);
    crate::textures::mips::placed_arena_textures(&chunks);
    for &(title, size) in &chunks {
        let start = windows.bound(title);
        let Some(end) = start.checked_add(size) else { continue };
        crate::memory::finals::make(Class::Streamed, start, end, title);
    }
    give_up(&given);
}

fn give_up(pages: &[(usize, usize)]) {
    use windows_sys::Win32::System::Memory::{DiscardVirtualMemory, MEM_RESET, PAGE_NOACCESS, VirtualAlloc};
    if pages.is_empty() {
        return;
    }
    let _zone = kelvaroq_tracy::zone!("streamed: loaded textures' pages given up");
    let (mut discarded, mut reset, mut refused) = (0u64, 0u64, 0u64);
    let decommit = crate::memory::commit::arena_decommit() || crate::memory::commit::margin::arena_decommits();
    let trim = !decommit
        && crate::memory::commit::compact::trim_textures()
        && pages
            .iter()
            .any(|&(a, b)| b.saturating_sub(a) >= crate::memory::pager::PAGE);
    let (decommitted, left) = if decommit {
        crate::memory::pager::give_up(pages)
    } else if trim {
        crate::memory::pager::give_up_large(pages)
    } else {
        (0, Vec::new())
    };
    discarded += decommitted;
    let pages = if decommit || trim { &left[..] } else { pages };
    if crate::memory::commit::margin::arena_decommit_on() {
        crate::memory::pager::note_kept(pages);
    }
    for &(a, b) in pages {
        let len = b - a;
        let done = unsafe { DiscardVirtualMemory(a as *mut _, len) } == 0;
        if done {
            discarded += len as u64;
            continue;
        }
        let done = !unsafe { VirtualAlloc(a as *const _, len, MEM_RESET, PAGE_NOACCESS) }.is_null();
        if done {
            reset += len as u64;
        } else {
            refused += len as u64;
        }
    }
    crate::textures::mips::given_up(discarded, reset, refused);
}

pub fn filled(windows: Windows, memory: usize, len: usize) {
    let _zone = kelvaroq_tracy::zone_fine!("streamed: filled");
    if memory == 0 || len == 0 {
        return;
    }
    note_windows(windows);
    crate::memory::streamed::card_pieces::filled(memory, len);
}

#[derive(Clone, Copy, Debug)]
pub enum Release {
    Chunk,
    InMap,
}

pub fn released(windows: Windows, title: usize, size: usize, how: Release) {
    let _zone = kelvaroq_tracy::zone_fine!("streamed: released");
    crate::textures::events::released(windows.bound(title), size.max(1));
    note_windows(windows);
    #[cfg(feature = "diagnostics")]
    TOLD[1].fetch_add(1, Relaxed);
    let start = windows.bound(title);
    crate::memory::finals::end(
        start,
        start.saturating_add(size.max(1)),
        match how {
            Release::Chunk => Ended::Released,
            Release::InMap => Ended::ReleasedInMap,
        },
    );
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    use crate::memory::finals::Reader;
    use crate::memory::finals::counts::*;
    let c = take(Class::Streamed);
    let told: [u64; 2] = std::array::from_fn(|i| TOLD[i].swap(0, Relaxed));
    let per = |i: usize| c[i] as f64 / frames;
    let mb = |i: usize| c[i] as f64 / 1e6 / frames;
    let (now, now_bytes) = now(Class::Streamed);
    tracing::debug!(
        "  streamed chunks: now {} final ranges, {:.1} MB; per frame {:.1} placements of \
         {:.1} chunks ({:.2} MB), {:.1} releases; ranges ended by: a placement over them {:.1}, a release {:.1}, a \
         release in a map (tiny chunks, maps going back whole) {:.1}, a copy-back of shader writes {:.2}, another write \
         of ours {:.2}; {:.2} remaps of the runtime's over final ranges (nothing ended); since the start {} ranges \
         ended by copy-backs (final ranges the GPU wrote)",
        now,
        now_bytes as f64 / 1e6,
        told[0] as f64 / frames,
        per(MADE),
        mb(MADE_BYTES),
        told[1] as f64 / frames,
        per(ENDED + Ended::Replaced as usize),
        per(ENDED + Ended::Released as usize),
        per(ENDED + Ended::ReleasedInMap as usize),
        per(ENDED + Ended::CopiedBack as usize),
        per(ENDED + Ended::Written as usize),
        per(REMAPS),
        ever(Class::Streamed, EVER_COPIED_BACK),
    );
    tracing::debug!(
        "  streamed chunks per frame, not asked and not copied because final: buffer refreshes {:.0} pieces {:.2} MB \
         ({:.0} refreshes with nothing else to do), root views by size {:.0} pieces {:.2} MB ({:.0} whole); \
         copied once: buffer refreshes {:.0} ({:.2} MB), root views by size {:.0} ({:.2} MB); root views bound with a \
         size: {:.0} inside one final range, {:.1} partly in final ranges, {:.0} in none",
        per(SKIPS),
        mb(SKIP_BYTES),
        per(SKIPPED_WHOLE),
        per(SKIPS + 1),
        mb(SKIP_BYTES + 1),
        per(SKIPPED_WHOLE + 1),
        per(UPLOADS),
        mb(UPLOAD_BYTES),
        per(UPLOADS + 1),
        mb(UPLOAD_BYTES + 1),
        per(VIEWS_INSIDE),
        per(VIEWS_PARTLY),
        per(VIEWS_OUTSIDE),
    );
    let readers = ["other readers", "buffer refreshes", "root views by size"];
    tracing::debug!(
        "  streamed chunks per frame, read from title memory inside final ranges: {}; once per generation {:.2} MB; \
         by the check {:.2} MB",
        readers.iter().enumerate().map(|(i, w)| format!("{w} {:.2} MB", mb(READ_INSIDE + i))).collect::<Vec<_>>().join(", "),
        mb(READ_INSIDE + Reader::Once as usize),
        mb(READ_INSIDE + Reader::Check as usize),
    );
}
