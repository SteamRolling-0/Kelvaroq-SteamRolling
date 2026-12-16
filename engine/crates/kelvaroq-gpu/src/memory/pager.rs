// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

mod admission;
mod backoff;
mod pause;
mod placed;
mod refusals;
pub mod texture_budget;

use admission::Refusal;
pub use pause::StreamingPause;
pub(crate) use placed::give_up_large;

static ARENA_COMMITS_REFUSED: AtomicU64 = AtomicU64::new(0);

pub const PAGE: usize = 64 << 10;
const SLOT: usize = 4 << 10;
const BIG: u64 = 61442;
const MAX_ORDER: usize = 20;

#[derive(Debug)]
pub struct Title {
    pub lock: usize,
    pub lock_fn: usize,
    pub unlock_fn: usize,
    pub used: usize,
    pub budget: usize,
    pub starved: usize,
    pub peak: usize,
    pub categories: usize,
    pub pause: StreamingPause,
}

const CATEGORIES: usize = 10;

static TITLE: OnceLock<Title> = OnceLock::new();
static ASKED: AtomicU64 = AtomicU64::new(0);
static IN_FLIGHT: OnceLock<fn(usize, usize) -> bool> = OnceLock::new();
static ARENA: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
static RESERVED: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn meets_window(at: u64, len: u64) -> bool {
    let (base, size) = (ARENA[0].load(Relaxed) as u64, RESERVED.load(Relaxed) as u64);
    size != 0 && at < base + size && base < at.saturating_add(len.max(1))
}

pub(crate) fn in_arena(at: usize, len: usize) -> bool {
    let (base, size) = (ARENA[0].load(Relaxed), ARENA[1].load(Relaxed));
    size != 0 && at >= base && at.checked_add(len).is_some_and(|end| end <= base + size)
}

pub fn install(title: Title, in_flight: fn(usize, usize) -> bool, budget: Option<u64>) {
    let _ = TITLE.set(title);
    let _ = IN_FLIGHT.set(in_flight);
    ASKED.store(budget.unwrap_or(0), Relaxed);
}

fn lower_budget(asked: u64) {
    if asked == 0 {
        return;
    }
    let t = title();
    let own = unsafe { (t.budget as *const u64).read_volatile() };
    if own == 0 || asked >= own {
        tracing::warn!(
            asked_mb = asked >> 20,
            title_mb = own >> 20,
            "streamed memory: the budget asked for (--stream-budget) is not below the title's, which stays"
        );
        return;
    }
    let mut categories = [[0u64; 2]; CATEGORIES];
    for (i, c) in categories.iter_mut().enumerate() {
        let at = (t.categories + i * 8) as *mut u64;
        unsafe {
            c[0] = at.read_volatile();
            c[1] = texture_budget::scaled(c[0], asked, own);
            at.write_volatile(c[1]);
        }
    }
    unsafe { (t.budget as *mut u64).write_volatile(asked) };
    let lowered = admission::Lowered { set: asked, own };
    admission::set_lowered(lowered);
    let under = admission::Under {
        lowered,
        sized: own,
        ..admission::Under::default()
    };
    let reserve = admission::ceiling(admission::SMALL_REQUEST, asked, under) - asked;
    let mb = |i: usize| categories.iter().map(|c| format!("{:.1}", c[i] as f64 / 1048576.0)).collect::<Vec<_>>().join(", ");
    tracing::info!(
        "streamed memory: the title's pool budget lowered from {} MB to {} MB (--stream-budget), its category budgets from {} MB to {} MB; \
         requests of 256 KiB or less may go past it by {} MB, never past the title's own nor the commit margin's refusal",
        own >> 20,
        asked >> 20,
        mb(0),
        mb(1),
        reserve >> 20
    );
}

static OWN: OnceLock<(u64, [u64; CATEGORIES])> = OnceLock::new();

fn own_budgets(t: &Locked) -> (u64, [u64; CATEGORIES]) {
    *OWN.get_or_init(|| {
        unsafe {
            let budget = (t.0.budget as *const u64).read_volatile();
            let categories = std::array::from_fn(|i| ((t.0.categories + i * 8) as *const u64).read_volatile());
            (budget, categories)
        }
    })
}

pub(crate) fn pool() -> Option<(u64, u64, u64)> {
    if TITLE.get().is_none() || state().is_none() {
        return None;
    }
    let t = Locked::take();
    let own = own_budgets(&t).0;
    Some((t.used(), t.regular_budget(), own))
}

pub(crate) fn set_pool_budget(bytes: u64) -> u64 {
    set_pool_budgets(bytes, bytes)
}

pub(crate) fn set_pool_budgets(pool: u64, fit: u64) -> u64 {
    let t = Locked::take();
    let (own, categories) = own_budgets(&t);
    if own == 0 {
        return 0;
    }
    let clamp = |b: u64| if b >= own { own } else { b & !0xFFFF };
    let (set, fit) = (clamp(pool), clamp(fit));
    MARGIN_FIT.store(fit, Relaxed);
    write_categories(&t, &categories, own);
    t.replace_budget(set);
    drop(t);
    backoff::room_changed();
    set
}

static MARGIN_FIT: AtomicU64 = AtomicU64::new(u64::MAX);
static THIRD_FIT: AtomicU64 = AtomicU64::new(u64::MAX);

pub(crate) fn categories_fit(margin: u64, third: u64, own: u64) -> u64 {
    margin.min(third).min(own)
}

fn write_categories(t: &Locked, categories: &[u64; CATEGORIES], own: u64) {
    let fit = categories_fit(MARGIN_FIT.load(Relaxed), THIRD_FIT.load(Relaxed), own);
    for (i, &c) in categories.iter().enumerate() {
        let v = texture_budget::scaled(c, fit, own);
        unsafe { ((t.0.categories + i * 8) as *mut u64).write_volatile(v) };
    }
}

