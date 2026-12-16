// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use super::{OWNED_SENDS, OWNED_UPLOADS, OWNED_WAITING, OwnedSend, Shadow, Upload, no_upload};

pub(crate) static SUPERSEDED: AtomicU64 = AtomicU64::new(0);

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_TAKEN_UPLOAD_UNLOCKED").ok().as_deref().map(str::trim) != Some("0");
        tracing::info!(
            on,
            "taken buffers: {} (KELVAROQ_TAKEN_UPLOAD_UNLOCKED)",
            if on {
                "the bytes a write lock's close sends up are read with the uploads' lock let go"
            } else {
                "off, the bytes a write lock's close sends up are read under the uploads' lock"
            }
        );
        on
    })
}

fn objects_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_OBJECT_UPLOAD_UNLOCKED")
            .ok()
            .as_deref()
            .map(str::trim)
            != Some("0");
        tracing::info!(
            on,
            "buffer objects: {} (KELVAROQ_OBJECT_UPLOAD_UNLOCKED)",
            if on {
                "the bytes a write lock's close sends up are read with the uploads' lock let go"
            } else {
                "off, the bytes a write lock's close sends up are read under the uploads' lock"
            }
        );
        on
    })
}

pub(super) fn reads_unlocked(shadow: &Shadow, why: Upload) -> bool {
    matches!(why, Upload::Written)
        && shadow.readback.is_none()
        && if shadow.uploaded.is_some() {
            objects_on()
        } else {
            shadow.taken && on()
        }
}

fn sends() -> std::sync::MutexGuard<'static, super::Sends> {
    crate::diag::lock_waits::lock(crate::diag::lock_waits::Lock::OwnedUploads, &OWNED_SENDS)
}

pub(super) fn newest(newest: &AtomicU64, seq: u64) -> bool {
    if newest.load(Ordering::Relaxed) > seq {
        return false;
    }
    newest.store(seq, Ordering::Relaxed);
    true
}

pub(super) fn send(shadow: &Arc<Shadow>) {
    let mut made: Option<crate::memory::staging::Made> = None;
    let (piece, seq) = loop {
        let mut sends = sends();
        match sends.staging.cut_from(shadow.len, &mut made) {
            Ok(piece) => {
                sends.seq += 1;
                let seq = sends.seq;
                break (piece, seq);
            }
            Err(want) => {
                drop(sends);
                drop(made.take());
                match want.make() {
                    Some(m) => made = Some(m),
                    None => {
                        no_upload(shadow);
                        return;
                    }
                }
            }
        }
    };
    drop(made);
    let len = shadow.len;
    let into = unsafe { std::slice::from_raw_parts_mut(piece.data, len as usize) };
    #[cfg(feature = "diagnostics")]
    let beside = shadow.uploaded.is_some().then(|| {
        let mut beside = vec![0u8; len as usize];
        if !crate::host::read_title(shadow.start as *const u8, &mut beside) {
            beside.fill(0);
        }
        into.copy_from_slice(&beside);
        beside
    });
    #[cfg(feature = "diagnostics")]
    let read = beside.is_some();
    #[cfg(not(feature = "diagnostics"))]
    let read = false;
    if !read && !crate::host::read_title(shadow.start as *const u8, into) {
        into.fill(0);
    }
    #[cfg(test)]
    pause_after_read();
    let mut sends = sends();
    if !newest(&shadow.newest_upload, seq) {
        sends.staging.taken(piece.arena, 0);
        drop(sends);
        SUPERSEDED.fetch_add(1, Ordering::Relaxed);
        return;
    }
    match &shadow.uploaded {
        Some(object) => {
            #[cfg(feature = "diagnostics")]
            crate::memory::buffer_objects::sent(
                object,
                crate::memory::buffer_objects::Sent::Close,
                beside.as_deref().unwrap_or_default(),
            );
            #[cfg(not(feature = "diagnostics"))]
            crate::memory::buffer_objects::sent(
                object,
                crate::memory::buffer_objects::Sent::Close,
                into,
            );
        }
        None => {
            let i = Upload::Written as usize * 2;
            OWNED_UPLOADS[i].fetch_add(1, Ordering::Relaxed);
            OWNED_UPLOADS[i + 1].fetch_add(len, Ordering::Relaxed);
        }
    }
    let crate::memory::staging::Piece { buffer: upload, offset, arena, .. } = piece;
    sends.sends.push(OwnedSend { copy: shadow.clone(), upload, offset, len, arena });
    OWNED_WAITING.store(true, Ordering::Release);
}

#[cfg(test)]
thread_local! {
    pub(super) static PAUSE: std::cell::Cell<std::time::Duration> = const { std::cell::Cell::new(std::time::Duration::ZERO) };
}

#[cfg(test)]
pub(super) static PAUSES: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
pub(super) fn pause_after_read() {
    let pause = PAUSE.get();
    if !pause.is_zero() {
        PAUSES.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(pause);
    }
}
