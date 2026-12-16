use super::Mode;
use std::sync::atomic::{AtomicU32, Ordering};

pub(super) const STRIDE: usize = 0x40;
const RING_BYTES: usize = 0x6008;
const CAPACITY: u32 = 2048;

#[derive(Default, Clone, Copy)]
pub(super) struct Pool {
    workers: u32,
    busy: u32,
    ready: u32,
}

#[derive(Default)]
pub(super) struct Sample {
    pub queued: bool,
    pub stranded: bool,
    pub asked: u32,
    pub additional: u32,
}

impl Pool {
    fn stranded(self) -> bool {
        self.ready != 0 && self.busy < self.workers
    }

    fn target(self, mode: Mode) -> u32 {
        match mode {
            Mode::Report => 0,
            Mode::Demand => (self.busy + self.ready).min(self.workers),
            Mode::All => self.workers,
        }
    }
}

pub(super) fn review(
    mode: Mode,
    unfinished: impl Fn() -> bool,
    read: impl Fn(usize) -> Pool,
    mut signal: impl FnMut(usize, u32),
) -> Sample {
    if !unfinished() {
        return Sample::default();
    }
    let pools = [read(0), read(1)];
    let mut sample = Sample {
        queued: pools.iter().any(|pool| pool.ready > 0),
        stranded: pools.iter().any(|pool| pool.stranded()),
        ..Sample::default()
    };
    if sample.stranded && mode != Mode::Report {
        for (index, pool) in pools.into_iter().enumerate() {
            let target = pool.target(mode);
            if target > pool.busy && unfinished() {
                signal(index, target);
                sample.asked += target;
                sample.additional += target - pool.busy;
            }
        }
    }
    sample
}

/// # Safety
/// The checked graph is live. Both pool slots and their startup allocations
/// stay mapped for the frame. The title alone writes their aligned words.
pub(super) unsafe fn snapshot(base: usize, index: usize) -> Pool {
    let descriptor = base + index * STRIDE;
    let word = |at: usize| unsafe { AtomicU32::from_ptr(at as *mut u32) }.load(Ordering::Acquire);
    let pointer = |at: usize| unsafe { (at as *const usize).read_volatile() };
    let workers = word(descriptor + 0x14);
    let last = word(descriptor + 0x18);
    let flags = pointer(descriptor);
    let queues = pointer(descriptor + 8);
    if word(descriptor + 0x20) != 1
        || word(descriptor + 0x10) != index as u32
        || !(1..=64).contains(&workers)
        || last > 6
        || flags == 0
        || queues == 0
        || (flags | queues) & 3 != 0
    {
        return Pool::default();
    }
    let mut busy = 0;
    for worker in 0..workers as usize {
        match word(flags + worker * 0x40 + 0x10) {
            0 => (),
            1 => busy += 1,
            _ => return Pool::default(),
        }
    }
    let mut ready = 0;
    for level in 0..=last as usize {
        let queue = queues + level * RING_BYTES;
        let head = word(queue + 4);
        let count = word(queue).wrapping_sub(head);
        if count > CAPACITY {
            continue;
        }
        for offset in 0..count.min(workers - ready) {
            let ticket = head.wrapping_add(offset);
            let slot = (ticket % CAPACITY) as usize;
            if word(queue + 8 + slot * 4) != ticket.wrapping_add(1) {
                break;
            }
            ready += 1;
        }
        if ready == workers {
            break;
        }
    }
    Pool {
        workers,
        busy,
        ready,
    }
}
