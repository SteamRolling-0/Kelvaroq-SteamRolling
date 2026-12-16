// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

pub(crate) const SLOT_BYTES: u64 = 512;
const SLOTS: usize = 128;
const RING_BYTES: u64 = SLOT_BYTES * SLOTS as u64;
const WORDS: usize = SLOTS / 64;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("KELVAROQ_READBACK_RING")
            .ok()
            .is_none_or(|v| v.trim() != "0")
    })
}

pub(crate) struct Ring {
    buffer: ID3D12Resource,
    data: *const u8,
    taken: [AtomicU64; WORDS],
}

unsafe impl Send for Ring {}
unsafe impl Sync for Ring {}

impl Ring {
    pub(crate) fn over(buffer: ID3D12Resource) -> Option<Arc<Ring>> {
        let mut data = std::ptr::null_mut();
        unsafe { buffer.Map(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }), Some(&mut data)) }.ok()?;
        (!data.is_null()).then(|| {
            Arc::new(Ring {
                buffer,
                data: data.cast_const().cast(),
                taken: [const { AtomicU64::new(0) }; WORDS],
            })
        })
    }

    pub(crate) fn take(self: &Arc<Self>) -> Option<Slot> {
        for (word, bits) in self.taken.iter().enumerate() {
            let mut now = bits.load(Ordering::Relaxed);
            while now != u64::MAX {
                let bit = (!now).trailing_zeros();
                match bits.compare_exchange_weak(
                    now,
                    now | 1 << bit,
                    Ordering::Acquire,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => {
                        return Some(Slot {
                            ring: self.clone(),
                            index: word as u32 * 64 + bit,
                        });
                    }
                    Err(seen) => now = seen,
                }
            }
        }
        None
    }

    pub(crate) fn taken(&self) -> u32 {
        self.taken
            .iter()
            .map(|b| b.load(Ordering::Relaxed).count_ones())
            .sum()
    }

    fn give(&self, index: u32) {
        self.taken[index as usize / 64].fetch_and(!(1 << (index % 64)), Ordering::Release);
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        unsafe {
            self.buffer
                .Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }))
        };
    }
}

pub(crate) struct Slot {
    ring: Arc<Ring>,
    index: u32,
}

impl Slot {
    pub(crate) fn buffer(&self) -> &ID3D12Resource {
        &self.ring.buffer
    }

    pub(crate) fn offset(&self) -> u64 {
        u64::from(self.index) * SLOT_BYTES
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.ring.give(self.index);
    }
}

pub(crate) struct Rows {
    buffer: ID3D12Resource,
    slot: Option<Slot>,
    dst: usize,
    shape: [usize; 3],
}

impl Rows {
    pub(crate) fn new(
        buffer: ID3D12Resource,
        slot: Option<Slot>,
        dst: *mut u8,
        shape: [usize; 3],
    ) -> Rows {
        Rows {
            buffer,
            slot,
            dst: dst as usize,
            shape,
        }
    }

    pub(crate) fn title_range(&self) -> Option<(usize, usize)> {
        let [row, rows, pitch] = self.shape;
        (row > 0 && rows > 0).then(|| {
            let span = rows
                .saturating_sub(1)
                .saturating_mul(pitch)
                .saturating_add(row);
            (self.dst, self.dst.saturating_add(span))
        })
    }

    pub(crate) fn deliver(&self) {
        let [row, rows, pitch] = self.shape;
        let from_row = row.next_multiple_of(256);
        match &self.slot {
            Some(slot) => {
                let at = slot.offset() as usize;
                let read = D3D12_RANGE {
                    Begin: at,
                    End: at + from_row * rows.saturating_sub(1) + row,
                };
                let mut data = std::ptr::null_mut();
                unsafe {
                    if slot.buffer().Map(0, Some(&read), Some(&mut data)).is_ok() && !data.is_null()
                    {
                        let from = slot.ring.data.add(at);
                        for line in 0..rows {
                            std::ptr::copy_nonoverlapping(
                                from.add(line * from_row),
                                (self.dst as *mut u8).add(line * pitch),
                                row,
                            );
                        }
                        slot.buffer()
                            .Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
                    }
                }
                add(DELIVERED_SLOT, 1);
            }
            None => {
                let mut data = std::ptr::null_mut();
                unsafe {
                    if self.buffer.Map(0, None, Some(&mut data)).is_ok() && !data.is_null() {
                        let from = data.cast::<u8>().cast_const();
                        for line in 0..rows {
                            std::ptr::copy_nonoverlapping(
                                from.add(line * from_row),
                                (self.dst as *mut u8).add(line * pitch),
                                row,
                            );
                        }
                        self.buffer.Unmap(0, None);
                    }
                }
            }
        }
        add(DELIVERED, 1);
    }
}

