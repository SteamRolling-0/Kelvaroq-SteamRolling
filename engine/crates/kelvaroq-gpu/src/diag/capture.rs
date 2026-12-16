// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

#[cfg(feature = "diagnostics")]
pub(crate) mod after;
#[cfg(feature = "diagnostics")]
pub(crate) mod diffuse;

pub(crate) fn capture_folder() -> Option<&'static PathBuf> {
    static CAPTURE_FOLDER: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    CAPTURE_FOLDER
        .get_or_init(|| std::env::var_os("KELVAROQ_CAPTURE").map(PathBuf::from))
        .as_ref()
}

static NOW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

fn on_demand(frame: u64) -> bool {
    static ON_DEMAND_RUN_LENGTH: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let frames = *ON_DEMAND_RUN_LENGTH.get_or_init(|| {
        std::env::var("KELVAROQ_CAPTURE_FRAMES").ok().and_then(|n| n.parse().ok()).filter(|&n| n != 0).unwrap_or(1)
    });
    let now = NOW.load(std::sync::atomic::Ordering::Relaxed);
    now != u64::MAX && frame >= now && frame - now < frames
}

pub fn key() {
    if capture_folder().is_none() {
        tracing::warn!("capture key: no capture folder (KELVAROQ_CAPTURE; CAPTURE=1 at the launch); nothing captured");
        return;
    }
    let frame = crate::submission::queue::presented() + 3;
    NOW.store(frame, std::sync::atomic::Ordering::Relaxed);
    tracing::debug!(frame, "capture key: this frame is captured with its targets");
}

#[cfg(feature = "diagnostics")]
fn resolve_capture_frame(window: u64) -> Option<u64> {
    if is_full_capture_frame(window) {
        Some(window)
    } else {
        (NOW.load(std::sync::atomic::Ordering::Relaxed) == window + 1).then_some(window + 1)
    }
}

pub(crate) fn is_full_capture_frame(n: u64) -> bool {
    static NAMED_CAPTURE_FRAMES: std::sync::OnceLock<Vec<u64>> = std::sync::OnceLock::new();
    let named = NAMED_CAPTURE_FRAMES
        .get_or_init(|| {
            let list = std::env::var("KELVAROQ_CAPTURE_FRAMES").unwrap_or_default();
            list.split(',')
                .filter_map(|f| f.trim().parse().ok())
                .collect()
        })
        .contains(&n);
    static NOW_FILE_CHECKED_FRAME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);
    use std::sync::atomic::Ordering::Relaxed;
    if NOW_FILE_CHECKED_FRAME.swap(n, Relaxed) != n
        && let Some(f) = capture_folder()
        && std::fs::remove_file(f.join("now")).is_ok()
    {
        NOW.store(n + 2, Relaxed);
    }
    let on_demand = on_demand(n);
    let first = SCENE_ORIGIN.load(std::sync::atomic::Ordering::Relaxed);
    let after = n.wrapping_sub(first);
    named || on_demand || first != u64::MAX && [2, 6, 30, 80].contains(&after)
}

#[cfg(feature = "diagnostics")]
pub(crate) fn op(list: usize, what: impl FnOnce() -> String) {
    use std::io::Write;
    let window = crate::submission::queue::presented() + 1;
    let frame = resolve_capture_frame(window).unwrap_or(window);
    if resolve_capture_frame(window).is_none() {
        if wants_scene_captures() && SCENE_ORIGIN.load(std::sync::atomic::Ordering::Relaxed) == u64::MAX {
            static PRE_SCENE_FRAME_LINES: std::sync::Mutex<(u64, u32)> = std::sync::Mutex::new((0, 0));
            {
                let mut in_frame = PRE_SCENE_FRAME_LINES.lock().unwrap_or_else(|e| e.into_inner());
                if in_frame.0 != frame {
                    *in_frame = (frame, 0);
                }
                in_frame.1 += 1;
                if in_frame.1 > 300 {
                    return;
                }
            }
            let what = what();
            let mut ring = PRE_SCENE_LINES.lock().unwrap_or_else(|e| e.into_inner());
            if ring.len() >= PRE_SCENE_LINES_MAX {
                ring.pop_front();
            }
            ring.push_back(format!("frame {frame} list {list:#x} {what}"));
        }
        return;
    }
    let Some(capture_folder) = capture_folder() else {
        return;
    };
    static OPEN_OP_LOGS: std::sync::Mutex<Vec<(u64, u64, std::fs::File)>> = std::sync::Mutex::new(Vec::new());
    const OPEN_OP_LOG_LIMIT: usize = 3;
    let what = what();
    let mut files = OPEN_OP_LOGS.lock().unwrap_or_else(|e| e.into_inner());
    let at = match files.iter().position(|f| f.0 == frame) {
        Some(at) => at,
        None if files.iter().any(|f| f.0 > frame) => return,
        None => {
            let Ok(made) = std::fs::File::create(capture_folder.join(format!("frame-{frame}-ops.txt"))) else {
                return;
            };
            if files.len() == OPEN_OP_LOG_LIMIT {
                files.remove(0);
            }
            files.push((frame, 0, made));
            files.len() - 1
        }
    };
    let (_, n, f) = &mut files[at];
    *n += 1;
    let _ = writeln!(f, "{n} list {list:#x} {what}");
    THREAD_LAST_OP_LINE.with(|l| l.set(*n));
}

#[cfg(feature = "diagnostics")]
thread_local! {
    static THREAD_LAST_OP_LINE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(feature = "diagnostics")]
pub(crate) fn current_op_line() -> u64 {
    THREAD_LAST_OP_LINE.with(std::cell::Cell::get)
}

#[cfg(feature = "diagnostics")]
pub(crate) fn preserve_op_line<R>(f: impl FnOnce() -> R) -> R {
    let last = current_op_line();
    let r = f();
    THREAD_LAST_OP_LINE.with(|l| l.set(last));
    r
}

#[cfg(feature = "diagnostics")]
static PRE_SCENE_LINES: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());
#[cfg(feature = "diagnostics")]
const PRE_SCENE_LINES_MAX: usize = 6000;

fn wants_scene_captures() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_CAPTURE_WORLD").is_some())
}

static SCENE_ORIGIN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

