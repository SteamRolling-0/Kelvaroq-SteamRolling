pub(crate) mod file;

use std::sync::OnceLock;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, fence};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_WRITEBUFFERIMMEDIATE_MODE, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT,
    D3D12_WRITEBUFFERIMMEDIATE_PARAMETER, ID3D12GraphicsCommandList2, ID3D12Resource,
};

use crate::host::HostList;

pub(crate) const DEFAULT_ON: bool = false;

pub(crate) const SLOTS: u32 = 8192;

const KEPT: usize = SLOTS as usize;

fn wanted(asked: Option<&str>, detailed: Option<&str>, trouble_before: bool) -> bool {
    match asked.map(str::trim) {
        Some("0") => false,
        Some(_) => true,
        None => DEFAULT_ON || trouble_before || detailed_asked(detailed),
    }
}

fn detailed_asked(detailed: Option<&str>) -> bool {
    detailed.is_some_and(|v| v.trim() != "0")
}

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var("KELVAROQ_GPU_MARKERS").ok();
        let after_loss = crate::host::diagnostics_after_trouble();
        let set = std::env::var("KELVAROQ_D3D12_DRED").ok();
        let vendor = crate::host::vendor_profile::vendor();
        let by_card = set.is_none() && crate::host::dred_by_card(vendor);
        let detailed = set.or_else(|| by_card.then(|| "1".to_owned()));
        let on = wanted(asked.as_deref(), detailed.as_deref(), after_loss);
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "GPU markers: {}{}; a lost card's report names the pass that entered and did not leave, and its frame \
             (KELVAROQ_GPU_MARKERS=0 off, =1 on)",
            if on { "on" } else { "off" },
            match (asked.is_some(), after_loss, detailed_asked(detailed.as_deref())) {
                (true, ..) => " by KELVAROQ_GPU_MARKERS",
                (false, true, _) => " (the session before lost the card)",
                (false, false, true) if by_card => " (the vendor profile records DRED)",
                (false, false, true) => " (the detailed card diagnostics, KELVAROQ_D3D12_DRED)",
                (false, false, false) => "",
            }
        );
        on
    })
}

struct Buffer {
    _buffer: ID3D12Resource,
    va: u64,
    mapped: usize,
}

static BUFFER: OnceLock<Option<Buffer>> = OnceLock::new();

fn buffer() -> Option<&'static Buffer> {
    if let Some(made) = BUFFER.get() {
        return made.as_ref();
    }
    let host = crate::host::host()?;
    BUFFER
        .get_or_init(|| {
            let bytes = u64::from(SLOTS) * 8;
            let Some((buffer, mapped)) = host.shared_buffer(crate::memory::host_pools::Pool::Diagnostics, bytes) else {
                tracing::warn!(target: "kelvaroq_gpu::host", "GPU markers: no buffer of the PC's memory for them: off");
                return None;
            };
            unsafe { std::ptr::write_bytes(mapped, 0, bytes as usize) };
            let va = unsafe { buffer.GetGPUVirtualAddress() };
            file::start(mapped as usize);
            Some(Buffer { _buffer: buffer, va, mapped: mapped as usize })
        })
        .as_ref()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) seq: u32,
    pub(crate) frame: u64,
    pub(crate) what: &'static str,
    pub(crate) at_us: u64,
    pub(crate) within: u32,
    pub(crate) submission: u64,
    pub(crate) queue: Option<u8>,
}

impl Entry {
    const EMPTY: Entry = Entry {
        seq: 0,
        frame: 0,
        what: "",
        at_us: 0,
        within: 0,
        submission: 0,
        queue: None,
    };
}

struct Slot {
    version: AtomicU32,
    seq: AtomicU32,
    within: AtomicU32,
    queue: AtomicU32,
    frame: AtomicU64,
    at_us: AtomicU64,
    submission: AtomicU64,
    what: AtomicPtr<u8>,
    what_len: AtomicUsize,
}

const READS: usize = 4;

impl Slot {
    const fn new() -> Slot {
        Slot {
            version: AtomicU32::new(0),
            seq: AtomicU32::new(0),
            within: AtomicU32::new(0),
            queue: AtomicU32::new(0),
            frame: AtomicU64::new(0),
            at_us: AtomicU64::new(0),
            submission: AtomicU64::new(0),
            what: AtomicPtr::new(std::ptr::null_mut()),
            what_len: AtomicUsize::new(0),
        }
    }

    fn change(&self, edit: impl FnOnce(&Slot)) {
        let mut was = self.version.load(Relaxed);
        loop {
            if was & 1 == 0 {
                match self.version.compare_exchange_weak(was, was.wrapping_add(1), Acquire, Relaxed) {
                    Ok(_) => break,
                    Err(now) => was = now,
                }
            } else {
                std::hint::spin_loop();
                was = self.version.load(Relaxed);
            }
        }
        fence(Release);
        edit(self);
        self.version.store(was.wrapping_add(2), Release);
    }

    fn set_what(&self, what: &'static str) {
        self.what.store(what.as_ptr().cast_mut(), Relaxed);
        self.what_len.store(what.len(), Relaxed);
    }

