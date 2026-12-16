// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use super::budget::{BUDGET_SPENT, CLAMP_NOTES, MESH_GROUPS};
use super::card_copies::CARD_PASSES;
use super::clock::card_clock_line;
use super::copy_queue::{copy_line, submission_line};
use super::deferred::PREPARING;
use super::flights::late_line;
use super::present::presents_ahead_line;
use super::submit::{COPY_BACK, STARTED, SUBMISSION_US};

struct Plots {
    at: Option<std::time::Instant>,
    last: [u64; PLOTTED],
}

const PLOTTED: usize = 17;
const TAKEN_EACH_SECOND: [usize; 7] = [2, 4, 5, 6, 7, 8, 9];
#[cfg(feature = "diagnostics")]
const TAKEN_BY_LINES: [usize; 7] = [10, 11, 12, 13, 14, 15, 16];

impl Plots {
    fn new() -> Plots {
        Plots { at: None, last: Plots::read() }
    }

    fn read() -> [u64; PLOTTED] {
        let mut v = [0; PLOTTED];
        if !kelvaroq_tracy::ON {
            return v;
        }
        v[0] = crate::submission::draw::drawn();
        v[1] = crate::submission::draw::dispatched();
        v[2] = crate::submission::draw::dropped_now();
        v[3] = STARTED.load(Ordering::Relaxed);
        v[4] = SUBMISSION_US[0].load(Ordering::Relaxed);
        v[5] = SUBMISSION_US[1].load(Ordering::Relaxed);
        for i in 0..2 {
            v[6 + i] = PREPARING[i].load(Ordering::Relaxed);
        }
        v[8] = COPY_BACK[0].load(Ordering::Relaxed);
        v[9] = COPY_BACK[1].load(Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        {
            use crate::diag::copy_counts::{C, read_counter};
            for (i, c) in [C::Copies, C::CopyBytes, C::Refreshes, C::RefreshBytes, C::RecordCalls, C::RecordNs, C::WatchUs]
                .into_iter()
                .enumerate()
            {
                v[10 + i] = read_counter(c);
            }
        }
        v
    }

    fn frame(&mut self) {
        if !kelvaroq_tracy::ON {
            return;
        }
        let now = Plots::read();
        let d: [f64; PLOTTED] = std::array::from_fn(|i| now[i].saturating_sub(self.last[i]) as f64);
        self.last = now;
        let at = std::time::Instant::now();
        if let Some(before) = self.at.replace(at) {
            kelvaroq_tracy::plot!("frame ms", (at - before).as_secs_f64() * 1e3);
        }
        kelvaroq_tracy::plot!("draws", d[0]);
        kelvaroq_tracy::plot!("dispatches", d[1]);
        kelvaroq_tracy::plot!("draws dropped", d[2]);
        kelvaroq_tracy::plot!("pipelines being made", crate::pipeline::making() as f64);
        kelvaroq_tracy::plot!("submissions", d[3]);
        kelvaroq_tracy::plot!("submissions: preparing ms", d[4] / 1e3);
        kelvaroq_tracy::plot!("submissions: waiting for the card ms", d[5] / 1e3);
        kelvaroq_tracy::plot!("copies ms", d[6] / 1e3);
        kelvaroq_tracy::plot!("copies MB", d[7] / 1e6);
        kelvaroq_tracy::plot!("copying back ms", d[8] / 1e3);
        kelvaroq_tracy::plot!("copying back MB", d[9] / 1e6);
        #[cfg(feature = "diagnostics")]
        {
            kelvaroq_tracy::plot!("title copies", d[10]);
            kelvaroq_tracy::plot!("title copies MB", d[11] / 1e6);
            kelvaroq_tracy::plot!("refreshes", d[12]);
            kelvaroq_tracy::plot!("refreshes MB", d[13] / 1e6);
            kelvaroq_tracy::plot!("list calls", d[14]);
            kelvaroq_tracy::plot!("list calls ms", d[15] / 1e6);
            kelvaroq_tracy::plot!("write-watch askings ms", d[16] / 1e3);
        }
    }

    fn taken(&mut self, which: &[usize]) {
        for &i in which {
            self.last[i] = 0;
        }
    }
}

pub(super) struct Meter {
    since: std::time::Instant,
    frames: u32,
    #[cfg(feature = "diagnostics")]
    copy_stats_frames: u64,
    drawn: u64,
    logged: std::time::Instant,
    presented: Option<std::time::Instant>,
    intervals: Vec<u32>,
    plots: Plots,
    reading: Option<CpuReading>,
    gap_said: Option<std::time::Instant>,
}

const LONG_GAP: std::time::Duration = std::time::Duration::from_secs(1);
const GAP_SAID_EVERY: std::time::Duration = std::time::Duration::from_secs(5);
const READING_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

fn gap_is_said(gap: std::time::Duration, since: Option<std::time::Duration>) -> bool {
    gap > LONG_GAP && since.is_none_or(|since| since >= GAP_SAID_EVERY)
}

static FRAME_THREADS: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

pub(super) fn note_frame_thread() {
    use windows_sys::Win32::System::Threading::{GetCurrentThreadId, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
    let handle = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, GetCurrentThreadId()) };
    if !handle.is_null() {
        FRAME_THREADS.lock().unwrap_or_else(|e| e.into_inner()).push(handle as usize);
    }
}

