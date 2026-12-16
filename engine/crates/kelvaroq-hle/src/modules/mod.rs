// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod graphics;
pub mod input;
pub mod media;
pub mod online;
pub mod storage;
pub mod system;

use crate::HleModule;

pub(crate) fn all() -> Vec<HleModule> {
    vec![
        system::kernel::module(),
        system::xgameruntime::module(),
        input::gameinput::module(),
        graphics::d3d12x::module(),
        media::audio::module(),
        media::audio_endpoint::module(),
        media::xaudio2::module(),
        media::dsp::module(),
        graphics::xg::module(),
        media::apu::module(),
        media::media_foundation::module(),
        storage::dstorage::module(),
        storage::files::module(),
        system::lifecycle::module(),
        online::net::module(),
        system::placement::module(),
        system::waits::module(),
        system::xmem::module(),
        system::xsystem::module(),
    ]
}
