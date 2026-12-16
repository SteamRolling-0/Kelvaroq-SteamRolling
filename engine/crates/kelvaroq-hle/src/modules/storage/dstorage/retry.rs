// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{E_INVALID_DATA, HRESULT, OPT_ZLIB, Request, own_buffer, read_into};

const MAX_BYTES: usize = 4 << 20;

pub(super) fn file_block(request: &Request, out: &mut [u8], hr: HRESULT) -> Result<usize, HRESULT> {
    let enabled = kelvaroq_gpu::on_discrete_arc()
        && requested(std::env::var_os("KELVAROQ_ARC_ZLIB_RETRY").as_deref());
    retry(request, out, hr, enabled)
}

fn requested(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| v == "1")
}

fn retry(request: &Request, out: &mut [u8], hr: HRESULT, enabled: bool) -> Result<usize, HRESULT> {
    if !enabled || hr != E_INVALID_DATA || request.options != OPT_ZLIB {
        return Err(hr);
    }
    let size = request.source_size as usize;
    if !(1..=MAX_BYTES).contains(&size)
        || !(1..=MAX_BYTES).contains(&out.len())
        || request.offset.checked_add(size as u64).is_none()
    {
        return Err(hr);
    }
    let mut packed = own_buffer(size);
    read_into(request, &mut packed).map_err(|_| hr)?;
    if !replace(&packed, out) {
        return Err(hr);
    }
    tracing::info!(
        offset = request.offset,
        bytes = out.len(),
        "dstorage: recovered zlib file block"
    );
    Ok(out.len())
}

fn replace(packed: &[u8], out: &mut [u8]) -> bool {
    let mut decoded = own_buffer(out.len() + 1);
    let mut stream = zlib_rs::Inflate::new(true, 15);
    if !matches!(
        stream.decompress(packed, &mut decoded, zlib_rs::InflateFlush::NoFlush),
        Ok(zlib_rs::Status::StreamEnd)
    ) || stream.total_in() as usize != packed.len()
        || stream.total_out() as usize != out.len()
    {
        return false;
    }
    out.copy_from_slice(&decoded[..out.len()]);
    true
}
