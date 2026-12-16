// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use kelvaroq_game::hooks::{GuestFunction, MapCursorStage};
use kelvaroq_loader::callhook::{self, Regs};

const SAME_SHAPE: f32 = 0.01;

pub(crate) fn stage_margin(size: [f32; 2]) -> [f32; 2] {
    let [width, height] = size;
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return [0.0, 0.0];
    }
    let stage = height * 16.0 / 9.0;
    if width <= stage * (1.0 + SAME_SHAPE) {
        return [0.0, 0.0];
    }
    [(width - stage) / 2.0, 0.0]
}

pub(crate) fn to_stage(px: [f32; 2], margin: [f32; 2]) -> [f32; 2] {
    [px[0] - margin[0], px[1] - margin[1]]
}

pub(crate) fn to_output(stage: [f32; 2], margin: [f32; 2]) -> [f32; 2] {
    [stage[0] + margin[0], stage[1] + margin[1]]
}

fn pack(v: [f32; 2]) -> u64 {
    u64::from(v[0].to_bits()) << 32 | u64::from(v[1].to_bits())
}

fn unpack(v: u64) -> [f32; 2] {
    [f32::from_bits((v >> 32) as u32), f32::from_bits(v as u32)]
}

static MARGIN: AtomicU64 = AtomicU64::new(0);
static SIZE: AtomicU64 = AtomicU64::new(0);

struct Placed {
    base: usize,
    sites: MapCursorStage,
    px_returned: usize,
    get_returned: usize,
    norm_returned: usize,
}

static PLACED: OnceLock<Placed> = OnceLock::new();

thread_local! {
    static PX_CALLS: RefCell<Vec<(u64, u64, [f32; 2], [f32; 2])>> = const { RefCell::new(Vec::new()) };
    static GET_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
    static NORM_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

unsafe fn give_back(at: u64, margin: [f32; 2]) {
    if margin == [0.0, 0.0] || at == 0 {
        return;
    }
    let at = at as *mut [f32; 2];
    unsafe { at.write_unaligned(to_output(at.read_unaligned(), margin)) };
}

unsafe fn screen_size(placed: &Placed, holder: u64) -> [f32; 2] {
    let mut size = [0.0f32; 2];
    unsafe {
        let source: unsafe extern "C" fn(u64) -> u64 =
            std::mem::transmute(placed.base + placed.sites.screen_source.rva);
        let read: unsafe extern "C" fn(u64, *mut [f32; 2]) =
            std::mem::transmute(placed.base + placed.sites.screen_size.rva);
        read(source(holder), &mut size);
    }
    size
}

unsafe extern "C" fn cursor_px_before(regs: *mut Regs) {
    let Some(placed) = PLACED.get() else { return };
    let regs = unsafe { &mut *regs };
    let size = unsafe { screen_size(placed, regs.rcx) };
    PX_CALLS.with(|c| {
        c.borrow_mut()
            .push((regs.ret, regs.rdx, size, stage_margin(size)))
    });
    regs.ret = placed.px_returned as u64;
}

unsafe extern "C" fn cursor_px_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, out, size, margin)) = PX_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    unsafe { *slot = ret };
    if margin != [0.0, 0.0] {
        let out = out as *mut [f32; 2];
        let px = unsafe { out.read_unaligned() };
        unsafe { out.write_unaligned(to_stage(px, margin)) };
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::info!(
                "hook: the map cursor moved onto the stage: {px:?} on a {}x{} output, {} px to the left",
                size[0],
                size[1],
                margin[0]
            );
        }
    }
    SIZE.store(pack(size), Ordering::Relaxed);
    MARGIN.store(pack(margin), Ordering::Relaxed);
}

unsafe extern "C" fn rdx_copy_before(regs: *mut Regs) {
    if trace::wanted() {
        trace::VIEW.store(unsafe { (*regs).rcx }, Ordering::Relaxed);
    }
    unsafe { give_back((*regs).rdx, unpack(MARGIN.load(Ordering::Relaxed))) };
}

unsafe extern "C" fn r8_copy_before(regs: *mut Regs) {
    if trace::wanted()
        && let Some(placed) = PLACED.get()
    {
        unsafe { trace::step(placed.base, (*regs).rcx) };
    }
    unsafe { give_back((*regs).r8, unpack(MARGIN.load(Ordering::Relaxed))) };
}

mod trace {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
    use std::time::Instant;

    use super::{MARGIN, SIZE, unpack};

    pub(super) const CURSOR_AT: u64 = 0x140;
    pub(super) const NORM_AT: u64 = super::MapCursorStage::NORM_AT;
    pub(super) const VIEW_CURSOR_AT: u64 = 0x1_9A58;
    pub(super) const NAMES: [&str; 3] = ["cursor +0x140", "norm +0xA8", "view cursor +0x19A58"];
    pub(super) const ARM_AFTER_MS: u64 = 1_000;
    pub(super) const WATCH_MS: u64 = 2_000;
    const LINES: u32 = 20;

