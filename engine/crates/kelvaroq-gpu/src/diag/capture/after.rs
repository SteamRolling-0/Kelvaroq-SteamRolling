// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Graphics::Direct3D12::*;

use crate::device::object::This;

pub(crate) const AFTER_COPIES_MAX: usize = 64;

struct Pending {
    frame: u64,
    op: u64,
    hash: String,
    handle: usize,
    desc: D3D12_RESOURCE_DESC,
    buffer: ID3D12Resource,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    _texture: std::sync::Arc<crate::textures::resource::HostTexture>,
}

static PENDING: std::sync::Mutex<Vec<Pending>> = std::sync::Mutex::new(Vec::new());

static REFUSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn parse_switch(text: &str) -> (Vec<String>, Vec<String>) {
    let (mut kept, mut ignored) = (Vec::new(), Vec::new());
    for entry in text.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        if entry.bytes().all(|b| b.is_ascii_hexdigit()) {
            kept.push(entry.to_ascii_lowercase());
        } else {
            ignored.push(entry.to_owned());
        }
    }
    (kept, ignored)
}

fn wanted() -> &'static [String] {
    static WANTED: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    WANTED.get_or_init(|| {
        let text = std::env::var("KELVAROQ_DUMP_AFTER").unwrap_or_default();
        let (kept, ignored) = parse_switch(&text);
        for entry in ignored {
            tracing::warn!(entry, "KELVAROQ_DUMP_AFTER: an entry is a hexadecimal prefix of a program hash; this one is left out");
        }
        if !kept.is_empty() {
            tracing::debug!(
                programs = kept.len(),
                "KELVAROQ_DUMP_AFTER: in dumped frames, the textures these programs' dispatches write are saved right behind each dispatch"
            );
        }
        kept
    })
}

fn selects(prefixes: &[String], hash: &str) -> bool {
    let hash = hash.to_ascii_lowercase();
    prefixes.iter().any(|p| hash.starts_with(p.as_str()))
}

pub(crate) fn wants(hash: &str) -> bool {
    let prefixes = wanted();
    !prefixes.is_empty() && selects(prefixes, hash) && super::wants_full_dump(crate::submission::queue::presented() + 1)
}

fn takes_copy(taken: usize) -> bool {
    taken < AFTER_COPIES_MAX
}

fn file_name(frame: u64, op: u64, hash: &str, handle: usize, width: u64, height: u32, format: i32) -> String {
    format!("frame-{frame}-after-{op}-{hash}-{handle:#x}-{width}x{height}-f{format}")
}

pub(crate) fn record(list: &crate::host::HostList, op: u64, hash: &str, textures: &[usize]) {
    let Some(host) = crate::host::host() else { return };
    let window = crate::submission::queue::presented() + 1;
    let frame = super::resolve_capture_frame(window).unwrap_or(window);
    let mut seen: Vec<usize> = Vec::with_capacity(textures.len());
    for &handle in textures {
        if seen.contains(&handle) {
            continue;
        }
        seen.push(handle);
        let Some(copy) = crate::textures::resource::host_copy_made(handle as This) else { continue };
        let d = unsafe { copy.texture.GetDesc() };
        if d.SampleDesc.Count > 1
            || d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
            || d.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL.0 != 0
        {
            continue;
        }
        let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        if !takes_copy(pending.iter().filter(|p| p.frame == frame).count()) {
            REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                tracing::warn!(frame, limit = AFTER_COPIES_MAX, "KELVAROQ_DUMP_AFTER: a frame is limited to this many copies; the rest are counted and left out");
            }
            continue;
        }
        let moved = crate::submission::barriers::read_first(&copy.texture, list.last_use(&copy).unwrap_or(0), false);
        if let Some([read, _]) = &moved {
            crate::submission::barriers::record_textures(&list.list, std::slice::from_ref(read));
        }
        let read = super::record_texture_readback(&host.device, &list.list, &copy.texture);
        if let Some([_, back]) = &moved {
            crate::submission::barriers::record_textures(&list.list, std::slice::from_ref(back));
        }
        if let Some((buffer, footprint)) = read {
            pending.push(Pending { frame, op, hash: hash.to_owned(), handle, desc: d, buffer, footprint, _texture: copy });
        }
    }
}

pub(crate) fn write(frame: u64) {
    let mine = {
        let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        let (mine, later): (Vec<_>, Vec<_>) = std::mem::take(&mut *pending).into_iter().partition(|p| p.frame <= frame);
        *pending = later;
        mine
    };
    let refused = REFUSED.swap(0, std::sync::atomic::Ordering::Relaxed);
    if refused != 0 {
        tracing::warn!(frame, refused, "KELVAROQ_DUMP_AFTER: copies left out for the per-frame limit");
    }
    for p in mine {
        let f = p.footprint.Footprint;
        let mut data = std::ptr::null_mut();
        unsafe {
            if p.buffer.Map(0, None, Some(&mut data)).is_err() {
                continue;
            }
            let pitch = f.RowPitch as usize;
            let rows = std::slice::from_raw_parts(data.cast::<u8>(), pitch * f.Height as usize);
            let name = file_name(
                p.frame,
                p.op,
                &p.hash,
                p.handle,
                p.desc.Width,
                p.desc.Height,
                p.desc.Format.0,
            );
            match super::convert_to_rgba8(f.Format.0 as u32, f.Width as usize, f.Height as usize, pitch, rows) {
                Some(rgba) => {
                    super::save_named_png(&name, f.Width, f.Height, f.Width as usize * 4, super::Texels::Rgba8, &rgba);
                }
                None => tracing::debug!(format = f.Format.0, handle = p.handle, "KELVAROQ_DUMP_AFTER: a texture not saved, for its format"),
            }
            if f.Format == windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_UINT
                && let Some(rgba) = super::diffuse::packed_light(
                    &name,
                    (f.Width as usize, f.Height as usize),
                    pitch,
                    rows,
                )
            {
                super::save_named_png(
                    &format!("{name}-e5"),
                    f.Width,
                    f.Height,
                    f.Width as usize * 4,
                    super::Texels::Rgba8,
                    &rgba,
                );
            }
            p.buffer.Unmap(0, None);
        }
    }
}
