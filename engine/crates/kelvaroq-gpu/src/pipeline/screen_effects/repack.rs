// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_shader::{Container, FourCC};

pub(super) struct Rewrite {
    pub console: Vec<u8>,
    pub edited: Vec<u8>,
}

const INDEX: usize = 0x18;
const INDEX_ENTRIES: usize = INDEX + 12;
const INDEX_ENTRY: usize = 12;
const NATIVE_BLOB: u32 = 0x0D;
const MOST_ENTRIES: u32 = 64;
const BLOB_HEADER: usize = 0x18;
const BLOB_VERSION: u32 = 3;
const MOST_UNPACKED: u64 = 16 << 20;
const CONTAINER_HEADER: usize = 0x20;

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, String> {
    let b = bytes.get(at..at + 4).ok_or("truncated")?;
    Ok(u32::from_le_bytes(b.try_into().expect("4 bytes")))
}

fn u64_at(bytes: &[u8], at: usize) -> Result<u64, String> {
    let b = bytes.get(at..at + 8).ok_or("truncated")?;
    Ok(u64::from_le_bytes(b.try_into().expect("8 bytes")))
}

pub(super) fn with_code(container: &[u8], rewrites: &[Rewrite]) -> Result<Vec<u8>, String> {
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let dxil = c
        .parts
        .iter()
        .position(|p| p.fourcc == FourCC::DXIL)
        .ok_or("no DXIL part")?;
    let original = c.parts[dxil].data;
    let mut part = original.to_vec();
    if part.get(INDEX..INDEX + 4) != Some(b"XDAT".as_slice()) {
        return Err("no XDAT index".into());
    }
    let entries = u32_at(&part, INDEX + 4)?;
    if entries > MOST_ENTRIES {
        return Err("implausible XDAT entry count".into());
    }
    let mut found = vec![0usize; rewrites.len()];
    for n in 0..entries as usize {
        let at = INDEX_ENTRIES + INDEX_ENTRY * n;
        if u32_at(&part, at)? != NATIVE_BLOB {
            continue;
        }
        let offset = u32_at(&part, at + 4)? as usize;
        let size = u32_at(&part, at + 8)? as usize;
        let blob = original
            .get(offset..offset + size)
            .ok_or("native blob out of bounds")?;
        let mut programs = unpack(blob)?;
        let mut changed = false;
        for (r, count) in rewrites.iter().zip(&mut found) {
            if r.console.len() != r.edited.len() || r.console.is_empty() {
                return Err("an edit changes the code's length".into());
            }
            let mut hits = programs
                .windows(r.console.len())
                .enumerate()
                .filter(|(_, w)| *w == r.console.as_slice());
            let Some((start, _)) = hits.next() else {
                continue;
            };
            if hits.next().is_some() {
                return Err("a program's code is found twice in its blob".into());
            }
            programs[start..start + r.edited.len()].copy_from_slice(&r.edited);
            *count += 1;
            changed = true;
        }
        if !changed {
            continue;
        }
        let packed = pack(&blob[..BLOB_HEADER], &programs)?;
        part.resize(part.len().next_multiple_of(4), 0);
        let place = u32::try_from(part.len()).map_err(|_| "part too large")?;
        let length = u32::try_from(packed.len()).map_err(|_| "blob too large")?;
        part.extend_from_slice(&packed);
        part[at + 4..at + 8].copy_from_slice(&place.to_le_bytes());
        part[at + 8..at + 12].copy_from_slice(&length.to_le_bytes());
    }
    if found.iter().any(|&n| n != 1) {
        return Err("a program's code is not found once in the container".into());
    }
    if u32_at(original, 4)? as usize * 4 == original.len() {
        part.resize(part.len().next_multiple_of(4), 0);
        let dwords = u32::try_from(part.len() / 4).map_err(|_| "part too large")?;
        part[4..8].copy_from_slice(&dwords.to_le_bytes());
    }
    rebuild(&c, dxil, &part)
}

pub(super) fn unpack(blob: &[u8]) -> Result<Vec<u8>, String> {
    if blob.get(..4) != Some(b"XBCH".as_slice()) || u32_at(blob, 4)? != BLOB_VERSION {
        return Err("not a native blob of a known version".into());
    }
    let packed = usize::try_from(u64_at(blob, 8)?).map_err(|_| "packed size")?;
    let unpacked = u64_at(blob, 16)?;
    if unpacked > MOST_UNPACKED {
        return Err("implausible unpacked size".into());
    }
    let stream = blob
        .get(BLOB_HEADER..BLOB_HEADER + packed)
        .ok_or("native stream out of bounds")?;
    let mut out = vec![0u8; unpacked as usize];
    let (made, rc) = zlib_rs::decompress_slice(&mut out, stream, zlib_rs::InflateConfig::default());
    let made = made.len();
    if rc != zlib_rs::ReturnCode::Ok || made != out.len() {
        return Err("the native stream does not inflate to its stated size".into());
    }
    Ok(out)
}

fn pack(header: &[u8], programs: &[u8]) -> Result<Vec<u8>, String> {
    let mut stream = vec![0u8; zlib_rs::compress_bound(programs.len())];
    let (made, rc) = zlib_rs::compress_slice(&mut stream, programs, zlib_rs::DeflateConfig::new(6));
    if rc != zlib_rs::ReturnCode::Ok {
        return Err("the edited programs do not deflate".into());
    }
    let mut blob = header.to_vec();
    blob[8..16].copy_from_slice(&(made.len() as u64).to_le_bytes());
    blob[16..24].copy_from_slice(&(programs.len() as u64).to_le_bytes());
    blob.extend_from_slice(made);
    Ok(blob)
}

pub(super) fn rebuild(c: &Container, which: usize, data: &[u8]) -> Result<Vec<u8>, String> {
    let table = CONTAINER_HEADER + 4 * c.parts.len();
    let mut offsets = Vec::with_capacity(4 * c.parts.len());
    let mut body = Vec::new();
    for (n, p) in c.parts.iter().enumerate() {
        let bytes = if n == which { data } else { p.data };
        let at = u32::try_from(table + body.len()).map_err(|_| "container too large")?;
        offsets.extend_from_slice(&at.to_le_bytes());
        body.extend_from_slice(&p.fourcc.0);
        body.extend_from_slice(
            &u32::try_from(bytes.len())
                .map_err(|_| "part too large")?
                .to_le_bytes(),
        );
        body.extend_from_slice(bytes);
    }
    let total = u32::try_from(table + body.len()).map_err(|_| "container too large")?;
    let mut out = c.raw[..CONTAINER_HEADER].to_vec();
    out[0x18..0x1C].copy_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&offsets);
    out.extend_from_slice(&body);
    Ok(out)
}
