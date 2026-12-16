// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod overlap;
mod spans;
mod wait;

use super::*;
use crate::diag::load_stall;
use spans::{Closed, FrameLedger, FrameResult, TimestampRing, SLOTS, SLOT_TIMESTAMPS, Window};
pub(crate) use wait::Origin;
use wait::{Calibration, Sent, Totals};

fn on() -> bool {
    std::env::var_os("KELVAROQ_GPU_TIMING").is_none_or(|v| v != "0")
}

pub(super) fn split_enabled(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

fn split_on() -> bool {
    split_enabled(std::env::var_os("KELVAROQ_CARD_WAIT_SPLIT").as_deref())
}

fn load_sample(
    busy: u64,
    span: u64,
    wait: &wait::Wait,
    frequency: u64,
    complete_split: bool,
) -> Option<load_stall::Gpu> {
    let us = |ticks: u64| {
        u64::try_from((u128::from(ticks) * 1_000_000).checked_div(u128::from(frequency))?).ok()
    };
    let split_us = if complete_split && wait.unknown == 0 {
        Some([
            us(wait.unsent)?,
            us(wait.sent)?,
            us(wait.by[Origin::Object as usize][0])?,
        ])
    } else {
        None
    };
    Some(load_stall::Gpu {
        busy_us: us(busy)?,
        span_us: us(span)?,
        split_us,
    })
}

fn counter() -> i64 {
    let mut ticks = 0i64;
    unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut ticks) };
    ticks
}

const CALIBRATION_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

struct Split {
    counter_hz: i64,
    calibration: Option<Calibration>,
    calibrated: std::time::Instant,
    sends: [[Vec<Sent>; SLOTS]; 2],
    ticks: Vec<Option<(u64, Origin)>>,
    totals: Totals,
}

impl Split {
    fn new(graphics: &ID3D12CommandQueue, frequency: u64) -> Option<Split> {
        let mut counter_hz = 0i64;
        if unsafe { windows_sys::Win32::System::Performance::QueryPerformanceFrequency(&mut counter_hz) } == 0 || counter_hz <= 0 {
            return None;
        }
        let per_slot = || Vec::with_capacity(spans::TIMED_CALLS_MAX as usize);
        let mut split = Split {
            counter_hz,
            calibration: None,
            calibrated: std::time::Instant::now(),
            sends: [std::array::from_fn(|_| per_slot()), std::array::from_fn(|_| per_slot())],
            ticks: Vec::with_capacity(spans::TIMED_CALLS_MAX as usize),
            totals: Totals::default(),
        };
        split.calibrate(graphics, frequency);
        Some(split)
    }

    fn calibrate(&mut self, graphics: &ID3D12CommandQueue, frequency: u64) {
        let (mut card, mut cpu) = (0, 0);
        let read = unsafe { graphics.GetClockCalibration(&mut card, &mut cpu) };
        self.calibrated = std::time::Instant::now();
        if read.is_ok() {
            self.calibration = Calibration::new(card, cpu as i64, frequency, self.counter_hz);
        }
    }

    fn noted(&mut self, queue: usize, place: usize, first: u32, origin: Origin) {
        let sends = &mut self.sends[queue][place];
        let at = (first / 2) as usize;
        sends.truncate(at);
        sends.resize(at, Sent::default());
        sends.push(Sent { counter: counter(), origin });
        crate::host::create_times::submitting_thread();
    }

    fn converted(&mut self, queue: usize, place: usize) -> &[Option<(u64, Origin)>] {
        self.ticks.clear();
        if let Some(calibration) = &self.calibration {
            let sends = &self.sends[queue][place];
            self.ticks.extend(sends.iter().map(|s| (s.counter != 0).then(|| (calibration.card_ticks(s.counter), s.origin))));
        }
        &self.ticks
    }
}

struct Stamped {
    heap: ID3D12QueryHeap,
    back: ID3D12Resource,
    mapped: *const u64,
    kind: D3D12_COMMAND_LIST_TYPE,
    allocator: ID3D12CommandAllocator,
    lists: Vec<Option<ID3D12CommandList>>,
    resolve: Vec<(ID3D12CommandAllocator, ID3D12GraphicsCommandList)>,
    fence: ID3D12Fence,
    signalled: u64,
}