pub(crate) fn set_third_fit(fit: Option<u64>) -> bool {
    if TITLE.get().is_none() || state().is_none() {
        return false;
    }
    let t = Locked::take();
    let (own, categories) = own_budgets(&t);
    if own == 0 {
        return false;
    }
    THIRD_FIT.store(fit.map_or(u64::MAX, |f| if f >= own { own } else { f & !0xFFFF }), Relaxed);
    write_categories(&t, &categories, own);
    drop(t);
    backoff::room_changed();
    true
}

pub fn open(base: usize, len: usize) {
    let pages = (len / PAGE) as u32;
    RESERVED.store(len, Relaxed);
    let _ = MARKS.set((0..(pages as usize * PAGE / SMALL).div_ceil(64)).map(|_| AtomicU64::new(0)).collect());
    ARENA[0].store(base, Relaxed);
    ARENA[1].store(pages as usize * PAGE, Relaxed);
    if let Some(t) = TITLE.get() {
        texture_budget::apply(t, ASKED.load(Relaxed) & !0xFFFF);
    }
    *state() = Some(State::new(base, pages));
    tracing::debug!(
        base = format_args!("{base:#x}"),
        len = format_args!("{:#x}", pages as usize * PAGE),
        "streamed memory: the layer's allocator serves the pager's hand-outs from this arena (both of the pager's \
         windows)"
    );
    crate::raytracing::structures::window_opened(base as u64, len as u64);
}

pub fn not_reserved(len: usize) {
    tracing::error!(
        len = format_args!("{len:#x}"),
        "streamed memory: the arena could not be reserved; the pager's windows stay unset"
    );
}

fn title() -> &'static Title {
    TITLE.get().expect("the allocator is installed before the title runs")
}

