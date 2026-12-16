// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::time::{Duration, Instant};

mod detail;
pub(crate) use detail::enabled;

const EVERY: Duration = Duration::from_secs(60);

struct Clock {
    started: Option<Instant>,
    last: Option<Instant>,
    minute: u64,
    sample: u64,
    heaps_then: [u64; 2],
    frames: u64,
    seconds: f64,
    slowest: f64,
}

static CLOCK: Mutex<Clock> = Mutex::new(Clock {
    started: None,
    last: None,
    minute: 0,
    sample: 0,
    heaps_then: [0; 2],
    frames: 0,
    seconds: 0.0,
    slowest: 0.0,
});

pub(crate) fn second(frames: u32, elapsed: Duration) {
    super::guest_waits::tick(elapsed);
    let mut c = CLOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = Instant::now();
    let started = *c.started.get_or_insert(now);
    c.frames += u64::from(frames);
    c.seconds += elapsed.as_secs_f64();
    if frames > 0 {
        c.slowest = c.slowest.max(elapsed.as_secs_f64() / f64::from(frames));
    }
    let age = now.duration_since(started);
    let sample = enabled() && detail::due(&mut c.sample, age);
    minute(c, started, now);
    if sample {
        detail::line(age);
    }
}

fn minute(mut c: std::sync::MutexGuard<'_, Clock>, started: Instant, now: Instant) {
    if now.duration_since(c.last.unwrap_or(started)) < EVERY {
        return;
    }
    c.last = Some(now);
    c.minute += 1;
    let minute = c.minute;
    let hours = now.duration_since(started).as_secs_f64() / 3600.0;
    let totals = crate::memory::card_budget::totals();
    let heaps_now = [totals[crate::memory::card_budget::OWN_HEAP], totals[crate::memory::card_budget::PAST_TARGET]];
    let heaps_minute = [heaps_now[0].saturating_sub(c.heaps_then[0]), heaps_now[1].saturating_sub(c.heaps_then[1])];
    c.heaps_then = heaps_now;
    let pace = [c.frames as f64, c.seconds, c.slowest];
    (c.frames, c.seconds, c.slowest) = (0, 0.0, 0.0);
    drop(c);
    line(minute, hours, heaps_minute, pace);
    crate::submission::descriptor::stage::sweep_line();
    crate::host::list_resets_line(pace[0]);
}

fn process_memory() -> [u64; 2] {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    [c.PagefileUsage as u64, c.WorkingSetSize as u64]
}

fn line(minute: u64, hours: f64, heaps_minute: [u64; 2], [frames, seconds, slowest]: [f64; 3]) {
    let mb = |b: u64| b >> 20;
    let frame_ms = if frames > 0.0 { seconds * 1e3 / frames } else { 0.0 };
    let [private, working] = process_memory();
    let v = crate::submission::descriptor::view_census();
    let alive: u64 = v.by_kind.iter().sum();
    let kinds = ["of resources", "placed", "constant", "samplers", "of nothing"];
    let by_kind = kinds
        .iter()
        .zip(v.by_kind)
        .map(|(name, n)| format!("{name} {n} ({} MB)", mb(n * v.entry_bytes)))
        .collect::<Vec<_>>()
        .join(", ");
    let cap = v.cap.map_or("kept for the run".to_owned(), |cap| format!("cap {cap}"));
    let ([pages, placed_pages], page) = crate::submission::descriptor::stage::table_pages();
    let pages_mb = mb((pages + placed_pages) as u64 * page as u64);
    let [room, lists_let_go, room_let_go] = crate::submission::draw::list_room();
    let [spare, idle] = crate::submission::list::spare_counts();
    let runs = crate::memory::by_address::heap_runs();
    let picks = match crate::submission::draw::picks_census() {
        Some([heaps, slots, copies]) => format!("picks of {heaps} heaps ({slots} slots, {copies} copies held)"),
        None => "picks (a pass holds them)".to_owned(),
    };
    let textures = match (crate::textures::heap::blocks(), crate::textures::heap::bytes()) {
        (Some([count, pooled, _]), Some([bytes, taken])) => {
            let free = bytes.saturating_sub(taken);
            format!(
                "{count} of {} MB ({} MB), {} MB of heaps of which {} MB taken, free space {} MB ({:.0}%)",
                mb(crate::textures::heap::block()),
                mb(pooled),
                mb(bytes),
                mb(taken),
                mb(free),
                if bytes > 0 { free as f64 * 100.0 / bytes as f64 } else { 0.0 },
            )
        }
        _ => "none yet".to_owned(),
    };
    tracing::info!(
        "long session: minute {minute} ({hours:.2} h): {frames:.0} frames, {frame_ms:.1} ms a frame, the slowest second \
         {:.1} ms; private {} MB, working set {} MB; views: {alive} alive in a table of {} entries ({} free) {} MB, by \
         kind: {by_kind}; ownerless {} (the most {}; {cap}), {} made, {} let go by age, {} spared for a read, since the \
         start; shapes of placed views {} of {} ({} MB); placed views with filler words {} of {} seen ({}); staged \
         views' pages {pages} and {placed_pages} ({pages_mb} MB); list states: {spare} spare, {idle} idle host lists; \
         their table lists' room {} MB, {lists_let_go} lists let theirs go ({} MB) since the start; caches by heap: \
         {runs} runs of the memory by address, {picks}, {} forgotten with their heap since the start; the heaps' \
         published lists kept {} ({} KB); the streamed textures' heaps: {textures}; in the minute {} heaps of their \
         own, {} made past the target",
        slowest * 1e3,
        mb(private),
        mb(working),
        v.entries,
        v.free,
        mb(v.table_bytes),
        v.ownerless,
        v.ownerless_most,
        v.ownerless_made,
        v.aged,
        v.spared,
        v.shapes,
        v.shapes_most,
        mb(v.shape_bytes),
        v.placed_filler,
        v.placed_seen,
        if v.filler_cleared { "cleared" } else { "kept" },
        mb(room),
        mb(room_let_go),
        v.heap_caches_purged,
        v.heap_lists[0],
        v.heap_lists[1] >> 10,
        heaps_minute[0],
        heaps_minute[1],
    );
}
