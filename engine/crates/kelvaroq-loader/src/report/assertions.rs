// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::CONTEXT;

const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const BREAKPOINT: u32 = 0x8000_0003;
static IMAGE: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn register(base: usize, hash: &blake3::Hash) {
    let value = std::env::var_os("KELVAROQ_CRASH_ASSERTIONS");
    let image = selected(base, hash, value.as_deref());
    IMAGE.store(image, Ordering::Release);
    tracing::info!(
        on = image != 0,
        "title assertion reports (KELVAROQ_CRASH_ASSERTIONS)"
    );
}

pub(crate) fn selected(base: usize, hash: &blake3::Hash, value: Option<&OsStr>) -> usize {
    if value != Some(OsStr::new("0")) && hash.to_hex().as_str() == BUILD {
        base
    } else {
        0
    }
}

pub(crate) fn forget(base: usize) {
    let _ = IMAGE.compare_exchange(base, 0, Ordering::AcqRel, Ordering::Acquire);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Check {
    Resource,
    FrameTop,
    FrameBottom,
    UiPool,
}

pub(super) fn at(code: u32, address: usize) -> Option<Check> {
    identify(IMAGE.load(Ordering::Acquire), code, address)
}

fn identify(base: usize, code: u32, address: usize) -> Option<Check> {
    if base == 0 || code != BREAKPOINT {
        return None;
    }
    match address.checked_sub(base)? {
        0x4da6315 => Some(Check::Resource),
        0x31f50 => Some(Check::FrameTop),
        0x3202c => Some(Check::FrameBottom),
        0x247af2d => Some(Check::UiPool),
        _ => None,
    }
}

impl Check {
    pub(super) fn summary(self) -> &'static str {
        match self {
            Self::Resource => {
                "The game stopped because a resource pointer fell outside its data blocks."
            }
            Self::FrameTop | Self::FrameBottom => {
                "The game ran out of space in a per-frame graphics pool."
            }
            Self::UiPool => {
                "The game stopped because its interface surfaces left at least 2 MiB unused in their pool."
            }
        }
    }

    pub(super) fn detail(self, c: &CONTEXT, out: &mut String) {
        let _ = match self {
            Self::Resource => writeln!(
                out,
                "  resource relocation: pointer={:#x} blocks={}",
                c.Rdx, c.Rax
            ),
            Self::FrameTop | Self::FrameBottom => {
                let (side, next) = if self == Self::FrameTop {
                    ("top", c.R15 as i32)
                } else {
                    ("bottom", c.Rsi as i32)
                };
                writeln!(
                    out,
                    "  frame pool: index={} bottom={} top={} proposed_{side}={next}",
                    c.R12,
                    c.R14 as i32,
                    (c.R14 >> 32) as i32
                )
            }
            Self::UiPool => writeln!(out, "  interface pool: unused_bytes={}", c.Rax),
        };
    }
}
