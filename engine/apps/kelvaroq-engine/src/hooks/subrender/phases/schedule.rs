// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cmp::Reverse;
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};

pub const RAISED: i32 = 1;
pub const UNREAD: i32 = i32::MAX;
pub const RAISE_FROM: usize = 16;
pub const HEAVY_US: u32 = 1_200;
pub const PICK_US: u32 = 3_000;
pub const MOST_AHEAD: usize = 6;
pub const IN_ORDER: u32 = 2;
pub const MOST_THREADS: u32 = 8;
pub const MOST_SLOTS: usize = 128;
pub const MOST_QUEUED: usize = 120;
pub const DURATION_SLOTS: usize = 499;
pub const SAMPLE_CAP_US: u32 = 50_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Guest,
    Timed,
    Dynamic,
}

impl Order {
    pub fn read(value: Option<&str>) -> Self {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("0" | "fifo") => Self::Guest,
            Some("timed") => Self::Timed,
            _ => Self::Dynamic,
        }
    }
}

pub fn raise_on(value: Option<&str>, processors: impl FnOnce() -> usize) -> bool {
    match value.map(str::trim) {
        Some("1") => true,
        Some("0") => false,
        _ => processors() >= RAISE_FROM,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub wait: usize,
    pub function: usize,
    pub id: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Phase {
    pub ready: bool,
    pub function: usize,
    pub id: u32,
}

/// # Safety
/// `task` is a live task record. Its phase, when not null, is a live phase record laid out as
/// `layout`, whose wait semaphore, when not null, starts with its count (an aligned i32).
pub unsafe fn phase_of(task: usize, layout: &Layout) -> Option<Phase> {
    unsafe {
        let phase = (task as *const usize).read_unaligned();
        if phase == 0 {
            return None;
        }
        let wait = ((phase + layout.wait) as *const usize).read_unaligned();
        let ready = wait == 0 || AtomicI32::from_ptr(wait as *mut i32).load(Ordering::Acquire) < 0;
        let function = ((phase + layout.function) as *const usize).read_unaligned();
        let id = ((phase + layout.id) as *const u32).read_unaligned();
        Some(Phase {
            ready,
            function,
            id,
        })
    }
}

pub fn critical(phase: &Phase, base: usize, lighting: usize, rt_bvh: (usize, u32)) -> bool {
    let rva = phase.function.wrapping_sub(base);
    rva == lighting || (rva, phase.id) == rt_bvh
}

pub trait ThreadPriority {
    fn get(&mut self) -> i32;
    fn set(&mut self, priority: i32) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raise {
    Kept,
    Failed,
    From(i32),
}

pub fn raise(thread: &mut impl ThreadPriority, target: i32) -> Raise {
    let before = thread.get();
    if before == UNREAD || before >= target {
        Raise::Kept
    } else if thread.set(target) {
        Raise::From(before)
    } else {
        Raise::Failed
    }
}

pub fn restore(thread: &mut impl ThreadPriority, raised: Raise) -> bool {
    match raised {
        Raise::From(before) => thread.set(before),
        Raise::Kept | Raise::Failed => true,
    }
}

pub fn smoothed(last: u32, sample_us: u64) -> u32 {
    let sample = sample_us.min(u64::from(SAMPLE_CAP_US));
    if last == 0 {
        return sample as u32;
    }
    ((u64::from(last) * 7 + sample) / 8) as u32
}

pub fn duration_key(function_rva: usize, id: u32) -> u64 {
    (1 << 63) | ((function_rva as u64 & 0x7FFF_FFFF) << 32) | u64::from(id)
}

pub fn duration_slot(keys: &[AtomicU64], key: u64, claim: bool) -> Option<usize> {
    let len = keys.len();
    let start = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as usize % len.max(1);
    for probe in 0..len {
        let slot = (start + probe) % len;
        let found = keys[slot].load(Ordering::Acquire);
        if found == key {
            return Some(slot);
        }
        if found != 0 {
            continue;
        }
        if !claim {
            return None;
        }
        match keys[slot].compare_exchange(0, key, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return Some(slot),
            Err(other) if other == key => return Some(slot),
            Err(_) => {}
        }
    }
    None
}

pub fn starting_weight(
    function_rva: usize,
    id: u32,
    by_id: &[(usize, u32, u32)],
    by_function: &[(usize, u32)],
) -> u32 {
    if let Some(&(_, _, us)) = by_id
        .iter()
        .find(|&&(f, n, _)| f == function_rva && n == id)
    {
        return us;
    }
    by_function
        .iter()
        .find(|&&(f, _)| f == function_rva)
        .map_or(0, |&(_, us)| us)
}

pub fn weight(measured: u32, starting: impl FnOnce() -> u32) -> u32 {
    if measured > 0 { measured } else { starting() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Queued {
    pub ready: bool,
    pub weight: u32,
}

impl Queued {
    pub const fn new(ready: bool, weight: u32) -> Self {
        Self { ready, weight }
    }

    pub fn ahead_weight(self) -> u32 {
        if self.ready { self.weight } else { 0 }
    }
}

/// # Safety
/// As [`phase_of`].
pub unsafe fn queued(
    task: usize,
    layout: &Layout,
    base: usize,
    weigh: impl FnOnce(usize, u32) -> u32,
) -> Queued {
    match unsafe { phase_of(task, layout) } {
        None => Queued::new(true, 0),
        Some(p) => Queued::new(p.ready, weigh(p.function.wrapping_sub(base), p.id)),
    }
}

pub struct Ring<'a> {
    pub slots: &'a mut [usize],
    pub read: usize,
    pub write: usize,
    pub count: usize,
}

impl Ring<'_> {
    fn slot(&self, k: usize) -> usize {
        (self.read + 1 + k) & (self.slots.len() - 1)
    }

    pub fn task(&self, k: usize) -> usize {
        self.slots[self.slot(k)]
    }

    pub fn orderable(&self) -> bool {
        let len = self.slots.len();
        len.is_power_of_two()
            && len <= MOST_SLOTS
            && (2..=MOST_QUEUED).contains(&self.count)
            && (self.read + self.count) % len == self.write % len
    }

    pub fn wave(&self) -> usize {
        let queued = self.count.min(self.slots.len());
        (0..queued).take_while(|&k| self.task(k) != 0).count()
    }
}

pub fn order_wave(queued: &[Queued], ahead: usize, order: &mut [u8; MOST_SLOTS]) -> usize {
    let n = queued.len().min(MOST_SLOTS);
    let mut heavy = [0u8; MOST_SLOTS];
    let mut heavies = 0;
    for (i, task) in queued[..n].iter().enumerate() {
        if task.ahead_weight() >= HEAVY_US {
            heavy[heavies] = i as u8;
            heavies += 1;
        }
    }
    heavy[..heavies].sort_unstable_by_key(|&i| (Reverse(queued[usize::from(i)].ahead_weight()), i));
    let went = heavies.min(ahead);
    order[..went].copy_from_slice(&heavy[..went]);
    let mut next = went;
    for i in 0..n as u8 {
        if !heavy[..went].contains(&i) {
            order[next] = i;
            next += 1;
        }
    }
    went
}

pub fn reorder_wave(
    ring: &mut Ring<'_>,
    pinned: usize,
    ahead: usize,
    queued: impl Fn(usize) -> Queued,
) -> Option<usize> {
    if !ring.orderable() {
        return None;
    }
    let wave = ring.wave();
    let pinned = pinned.min(wave);
    let n = wave - pinned;
    let mut tasks = [0usize; MOST_SLOTS];
    let mut seen = [Queued::new(false, 0); MOST_SLOTS];
    for k in 0..n {
        tasks[k] = ring.task(pinned + k);
        seen[k] = queued(tasks[k]);
    }
    let mut order = [0u8; MOST_SLOTS];
    let went = order_wave(&seen[..n], ahead, &mut order);
    for k in 0..n {
        let slot = ring.slot(pinned + k);
        ring.slots[slot] = tasks[usize::from(order[k])];
    }
    Some(went)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picked {
    pub place: usize,
    pub over_waiting: bool,
}

pub fn pick(ring: &Ring<'_>, queued: impl Fn(usize) -> Queued) -> Option<Picked> {
    let head = queued(ring.task(0));
    let mut best: Option<(usize, u32)> = None;
    for k in 1..ring.count.min(ring.slots.len()) {
        let task = ring.task(k);
        if task == 0 {
            break;
        }
        let weight = queued(task).ahead_weight();
        if weight > best.map_or(0, |(_, w)| w) {
            best = Some((k, weight));
        }
    }
    let (place, weight) = best?;
    let over = !head.ready || (weight >= PICK_US && weight > head.weight);
    over.then_some(Picked {
        place,
        over_waiting: !head.ready,
    })
}

pub fn bring_to_head(ring: &mut Ring<'_>, k: usize) {
    let task = ring.task(k);
    for j in (1..=k).rev() {
        let (to, from) = (ring.slot(j), ring.slot(j - 1));
        ring.slots[to] = ring.slots[from];
    }
    let head = ring.slot(0);
    ring.slots[head] = task;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    Ahead,
    InOrder,
    MayPick,
}

pub struct Ahead {
    takes: AtomicU32,
    granted: AtomicU32,
    running: AtomicU32,
    threads: AtomicU32,
}

impl Default for Ahead {
    fn default() -> Self {
        Self::new()
    }
}

impl Ahead {
    pub const fn new() -> Self {
        Self {
            takes: AtomicU32::new(0),
            granted: AtomicU32::new(0),
            running: AtomicU32::new(0),
            threads: AtomicU32::new(0),
        }
    }

    pub fn room(threads: u32, running: u32) -> usize {
        threads.saturating_sub(IN_ORDER).saturating_sub(running) as usize
    }

    pub fn hand_out(&self, woken: usize, threads: u32) -> (usize, usize) {
        let taken = self.takes.swap(0, Ordering::AcqRel);
        let threads = woken.min(threads as usize).min(MOST_THREADS as usize) as u32;
        self.threads.store(threads, Ordering::Relaxed);
        let pinned = self.granted.load(Ordering::Relaxed).saturating_sub(taken);
        self.granted.store(pinned, Ordering::Relaxed);
        let room = Self::room(threads, self.running.load(Ordering::Acquire));
        (room.min(MOST_AHEAD), pinned as usize)
    }

    pub fn put_ahead(&self, went: usize) {
        self.granted.fetch_add(went as u32, Ordering::Relaxed);
        self.running.fetch_add(went as u32, Ordering::AcqRel);
    }

    pub fn take(&self, count: usize) -> Take {
        let taken = self.takes.fetch_add(1, Ordering::Relaxed);
        let threads = self.threads.load(Ordering::Relaxed);
        let running = self.running.load(Ordering::Acquire);
        if taken < self.granted.load(Ordering::Relaxed) {
            Take::Ahead
        } else if count <= 1
            || count > MOST_QUEUED
            || taken < threads
            || Self::room(threads, running) == 0
        {
            Take::InOrder
        } else {
            Take::MayPick
        }
    }

    pub fn picked(&self) {
        self.running.fetch_add(1, Ordering::AcqRel);
    }

    pub fn finished(&self) {
        let less = |n: u32| n.checked_sub(1);
        let _ = self
            .running
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, less);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CallSite {
    pub name: &'static str,
    pub rva: usize,
    pub bytes: [u8; 5],
}

impl CallSite {
    pub fn target(&self) -> usize {
        let [_, b1, b2, b3, b4] = self.bytes;
        (self.rva + 5).wrapping_add_signed(i32::from_le_bytes([b1, b2, b3, b4]) as isize)
    }
}

pub fn place_group<H: Copy, E: std::fmt::Display>(
    sites: &[(CallSite, H)],
    read: impl Fn(&CallSite) -> [u8; 5],
    mut place: impl FnMut(&CallSite, H) -> Result<(), E>,
    mut undo: impl FnMut(&CallSite) -> Result<(), E>,
) -> Result<(), String> {
    for (site, _) in sites {
        let found = read(site);
        if site.bytes[0] != 0xE8 || found != site.bytes {
            let (name, rva, build) = (site.name, site.rva, site.bytes);
            return Err(format!(
                "{name} at title+{rva:#x}: {found:02x?}, the build's {build:02x?}"
            ));
        }
    }
    for (n, &(site, hook)) in sites.iter().enumerate() {
        if let Err(e) = place(&site, hook) {
            let mut why = format!("{} at title+{:#x} not redirected: {e}", site.name, site.rva);
            for (done, _) in sites[..n].iter().rev() {
                if let Err(e) = undo(done) {
                    let (name, rva) = (done.name, done.rva);
                    why += &format!(
                        "; {name} at title+{rva:#x} stays redirected and passes through: {e}"
                    );
                }
            }
            return Err(why);
        }
    }
    Ok(())
}