impl Stamped {
    fn new(device: &ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE) -> windows::core::Result<Stamped> {
        let count = SLOTS as u32 * SLOT_TIMESTAMPS;
        let readback = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: u64::from(count) * 8,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut heap: Option<ID3D12QueryHeap> = None;
        let mut back: Option<ID3D12Resource> = None;
        let mut mapped = std::ptr::null_mut();
        unsafe {
            device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: count, NodeMask: 0 }, &mut heap)?;
            device.CreateCommittedResource(&readback, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut back)?;
        }
        let heap = heap.ok_or_else(windows::core::Error::empty)?;
        let back = back.ok_or_else(windows::core::Error::empty)?;
        unsafe { back.Map(0, None, Some(&mut mapped))? };
        crate::memory::host_pools::committed(crate::memory::host_pools::Pool::ReadBack, &readback, &back);
        let resolve = (0..SLOTS)
            .map(|_| -> windows::core::Result<(ID3D12CommandAllocator, ID3D12GraphicsCommandList)> {
                unsafe {
                    let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind)?;
                    let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, None)?;
                    list.Close()?;
                    Ok((allocator, list))
                }
            })
            .collect::<windows::core::Result<Vec<_>>>()?;
        Ok(Stamped {
            heap,
            back,
            mapped: mapped.cast(),
            kind,
            allocator: unsafe { device.CreateCommandAllocator(kind)? },
            lists: vec![None; count as usize],
            resolve,
            fence: unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE)? },
            signalled: 0,
        })
    }

    fn list(&mut self, device: &ID3D12Device, at: u32) -> Option<ID3D12CommandList> {
        let slot = self.lists.get_mut(at as usize)?;
        if slot.is_none() {
            let list = unsafe {
                (|| -> windows::core::Result<ID3D12GraphicsCommandList> {
                    let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, self.kind, &self.allocator, None)?;
                    list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, at);
                    list.Close()?;
                    Ok(list)
                })()
            };
            *slot = list.ok()?.cast().ok();
        }
        slot.clone()
    }

    fn resolve(&mut self, queue: &ID3D12CommandQueue, place: usize, count: u32) -> (bool, Option<u64>) {
        let first = place as u32 * SLOT_TIMESTAMPS;
        let (allocator, list) = &self.resolve[place];
        let resolved = unsafe {
            (|| -> windows::core::Result<()> {
                allocator.Reset()?;
                list.Reset(allocator, None)?;
                list.ResolveQueryData(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, first, count, &self.back, u64::from(first) * 8);
                list.Close()?;
                super::fence_state::send_gate("the frame's timestamps");
                let one = [Some(list.cast()?)];
                crate::host::queue_lock::serial(|| queue.ExecuteCommandLists(&one));
                Ok(())
            })()
        }
        .is_ok();
        let value = self.signalled + 1;
        let signalled = unsafe { queue.Signal(&self.fence, value) }.is_ok();
        if signalled {
            self.signalled = value;
        }
        (resolved, signalled.then_some(value))
    }

    fn read(&self, place: usize, count: u32, out: &mut Vec<u64>) {
        out.clear();
        let count = count.min(SLOT_TIMESTAMPS) as usize;
        out.reserve(count);
        unsafe {
            std::ptr::copy_nonoverlapping(self.mapped.add(place * SLOT_TIMESTAMPS as usize), out.as_mut_ptr(), count);
            out.set_len(count);
        }
    }
}

struct State {
    frame: u64,
    rings: [TimestampRing; 2],
    queues: [Option<Stamped>; 2],
    frames: FrameLedger,
    overlap: Option<overlap::Meter>,
    window: Window,
    frequency: u64,
    second: ([f64; 2], u32, u32),
    read: Vec<u64>,
    split: Option<Split>,
}

unsafe impl Send for State {}

static TIMING: OnceLock<Option<Mutex<State>>> = OnceLock::new();

fn lock(timing: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    timing.lock().unwrap_or_else(|e| e.into_inner())
}