static SCENE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn scene_shown() -> bool {
    SCENE.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn world_shown() -> bool {
    scene_shown()
}

pub(crate) fn track_present_draws(frame: u64, drawn: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    static DRAWN_AT_LAST_PRESENT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let before = DRAWN_AT_LAST_PRESENT.swap(drawn, Relaxed);
    let draws = drawn.saturating_sub(before);
    crate::overlay::curtain::frame(draws);
    crate::presentation::keep_alive::frame(draws);
    crate::overlay::notice::frame(draws);
    crate::overlay::badge::frame();
    crate::overlay::bench::frame();
    timed_choose(frame);
    let first_scene = scene_frame(draws) && !SCENE.swap(true, Relaxed);
    super::dark_entry::guest(frame, draws, first_scene);
    if first_scene {
        println!("scene          shown: the title's first frame of 500 draws or more (frame {frame})");
    }
    if (wants_scene_captures() || !timed_list().is_empty())
        && scene_frame(draws)
        && SCENE_ORIGIN.compare_exchange(u64::MAX, frame, Relaxed, Relaxed).is_ok()
    {
        let _ = WORLD_AT.set(std::time::Instant::now());
        tracing::info!(frame, "world entry: the first frame of 500 draws or more (KELVAROQ_CAPTURE_WORLD / KELVAROQ_CAPTURE_WORLD_MS)");
        #[cfg(feature = "diagnostics")]
        if let Some(capture_folder) = capture_folder() {
            let lines: Vec<String> = std::mem::take(&mut *PRE_SCENE_LINES.lock().unwrap_or_else(|e| e.into_inner())).into();
            let _ = std::fs::write(capture_folder.join("before-world-ops.txt"), lines.join("
"));
        }
    }
}

pub(super) fn scene_frame(draws: u64) -> bool {
    draws >= 500
}

fn timed_list() -> &'static [u64] {
    static TIMED_CAPTURE_MS: std::sync::OnceLock<Vec<u64>> = std::sync::OnceLock::new();
    TIMED_CAPTURE_MS
        .get_or_init(|| times_of(&std::env::var("KELVAROQ_CAPTURE_WORLD_MS").unwrap_or_default()))
}

fn times_of(text: &str) -> Vec<u64> {
    let mut list: Vec<u64> = text
        .split([',', '+'])
        .filter_map(|f| f.trim().parse().ok())
        .collect();
    list.sort_unstable();
    list
}

static WORLD_AT: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
static TIMED_NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static CHOSEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

fn timed_choose(frame: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    let list = timed_list();
    let Some(at) = WORLD_AT.get() else { return };
    if list.is_empty() {
        return;
    }
    let since = at.elapsed().as_millis() as u64;
    let mut next = TIMED_NEXT.load(Relaxed);
    let mut chosen = None;
    while next < list.len() && list[next] <= since {
        chosen.get_or_insert(list[next]);
        next += 1;
    }
    TIMED_NEXT.store(next, Relaxed);
    if let Some(asked) = chosen {
        CHOSEN.store(frame + 1, Relaxed);
        tracing::info!(frame = frame + 1, asked_ms = asked, since_ms = since, "frame chosen for a timed capture (KELVAROQ_CAPTURE_WORLD_MS)");
    }
}

pub(crate) fn wanted(n: u64) -> bool {
    if !timed_list().is_empty() {
        return capture_folder().is_some() && CHOSEN.load(std::sync::atomic::Ordering::Relaxed) == n;
    }
    let before_world = wants_scene_captures() && n.is_multiple_of(16) && SCENE_ORIGIN.load(std::sync::atomic::Ordering::Relaxed) == u64::MAX;
    static SCENE_PICTURE_STEP: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let every = *SCENE_PICTURE_STEP.get_or_init(|| {
        let n = std::env::var("KELVAROQ_CAPTURE_WORLD_EVERY").ok().and_then(|v| v.trim().parse().ok());
        n.filter(|&n| n != 0).unwrap_or(8)
    });
    let first = SCENE_ORIGIN.load(std::sync::atomic::Ordering::Relaxed);
    let in_world = wants_scene_captures() && first != u64::MAX && n > first && (n - first).is_multiple_of(every);
    capture_folder().is_some() && (n.is_power_of_two() || is_full_capture_frame(n) || before_world || in_world)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Texels {
    Rgba8,
    Bgra8,
    Pq10 { white: f32 },
}

impl Texels {
    pub(crate) fn eight(bgra: bool) -> Texels {
        if bgra { Texels::Bgra8 } else { Texels::Rgba8 }
    }

    fn rgb(self, p: [u8; 4]) -> [u8; 3] {
        match self {
            Texels::Rgba8 => [p[0], p[1], p[2]],
            Texels::Bgra8 => [p[2], p[1], p[0]],
            Texels::Pq10 { white } => pq_texel(u32::from_le_bytes(p), white),
        }
    }
}

pub(crate) fn pq_texel(texel: u32, white: f32) -> [u8; 3] {
    let code = |shift: u32| ((texel >> shift) & 0x3ff) as u16;
    crate::presentation::hdr::pq_to_sdr([code(0), code(10), code(20)], white)
}

pub(crate) fn pq_white(format: DXGI_FORMAT) -> Option<f32> {
    pq_white_of(format, crate::presentation::hdr::output_pq(), crate::presentation::hdr::ui_white)
}

pub(crate) fn pq_white_of(format: DXGI_FORMAT, pq: bool, white: impl FnOnce() -> f32) -> Option<f32> {
    (pq && format == DXGI_FORMAT_R10G10B10A2_UNORM).then(white)
}

pub(crate) fn pq_rows_to_rgba8(width: u32, height: u32, pitch: usize, rows: &[u8], white: f32) -> Option<Vec<u8>> {
    let (w, h) = (width as usize, height as usize);
    if h > 0 && (pitch < w * 4 || rows.len() < pitch * (h - 1) + w * 4) {
        return None;
    }
    let mut out = Vec::with_capacity(w * h * 4);
    let mut last: Option<(u32, [u8; 3])> = None;
    for y in 0..h {
        for p in rows[y * pitch..][..w * 4].chunks_exact(4) {
            let texel = u32::from_le_bytes([p[0], p[1], p[2], p[3]]) & 0x3fff_ffff;
            let rgb = match last {
                Some((t, rgb)) if t == texel => rgb,
                _ => pq_texel(texel, white),
            };
            last = Some((texel, rgb));
            out.extend([rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    Some(out)
}

pub(crate) fn save_frame_png(n: u64, width: u32, height: u32, pitch: usize, texels: Texels, rows: &[u8]) {
    save_named_png(&format!("frame-{n}"), width, height, pitch, texels, rows);
}

fn save_named_png(name: &str, width: u32, height: u32, pitch: usize, texels: Texels, rows: &[u8]) {
    let Some(capture_folder) = capture_folder() else { return };
    let (w, h, kept) = half_texels(width, height, pitch, rows);
    let path = capture_folder.join(format!("{name}.png"));
    let write = move || match std::fs::write(&path, png(w, h, &rgb_rows(texels, &kept, w))) {
        Ok(()) => tracing::trace!(path = %path.display(), "capture: picture saved"),
        Err(e) => tracing::warn!(error = %e, path = %path.display(), "capture: picture not saved"),
    };
    if let Err(e) = std::thread::Builder::new().name("capture".into()).spawn(write) {
        tracing::warn!(error = %e, "capture: picture not saved; no thread for it");
    }
}

pub(crate) fn half_png(width: u32, height: u32, pitch: usize, texels: Texels, rows: &[u8]) -> Vec<u8> {
    let (w, h, raw) = half_rgb(width, height, pitch, texels, rows);
    png(w, h, &raw)
}

fn half_rgb(width: u32, height: u32, pitch: usize, texels: Texels, rows: &[u8]) -> (u32, u32, Vec<u8>) {
    let (w, h, kept) = half_texels(width, height, pitch, rows);
    (w, h, rgb_rows(texels, &kept, w))
}

fn half_texels(width: u32, height: u32, pitch: usize, rows: &[u8]) -> (u32, u32, Vec<[u8; 4]>) {
    let (w, h) = ((width / 2).max(1), (height / 2).max(1));
    let mut kept = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h as usize {
        let row = &rows[(2 * y).min(height as usize - 1) * pitch..];
        for x in 0..w as usize {
            let p = &row[(2 * x).min(width as usize - 1) * 4..][..4];
            kept.push([p[0], p[1], p[2], p[3]]);
        }
    }
    (w, h, kept)
}

fn rgb_rows(texels: Texels, kept: &[[u8; 4]], w: u32) -> Vec<u8> {
    let w = (w as usize).max(1);
    let mut raw = Vec::with_capacity(kept.len() * 3 + kept.len() / w);
    let mut last: Option<([u8; 4], [u8; 3])> = None;
    for row in kept.chunks(w) {
        raw.push(0);
        for &p in row {
            let rgb = match last {
                Some((q, rgb)) if q == p => rgb,
                _ => texels.rgb(p),
            };
            last = Some((p, rgb));
            raw.extend(rgb);
        }
    }
    raw
}

fn png(w: u32, h: u32, raw: &[u8]) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend(w.to_be_bytes());
    header.extend(h.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &header);
    let mut compressed = vec![0u8; zlib_rs::compress_bound(raw.len())];
    let (idat, rc) = zlib_rs::compress_slice(&mut compressed, raw, zlib_rs::DeflateConfig::new(3));
    debug_assert_eq!(rc, zlib_rs::ReturnCode::Ok);
    chunk(&mut png, b"IDAT", idat);
    chunk(&mut png, b"IEND", &[]);
    png
}

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend((data.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend(kind);
    png.extend(data);
    let crc = crc32(&png[start..]);
    png.extend(crc.to_be_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

pub(crate) fn record_texture_readback(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    texture: &ID3D12Resource,
) -> Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)> {
    record_subresource_readback(device, list, texture, 0)
}

fn record_subresource_readback(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    texture: &ID3D12Resource,
    sub: u32,
) -> Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)> {
    let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let mut total = 0;
    unsafe {
        let desc = texture.GetDesc();
        device.GetCopyableFootprints(
            &desc,
            sub,
            1,
            0,
            Some(&mut footprint),
            None,
            None,
            Some(&mut total),
        );
    }
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_READBACK,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: total,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut buffer: Option<ID3D12Resource> = None;
    unsafe {
        device
            .CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut buffer,
            )
            .ok()?;
        let buffer = buffer?;
        crate::memory::host_pools::committed(crate::memory::host_pools::Pool::Diagnostics, &heap, &buffer);
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&buffer),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: footprint,
            },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(texture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: sub,
            },
        };
        list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        Some((buffer, footprint))
    }
}

pub(crate) fn save_readback_png(
    frame: u64,
    buffer: &ID3D12Resource,
    footprint: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
) {
    let f = footprint.Footprint;
    let texels = match f.Format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => Texels::Rgba8,
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => Texels::Bgra8,
        other => match pq_white(other) {
            Some(white) => Texels::Pq10 { white },
            None => {
                tracing::warn!(format = other.0, "capture: picture not saved; not 8-bit colour, nor the HDR10 output's");
                return;
            }
        },
    };
    let mut data = std::ptr::null_mut();
    unsafe {
        if buffer.Map(0, None, Some(&mut data)).is_err() {
            return;
        }
        let len = f.RowPitch as usize * f.Height as usize;
        let rows = std::slice::from_raw_parts(data.cast::<u8>(), len);
        save_frame_png(frame, f.Width, f.Height, f.RowPitch as usize, texels, rows);
        buffer.Unmap(0, None);
    }
}

#[cfg(feature = "diagnostics")]
static DUMPED_TARGETS: std::sync::Mutex<Vec<(usize, std::sync::Arc<crate::textures::resource::HostTexture>)>> =
    std::sync::Mutex::new(Vec::new());

#[cfg(feature = "diagnostics")]
fn wants_full_dump(window: u64) -> bool {
    static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    resolve_capture_frame(window).is_some_and(|frame| {
        capture_folder().is_some()
            && (on_demand(frame)
                || *ALL.get_or_init(|| std::env::var_os("KELVAROQ_DUMP_TARGETS").is_some()))
    })
}

#[cfg(feature = "diagnostics")]
pub(crate) fn track_dumped_target(resource: crate::device::object::This) {
    if resource.is_null() || !wants_full_dump(crate::submission::queue::presented() + 1) {
        return;
    }
    let mut targets = DUMPED_TARGETS.lock().unwrap_or_else(|e| e.into_inner());
    if !targets.iter().any(|&(r, _)| r == resource as usize)
        && let Some(copy) = crate::textures::resource::host_copy(resource)
    {
        targets.push((resource as usize, copy));
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn dump_render_targets(frame: u64) {
    let targets = std::mem::take(&mut *DUMPED_TARGETS.lock().unwrap_or_else(|e| e.into_inner()));
    let Some(host) = crate::host::host() else { return };
    for (i, (resource, copy)) in targets.iter().enumerate() {
        let texture = &copy.texture;
        let d = unsafe { texture.GetDesc() };
        if d.SampleDesc.Count > 1 || d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D {
            continue;
        }
        dump_render_target(host, copy, frame, i, *resource as crate::device::object::This, &d);
    }
    #[cfg(feature = "diagnostics")]
    write_cell_dump(frame);
    #[cfg(feature = "diagnostics")]
    write_byte_dump(frame);
    #[cfg(feature = "diagnostics")]
    after::write(frame);
}

#[cfg(feature = "diagnostics")]
pub(crate) struct ByteDumpRequest {
    pub(crate) hash: String,
    pub(crate) follows: Vec<IndirectRead>,
}

#[cfg(feature = "diagnostics")]
pub(crate) struct IndirectRead {
    pub(crate) target: String,
    pub(crate) source: String,
    pub(crate) word: u64,
    pub(crate) shift: u32,
    pub(crate) mask: u64,
    pub(crate) scale: u64,
    pub(crate) len: u64,
    pub(crate) count: u64,
    pub(crate) stride: u64,
    pub(crate) pick: Option<HeapSlotPick>,
}

#[cfg(feature = "diagnostics")]
pub(crate) const INDIRECT_READ_ELEMENTS_MAX: u64 = 1 << 16;

#[cfg(feature = "diagnostics")]
pub(crate) struct HeapSlotPick {
    pub(crate) user: u32,
    pub(crate) slot_mask: u64,
    pub(crate) shift: u32,
    pub(crate) element_mask: u64,
}

#[cfg(feature = "diagnostics")]
pub(crate) const INDIRECT_READ_BYTES_MAX: u64 = 1 << 20;

#[cfg(feature = "diagnostics")]
fn parse_byte_dump_switch() -> &'static [ByteDumpRequest] {
    static BYTE_DUMP_REQUESTS: std::sync::OnceLock<Vec<ByteDumpRequest>> = std::sync::OnceLock::new();
    BYTE_DUMP_REQUESTS.get_or_init(|| {
        let text = std::env::var("KELVAROQ_DUMP_DRAW_BYTES").unwrap_or_default();
        let view = |v: &str| {
            let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
            v.strip_prefix("root").is_some_and(number)
                || v.strip_prefix('u').is_some_and(number)
                || v.strip_prefix('s').and_then(|r| r.split_once('+')).is_some_and(|(a, b)| number(a) && number(b))
        };
        let follow = |f: &str| -> Option<IndirectRead> {
            let (f, count, stride) = match f.split_once('^') {
                Some((f, repeat)) => {
                    let (count, stride) = repeat.split_once('/')?;
                    let count = count.parse::<u64>().ok().filter(|&c| c != 0)?.min(INDIRECT_READ_ELEMENTS_MAX);
                    (f, count, stride.parse::<u64>().ok()?)
                }
                None => (f, 1, 0),
            };
            let (f, len) = match f.split_once('#') {
                Some((f, len)) => (f, len.parse::<u64>().ok().filter(|&l| l != 0)?.min(INDIRECT_READ_BYTES_MAX)),
                None => (f, 64),
            };
            let (target, rest) = f.split_once('@')?;
            if target == "heap" {
                let (rest, scale) = rest.split_once('*').unwrap_or((rest, "1"));
                let (user, rest) = rest.strip_prefix('u')?.split_once('&')?;
                let (slot_mask, rest) = rest.split_once(">>")?;
                let (shift, element_mask) = rest.split_once('&')?;
                if count != 1 {
                    return None;
                }
                return Some(IndirectRead {
                    target: target.to_owned(),
                    source: format!("u{user}"),
                    word: 0,
                    shift: 0,
                    mask: u64::from(u32::MAX),
                    scale: scale.parse().ok()?,
                    len,
                    count,
                    stride,
                    pick: Some(HeapSlotPick {
                        user: user.parse().ok()?,
                        slot_mask: slot_mask.parse().ok()?,
                        shift: shift.parse().ok().filter(|&s| s < 32)?,
                        element_mask: element_mask.parse().ok()?,
                    }),
                });
            }
            let (source, rest) = rest.rsplit_once('.')?;
            let (rest, scale) = rest.split_once('*').unwrap_or((rest, "1"));
            let (rest, mask) = match rest.split_once('&') {
                Some((rest, mask)) => (rest, mask.parse().ok()?),
                None => (rest, u64::from(u32::MAX)),
            };
            let (word, shift) = match rest.split_once(">>") {
                Some((word, shift)) => (word, shift.parse().ok().filter(|&s| s < 32)?),
                None => (rest, 0),
            };
            let follow = IndirectRead {
                target: target.to_owned(),
                source: source.to_owned(),
                word: word.parse().ok()?,
                shift,
                mask,
                scale: scale.parse().ok()?,
                len,
                count,
                stride,
                pick: None,
            };
            ((target == "slot" || view(target)) && view(source)).then_some(follow)
        };
        let mut out = Vec::new();
        for entry in text.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            let mut parts = entry.split(':');
            let hash = parts.next().unwrap_or_default().to_ascii_lowercase();
            let mut follows = Vec::new();
            for f in parts {
                match follow(f) {
                    Some(f) => follows.push(f),
                    None => tracing::warn!(
                        entry,
                        follow = f,
                        "KELVAROQ_DUMP_DRAW_BYTES: a follow is \
                         <view or slot>@<view>.<word>[>><shift>][&<mask>][*<scale>][#<bytes>][^<count>/<stride>], \
                         views s<slot>+<dword>, root<slot> or u<index>, or \
                         heap@u<index>&<slot mask>>><shift>&<element mask>[*<scale>][#<bytes>] (numbers decimal); \
                         this one is left out"
                    ),
                }
            }
            out.push(ByteDumpRequest { hash, follows });
        }
        if !out.is_empty() {
            tracing::debug!(
                programs = out.len(),
                "KELVAROQ_DUMP_DRAW_BYTES: in dumped frames, the draws of these programs get the first bytes of each \
                 buffer they read, host copy and title memory, in frame-<n>-bytes.txt"
            );
        }
        out
    })
}

#[cfg(feature = "diagnostics")]
pub(crate) fn query_byte_dumps() -> Option<&'static [ByteDumpRequest]> {
    let wanted = parse_byte_dump_switch();
    (!wanted.is_empty() && wants_full_dump(crate::submission::queue::presented() + 1)).then_some(wanted)
}

#[cfg(feature = "diagnostics")]
pub(crate) const BYTE_DUMP_SLOT_BYTES: u64 = 2048;
#[cfg(feature = "diagnostics")]
const BYTE_DUMP_SLOT_COUNT: u64 = 1 << 12;

#[cfg(feature = "diagnostics")]
pub(crate) struct ByteDumpView {
    pub(crate) label: String,
    pub(crate) address: u64,
    pub(crate) len: u64,
    pub(crate) note: String,
    pub(crate) host: Result<(ID3D12Resource, u64, String, u64), String>,
}

#[cfg(feature = "diagnostics")]
struct ByteDumpRead {
    label: String,
    address: u64,
    len: u64,
    note: String,
    title: Option<Vec<u8>>,
    host: Result<(u64, u64, String), String>,
}

#[cfg(feature = "diagnostics")]
struct ByteDumpState {
    buffer: ID3D12Resource,
    next: u64,
    draws: Vec<(u64, u64, String, Vec<String>, Vec<ByteDumpRead>)>,
    full: u64,
}

#[cfg(feature = "diagnostics")]
static BYTE_DUMP_STATE: std::sync::Mutex<Option<ByteDumpState>> = std::sync::Mutex::new(None);

#[cfg(feature = "diagnostics")]
pub(crate) fn capture_draw_bytes(
    list: &crate::host::HostList,
    op: u64,
    stage: String,
    notes: Vec<String>,
    views: Vec<ByteDumpView>,
) {
    let window = crate::submission::queue::presented() + 1;
    let frame = resolve_capture_frame(window).unwrap_or(window);
    let mut guard = BYTE_DUMP_STATE.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: BYTE_DUMP_SLOT_BYTES * BYTE_DUMP_SLOT_COUNT,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let mut buffer: Option<ID3D12Resource> = None;
        let Some(host) = crate::host::host() else { return };
        let made = unsafe {
            host.device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut buffer,
            )
        };
        let Some(buffer) = buffer.filter(|_| made.is_ok()) else {
            tracing::warn!("KELVAROQ_DUMP_DRAW_BYTES: the readback buffer could not be made");
            return;
        };
        crate::memory::host_pools::committed(crate::memory::host_pools::Pool::Diagnostics, &heap, &buffer);
        *guard = Some(ByteDumpState { buffer, next: 0, draws: Vec::new(), full: 0 });
    }
    let Some(bytes) = guard.as_mut() else { return };
    let mut barrier = false;
    let mut reads = Vec::with_capacity(views.len());
    for v in views {
        let len = v.len.min(BYTE_DUMP_SLOT_BYTES);
        let mut title = vec![0u8; len as usize];
        let title = (v.address != 0 && crate::host::read_title(v.address as *const u8, &mut title)).then_some(title);
        let host = v.host.and_then(|(buffer, offset, what, held)| {
            let width = unsafe { buffer.GetDesc() }.Width;
            let n = len.min(width.saturating_sub(offset)).min(held);
            if n == 0 {
                return Err(format!("{what}: offset {offset:#x} past its end ({width:#x}), or nothing held there"));
            }
            if bytes.next >= BYTE_DUMP_SLOT_COUNT {
                bytes.full += 1;
                return Err(format!("{what}: no room left in the readback buffer"));
            }
            let slot = bytes.next;
            bytes.next += 1;
            if !barrier {
                crate::submission::barriers::wait(list, crate::submission::barriers::Wait::Dump);
                barrier = true;
            }
            unsafe { list.list.CopyBufferRegion(&bytes.buffer, slot * BYTE_DUMP_SLOT_BYTES, &buffer, offset, n) };
            Ok((slot, n, format!("{what}+{offset:#x}")))
        });
        reads.push(ByteDumpRead { label: v.label, address: v.address, len, note: v.note, title, host });
    }
    bytes.draws.push((frame, op, stage, notes, reads));
}

