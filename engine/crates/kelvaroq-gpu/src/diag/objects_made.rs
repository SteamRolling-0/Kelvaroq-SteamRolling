// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::panic::Location;

use kelvaroq_tracy::Tally;

type CreationSite = (&'static str, &'static Location<'static>);

static CREATIONS_BY_SITE: Tally<CreationSite, (u64, u64)> = Tally::new();

#[track_caller]
#[inline]
pub(crate) fn at(what: &'static str, bytes: u64) {
    #[cfg(feature = "diagnostics")]
    CREATIONS_BY_SITE.update((what, Location::caller()), |made| {
        made.0 += 1;
        made.1 += bytes;
    });
    #[cfg(not(feature = "diagnostics"))]
    let _ = (what, bytes);
}

pub(crate) fn log(frames: f64) {
    let sites = CREATIONS_BY_SITE.take_heaviest(|_, &(n, _)| n);
    let all: u64 = sites.iter().map(|s| s.1.0).sum();
    let bytes: u64 = sites.iter().map(|s| s.1.1).sum();
    let short = |l: &Location| {
        let file = l.file().rsplit(['/', '\\']).next().unwrap_or("?").to_owned();
        format!("{file}:{}", l.line())
    };
    let said: Vec<String> = sites
        .iter()
        .take(16)
        .map(|((what, at), (n, b))| {
            format!("{what} at {} {:.2} ({:.0} KiB each)", short(at), *n as f64 / frames, *b as f64 / (*n).max(1) as f64 / 1024.0)
        })
        .collect();
    let [placed, given, lost, heaps, released] = crate::memory::heaps::counts();
    tracing::debug!(
        "host objects made a frame: {:.1} ({:.2} MB) at {} places: {}; buffers placed in heaps of ours since the start: \
         {placed} ({given} given back, {lost} whose piece is lost), in {heaps} heaps ({released} released since the start)",
        all as f64 / frames,
        bytes as f64 / frames / 1e6,
        sites.len(),
        said.join(", ")
    );
}
