// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::fops::Fops;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Taken {
    MaxMin = 0,
    Median = 1,
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_ASKED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(super) static COUNTS: std::cell::Cell<[u32; 2]> = const { std::cell::Cell::new([0; 2]) };
}

fn asked() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ASKED.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        parse(
            std::env::var("KELVAROQ_SHADER_NATIVE_FLOAT")
                .ok()
                .as_deref(),
        )
    })
}

pub(super) fn parse(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub(super) fn takes() -> bool {
    asked()
        && super::super::host_vendor() == super::super::Vendor::Nvidia
        && super::super::shader::fp32_ftz()
}

pub(super) fn note(_taken: Taken) {
    super::super::fired("NATIVE-FLOAT");
    #[cfg(test)]
    COUNTS.with(|c| {
        let mut n = c.get();
        n[_taken as usize] += 1;
        c.set(n);
    });
}

pub(super) fn med3<E: Fops>(e: &mut E, a: E::V, b: E::V, c: E::V) -> E::V {
    let ab = e.max_min(true, a, b);
    let ac = e.max_min(true, a, c);
    let bc = e.max_min(true, b, c);
    let least = e.max_min(false, ab, ac);
    e.max_min(false, least, bc)
}