#[cfg(feature = "diagnostics")]
fn write_byte_dump(frame: u64) {
    use std::fmt::Write as _;
    use std::io::Write as _;
    let mut guard = BYTE_DUMP_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let (Some(bytes), Some(capture_folder)) = (guard.as_mut(), capture_folder()) else { return };
    let (mut mine, later): (Vec<_>, Vec<_>) = bytes.draws.drain(..).partition(|d| d.0 <= frame);
    bytes.draws = later;
    let full = std::mem::take(&mut bytes.full);
    let used = bytes.next;
    if bytes.draws.is_empty() {
        bytes.next = 0;
    }
    if mine.is_empty() {
        return;
    }
    mine.sort_by_key(|d| d.1);
    let mut data = std::ptr::null_mut();
    let host: &[u8] = unsafe {
        if bytes.buffer.Map(0, None, Some(&mut data)).is_err() {
            tracing::warn!(frame, "KELVAROQ_DUMP_DRAW_BYTES: the readback buffer could not be mapped");
            return;
        }
        std::slice::from_raw_parts(data.cast::<u8>(), (BYTE_DUMP_SLOT_BYTES * used) as usize)
    };
    let words = |b: &[u8]| {
        let mut s = String::new();
        for w in b.chunks(4) {
            match <[u8; 4]>::try_from(w) {
                Ok(w) => {
                    let _ = write!(s, " {:08x}", u32::from_le_bytes(w));
                }
                Err(_) => {
                    s.push(' ');
                    for byte in w {
                        let _ = write!(s, "{byte:02x}");
                    }
                }
            }
        }
        s
    };
    let (mut views, mut unread, mut untitled, mut differ) = (0u64, 0u64, 0u64, 0u64);
    let mut text = String::new();
    for (_, op, stage, notes, reads) in &mine {
        let _ = writeln!(text, "op {op} stage {stage}");
        for n in notes {
            let _ = writeln!(text, "  {n}");
        }
        for r in reads {
            views += 1;
            let ours = r.host.as_ref().ok().map(|&(slot, n, _)| {
                let at = (slot * BYTE_DUMP_SLOT_BYTES) as usize;
                &host[at..at + n as usize]
            });
            let _ = write!(text, "  {} {:#x} {} bytes", r.label, r.address, r.len);
            if !r.note.is_empty() {
                let _ = write!(text, " ({})", r.note);
            }
            match (&r.title, ours, &r.host) {
                (Some(title), Some(ours), Ok((_, _, what))) => {
                    let common = title.len().min(ours.len());
                    let different = (0..common).filter(|&i| title[i] != ours[i]).count();
                    if different == 0 {
                        let cut = if ours.len() < title.len() { " (host cut at the end of what it holds)" } else { "" };
                        let _ = writeln!(text, " host {what}: same{cut}\n    both {}", words(title));
                    } else {
                        differ += 1;
                        let _ = writeln!(
                            text,
                            " host {what}: DIFFERS ({different} of {common} bytes)\n    title{}\n    host {}",
                            words(title),
                            words(ours)
                        );
                    }
                }
                (title, ours, host) => {
                    let host_what = match host {
                        Ok((_, _, what)) => format!("host {what}"),
                        Err(why) => {
                            unread += 1;
                            format!("host not read: {why}")
                        }
                    };
                    if title.is_none() {
                        untitled += 1;
                    }
                    let _ = writeln!(text, " {host_what}; title {}", if title.is_some() { "read" } else { "unreadable" });
                    if let Some(title) = title {
                        let _ = writeln!(text, "    title{}", words(title));
                    }
                    if let Some(ours) = ours {
                        let _ = writeln!(text, "    host {}", words(ours));
                    }
                }
            }
        }
    }
    unsafe { bytes.buffer.Unmap(0, None) };
    let draws = mine.len();
    tracing::debug!(
        frame,
        draws,
        views,
        host_not_read = unread,
        title_unreadable = untitled,
        differ,
        no_room = full,
        "draw bytes (KELVAROQ_DUMP_DRAW_BYTES): draws and views recorded, views whose host bytes could not be read, \
         whose title bytes could not, and whose two copies differ"
    );
    let Ok(mut file) = std::fs::File::create(capture_folder.join(format!("frame-{frame}-bytes.txt"))) else { return };
    let _ = writeln!(
        file,
        "draw bytes (KELVAROQ_DUMP_DRAW_BYTES): per draw (its line in frame-{frame}-ops.txt), the first bytes of each \
         buffer its program reads: title memory when the draw was recorded, the host copy read back on the draw's \
         list before it; words are 32-bit little-endian. The host copy is the one the layer's lookup gives now: a \
         host slot made earlier from another copy, or left null, is not seen here. A `slot@` line says what the host's \
         view heap slot at an index the title's words give holds when the draw is recorded (NULL: no resource, reads \
         zeros); slots waiting for a texture's host copy are made later, at submission\n{draws} draws, {views} views, {unread} host not read, \
         {untitled} title unreadable, {differ} differ, {full} not read for want of room"
    );
    let _ = file.write_all(text.as_bytes());
}