    pub(super) static VIEW: AtomicU64 = AtomicU64::new(0);
    static FIRST_MS: AtomicU64 = AtomicU64::new(0);
    static ARMED_MS: AtomicU64 = AtomicU64::new(0);
    static LINE_MS: AtomicU64 = AtomicU64::new(0);
    static LINES_SAID: AtomicU32 = AtomicU32::new(0);
    static PHASE: AtomicU8 = AtomicU8::new(0);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum Phase {
        Waiting = 0,
        Armed = 1,
        Done = 2,
    }

    pub(super) fn next(phase: Phase, since: u64, armed: u64) -> Option<Phase> {
        match phase {
            Phase::Waiting if since >= ARM_AFTER_MS => Some(Phase::Armed),
            Phase::Armed if armed >= WATCH_MS => Some(Phase::Done),
            _ => None,
        }
    }

    pub(super) fn targets(handler: u64, view: u64) -> [u64; 3] {
        [handler + CURSOR_AT, handler + NORM_AT, if view == 0 { 0 } else { view + VIEW_CURSOR_AT }]
    }

    pub(super) fn place(after: usize, base: usize) -> String {
        match after.checked_sub(base) {
            Some(rva) if rva < 0x2000_0000 => format!("title+{rva:#x}"),
            _ => format!("{after:#x}"),
        }
    }

    pub(super) fn wanted() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| std::env::var("KELVAROQ_MAP_STAGE_TRACE").is_ok_and(|v| v.trim() == "1"))
    }

    fn now_ms() -> u64 {
        static EPOCH: OnceLock<Instant> = OnceLock::new();
        EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
    }

    unsafe fn pair(at: u64) -> [f32; 2] {
        unsafe { (at as *const [f32; 2]).read_unaligned() }
    }

    /// # Safety
    /// `handler` is the live input handler, the image at `base`, the view [`VIEW`] live or 0.
    pub(super) unsafe fn step(base: usize, handler: u64) {
        let now = now_ms();
        let first = match FIRST_MS.compare_exchange(0, now, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => now,
            Err(first) => first,
        };
        let phase = match PHASE.load(Ordering::Acquire) {
            0 => Phase::Waiting,
            1 => Phase::Armed,
            _ => Phase::Done,
        };
        let armed_at = ARMED_MS.load(Ordering::Acquire);
        match next(phase, now - first, now.saturating_sub(armed_at)) {
            Some(Phase::Armed) => {
                let view = VIEW.load(Ordering::Relaxed);
                ARMED_MS.store(now, Ordering::Release);
                PHASE.store(Phase::Armed as u8, Ordering::Release);
                let threads = kelvaroq_loader::data_watch::arm(targets(handler, view));
                tracing::info!(
                    "hook: map trace: watch of the cursor, the norm and the view's cursor (handler {handler:#x}, view \
                     {view:#x}) on {threads} threads for {WATCH_MS} ms"
                );
                return;
            }
            Some(Phase::Done) => {
                PHASE.store(Phase::Done as u8, Ordering::Release);
                let seen = kelvaroq_loader::data_watch::disarm();
                tracing::info!(
                    "hook: map trace: watch closed on {} threads: {} accesses, {} past the table",
                    seen.threads,
                    seen.hits.len(),
                    seen.lost
                );
                for hit in seen.hits {
                    tracing::info!(
                        "hook: map trace: {} x{} after {} (thread {})",
                        NAMES[hit.word.min(2)],
                        hit.count,
                        place(hit.after, base),
                        hit.thread
                    );
                }
            }
            _ if phase == Phase::Armed => return,
            _ => {}
        }
        if now - LINE_MS.load(Ordering::Relaxed) < 1_000 || LINES_SAID.fetch_add(1, Ordering::Relaxed) >= LINES {
            return;
        }
        LINE_MS.store(now, Ordering::Relaxed);
        let view = VIEW.load(Ordering::Relaxed);
        let (cursor, norm, view_cursor) = unsafe {
            (pair(handler + CURSOR_AT), pair(handler + NORM_AT), (view != 0).then(|| pair(view + VIEW_CURSOR_AT)))
        };
        let [mx, _] = unpack(MARGIN.load(Ordering::Relaxed));
        let [w, h] = unpack(SIZE.load(Ordering::Relaxed));
        tracing::info!(
            "hook: map trace: margin {mx} of {w}x{h}, cursor {cursor:?} (+0x140), norm {norm:?} (+0xA8), view cursor \
             {view_cursor:?}"
        );
    }
}

unsafe extern "C" fn cursor_get_entered(regs: *mut Regs) {
    let Some(placed) = PLACED.get() else { return };
    let regs = unsafe { &mut *regs };
    GET_CALLS.with(|c| c.borrow_mut().push((regs.ret, regs.rdx)));
    regs.ret = placed.get_returned as u64;
}