struct Locked(&'static Title);

impl Locked {
    fn take() -> Locked {
        let t = title();
        let lock: extern "system" fn(usize) = unsafe { std::mem::transmute(t.lock_fn) };
        lock(t.lock);
        Locked(t)
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        let unlock: extern "system" fn(usize) = unsafe { std::mem::transmute(self.0.unlock_fn) };
        unlock(self.0.lock);
    }
}

impl Locked {
    fn used(&self) -> u64 {
        unsafe { (self.0.used as *const u64).read_volatile() }
    }
    fn set_used(&self, v: u64) {
        unsafe { (self.0.used as *mut u64).write_volatile(v) }
    }
    fn budget(&self) -> u64 {
        unsafe { (self.0.budget as *const u64).read_volatile() }
    }
    fn starve(&self) {
        unsafe { (self.0.starved as *mut u8).write_volatile(1) }
    }
    fn peak(&self) {
        let used = self.used();
        unsafe {
            let peak = self.0.peak as *mut u64;
            if peak.read_volatile() < used {
                peak.write_volatile(used);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Cpu,
    Gpu,
}

#[derive(Clone, Copy, Debug)]
struct Block {
    order: u8,
    kind: Kind,
    committed: u32,
}

#[derive(Clone, Copy, Debug)]
struct Small {
    gpu: bool,
    used: u16,
}

fn longest_free(used: u16) -> (u32, u32) {
    let (mut best, mut at, mut run) = ((0, 0), 0, 0);
    for slot in 0..16 {
        if used >> slot & 1 == 0 {
            if run == 0 {
                at = slot;
            }
            run += 1;
            if run > best.1 {
                best = (at, run);
            }
        } else {
            run = 0;
        }
    }
    best
}

fn first_fit(used: u16, n: u32) -> Option<u32> {
    let mask = ((1u32 << n) - 1) as u16;
    (0..=16 - n).find(|&slot| used & (mask << slot) == 0)
}

struct Buddy {
    free: Vec<BTreeSet<u32>>,
}

impl Buddy {
    fn new(pages: u32) -> Buddy {
        let mut free = vec![BTreeSet::new(); MAX_ORDER + 1];
        let mut at = 0u32;
        while at < pages {
            let order = (0..=MAX_ORDER as u32)
                .rev()
                .find(|&k| at % (1 << k) == 0 && at as u64 + (1u64 << k) <= pages as u64)
                .unwrap_or(0);
            free[order as usize].insert(at);
            at += 1 << order;
        }
        Buddy { free }
    }

    fn take(&mut self, order: usize) -> Option<u32> {
        let (mut k, at) =
            (order..=MAX_ORDER).filter_map(|k| Some((k, *self.free[k].first()?))).min_by_key(|&(_, at)| at)?;
        self.free[k].remove(&at);
        while k > order {
            k -= 1;
            self.free[k].insert(at + (1 << k));
        }
        Some(at)
    }

    fn give(&mut self, mut at: u32, mut order: usize) {
        while order < MAX_ORDER {
            let buddy = at ^ (1 << order);
            if !self.free[order].remove(&buddy) {
                break;
            }
            at = at.min(buddy);
            order += 1;
        }
        self.free[order].insert(at);
    }
}

fn order_for(bytes: u64) -> usize {
    let pages = bytes.div_ceil(PAGE as u64).max(1);
    pages.next_power_of_two().trailing_zeros() as usize
}

fn round64k(bytes: u64) -> u64 {
    bytes.wrapping_add(0xFFFF) & !0xFFFF
}

struct State {
    base: usize,
    pages: u32,
    buddy: Buddy,
    blocks: BTreeMap<u32, Block>,
    small: BTreeMap<u32, Small>,
    runs: [[BTreeSet<u32>; 17]; 2],
    resting: Vec<(u32, usize, u32)>,
    counted: u64,
    kept: BTreeMap<usize, usize>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    fn new(base: usize, pages: u32) -> State {
        State {
            base,
            pages,
            buddy: Buddy::new(pages),
            blocks: BTreeMap::new(),
            small: BTreeMap::new(),
            runs: std::array::from_fn(|_| std::array::from_fn(|_| BTreeSet::new())),
            resting: Vec::new(),
            counted: 0,
            kept: BTreeMap::new(),
        }
    }

    fn address(&self, page: u32) -> usize {
        self.base + page as usize * PAGE
    }

    fn page_of(&self, address: usize) -> Option<u32> {
        let off = address.checked_sub(self.base)?;
        let page = (off / PAGE) as u32;
        (page < self.pages).then_some(page)
    }

    fn written(&self, page: u32, order: usize) -> bool {
        let Some(f) = IN_FLIGHT.get() else { return false };
        let started = std::time::Instant::now();
        let written = f(self.address(page), PAGE << order);
        add(IN_FLIGHT_ASKS, 1);
        add(IN_FLIGHT_NS, started.elapsed().as_nanos() as u64);
        written
    }

    fn give(&mut self, page: u32, order: usize, committed: u32) {
        if self.written(page, order) {
            self.resting.push((page, order, committed));
            add(RESTED, 1);
        } else {
            self.decommit(page, committed);
            self.buddy.give(page, order);
        }
    }

    fn settle(&mut self) {
        if self.resting.is_empty() {
            return;
        }
        let resting = std::mem::take(&mut self.resting);
        for (page, order, committed) in resting {
            if self.written(page, order) {
                self.resting.push((page, order, committed));
            } else {
                self.decommit(page, committed);
                self.buddy.give(page, order);
            }
        }
    }

    fn commit(&self, page: u32, pages: u32) -> bool {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_READWRITE, VirtualAlloc};
        let _zone = kelvaroq_tracy::zone_fine!("streamed: arena pages committed");
        let started = std::time::Instant::now();
        let (at, len) = (self.address(page), pages as usize * PAGE);
        let commit = || unsafe { VirtualAlloc(at as *const _, len, MEM_COMMIT, PAGE_READWRITE) };
        let mut done = commit();
        if done.is_null() && crate::memory::commit::spent(&std::io::Error::last_os_error()) {
            crate::memory::commit::short(crate::memory::commit::Asker::Arena, len as u64, crate::memory::commit::ARENA_WAIT);
            done = commit();
            crate::memory::commit::asked_again(crate::memory::commit::Asker::Arena, !done.is_null());
        }
        add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
        if done.is_null() {
            let n = ARENA_COMMITS_REFUSED.fetch_add(1, Relaxed) + 1;
            if n.is_power_of_two() {
                tracing::error!(
                    at = format_args!("{at:#x}"),
                    len = format_args!("{len:#x}"),
                    refused = n,
                    error = std::io::Error::last_os_error().to_string(),
                    "streamed memory: the host refused to commit pages of the arena; the hand-out is refused \
                     (the title asks again; said at the first and at each power of two)"
                );
            }
            return false;
        }
        add(COMMITS, 1);
        COMMITTED.fetch_add(len as u64, Relaxed);
        let given = given_cleared(at, len);
        if given != 0 {
            GIVEN[NOW].fetch_sub(given, Relaxed);
        }
        true
    }

    fn decommit(&self, page: u32, pages: u32) {
        use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, VirtualFree};
        let _zone = kelvaroq_tracy::zone_fine!("streamed: arena pages decommitted");
        let started = std::time::Instant::now();
        let (at, len) = (self.address(page), pages as usize * PAGE);
        let done = unsafe { VirtualFree(at as *mut _, len, MEM_DECOMMIT) } != 0;
        add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
        if !done {
            tracing::error!(
                at = format_args!("{at:#x}"),
                len = format_args!("{len:#x}"),
                error = std::io::Error::last_os_error().to_string(),
                "streamed memory: the host refused to decommit pages of the arena; they stay committed"
            );
            return;
        }
        add(DECOMMITS, 1);
        let given = given_cleared(at, len);
        GIVEN[NOW].fetch_sub(given, Relaxed);
        COMMITTED.fetch_sub(len as u64 - given, Relaxed);
    }

    fn block(&mut self, bytes: u64, kind: Kind) -> Option<usize> {
        let order = order_for(bytes);
        self.settle();
        let Some(page) = self.buddy.take(order) else {
            add(REFUSED_ROOM, 1);
            return None;
        };
        let committed = (round64k(bytes) / PAGE as u64) as u32;
        if !self.commit(page, committed) {
            self.buddy.give(page, order);
            add(REFUSED_ROOM, 1);
            return None;
        }
        self.blocks.insert(page, Block { order: order as u8, kind, committed });
        self.counted += round64k(bytes);
        Some(self.address(page))
    }

    fn unblock(&mut self, address: usize, bytes: u64, kind: Kind, what: &str) -> Option<Block> {
        let page = self.page_of(address).filter(|&p| self.address(p) == address);
        let Some((page, b)) = page.and_then(|p| Some((p, *self.blocks.get(&p)?))) else {
            breach(format_args!("{what}: {address:#x}+{bytes:#x} is no block handed out; nothing is given back"));
            return None;
        };
        if b.kind != kind || (PAGE << b.order) < round64k(bytes) as usize {
            breach(format_args!(
                "{what}: {address:#x}+{bytes:#x} does not match the block handed out there ({:?}, {:#x} bytes); \
                 nothing is given back",
                b.kind,
                PAGE << b.order
            ));
            return None;
        }
        self.blocks.remove(&page);
        self.forget_kept(address, PAGE << b.order);
        self.give(page, b.order as usize, b.committed);
        self.counted = self.counted.saturating_sub(round64k(bytes));
        crate::memory::streamed::card_pieces::released(address, PAGE << b.order);
        crate::raytracing::structures::released(address, PAGE << b.order);
        Some(b)
    }

    fn live(&self, a: usize, b: usize) -> bool {
        let Some(page) = self.page_of(a) else { return false };
        if let Some((&first, block)) = self.blocks.range(..=page).next_back() {
            let start = self.address(first);
            if a >= start && b <= start + (PAGE << block.order) {
                return true;
            }
        }
        let Some(small) = self.small.get(&page) else { return false };
        let base = self.address(page);
        if b > base + PAGE || b <= a {
            return false;
        }
        let first = ((a - base) / SLOT) as u32;
        let n = (b - a).div_ceil(SLOT) as u32;
        let mask = (((1u32 << n) - 1) as u16) << first;
        small.used & mask == mask
    }

    fn forget_kept(&mut self, at: usize, len: usize) {
        if self.kept.is_empty() {
            return;
        }
        let end = at + len;
        let meeting: Vec<usize> = self
            .kept
            .range(..end)
            .rev()
            .take_while(|&(_, &b)| b > at)
            .map(|(&a, _)| a)
            .collect();
        for a in meeting {
            self.kept.remove(&a);
        }
    }

    fn index(&mut self, page: u32, s: Small, on: bool) {
        let run = if s.used == u16::MAX { 0 } else { longest_free(s.used).1 } as usize;
        if run == 0 {
            return;
        }
        let set = &mut self.runs[usize::from(s.gpu)][run];
        if on {
            set.insert(page);
        } else {
            set.remove(&page);
        }
    }

    fn set_small(&mut self, page: u32, s: Small) {
        if let Some(old) = self.small.insert(page, s) {
            self.index(page, old, false);
        }
        self.index(page, s, true);
    }

    fn slots(&mut self, t: &Locked, n: u32, gpu: bool, gate: &Gate) -> Result<usize, Refusal> {
        if n <= 15 {
            let found = (n as usize..=16)
                .filter_map(|run| self.runs[usize::from(gpu)][run].first().copied())
                .min();
            if let Some(page) = found {
                let mut s = self.small[&page];
                let slot = first_fit(s.used, n).expect("a page indexed by its longest free run has it");
                let at = self.address(page) + slot as usize * SLOT;
                if !recommit_given(at, n as usize * SLOT) {
                    add(REFUSED_ROOM, 1);
                    return Err(Refusal::Room);
                }
                s.used |= (((1u32 << n) - 1) as u16) << slot;
                self.set_small(page, s);
                return Ok(at);
            }
        }
        if t.used().saturating_add(PAGE as u64) > gate.ceiling {
            add(REFUSED_BUDGET, 1);
            return Err(Refusal::Budget);
        }
        if (gate.commit_refuses)(PAGE as u64) {
            add(REFUSED_BUDGET, 1);
            return Err(Refusal::Commit);
        }
        self.settle();
        let Some(page) = self.buddy.take(0) else {
            add(REFUSED_ROOM, 1);
            return Err(Refusal::Room);
        };
        if !self.commit(page, 1) {
            self.buddy.give(page, 0);
            add(REFUSED_ROOM, 1);
            return Err(Refusal::Room);
        }
        t.set_used(t.used() + PAGE as u64);
        self.counted += PAGE as u64;
        self.set_small(page, Small { gpu, used: ((1u32 << n) - 1) as u16 });
        add(SMALL_PAGES, 1);
        Ok(self.address(page))
    }

    fn unslot(&mut self, t: &Locked, address: usize, n: u32, what: &str) {
        let Some(page) = self.page_of(address) else {
            breach(format_args!("{what}: {address:#x} is outside the arena; nothing is given back"));
            return;
        };
        let slot = ((address - self.address(page)) / SLOT) as u32;
        if n == 0 || slot + n > 16 || address % SLOT != 0 {
            breach(format_args!(
                "{what}: {n} slots from {address:#x} do not lie in one small page; nothing is given back"
            ));
            return;
        }
        if !self.small.contains_key(&page) {
            match self.blocks.get(&page) {
                Some(b) if b.order == 0 => {
                    let gpu = b.kind == Kind::Gpu;
                    self.blocks.remove(&page);
                    self.set_small(page, Small { gpu, used: u16::MAX });
                    add(MADE_SMALL, 1);
                }
                _ => {
                    breach(format_args!(
                        "{what}: {n} slots from {address:#x}, a page that is no small page; nothing is given back"
                    ));
                    return;
                }
            }
        }
        let mut s = self.small[&page];
        let mask = (((1u32 << n) - 1) as u16) << slot;
        if s.used & mask != mask {
            breach(format_args!(
                "{what}: {n} slots from {address:#x}, of which some were not handed out (page {:#06x}); nothing is \
                 given back",
                s.used
            ));
            return;
        }
        s.used &= !mask;
        self.forget_kept(address, (n as usize) * SLOT);
        crate::memory::streamed::card_pieces::released(address, (n as usize) << 12);
        crate::raytracing::structures::released(address, (n as usize) << 12);
        if s.used != 0 {
            self.set_small(page, s);
            return;
        }
        self.index(page, self.small[&page], false);
        self.small.remove(&page);
        self.give(page, 0, 1);
        t.set_used(t.used().wrapping_sub(PAGE as u64));
        self.counted = self.counted.saturating_sub(PAGE as u64);
        add(SMALL_EMPTIED, 1);
        let at = self.address(page);
        crate::textures::events::unmapped(at, PAGE);
    }
}

unsafe fn chunk(map: *mut u8, i: usize) -> *mut u64 {
    unsafe { map.add(16 + 24 * i).cast::<u64>() }
}

/// # Safety
/// `map` is the title's resource map (`virtual_count` at +0,
/// `physical_count` at +1, the base at +8, the chunks from +16), alive and
/// the caller's for the call.
pub unsafe fn alloc_map(map: *mut u8) -> bool {
    if !backoff::on() {
        return unsafe { alloc_map_locked(map) };
    }
    let ask = backoff::ask(map as usize, unsafe { estimate(map) });
    let done = unsafe { alloc_map_locked(map) };
    ask.answered(done);
    done
}

unsafe fn alloc_map_locked(map: *mut u8) -> bool {
    let t = Locked::take();
    let lowered = admission::lowered();
    let admit = Admit {
        lowered,
        sized: if lowered.set != 0 { lowered.own } else { own_budgets(&t).0 },
        pressed: crate::memory::commit::margin::pressed(),
        any: crate::memory::commit::margin::small_reserve_any(),
        emergency: reserve_emergency,
        commit_refuses: crate::memory::commit::margin::arena_refuses,
    };
    unsafe { hand_out_map(&t, &STATE, &admit, map) }
}

unsafe fn estimate(map: *mut u8) -> u64 {
    let count = unsafe { usize::from(map.read()) + usize::from(map.add(1).read()) };
    let (mut slots, mut blocks) = (0u32, 0u64);
    for i in 0..count {
        let s = unsafe { chunk(map, i).add(2).read_unaligned() };
        if s.wrapping_add(4095) < 0x10000 {
            slots = slots.wrapping_add((s.wrapping_add(4095) & 0xF000) as u32);
        } else {
            blocks = blocks.wrapping_add(round64k(s));
        }
    }
    blocks.wrapping_add(u64::from(slots.wrapping_add(0xFFFF) & 0xFFFF_0000))
}

fn reserve_emergency() -> bool {
    let emergency = crate::memory::commit::margin::arena_emergency_for(admission::RESERVE);
    EMERGENCY_SEEN.store(emergency, Relaxed);
    emergency
}

static EMERGENCY_SEEN: AtomicBool = AtomicBool::new(false);

struct Admit {
    lowered: admission::Lowered,
    sized: u64,
    pressed: bool,
    any: bool,
    emergency: fn() -> bool,
    commit_refuses: fn(u64) -> bool,
}

struct Gate {
    ceiling: u64,
    commit_refuses: fn(u64) -> bool,
}

unsafe fn hand_out_map(
    t: &Locked,
    states: &Mutex<Option<State>>,
    admit: &Admit,
    map: *mut u8,
) -> bool {
    let (virtuals, physicals) = unsafe { (usize::from(map.read()), usize::from(map.add(1).read())) };
    let count = virtuals + physicals;
    let size = |i: usize| unsafe { chunk(map, i).add(2).read_unaligned() };
    let total = unsafe { estimate(map) };
    let (used, budget) = (t.used(), t.current_budget());
    let open = admit.any && total <= admission::SMALL_REQUEST && admit.sized > budget;
    let under = admission::Under {
        lowered: admit.lowered,
        sized: admit.sized,
        pressed: admit.pressed,
        emergency: open && (admit.emergency)(),
        any: admit.any,
    };
    let normal = admission::ceiling(total, budget, under);
    let gate = Gate {
        ceiling: t.pause_ceiling(normal, admit.sized, admit.emergency),
        commit_refuses: admit.commit_refuses,
    };
    let need = used.saturating_add(total);
    let refused = if need > gate.ceiling {
        Some(Refusal::Budget)
    } else if (gate.commit_refuses)(total) {
        Some(Refusal::Commit)
    } else {
        None
    };
    if let Some(why) = refused {
        t.starve();
        add(REFUSED_BUDGET, 1);
        admission::refused(why, total);
        return false;
    }
    let mut g = states.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = g.as_mut() else {
        breach(format_args!("a resource map's hand-out before the arena was opened; it is refused"));
        return false;
    };
    let mut done = 0;
    let mut failed = None;
    let mut blocks = 0u64;
    for i in 0..count {
        let s = size(i);
        let gpu = i >= virtuals;
        let at = if s < BIG {
            st.slots(t, slots_for(s), gpu, &gate)
        } else {
            let bytes = round64k(s);
            blocks = blocks.saturating_add(bytes);
            st.block(bytes, if gpu { Kind::Gpu } else { Kind::Cpu })
                .ok_or(Refusal::Room)
        };
        let at = match at {
            Ok(at) => at,
            Err(why) => {
                failed = Some(why);
                break;
            }
        };
        unsafe { chunk(map, i).add(1).write_unaligned(at as u64) };
        done += 1;
    }
    let projected = t.used().saturating_add(blocks).max(need);
    if failed.is_none() && gate.ceiling > normal && projected > gate.ceiling {
        failed = Some(Refusal::Budget);
    }
    if let Some(why) = failed {
        for i in (0..done).rev() {
            let s = size(i);
            let at = unsafe { chunk(map, i).add(1).read_unaligned() } as usize;
            if s < BIG {
                st.unslot(t, at, slots_for(s), "a refused map's hand-out back");
            } else {
                let kind = if i >= virtuals { Kind::Gpu } else { Kind::Cpu };
                let _ = st.unblock(at, round64k(s), kind, "a refused map's hand-out back");
            }
        }
        add(REFUSED_MAPS, 1);
        admission::refused(why, total);
        return false;
    }
    if gate.ceiling > normal && projected > normal {
        t.lend(projected, gate.ceiling);
    } else if need > budget {
        admission::served_by_reserve();
    }
    for i in 0..count {
        let s = size(i);
        let gpu = i >= virtuals;
        if s >= BIG {
            t.set_used(t.used().wrapping_add(round64k(s)));
            add(if gpu { BLOCKS_GPU } else { BLOCKS_CPU }, 1);
        } else {
            add(if gpu { SLOTS_GPU } else { SLOTS_CPU }, 1);
        }
    }
    t.peak();
    unsafe { map.add(8).cast::<u64>().write_unaligned(map.add(24).cast::<u64>().read_unaligned()) };
    true
}

fn slots_for(size: u64) -> u32 {
    (size.wrapping_add(4095) >> 12).clamp(1, 16) as u32
}

/// # Safety
/// As [`alloc_map`].
pub unsafe fn free_map(map: *mut u8) {
    unsafe { free_map_locked(map) };
    backoff::room_changed();
}

unsafe fn free_map_locked(map: *mut u8) {
    let t = Locked::take();
    let (mut virtuals, physicals, kept) =
        unsafe { (usize::from(map.read()), usize::from(map.add(1).read()), map.add(2).cast::<u16>().read_unaligned()) };
    let field = |i: usize, f: usize| unsafe { chunk(map, i).add(f).read_unaligned() };
    let mut g = state();
    let Some(st) = g.as_mut() else {
        breach(format_args!("a resource map's release before the arena was opened; nothing is given back"));
        return;
    };
    let first_physical = virtuals;
    if kept != 0 && virtuals != 0 {
        let i = virtuals - 1;
        let (at, size) = (field(i, 1) as usize, field(i, 2));
        trim(st, &t, at, size, kept);
        virtuals -= 1;
    } else if kept != 0 {
        breach(format_args!("a map with a page count and no virtual chunk; the count is not read"));
    }
    if kept != 0 && physicals != 0 {
        breach(format_args!(
            "a map with a page count and {physicals} physical chunks: the title's release walks its chunks from the \
             first to one before the last, as here"
        ));
    }
    for i in 0..virtuals + physicals {
        let (at, size) = (field(i, 1) as usize, field(i, 2));
        let gpu = i >= first_physical;
        if size < BIG {
            st.unslot(&t, at, slots_for(size), "a map's small chunk");
            add(if gpu { FREED_SLOTS_GPU } else { FREED_SLOTS_CPU }, 1);
            continue;
        }
        let bytes = round64k(size);
        if st.unblock(at, bytes, if gpu { Kind::Gpu } else { Kind::Cpu }, "a map's chunk").is_none() {
            continue;
        }
        t.set_used(t.used().wrapping_sub(bytes));
        add(if gpu { FREED_GPU } else { FREED_CPU }, 1);
        if gpu {
            crate::textures::events::unmapped(at, bytes as usize);
        }
    }
    t.current_budget();
}

fn trim(st: &mut State, t: &Locked, at: usize, size: u64, kept: u16) {
    add(TRIMS, 1);
    let keep = (u64::from(kept) << 12).wrapping_add(0xFFFF) & 0x1FFF_0000;
    let gone = (size.wrapping_add(4095) & !0xFFFF).wrapping_sub(keep);
    if size >= BIG {
        let Some(page) = st.page_of(at).filter(|&p| st.address(p) == at) else {
            breach(format_args!("a trim of {at:#x}+{size:#x}, which is no block; nothing is given back"));
            return;
        };
        let Some(b) = st.blocks.get(&page).copied() else {
            breach(format_args!("a trim of {at:#x}+{size:#x}, which is no block; nothing is given back"));
            return;
        };
        if b.order != 0 || gone != 0 {
            breach(format_args!(
                "a trim of {at:#x}+{size:#x} to {kept} slots, a block of {} pages: not a shape the title makes; the \
                 chunk is kept whole",
                1u32 << b.order
            ));
            return;
        }
        if kept & 0xF != 0 {
            st.unslot(t, at + (usize::from(kept) << 12), 16 - u32::from(kept & 0xF), "a trim");
        }
        return;
    }
    if gone != 0 {
        breach(format_args!(
            "a trim of the small chunk {at:#x}+{size:#x} to {kept} slots, which the title's release would mishandle; \
             its slots past those go back"
        ));
    }
    let n = slots_for(size);
    if u32::from(kept) < n {
        st.unslot(t, at + (usize::from(kept) << 12), n - u32::from(kept), "a trim of a small chunk");
    }
}

fn breach(what: std::fmt::Arguments) {
    const SAID: u64 = 64;
    let n = BREACHES.fetch_add(1, Relaxed);
    if n < SAID {
        tracing::error!("streamed memory: {what} (an invariant of the allocator broken; {} so far)", n + 1);
    } else if n == SAID {
        tracing::error!("streamed memory: further broken invariants are counted in the report only");
    }
}

const BLOCKS_CPU: usize = 0;
const BLOCKS_GPU: usize = 1;
const SLOTS_CPU: usize = 2;
const SLOTS_GPU: usize = 3;
const FREED_CPU: usize = 5;
const FREED_GPU: usize = 6;
const FREED_SLOTS_CPU: usize = 7;
const FREED_SLOTS_GPU: usize = 8;
const SMALL_PAGES: usize = 10;
const SMALL_EMPTIED: usize = 11;
const MADE_SMALL: usize = 12;
const TRIMS: usize = 13;
const REFUSED_BUDGET: usize = 14;
const REFUSED_MAPS: usize = 15;
const REFUSED_ROOM: usize = 16;
const RESTED: usize = 21;
const COMMITS: usize = 22;
const DECOMMITS: usize = 23;
const SYSTEM_NS: usize = 24;
const IN_FLIGHT_ASKS: usize = 25;
const IN_FLIGHT_NS: usize = 26;
const COUNTS: usize = 27;

static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static BREACHES: AtomicU64 = AtomicU64::new(0);
static COMMITTED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn committed() -> u64 {
    COMMITTED.load(Relaxed)
}

const SMALL: usize = 4 << 10;

static MARKS: OnceLock<Box<[AtomicU64]>> = OnceLock::new();

static GIVEN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
const NOW: usize = 0;
const EVER: usize = 1;
const AT_HAND_OUT: usize = 2;
const FAULTS: usize = 3;

pub(crate) fn given() -> [u64; 4] {
    std::array::from_fn(|i| GIVEN[i].load(Relaxed))
}

fn mark(at: usize) -> Option<(&'static AtomicU64, u64)> {
    let i = at.checked_sub(ARENA[0].load(Relaxed))? / SMALL;
    Some((MARKS.get()?.get(i / 64)?, 1 << (i % 64)))
}

fn given_cleared(at: usize, len: usize) -> u64 {
    if GIVEN[NOW].load(Relaxed) == 0 {
        return 0;
    }
    let mut bytes = 0;
    for page in (at..at + len).step_by(SMALL) {
        if let Some((word, bit)) = mark(page)
            && word.fetch_and(!bit, Relaxed) & bit != 0
        {
            bytes += SMALL as u64;
        }
    }
    bytes
}

fn recommit_given(at: usize, len: usize) -> bool {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_READWRITE, VirtualAlloc};
    if GIVEN[NOW].load(Relaxed) == 0 {
        return true;
    }
    for page in (at..at + len).step_by(SMALL) {
        let Some((word, bit)) = mark(page) else { continue };
        if word.load(Relaxed) & bit == 0 {
            continue;
        }
        let commit = || unsafe { VirtualAlloc(page as *const _, SMALL, MEM_COMMIT, PAGE_READWRITE) };
        let mut done = commit();
        if done.is_null() && crate::memory::commit::spent(&std::io::Error::last_os_error()) {
            crate::memory::commit::short(crate::memory::commit::Asker::Arena, SMALL as u64, crate::memory::commit::ARENA_WAIT);
            done = commit();
            crate::memory::commit::asked_again(crate::memory::commit::Asker::Arena, !done.is_null());
        }
        if done.is_null() {
            return false;
        }
        if word.fetch_and(!bit, Relaxed) & bit != 0 {
            GIVEN[NOW].fetch_sub(SMALL as u64, Relaxed);
            GIVEN[AT_HAND_OUT].fetch_add(SMALL as u64, Relaxed);
            COMMITTED.fetch_add(SMALL as u64, Relaxed);
        }
    }
    true
}

pub(crate) fn give_up(pages: &[(usize, usize)]) -> (u64, Vec<(usize, usize)>) {
    let g = state();
    if g.is_none() || MARKS.get().is_none() {
        return (0, pages.to_vec());
    }
    let done = decommit_marked(pages);
    drop(g);
    done
}

pub(crate) fn note_kept(pages: &[(usize, usize)]) {
    let mut g = state();
    let Some(st) = g.as_mut() else { return };
    for &(a, b) in pages {
        if a % SMALL == 0 && b % SMALL == 0 && b > a && in_arena(a, b - a) && st.live(a, b) {
            st.kept.insert(a, b);
        }
    }
}

pub(crate) fn give_up_kept() -> u64 {
    let mut g = state();
    let Some(st) = g.as_mut() else { return 0 };
    if st.kept.is_empty() || MARKS.get().is_none() {
        return 0;
    }
    let pages: Vec<(usize, usize)> = std::mem::take(&mut st.kept).into_iter().collect();
    let (done, _) = decommit_marked(&pages);
    drop(g);
    done
}

fn decommit_marked(pages: &[(usize, usize)]) -> (u64, Vec<(usize, usize)>) {
    decommit_where(pages, |_, _| true)
}

fn decommit_where(
    pages: &[(usize, usize)],
    eligible: impl Fn(usize, usize) -> bool,
) -> (u64, Vec<(usize, usize)>) {
    use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, VirtualFree};
    install_handler();
    crate::memory::commit::start();
    let (mut decommitted, mut refused) = (0u64, Vec::new());
    for &(a, b) in pages {
        if a % SMALL != 0 || b % SMALL != 0 || b <= a || !in_arena(a, b - a) || !eligible(a, b) {
            refused.push((a, b));
            continue;
        }
        if unsafe { VirtualFree(a as *mut _, b - a, MEM_DECOMMIT) } == 0 {
            refused.push((a, b));
            continue;
        }
        let mut newly = 0u64;
        for page in (a..b).step_by(SMALL) {
            if let Some((word, bit)) = mark(page)
                && word.fetch_or(bit, Relaxed) & bit == 0
            {
                newly += SMALL as u64;
            }
        }
        GIVEN[NOW].fetch_add(newly, Relaxed);
        GIVEN[EVER].fetch_add(newly, Relaxed);
        COMMITTED.fetch_sub(newly, Relaxed);
        decommitted += (b - a) as u64;
    }
    (decommitted, refused)
}

