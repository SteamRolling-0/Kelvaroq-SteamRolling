// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

use super::census::{self, CLASSES};
use super::{Kind, METHODS, Origin, Piece, STEP};
use crate::memory::{card_budget, host_pools};

mod clear;

const MIB: u64 = 1 << 20;
const PLACES: usize = 2;
const BINS: usize = CLASSES * PLACES;
const BATCH: usize = 64;

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| asked(std::env::var("KELVAROQ_COPIES_RECYCLE").ok().as_deref()))
}

fn asked(value: Option<&str>) -> bool {
    value == Some("1")
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Bin(usize);

impl Bin {
    fn new(kind: Kind, bytes: u64) -> Option<Self> {
        let place = match kind {
            Kind::Card => 0,
            Kind::Shared => 1,
            _ => return None,
        };
        Some(Self(place * CLASSES + census::class(bytes)?))
    }

    fn place(self) -> usize {
        self.0 / CLASSES
    }

    fn kind(self) -> Kind {
        if self.place() == 0 {
            Kind::Card
        } else {
            Kind::Shared
        }
    }

    fn len(self) -> u64 {
        (self.0 % CLASSES + 1) as u64 * STEP
    }

    fn pieces(self) -> u64 {
        2 * MIB / self.len()
    }

    fn bytes(self) -> u64 {
        self.pieces() * self.len()
    }
}

fn fits(held: u64, bin: Bin) -> bool {
    let source = if bin.place() == 0 { MIB } else { 0 };
    held + bin.bytes() + source <= 64 * MIB
}

#[derive(Clone, Copy)]
struct Location {
    heap: usize,
    at: u64,
}

struct Ready {
    loc: Location,
    buffer: ID3D12Resource,
}

struct Slab {
    heap: ID3D12Heap,
    bin: Bin,
    free: u64,
    idle: Instant,
}

impl Slab {
    fn idle_for(&self, delay: Duration) -> bool {
        self.free == self.bin.pieces() && self.idle.elapsed() >= delay
    }
}

struct Stock<T> {
    bins: [Vec<T>; BINS],
    growing: [bool; BINS],
    wanted: VecDeque<Bin>,
}

impl<T> Default for Stock<T> {
    fn default() -> Self {
        Self {
            bins: Default::default(),
            growing: [false; BINS],
            wanted: VecDeque::new(),
        }
    }
}

impl<T> Stock<T> {
    fn take(&mut self, bin: Bin) -> Option<T> {
        let piece = self.bins[bin.0].pop();
        if piece.is_none() && !self.growing[bin.0] {
            self.growing[bin.0] = true;
            self.wanted.push_back(bin);
        }
        piece
    }
}

#[derive(Default)]
struct Book {
    slabs: Vec<Option<Slab>>,
    stock: Stock<Ready>,
    dirty: VecDeque<Location>,
    cooling: VecDeque<(u64, Vec<Ready>)>,
    held: [u64; PLACES],
    live: [u64; PLACES],
    stopped: bool,
}

impl Book {
    fn publish(&mut self, pieces: Vec<Ready>) {
        for piece in pieces {
            let slab = self.slabs[piece.loc.heap].as_mut().unwrap();
            slab.free += 1;
            if slab.free == slab.bin.pieces() {
                slab.idle = Instant::now();
            }
            self.stock.bins[slab.bin.0].push(piece);
        }
    }

    fn advance(&mut self, finished: u64) {
        while self
            .cooling
            .front()
            .is_some_and(|(at, _)| aged(*at, finished))
        {
            let (_, batch) = self.cooling.pop_front().unwrap();
            self.publish(batch);
        }
    }

    fn install(&mut self, bin: Bin, heap: ID3D12Heap, buffers: Vec<ID3D12Resource>) {
        let number = self
            .slabs
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.slabs.len());
        if number == self.slabs.len() {
            self.slabs.push(None);
        }
        self.slabs[number] = Some(Slab {
            heap,
            bin,
            free: 0,
            idle: Instant::now(),
        });
        self.held[bin.place()] += bin.bytes();
        self.publish(
            buffers
                .into_iter()
                .enumerate()
                .map(|(i, buffer)| Ready {
                    loc: Location {
                        heap: number,
                        at: i as u64 * bin.len(),
                    },
                    buffer,
                })
                .collect(),
        );
    }

    fn trim(&mut self, place: usize, delay: Duration) -> Option<(Vec<Ready>, Slab)> {
        let number = self.slabs.iter().position(|s| {
            s.as_ref()
                .is_some_and(|s| s.bin.place() == place && s.idle_for(delay))
        })?;
        let slab = self.slabs[number].take()?;
        let bin = slab.bin;
        let stack = &mut self.stock.bins[bin.0];
        let (gone, rest) = std::mem::take(stack)
            .into_iter()
            .partition(|p| p.loc.heap == number);
        *stack = rest;
        self.held[place] -= bin.bytes();
        Some((gone, slab))
    }
}

fn aged(at: u64, finished: u64) -> bool {
    finished.saturating_sub(at) >= 2
}

