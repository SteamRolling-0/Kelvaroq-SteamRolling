// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::host::HostList;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_READBACK, D3D12_QUERY_HEAP_DESC,
    D3D12_QUERY_HEAP_TYPE_TIMESTAMP, D3D12_QUERY_TYPE_TIMESTAMP, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, ID3D12GraphicsCommandList, ID3D12QueryHeap,
    ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

pub(crate) const GUEST_LIST_OPENING: &str = "list start, before a draw or dispatch";

#[inline]
pub(crate) fn times() -> bool {
    kelvaroq_tracy::frame_waits::card_times()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Profile {
    Passes,
    Pipelines,
}

#[inline]
pub(crate) fn read_profile_mode() -> Option<Profile> {
    static PROFILE_MODE: OnceLock<Option<Profile>> = OnceLock::new();
    *PROFILE_MODE.get_or_init(|| {
        let value = std::env::var("KELVAROQ_GPU_PROFILE").ok()?;
        let mode = match value.trim() {
            "" | "0" => return None,
            "pass" | "passes" => Profile::Passes,
            _ => Profile::Pipelines,
        };
        tracing::info!(
            "the card's time by pass and pipeline (KELVAROQ_GPU_PROFILE={}): on; draws marked where {}, dispatches \
             where their program changes; two lines every five seconds",
            value.trim(),
            match mode {
                Profile::Passes => "their targets or the title's phase change",
                Profile::Pipelines => "their pipeline, their targets or the title's phase change",
            }
        );
        Some(mode)
    })
}

pub fn profile_on() -> bool {
    read_profile_mode().is_some()
}

#[inline(always)]
fn sums() -> bool {
    times() || read_profile_mode().is_some()
}

#[inline(always)]
pub(crate) fn on() -> bool {
    kelvaroq_tracy::ON || sums()
}

#[inline(always)]
pub(crate) fn splits_draws_by_pipeline() -> bool {
    times()
}

fn max_marks_per_list() -> usize {
    if sums() { 4095 } else { 255 }
}

static DROPPED_MARKS: AtomicU64 = AtomicU64::new(0);

static PROFILE_DROPPED_MARKS: AtomicU64 = AtomicU64::new(0);

static FRAMES_SINCE_REPORT: AtomicU64 = AtomicU64::new(0);

static FRAMES_SINCE_PROFILE_REPORT: AtomicU64 = AtomicU64::new(0);

#[inline(always)]
pub(crate) fn count_timed_frame() {
    if times() {
        FRAMES_SINCE_REPORT.fetch_add(1, Ordering::Relaxed);
    }
    if read_profile_mode().is_some() {
        FRAMES_SINCE_PROFILE_REPORT.fetch_add(1, Ordering::Relaxed);
    }
}

thread_local! {
    static GUEST_PHASE: Cell<Option<&'static str>> = const { Cell::new(None) };
}

pub fn name_guest_phase(what: Option<&'static str>) -> Option<&'static str> {
    GUEST_PHASE.replace(what)
}

pub(crate) fn guest_phase() -> Option<&'static str> {
    GUEST_PHASE.get()
}

struct TimestampHeap {
    heap: ID3D12QueryHeap,
    back: ID3D12Resource,
    at: *const u64,
    count: u32,
}

struct TimingMark {
    scope: Option<&'static str>,
    name: Cow<'static, str>,
    pass: Option<&'static str>,
}

#[derive(Default)]
struct TimingRecord {
    stamps: Option<TimestampHeap>,
    marks: Vec<TimingMark>,
    on: bool,
    closed: usize,
    probed: bool,
}

unsafe impl Send for TimingRecord {}

#[derive(Default)]
pub(crate) struct ListTiming {
    key: AtomicU64,
    marks: Mutex<TimingRecord>,
}

impl ListTiming {
    fn marks(&self) -> std::sync::MutexGuard<'_, TimingRecord> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn reset(&self) {
        if !on() {
            return;
        }
        self.key.store(0, Ordering::Relaxed);
        let mut m = self.marks();
        m.marks.clear();
        (m.on, m.closed, m.probed) = (false, 0, false);
    }
}

fn stamps(count: u32) -> Option<TimestampHeap> {
    let device = &crate::host::host()?.device;
    let mut heap: Option<ID3D12QueryHeap> = None;
    let mut back: Option<ID3D12Resource> = None;
    let readback = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: u64::from(count) * 8 * 2,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut at = std::ptr::null_mut();
    unsafe {
        device
            .CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: count, NodeMask: 0 },
                &mut heap,
            )
            .ok()?;
        device
            .CreateCommittedResource(&readback, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut back)
            .ok()?;
        back.as_ref()?.Map(0, None, Some(&mut at)).ok()?;
    }
    crate::memory::host_pools::committed(crate::memory::host_pools::Pool::Diagnostics, &readback, back.as_ref()?);
    Some(TimestampHeap { heap: heap?, back: back?, at: at.cast(), count })
}