#[cfg(feature = "diagnostics")]
const CELL_GRID: (u32, u32) = (8, 6);
#[cfg(feature = "diagnostics")]
const CELL_SLOT_COUNT: u64 = 1 << 20;

#[cfg(feature = "diagnostics")]
struct CellProbeState {
    buffer: ID3D12Resource,
    next: u64,
    draws: Vec<(u64, u64, usize, u64, u64)>,
    full: u64,
}

#[cfg(feature = "diagnostics")]
static CELL_PROBE_STATE: std::sync::Mutex<Option<CellProbeState>> = std::sync::Mutex::new(None);

#[cfg(feature = "diagnostics")]
pub(crate) fn sample_cell_grid(list: &ID3D12GraphicsCommandList, texture: &ID3D12Resource) -> Option<u64> {
    if !wants_full_dump(crate::submission::queue::presented() + 1) {
        return None;
    }
    let d = unsafe { texture.GetDesc() };
    if !matches!(d.Format.0, 27..=29 | 87 | 90 | 91)
        || d.SampleDesc.Count != 1
        || d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || d.Width < 64
        || d.Height < 64
    {
        return None;
    }
    let n = u64::from(CELL_GRID.0 * CELL_GRID.1);
    let (buffer, base) = {
        let mut cells = CELL_PROBE_STATE.lock().unwrap_or_else(|e| e.into_inner());
        if cells.is_none() {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: READBACK_PIXEL_STRIDE * CELL_SLOT_COUNT,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
            let mut buffer: Option<ID3D12Resource> = None;
            unsafe {
                crate::host::host()?
                    .device
                    .CreateCommittedResource(
                        &heap,
                        D3D12_HEAP_FLAG_NONE,
                        &desc,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        None,
                        &mut buffer,
                    )
                    .ok()?;
            }
            crate::memory::host_pools::committed(crate::memory::host_pools::Pool::Diagnostics, &heap, buffer.as_ref()?);
            *cells = Some(CellProbeState { buffer: buffer?, next: 0, draws: Vec::new(), full: 0 });
        }
        let cells = cells.as_mut()?;
        if cells.next + n > CELL_SLOT_COUNT {
            cells.full += 1;
            return None;
        }
        cells.next += n;
        (cells.buffer.clone(), cells.next - n)
    };
    const RENDER_TARGET_STATE_BITS: u32 = 0x4;
    let [read, back] = crate::submission::barriers::read_first(texture, RENDER_TARGET_STATE_BITS, false)?;
    unsafe {
        crate::submission::barriers::record_textures(list, &[read]);
        for i in 0..CELL_GRID.0 * CELL_GRID.1 {
            let (x, y) = (
                (2 * (i % CELL_GRID.0) + 1) * d.Width as u32 / (2 * CELL_GRID.0),
                (2 * (i / CELL_GRID.0) + 1) * d.Height / (2 * CELL_GRID.1),
            );
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&buffer),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: READBACK_PIXEL_STRIDE * (base + u64::from(i)),
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: d.Format,
                            Width: 1,
                            Height: 1,
                            Depth: 1,
                            RowPitch: 256,
                        },
                    },
                },
            };
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(texture),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let pixel = D3D12_BOX { left: x, top: y, front: 0, right: x + 1, bottom: y + 1, back: 1 };
            list.CopyTextureRegion(&to, 0, 0, 0, &from, Some(&pixel));
        }
        crate::submission::barriers::record_textures(list, &[back]);
    }
    Some(base)
}

