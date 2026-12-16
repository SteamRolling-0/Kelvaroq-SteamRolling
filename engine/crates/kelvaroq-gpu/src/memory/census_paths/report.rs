// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Caller, Path, Role, aliases, objects};
use std::fmt::Write;

const CALLERS: [&str; 6] = ["announce", "object", "close", "refresh", "kept", "other"];
const ROLES: [&str; 3] = ["title", "ecl", "layer"];
const PATHS: [&str; 11] = [
    "heap",
    "view",
    "guard",
    "known",
    "k_dst",
    "k_remap",
    "k_busy",
    "k_open",
    "k_untracked",
    "k_fault",
    "k_unsupported",
];

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Volume {
    pub calls: u64,
    pub bytes: u64,
}

impl Volume {
    pub(super) const ZERO: Self = Self { calls: 0, bytes: 0 };
}

impl std::ops::AddAssign for Volume {
    fn add_assign(&mut self, rhs: Self) {
        self.calls += rhs.calls;
        self.bytes += rhs.bytes;
    }
}

#[derive(Clone, Copy)]
struct Read {
    volume: Volume,
    ns: u64,
}

pub(super) struct Interval {
    reads: [[[Read; PATHS.len()]; ROLES.len()]; CALLERS.len()],
    graphics: [Volume; CALLERS.len()],
    pub views: Volume,
    pub indexed: Volume,
}

impl Interval {
    pub const EMPTY: Self = Self {
        reads: [[[Read {
            volume: Volume::ZERO,
            ns: 0,
        }; PATHS.len()]; ROLES.len()]; CALLERS.len()],
        graphics: [Volume::ZERO; CALLERS.len()],
        views: Volume::ZERO,
        indexed: Volume::ZERO,
    };

    pub fn read(
        &mut self,
        caller: Caller,
        role: Role,
        path: Path,
        bytes: u64,
        ns: u64,
        graphics: u64,
    ) {
        let read = &mut self.reads[caller as usize][role as usize][path as usize];
        read.volume += Volume { calls: 1, bytes };
        read.ns += ns;
        if graphics > 0 {
            self.graphics[caller as usize] += Volume {
                calls: 1,
                bytes: graphics,
            };
        }
    }

    pub fn merge(&mut self, other: &Self) {
        for (sum, row) in self
            .reads
            .iter_mut()
            .flatten()
            .flatten()
            .zip(other.reads.iter().flatten().flatten())
        {
            sum.volume += row.volume;
            sum.ns += row.ns;
        }
        for (sum, row) in self.graphics.iter_mut().zip(other.graphics) {
            *sum += row;
        }
        self.views += other.views;
        self.indexed += other.indexed;
    }

    pub fn line(&self, frames: u64, pages: objects::Totals, aliases: aliases::Totals) -> String {
        let mut line = format!("uma_paths frames={frames}");
        let mut kernel_ns = 0;
        let mut graphics = Volume::ZERO;
        for (i, caller) in CALLERS.iter().enumerate() {
            for (j, role) in ROLES.iter().enumerate() {
                for (k, path) in PATHS.iter().enumerate() {
                    let Read { volume, ns } = self.reads[i][j][k];
                    if volume.calls != 0 {
                        write!(
                            line,
                            " {caller}.{role}.{path}={}/{}/{ns}",
                            volume.calls, volume.bytes
                        )
                        .unwrap();
                        if j != Role::Layer as usize && k >= Path::Destination as usize {
                            kernel_ns += ns;
                        }
                    }
                }
            }
            let heap = self.graphics[i];
            graphics += heap;
            write!(line, " graphics.{caller}={}/{}", heap.calls, heap.bytes).unwrap();
        }
        let views = self.views;
        let per = |n: u64| n as f64 / frames as f64;
        let same = if pages.compared == 0 {
            "na".to_owned()
        } else {
            format!("{:.2}", 100.0 * pages.same as f64 / pages.compared as f64)
        };
        write!(
            line,
            " kernel_ns_f={:.1} close_bytes={} pages_same={} pages_compared={} same_pct={same} \
             alias_live={}/{} alias_mb={:.3} alias_peak={}/{} alias_unknown={} \
             graphics_f={:.2}/{:.2} indexed={}/{} views_f={:.2}/{:.2} abandon={}",
            per(kernel_ns),
            pages.bytes,
            pages.same,
            pages.compared,
            aliases.live.calls,
            aliases.live.bytes,
            aliases.live.bytes as f64 / MB as f64,
            aliases.peak.calls,
            aliases.peak.bytes,
            aliases.unknown,
            per(graphics.calls),
            per(graphics.bytes),
            self.indexed.calls,
            self.indexed.bytes,
            per(views.calls),
            per(views.bytes),
            abandon(frames, kernel_ns, pages, aliases, graphics, views),
        )
        .unwrap();
        line
    }
}

const MB: u64 = 1_000_000;

fn abandon(
    frames: u64,
    kernel_ns: u64,
    pages: objects::Totals,
    aliases: aliases::Totals,
    graphics: Volume,
    views: Volume,
) -> String {
    let flag = |stop| if stop { '1' } else { '0' };
    [
        flag(kernel_ns < frames * 1_000_000),
        if pages.compared == 0 {
            '?'
        } else {
            flag(pages.same * 5 < pages.compared * 2)
        },
        if aliases.unknown > 0 && aliases.peak.bytes < 64 * MB {
            '?'
        } else {
            flag(aliases.peak.bytes < 64 * MB)
        },
        flag(graphics.bytes > MB * frames || graphics.calls > 1_000 * frames),
        flag(views.calls < 1_000 * frames && views.bytes < 16 * MB * frames),
    ]
    .into_iter()
    .collect()
}
