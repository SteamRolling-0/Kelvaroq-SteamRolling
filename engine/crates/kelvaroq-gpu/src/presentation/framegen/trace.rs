// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use super::{automatic, dlssfg, hudless};

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_FG_TRACE").is_ok_and(|v| v.trim() == "1"))
}

struct Timing {
    frame: u64,
    start: Instant,
    interval_us: Option<u64>,
    size: [u32; 2],
    format: i32,
    overlays: usize,
    suspended: Option<automatic::Reason>,
    requested: bool,
}

pub(crate) struct Frame {
    pub(crate) read_now: bool,
    log: Option<(Timing, Details)>,
}

#[derive(Default)]
pub(crate) struct Details {
    pub(crate) resized: bool,
    pub(crate) route: &'static str,
    pub(crate) decision: &'static str,
    pub(crate) render: Option<[u32; 2]>,
    pub(crate) reset: Option<bool>,
    pub(crate) hudless: bool,
    pub(crate) scene_allocations: u32,
    pub(crate) overlay_allocations: u32,
    pub(crate) provider: Option<(i64, u32)>,
}

impl Frame {
    pub(crate) fn begin(frame: u64, size: [u32; 2], format: i32, overlays: usize) -> Self {
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        let timing = enabled().then(|| {
            let start = Instant::now();
            let last = LAST
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .replace(start);
            Timing {
                frame,
                start,
                interval_us: last.map(|t| start.saturating_duration_since(t).as_micros() as u64),
                size,
                format,
                overlays,
                suspended: automatic::suspension(),
                requested: dlssfg::requested(),
            }
        });
        Self {
            read_now: false,
            log: timing.map(|t| {
                (
                    t,
                    Details {
                        route: "none",
                        decision: "bypass",
                        ..Details::default()
                    },
                )
            }),
        }
    }

    #[inline]
    pub(crate) fn note(&mut self, write: impl FnOnce(&mut Details)) {
        if let Some((_, details)) = &mut self.log {
            write(details);
        }
    }

    pub(super) fn proxy(
        &mut self,
        route: &'static str,
        taken: &Result<dlssfg::Handed, dlssfg::NoFrame>,
    ) {
        let read_now = self.read_now;
        self.note(|details| details.proxy(route, taken, read_now));
    }
}

impl Details {
    pub(super) fn proxy(
        &mut self,
        route: &'static str,
        taken: &Result<dlssfg::Handed, dlssfg::NoFrame>,
        read_now: bool,
    ) {
        self.route = route;
        self.decision = match taken {
            Err(dlssfg::NoFrame::Inputs) => "no_dispatch",
            Err(dlssfg::NoFrame::Camera) => "camera",
            Ok(f) => {
                self.render = Some(f.depth_size);
                self.reset = Some(f.reset);
                if read_now { "readback" } else { "inputs" }
            }
        };
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        let Some((t, details)) = &self.log else {
            return;
        };
        tracing::info!(
            frame = t.frame,
            interval_us = t.interval_us,
            host_present_us = t.start.elapsed().as_micros() as u64,
            requested = t.requested,
            suspension = t.suspended.map_or("none", automatic::Reason::word),
            route = details.route,
            decision = details.decision,
            each = dlssfg::generated_each(),
            reset = details.reset,
            render = ?details.render,
            size = ?t.size,
            format = t.format,
            overlays = t.overlays,
            resized = details.resized,
            readback = self.read_now,
            hudless = details.hudless,
            scene_allocations = details.scene_allocations,
            overlay_allocations = details.overlay_allocations,
            held_since_report = hudless::held_count(),
            provider_status = details.provider.map(|p| p.0),
            provider_pictures = details.provider.map(|p| p.1),
            "frame generation decision"
        );
    }
}