#[cfg(feature = "diagnostics")]
pub(crate) fn record_draw_cells(op: u64, target: usize, before: u64, after: u64) {
    let window = crate::submission::queue::presented() + 1;
    let frame = resolve_capture_frame(window).unwrap_or(window);
    if let Some(cells) = CELL_PROBE_STATE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        cells.draws.push((frame, op, target, before, after));
    }
}

#[cfg(feature = "diagnostics")]
fn write_cell_dump(frame: u64) {
    use std::io::Write;
    let mut guard = CELL_PROBE_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let (Some(cells), Some(capture_folder)) = (guard.as_mut(), capture_folder()) else { return };
    let (mine, later): (Vec<_>, Vec<_>) = cells.draws.drain(..).partition(|d| d.0 <= frame);
    cells.draws = later;
    let full = std::mem::take(&mut cells.full);
    let used = cells.next;
    if cells.draws.is_empty() {
        cells.next = 0;
    }
    if mine.is_empty() {
        return;
    }
    let Ok(mut file) = std::fs::File::create(capture_folder.join(format!("frame-{frame}-cells.txt"))) else { return };
    let mut data = std::ptr::null_mut();
    unsafe {
        if cells.buffer.Map(0, None, Some(&mut data)).is_err() {
            return;
        }
        let bytes = std::slice::from_raw_parts(data.cast::<u8>(), (READBACK_PIXEL_STRIDE * used) as usize);
        let at = |slot: u64| {
            let o = (READBACK_PIXEL_STRIDE * slot) as usize;
            u32::from_be_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
        };
        let _ = writeln!(
            file,
            "grid {}x{} of each draw's first target; {} draws read, {} not for want of slots",
            CELL_GRID.0,
            CELL_GRID.1,
            mine.len(),
            full
        );
        for &(_, op, target, before, after) in &mine {
            let changed: Vec<String> = (0..u64::from(CELL_GRID.0 * CELL_GRID.1))
                .filter(|&i| at(before + i) != at(after + i))
                .map(|i| format!("{i}:{:08x}>{:08x}", at(before + i), at(after + i)))
                .collect();
            if !changed.is_empty() {
                let _ = writeln!(file, "{op} {target:#x} {}", changed.join(" "));
            }
        }
        cells.buffer.Unmap(0, None);
    }
}