    fn put(&self, e: &Entry) {
        self.change(|s| {
            s.seq.store(e.seq, Relaxed);
            s.within.store(e.within, Relaxed);
            s.queue.store(e.queue.map_or(0, |q| u32::from(q) + 1), Relaxed);
            s.frame.store(e.frame, Relaxed);
            s.at_us.store(e.at_us, Relaxed);
            s.submission.store(e.submission, Relaxed);
            s.set_what(e.what);
        });
    }

    fn get(&self) -> Option<Entry> {
        for _ in 0..READS {
            let before = self.version.load(Acquire);
            if before & 1 == 0 {
                let seq = self.seq.load(Relaxed);
                let within = self.within.load(Relaxed);
                let queue = self.queue.load(Relaxed);
                let frame = self.frame.load(Relaxed);
                let at_us = self.at_us.load(Relaxed);
                let submission = self.submission.load(Relaxed);
                let what = self.what.load(Relaxed);
                let what_len = self.what_len.load(Relaxed);
                fence(Acquire);
                if self.version.load(Relaxed) == before {
                    if seq == 0 {
                        return Some(Entry::EMPTY);
                    }
                    let what = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(what, what_len)) };
                    let queue = queue.checked_sub(1).map(|q| q as u8);
                    return Some(Entry {
                        seq,
                        frame,
                        what,
                        at_us,
                        within,
                        submission,
                        queue,
                    });
                }
            }
            std::hint::spin_loop();
        }
        None
    }
}

static RECORD: [Slot; KEPT] = [const { Slot::new() }; KEPT];

static NEXT: AtomicU32 = AtomicU32::new(1);

fn slot(seq: u32) -> &'static Slot {
    &RECORD[seq as usize % KEPT]
}

fn recorded(what: &'static str, within: u32) -> u32 {
    let mut seq = NEXT.fetch_add(1, Relaxed);
    if seq == 0 {
        seq = NEXT.fetch_add(1, Relaxed);
    }
    let frame = crate::submission::queue::presented() + 1;
    let at_us = crate::host::now_us();
    slot(seq).put(&Entry {
        seq,
        frame,
        what,
        at_us,
        within,
        submission: 0,
        queue: None,
    });
    seq
}

fn offsets(seq: u32) -> (u64, u64) {
    let at = u64::from(seq % SLOTS) * 8;
    (at, at + 4)
}

fn write(list: &ID3D12GraphicsCommandList2, va: u64, seq: u32, leaving: bool) {
    let (entered, left) = offsets(seq);
    let param = D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: va + if leaving { left } else { entered }, Value: seq };
    let mode: D3D12_WRITEBUFFERIMMEDIATE_MODE =
        if leaving { D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT } else { D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN };
    unsafe { list.WriteBufferImmediate(1, &param, Some(&mode)) };
}

pub(crate) fn enter(list: &ID3D12GraphicsCommandList2, what: &'static str, within: u32) -> u32 {
    if !on() {
        return 0;
    }
    let Some(b) = buffer() else { return 0 };
    let seq = recorded(what, within);
    write(list, b.va, seq, false);
    seq
}

pub(crate) fn enter_in(list: &HostList, what: &'static str) -> u32 {
    if !on() {
        return 0;
    }
    enter(&list.list7, what, list.markers.list.load(Relaxed))
}

pub(crate) fn exit_in(list: &HostList, seq: u32) {
    if seq == 0 {
        return;
    }
    exit(&list.list7, seq);
}

pub(crate) fn exit(list: &ID3D12GraphicsCommandList2, seq: u32) {
    if seq == 0 {
        return;
    }
    if let Some(b) = buffer() {
        write(list, b.va, seq, true);
    }
}

pub(crate) fn name(seq: u32, what: &'static str) {
    if seq == 0 {
        return;
    }
    slot(seq).change(|s| {
        if s.seq.load(Relaxed) == seq {
            s.set_what(what);
        }
    });
}

pub(crate) fn submitted(seq: u32, queue: usize, submission: u64) {
    if seq == 0 {
        return;
    }
    slot(seq).change(|s| {
        if s.seq.load(Relaxed) == seq {
            s.submission.store(submission, Relaxed);
            s.queue.store(u32::from(queue as u8) + 1, Relaxed);
        }
    });
}

pub(crate) fn phase(list: &HostList) {
    let now = crate::diag::card_time::guest_phase();
    let key = now.map_or(0, |p| p.as_ptr() as usize);
    if list.markers.phase_key.load(Relaxed) == key {
        return;
    }
    list.markers.phase_key.store(key, Relaxed);
    let was = list.markers.phase.swap(0, Relaxed);
    exit(&list.list7, was);
    if let Some(name) = now {
        list.markers.phase.store(enter(&list.list7, name, list.markers.list.load(Relaxed)), Relaxed);
    }
}

#[derive(Default)]
pub(crate) struct ListMarkers {
    pub(crate) list: AtomicU32,
    pub(crate) phase: AtomicU32,
    pub(crate) phase_key: std::sync::atomic::AtomicUsize,
}

