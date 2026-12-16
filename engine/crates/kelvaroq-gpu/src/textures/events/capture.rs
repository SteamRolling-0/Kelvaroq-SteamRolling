// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::sync::{Arc, Mutex, OnceLock};

use kelvaroq_formats::texture::Layout;
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use super::{Cut, Shape, SubresourceCopies};
use crate::textures::host_copies::Part;

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_DEFER_DETILE").is_some_and(|v| v == "1"))
}

const SLOTS: usize = 8;
const MIN: usize = 64 << 10;
const MAX: usize = 2 << 20;
type Pool = Mutex<[Option<Vec<u8>>; SLOTS]>;
static FREE: Pool = Mutex::new([const { Some(Vec::new()) }; SLOTS]);

pub(super) struct Snapshot {
    bytes: Vec<u8>,
    len: usize,
    slot: usize,
    pool: &'static Pool,
}

impl Snapshot {
    fn take(pool: &'static Pool, len: usize) -> Option<Self> {
        let (slot, bytes) = pool
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter_mut()
            .enumerate()
            .find_map(|(i, v)| Some((i, v.take()?)))?;
        let mut snapshot = Self {
            bytes,
            len,
            slot,
            pool,
        };
        if snapshot.bytes.len() < len {
            snapshot
                .bytes
                .try_reserve_exact(len - snapshot.bytes.len())
                .ok()?;
            snapshot.bytes.resize(len, 0);
        }
        Some(snapshot)
    }

    pub(super) fn write(&mut self) -> &mut [u8] {
        &mut self.bytes[..self.len]
    }

    pub(super) fn read(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        self.pool.lock().unwrap_or_else(|e| e.into_inner())[self.slot] =
            Some(std::mem::take(&mut self.bytes));
    }
}

fn extent(p: &Part) -> Option<(usize, usize, usize)> {
    let pitch = p.footprint.Footprint.RowPitch as usize;
    let plane = pitch.checked_mul(p.rows as usize)?;
    let len = plane.checked_mul(p.footprint.Footprint.Depth as usize)?;
    Some((pitch, plane, len))
}

fn fits(layout: &Layout, size: usize, total: u64, p: &Part) -> bool {
    let Some((pitch, plane, len)) = extent(p) else {
        return false;
    };
    let Some(left) = total.checked_sub(p.footprint.Offset) else {
        return false;
    };
    layout
        .check_detile(p.mip, p.slice, size, len.min(left as usize), pitch, plane)
        .is_ok()
}

pub(super) fn reserve(shape: &Shape, copies: &SubresourceCopies) -> Option<Snapshot> {
    if !(MIN..=MAX).contains(&shape.size)
        || shape.runs.as_slice() != [(0, shape.size as u64)]
        || copies.parts.is_empty()
        || !copies
            .parts
            .iter()
            .all(|p| fits(&shape.layout, shape.size, copies.total, p))
    {
        return None;
    }
    Snapshot::take(&FREE, shape.size)
}

pub(crate) struct Detile {
    bytes: Snapshot,
    shape: Arc<Shape>,
    target: Cut,
}

unsafe impl Send for Detile {}

impl Detile {
    pub(super) fn new(bytes: Snapshot, shape: Arc<Shape>, target: Cut) -> Self {
        Self {
            bytes,
            shape,
            target,
        }
    }

    pub(super) fn source(&self) -> (ID3D12Resource, u64, Arc<Shape>) {
        (self.target.0.clone(), self.target.1, self.shape.clone())
    }

    pub(crate) fn run(self) {
        let Some(Some(copies)) = self.shape.footprints.get() else {
            crate::host::fail(format_args!("missing footprints for captured texture"));
        };
        let out = unsafe { std::slice::from_raw_parts_mut(self.target.2, copies.total as usize) };
        if !write_rows(&self.shape.layout, self.bytes.read(), &copies.parts, out) {
            crate::host::fail(format_args!(
                "validated texture copy refused on the issue thread"
            ));
        }
    }
}

thread_local! {
    static COLUMNS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

fn write_rows(layout: &Layout, bytes: &[u8], parts: &[Part], out: &mut [u8]) -> bool {
    COLUMNS.with_borrow_mut(|columns| {
        parts.iter().all(|p| {
            let Some((pitch, plane, len)) = extent(p) else {
                return false;
            };
            let Some(tail) = out.get_mut(p.footprint.Offset as usize..) else {
                return false;
            };
            let len = len.min(tail.len());
            let rows = &mut tail[..len];
            layout
                .detile_reusing(bytes, (p.mip, p.slice), rows, (pitch, plane), columns)
                .is_ok()
        })
    })
}