fn install_handler() {
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn given_page(info: *mut EXCEPTION_POINTERS) -> i32 {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_READWRITE, VirtualAlloc};
        let r = unsafe { &*(*info).ExceptionRecord };
        if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS || r.NumberParameters < 2 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let (what, at) = (r.ExceptionInformation[0], r.ExceptionInformation[1]);
        if what > 1 || !in_arena(at, 1) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let Some((word, bit)) = mark(at) else { return EXCEPTION_CONTINUE_SEARCH };
        if word.load(Relaxed) & bit == 0 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let page = at & !(SMALL - 1);
        for tries in 0..50 {
            if !unsafe { VirtualAlloc(page as *const _, SMALL, MEM_COMMIT, PAGE_READWRITE) }.is_null() {
                if word.fetch_and(!bit, Relaxed) & bit != 0 {
                    GIVEN[NOW].fetch_sub(SMALL as u64, Relaxed);
                    GIVEN[FAULTS].fetch_add(1, Relaxed);
                    COMMITTED.fetch_add(SMALL as u64, Relaxed);
                }
                return EXCEPTION_CONTINUE_EXECUTION;
            }
            if tries == 0 {
                crate::memory::commit::wake();
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        EXCEPTION_CONTINUE_SEARCH
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(given_page));
    });
}