#[inline(always)]
pub(crate) fn mark(list: &HostList, what: u64, name: impl FnOnce() -> Cow<'static, str>) {
    if !on() {
        return;
    }
    let key = scoped(what);
    if list.zones.key.load(Ordering::Relaxed) != key {
        record_mark(&list.list, &list.zones, key, GUEST_PHASE.get(), name(), None);
    }
}

#[inline(always)]
fn scoped(what: u64) -> u64 {
    (what ^ GUEST_PHASE.get().map_or(0, |s| (s.as_ptr() as u64).rotate_left(32))) | 1
}

#[inline(always)]
pub(crate) fn own(list: &HostList, name: &'static str) {
    mark(list, name.as_ptr() as u64, || Cow::Borrowed(name));
}

const DISPATCH_PASS: &str = "dispatches";

#[inline(always)]
pub(crate) fn mark_pass(
    list: &HostList,
    pipeline: u64,
    targets: u64,
    compute: bool,
    name: impl FnOnce() -> Cow<'static, str>,
    targets_name: impl FnOnce() -> Cow<'static, str>,
) {
    let by_pipeline = compute || times() || read_profile_mode() == Some(Profile::Pipelines);
    let what = match (compute, by_pipeline) {
        (true, _) => pipeline,
        (false, true) => pipeline ^ targets.rotate_left(29),
        (false, false) => targets,
    };
    let key = scoped(what);
    if list.zones.key.load(Ordering::Relaxed) == key {
        return;
    }
    let pass = if compute { DISPATCH_PASS } else { pass_name(targets, targets_name) };
    let name = if by_pipeline { name() } else { Cow::Borrowed(pass) };
    record_mark(&list.list, &list.zones, key, GUEST_PHASE.get(), name, Some(pass));
}

fn pass_name(targets: u64, make: impl FnOnce() -> Cow<'static, str>) -> &'static str {
    let names = || PASS_NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&name) = names().as_ref().and_then(|(by_key, _)| by_key.get(&targets)) {
        return name;
    }
    let text = make();
    let mut names = names();
    let (by_key, by_text) = names.get_or_insert_with(Default::default);
    let name = match by_text.get(text.as_ref()) {
        Some(&name) => name,
        None => {
            let name: &'static str = Box::leak(text.as_ref().to_owned().into_boxed_str());
            by_text.insert(name.to_owned(), name);
            name
        }
    };
    by_key.insert(targets, name);
    name
}

type PassNames = (std::collections::HashMap<u64, &'static str>, std::collections::HashMap<String, &'static str>);
static PASS_NAMES: Mutex<Option<PassNames>> = Mutex::new(None);

