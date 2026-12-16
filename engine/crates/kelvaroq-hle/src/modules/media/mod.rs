// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod apu;
pub mod audio;
pub mod audio_endpoint;
mod decode_lead;
pub mod dsp;
pub mod health;
pub mod media_foundation;
mod offload;
mod output_watch;
pub(super) mod priority;
mod realtime;
mod realtime_host;
mod resident;
pub mod session;
mod silent;
pub mod speech;
pub mod xaudio2;
