// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod bands;
mod bitstream;
mod coefficients;
mod decoder;
mod facts;
mod frame;
mod packet;
mod prefix;
mod scale_factors;
mod spectrum;
mod subframe;
mod tables;

use std::fmt;

pub use decoder::{Carry, FrameDecoder};
pub use packet::{FrameBits, PacketHeader, collect_frame, read_packet_header};

pub const PACKET_SIZE: usize = 2048;
pub const SAMPLES_PER_FRAME: usize = 512;
pub const SAMPLES_PER_SUBFRAME: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error(pub &'static str);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Error(cause) = self;
        write!(f, "XMA: {cause}")
    }
}

impl std::error::Error for Error {}