#[cfg(feature = "diagnostics")]
fn dump_render_target(
    host: &crate::host::Host,
    copy: &crate::textures::resource::HostTexture,
    frame: u64,
    i: usize,
    resource: crate::device::object::This,
    d: &D3D12_RESOURCE_DESC,
) {
    let Ok(list) = host.new_list() else { return };
    let texture = &copy.texture;
    let (there, back) = crate::submission::barriers::bracket(copy, crate::submission::barriers::ACCESS_COPY_SOURCE);
    let read = {
        crate::submission::barriers::record_textures(&list.list, &there);
        let read = record_texture_readback(&host.device, &list.list, texture);
        let stencil = (matches!(d.Format.0, 19..=22 | 44..=47)
            && d.MipLevels == 1
            && d.DepthOrArraySize == 1)
            .then(|| record_subresource_readback(&host.device, &list.list, texture, 1))
            .flatten();
        crate::submission::barriers::record_textures(&list.list, &back);
        (read, stencil)
    };
    let (read, stencil) = read;
    list.close();
    host.execute(&[&list]);
    if let Some((buffer, footprint)) = stencil {
        log_stencil_values(&buffer, &footprint, frame, resource);
    }
    let Some((buffer, footprint)) = read else { return };
    let f = footprint.Footprint;
    let mut data = std::ptr::null_mut();
    unsafe {
        if buffer.Map(0, None, Some(&mut data)).is_err() {
            return;
        }
        let pitch = f.RowPitch as usize;
        let rows = std::slice::from_raw_parts(data.cast::<u8>(), pitch * f.Height as usize);
        if matches!(d.Format.0, 44..=47) {
            let mut depths = std::collections::HashMap::<u32, u32>::new();
            let mut tops = std::collections::HashMap::<u32, u32>::new();
            for y in 0..f.Height as usize {
                for x in 0..f.Width as usize {
                    let at = y * pitch + x * 4;
                    let w = u32::from_le_bytes(rows[at..at + 4].try_into().unwrap_or([0; 4]));
                    *depths.entry(w & 0xff_ffff).or_default() += 1;
                    *tops.entry(w >> 24).or_default() += 1;
                }
            }
            let most = |m: std::collections::HashMap<u32, u32>| {
                let mut v: Vec<(u32, u32)> = m.into_iter().collect();
                v.sort_by_key(|e| std::cmp::Reverse(e.1));
                (v.len(), v.into_iter().take(12).collect::<Vec<_>>())
            };
            tracing::debug!(?resource, depths = ?most(depths), top_bytes = ?most(tops), "capture: a 24-bit depth plane's values (value, texels)");
        }
        if let Some(rgba) = convert_to_rgba8(f.Format.0 as u32, f.Width as usize, f.Height as usize, pitch, rows) {
            let name = format!(
                "frame-{frame}-{i:02}-{resource:?}-{}x{}-f{}",
                d.Width, d.Height, d.Format.0
            );
            save_named_png(&name, f.Width, f.Height, f.Width as usize * 4, Texels::Rgba8, &rgba);
        } else {
            tracing::debug!(format = f.Format.0, ?resource, "capture: a target not dumped, for its format");
        }
        buffer.Unmap(0, None);
    }
}