#[derive(Clone, Copy)]
struct CpuReading {
    at: std::time::Instant,
    frame_threads: u64,
    process: u64,
    threads: usize,
}

impl CpuReading {
    fn now() -> CpuReading {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetThreadTimes};
        let ticks = |f: &FILETIME| u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime);
        let (mut made, mut ended, mut kernel, mut user) =
            (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let threads = FRAME_THREADS.lock().unwrap_or_else(|e| e.into_inner());
        let mut frame_threads = 0;
        for &thread in threads.iter() {
            if unsafe { GetThreadTimes(thread as _, &mut made, &mut ended, &mut kernel, &mut user) } != 0 {
                frame_threads += ticks(&kernel) + ticks(&user);
            }
        }
        let process = if unsafe { GetProcessTimes(GetCurrentProcess(), &mut made, &mut ended, &mut kernel, &mut user) } != 0 {
            ticks(&kernel) + ticks(&user)
        } else {
            0
        };
        CpuReading { at: std::time::Instant::now(), frame_threads, process, threads: threads.len() }
    }
}

fn harness_memory_line() {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    unsafe { GlobalMemoryStatusEx(&mut m) };
    let card = host().and_then(Host::video_memory).unwrap_or_default();
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "memory census: private_mb={} working_set_mb={} sys_available_mb={} card_budget_mib={} card_used_mib={} \
         shared_budget_mib={} shared_used_mib={}",
        c.PagefileUsage >> 20,
        c.WorkingSetSize >> 20,
        m.ullAvailPhys >> 20,
        card[0] >> 20,
        card[1] >> 20,
        card[2] >> 20,
        card[3] >> 20,
    );
    static CENSUSES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if CENSUSES.fetch_add(1, std::sync::atomic::Ordering::Relaxed).is_multiple_of(6) {
        crate::memory::commit::line(card);
    }
}

impl Meter {
    pub(super) fn new() -> Self {
        let now = std::time::Instant::now();
        Meter {
            since: now,
            frames: 0,
            #[cfg(feature = "diagnostics")]
            copy_stats_frames: 0,
            drawn: crate::submission::draw::drawn(),
            logged: now,
            presented: None,
            intervals: Vec::new(),
            plots: Plots::new(),
            reading: None,
            gap_said: None,
        }
    }

    fn long_gap(&mut self, gap: std::time::Duration, now: std::time::Instant) {
        if !gap_is_said(gap, self.gap_said.map(|at| now.duration_since(at))) {
            return;
        }
        self.gap_said = Some(now);
        let Some(before) = self.reading else {
            tracing::warn!(
                target: "kelvaroq_gpu::host",
                "present gap: {:.2} s between two of the title's presents (said at most every 5 s)",
                gap.as_secs_f64()
            );
            return;
        };
        let after = CpuReading::now();
        let over = after.at.duration_since(before.at).as_secs_f64().max(1e-3);
        let ms = |a: u64, b: u64| a.saturating_sub(b) as f64 / 1e4;
        let process_ms = ms(after.process, before.process);
        tracing::warn!(
            target: "kelvaroq_gpu::host",
            "present gap: {:.2} s between two of the title's presents; over the {over:.2} s from a reading just before it, \
             the layer's {} frame threads ran {:.0} ms on the processors, the whole process {process_ms:.0} ms \
             ({:.1} processors busy on average) (said at most every 5 s)",
            gap.as_secs_f64(),
            after.threads,
            ms(after.frame_threads, before.frame_threads),
            process_ms / 1e3 / over,
        );
    }

