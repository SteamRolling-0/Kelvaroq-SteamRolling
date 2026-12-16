// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Graphics::Direct3D12::{D3D12_CPU_DESCRIPTOR_HANDLE, ID3D12Resource};

#[cfg(feature = "diagnostics")]
pub(crate) use on::{GONE_TAG, mark_object_gone, register_view_heap, log_stale_descriptors, check_slot_list, any_stale_descriptor, shown_object};

#[inline]
pub(crate) fn record_descriptor_write(at: D3D12_CPU_DESCRIPTOR_HANDLE, object: Option<&ID3D12Resource>, by: &'static str) {
    #[cfg(feature = "diagnostics")]
    on::record_descriptor_write(at.ptr, object, by);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (at, object, by);
}

#[cfg(feature = "diagnostics")]
mod on {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

    use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
    use windows::core::Interface;

    use crate::host::FastMap;

    pub(crate) const GONE_TAG: &str = "an object a descriptor showed";

    #[derive(Clone, Copy)]
    struct ShownObject {
        object: usize,
        by: &'static str,
        frame: u64,
    }

    struct StaleDescriptor {
        shape: std::sync::Arc<str>,
        by: &'static str,
        frames: [u64; 2],
        said: bool,
    }

    #[derive(Clone, Copy)]
    struct ViewHeapLayout {
        cpu: usize,
        step: usize,
        ends: [u32; 3],
    }

    #[derive(Default)]
    struct DescriptorRecord {
        shown: FastMap<usize, ShownObject>,
        objects: FastMap<usize, u32>,
        stale: FastMap<usize, StaleDescriptor>,
        heaps: Vec<ViewHeapLayout>,
    }

    static DESCRIPTOR_RECORD: Mutex<Option<DescriptorRecord>> = Mutex::new(None);
    static STALE_DESCRIPTORS: AtomicUsize = AtomicUsize::new(0);
    static STALE_TOTALS: kelvaroq_tracy::Counters<4> = kelvaroq_tracy::Counters::new();
    const TOTAL_OBJECTS_GONE: usize = 0;
    const TOTAL_STALE_SLOTS: usize = 1;
    const TOTAL_REWRITTEN: usize = 2;
    const TOTAL_LISTED_BINDS: usize = 3;
    const MAX_LINES_PER_KIND: u64 = 600;

    fn lock_record() -> std::sync::MutexGuard<'static, Option<DescriptorRecord>> {
        DESCRIPTOR_RECORD.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn shown_object(at: usize) -> Option<usize> {
        lock_record().as_ref()?.shown.get(&at).map(|s| s.object)
    }

    pub(crate) fn register_view_heap(cpu: usize, step: u32, ends: [u32; 3]) {
        let mut guard = lock_record();
        let r = guard.get_or_insert_with(Default::default);
        let range = cpu..cpu + step as usize * ends[2] as usize;
        let DescriptorRecord { shown, objects, stale, heaps } = r;
        shown.retain(|at, s| {
            let out = !range.contains(at);
            if !out && let Some(n) = objects.get_mut(&s.object) {
                *n = n.saturating_sub(1);
            }
            out
        });
        stale.retain(|at, _| !range.contains(at));
        STALE_DESCRIPTORS.store(stale.len(), Relaxed);
        heaps.retain(|h| !range.contains(&h.cpu));
        heaps.push(ViewHeapLayout { cpu, step: step as usize, ends });
    }

    fn place(heaps: &[ViewHeapLayout], at: usize) -> String {
        for h in heaps {
            let Some(index) = at.checked_sub(h.cpu).map(|d| d / h.step.max(1)) else {
                continue;
            };
            if index as u64 >= u64::from(h.ends[2]) {
                continue;
            }
            let index = index as u32;
            let region = match index {
                i if i < h.ends[0] => "a title slot",
                i if i < h.ends[1] => "a single slot of a list's",
                _ => "a staged view's slot",
            };
            return format!("slot {index} ({region})");
        }
        format!("a descriptor of another heap at {at:#x}")
    }

    pub(super) fn record_descriptor_write(at: usize, object: Option<&ID3D12Resource>, by: &'static str) {
        let frame = crate::submission::frame::current();
        let raw = object.map_or(0, |o| o.as_raw() as usize);
        let first = {
            let mut guard = lock_record();
            let r = guard.get_or_insert_with(Default::default);
            if r.stale.remove(&at).is_some() {
                STALE_DESCRIPTORS.store(r.stale.len(), Relaxed);
                STALE_TOTALS.add(TOTAL_REWRITTEN, 1);
            }
            let old = if raw == 0 { r.shown.remove(&at) } else { r.shown.insert(at, ShownObject { object: raw, by, frame }) };
            if old.is_some_and(|o| o.object == raw) {
                return;
            }
            if let Some(n) = old.and_then(|o| r.objects.get_mut(&o.object)) {
                *n = n.saturating_sub(1);
            }
            if raw == 0 {
                return;
            }
            match r.objects.get_mut(&raw) {
                Some(n) => {
                    *n += 1;
                    false
                }
                None => {
                    r.objects.insert(raw, 1);
                    true
                }
            }
        };
        if first && let Some(object) = object {
            let d = unsafe { object.GetDesc() };
            crate::host::watch_shown(
                object,
                format!(
                    "{}x{}x{} levels={} format={} flags={:#x} dimension={}, object {raw:#x}",
                    d.Width, d.Height, d.DepthOrArraySize, d.MipLevels, d.Format.0, d.Flags.0, d.Dimension.0
                ),
            );
        }
    }