#[cfg(feature = "diagnostics")]
fn log_stencil_values(
    buffer: &ID3D12Resource,
    footprint: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    frame: u64,
    resource: crate::device::object::This,
) {
    let f = footprint.Footprint;
    let (w, h, pitch) = (f.Width as usize, f.Height as usize, f.RowPitch as usize);
    let mut data = std::ptr::null_mut();
    unsafe {
        if h == 0 || w == 0 || buffer.Map(0, None, Some(&mut data)).is_err() {
            return;
        }
        let rows = std::slice::from_raw_parts(data.cast::<u8>(), pitch * (h - 1) + w);
        let mut values = [0u32; 256];
        let mut bits = [0u32; 8];
        let mut inside = [u32::MAX, u32::MAX, 0, 0];
        for y in 0..h {
            for (x, &v) in rows[y * pitch..y * pitch + w].iter().enumerate() {
                values[usize::from(v)] += 1;
                for (bit, count) in bits.iter_mut().enumerate() {
                    *count += u32::from(v >> bit & 1);
                }
                if v & 8 != 0 {
                    inside = [
                        inside[0].min(x as u32),
                        inside[1].min(y as u32),
                        inside[2].max(x as u32),
                        inside[3].max(y as u32),
                    ];
                }
            }
        }
        let mut most: Vec<(usize, u32)> = values
            .iter()
            .copied()
            .enumerate()
            .filter(|v| v.1 != 0)
            .collect();
        most.sort_by_key(|v| std::cmp::Reverse(v.1));
        most.truncate(16);
        tracing::debug!(
            frame,
            ?resource,
            width = w,
            height = h,
            values = ?most,
            texels_with_bit = ?bits,
            bit3_box = ?inside,
            "capture: a stencil plane's values (value, texels)"
        );
        buffer.Unmap(0, None);
    }
}

#[cfg(feature = "diagnostics")]
fn widen_half_float(h: u16) -> f32 {
    let (sign, exp, man) = ((h >> 15) as u32, ((h >> 10) & 0x1f) as i32, (h & 0x3ff) as f32);
    let v = match exp {
        0 => man * 2f32.powi(-24),
        31 if man == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        e => (1.0 + man / 1024.0) * 2f32.powi(e - 15),
    };
    if sign == 1 { -v } else { v }
}

#[cfg(feature = "diagnostics")]
fn decode_small_float(bits: u32, man: u32) -> f32 {
    let (exp, m) = ((bits >> man) & 0x1f, (bits & ((1 << man) - 1)) as f32);
    match exp {
        0 => m / (1 << man) as f32 * 2f32.powi(-14),
        31 if m == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        e => (1.0 + m / (1 << man) as f32) * 2f32.powi(e as i32 - 15),
    }
}

