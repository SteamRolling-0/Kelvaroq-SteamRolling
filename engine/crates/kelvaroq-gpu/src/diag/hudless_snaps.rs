// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::diag::snaps::{self, Writer};
use crate::host::transition;

const IN_FLIGHT: u64 = 2;

const DIFFERS: u32 = 24;

struct Setup {
    folder: PathBuf,
    every: Duration,
    most: u64,
}

fn setup() -> Option<&'static Setup> {
    static SETUP: OnceLock<Option<Setup>> = OnceLock::new();
    SETUP
        .get_or_init(|| {
            let folder = PathBuf::from(std::env::var_os("KELVAROQ_FG_HUDLESS_SNAPS")?);
            let number = |name: &str, default: u64| {
                std::env::var(name).ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(default)
            };
            let every = Duration::from_millis(number("KELVAROQ_FG_HUDLESS_SNAPS_MS", 3000).max(100));
            let most = number("KELVAROQ_FG_HUDLESS_SNAPS_MAX", 20);
            if let Err(e) = std::fs::create_dir_all(&folder) {
                tracing::warn!(error = %e, folder = %folder.display(), "hudless snapshots: no folder; none taken");
                return None;
            }
            base();
            tracing::info!(
                folder = %folder.display(),
                every_ms = every.as_millis() as u64,
                most,
                "hudless snapshots: the title's picture beside its picture without the interface, as frame generation \
                 is given them, from the world's first frame (KELVAROQ_FG_HUDLESS_SNAPS)"
            );
            Some(Setup { folder, every, most })
        })
        .as_ref()
}

fn base() -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(Instant::now)
}

static LAST: AtomicU64 = AtomicU64::new(0);
static TAKEN: AtomicU64 = AtomicU64::new(0);
static FLYING: AtomicU64 = AtomicU64::new(0);

pub(crate) fn due() -> bool {
    let Some(setup) = setup() else { return false };
    if !crate::diag::capture::scene_shown() || TAKEN.load(Relaxed) >= setup.most || FLYING.load(Relaxed) >= IN_FLIGHT {
        return false;
    }
    let last = LAST.load(Relaxed);
    last == 0 || (base().elapsed().as_nanos() as u64).saturating_sub(last) >= setup.every.as_nanos() as u64
}

struct Readback {
    buffer: ID3D12Resource,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
}

pub(crate) struct Pair {
    picture: Readback,
    hudless: Readback,
    bgra: bool,
    at: Duration,
}

fn read_back(device: &ID3D12Device, list: &ID3D12GraphicsCommandList, from: &ID3D12Resource, desc: &D3D12_RESOURCE_DESC) -> Option<Readback> {
    let (buffer, footprint) = snaps::read_back_buffer(device, desc)?;
    unsafe { snaps::record_copy(list, from, &buffer, footprint) };
    Some(Readback { buffer, footprint })
}

pub(crate) fn record(device: &ID3D12Device, list: &ID3D12GraphicsCommandList, picture: &ID3D12Resource, hudless: &ID3D12Resource) -> Option<Pair> {
    let (desc, other) = unsafe { (picture.GetDesc(), hudless.GetDesc()) };
    let bgra = match desc.Format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => false,
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => true,
        _ => return None,
    };
    if (desc.Width, desc.Height, desc.Format) != (other.Width, other.Height, other.Format) {
        return None;
    }
    let rest = crate::presentation::framegen::hudless::REST;
    let picture = read_back(device, list, picture, &desc)?;
    unsafe { list.ResourceBarrier(&[transition(hudless, rest, D3D12_RESOURCE_STATE_COPY_SOURCE)]) };
    let copied = read_back(device, list, hudless, &other);
    unsafe { list.ResourceBarrier(&[transition(hudless, D3D12_RESOURCE_STATE_COPY_SOURCE, rest)]) };
    let hudless = copied?;
    let at = base().elapsed();
    LAST.store((at.as_nanos() as u64).max(1), Relaxed);
    TAKEN.fetch_add(1, Relaxed);
    FLYING.fetch_add(1, Relaxed);
    Some(Pair { picture, hudless, bgra, at })
}