fn same_clock(queues: &[ID3D12CommandQueue; 2], frequency: u64) -> bool {
    use crate::submission::queue::host_queues::{COMPUTE, GRAPHICS};
    let mut counter = 0i64;
    unsafe {
        if windows_sys::Win32::System::Performance::QueryPerformanceFrequency(&mut counter) == 0 || counter <= 0 {
            return false;
        }
        if queues[COMPUTE].GetTimestampFrequency().ok() != Some(frequency) {
            return false;
        }
        let calibrated = |queue: &ID3D12CommandQueue| {
            let (mut card, mut cpu) = (0, 0);
            queue.GetClockCalibration(&mut card, &mut cpu).ok().map(|()| (i128::from(card), i128::from(cpu)))
        };
        let (Some((g, g_cpu)), Some((c, c_cpu))) = (calibrated(&queues[GRAPHICS]), calibrated(&queues[COMPUTE])) else {
            return false;
        };
        let expected = g + (c_cpu - g_cpu) * i128::from(frequency) / i128::from(counter);
        (c - expected).abs() <= i128::from(frequency / 1000)
    }
}

impl Host {
    fn frame_time(&self) -> Option<&'static Mutex<State>> {
        TIMING
            .get_or_init(|| {
                use crate::submission::queue::host_queues::{COMPUTE, GRAPHICS};
                if !on() {
                    tracing::info!(target: "kelvaroq_gpu::host", "the card's frame time: not measured (KELVAROQ_GPU_TIMING=0)");
                    return None;
                }
                let frequency = match unsafe { self.queues[GRAPHICS].GetTimestampFrequency() } {
                    Ok(f) if f > 0 => f,
                    _ => {
                        tracing::info!(target: "kelvaroq_gpu::host", "the card's frame time: not measured (the graphics queue gives no timestamp frequency)");
                        return None;
                    }
                };
                let graphics = match Stamped::new(&self.device, D3D12_COMMAND_LIST_TYPE_DIRECT) {
                    Ok(s) => s,
                    Err(e) => {
                        tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "the card's frame time: not measured (no timestamp heap)");
                        return None;
                    }
                };
                let same = same_clock(&self.queues, frequency);
                let kind = unsafe { self.queues[COMPUTE].GetDesc() }.Type;
                let compute = if same { Stamped::new(&self.device, kind).ok() } else { None };
                tracing::info!(
                    target: "kelvaroq_gpu::host",
                    frequency,
                    "the card's frame time: timestamps on the graphics queue{}",
                    match (same, compute.is_some()) {
                        (_, true) => " and the compute queue (one clock)",
                        (true, false) => "; the compute queue's calls not timed (no timestamp heap for it)",
                        (false, _) => "; the compute queue's calls not timed (its clock is not the graphics queue's)",
                    }
                );
                let overlap = (kind == D3D12_COMMAND_LIST_TYPE_COMPUTE && compute.is_some())
                    .then(overlap::Meter::default);
                let mut queues = [None, None];
                queues[GRAPHICS] = Some(graphics);
                queues[COMPUTE] = compute;
                Some(Mutex::new(State {
                    frame: 0,
                    rings: Default::default(),
                    queues,
                    frames: FrameLedger::default(),
                    overlap,
                    window: Window::default(),
                    frequency,
                    second: ([0.0; 2], 0, 0),
                    read: Vec::with_capacity(SLOT_TIMESTAMPS as usize),
                    split: if split_on() { Split::new(&self.queues[GRAPHICS], frequency) } else { None },
                }))
            })
            .as_ref()
    }

    /// # Safety
    /// Same rules as `ExecuteCommandLists`: every list is closed, matches the queue's type,
    /// and has finished its previous run.
    pub(super) unsafe fn execute_lists(&self, queue: usize, lists: &[Option<ID3D12CommandList>]) {
        unsafe { self.execute_lists_from(Origin::Title, queue, lists) };
    }

    /// # Safety
    /// Same rules as `ExecuteCommandLists`.
    pub(super) unsafe fn execute_lists_from(&self, origin: Origin, queue: usize, lists: &[Option<ID3D12CommandList>]) {
        let held = if queue == crate::submission::queue::host_queues::GRAPHICS {
            super::sends::take_held()
        } else {
            Vec::new()
        };
        let lists: Vec<Option<ID3D12CommandList>> = held.into_iter().map(Some).chain(lists.iter().cloned()).collect();
        super::issue::put(self, super::issue::Call::Lists { origin, queue, lists });
    }

    /// # Safety
    /// As [`Host::execute_lists`].
    pub(super) unsafe fn execute_lists_now(&self, origin: Origin, queue: usize, lists: &[Option<ID3D12CommandList>]) {
        super::fence_state::send_gate("a send to a host queue");
        if !lists.is_empty()
            && let Some(timing) = self.frame_time()
        {
            let mut held = lock(timing);
            let state = &mut *held;
            if let Some(stamped) = state.queues[queue].as_mut()
                && let Some((place, first)) = state.rings[queue].stamp(state.frame)
            {
                let at = place as u32 * SLOT_TIMESTAMPS + first;
                match (stamped.list(&self.device, at), stamped.list(&self.device, at + 1)) {
                    (Some(before), Some(behind)) => {
                        if queue == crate::submission::queue::host_queues::COMPUTE
                            && let Some(meter) = &mut state.overlap
                        {
                            let native = lists.iter().flatten().all(|l| {
                                unsafe { l.GetType() == D3D12_COMMAND_LIST_TYPE_COMPUTE }
                            });
                            meter.group(state.frame, native);
                        }
                        load_stall::sending(origin.name());
                        if let Some(split) = state.split.as_mut() {
                            split.noted(queue, place, first, origin);
                        }
                        let mut all = Vec::with_capacity(lists.len() + 2);
                        all.push(Some(before));
                        all.extend_from_slice(lists);
                        all.push(Some(behind));
                        unsafe { self.execute_typed(queue, &all) };
                        return;
                    }
                    _ => state.rings[queue].spoil(),
                }
            }
        }
        if !lists.is_empty() {
            load_stall::sending(origin.name());
        }
        unsafe { self.execute_typed(queue, lists) };
    }

    unsafe fn execute_typed(&self, queue: usize, lists: &[Option<ID3D12CommandList>]) {
        let owner = &self.queues[queue];
        if queue == crate::submission::queue::host_queues::COMPUTE && let Some(bridge) = &self.compute_queue {
            if let Err(e) = unsafe { bridge.execute(owner, lists) } {
                super::fail(format_args!("compute queue fence failed ({e})"));
            }
        } else {
            let send = || unsafe { owner.ExecuteCommandLists(lists) };
            if queue == crate::submission::queue::host_queues::GRAPHICS {
                super::queue_lock::graphics::call(send);
            } else {
                super::queue_lock::serial(send);
            }
        }
    }

    pub(super) fn frame_time_end(&self, title: u64, shown_later: bool) -> Option<u64> {
        let Some(timing) = self.frame_time() else {
            load_stall::end(title, None, shown_later);
            crate::diag::frame_file::frame_ended(None, shown_later);
            load_stall::report(false);
            return None;
        };
        let mut held = lock(timing);
        let state = &mut *held;
        let ended = state.frame;
        state.frame += 1;
        load_stall::end(title, Some(ended), shown_later);
        crate::diag::frame_file::frame_ended(Some(ended), shown_later);
        let frequency = state.frequency;
        if let Some(split) = state.split.as_mut()
            && split.calibrated.elapsed() >= CALIBRATION_EVERY
        {
            split.calibrate(&self.queues[crate::submission::queue::host_queues::GRAPHICS], frequency);
        }
        let mut timed_calls = false;
        for queue in 0..2 {
            let Some(stamped) = state.queues[queue].as_mut() else {
                continue;
            };
            let Some(closed) = state.rings[queue].close() else {
                continue;
            };
            timed_calls = true;
            let closed = match closed {
                Closed::Read { frame, place, count, whole } => {
                    let _turn = (queue == crate::submission::queue::host_queues::GRAPHICS)
                        .then(super::queue_lock::graphics::Turn::begin);
                    let (resolved, fence) = stamped.resolve(&self.queues[queue], place, count);
                    state.rings[queue].sent(place, frame, fence, count, whole && resolved);
                    Closed::Read { frame, place, count, whole: whole && resolved && fence.is_some() }
                }
                missed => missed,
            };
            state.frames.closed(queue, closed);
        }
        if !timed_calls {
            load_stall::card(ended, ended, || None);
            crate::diag::frame_file::card_time(ended, None, None);
        }
        let longest = state.frequency;
        for queue in 0..2 {
            let Some(stamped) = state.queues[queue].as_ref() else {
                continue;
            };
            let done = unsafe { stamped.fence.GetCompletedValue() };
            let (frames, read, split, overlap) =
                (&mut state.frames, &mut state.read, &mut state.split, &mut state.overlap);
            state.rings[queue].landed(done, |place, sent| {
                stamped.read(place, sent.count, read);
                if let Some(meter) = overlap {
                    meter.read(sent.frame, queue, read);
                }
                let sends = split.as_mut().map_or(&[][..], |split| split.converted(queue, place));
                frames.read(queue, sent.frame, sent.whole, read.as_slice(), longest, sends);
            });
        }
        let ms = 1e3 / state.frequency as f64;
        let (window, second, split, overlap) =
            (&mut state.window, &mut state.second, &mut state.split, &mut state.overlap);
        state.frames.done(ended, |outcome| match outcome {
            FrameResult::Measured { frame, busy, span, wait, joined } => {
                load_stall::card(frame, ended, || {
                    let calibrated = split.as_ref().is_some_and(|s| s.calibration.is_some());
                    load_sample(busy, span, &wait, frequency, joined && calibrated)
                });
                if let Some(meter) = overlap {
                    meter.finish(frame, true);
                }
                let columns = split.as_mut().and_then(|split| {
                    split.totals.add(busy, &wait, ms);
                    wait.columns_us(frequency)
                });
                let (busy, span) = (busy as f64 * ms, span as f64 * ms);
                let complete = columns.filter(|_| wait.from_previous);
                crate::diag::hitch_window::measured(frame, busy, complete);
                crate::diag::frame_file::card_time(frame, Some(busy), columns);
                window.measured(busy, span);
                second.0[0] += busy;
                second.0[1] += span;
                second.1 += 1;
            }
            FrameResult::Missed { frame } => {
                if let Some(meter) = overlap {
                    meter.finish(frame, false);
                }
                load_stall::card(frame, ended, || None);
                crate::diag::frame_file::card_time(frame, None, None);
                second.2 += 1;
            }
        });
        if let Some(mean) = state.window.frame(std::time::Instant::now()) {
            crate::overlay::perf::card(mean);
        }
        drop(held);
        load_stall::report(false);
        Some(ended)
    }
}

pub(super) fn line() {
    let Some(Some(timing)) = TIMING.get() else {
        return;
    };
    let (totals, overlap, ([busy, span], measured, missed)) = {
        let mut held = lock(timing);
        let wait = held.split.as_mut().and_then(|split| split.totals.line(std::time::Instant::now()));
        let frequency = held.frequency;
        let overlap = held.overlap.as_mut().map(|meter| meter.line(frequency));
        (wait, overlap, std::mem::replace(&mut held.second, ([0.0; 2], 0, 0)))
    };
    if let Some(line) = overlap {
        tracing::info!(target: "kelvaroq_gpu::host", "{line}");
    }
    if let Some(wait) = totals {
        tracing::info!(target: "kelvaroq_gpu::host", "{wait}");
    }
    let n = f64::from(measured);
    let (busy, span) = if measured > 0 {
        (format!("{:.1}", busy / n), format!("{:.1}", span / n))
    } else {
        ("-".to_owned(), "-".to_owned())
    };
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "the card's time per frame by its timestamps: {busy} ms busy, {span} ms from the first list to the last; \
         {measured} frames measured, {missed} not (the title's lists and the layer's own on the host queues; frame \
         generation's and the copy queue's not counted)",
    );
}
