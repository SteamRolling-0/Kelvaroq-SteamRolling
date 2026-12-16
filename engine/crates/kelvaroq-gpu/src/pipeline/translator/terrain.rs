// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Translator, current, next};
use std::panic::{UnwindSafe, catch_unwind, resume_unwind};
use std::sync::OnceLock;

const PRODUCERS: &[u64] = &[
    0x0cab_2df5_2637_00b8,
    0x1bc3_0d0e_a256_7f45,
    0x2910_93ba_fc87_37b0,
    0x45b3_0d12_7989_d5b6,
    0x4929_4915_0c83_ef8c,
    0x49fb_3780_1c72_7142,
    0x4a61_ecb2_d9d2_b19e,
    0x4f84_1264_02d1_c93f,
    0x56c0_a384_01e1_508f,
    0x5f2c_4cfa_8e5d_40d3,
    0x773a_fa98_1cc5_2a18,
    0x81fa_fbc3_c8d7_bb76,
    0x9181_6a72_91f9_f729,
    0xa677_9788_7582_45e1,
    0xaad8_a460_9fc0_a232,
    0xab7d_f883_c07b_9149,
    0xb36b_ceb4_2bc1_8359,
    0xbb59_2eba_b15e_2c4b,
    0xc7e8_d210_5d2a_5e58,
    0xc951_05cd_c67c_2fb3,
    0xd413_8679_ab98_6ea5,
    0xdcb7_b180_1047_743b,
    0xe73f_844e_996f_e0ac,
    0xf932_66e6_1e93_cce5,
];

const RULE: &[u8] = b"terrain producer EXECZ vote";

fn requested(value: Option<&str>, global: bool) -> bool {
    !global
        && !matches!(
            value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
            Some("0" | "off")
        )
}

pub(super) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        let on = requested(
            std::env::var("KELVAROQ_TERRAIN_EXECZ").ok().as_deref(),
            std::env::var_os("KELVAROQ_EXECZ_WAVE_SKIP").is_some(),
        );
        tracing::info!(
            on,
            "terrain producers: wave votes on by default (KELVAROQ_TERRAIN_EXECZ=0 turns it off)"
        );
        on
    })
}

pub(super) fn selected(container: &[u8]) -> bool {
    if !enabled() {
        return false;
    }
    producer(blake3::hash(container).as_bytes())
}

fn producer(digest: &[u8; 32]) -> bool {
    let hash = u64::from_be_bytes(digest[..8].try_into().expect("eight bytes"));
    PRODUCERS.binary_search(&hash).is_ok()
}

pub(super) fn rules(selected: bool, base: [u8; 32]) -> [u8; 32] {
    if !selected {
        return base;
    }
    let mut h = blake3::Hasher::new();
    h.update(RULE);
    h.update(&base);
    *h.finalize().as_bytes()
}

pub(in crate::pipeline) fn feed_context(h: &mut blake3::Hasher) {
    feed(h, enabled());
}

fn feed(h: &mut blake3::Hasher, active: bool) {
    if active {
        h.update(RULE);
        for hash in PRODUCERS {
            h.update(&hash.to_be_bytes());
        }
    }
}

pub(super) fn translate<T>(
    translator: Translator,
    selected: bool,
    f: impl FnOnce() -> T + UnwindSafe,
) -> T {
    if !selected {
        return f();
    }
    let run = || catch_unwind(f);
    let result = match translator {
        Translator::Current => current::wave_skip::with_mode(current::wave_skip::Mode::Auto, run),
        Translator::Next => next::wave_skip::with_mode(next::wave_skip::Mode::Auto, run),
    };
    match result {
        Ok(value) => value,
        Err(payload) => resume_unwind(payload),
    }
}