    pub(crate) fn mark_object_gone(object: usize, shape: &str) {
        let frame = crate::submission::frame::current();
        let mut said = Vec::new();
        {
            let mut guard = lock_record();
            let Some(r) = guard.as_mut() else { return };
            if r.objects.remove(&object).is_none_or(|n| n == 0) {
                return;
            }
            let at: Vec<(usize, ShownObject)> = r.shown.iter().filter(|(_, s)| s.object == object).map(|(&at, &s)| (at, s)).collect();
            if at.is_empty() {
                return;
            }
            STALE_TOTALS.add(TOTAL_OBJECTS_GONE, 1);
            STALE_TOTALS.add(TOTAL_STALE_SLOTS, at.len() as u64);
            let shape: std::sync::Arc<str> = shape.into();
            for (at, s) in at {
                r.shown.remove(&at);
                said.push(format!("{}, written {} in frame {}", place(&r.heaps, at), s.by, s.frame));
                r.stale.insert(at, StaleDescriptor { shape: shape.clone(), by: s.by, frames: [s.frame, frame], said: false });
            }
            STALE_DESCRIPTORS.store(r.stale.len(), Relaxed);
        }
        static GONE_LINES: AtomicU64 = AtomicU64::new(0);
        if GONE_LINES.fetch_add(1, Relaxed) < MAX_LINES_PER_KIND {
            let n = said.len();
            said.truncate(12);
            tracing::error!(
                "descriptors of destroyed objects: the host destroyed {shape} in frame {frame} while {n} descriptor(s) showed \
                 it: {}",
                said.join("; ")
            );
        }
    }

    pub(crate) fn any_stale_descriptor() -> bool {
        STALE_DESCRIPTORS.load(Relaxed) != 0
    }

    pub(crate) fn check_slot_list(words: &[u32], cpu: impl Fn(u32) -> usize, program: impl FnOnce() -> String) {
        if !any_stale_descriptor() {
            return;
        }
        let frame = crate::submission::frame::current();
        let mut said = Vec::new();
        let mut named = 0;
        {
            let mut guard = lock_record();
            let Some(r) = guard.as_mut() else { return };
            for (k, &word) in words.iter().enumerate() {
                if word & (1 << 31) != 0 {
                    continue;
                }
                let at = cpu(word);
                let Some(s) = r.stale.get_mut(&at) else { continue };
                named += 1;
                if !s.said {
                    s.said = true;
                    said.push(format!(
                        "entry {k}: {} shows {}, written {} in frame {}, destroyed in frame {}",
                        place(&r.heaps, at),
                        s.shape,
                        s.by,
                        s.frames[0],
                        s.frames[1]
                    ));
                }
            }
        }
        if named == 0 {
            return;
        }
        STALE_TOTALS.add(TOTAL_LISTED_BINDS, 1);
        static LISTED_LINES: AtomicU64 = AtomicU64::new(0);
        if !said.is_empty() && LISTED_LINES.fetch_add(1, Relaxed) < MAX_LINES_PER_KIND {
            tracing::error!(
                "descriptors of destroyed objects: in frame {frame} a bind of program {} reads a list of slots that names \
                 {named} of them (each said at its first bind): {}",
                program(),
                said.join("; ")
            );
        }
    }

    pub(crate) fn log_stale_descriptors() {
        let n = STALE_TOTALS.read_all();
        if n[TOTAL_OBJECTS_GONE] == 0 {
            return;
        }
        let (now, kinds) = {
            let guard = lock_record();
            let Some(r) = guard.as_ref() else { return };
            let mut kinds: std::collections::BTreeMap<(String, &'static str), u32> = std::collections::BTreeMap::new();
            for (&at, s) in &r.stale {
                let place = place(&r.heaps, at);
                let region = place.split_once('(').map_or(place.as_str(), |p| p.1.trim_end_matches(')')).to_owned();
                *kinds.entry((region, s.by)).or_default() += 1;
            }
            (r.stale.len(), kinds)
        };
        let kinds: Vec<String> = kinds.into_iter().map(|((region, by), n)| format!("{n} {region} written {by}")).collect();
        tracing::debug!(
            "  descriptors of destroyed objects (must be 0): since the start {} objects destroyed while {} descriptors showed \
             them, {} of those written again since, {} binds whose list of slots named one; now {now}: {}",
            n[TOTAL_OBJECTS_GONE],
            n[TOTAL_STALE_SLOTS],
            n[TOTAL_REWRITTEN],
            n[TOTAL_LISTED_BINDS],
            if kinds.is_empty() { "none".to_owned() } else { kinds.join(", ") }
        );
    }
}
