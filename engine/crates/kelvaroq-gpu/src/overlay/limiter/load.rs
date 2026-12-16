// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::time::Instant;

use super::ROUND;

struct Readings {
    time: Option<(Instant, f32)>,
    sensor: Option<(Instant, u32)>,
}

static READINGS: Mutex<Readings> = Mutex::new(Readings {
    time: None,
    sensor: None,
});

pub(in crate::overlay) fn card(ms: Option<f32>) {
    if super::gpu_first() && (super::enabled() || super::measuring_run()) {
        READINGS.lock().unwrap_or_else(|e| e.into_inner()).time = ms.map(|v| (Instant::now(), v));
    }
}

pub(in crate::overlay) fn sensor(percent: Option<u32>) {
    if super::gpu_first() && (super::enabled() || super::measuring_run()) {
        READINGS.lock().unwrap_or_else(|e| e.into_inner()).sensor =
            percent.map(|v| (Instant::now(), v));
    }
}

pub(super) fn share(now: Instant, frame_ms: f32) -> Option<f32> {
    READINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .share(now, frame_ms)
}

impl Readings {
    fn share(&self, now: Instant, frame_ms: f32) -> Option<f32> {
        let fresh = |at| now.saturating_duration_since(at) < 2 * ROUND;
        if let Some((at, ms)) = self.time
            && fresh(at)
            && ms.is_finite()
            && ms > 0.0
        {
            return Some(ms / frame_ms);
        }
        self.sensor
            .filter(|&(at, percent)| fresh(at) && percent <= 100)
            .map(|(_, percent)| percent as f32 / 100.0)
    }
}