pub(crate) fn sent(host: &crate::host::Host, pair: Pair, generator: &'static str) {
    let Some(writer) = writer() else {
        FLYING.fetch_sub(1, Relaxed);
        return;
    };
    let value = writer.sent.fetch_add(1, Relaxed) + 1;
    if host.signal_graphics(&writer.fence, value).is_err() {
        FLYING.fetch_sub(1, Relaxed);
        return;
    }
    let _ = writer.send.lock().unwrap_or_else(|e| e.into_inner()).send((pair, value, generator));
}

pub(crate) fn not_sent(pair: Pair) {
    drop(pair);
    FLYING.fetch_sub(1, Relaxed);
}

fn writer() -> Option<&'static Writer<(Pair, u64, &'static str)>> {
    static WRITER: OnceLock<Option<Writer<(Pair, u64, &'static str)>>> = OnceLock::new();
    WRITER
        .get_or_init(|| Writer::start("kelvaroq-hudless-snaps", &setup()?.folder, write))
        .as_ref()
}

fn rows_of(r: &Readback) -> Option<Vec<u8>> {
    let f = r.footprint.Footprint;
    let mut data = std::ptr::null_mut();
    unsafe {
        r.buffer.Map(0, None, Some(&mut data)).ok()?;
        let rows = std::slice::from_raw_parts(data.cast::<u8>(), f.RowPitch as usize * f.Height as usize).to_vec();
        r.buffer.Unmap(0, None);
        Some(rows)
    }
}

fn interface_of(width: u32, height: u32, pitch: usize, picture: &[u8], hudless: &[u8]) -> (Vec<u8>, u64, Option<[u32; 4]>) {
    let mut out = vec![0u8; pitch * height as usize];
    let mut differ = 0u64;
    let mut bounds: Option<[u32; 4]> = None;
    for y in 0..height {
        for x in 0..width {
            let at = y as usize * pitch + x as usize * 4;
            let (a, b) = (&picture[at..at + 4], &hudless[at..at + 4]);
            let d: u32 = (0..3).map(|c| u32::from(a[c].abs_diff(b[c]))).sum();
            if d > DIFFERS {
                out[at..at + 4].copy_from_slice(a);
                differ += 1;
                bounds = Some(match bounds {
                    None => [x, y, x, y],
                    Some([l, t, r, b]) => [l.min(x), t.min(y), r.max(x), b.max(y)],
                });
            }
        }
    }
    (out, differ, bounds)
}

fn write(receive: Receiver<(Pair, u64, &'static str)>, fence: ID3D12Fence, folder: PathBuf) {
    let mut list = std::fs::OpenOptions::new().create(true).append(true).open(folder.join("pairs.txt")).ok();
    let mut n = 0u64;
    for (pair, value, generator) in receive {
        if !snaps::passed(&fence, value) {
            tracing::warn!("hudless snapshots: a pair not copied after 30 s; not saved");
            std::mem::forget(pair);
            FLYING.fetch_sub(1, Relaxed);
            continue;
        }
        n += 1;
        let f = pair.picture.footprint.Footprint;
        let (pitch, width, height) = (f.RowPitch as usize, f.Width, f.Height);
        if let (Some(picture), Some(hudless)) = (rows_of(&pair.picture), rows_of(&pair.hudless)) {
            let (interface, differ, bounds) = interface_of(width, height, pitch, &picture, &hudless);
            let name = format!("pair-{n:03}-{}", pair.at.as_millis());
            for (what, rows) in [("final", &picture), ("hudless", &hudless), ("interface", &interface)] {
                let png = crate::diag::capture::half_png(width, height, pitch, crate::diag::capture::Texels::eight(pair.bgra), rows);
                let _ = std::fs::write(folder.join(format!("{name}-{what}.png")), png);
            }
            let share = differ as f64 * 100.0 / (f64::from(width) * f64::from(height)).max(1.0);
            if let Some(list) = list.as_mut() {
                let _ = writeln!(
                    list,
                    "{name} {:.3} {generator} {width}x{height} differ {share:.2}% box {}",
                    pair.at.as_secs_f64(),
                    bounds.map_or("none".to_owned(), |[l, t, r, b]| format!("{l},{t}-{r},{b}"))
                );
            }
            tracing::info!(
                pair = %name,
                generator,
                differ_percent = format_args!("{share:.2}"),
                bounds = ?bounds,
                "hudless snapshots: a pair written (the picture, its copy without the interface, where they differ)"
            );
        }
        drop(pair);
        FLYING.fetch_sub(1, Relaxed);
    }
}
