// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Config, Output, Shape, WideUi};
use crate::device::console::{self, Console};

const SIZE: [u32; 2] = [5440, 1440];

pub(super) fn scene(config: &Config, shape: Shape, monitor: Option<[u32; 2]>) -> Option<[u32; 2]> {
    if std::env::var_os("KELVAROQ_WIDE_X_1440").is_some_and(|v| v == "0") {
        return None;
    }
    let ui = super::wide_ui_from(
        std::env::var("KELVAROQ_WIDE_UI").ok().as_deref(),
        config.wide_ui,
    );
    choose(
        config,
        shape,
        monitor,
        console::current(),
        ui,
        super::selection::enabled() && super::wide_lines_on(),
    )
}

fn choose(
    config: &Config,
    shape: Shape,
    monitor: Option<[u32; 2]>,
    model: Console,
    ui: WideUi,
    on: bool,
) -> Option<[u32; 2]> {
    if !on || model != Console::SeriesX || ui != WideUi::Centred || shape != Shape::Screen {
        return None;
    }
    if config.lines.is_some_and(|n| n != SIZE[1]) || config.size.or(monitor) != Some(SIZE) {
        return None;
    }
    Some(SIZE)
}

pub(super) fn centred(scene: [u32; 2]) -> Output {
    Output::Wide {
        stage: [3840, 2160],
        scene,
    }
}