fn record_mark(
    list: &ID3D12GraphicsCommandList,
    zones: &ListTiming,
    key: u64,
    scope: Option<&'static str>,
    name: Cow<'static, str>,
    pass: Option<&'static str>,
) {
    zones.key.store(key, Ordering::Relaxed);
    let mut m = zones.marks();
    if m.marks.is_empty() {
        m.on = sums() || kelvaroq_tracy::connected();
        if m.on && m.stamps.is_none() {
            m.stamps = stamps(max_marks_per_list() as u32 + 2);
            m.on = m.stamps.is_some();
        }
    }
    if !m.on {
        return;
    }
    if m.marks.len() == max_marks_per_list() {
        DROPPED_MARKS.fetch_add(1, Ordering::Relaxed);
        PROFILE_DROPPED_MARKS.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let at = m.marks.len() as u32;
    if let Some(stamps) = &m.stamps {
        unsafe { list.EndQuery(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, at) };
    }
    m.marks.push(TimingMark { scope, name, pass });
}

pub(crate) fn close(list: &HostList) {
    if !on() {
        return;
    }
    resolve_list_stamps(&list.list, &list.zones);
}

fn resolve_list_stamps(list: &ID3D12GraphicsCommandList, zones: &ListTiming) {
    let mut m = zones.marks();
    let count = m.marks.len() as u32;
    if !m.on || count == 0 {
        return;
    }
    let Some(stamps) = &m.stamps else {
        return;
    };
    let probed = times() && CLOSES_SEEN.fetch_add(1, Ordering::Relaxed) % PROBE_EVERY == 0;
    unsafe {
        list.EndQuery(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, count);
        if probed {
            let half = u64::from(stamps.count) * 8;
            list.ResolveQueryData(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, count + 1, &stamps.back, half);
            list.EndQuery(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, count + 1);
        }
        list.ResolveQueryData(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, count + 1 + u32::from(probed), &stamps.back, 0);
    }
    (m.closed, m.probed) = (count as usize + 1, probed);
}

const PROBE_EVERY: u64 = 8;

static CLOSES_SEEN: AtomicU64 = AtomicU64::new(0);

static RESOLVE_COSTS: [Mutex<Sum>; 2] = [const { Mutex::new(Sum { stretches: 0, ticks: 0, longest: 0 }) }; 2];

pub(crate) struct EngineListTiming {
    list: usize,
    zones: ListTiming,
    queue: usize,
    ahead: bool,
    at: Option<usize>,
    sent: SendRecord,
}

thread_local! {
    static ENGINE_LISTS: RefCell<Vec<EngineListTiming>> = const { RefCell::new(Vec::new()) };
}

static SPARE_ENGINE_TIMINGS: Mutex<Vec<EngineListTiming>> = Mutex::new(Vec::new());

pub(crate) fn open_engine_list_timing(list: &ID3D12GraphicsCommandList, ahead: bool, name: &'static str) {
    if !on() || !(sums() || kelvaroq_tracy::connected()) {
        return;
    }
    let spare = SPARE_ENGINE_TIMINGS.lock().unwrap_or_else(|e| e.into_inner()).pop();
    let mut timing = match spare {
        Some(timing) => timing,
        None => {
            let Some(stamps) = stamps(4) else {
                return;
            };
            let zones = ListTiming::default();
            zones.marks().stamps = Some(stamps);
            EngineListTiming { list: 0, zones, queue: 0, ahead: false, at: None, sent: SendRecord::default() }
        }
    };
    timing.zones.reset();
    (timing.list, timing.queue, timing.ahead, timing.at) = (list.as_raw() as usize, crate::submission::queue::host_queues::GRAPHICS, ahead, None);
    timing.sent = SendRecord::default();
    record_mark(list, &timing.zones, name.as_ptr() as u64 | 1, None, Cow::Borrowed(name), None);
    ENGINE_LISTS.with(|l| l.borrow_mut().push(timing));
}

pub(crate) fn split_engine_list_timing(list: &ID3D12GraphicsCommandList, name: &'static str) {
    if !on() {
        return;
    }
    let at = list.as_raw() as usize;
    ENGINE_LISTS.with(|layers| {
        let mut layers = layers.borrow_mut();
        let Some(timing) = layers.iter_mut().rev().find(|x| x.list == at && x.zones.marks().closed == 0) else { return };
        let marks = timing.zones.marks().marks.len();
        if marks == 1 {
            record_mark(list, &timing.zones, name.as_ptr() as u64 | 1, None, Cow::Borrowed(name), None);
        }
    });
}

pub(crate) fn close_engine_list_timing(list: &ID3D12GraphicsCommandList) {
    if !on() {
        return;
    }
    let at = list.as_raw() as usize;
    ENGINE_LISTS.with(|layers| {
        if let Some(timing) = layers.borrow_mut().iter_mut().rev().find(|x| x.list == at && x.zones.marks().closed == 0) {
            resolve_list_stamps(list, &timing.zones);
            if timing.ahead
                && times()
                && let Some(host) = crate::host::host()
            {
                timing.sent = SendRecord::now(host, crate::submission::queue::host_queues::GRAPHICS);
            }
        }
    });
}

pub(crate) const WAIT_ON_COPY_QUEUE: u8 = 1;
pub(crate) const WAIT_ON_OTHER_QUEUE: u8 = 2;
pub(crate) const WAIT_ON_RELAY_FETCH: u8 = 4;

static PENDING_WAITS: [AtomicU8; 2] = [const { AtomicU8::new(0) }; 2];

pub(crate) fn behind(queue: usize, what: u8) {
    if times() {
        PENDING_WAITS[queue].fetch_or(what, Ordering::Relaxed);
    }
}

fn describe_waits(behind: u8) -> &'static str {
    match behind {
        0 => "no wait put on the queue",
        WAIT_ON_COPY_QUEUE => "behind a wait for the copy queue",
        WAIT_ON_OTHER_QUEUE => "behind a wait for the other queue",
        WAIT_ON_RELAY_FETCH => "behind a wait for the relay's fetch",
        _ => "behind waits of several kinds",
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct SendRecord {
    submission: u64,
    clock: u64,
    behind: u8,
}

impl SendRecord {
    fn now(host: &crate::host::Host, queue: usize) -> Self {
        static SEND_NUMBERS: AtomicU64 = AtomicU64::new(0);
        SendRecord {
            submission: SEND_NUMBERS.fetch_add(1, Ordering::Relaxed) + 1,
            clock: host.queue_clock(queue).map_or(0, |(now, _)| now),
            behind: PENDING_WAITS[queue].swap(0, Ordering::Relaxed),
        }
    }
}

thread_local! {
    static CURRENT_SEND: Cell<SendRecord> = const { Cell::new(SendRecord { submission: 0, clock: 0, behind: 0 }) };
}

pub(crate) fn record_send(host: &crate::host::Host, queue: usize) {
    if !times() {
        return;
    }
    if CURRENT_SEND.get().submission == 0 {
        CURRENT_SEND.set(SendRecord::now(host, queue));
    } else {
        PENDING_WAITS[queue].store(0, Ordering::Relaxed);
    }
}

pub(crate) fn take_send_record() -> SendRecord {
    CURRENT_SEND.take()
}

pub(crate) fn place_engine_lists(run: usize, queue: usize) {
    if !on() {
        return;
    }
    ENGINE_LISTS.with(|layers| {
        for timing in layers.borrow_mut().iter_mut().filter(|x| !x.ahead && x.at.is_none()) {
            (timing.at, timing.queue) = (Some(run), queue);
        }
    });
}

pub(crate) fn take_engine_lists(runs: usize, queue: usize) -> Vec<EngineListTiming> {
    if !on() {
        return Vec::new();
    }
    place_engine_lists(runs, queue);
    let mut layers = ENGINE_LISTS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    layers.sort_by_key(|l| (l.at.unwrap_or(0), !l.ahead));
    layers
}

pub(crate) fn skip_engine_lists() {
    if !on() {
        return;
    }
    CURRENT_SEND.take();
    let layers = ENGINE_LISTS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    SPARE_ENGINE_TIMINGS.lock().unwrap_or_else(|e| e.into_inner()).extend(layers);
}

pub(crate) fn retire_engine_lists(layers: &mut Vec<EngineListTiming>, run: usize, sent: SendRecord) {
    if layers.is_empty() {
        return;
    }
    let n = layers.iter().take_while(|l| l.at.unwrap_or(0) <= run).count();
    let done: Vec<EngineListTiming> = layers.drain(..n).collect();
    for timing in &done {
        read_list_stamps(timing.queue, &timing.zones, if timing.ahead { timing.sent } else { sent });
    }
    SPARE_ENGINE_TIMINGS.lock().unwrap_or_else(|e| e.into_inner()).extend(done);
}

struct Row {
    row: kelvaroq_tracy::CardRow,
    synced: Mutex<std::time::Instant>,
}

fn row(queue: usize) -> Option<&'static kelvaroq_tracy::CardRow> {
    static QUEUE_ROWS: [OnceLock<Option<Row>>; 2] = [const { OnceLock::new() }; 2];
    let host = crate::host::host()?;
    let row = QUEUE_ROWS[queue]
        .get_or_init(|| {
            let made = host.queue_clock(queue).and_then(|(now, hz)| {
                let name = ["card: graphics queue", "card: compute queue"][queue];
                kelvaroq_tracy::CardRow::new(name, now as i64, (1e9 / hz.max(1) as f64) as f32)
            });
            if made.is_none() {
                tracing::warn!(queue, "card time zones: none for this queue; its clock could not be read against ours");
            }
            made.map(|row| Row { row, synced: Mutex::new(std::time::Instant::now()) })
        })
        .as_ref()?;
    let mut synced = row.synced.lock().unwrap_or_else(|e| e.into_inner());
    if synced.elapsed().as_secs() >= 1
        && let Some((now, _)) = host.queue_clock(queue)
    {
        row.row.sync(now as i64);
        *synced = std::time::Instant::now();
    }
    Some(&row.row)
}

pub(crate) fn retire_guest_list(queue: usize, list: &HostList, sent: SendRecord) {
    if !on() {
        return;
    }
    read_list_stamps(queue, &list.zones, sent);
}

fn read_list_stamps(queue: usize, zones: &ListTiming, sent: SendRecord) {
    let m = zones.marks();
    let Some(stamps) = m.stamps.as_ref().filter(|_| m.closed == m.marks.len() + 1) else {
        return;
    };
    let t = unsafe { std::slice::from_raw_parts(stamps.at, m.closed + usize::from(m.probed)) };
    if read_profile_mode().is_some() {
        profiled(queue, &m.marks, t);
    }
    if times() {
        sum(queue, &m.marks, t);
        let mut end = t[m.closed - 1];
        if m.probed {
            RESOLVE_COSTS[queue].lock().unwrap_or_else(|e| e.into_inner()).add(t[m.closed].saturating_sub(end));
            end = end.max(t[m.closed]);
        }
        RETIRED_SPANS[queue].lock().unwrap_or_else(|e| e.into_inner()).spans.push(RetiredSpan {
            start: t[0],
            end,
            sent,
            last: m.marks[m.marks.len() - 1].name.clone(),
        });
    }
    if !kelvaroq_tracy::ON || !kelvaroq_tracy::connected() {
        return;
    }
    let Some(row) = row(queue) else {
        return;
    };
    let same = |a: Option<&str>, b: Option<&str>| a.map(str::as_ptr) == b.map(str::as_ptr);
    let mut i = 0;
    while i < m.marks.len() {
        let scope = m.marks[i].scope;
        let end = (i + 1..m.marks.len()).find(|&j| !same(m.marks[j].scope, scope)).unwrap_or(m.marks.len());
        if let Some(scope) = scope {
            row.begin(scope, t[i] as i64);
        }
        for k in i..end {
            row.begin(&m.marks[k].name, t[k] as i64);
            row.end(t[k + 1] as i64);
        }
        if scope.is_some() {
            row.end(t[end] as i64);
        }
        i = end;
    }
}

#[derive(Default, Clone, Copy)]
struct Sum {
    stretches: u64,
    ticks: u64,
    longest: u64,
}

static KIND_SUMS: [Mutex<Option<std::collections::HashMap<String, Sum>>>; 2] = [const { Mutex::new(None) }; 2];

fn sum(queue: usize, marks: &[TimingMark], t: &[u64]) {
    let mut sums = KIND_SUMS[queue].lock().unwrap_or_else(|e| e.into_inner());
    let sums = sums.get_or_insert_with(Default::default);
    for (k, mark) in marks.iter().enumerate() {
        let ticks = t[k + 1].saturating_sub(t[k]);
        let s = match sums.get_mut(mark.name.as_ref()) {
            Some(s) => s,
            None => sums.entry(mark.name.as_ref().to_owned()).or_default(),
        };
        s.stretches += 1;
        s.ticks += ticks;
        s.longest = s.longest.max(ticks);
    }
}

type ByPass = std::collections::HashMap<(Option<&'static str>, Option<&'static str>), Sum>;

static PROFILED: [Mutex<Option<std::collections::HashMap<String, ByPass>>>; 2] = [const { Mutex::new(None) }; 2];

fn profiled(queue: usize, marks: &[TimingMark], t: &[u64]) {
    let mut sums = PROFILED[queue].lock().unwrap_or_else(|e| e.into_inner());
    let sums = sums.get_or_insert_with(Default::default);
    for (k, mark) in marks.iter().enumerate() {
        let ticks = t[k + 1].saturating_sub(t[k]);
        let by_pass = match sums.get_mut(mark.name.as_ref()) {
            Some(s) => s,
            None => sums.entry(mark.name.as_ref().to_owned()).or_default(),
        };
        let s = by_pass.entry((mark.scope, mark.pass)).or_default();
        s.stretches += 1;
        s.ticks += ticks;
        s.longest = s.longest.max(ticks);
    }
}

const PROFILE_PASSES: usize = 30;
const PROFILE_IN_PASS: usize = 3;
const PROFILE_PIPELINES: usize = 40;

pub(crate) fn profile_report() {
    use std::collections::HashMap;
    let Some(mode) = read_profile_mode() else {
        return;
    };
    let frames = FRAMES_SINCE_PROFILE_REPORT.swap(0, Ordering::Relaxed).max(1) as f64;
    let full = PROFILE_DROPPED_MARKS.swap(0, Ordering::Relaxed) as f64 / frames;
    let mut qpc = 0i64;
    unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut qpc) };
    if let Some((by_key, _)) = PASS_NAMES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        by_key.clear();
    }
    #[derive(Default)]
    struct Total {
        ms: f64,
        stretches: f64,
        longest: f64,
        pipelines: HashMap<String, f64>,
    }
    let mut passes: HashMap<String, Total> = HashMap::new();
    let mut pipelines: HashMap<String, Total> = HashMap::new();
    let mut queues = [0.0f64; 2];
    for (queue, total) in queues.iter_mut().enumerate() {
        let Some(sums) = PROFILED[queue].lock().unwrap_or_else(|e| e.into_inner()).take() else {
            continue;
        };
        let Some(hz) = crate::host::host().and_then(|h| h.queue_clock(queue)).map(|(_, hz)| hz).filter(|&hz| hz != 0) else {
            continue;
        };
        let ms = |ticks: u64| ticks as f64 * 1e3 / hz as f64;
        let tag = ["", " (compute queue)"][queue];
        for (name, by_pass) in sums {
            let pipeline = format!("{name}{tag}");
            for ((scope, pass), s) in by_pass {
                let (m, n, longest) = (ms(s.ticks) / frames, s.stretches as f64 / frames, ms(s.longest));
                *total += m;
                let by_pipeline = pass != Some(name.as_str());
                if by_pipeline {
                    let p = pipelines.entry(pipeline.clone()).or_default();
                    (p.ms, p.stretches, p.longest) = (p.ms + m, p.stretches + n, p.longest.max(longest));
                }
                let label = format!("{} / {}{tag}", scope.unwrap_or("no phase named"), pass.unwrap_or(name.as_str()));
                let p = passes.entry(label).or_default();
                (p.ms, p.stretches, p.longest) = (p.ms + m, p.stretches + n, p.longest.max(longest));
                if by_pipeline {
                    *p.pipelines.entry(pipeline.clone()).or_default() += m;
                }
            }
        }
    }
    let heaviest = |all: HashMap<String, Total>, n: usize| {
        let count = all.len();
        let mut all: Vec<(String, Total)> = all.into_iter().collect();
        all.sort_by(|a, b| b.1.ms.total_cmp(&a.1.ms));
        all.truncate(n);
        (all, count)
    };
    let mode = match mode {
        Profile::Passes => "pass: draws not split by pipeline",
        Profile::Pipelines => "pipeline",
    };
    let (top, count) = heaviest(passes, PROFILE_PASSES);
    let entries: Vec<String> = top
        .into_iter()
        .map(|(label, t)| {
            let mut inside: Vec<(String, f64)> = t.pipelines.into_iter().collect();
            inside.sort_by(|a, b| b.1.total_cmp(&a.1));
            let inside: Vec<String> =
                inside.into_iter().take(PROFILE_IN_PASS).map(|(name, ms)| format!("{ms:.3} {name}")).collect();
            if inside.is_empty() {
                format!("{:.3} ms ({:.1}) {label}", t.ms, t.stretches)
            } else {
                format!("{:.3} ms ({:.1}) {label} < {} >", t.ms, t.stretches, inside.join(" ; "))
            }
        })
        .collect();
    tracing::info!(
        "the card's time by pass (KELVAROQ_GPU_PROFILE, by {mode}), per frame over {frames:.0} frames to qpc {qpc}: \
         graphics queue {:.2} ms, compute queue {:.2} ms in marked stretches, {full:.1} marks not taken (list full); \
         the heaviest {} of {count} passes (the title's phase / the draws' targets, the dispatches or the layer's \
         work) as ms a frame (stretches a frame), each with its heaviest pipelines < ms a frame and programs > => {}",
        queues[0],
        queues[1],
        entries.len(),
        entries.join(" | ")
    );
    let (top, count) = heaviest(pipelines, PROFILE_PIPELINES);
    let entries: Vec<String> = top
        .into_iter()
        .map(|(name, t)| format!("{:.3} ms ({:.1}, {:.3}) {name}", t.ms, t.stretches, t.longest))
        .collect();
    tracing::info!(
        "the card's time by pipeline (KELVAROQ_GPU_PROFILE, by {mode}), per frame over {frames:.0} frames to qpc \
         {qpc}: the heaviest {} of {count} (draws by their pipeline's programs, dispatches by their program, the \
         layer's work by name) as ms a frame (stretches a frame, the longest stretch in ms) => {}",
        entries.len(),
        entries.join(" | ")
    );
}