unsafe extern "C" fn cursor_get_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, out)) = GET_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    unsafe {
        *slot = ret;
        give_back(out, unpack(MARGIN.load(Ordering::Relaxed)));
    }
}

unsafe extern "C" fn cursor_norm_entered(regs: *mut Regs) {
    let Some(placed) = PLACED.get() else { return };
    let regs = unsafe { &mut *regs };
    NORM_CALLS.with(|c| c.borrow_mut().push((regs.ret, regs.rdx)));
    regs.ret = placed.norm_returned as u64;
}

unsafe extern "C" fn cursor_norm_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, out)) = NORM_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    let [mx, my] = unpack(MARGIN.load(Ordering::Relaxed));
    let [w, h] = unpack(SIZE.load(Ordering::Relaxed));
    let share = |m: f32, of: f32| if of > 0.0 { m / of } else { 0.0 };
    unsafe {
        *slot = ret;
        give_back(out, [share(mx, w), share(my, h)]);
    }
}

fn wanted(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

fn same(base: usize, f: &GuestFunction) -> bool {
    unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) == f.entry }
}

fn calls(base: usize, site: usize, target: usize) -> bool {
    let code = unsafe { std::slice::from_raw_parts((base + site) as *const u8, 5) };
    callhook::is_call_to(code, base + site, base + target)
}

pub fn install(blake3_hex: &str, base: usize) {
    let stage = wanted(std::env::var_os("KELVAROQ_MAP_STAGE").as_deref());
    tracing::info!(
        stage,
        trace_requested = trace::wanted(),
        "hook: KELVAROQ_MAP_STAGE and KELVAROQ_MAP_STAGE_TRACE"
    );
    if !stage {
        tracing::info!("hook: the map cursor keeps the title's values (KELVAROQ_MAP_STAGE=0)");
        return;
    }
    let Some(sites) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.map_stage)
    else {
        tracing::info!(
            "hook: none for this build (map cursor): its reticle may sit off the point aimed at on a wide output"
        );
        return;
    };
    let s = &sites;
    let call_sites = [
        (s.viewport_cursor_site, s.viewport_cursor),
        (s.hover_site, s.hover),
        (s.pick_site, s.pick),
        (s.world_site, s.world),
        (s.cursor_px_site, s.cursor_px),
    ];
    let entries = [
        s.cursor_get,
        s.cursor_norm_get,
        s.screen_source,
        s.screen_size,
    ];
    if !call_sites
        .iter()
        .all(|&(site, target)| calls(base, site, target))
        || !entries.iter().all(|f| same(base, f))
    {
        tracing::warn!(
            "hook: the map cursor's code is not as expected: its reticle may sit off the point aimed at on a wide output"
        );
        return;
    }
    let stubs = callhook::after_stub(cursor_px_returned).and_then(|px| {
        Ok((
            px,
            callhook::after_stub(cursor_get_returned)?,
            callhook::after_stub(cursor_norm_returned)?,
        ))
    });
    let (px_returned, get_returned, norm_returned) = match stubs {
        Ok(stubs) => stubs,
        Err(e) => {
            tracing::warn!("hook: no map cursor hooks (no return stub: {e})");
            return;
        }
    };
    if PLACED
        .set(Placed {
            base,
            sites,
            px_returned,
            get_returned,
            norm_returned,
        })
        .is_err()
    {
        return;
    }
    let readers = unsafe {
        callhook::redirect_call(
            base + s.viewport_cursor_site,
            base + s.viewport_cursor,
            rdx_copy_before,
        )
        .and_then(|()| callhook::redirect_call(base + s.hover_site, base + s.hover, r8_copy_before))
        .and_then(|()| callhook::redirect_call(base + s.pick_site, base + s.pick, rdx_copy_before))
        .and_then(|()| {
            callhook::redirect_call(base + s.world_site, base + s.world, rdx_copy_before)
        })
        .and_then(|()| {
            callhook::hook_entry(
                base + s.cursor_get.rva,
                s.cursor_get.entry,
                cursor_get_entered,
            )
        })
        .and_then(|()| {
            callhook::hook_entry(
                base + s.cursor_norm_get.rva,
                s.cursor_norm_get.entry,
                cursor_norm_entered,
            )
        })
    };
    let placed = readers.and_then(|()| unsafe {
        callhook::redirect_call(
            base + s.cursor_px_site,
            base + s.cursor_px,
            cursor_px_before,
        )
    });
    match placed {
        Ok(()) => tracing::info!(
            "hook: the map cursor is kept on the interface's stage (its reticle on the point aimed at, any output shape)"
        ),
        Err(e) => tracing::warn!("hook: the map cursor keeps the title's values ({e})"),
    }
}
