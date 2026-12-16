// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::Mutex;

use kelvaroq_tracy::Tally;

use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, RtlCaptureStackBackTrace, RtlLookupFunctionEntry, RtlVirtualUnwind, UNW_FLAG_NHANDLER,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW,
    GetModuleHandleW,
};

pub(crate) const DEPTH: usize = 6;

#[derive(Default, Clone, Copy)]
struct HitSpan {
    count: u64,
    lowest: u64,
    highest: u64,
}

impl HitSpan {
    fn add_hit(&mut self, address: u64) {
        if self.count == 0 {
            (self.lowest, self.highest) = (address, address);
        }
        self.count += 1;
        self.lowest = self.lowest.min(address);
        self.highest = self.highest.max(address);
    }
}

const LOCK_STATE_COUNT: usize = 5;
const LOCK_OPEN: usize = 0;
const LOCK_SEALED: usize = 1;
const LOCK_ENGINE_ENDED: usize = 2;
const LOCK_OUTSIDE: usize = 3;
const LOCK_UNTRACKED: usize = 4;
const LOCK_STATE_WORDS: [&str; LOCK_STATE_COUNT] = [
    "inside an open write lock",
    "in a final range",
    "in bytes a write of ours ended",
    "outside any open lock",
    "where locks are not followed",
];

const OBSERVED_BLOCK_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy)]
struct Hit {
    count: u64,
    lowest: u64,
    highest: u64,
    at: [u64; LOCK_STATE_COUNT],
    shared: u64,
    object: Option<Option<&'static str>>,
}

#[derive(Default)]
struct WriterTally {
    seen: HitSpan,
    at: [u64; LOCK_STATE_COUNT],
    shared: u64,
    hits: HashMap<Option<crate::memory::buffer_objects::seen::Desc>, Hit>,
}

static FAULTS_BY_CHAIN: Tally<([u64; DEPTH], usize), WriterTally> = Tally::new();
static CHAINS_LOGGED: Mutex<Option<std::collections::HashSet<([u64; DEPTH], usize)>>> = Mutex::new(None);

pub(crate) fn observing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_WRITERS").is_some_and(|v| v == "1"))
}
static ROOT_VIEW_BINDERS: Tally<([u64; DEPTH], u8), HitSpan> = Tally::new();
static SIZELESS_ROOT_VIEW_BINDERS: Tally<([u64; DEPTH], u8), HitSpan> = Tally::new();

pub(crate) fn fault(context: *const CONTEXT, at: usize) {
    let mut chain = [0u64; DEPTH];
    let mut ctx = unsafe { *context };
    for slot in chain.iter_mut() {
        let pc = ctx.Rip;
        if pc == 0 {
            break;
        }
        *slot = pc;
        let mut base = 0u64;
        unsafe {
            let entry = RtlLookupFunctionEntry(pc, &mut base, std::ptr::null_mut());
            if entry.is_null() {
                ctx.Rip = *(ctx.Rsp as *const u64);
                ctx.Rsp += 8;
            } else {
                let mut data = std::ptr::null_mut();
                let mut frame = 0u64;
                RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, pc, entry, &mut ctx, &mut data, &mut frame, std::ptr::null_mut());
            }
        }
    }
    let desc = crate::memory::buffer_objects::seen::holding(at);
    let object = crate::memory::buffer_objects::holding(at);
    let class = match &object {
        Some(o) if o.in_class() && o.lock_open() => LOCK_OPEN,
        Some(o) if o.in_class() => LOCK_OUTSIDE,
        _ if crate::memory::regions::in_wc_heap(at, 1) => match crate::memory::wc_heap::final_ranges::states(&[(at, at + 1)]).first() {
            Some([_, open, _]) if *open > 0 => LOCK_OPEN,
            Some([fin, _, _]) if *fin > 0 => LOCK_SEALED,
            Some([_, _, ours]) if *ours > 0 => LOCK_ENGINE_ENDED,
            _ => LOCK_OUTSIDE,
        },
        _ => LOCK_UNTRACKED,
    };
    let block = at & !(OBSERVED_BLOCK_BYTES - 1);
    let shared = crate::memory::buffer_objects::seen::meeting(block, block + OBSERVED_BLOCK_BYTES, 0).1 > 1;
    let state = object.as_ref().map(|o| o.left_words());
    let key = (chain, crate::memory::regions::base_of(at));
    FAULTS_BY_CHAIN.update(key, |w| {
        w.seen.add_hit(at as u64);
        w.at[class] += 1;
        w.shared += u64::from(shared);
        let hit = w
            .hits
            .entry(desc)
            .or_insert(Hit { count: 0, lowest: at as u64, highest: at as u64, at: [0; LOCK_STATE_COUNT], shared: 0, object: None });
        hit.count += 1;
        hit.lowest = hit.lowest.min(at as u64);
        hit.highest = hit.highest.max(at as u64);
        hit.at[class] += 1;
        hit.shared += u64::from(shared);
        hit.object = state;
    });
}

