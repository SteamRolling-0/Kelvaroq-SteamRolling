// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Receiver;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::diag::capture::Texels;
use crate::diag::snaps::{self, Writer};
use crate::presentation::keep_alive::By;

const POOL: usize = 4;
const RING: usize = 40;

struct Setup {
    folder: PathBuf,
    every: Duration,
    after: Duration,
}

fn setup() -> Option<&'static Setup> {
    static SETUP: OnceLock<Option<Setup>> = OnceLock::new();
    SETUP
        .get_or_init(|| {
            let folder = PathBuf::from(std::env::var_os("KELVAROQ_SHOWN_SNAPS")?);
            let number = |name: &str, default: u64| {
                std::env::var(name).ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(default)
            };
            let every = Duration::from_millis(number("KELVAROQ_SHOWN_SNAPS_MS", 150).max(16));
            let after = Duration::from_secs(number("KELVAROQ_SHOWN_SNAPS_AFTER_S", 3));
            if let Err(e) = std::fs::create_dir_all(&folder) {
                tracing::warn!(error = %e, folder = %folder.display(), "shown snapshots: no folder; none taken");
                return None;
            }
            base();
            tracing::info!(
                folder = %folder.display(),
                every_ms = every.as_millis() as u64,
                after_s = after.as_secs(),
                "shown snapshots: the pictures as they go to the swap chain, saved around the world entry (KELVAROQ_SHOWN_SNAPS)"
            );
            Some(Setup { folder, every, after })
        })
        .as_ref()
}

fn base() -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(Instant::now)
}

static LAST: AtomicU64 = AtomicU64::new(0);
static WORLD_AT: AtomicU64 = AtomicU64::new(0);
static STOPPED: AtomicBool = AtomicBool::new(false);

pub(crate) fn due() -> bool {
    let Some(setup) = setup() else { return false };
    if STOPPED.load(Relaxed) {
        return false;
    }
    let now = base().elapsed().as_nanos() as u64;
    if crate::diag::capture::scene_shown() {
        let world = match WORLD_AT.compare_exchange(0, now.max(1), Relaxed, Relaxed) {
            Ok(_) => now,
            Err(at) => at,
        };
        if now.saturating_sub(world) > setup.after.as_nanos() as u64 {
            STOPPED.store(true, Relaxed);
            tracing::info!("shown snapshots: stopped, {} s after the world entry", setup.after.as_secs());
            return false;
        }
    }
    let last = LAST.load(Relaxed);
    last == 0 || now.saturating_sub(last) >= setup.every.as_nanos() as u64
}

struct Slot {
    buffer: ID3D12Resource,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    busy: bool,
}

struct Pool {
    key: (u64, u32, DXGI_FORMAT),
    slots: Vec<Slot>,
}

static PICTURES: Mutex<Option<Pool>> = Mutex::new(None);

pub(crate) struct Snap {
    slot: usize,
    at: Duration,
    texels: Texels,
}

pub(crate) fn record(device: &ID3D12Device, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource) -> Option<Snap> {
    let desc = unsafe { back.GetDesc() };
    let texels = match desc.Format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => Texels::Rgba8,
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => Texels::Bgra8,
        other => Texels::Pq10 { white: crate::diag::capture::pq_white(other)? },
    };
    let key = (desc.Width, desc.Height, desc.Format);
    let mut pool = PICTURES.lock().unwrap_or_else(|e| e.into_inner());
    if pool.as_ref().is_some_and(|p| p.key != key) {
        if pool.as_ref().is_some_and(|p| p.slots.iter().any(|s| s.busy)) {
            return None;
        }
        *pool = None;
    }
    let pool = pool.get_or_insert_with(|| Pool { key, slots: Vec::new() });
    let index = match pool.slots.iter().position(|s| !s.busy) {
        Some(i) => i,
        None if pool.slots.len() < POOL => {
            let (buffer, footprint) = snaps::read_back_buffer(device, &desc)?;
            pool.slots.push(Slot { buffer, footprint, busy: false });
            pool.slots.len() - 1
        }
        None => return None,
    };
    let slot = &mut pool.slots[index];
    slot.busy = true;
    unsafe { snaps::record_copy(list, back, &slot.buffer, slot.footprint) };
    let at = base().elapsed();
    LAST.store((at.as_nanos() as u64).max(1), Relaxed);
    Some(Snap { slot: index, at, texels })
}