fn add(i: usize, n: u64) {
    FRAME[i].fetch_add(n, Relaxed);
    match i {
        REFUSED_BUDGET => refusals::add(refusals::Cause::Budget, n),
        REFUSED_MAPS => refusals::add(refusals::Cause::MapUndone, n),
        REFUSED_ROOM => refusals::add(refusals::Cause::Room, n),
        _ => {}
    }
}

fn pool_now() -> refusals::Pool {
    let t = title();
    unsafe {
        refusals::Pool {
            used: (t.used as *const u64).read_volatile(),
            peak: (t.peak as *const u64).read_volatile(),
            budget: (t.budget as *const u64).read_volatile(),
        }
    }
}

pub(crate) fn budget_refusals() -> u64 {
    admission::counts().of(Refusal::Budget).iter().sum()
}

pub(crate) fn budget_refusals_with_waits() -> u64 {
    budget_refusals() + backoff::stood_for_since_start()
}

pub(crate) fn session_figures() -> Option<(u64, u64, u64)> {
    if ARENA[1].load(Relaxed) == 0 || TITLE.get().is_none() {
        return None;
    }
    let pool = pool_now();
    Some((refusals::totals().iter().sum(), pool.peak, pool.budget))
}

pub(crate) fn line(frames: f64) {
    if ARENA[1].load(Relaxed) == 0 {
        return;
    }
    refusals::line(pool_now());
    let c: [f64; COUNTS] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed) as f64 / frames);
    let (counted, resting) = state().as_ref().map_or((0, 0), |s| (s.counted, s.resting.len()));
    let t = title();
    let (used, budget) =
        unsafe { ((t.used as *const u64).read_volatile(), (t.budget as *const u64).read_volatile()) };
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    let (textures, texture_bytes, texture_pages) =
        crate::textures::events::placed_in(ARENA[0].load(Relaxed) as u64, ARENA[1].load(Relaxed) as u64);
    static SINCE_LINE: admission::Since = admission::Since::new();
    let by_size = SINCE_LINE.take();
    tracing::debug!(
        "streamed memory per frame (the layer's allocator): handed out {:.1} CPU blocks, {:.1} GPU blocks, {:.1} CPU \
         slot runs, {:.1} GPU slot runs ({:.1} new small pages); given back {:.1} CPU blocks, {:.1} GPU blocks, \
         {:.1} CPU slot runs, {:.1} GPU slot runs ({:.1} small pages emptied, {:.2} trims, {:.2} blocks made small \
         pages); refused {:.2} for the budget, {:.2} maps undone, {:.2} for room in the arena; blocks given back \
         under a read {:.2} (resting now {}); now in use {:.1} MB by its count, {:.1} MB by the title's \
         (g_mem_stream_pool_used, budget {:.1} MB), arena committed {:.1} MB ({:.1} commits and {:.1} decommits a \
         frame, {:.3} ms in them); {:.1} asks whether a storage read writes a block, {:.3} ms in them; \
         textures placed in it now {} of \
         {:.1} MB, {:.1} MB of that on pages that hold nothing else; loaded textures' pages given up to the system \
         since the start {:.1} MB; broken invariants since the start {}; since the last line, requests {}",
        c[BLOCKS_CPU],
        c[BLOCKS_GPU],
        c[SLOTS_CPU],
        c[SLOTS_GPU],
        c[SMALL_PAGES],
        c[FREED_CPU],
        c[FREED_GPU],
        c[FREED_SLOTS_CPU],
        c[FREED_SLOTS_GPU],
        c[SMALL_EMPTIED],
        c[TRIMS],
        c[MADE_SMALL],
        c[REFUSED_BUDGET],
        c[REFUSED_MAPS],
        c[REFUSED_ROOM],
        c[RESTED],
        resting,
        mb(counted),
        mb(used),
        mb(budget),
        mb(COMMITTED.load(Relaxed)),
        c[COMMITS],
        c[DECOMMITS],
        c[SYSTEM_NS] / 1e6,
        c[IN_FLIGHT_ASKS],
        c[IN_FLIGHT_NS] / 1e6,
        textures,
        mb(texture_bytes),
        mb(texture_pages),
        mb(crate::textures::mips::given_up_bytes()),
        BREACHES.load(Relaxed),
        by_size.said(),
    );
}

pub(crate) fn refusals_said() -> Option<String> {
    let t = TITLE.get()?;
    if ARENA[1].load(Relaxed) == 0 {
        return None;
    }
    let [used, budget] = [t.used, t.budget].map(|at| unsafe { (at as *const u64).read_volatile() });
    let lowered = admission::lowered();
    let sized = if lowered.set != 0 { lowered.own } else { OWN.get().map_or(0, |o| o.0) };
    let any = crate::memory::commit::margin::small_reserve_any();
    let under = admission::Under {
        lowered,
        sized,
        pressed: crate::memory::commit::margin::pressed(),
        emergency: EMERGENCY_SEEN.load(Relaxed),
        any,
    };
    let small = admission::ceiling(admission::SMALL_REQUEST, budget, under);
    Some(format!(
        "streamed memory since the start: requests {}; the title's use {} MB of its pool budget {} MB, \
         {} MB for requests of 256 KiB or less",
        admission::counts().said(),
        used >> 20,
        budget >> 20,
        small >> 20
    ))
}
