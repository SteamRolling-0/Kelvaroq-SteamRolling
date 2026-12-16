// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use super::panel::system::Upscaler;
use super::panel::words::{DASH, Words};
use crate::presentation::upscale::{dlss, fsr, xess};

fn enabled(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

fn show_title_aa() -> bool {
    static SHOW: OnceLock<bool> = OnceLock::new();
    *SHOW.get_or_init(|| enabled(std::env::var("KELVAROQ_OVERLAY_TITLE_AA").ok().as_deref()))
}

pub(crate) fn report_start() {
    let title_aa = u8::from(show_title_aa());
    tracing::info!(
        title_aa,
        "overlay: console TAA labels (KELVAROQ_OVERLAY_TITLE_AA)"
    );
}

#[derive(Clone, Copy, Debug)]
pub(super) enum View {
    Panel,
    Benchmark,
    Legend,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Upscaling {
    Running(Upscaler, usize),
    TitleAa,
    Off,
}

impl Upscaling {
    pub(super) fn sample(previous: &mut [u64; 3]) -> Self {
        Self::observe(
            previous,
            [dlss::evaluated(), fsr::evaluated(), xess::evaluated()],
            dlss::chosen_mode,
            dlss::TITLE_AA_PICK.active(),
        )
    }

    fn observe(
        previous: &mut [u64; 3],
        now: [u64; 3],
        mode: impl FnOnce() -> usize,
        title_aa: bool,
    ) -> Self {
        let before = std::mem::replace(previous, now);
        for (i, backend) in [Upscaler::Dlss, Upscaler::Fsr, Upscaler::Xess]
            .into_iter()
            .enumerate()
        {
            if now[i] != 0 && now[i] != before[i] {
                return Self::Running(backend, mode());
            }
        }
        if title_aa { Self::TitleAa } else { Self::Off }
    }

    pub(super) fn running(self) -> Option<Upscaler> {
        match self {
            Self::Running(backend, _) => Some(backend),
            _ => None,
        }
    }

    pub(super) fn render(self) -> Option<([u32; 4], bool)> {
        self.running().and_then(|_| dlss::last_sizes())
    }

    pub(super) fn label(self, w: &Words, view: View, world: bool) -> String {
        self.format(w, view, world, show_title_aa())
    }

    pub(super) fn format(self, w: &Words, view: View, world: bool, show: bool) -> String {
        let legend = matches!(view, View::Legend);
        if let Self::Running(backend, mode) = self {
            let name = match backend {
                Upscaler::Dlss => "DLSS",
                Upscaler::Fsr if mode == 0 => return "FSR".to_owned(),
                Upscaler::Fsr => "FSR",
                Upscaler::Xess => "XeSS",
            };
            let separator = if legend { " " } else { " \u{b7} " };
            return format!("{name}{separator}{}", w.mode(mode));
        }

        let value = if !world && (show || matches!(view, View::Panel)) {
            DASH.to_string()
        } else if show && self == Self::TitleAa {
            format!("{} \u{b7} {}", w.off, w.title_aa)
        } else {
            w.off.clone()
        };
        if legend {
            format!("{} {value}", w.upscaler)
        } else {
            value
        }
    }
}