fn engine_write_offset(chain: &[u64; DEPTH]) -> Option<u64> {
    let ours = ours() as u64;
    for &f in chain.iter().take_while(|&&f| f != 0) {
        if module_of(f as usize) as u64 == ours {
            return Some(f - ours);
        }
        if crate::memory::buffer_objects::rings::in_title(f) != Some(false) {
            return None;
        }
    }
    None
}

fn format_lock_states(at: &[u64; LOCK_STATE_COUNT]) -> String {
    let parts: Vec<String> =
        LOCK_STATE_WORDS.iter().zip(at).filter(|(_, n)| **n > 0).map(|(w, n)| format!("{w} {n}")).collect();
    if parts.is_empty() { "none".to_owned() } else { parts.join(", ") }
}

fn format_object_state(object: Option<Option<&'static str>>) -> String {
    match object {
        None => String::new(),
        Some(None) => " (a buffer object in the class)".to_owned(),
        Some(Some(why)) => format!(" (a buffer object that left the class: {why})"),
    }
}

pub(crate) fn record_root_view_bind(compute: bool, slot: u32, address: u64, sizeless: bool) {
    if !observing() {
        return;
    }
    let chain = title_chain();
    let key = (chain, (slot as u8) | if compute { 0x80 } else { 0 });
    ROOT_VIEW_BINDERS.update(key, |span| {
        span.add_hit(address);
    });
    if sizeless {
        SIZELESS_ROOT_VIEW_BINDERS.update(key, |span| {
            span.add_hit(address);
        });
    }
}

pub(crate) fn title_chain() -> [u64; DEPTH] {
    title_chain_within::<16>()
}

pub(crate) fn title_chain_within<const STACK_FRAMES: usize>() -> [u64; DEPTH] {
    let mut frames = [std::ptr::null_mut(); STACK_FRAMES];
    let n = unsafe { RtlCaptureStackBackTrace(1, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut()) };
    let ours = ours();
    let mut chain = [0u64; DEPTH];
    for (slot, &f) in chain.iter_mut().zip(frames[..n as usize].iter().filter(|&&f| module_of(f as usize) != ours)) {
        *slot = f as u64;
    }
    chain
}

pub(crate) fn chain_text(chain: &[u64; DEPTH]) -> String {
    chain.iter().take_while(|&&f| f != 0).map(|f| format!("{f:#x}")).collect::<Vec<_>>().join(" < ")
}

pub(crate) fn module_of(address: usize) -> usize {
    let mut module = std::ptr::null_mut();
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address as *const u16,
            &mut module,
        )
    };
    module as usize
}

fn ours() -> usize {
    static ENGINE_BASE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *ENGINE_BASE.get_or_init(|| unsafe { GetModuleHandleW(std::ptr::null()) } as usize)
}

