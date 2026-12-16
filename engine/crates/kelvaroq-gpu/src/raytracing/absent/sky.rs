// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) const LATITUDE_DEG: f32 = 20.0;

const TILT_DEG: f32 = 23.44;

const SOLAR_NOON: f32 = 12.0;

pub(crate) const DAY_HEIGHT_DEG: f32 = 25.0;

pub(crate) const NIGHT_HEIGHT_DEG: f32 = -10.0;

pub(crate) const SMOOTHING_SECONDS: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TitleTime {
    pub(crate) day: u32,
    pub(crate) hours: f32,
}

const DAYS_BEFORE: [u32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];

pub(crate) fn title_time(clock: &[u8; 32]) -> Option<TitleTime> {
    let field = |at: usize| {
        let mut word = [0u8; 4];
        word.copy_from_slice(&clock[at..at + 4]);
        i32::from_le_bytes(word)
    };
    let (day, month, year) = (field(0x4), field(0x8), field(0xC));
    let (hours, minutes, seconds) = (field(0x10), field(0x14), field(0x18));
    if !(1..=31).contains(&day)
        || !(0..=11).contains(&month)
        || !(0..=23).contains(&hours)
        || !(0..=59).contains(&minutes)
        || !(0..=59).contains(&seconds)
    {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month = month as usize;
    let day = DAYS_BEFORE[month] + day as u32 - 1 + u32::from(leap && month > 1);
    Some(TitleTime {
        day,
        hours: hours as f32 + minutes as f32 / 60.0 + seconds as f32 / 3600.0,
    })
}

pub(crate) fn sun_height(t: TitleTime) -> f32 {
    let turn = std::f32::consts::TAU;
    let declination = -TILT_DEG.to_radians() * (turn * (t.day as f32 + 10.0) / 365.0).cos();
    let hour_angle = (t.hours - SOLAR_NOON) * turn / 24.0;
    let latitude = LATITUDE_DEG.to_radians();
    latitude.sin() * declination.sin() + latitude.cos() * declination.cos() * hour_angle.cos()
}

pub(crate) fn daylight(sin_height: f32) -> f32 {
    if !sin_height.is_finite() {
        return 1.0;
    }
    let night = NIGHT_HEIGHT_DEG.to_radians().sin();
    let day = DAY_HEIGHT_DEG.to_radians().sin();
    let t = ((sin_height - night) / (day - night)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
pub(crate) fn share_at(t: TitleTime) -> f32 {
    daylight(sun_height(t))
}

pub(crate) fn smoothed(previous: Option<(f32, f64)>, target: f32, now: f64) -> f32 {
    if !target.is_finite() {
        return previous.map_or(1.0, |(value, _)| value);
    }
    let target = target.clamp(0.0, 1.0);
    let Some((value, at)) = previous else {
        return target;
    };
    let elapsed = if now.is_finite() && at.is_finite() {
        (now - at).max(0.0)
    } else {
        0.0
    };
    let kept = (-elapsed / SMOOTHING_SECONDS).exp() as f32;
    (target + (value.clamp(0.0, 1.0) - target) * kept).clamp(0.0, 1.0)
}

pub(crate) fn sky_on(value: Option<&str>) -> bool {
    !value
        .map(str::trim)
        .is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off"))
}