    fn intervals_line(&mut self) {
        let mut times = std::mem::take(&mut self.intervals);
        if times.len() >= 2 {
            let mut steps: Vec<u32> = times.windows(2).map(|w| w[0].abs_diff(w[1])).collect();
            times.sort_unstable();
            steps.sort_unstable();
            let at = |sorted: &[u32], share: f64| {
                f64::from(sorted[((sorted.len() - 1) as f64 * share).round() as usize]) / 1e3
            };
            tracing::info!(
                target: "kelvaroq_gpu::host",
                "times between presents over {} frames: shortest {:.1} ms, median {:.1}, 95th percentile {:.1}, 99th \
                 {:.1}, longest {:.1}; change from one to the next: median {:.1} ms, 95th percentile {:.1}, largest {:.1}",
                times.len(),
                at(&times, 0.0),
                at(&times, 0.5),
                at(&times, 0.95),
                at(&times, 0.99),
                at(&times, 1.0),
                at(&steps, 0.5),
                at(&steps, 0.95),
                at(&steps, 1.0),
            );
        }
        times.clear();
        self.intervals = times;
    }

    pub(super) fn frame(&mut self, timed: Option<u64>) {
        let now = std::time::Instant::now();
        if let Some(before) = self.presented.replace(now) {
            let us = (now - before).as_micros().min(u128::from(u32::MAX)) as u32;
            self.intervals.push(us);
            crate::presentation::framegen::segment::frame(us);
            self.long_gap(now - before, now);
        }
        if self.reading.is_none_or(|r| now.duration_since(r.at) >= READING_EVERY) {
            self.reading = Some(CpuReading::now());
        }
        #[cfg(feature = "diagnostics")]
        tracing::trace!(target: "kelvaroq_gpu::submission::frame", token = crate::submission::frame::current(), "present: counted");
        #[cfg(feature = "diagnostics")]
        crate::diag::copy_counts::count_presented_frame();
        self.frames += 1;
        crate::memory::census_paths::frame(now);
        #[cfg(feature = "diagnostics")]
        {
            self.copy_stats_frames += 1;
        }
        self.plots.frame();
        crate::overlay::perf::frame(timed);
        crate::diag::card_time::count_timed_frame();
        let elapsed = self.since.elapsed();
        if elapsed < std::time::Duration::from_secs(1) {
            return;
        }
        let _second = SecondWork(std::time::Instant::now());
        crate::diag::long_session::second(self.frames, elapsed);
        let drawn = crate::submission::draw::drawn();
        let frames = f64::from(self.frames);
        let fps = frames / elapsed.as_secs_f64();
        let ms = elapsed.as_secs_f64() * 1000.0 / frames;
        let draws = (drawn - self.drawn) as f64 / frames;
        (self.since, self.frames, self.drawn) = (std::time::Instant::now(), 0, drawn);
        crate::presentation::framegen::offer::second(fps, draws, elapsed.as_secs_f64());
        let [cpu, gpu] = [0, 1].map(|i| {
            SUBMISSION_US[i].swap(0, Ordering::Relaxed) as f64 / 1000.0 / frames
        });
        let [copy_ms, copy_mb] = [0, 1].map(|i| {
            let scale = if i % 2 == 0 { 1e3 } else { 1e6 };
            PREPARING[i].swap(0, Ordering::Relaxed) as f64 / scale / frames
        });
        let [back_ms, back_mb] = [0, 1].map(|i| {
            COPY_BACK[i].swap(0, Ordering::Relaxed) as f64 / [1e3, 1e6][i] / frames
        });
        let dropped = crate::submission::draw::take_dropped() as f64 / frames;
        self.plots.taken(&TAKEN_EACH_SECOND);
        let indirect = crate::submission::list::take_indirect() as f64 / frames;
        let mesh_largest = MESH_GROUPS[0].swap(0, Ordering::Relaxed);
        let mesh_groups = MESH_GROUPS[1].swap(0, Ordering::Relaxed) as f64 / frames;
        let [spent, full] = [0, 1].map(|i| BUDGET_SPENT[i].swap(0, Ordering::Relaxed));
        tracing::debug!(
            target: "kelvaroq_gpu::host",
            "indirect mesh dispatches: the largest group count asked for {mesh_largest} (run: at most 65535), {mesh_groups:.0} groups asked per frame \
             by records clamped for their own draw (alone or replayed); the most of a list's indirect budget one run spent {:.2}%, \
             {full} runs spent all of it (their later records ran empty)",
            spent as f64 * 100.0 / f64::from(1u32 << 27),
        );
        {
            let n = CLAMP_NOTES.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
            tracing::debug!(
                target: "kelvaroq_gpu::host",
                "indirect records the clamp bounded per frame: for their own execution {:.1}, the counts of {:.2} of them \
                 changed (bounds or budget)",
                n[1],
                n[0],
            );
        }
        {
            let r = crate::memory::shadow::RACE.each_ref().map(|r| r.swap(0, Ordering::Relaxed));
            tracing::debug!(
                target: "kelvaroq_gpu::host",
                "shader-written bytes at risk since the last line (each kind warned the first 8 times): declared ranges \
                 released while a flight in the air still declared them {} (diagnostics builds), released twice by one \
                 landing {}, snapshots given back with parts not yet taken {}, compares or merges that \
                 found no snapshot {}, merges left with title memory not there {}; snapshot parts taken {}; \
                 4 KiB pieces of our writes into title memory that failed {}",
                r[0],
                r[1],
                r[2],
                r[4],
                r[5],
                r[6],
                r[7],
            );
        }
        late_line(frames);
        super::list_census::second(frames);
        #[cfg(feature = "diagnostics")]
        crate::submission::queue::host_queues::line(frames);
        #[cfg(feature = "diagnostics")]
        crate::memory::safe_copy::steps_line(frames);
        #[cfg(feature = "diagnostics")]
        crate::submission::fills_at_close::line(frames);
        #[cfg(feature = "diagnostics")]
        crate::diag::heap_constants::log_heap_constant_checks(frames);
        #[cfg(feature = "diagnostics")]
        crate::diag::pass_recorder::line(frames);
        #[cfg(feature = "diagnostics")]
        crate::submission::descriptor::host::drawstat::line(frames);
        #[cfg(feature = "diagnostics")]
        crate::submission::descriptor::stage::line(frames);
        #[cfg(feature = "diagnostics")]
        crate::submission::list::dispatch_x_line(frames);
        #[cfg(feature = "diagnostics")]
        crate::diag::tan_pool::log_texture_rates(frames);
        #[cfg(feature = "diagnostics")]
        crate::diag::null_views::log_null_views(frames);
        crate::diag::ui_image::report();
        crate::overlay::perf::second(cpu, gpu, card_clock_line(frames, ms));
        crate::textures::events::retry::report();
        super::frame_time::line();
        super::create_times::line();
        crate::memory::host_pools::second();
        crate::submission::barriers::twin_scope::second();
        crate::memory::fed_heap::line(frames);
        copy_line(frames);
        submission_line(frames, cpu);
        crate::memory::fed_heap::coalesce::line(frames);
        crate::diag::lock_waits::line(frames);
        crate::submission::record_lean::line(frames);
        crate::host::fill_line();
        crate::submission::keep_contents::second();
        presents_ahead_line();
        crate::memory::shadow::back_line(frames);
        {
            let [passes, pieces, compares] = [0, 1, 2].map(|i| CARD_PASSES[i].swap(0, Ordering::Relaxed) as f64 / frames);
            if passes + compares > 0.0 {
                tracing::debug!(
                    target: "kelvaroq_gpu::host",
                    "our passes over copies in the card's memory per frame: {passes:.0} hash passes over {pieces:.0} pieces after \
                     ranges were sent up, {compares:.0} compare passes"
                );
            }
        }
        {
            #[cfg(feature = "diagnostics")]
            crate::textures::host_copies::unfed_line(frames);
            let [changes, waiting, under_way] = [0, 1, 2].map(|i| {
                crate::memory::watch::REMAPS[i].swap(0, Ordering::Relaxed) as f64 / [1.0, 1e3, 1e3][i] / frames
            });
            if changes > 0.0 {
                let [maps, mapped, unmaps, unmapped, cuts, again, faults, late, section, place, singly, joined] =
                    crate::memory::watch::VIEW_CALLS.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
                tracing::debug!(
                    target: "kelvaroq_gpu::host",
                    "changes of title memory's mapping per frame: {changes:.0}, {waiting:.1} ms of them waiting for reads in place, \
                     {under_way:.1} ms under way (each holds the bytes it changes); views mapped {maps:.1} showing {mapped:.1} \
                     pages, taken away {unmaps:.1} showing {unmapped:.1} pages, of them {cuts:.1} for a part only ({again:.1} \
                     pages mapped again) and {joined:.1} to be mapped again as part of a longer view; views that \
                     ended short of the pages asked for: {section:.1} at a page of another section, {place:.1} at a page not at the next place of the section, {singly:.1} pages \
                     mapped one by one over placeholders that would not join; title threads' faults in such a gap: \
                     {faults:.2} waited out, {late:.2} that found the address mapped again; views alive now {}",
                    crate::memory::watch::VIEWS_ALIVE.load(Ordering::Relaxed)
                );
            }
            crate::memory::pager::line(frames);
            crate::textures::mips::line(frames);
            crate::submission::slotfree::line(frames);
            #[cfg(feature = "diagnostics")]
            crate::diag::view_targets::log_stale_descriptors();
            #[cfg(feature = "diagnostics")]
            crate::diag::table_slots::log_material_tables(frames);
        }
        crate::submission::draw::heap_gate_line(frames);
        super::sends::prologue_line(frames);
        let picked = crate::submission::draw::HEAP_BUFFER_PASSES.swap(0, Ordering::Relaxed) as f64 / frames;
        let picked_ms =
            crate::submission::draw::HEAP_BUFFER_MICROS.swap(0, Ordering::Relaxed) as f64 / 1e3 / frames;
        let [picked_views, picked_copies] =
            [0, 1].map(|i| crate::submission::draw::HEAP_PASS_VIEWS[i].swap(0, Ordering::Relaxed) as f64 / frames);
        let [twin_to_depth, twin_to_colour] =
            [2, 3].map(|i| crate::textures::resource::TWINS[i].swap(0, Ordering::Relaxed) as f64 / frames);
        let planes = crate::textures::resource::PLANES[0].swap(0, Ordering::Relaxed) as f64 / frames;
        let card = crate::memory::shadow::card_stats();
        #[cfg(feature = "diagnostics")]
        let slow = crate::memory::watch::slow_asks();
        #[cfg(feature = "diagnostics")]
        let drops = crate::pipeline::take_drops();
        if self.logged.elapsed() < std::time::Duration::from_secs(5) {
            tracing::info!(
                target: "kelvaroq_gpu::host",
                "{fps:.1} fps, {ms:.1} ms/frame ({cpu:.1} ms preparing: copies {copy_ms:.1} ms {copy_mb:.1} MB; {gpu:.1} \
                 on the GPU; {back_ms:.1} copying back {back_mb:.1} MB), {draws:.0} draws/frame"
            );
        }
        if self.logged.elapsed() >= std::time::Duration::from_secs(5) {
            self.logged = std::time::Instant::now();
            harness_memory_line();
            crate::pipeline::first_draw_line();
            self.intervals_line();
            second_work_line();
            crate::presentation::keep_alive::line();
            super::present_queue::line();
            crate::presentation::reflex::line();
            crate::presentation::lead::line();
            crate::presentation::antilag::line();
            crate::presentation::framegen::streamline::line();
            crate::presentation::framegen::xefg::line();
            crate::presentation::framegen::fsrswap::line();
            crate::submission::draw::census::line();
            #[cfg(feature = "diagnostics")]
            crate::submission::descriptor::makings_line();
            #[cfg(feature = "diagnostics")]
            tracing::debug!(
                target: "kelvaroq_gpu::host",
                "write-watch askings of a millisecond or more: {:.1} a frame, {:.1} ms a frame; the longest asking {:.1} ms",
                slow[0] as f64 / frames,
                slow[1] as f64 / 1e3 / frames,
                slow[2] as f64 / 1e3
            );
            {
                use crate::memory::shadow::SMALL;
                let taken: [f64; 2] = std::array::from_fn(|i| SMALL[1 + i].swap(0, Ordering::Relaxed) as f64 / frames);
                let merge: [f64; 4] =
                    std::array::from_fn(|i| crate::memory::shadow::MERGE_SETTLES[i].swap(0, Ordering::Relaxed) as f64 / frames);
                tracing::debug!(
                    target: "kelvaroq_gpu::host",
                    "small title buffers' copies (under the least size of a copy in the card's memory) alive: {} in the \
                     PC's memory; per frame: {:.0} asked for in the card's memory, {:.0} in the PC's memory only; \
                     settles asked by the merge of title bytes under flights' writes, per frame, by why: not \
                     write-watched {:.2}, the journal could not say {:.2}, no snapshot {:.2}, too many changed runs for \
                     copies in the card's memory {:.2}",
                    SMALL[0].load(Ordering::Relaxed),
                    taken[0],
                    taken[1],
                    merge[0],
                    merge[1],
                    merge[2],
                    merge[3],
                );
            }
            {
                let per_frame = |i: usize| card[i] as f64 / frames;
                tracing::debug!(
                    target: "kelvaroq_gpu::host",
                    "host copies in the card's memory: {} copies {} MB, their bytes from before {} MB; per frame: \
                     {:.1} MB sent up in {:.0} ranges, {:.0} pieces compared on the card, {:.0} of them fetched \
                     ({:.1} MB) with {:.1} more waits for the card ({:.1} ms)",
                    card[7],
                    card[8] >> 20,
                    card[9] >> 20,
                    per_frame(0) / 1e6,
                    per_frame(1),
                    per_frame(2),
                    per_frame(3),
                    per_frame(4) / 1e6,
                    per_frame(5),
                    per_frame(6) / 1e3
                );
            }
            crate::diag::objects_made::log(frames);
            crate::submission::allocators::log(frames);
            {
                let why = [0, 1, 2, 3, 4].map(|i| crate::submission::draw::HEAP_PASS_WHY[i].swap(0, Ordering::Relaxed) as f64 / frames);
                let freed = [0, 1].map(|i| crate::submission::descriptor::host::FREED_SLOTS[i].swap(0, Ordering::Relaxed) as f64 / frames);
                #[cfg(feature = "diagnostics")]
                let sweep = {
                    let found = [0, 1, 2, 3, 4].map(|i| crate::submission::draw::HEAP_SWEEP_FOUND[i].load(Ordering::Relaxed));
                    format!(
                        "{:.0} as the sweep's share; slots the sweep found changed that none of those had named, so far: {} \
                         whose view had ended, {} whose memory has no copy any more, {} with a copy where there was none, {} \
                         with another copy, {} reading another range of the same copy",
                        why[4], found[0], found[1], found[2], found[3], found[4],
                    )
                };
                #[cfg(not(feature = "diagnostics"))]
                let sweep = "no sweep in this build";
                tracing::debug!(
                    target: "kelvaroq_gpu::host",
                    "buffer views picked by index, looked at per frame by what named them: {:.0} written, {:.0} whose \
                     view a release ended, {:.0} whose memory's host copies changed, {:.0} in a pass over all of them, \
                     {sweep}; view slots the title freed per frame: {:.0}, {:.0} of them holding a buffer view (named as \
                     written)",
                    why[0],
                    why[1],
                    why[2],
                    why[3],
                    freed[0],
                    freed[1],
                );
            }
            tracing::debug!(
                target: "kelvaroq_gpu::host",
                "heap buffer views picked by index per frame: {picked:.1} passes, {picked_ms:.1} ms, {picked_views:.0} \
                 buffer views looked at, {picked_copies:.0} host copies refreshed; texture slots written so far: {placed} \
                 placed, {objects} of objects; buffer views left null as the host would refuse them, so far: {refused}",
                placed = crate::submission::descriptor::host::PLACED_TEXTURE_SLOTS.load(Ordering::Relaxed),
                objects = crate::submission::descriptor::host::OBJECT_TEXTURE_SLOTS.load(Ordering::Relaxed),
                refused = crate::submission::descriptor::host::REFUSED_VIEWS.load(Ordering::Relaxed),
            );
            tracing::debug!(
                target: "kelvaroq_gpu::host",
                "depth textures with unordered access, so far: {du0} made, bound as depth {du1} times, cleared as depth \
                 {du2} times, unordered views refused {du3} times; depth twins: {} alive, {} depth textures left without \
                 one; per frame: twin copies {twin_to_depth:.1} into depth textures and {twin_to_colour:.1} into twins, \
                 depth planes drawn from their twins {planes:.1}; depth planes not given back to a twin, so far: {}",
                crate::textures::resource::TWINS[0].load(Ordering::Relaxed),
                crate::textures::resource::TWINS[1].load(Ordering::Relaxed),
                crate::textures::resource::PLANES[1].load(Ordering::Relaxed),
                du0 = crate::textures::resource::DEPTH_UNORDERED[0].load(Ordering::Relaxed),
                du1 = crate::textures::resource::DEPTH_UNORDERED[1].load(Ordering::Relaxed),
                du2 = crate::textures::resource::DEPTH_UNORDERED[2].load(Ordering::Relaxed),
                du3 = crate::textures::resource::DEPTH_UNORDERED[3].load(Ordering::Relaxed),
            );
            tracing::info!(
                target: "kelvaroq_gpu::host",
                "{fps:.1} fps, {ms:.1} ms/frame ({cpu:.1} ms preparing: copies {copy_ms:.1} ms {copy_mb:.1} MB; {gpu:.1} \
                 on the GPU; {back_ms:.1} copying back {back_mb:.1} MB), {draws:.0} draws/frame; dropped per frame: \
                 {dropped:.0} without a host pipeline ({making} being made), {indirect:.0} indirect executions",
                making = crate::pipeline::making(),
            );
            crate::diag::card_time::log_kind_sums();
            crate::diag::card_time::profile_report();
            crate::diag::translated_loops::caps();
            if let Some(report) = ON_EVERY_REPORT.get() {
                report();
            }
            #[cfg(feature = "diagnostics")]
            {
                crate::diag::copy_counts::log(std::mem::take(&mut self.copy_stats_frames) as f64);
                let reports = ON_REPORT.lock().unwrap_or_else(|e| e.into_inner()).clone();
                for report in reports {
                    report();
                }
                self.plots.taken(&TAKEN_BY_LINES);
                for (why, n) in drops.iter().take(40) {
                    tracing::debug!(
                        target: "kelvaroq_gpu::host",
                        "draws dropped without a host pipeline: {:.1} a frame, {why}",
                        *n as f64 / frames
                    );
                }
            }
        }
    }
}

static SECOND_WORK: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

struct SecondWork(std::time::Instant);

impl Drop for SecondWork {
    fn drop(&mut self) {
        let us = self.0.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
        SECOND_WORK[0].fetch_add(us, Ordering::Relaxed);
        SECOND_WORK[1].fetch_add(1, Ordering::Relaxed);
        SECOND_WORK[2].fetch_max(us, Ordering::Relaxed);
    }
}

fn second_work_figures([total, seconds, longest]: [u64; 3]) -> (u64, f64, f64) {
    (seconds, total as f64 / 1e3 / seconds.max(1) as f64, longest as f64 / 1e3)
}

fn second_work_line() {
    let taken = SECOND_WORK.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    let (seconds, mean, longest) = second_work_figures(taken);
    if seconds > 0 {
        tracing::info!(
            target: "kelvaroq_gpu::host",
            "the presenting thread's once-a-second work (the layer's lines and its looks at memory) over {seconds} \
             seconds: {mean:.2} ms on average, the longest {longest:.2} ms"
        );
    }
}