pub(crate) fn log_writer_chains() {
    use crate::memory::buffer_objects::seen::{Desc, Kind};
    let chain = chain_text;
    let faults = FAULTS_BY_CHAIN.take();
    let total: u64 = faults.values().map(|w| w.seen.count).sum();
    let mut faults: Vec<_> = faults.into_iter().collect();
    faults.sort_by_key(|(_, w)| std::cmp::Reverse(w.seen.count));
    let layers: u64 = faults.iter().filter(|(k, _)| engine_write_offset(&k.0).is_some()).map(|(_, w)| w.seen.count).sum();
    tracing::debug!(
        "  writers: {total} guard faults in {} chains ({layers} of them by chains whose writing frame is the layer's); \
         the most frequent follow, each with what the written bytes were in at the fault and the creations they lie in \
         (each fault's own address; only the first write to a 64 KiB block after a refresh marked it faults)",
        faults.len()
    );
    let mut shown = CHAINS_LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    let shown = shown.get_or_insert_with(Default::default);
    for (i, (key, w)) in faults.iter().enumerate() {
        let new = shown.insert(*key);
        if i < 25 || new {
            let s = &w.seen;
            let mut hits: Vec<(&Option<Desc>, &Hit)> = w.hits.iter().collect();
            hits.sort_by_key(|h| std::cmp::Reverse(h.1.count));
            let named: Vec<String> = hits
                .iter()
                .take(3)
                .map(|(d, h)| match d {
                    Some(d) => format!("{}x {}{}", h.count, d.words(), format_object_state(h.object)),
                    None => format!("{}x in no creation seen, at {:#x}..={:#x}", h.count, h.lowest, h.highest),
                })
                .collect();
            tracing::debug!(
                "  writer {}x in {:#x} at {:#x}..={:#x}: {}{}; at the fault: {}; {} in 64 KiB blocks other creations \
                 meet too; written in {} creations{}: {}{}",
                s.count,
                key.1,
                s.lowest,
                s.highest,
                chain(&key.0),
                match engine_write_offset(&key.0) {
                    Some(off) => format!(" (the layer's write, at kelvaroq-engine.exe+{off:#x})"),
                    None => String::new(),
                },
                format_lock_states(&w.at),
                w.shared,
                w.hits.keys().filter(|d| d.is_some()).count(),
                if w.hits.contains_key(&None) { " and in none" } else { "" },
                named.join("; "),
                if hits.len() > 3 { format!("; and {} more", hits.len() - 3) } else { String::new() },
            );
        }
    }
    #[derive(Default)]
    struct WriteGroup {
        faults: u64,
        creations: std::collections::HashSet<usize>,
        chains: std::collections::HashSet<[u64; DEPTH]>,
        layers: u64,
        at: [u64; LOCK_STATE_COUNT],
        shared: u64,
        len: (usize, usize),
        span: (u64, u64),
        left: std::collections::BTreeMap<&'static str, u64>,
        in_class: u64,
    }
    let mut groups: HashMap<(usize, Option<Kind>), WriteGroup> = HashMap::new();
    for ((c, base), w) in &faults {
        let layer = engine_write_offset(c).is_some();
        for (d, h) in &w.hits {
            let g = groups.entry((*base, d.map(|d| d.kind()))).or_default();
            if g.faults == 0 {
                g.len = (usize::MAX, 0);
                g.span = (u64::MAX, 0);
            }
            g.faults += h.count;
            g.chains.insert(*c);
            g.layers += if layer { h.count } else { 0 };
            for (a, n) in g.at.iter_mut().zip(h.at) {
                *a += n;
            }
            if let Some(d) = d {
                g.creations.insert(d.start);
                g.len = (g.len.0.min(d.len), g.len.1.max(d.len));
            }
            g.span = (g.span.0.min(h.lowest), g.span.1.max(h.highest));
            g.shared += h.shared;
            match h.object {
                Some(Some(why)) => *g.left.entry(why).or_default() += h.count,
                Some(None) => g.in_class += h.count,
                None => {}
            }
        }
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(_, g)| std::cmp::Reverse(g.faults));
    tracing::debug!(
        "  writers by what they wrote: {} kinds of creation (alike but for start and size) and memory in none, by \
         reservation; each with its faults, creations, writer chains, what the bytes were in at the fault",
        groups.len()
    );
    for ((base, kind), g) in &groups {
        let objects = if g.in_class + g.left.values().sum::<u64>() == 0 {
            String::new()
        } else {
            let left: Vec<String> = g.left.iter().map(|(w, n)| format!("{n} in one that left it by {w}")).collect();
            format!(
                "; buffer objects: {} faults in one in the class{}{}",
                g.in_class,
                if left.is_empty() { "" } else { ", " },
                left.join(", ")
            )
        };
        let what = match kind {
            Some(kind) => format!(
                "{} creations of {}, {}",
                g.creations.len(),
                if g.len.0 == g.len.1 { format!("{} B", g.len.0) } else { format!("{} to {} B", g.len.0, g.len.1) },
                Desc::kind_words(kind)
            ),
            None => "in no creation seen".to_owned(),
        };
        tracing::debug!(
            "  written in {base:#x}: {}x at {:#x}..={:#x}, by {} chains ({} faults by the layer's writes); at the fault: \
             {}; {} in 64 KiB blocks other creations meet too{objects}; {what}",
            g.faults,
            g.span.0,
            g.span.1,
            g.chains.len(),
            g.layers,
            format_lock_states(&g.at),
            g.shared,
        );
    }
    if !observing() {
        return;
    }
    let views = ROOT_VIEW_BINDERS.take();
    let total: u64 = views.values().map(|s| s.count).sum();
    let mut views: Vec<_> = views.into_iter().collect();
    views.sort_by_key(|(_, s)| std::cmp::Reverse(s.count));
    tracing::debug!("  root view binders: {total} binds in {} chains; the most frequent follow", views.len());
    for ((c, slot), s) in views.iter().take(25) {
        let kind = if slot & 0x80 != 0 { "compute" } else { "graphics" };
        tracing::debug!(
            "  binder {}x {kind} slot {} at {:#x}..={:#x}: {}",
            s.count,
            slot & 0x7f,
            s.lowest,
            s.highest,
            chain(c)
        );
    }
    let sizeless = SIZELESS_ROOT_VIEW_BINDERS.take();
    if sizeless.is_empty() {
        return;
    }
    let total: u64 = sizeless.values().map(|s| s.count).sum();
    let mut sizeless: Vec<_> = sizeless.into_iter().collect();
    sizeless.sort_by_key(|(_, s)| std::cmp::Reverse(s.count));
    tracing::debug!(
        "  root view binders without an engine size: {total} binds in {} chains; the most frequent follow",
        sizeless.len()
    );
    for ((c, slot), s) in sizeless.iter().take(25) {
        let kind = if slot & 0x80 != 0 { "compute" } else { "graphics" };
        tracing::debug!(
            "  sizeless binder {}x {kind} slot {} at {:#x}..={:#x}: {}",
            s.count,
            slot & 0x7f,
            s.lowest,
            s.highest,
            chain(c)
        );
    }
}