const BETWEEN: &str = "between lists";

struct RetiredSpan {
    start: u64,
    end: u64,
    sent: SendRecord,
    last: Cow<'static, str>,
}

struct QueueSpans {
    spans: Vec<RetiredSpan>,
    reach: u64,
    last: Cow<'static, str>,
    submission: u64,
}

static RETIRED_SPANS: [Mutex<QueueSpans>; 2] =
    [const { Mutex::new(QueueSpans { spans: Vec::new(), reach: 0, last: Cow::Borrowed(""), submission: 0 }) }; 2];

#[derive(Default)]
struct IdleGaps {
    all: Sum,
    inside: Sum,
    unsent: Sum,
    sent: Sum,
    sent_behind: [Sum; 8],
    sent_late: [Sum; 8],
    sent_lead: [Sum; 8],
    unknown: Sum,
    after: std::collections::HashMap<String, Sum>,
}

impl Sum {
    fn add(&mut self, ticks: u64) {
        if ticks > 0 {
            self.stretches += 1;
            self.ticks += ticks;
            self.longest = self.longest.max(ticks);
        }
    }
}

const SENT_LATE_MS: u64 = 1;

fn measure_idle_gaps(queue: usize, late: u64) -> IdleGaps {
    let mut spans = RETIRED_SPANS[queue].lock().unwrap_or_else(|e| e.into_inner());
    let mut sorted_spans = std::mem::take(&mut spans.spans);
    sorted_spans.sort_unstable_by_key(|s| s.start);
    let mut gaps = IdleGaps::default();
    for s in sorted_spans {
        if spans.reach != 0 && s.start > spans.reach {
            let gap = s.start - spans.reach;
            gaps.all.add(gap);
            let had = if s.sent.submission != 0 && s.sent.submission == spans.submission {
                gaps.inside.add(gap);
                gap
            } else if s.sent.clock == 0 {
                gaps.unknown.add(gap);
                0
            } else {
                let cut = s.sent.clock.clamp(spans.reach, s.start);
                gaps.unsent.add(cut - spans.reach);
                gaps.sent.add(s.start - cut);
                let behind = usize::from(s.sent.behind & 7);
                gaps.sent_behind[behind].add(s.start - cut);
                let lead = spans.reach.saturating_sub(s.sent.clock);
                gaps.sent_lead[behind].add(lead);
                if lead < late {
                    gaps.sent_late[behind].add(s.start - cut);
                }
                s.start - cut
            };
            if had > 0 {
                match gaps.after.get_mut(spans.last.as_ref()) {
                    Some(sum) => sum.add(had),
                    None => gaps.after.entry(spans.last.as_ref().to_owned()).or_default().add(had),
                }
            }
        }
        if s.end >= spans.reach {
            (spans.reach, spans.last, spans.submission) = (s.end, s.last, s.sent.submission);
        }
    }
    gaps
}