static RING: OnceLock<Option<Arc<Ring>>> = OnceLock::new();

fn ring(host: &Host) -> Option<&'static Arc<Ring>> {
    RING.get_or_init(|| {
        let buffer = host.read_back_buffer(Pool::ReadBack, RING_BYTES)?;
        name(&buffer, || "the slots of small texture read backs".into());
        add(RING_MADE, 1);
        Ring::over(buffer)
    })
    .as_ref()
}

pub(crate) fn destination(host: &Host, size: u64) -> Option<(ID3D12Resource, Option<Slot>)> {
    choose(
        on(),
        || ring(host),
        size,
        || host.read_back_buffer(Pool::ReadBack, size),
    )
}

fn choose<'a>(
    on: bool,
    ring: impl FnOnce() -> Option<&'a Arc<Ring>>,
    size: u64,
    make: impl FnOnce() -> Option<ID3D12Resource>,
) -> Option<(ID3D12Resource, Option<Slot>)> {
    let started = std::time::Instant::now();
    if on && size <= SLOT_BYTES {
        match ring().map(Ring::take) {
            Some(Some(slot)) => {
                add(SLOT, 1);
                add(SLOT_NS, started.elapsed().as_nanos() as u64);
                return Some((slot.buffer().clone(), Some(slot)));
            }
            Some(None) => add(FULL, 1),
            None => {}
        }
    }
    let made = make();
    let ns = started.elapsed().as_nanos() as u64;
    add(MADE, 1);
    add(MADE_NS, ns);
    SINCE[MADE_NS_MOST].fetch_max(ns, Ordering::Relaxed);
    made.map(|b| (b, None))
}

pub(crate) fn into_owned() {
    add(OWNED, 1);
}

const OWNED: usize = 0;
const SLOT: usize = 1;
const SLOT_NS: usize = 2;
const MADE: usize = 3;
const MADE_NS: usize = 4;
const MADE_NS_MOST: usize = 5;
const FULL: usize = 6;
const DELIVERED: usize = 7;
const DELIVERED_SLOT: usize = 8;
const RING_MADE: usize = 9;
static SINCE: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

fn add(at: usize, n: u64) {
    SINCE[at].fetch_add(n, Ordering::Relaxed);
}

pub(crate) fn line() -> Option<String> {
    let s: [u64; 10] = std::array::from_fn(|i| SINCE[i].swap(0, Ordering::Relaxed));
    if s[OWNED] + s[SLOT] + s[MADE] + s[DELIVERED] == 0 {
        return None;
    }
    let taken = RING.get().and_then(Option::as_ref).map_or(0, |r| r.taken());
    Some(format!(
        "texture read backs (KELVAROQ_READBACK_RING {}): {} straight into memory the GPU owns, {} into slots of the ring \
         ({:.3} ms taking them), {} into a Readback buffer made for each ({:.3} ms making them, the longest {} us; {} of them \
         with the ring full), {} delivered ({} from the ring), the ring made {} times, {taken} slots taken now",
        if on() { "on" } else { "off" },
        s[OWNED],
        s[SLOT],
        s[SLOT_NS] as f64 / 1e6,
        s[MADE],
        s[MADE_NS] as f64 / 1e6,
        s[MADE_NS_MOST] / 1000,
        s[FULL],
        s[DELIVERED],
        s[DELIVERED_SLOT],
        s[RING_MADE],
    ))
}
