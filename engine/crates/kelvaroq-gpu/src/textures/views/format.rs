// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(feature = "diagnostics")]
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::ID3D12Device10;

const CAST_PAIRS: [(u32, u32); 1] = [(42, 67)];

pub(crate) fn casting() -> Option<&'static ID3D12Device10> {
    static SAID: std::sync::Once = std::sync::Once::new();
    let host = crate::host::host()?;
    let (device, relaxed, device10) = host.format_casting();
    SAID.call_once(|| {
        tracing::info!(
            relaxed_format_casting = relaxed,
            device10,
            "format views: a texture shaders write in a format the pair table casts is made castable to the format it \
             is read in, and the views placed at its memory in that format are views of it (without the host's \
             answer: copied into a texture of their own)"
        );
    });
    device
}

pub(crate) fn pair(written: u32, read: u32) -> bool {
    CAST_PAIRS.contains(&(written, read))
}

pub(crate) fn casts_for(format: u32, flags: u32, samples: u32, title: &[u32]) -> Vec<u32> {
    const DEPTH_FLAG: u32 = 0x2;
    const UNORDERED_FLAG: u32 = 0x4;
    let mut casts: Vec<u32> = if flags & UNORDERED_FLAG != 0 && flags & DEPTH_FLAG == 0 && samples <= 1 {
        CAST_PAIRS.iter().filter(|c| c.0 == format).map(|c| c.1).collect()
    } else {
        Vec::new()
    };
    for f in title.iter().map(|&f| crate::textures::resource::pc_format(f)) {
        if f != 0 && f != format && !casts.contains(&f) {
            casts.push(f);
        }
    }
    casts
}

#[derive(Clone, Copy)]
pub(crate) enum N {
    Made,
    Alive,
    AliveBytes,
    AliveViewed,
    NoCap,
    Failed,
    Views,
    LeftShape,
    LeftNotCastable,
    Copies,
    #[cfg(feature = "diagnostics")]
    Both,
    OtherFamily,
    #[cfg(feature = "diagnostics")]
    SameFamilyOther,
    TitleLists,
}
const COUNTER_SLOTS: usize = 14;
static COUNTERS: [AtomicU64; COUNTER_SLOTS] = [const { AtomicU64::new(0) }; COUNTER_SLOTS];

pub(crate) fn add(n: N, by: u64) {
    COUNTERS[n as usize].fetch_add(by, Relaxed);
}

pub(crate) fn sub(n: N, by: u64) {
    COUNTERS[n as usize].fetch_sub(by, Relaxed);
}

#[cfg(feature = "diagnostics")]
static BOTH_WAYS_PROGRAMS: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());

#[cfg(feature = "diagnostics")]
static SAME_FAMILY_PAIRS: Mutex<Vec<((u32, u32), u64)>> = Mutex::new(Vec::new());

#[cfg(feature = "diagnostics")]
pub(crate) fn both_ways(name: &str) {
    add(N::Both, 1);
    let mut both = BOTH_WAYS_PROGRAMS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = both.iter_mut().find(|e| e.0 == name) {
        e.1 += 1;
    } else if both.len() < 16 {
        both.push((name.to_owned(), 1));
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn same_family(own: u32, view: u32) {
    let mut same = SAME_FAMILY_PAIRS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = same.iter_mut().find(|e| e.0 == (own, view)) {
        e.1 += 1;
    } else if same.len() < 16 {
        same.push(((own, view), 1));
    } else {
        add(N::SameFamilyOther, 1);
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    let c: [u64; COUNTER_SLOTS] = std::array::from_fn(|i| COUNTERS[i].load(Relaxed));
    let per_frame = |n: N| COUNTERS[n as usize].swap(0, Relaxed) as f64 / frames.max(1.0);
    let (copies, both) = (per_frame(N::Copies), per_frame(N::Both));
    let programs: Vec<String> = BOTH_WAYS_PROGRAMS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(name, n)| format!("{name} ({n})"))
        .collect();
    let same: Vec<String> = SAME_FAMILY_PAIRS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|((own, view), n)| format!("{own}->{view} ({n})"))
        .collect();
    let at = |n: N| c[n as usize];
    tracing::debug!(
        "  format views: castable host textures made {}, alive {} ({:.1} MB), alive with a cast view {}; made \
         not castable: no host answer {}, creation failed {}; cast views made {}; left to the copy: shape {}, not \
         castable {}; per frame: alias copies {:.1}, commands writing a texture and reading its cast view \
         {:.1} (since the start, by program: {}); views of another family refused {}; same-family views given the \
         texture's format, by pair (texture->view): {}, other pairs {}; title castable lists {}",
        at(N::Made),
        at(N::Alive),
        at(N::AliveBytes) as f64 / 1e6,
        at(N::AliveViewed),
        at(N::NoCap),
        at(N::Failed),
        at(N::Views),
        at(N::LeftShape),
        at(N::LeftNotCastable),
        copies,
        both,
        if programs.is_empty() { "none".into() } else { programs.join(", ") },
        at(N::OtherFamily),
        if same.is_empty() { "none".into() } else { same.join(", ") },
        at(N::SameFamilyOther),
        at(N::TitleLists),
    );
}
