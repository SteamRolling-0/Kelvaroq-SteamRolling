// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

include!(concat!(env!("OUT_DIR"), "/mips.rs"));

pub fn find_mip_stream_patch(blake3_hex: &str) -> Option<&'static MipStreamPatch> {
    crate::by_digest(&MIP_STREAM_PATCHES, blake3_hex, |patch| patch.blake3)
}