pub(crate) fn log_kind_sums() {
    if !times() {
        return;
    }
    let frames = FRAMES_SINCE_REPORT.swap(0, Ordering::Relaxed).max(1) as f64;
    let mut all: Vec<(f64, f64, f64, String)> = Vec::new();
    let mut queues = [(0.0, 0); 2];
    let mut last_stage: std::collections::HashMap<String, f64> = Default::default();
    let mut stood: Vec<String> = Vec::new();
    for queue in 0..2 {
        let hz = crate::host::host().and_then(|h| h.queue_clock(queue)).map(|(_, hz)| hz).filter(|&hz| hz != 0);
        let gaps = measure_idle_gaps(queue, hz.map_or(0, |hz| hz * SENT_LATE_MS / 1000));
        let Some(sums) = KIND_SUMS[queue].lock().unwrap_or_else(|e| e.into_inner()).take() else {
            continue;
        };
        let Some(hz) = hz else {
            continue;
        };
        let ms = |ticks: u64| ticks as f64 * 1e3 / hz as f64;
        queues[queue] = (sums.values().map(|s| ms(s.ticks)).sum::<f64>() / frames, sums.len());
        let tag = ["", " (compute queue)"][queue];
        for (name, s) in &sums {
            if let Some(programs) = name.strip_prefix(DRAWS) {
                let last = programs.rsplit(" + ").next().unwrap_or(programs);
                *last_stage.entry(last.to_owned()).or_default() += ms(s.ticks) / frames;
            }
        }
        all.extend(
            sums.into_iter()
                .map(|(name, s)| (ms(s.ticks) / frames, s.stretches as f64 / frames, ms(s.longest), format!("{name}{tag}"))),
        );
        let mut gap = |s: Sum, name: String| {
            if s.stretches > 0 {
                all.push((ms(s.ticks) / frames, s.stretches as f64 / frames, ms(s.longest), name));
            }
        };
        gap(gaps.all, format!("{BETWEEN}{tag}"));
        gap(gaps.inside, format!("{BETWEEN}: lists of one submission{tag}"));
        gap(gaps.unsent, format!("{BETWEEN}: a submission not yet sent{tag}"));
        gap(gaps.sent, format!("{BETWEEN}: a submission sent and not begun{tag}"));
        for (behind, s) in gaps.sent_behind.into_iter().enumerate() {
            if s.stretches > 0 {
                let (late, lead) = (gaps.sent_late[behind], gaps.sent_lead[behind]);
                stood.push(format!(
                    "{}{tag} {:.3} ms in {:.1} stretches, of them {:.3} ms in {:.1} before a submission sent under \
                     {SENT_LATE_MS} ms before the list ahead of it ended or after; {:.1} were sent before that, by {:.2} \
                     ms on average and {:.2} at most",
                    describe_waits(behind as u8),
                    ms(s.ticks) / frames,
                    s.stretches as f64 / frames,
                    ms(late.ticks) / frames,
                    late.stretches as f64 / frames,
                    lead.stretches as f64 / frames,
                    ms(lead.ticks) / lead.stretches.max(1) as f64,
                    ms(lead.longest),
                ));
            }
            gap(s, format!("{BETWEEN}: a submission sent and not begun, {}{tag}", describe_waits(behind as u8)));
        }
        gap(gaps.unknown, format!("{BETWEEN}: when a submission was sent not read{tag}"));
        let mut read = std::mem::take(&mut *RESOLVE_COSTS[queue].lock().unwrap_or_else(|e| e.into_inner()));
        (read.ticks, read.stretches) = (read.ticks * PROBE_EVERY, read.stretches * PROBE_EVERY);
        gap(read, format!("{BETWEEN}: the lists' read-backs of their timestamps, by one in {PROBE_EVERY} measured{tag}"));
        if queue == crate::submission::queue::host_queues::GRAPHICS {
            let mut after: Vec<(String, Sum)> = gaps.after.into_iter().collect();
            after.sort_by_key(|(_, s)| std::cmp::Reverse(s.ticks));
            for (name, s) in after.into_iter().take(3) {
                gap(s, format!("{BETWEEN}: a list the queue had and not begun, after {name}"));
            }
        }
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let heaviest: Vec<String> =
        all.iter().take(40).map(|(ms, n, longest, name)| format!("{name} {ms:.3} ({n:.1}, {longest:.3})")).collect();
    let mut last_stage: Vec<(String, f64)> = last_stage.into_iter().collect();
    last_stage.sort_by(|a, b| b.1.total_cmp(&a.1));
    let draws: Vec<String> = last_stage.iter().take(30).map(|(name, ms)| format!("{name} {ms:.3}")).collect();
    tracing::info!(
        "the card's time by what ran (KELVAROQ_CARD_TIMES), per frame over {frames:.0} frames: graphics queue {:.2} ms in {} kinds, compute \
         queue {:.2} ms in {} kinds, {:.1} marks not taken (list full); the heaviest as ms a frame (stretches a \
         frame, the longest stretch in ms): {}; the draws of all pipelines by their last stage's program (the pixel \
         program where there is one), the heaviest thirty of {} as ms a frame: {}",
        queues[0].0,
        queues[0].1,
        queues[1].0,
        queues[1].1,
        DROPPED_MARKS.swap(0, Ordering::Relaxed) as f64 / frames,
        heaviest.join("; "),
        last_stage.len(),
        draws.join("; ")
    );
    let overlay: Vec<String> = all
        .iter()
        .filter(|(_, _, _, name)| name.starts_with("layer: the overlay") || name.starts_with("layer: the present's copy"))
        .map(|(ms, n, longest, name)| format!("{name} {ms:.3} ({n:.1}, {longest:.3})"))
        .collect();
    if !overlay.is_empty() {
        tracing::info!(
            "the card's time of the present's copy and of the overlay over it (KELVAROQ_CARD_TIMES), per frame over {frames:.0} \
             frames, as ms a frame (stretches a frame, the longest stretch in ms): {}",
            overlay.join("; ")
        );
    }
    crate::diag::frame_waits::log_frame_waits(frames);
    crate::submission::tablefill::report(frames);
    crate::submission::descriptor::stage::ways::report(frames);
    if !stood.is_empty() {
        tracing::info!(
            "the time submissions stood sent and not begun (KELVAROQ_CARD_TIMES), per frame over {frames:.0} frames, by the \
             waits put on their queue ahead of them: {}",
            stood.join("; ")
        );
    }
}

const DRAWS: &str = "draws: ";

pub(crate) fn pipeline(p: &crate::pipeline::host::HostPipeline) -> Cow<'static, str> {
    Cow::Borrowed(p.card_name.get_or_init(|| {
        let programs: Vec<Cow<'static, str>> = p.stages.iter().map(|s| name_program(s.shader.stage, &s.shader.hash)).collect();
        let text = match (p.compute, programs.is_empty()) {
            (true, true) => "dispatches".to_owned(),
            (true, false) => programs.join(" + "),
            (false, true) => "draws".to_owned(),
            (false, false) => format!("{DRAWS}{}", programs.join(" + ")),
        };
        Box::leak(text.into_boxed_str())
    }))
}

pub(crate) fn name_program(stage: &str, hash: &str) -> Cow<'static, str> {
    static PROGRAM_NAMES: OnceLock<std::collections::HashMap<String, String>> = OnceLock::new();
    let names = PROGRAM_NAMES.get_or_init(|| {
        let text = std::env::var_os("KELVAROQ_SHADER_NAMES").and_then(|path| std::fs::read_to_string(path).ok());
        text.iter()
            .flat_map(|t| t.lines())
            .filter_map(|line| {
                let mut columns = line.split('\t');
                let (hash, name) = (columns.next()?, columns.next()?);
                (!name.is_empty()).then(|| (hash.to_owned(), name.to_owned()))
            })
            .collect()
    });
    match names.get(hash) {
        Some(name) if sums() => Cow::Owned(format!("{name} [{stage} {hash}]")),
        Some(name) => Cow::Owned(name.clone()),
        None => Cow::Owned(format!("{stage} {hash}")),
    }
}
