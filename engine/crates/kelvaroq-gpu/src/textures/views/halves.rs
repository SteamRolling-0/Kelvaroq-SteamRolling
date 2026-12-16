// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::submission::descriptor::View;

const DIMENSION_BUFFER: u32 = 1;

fn typed_buffer_format(view: &View) -> Option<u32> {
    match view {
        View::Shader(_, Some(desc)) | View::Unordered(_, _, Some(desc)) if desc[1] == DIMENSION_BUFFER => {
            Some(desc[0])
        }
        View::Placed(_, resource, desc) if resource[0] == DIMENSION_BUFFER && desc[1] == DIMENSION_BUFFER => Some(desc[0]),
        _ => None,
    }
    .filter(|&f| f != 0)
}

fn uint_format_for(format: u32) -> Option<u32> {
    match format {
        10 | 14 => Some(12),
        34 | 38 => Some(36),
        54 | 59 => Some(57),
        _ => None,
    }
}

const UINT16_FORMATS: [u32; 3] = [12, 36, 57];

pub(crate) fn twin(view: &View) -> Option<View> {
    let unsigned = uint_format_for(typed_buffer_format(view)?)?;
    let mut view = view.clone();
    match &mut view {
        View::Shader(_, Some(desc)) | View::Unordered(_, _, Some(desc)) => desc[0] = unsigned,
        View::Placed(_, _, desc) => desc[0] = unsigned,
        _ => return None,
    }
    Some(view)
}

pub(crate) fn looked(view: Option<&View>) -> Option<View> {
    add(N::Looked, 1);
    let format = view.and_then(typed_buffer_format);
    #[cfg(feature = "diagnostics")]
    FORMATS_SEEN[format.map_or(0, |f| f.min(255)) as usize].fetch_add(1, Relaxed);
    match format {
        Some(f) if UINT16_FORMATS.contains(&f) => None,
        Some(f) => {
            let twin = view.and_then(twin);
            if twin.is_none() {
                add(N::Unhandled, 1);
                warn_unconverted(f);
            }
            twin
        }
        None => {
            if view.is_some() {
                add(N::Unhandled, 1);
                warn_unconverted(0);
            }
            None
        }
    }
}

fn warn_unconverted(format: u32) {
    static UNCONVERTED_WARNED: std::sync::Once = std::sync::Once::new();
    UNCONVERTED_WARNED.call_once(|| {
        tracing::warn!(
            format,
            "16-bit halves: a program moves them as unsigned integers through a view that is no 16-bit float, signed \
             or unsigned buffer view (format 0: not a typed buffer view): they are read and written unconverted, \
             where the console converts them by the view's format"
        );
    });
}

pub(crate) fn translated(hash: &str, stage: &str, host: &kelvaroq_shader::emit::HostShader) {
    if host.half_views.is_empty() {
        return;
    }
    add(N::Programs, 1);
    add(N::Places, host.half_views.len() as u64);
    add(N::Accesses, u64::from(host.half_accesses));
    tracing::debug!(
        stage,
        hash,
        places = ?host.half_views,
        accesses = host.half_accesses,
        "16-bit halves: the shader moves them through table views as unsigned integers (places: root parameter, \
         dword)"
    );
}

#[derive(Clone, Copy)]
pub(crate) enum N {
    Programs,
    Places,
    Accesses,
    Binds,
    Looked,
    Twins,
    Fresh,
    Unhandled,
}
const COUNTER_SLOTS: usize = 8;
static COUNTERS: [AtomicU64; COUNTER_SLOTS] = [const { AtomicU64::new(0) }; COUNTER_SLOTS];

pub(crate) fn add(n: N, by: u64) {
    COUNTERS[n as usize].fetch_add(by, Relaxed);
}

#[cfg(feature = "diagnostics")]
static FORMATS_SEEN: [AtomicU64; 256] = [const { AtomicU64::new(0) }; 256];

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    let at = |n: N| COUNTERS[n as usize].load(Relaxed);
    let per_frame = |n: N| COUNTERS[n as usize].swap(0, Relaxed) as f64 / frames.max(1.0);
    let formats: Vec<String> = FORMATS_SEEN
        .iter()
        .enumerate()
        .filter_map(|(f, n)| {
            let n = n.load(Relaxed);
            (n > 0).then(|| format!("{f}: {n}"))
        })
        .collect();
    tracing::debug!(
        "  halves through 16-bit views: programs naming half places {} ({} places, {} accesses as unsigned integers); \
         per frame: binds {:.1}, places looked at {:.1}, unsigned twins made {:.1}, lists made afresh {:.1}; views at \
         half places by format since the start (0: none or not a typed buffer view): {}; not served exactly {}",
        at(N::Programs),
        at(N::Places),
        at(N::Accesses),
        per_frame(N::Binds),
        per_frame(N::Looked),
        per_frame(N::Twins),
        per_frame(N::Fresh),
        if formats.is_empty() { "none".into() } else { formats.join(", ") },
        at(N::Unhandled),
    );
}