pub(crate) fn sent(host: &crate::host::Host, snap: Snap, by: By) {
    let Some(writer) = writer() else {
        free(snap.slot);
        return;
    };
    let value = writer.sent.fetch_add(1, Relaxed) + 1;
    if host.signal_own(&writer.fence, value).is_err() {
        free(snap.slot);
        return;
    }
    let _ = writer.send.lock().unwrap_or_else(|e| e.into_inner()).send((snap, value, by));
}

pub(crate) fn not_sent(snap: Snap) {
    free(snap.slot);
}

fn free(slot: usize) {
    if let Some(pool) = PICTURES.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
        && let Some(s) = pool.slots.get_mut(slot)
    {
        s.busy = false;
    }
}

fn writer() -> Option<&'static Writer<(Snap, u64, By)>> {
    static WRITER: OnceLock<Option<Writer<(Snap, u64, By)>>> = OnceLock::new();
    WRITER
        .get_or_init(|| Writer::start("kelvaroq-shown-snaps", &setup()?.folder, write))
        .as_ref()
}

fn write(receive: Receiver<(Snap, u64, By)>, fence: ID3D12Fence, folder: PathBuf) {
    let mut list = std::fs::OpenOptions::new().create(true).append(true).open(folder.join("shown.txt")).ok();
    let mut ring: VecDeque<PathBuf> = VecDeque::new();
    let mut n = 0u64;
    let mut world_said = false;
    for (snap, value, by) in receive {
        if !snaps::passed(&fence, value) {
            tracing::warn!("shown snapshots: a copy not run after 30 s; its picture is not saved");
            continue;
        }
        let world = WORLD_AT.load(Relaxed);
        if world != 0
            && !world_said
            && let Some(list) = list.as_mut()
        {
            world_said = true;
            let _ = writeln!(list, "world-entry {:.3}", world as f64 / 1e9);
        }
        let picture = {
            let pool = PICTURES.lock().unwrap_or_else(|e| e.into_inner());
            pool.as_ref().and_then(|p| p.slots.get(snap.slot).map(|s| (s.buffer.clone(), s.footprint)))
        };
        if let Some((buffer, footprint)) = picture {
            let f = footprint.Footprint;
            let mut data = std::ptr::null_mut();
            let png = unsafe {
                if buffer.Map(0, None, Some(&mut data)).is_ok() {
                    let rows = std::slice::from_raw_parts(data.cast::<u8>(), f.RowPitch as usize * f.Height as usize);
                    let png = crate::diag::capture::half_png(f.Width, f.Height, f.RowPitch as usize, snap.texels, rows);
                    buffer.Unmap(0, None);
                    Some(png)
                } else {
                    None
                }
            };
            free(snap.slot);
            if let Some(png) = png {
                n += 1;
                let by = match by {
                    By::Title => "title",
                    By::Generated => "generated",
                    By::KeepAlive => "keep",
                };
                let name = format!("shown-{n:05}-{}-{by}.png", snap.at.as_millis());
                let path = folder.join(&name);
                if std::fs::write(&path, png).is_ok() {
                    if let Some(list) = list.as_mut() {
                        let _ = writeln!(list, "{name} {:.3} {by}", snap.at.as_secs_f64());
                    }
                    ring.push_back(path);
                }
                if WORLD_AT.load(Relaxed) == 0 {
                    while ring.len() > RING {
                        if let Some(old) = ring.pop_front() {
                            let _ = std::fs::remove_file(old);
                        }
                    }
                } else {
                    ring.clear();
                }
            }
        } else {
            free(snap.slot);
        }
    }
}
