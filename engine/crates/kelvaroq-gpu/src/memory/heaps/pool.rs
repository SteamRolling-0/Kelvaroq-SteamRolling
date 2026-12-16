// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::growth::{Gate, Probe};
use super::{ID3D12Heap, SPARE_IDLE_MS};
use std::collections::BTreeMap;
use std::sync::Arc;

pub(super) struct Heap<H = ID3D12Heap> {
    heap: H,
    device: usize,
    publication: u64,
    pub(super) size: u64,
    free: BTreeMap<u64, u64>,
    pub(super) free_bytes: u64,
    pub(super) empty_ms: Option<u64>,
}

impl<H> Heap<H> {
    pub(super) fn empty(&self) -> bool {
        self.free_bytes == self.size
    }
}

#[derive(Default)]
pub(super) struct Pool<H = ID3D12Heap> {
    pub(super) heaps: Vec<Option<Heap<H>>>,
    refused: bool,
    pub(super) publications: u64,
    uploads: BTreeMap<usize, Upload>,
}

#[derive(Default)]
struct Upload {
    gate: Arc<Gate>,
    refused: bool,
}

impl<H: Clone> Pool<H> {
    pub(super) const EMPTY: Self = Self {
        heaps: Vec::new(),
        refused: false,
        publications: 0,
        uploads: BTreeMap::new(),
    };

    pub(super) fn gate(&mut self, device: usize) -> Option<Arc<Gate>> {
        (device != 0).then(|| self.uploads.entry(device).or_default().gate.clone())
    }

    pub(super) fn probe(&mut self, device: usize, len: u64) -> Probe<(H, usize, u64)> {
        if let Some(piece) = self.cut_for(device, len) {
            return Probe::Cut(piece);
        }
        let refused = if device == 0 {
            self.refused
        } else {
            self.uploads
                .get(&device)
                .is_some_and(|upload| upload.refused)
        };
        if refused { Probe::Refused } else { Probe::Full }
    }

    pub(super) fn refuse(&mut self, device: usize) -> bool {
        let refused = if device == 0 {
            &mut self.refused
        } else {
            &mut self.uploads.entry(device).or_default().refused
        };
        !std::mem::replace(refused, true)
    }

    pub(super) fn fits_since(&self, device: usize, len: u64, since: u64) -> bool {
        self.heaps.iter().flatten().any(|h| {
            h.device == device && h.publication > since && h.free.values().any(|&n| n >= len)
        })
    }

    pub(super) fn cut(&mut self, len: u64) -> Option<(H, usize, u64)> {
        self.cut_for(0, len)
    }

    fn cut_for(&mut self, device: usize, len: u64) -> Option<(H, usize, u64)> {
        let (i, at, n) = self.choose(device, len)?;
        let h = self.heaps[i].as_mut()?;
        h.free.remove(&at);
        if n > len {
            h.free.insert(at + len, n - len);
        }
        h.free_bytes -= len;
        h.empty_ms = None;
        Some((h.heap.clone(), i, at))
    }

    fn choose(&self, device: usize, len: u64) -> Option<(usize, u64, u64)> {
        let mut best: Option<(u64, usize, u64, u64)> = None;
        for (i, h) in self.heaps.iter().enumerate() {
            let Some(h) = h.as_ref().filter(|h| h.device == device) else {
                continue;
            };
            if h.free_bytes < len || best.is_some_and(|(free, ..)| h.free_bytes >= free) {
                continue;
            }
            if let Some((&at, &n)) = h.free.iter().find(|&(_, &n)| n >= len) {
                best = Some((h.free_bytes, i, at, n));
            }
        }
        best.map(|(_, i, at, n)| (i, at, n))
    }

    #[cfg(test)]
    pub(super) fn install(&mut self, heap: H, size: u64, len: u64) -> usize {
        self.install_for(0, heap, size, len)
    }

    pub(super) fn install_for(&mut self, device: usize, heap: H, size: u64, len: u64) -> usize {
        let mut free = BTreeMap::new();
        if size > len {
            free.insert(len, size - len);
        }
        self.publications += 1;
        let made = Heap {
            publication: self.publications,
            heap,
            device,
            size,
            free,
            free_bytes: size - len,
            empty_ms: None,
        };
        match self.heaps.iter().position(Option::is_none) {
            Some(i) => {
                self.heaps[i] = Some(made);
                i
            }
            None => {
                self.heaps.push(Some(made));
                self.heaps.len() - 1
            }
        }
    }

    pub(super) fn put(
        &mut self,
        heap: usize,
        mut at: u64,
        mut len: u64,
        now: impl FnOnce() -> u64,
    ) -> Option<Heap<H>> {
        let Some(Some(h)) = self.heaps.get_mut(heap) else {
            return None;
        };
        h.free_bytes += len;
        if let Some((&before, &n)) = h.free.range(..at).next_back()
            && before + n == at
        {
            h.free.remove(&before);
            at = before;
            len += n;
        }
        if let Some(&n) = h.free.get(&(at + len)) {
            h.free.remove(&(at + len));
            len += n;
        }
        h.free.insert(at, len);
        if !h.empty() {
            return None;
        }
        let other_empty = self
            .heaps
            .iter()
            .enumerate()
            .any(|(i, h)| i != heap && h.as_ref().is_some_and(|h| h.empty()));
        if other_empty {
            return self.heaps[heap].take();
        }
        if let Some(h) = self.heaps[heap].as_mut() {
            h.empty_ms = Some(now());
        }
        None
    }

    pub(super) fn idle_spares(&mut self, now: u64, pressed: bool) -> Vec<Heap<H>> {
        self.idle_spares_after(now, pressed, SPARE_IDLE_MS)
    }

    pub(super) fn idle_spares_after(
        &mut self,
        now: u64,
        pressed: bool,
        idle_ms: u64,
    ) -> Vec<Heap<H>> {
        if !pressed {
            return Vec::new();
        }
        let mut out = Vec::new();
        for slot in &mut self.heaps {
            if slot.as_ref().is_some_and(|h| {
                h.empty()
                    && h.empty_ms
                        .is_some_and(|since| now.saturating_sub(since) >= idle_ms)
            }) {
                out.extend(slot.take());
            }
        }
        out
    }
}

impl<H> Pool<H> {
    pub(super) fn occupancy(&self) -> [u64; 3] {
        let mut bytes = [0; 3];
        for h in self.heaps.iter().flatten() {
            bytes[0] += h.size;
            bytes[if h.empty() { 2 } else { 1 }] += h.free_bytes;
        }
        bytes
    }
}