#[cfg(feature = "diagnostics")]
fn convert_to_rgba8(format: u32, w: usize, h: usize, pitch: usize, rows: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(w * h * 4);
    let px = |x: usize, y: usize, n: usize| &rows[y * pitch + x * n..][..n];
    let u16_at = |b: &[u8], i: usize| u16::from_le_bytes([b[2 * i], b[2 * i + 1]]);
    let u32_at = |b: &[u8], i: usize| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap_or([0; 4]));
    type TexelDecoder = Box<dyn Fn(&[u8]) -> [f32; 3]>;
    let (n, decode): (usize, TexelDecoder) = match format {
        27..=32 => {
            for y in 0..h {
                for x in 0..w {
                    let p = px(x, y, 4);
                    out.extend([p[0], p[1], p[2], 255]);
                }
            }
            return Some(out);
        }
        87 | 88 | 90..=93 => {
            for y in 0..h {
                for x in 0..w {
                    let p = px(x, y, 4);
                    out.extend([p[2], p[1], p[0], 255]);
                }
            }
            return Some(out);
        }
        23..=25 | 89 => (4, Box::new(move |b| {
            let v = u32_at(b, 0);
            [(v & 0x3ff) as f32, (v >> 10 & 0x3ff) as f32, (v >> 20 & 0x3ff) as f32]
        })),
        26 => (4, Box::new(move |b| {
            let v = u32_at(b, 0);
            [decode_small_float(v & 0x7ff, 6), decode_small_float(v >> 11 & 0x7ff, 6), decode_small_float(v >> 22, 5)]
        })),
        9..=10 => (8, Box::new(move |b| [widen_half_float(u16_at(b, 0)), widen_half_float(u16_at(b, 1)), widen_half_float(u16_at(b, 2))])),
        11..=14 => (8, Box::new(move |b| [0, 1, 2].map(|i| f32::from(u16_at(b, i))))),
        33..=34 => (4, Box::new(move |b| [widen_half_float(u16_at(b, 0)), widen_half_float(u16_at(b, 1)), 0.0])),
        1..=2 => (16, Box::new(move |b| {
            [0, 1, 2].map(|i| f32::from_bits(u32_at(b, i)))
        })),
        15..=16 => (8, Box::new(move |b| [f32::from_bits(u32_at(b, 0)), f32::from_bits(u32_at(b, 1)), 0.0])),
        35..=38 => (4, Box::new(move |b| [f32::from(u16_at(b, 0)), f32::from(u16_at(b, 1)), 0.0])),
        48..=52 => (2, Box::new(move |b| [f32::from(b[0]), f32::from(b[1]), 0.0])),
        39..=43 => (4, Box::new(move |b| [f32::from_bits(u32_at(b, 0)); 3])),
        19..=22 => (8, Box::new(move |b| [f32::from_bits(u32_at(b, 0)); 3])),
        44..=47 => (4, Box::new(move |b| [(u32_at(b, 0) & 0xff_ffff) as f32; 3])),
        53..=54 => (2, Box::new(move |b| [widen_half_float(u16_at(b, 0)); 3])),
        55..=59 => (2, Box::new(move |b| [f32::from(u16_at(b, 0)); 3])),
        60..=65 => (1, Box::new(move |b| [f32::from(b[0]); 3])),
        _ => return None,
    };
    let values: Vec<[f32; 3]> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| decode(px(x, y, n)))
        .collect();
    let grey = matches!(format, 19..=22 | 39..=47 | 53..=65);
    let finite = values.iter().flatten().copied().filter(|v| v.is_finite());
    let (low, high) = if grey {
        finite.fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)))
    } else {
        (0.0, finite.fold(0.0f32, f32::max))
    };
    let range = (high - low).max(1e-20);
    let above = values.iter().filter(|v| v.iter().any(|c| c.is_finite() && *c > low)).count();
    let nonzero_percent = above as f32 * 100.0 / values.len().max(1) as f32;
    let share = |of: fn(&f32) -> bool| {
        values.iter().filter(|v| v.iter().any(of)).count() as f32 * 100.0 / values.len().max(1) as f32
    };
    let (nan_percent, infinite_percent) = (share(|c| c.is_nan()), share(|c| c.is_infinite()));
    tracing::debug!(format, low, high, nonzero_percent, nan_percent, infinite_percent, "capture: a target's values");
    if matches!(format, 1..=2 | 9..=10) && w * h <= 16 {
        for y in 0..h {
            for x in 0..w {
                let b = px(x, y, n);
                let texel: [f32; 4] = if n == 16 {
                    [0, 1, 2, 3].map(|i| f32::from_bits(u32_at(b, i)))
                } else {
                    [0, 1, 2, 3].map(|i| widen_half_float(u16_at(b, i)))
                };
                tracing::debug!(format, x, y, ?texel, "capture: a target's texel");
            }
        }
    }
    if format == 42 {
        let (mut set, mut packed_high) = (0usize, 0f32);
        for y in 0..h {
            for x in 0..w {
                let v = u32_at(px(x, y, 4), 0);
                set += usize::from(v != 0);
                let scale = 2f32.powi((v >> 27) as i32 - 24);
                for k in 0..3 {
                    packed_high = packed_high.max((v >> (9 * k) & 0x1ff) as f32 * scale);
                }
            }
        }
        let nonzero_bits_percent = set as f32 * 100.0 / (w * h).max(1) as f32;
        tracing::debug!(format, nonzero_bits_percent, packed_high, "capture: a target's values as packed light");
        let mut classes = [0usize; 6];
        let mut highest_below_ones = 0u32;
        for y in 0..h {
            for x in 0..w {
                let v = u32_at(px(x, y, 4), 0);
                classes[match v {
                    0 => 0,
                    1..=15 => 1,
                    16..=255 => 2,
                    256..=0x00ff_ffff => 3,
                    u32::MAX => 5,
                    _ => 4,
                }] += 1;
                if v != u32::MAX {
                    highest_below_ones = highest_below_ones.max(v);
                }
            }
        }
        tracing::debug!(
            format,
            width = w,
            height = h,
            zero = classes[0],
            one_to_15 = classes[1],
            to_255 = classes[2],
            to_24_bits = classes[3],
            larger = classes[4],
            all_ones = classes[5],
            highest_below_ones,
            "capture: a target's values as words"
        );
    }
    let curved = matches!(format, 1..=2 | 9..=10 | 26);
    for v in values {
        if v.iter().any(|c| c.is_nan()) {
            out.extend([255, 0, 255, 255]);
            continue;
        }
        if v.iter().any(|c| c.is_infinite()) {
            out.extend([0, 255, 255, 255]);
            continue;
        }
        let c = v.map(|c| {
            let t = ((c - low) / range).clamp(0.0, 1.0);
            ((if curved { t.cbrt() } else { t }) * 255.0) as u8
        });
        out.extend([c[0], c[1], c[2], 255]);
    }
    Some(out)
}

#[cfg(feature = "diagnostics")]
const PROBE_GRID_SIDE: u32 = 4;
#[cfg(feature = "diagnostics")]
const READBACK_PIXEL_STRIDE: u64 = 512;

#[cfg(feature = "diagnostics")]
pub(crate) fn record_black_probe(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    texture: &ID3D12Resource,
) -> Option<ID3D12Resource> {
    let d = unsafe { texture.GetDesc() };
    if !matches!(d.Format.0, 27..=29 | 87 | 90 | 91) {
        return None;
    }
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: READBACK_PIXEL_STRIDE * u64::from(PROBE_GRID_SIDE * PROBE_GRID_SIDE),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_READBACK,
        ..Default::default()
    };
    let mut buffer: Option<ID3D12Resource> = None;
    unsafe {
        device
            .CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut buffer,
            )
            .ok()?;
        let buffer = buffer?;
        crate::memory::host_pools::committed(crate::memory::host_pools::Pool::Diagnostics, &heap, &buffer);
        for i in 0..PROBE_GRID_SIDE * PROBE_GRID_SIDE {
            let (x, y) = (
                (2 * (i % PROBE_GRID_SIDE) + 1) * d.Width as u32 / (2 * PROBE_GRID_SIDE),
                (2 * (i / PROBE_GRID_SIDE) + 1) * d.Height / (2 * PROBE_GRID_SIDE),
            );
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&buffer),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: READBACK_PIXEL_STRIDE * u64::from(i),
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: d.Format,
                            Width: 1,
                            Height: 1,
                            Depth: 1,
                            RowPitch: 256,
                        },
                    },
                },
            };
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(texture),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    SubresourceIndex: 0,
                },
            };
            let pixel = D3D12_BOX {
                left: x,
                top: y,
                front: 0,
                right: x + 1,
                bottom: y + 1,
                back: 1,
            };
            list.CopyTextureRegion(&to, 0, 0, 0, &from, Some(&pixel));
        }
        Some(buffer)
    }
}

pub(crate) fn probe_dark(level: u8) -> bool {
    level < 8
}

#[cfg(any(feature = "diagnostics", test))]
pub(super) fn probe_peak(bytes: &[u8], stride: usize) -> Option<u8> {
    bytes
        .chunks_exact(stride)
        .flat_map(|pixel| pixel[..3].iter().copied())
        .max()
}

#[cfg(feature = "diagnostics")]
pub(crate) fn probe_level(buffer: &ID3D12Resource) -> Option<u8> {
    let mut data = std::ptr::null_mut();
    unsafe {
        if buffer.Map(0, None, Some(&mut data)).is_err() {
            return None;
        }
        let bytes =
            std::slice::from_raw_parts(data.cast::<u8>(), (READBACK_PIXEL_STRIDE * u64::from(PROBE_GRID_SIDE * PROBE_GRID_SIDE)) as usize);
        let level = probe_peak(bytes, READBACK_PIXEL_STRIDE as usize);
        buffer.Unmap(0, None);
        let level = level?;
        let mut levels = PROBE_LEVELS.lock().unwrap_or_else(|e| e.into_inner());
        if levels.len() == 12 {
            levels.pop_front();
        }
        levels.push_back(level);
        Some(level)
    }
}

#[cfg(feature = "diagnostics")]
static PROBE_LEVELS: std::sync::Mutex<std::collections::VecDeque<u8>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

#[cfg(feature = "diagnostics")]
pub(crate) fn recent_probe_levels() -> Vec<u8> {
    let levels = PROBE_LEVELS.lock().unwrap_or_else(|e| e.into_inner());
    levels.iter().copied().collect()
}
