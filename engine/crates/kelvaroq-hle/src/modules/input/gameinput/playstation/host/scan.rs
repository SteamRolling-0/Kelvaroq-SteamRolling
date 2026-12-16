// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use super::super::super::{dualsense, hotplug};
use super::super::discovery::{self, Device, hid_paths};
use super::super::{DONGLE, Report, Sony};
use super::{Link, Pad, lock, reader};

static TWINS: Mutex<Vec<(Vec<u16>, [u8; 6])>> = Mutex::new(Vec::new());

pub(super) fn readings(pads: &[Pad]) -> Vec<(u64, u64, (Sony, Report))> {
    pads.iter()
        .enumerate()
        .filter_map(|(index, pad)| {
            let state = pad.state?;
            if pad.input_only
                && pad.mac.is_some()
                && pads.iter().enumerate().any(|(i, other)| {
                    other.mac == pad.mac
                        && other.state.is_some()
                        && (!other.input_only || i < index)
                })
            {
                return None;
            }
            Some((pad.id, pad.key, (pad.kind, state)))
        })
        .collect()
}

pub(super) fn refresh() {
    let paths = hid_paths();
    {
        let pads = lock();
        TWINS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(path, mac)| {
                paths.contains(path)
                    && pads
                        .iter()
                        .any(|pad| !pad.input_only && pad.mac == Some(*mac))
            });
    }
    for path in paths {
        if lock().iter().any(|pad| pad.path == path)
            || TWINS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .any(|(twin, _)| *twin == path)
        {
            continue;
        }
        let Some(Device {
            handle,
            reports,
            pad,
            product,
            bluetooth,
            mac,
            firmware,
        }) = discovery::open(&path)
        else {
            continue;
        };
        let name = pad.name();
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = {
            let mut pads = lock();
            let twin = mac.is_some() && pads.iter().any(|pad| pad.mac == mac && !pad.input_only);
            (!twin).then(|| {
                let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                let key = match mac {
                    Some(mac) => hotplug::key(&[b"hid", &mac]),
                    None => hotplug::key(&[b"hid", &product.to_le_bytes()]),
                };
                pads.push(Pad {
                    id,
                    key,
                    kind: pad,
                    product,
                    bluetooth,
                    path: path.clone(),
                    input_only: reports.input_only,
                    mac,
                    state: None,
                    rumble: (0, 0),
                    levels: (0.0, 0.0),
                    seated: false,
                    released: reports.input_only,
                });
                id
            })
        };
        let Some(id) = id else {
            tracing::info!(
                pad = name,
                bluetooth,
                "PlayStation pad already open over the other transport"
            );
            if let Some(mac) = mac {
                TWINS
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((path, mac));
            }
            continue;
        };
        let emulation = dualsense::emulation(product, firmware);
        tracing::info!(
            input_only = reports.input_only,
            pad = name,
            bluetooth,
            firmware = %firmware.map_or_else(|| "unknown".to_owned(), |v| format!("{v:#06x}")),
            ?emulation,
            "PlayStation pad connected"
        );
        let link = Link {
            pad,
            dongle: product == DONGLE,
            bluetooth,
            emulation,
        };
        if let Err(error) = std::thread::Builder::new()
            .name("kelvaroq-ps-pad".into())
            .spawn(move || reader(handle, id, link, reports))
        {
            lock().retain(|pad| pad.id != id);
            tracing::warn!(%error, "could not start a PlayStation pad reader");
        }
    }
}