impl ListMarkers {
    pub(crate) fn opened(&self, list: &ID3D12GraphicsCommandList2) {
        self.phase.store(0, Relaxed);
        self.phase_key.store(0, Relaxed);
        self.list.store(enter(list, "a list", 0), Relaxed);
    }

    pub(crate) fn cleared(&self) {
        self.phase.store(0, Relaxed);
        self.phase_key.store(0, Relaxed);
        self.list.store(0, Relaxed);
    }

    pub(crate) fn closing(&self, list: &ID3D12GraphicsCommandList2) {
        exit(list, self.phase.swap(0, Relaxed));
        self.phase_key.store(0, Relaxed);
        exit(list, self.list.load(Relaxed));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) entry: Entry,
    pub(crate) entered: bool,
    pub(crate) left: bool,
}

unsafe fn read(mapped: *const u8, seq: u32) -> (bool, bool) {
    let (entered, left) = offsets(seq);
    unsafe {
        (
            std::ptr::read_volatile(mapped.add(entered as usize).cast::<u32>()) == seq,
            std::ptr::read_volatile(mapped.add(left as usize).cast::<u32>()) == seq,
        )
    }
}

unsafe fn recent(mapped: *const u8, last: u32, into: &mut Vec<Seen>) {
    into.clear();
    let next = NEXT.load(Relaxed);
    for back in 1..=last.min(SLOTS) {
        let seq = next.wrapping_sub(back);
        if seq == 0 {
            continue;
        }
        let Some(entry) = slot(seq).get().filter(|e| e.seq == seq) else { continue };
        let (entered, left) = unsafe { read(mapped, seq) };
        into.push(Seen { entry, entered, left });
    }
}

fn said(e: &Entry) -> String {
    let sent = match e.queue {
        Some(q) => format!(", submission {} on queue {q}", e.submission),
        None => String::new(),
    };
    format!("{} (frame {}, pass {}{sent})", e.what, e.frame, e.seq)
}

pub(crate) fn summary(passes: &[Seen]) -> Option<String> {
    let mut seen: Vec<Seen> = passes.iter().copied().filter(|p| p.entry.seq != 0).collect();
    if seen.is_empty() {
        return None;
    }
    seen.sort_by_key(|p| p.entry.seq);
    let stalled: Vec<Seen> = seen.iter().copied().filter(|p| p.entered && !p.left).collect();
    let lists: Vec<Seen> = stalled.iter().copied().filter(|p| p.entry.within == 0).rev().take(4).collect();
    let mut parts = Vec::new();
    if stalled.is_empty() {
        parts.push("every pass the card entered also left".to_owned());
    } else if lists.is_empty() {
        let last = stalled[stalled.len() - 1];
        parts.push(format!("entered without leaving: {}", said(&last.entry)));
    } else {
        let mut each = Vec::new();
        for list in &lists {
            let within = |p: &Seen| p.entry.within == list.entry.seq;
            let innermost = stalled.iter().rev().find(|p| within(p));
            let text = match innermost {
                Some(p) => format!("{} > {}", said(&list.entry), said(&p.entry)),
                None => match seen.iter().rev().find(|p| within(p) && p.entered && p.left) {
                    Some(after) => format!("{}, after {} left", said(&list.entry), said(&after.entry)),
                    None => said(&list.entry),
                },
            };
            each.push(text);
        }
        parts.push(format!("entered without leaving: {}", each.join("; ")));
    }
    if let Some(last) = seen.iter().rev().find(|p| p.left) {
        parts.push(format!("last left: {}", said(&last.entry)));
    }
    let never = seen.iter().filter(|p| p.entry.within == 0 && p.entry.queue.is_some() && !p.entered).count();
    if never > 0 {
        parts.push(format!("{never} lists sent that the card never began"));
    }
    Some(parts.join("; "))
}

pub(crate) fn unfinished_clause(passes: &[Seen], now_us: u64) -> Option<String> {
    let last = passes
        .iter()
        .filter(|p| p.entry.seq != 0 && p.entered && !p.left)
        .max_by_key(|p| p.entry.seq)?;
    let ms = now_us.saturating_sub(last.entry.at_us) as f64 / 1000.0;
    Some(format!(
        "last pass entered and not left: {}, recorded {ms:.1} ms before",
        said(&last.entry)
    ))
}

pub(crate) fn lost_pass() -> Option<String> {
    if !on() {
        return None;
    }
    let b = BUFFER.get()?.as_ref()?;
    let mut passes = Vec::new();
    unsafe { recent(b.mapped as *const u8, SLOTS, &mut passes) };
    unfinished_clause(&passes, crate::host::now_us())
}

static REPORTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn report() -> Option<String> {
    if !on() {
        return None;
    }
    let b = BUFFER.get()?.as_ref()?;
    let mut passes = Vec::new();
    unsafe { recent(b.mapped as *const u8, SLOTS, &mut passes) };
    let text = summary(&passes)?;
    if !REPORTED.swap(true, Relaxed) {
        tracing::error!(target: "kelvaroq_gpu::host", "GPU markers: {text}");
    }
    Some(format!("GPU markers: {text}"))
}
