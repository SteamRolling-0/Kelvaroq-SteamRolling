// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::{apu, audio, audio_endpoint, dsp, realtime, realtime_host, resident};

const EVERY: Duration = Duration::from_secs(30);

pub fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let spawned = std::thread::Builder::new()
            .name("kelvaroq audio health".into())
            .spawn(|| {
                let mut since = Instant::now();
                loop {
                    std::thread::sleep(EVERY);
                    let seconds = since.elapsed().as_secs_f64();
                    since = Instant::now();
                    line(seconds);
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("audio health: no line in this run ({e})");
        }
    });
}

fn line(seconds: f64) {
    let x = audio::take_stats();
    let d = dsp::take_stats();
    let o = apu::take_stats();
    let restarts = audio_endpoint::take_restarts();
    let fills = audio_endpoint::take_fills();
    if x.passes == 0
        && x.active == 0
        && d.blocks == 0
        && o.packets == 0
        && restarts == 0
        && fills.fills == 0
    {
        return;
    }
    let load = |ms: f64| format!("{:.1}%", ms / (seconds * 10.0));
    tracing::info!(
        seconds = seconds.round() as u64,
        voices = x.active,
        takes = x.takes,
        dry_takes = x.dry_takes,
        low_takes = x.low_takes,
        inputs_late = x.inputs_late,
        joins_resumed = x.joins_resumed,
        joins_cold = x.joins_cold,
        lead_ms = audio::lead_ms(),
        refilled_at_take = x.refilled_at_take,
        rings_left_empty = x.rings_left_empty,
        blocks = x.blocks,
        decode_load = %load(x.total_ms),
        worst_pass_ms = format_args!("{:.2}", x.worst_ms),
        dsp_streams = d.streams,
        dsp_blocks = d.blocks,
        dsp_load = %load(d.total_ms),
        dsp_worst_ms = format_args!("{:.3}", d.worst_ms),
        restarts,
        opus_packets = o.packets,
        opus_load = %load(o.total_ms),
        opus_worst_ms = format_args!("{:.3}", o.worst_ms),
        opus_offloaded = o.offloaded,
        opus_still_running = o.still_running,
        dsp_offloaded = d.offloaded,
        dsp_late = d.late,
        dsp_waited = d.waited,
        "audio health"
    );
    tracing::info!(
        "audio output: {}{}; {}",
        realtime::output_line(&fills, &realtime_host::status()),
        audio_endpoint::take_seen().words(),
        realtime_host::take_mixer()
    );
    tracing::info!("audio memory: {}", resident::words());
}