static DEVICE: OnceLock<Option<ID3D12Device>> = OnceLock::new();
static BOOK: std::sync::LazyLock<Mutex<Book>> = std::sync::LazyLock::new(Default::default);
static WAKE: Condvar = Condvar::new();
static HITS: [AtomicU64; BINS] = [const { AtomicU64::new(0) }; BINS];
static MISSES: [AtomicU64; BINS] = [const { AtomicU64::new(0) }; BINS];

fn book() -> MutexGuard<'static, Book> {
    BOOK.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn take(
    device: &ID3D12Device,
    kind: Kind,
    pool: host_pools::Pool,
    size: u64,
) -> Option<ID3D12Resource> {
    let bin = Bin::new(kind, size)?;
    let taken = census::turned(bin.place(), bin.0 % CLASSES)
        .then(|| try_take(device, bin, pool, size))
        .flatten();
    let counts = if taken.is_some() { &HITS } else { &MISSES };
    counts[bin.0].fetch_add(1, Relaxed);
    taken
}

fn try_take(
    device: &ID3D12Device,
    bin: Bin,
    pool: host_pools::Pool,
    size: u64,
) -> Option<ID3D12Resource> {
    let owner = DEVICE.get_or_init(|| {
        let worker = device.clone();
        std::thread::Builder::new()
            .name("kelvaroq-copy-clear".into())
            .spawn(move || {
                let _ = run(&worker);
                book().stopped = true;
                tracing::warn!("small copies: clear queue unavailable, using fresh buffers");
            })
            .ok()?;
        Some(device.clone())
    });
    if owner.as_ref()? != device {
        return None;
    }
    let (piece, narrow) = {
        let mut b = book();
        if b.stopped {
            return None;
        }
        b.advance(crate::host::finished());
        let Some(piece) = b.stock.take(bin) else {
            WAKE.notify_one();
            return None;
        };
        let slab = b.slabs[piece.loc.heap].as_mut().unwrap();
        slab.free -= 1;
        let narrow = (size != bin.len()).then(|| slab.heap.clone());
        b.live[bin.place()] += bin.len();
        (piece, narrow)
    };
    let Ready { loc, buffer } = piece;
    let buffer = if let Some(heap) = narrow {
        drop(buffer);
        let Some(exact) = clear::place(device, &heap, loc.at, size) else {
            returned(loc.heap, loc.at);
            return None;
        };
        exact
    } else {
        buffer
    };
    Piece {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool,
        kind: bin.kind(),
        heap: loc.heap,
        at: loc.at,
        len: bin.len(),
        origin: Origin::Recycled,
    }
    .attach(buffer)
}

pub(super) fn returned(heap: usize, at: u64) {
    let mut b = book();
    let bin = b.slabs[heap].as_ref().unwrap().bin;
    b.live[bin.place()] -= bin.len();
    b.dirty.push_back(Location { heap, at });
    WAKE.notify_one();
}

fn run(device: &ID3D12Device) -> Option<()> {
    let mut queue = clear::Queue::new(device)?;
    loop {
        let mut b = book();
        if b.dirty.is_empty() && b.stock.wanted.is_empty() {
            b = WAKE
                .wait_timeout(b, Duration::from_millis(250))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        b.advance(crate::host::finished());
        let mut dirty = Vec::new();
        while dirty.len() < BATCH
            && let Some(loc) = b.dirty.pop_front()
        {
            let slab = b.slabs[loc.heap].as_ref()?;
            dirty.push((loc, slab.heap.clone(), slab.bin.len()));
        }
        let wanted = b.stock.wanted.pop_front();
        drop(b);
        if !dirty.is_empty() && queue.clear(device, dirty).is_none() {
            std::mem::forget(queue);
            return None;
        }
        if let Some(bin) = wanted {
            refill(device, bin);
            book().stock.growing[bin.0] = false;
        }
        if card_budget::pressure::giving() {
            discard(0, Duration::from_secs(1));
        }
        if card_budget::pressure::commit_near() {
            discard(1, Duration::ZERO);
        }
    }
}

fn discard(place: usize, delay: Duration) {
    let gone = book().trim(place, delay);
    if let Some((buffers, slab)) = gone {
        host_pools::heap_of_pieces_gone(slab.bin.kind().place(), slab.bin.bytes());
        drop(buffers);
        drop(slab);
    }
}

fn refill(device: &ID3D12Device, bin: Bin) {
    if card_budget::pressure::commit_near() || !book().stock.bins[bin.0].is_empty() {
        return;
    }
    let room = || fits(book().held[bin.place()], bin);
    if !room() {
        discard(bin.place(), Duration::from_secs(1));
        if !room() {
            return;
        }
    }
    if let Some((heap, buffers)) = clear::make(device, bin) {
        book().install(bin, heap, buffers);
    }
}

pub(super) fn line() -> String {
    if !enabled() {
        return String::new();
    }
    let (held, live) = {
        let b = book();
        (b.held, b.live)
    };
    let hits = HITS.each_ref().map(|n| n.swap(0, Relaxed));
    let misses = MISSES.each_ref().map(|n| n.swap(0, Relaxed));
    format!(
        "; recycle_held={held:?} recycle_live={live:?} recycle_hits={hits:?} recycle_misses={misses:?}"
    )
}
