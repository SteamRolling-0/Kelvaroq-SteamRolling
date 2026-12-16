// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(super) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_LANE_NUMBER.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("KELVAROQ_WAVE32_LANE_NUMBER").is_none_or(|v| v.to_str().map(str::trim) != Some("0"))
    })
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_LANE_NUMBER: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}
