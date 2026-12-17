// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::translator::Translator;
use crate::host::vendor_profile::{self, Lever};
use kelvaroq_shader::emit::AmdProfile;
use std::sync::OnceLock;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Options {
    roots: bool,
    guard: bool,
    skip_walk: bool,
}

static OPTIONS: OnceLock<Options> = OnceLock::new();

pub(crate) fn configure(vendor: u32, device: u32) {
    let (profile, options) = select(vendor, device, |name| std::env::var(name).ok());
    kelvaroq_shader::emit::set_amd_profile(profile);
    let _ = OPTIONS.set(options);
}

fn select(
    vendor: u32,
    device: u32,
    value: impl Fn(&str) -> Option<String>,
) -> (AmdProfile, Options) {
    let enabled = |lever: Lever| {
        vendor_profile::state(lever, value(lever.switch()).as_deref(), vendor) == Some(true)
    };
    let profile = AmdProfile::select(
        vendor,
        device,
        enabled(Lever::AmdHeapFirst),
        enabled(Lever::AmdKillExit),
        enabled(Lever::AmdUavCoherence),
    );
    let affected = AmdProfile::select(vendor, device, true, true, true).key() != 0;
    let options = Options {
        roots: affected && enabled(Lever::AmdRoots),
        guard: affected && enabled(Lever::AmdCompilerGuard),
        skip_walk: affected && enabled(Lever::AmdSkipUnbuilt),
    };
    (profile, options)
}

pub(super) fn roots() -> bool {
    OPTIONS.get().is_some_and(|o| o.roots)
}

pub(super) fn guard() -> bool {
    OPTIONS.get().is_some_and(|o| o.guard)
}

pub(crate) fn skip_walk() -> bool {
    OPTIONS.get().is_some_and(|o| o.skip_walk)
}

fn dialect(t: Translator, p: AmdProfile) -> u8 {
    if t == Translator::Current { p.key() } else { 0 }
}

pub(super) fn rules(t: Translator, p: AmdProfile, base: [u8; 32]) -> [u8; 32] {
    let key = dialect(t, p);
    if key == 0 {
        return base;
    }
    let mut h = blake3::Hasher::new();
    h.update(b"AMD DXIL");
    h.update(kelvaroq_shader::emit::amd_sources());
    h.update(&[key]);
    h.update(&base);
    *h.finalize().as_bytes()
}

pub(super) fn feed_context(h: &mut blake3::Hasher, t: Translator) {
    let key = dialect(t, kelvaroq_shader::emit::amd_profile());
    if key != 0 || roots() {
        h.update(b"AMD PSO");
        h.update(&[key, u8::from(roots())]);
        if key != 0 {
            h.update(kelvaroq_shader::emit::amd_sources());
        }
        if roots() {
            const HOST: [u8; 32] = include!(concat!(env!("OUT_DIR"), "/amd_host.rs"));
            h.update(&HOST);
        }
    }
}
