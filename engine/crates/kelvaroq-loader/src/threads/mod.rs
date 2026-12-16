// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod exit;
mod notice;
mod snapshot;

use std::sync::{Arc, Mutex, Once, PoisonError};

pub(crate) use snapshot::thread_ids_of;

use crate::LoadedImage;

struct Listed {
    image: Arc<LoadedImage>,
    attached: bool,
    quiet: bool,
}

static LIST: Mutex<Vec<Listed>> = Mutex::new(Vec::new());

fn with_list<R>(f: impl FnOnce(&mut Vec<Listed>) -> R) -> R {
    f(&mut LIST.lock().unwrap_or_else(PoisonError::into_inner))
}

fn place(list: &[Listed], base: usize) -> Option<usize> {
    list.iter().position(|listed| listed.image.base() == base)
}

pub(crate) fn register(image: &LoadedImage) {
    notice::keep_callback();
    let fresh = Listed { image: Arc::new(image.clone()), attached: false, quiet: false };
    with_list(|list| {
        list.retain(|listed| listed.image.base() != image.base());
        list.push(fresh);
    });
    crate::report::title_image(image.base());
    crate::report::thread_started();
}

pub(crate) fn mark_attached(base: usize) {
    with_list(|list| {
        let Some(at) = place(list, base) else { return };
        list[at..].rotate_left(1);
        if let Some(last) = list.last_mut() {
            last.attached = true;
        }
    });
    static EXIT_WORK: Once = Once::new();
    EXIT_WORK.call_once(exit::register);
}

pub(crate) fn mark_detached(base: usize) {
    with_list(|list| {
        if let Some(at) = place(list, base) {
            list[at].attached = false;
        }
    });
}

pub(crate) fn forget(base: usize) {
    with_list(|list| list.retain(|listed| listed.image.base() != base));
}

pub fn disable_thread_calls(base: usize) -> Option<bool> {
    with_list(|list| {
        let at = place(list, base)?;
        let listed = &mut list[at];
        let allowed = listed.image.info().tls.is_none();
        listed.quiet |= allowed;
        Some(allowed)
    })
}

fn attached() -> Vec<(Arc<LoadedImage>, bool)> {
    with_list(|list| list.iter().filter(|l| l.attached).map(|l| (Arc::clone(&l.image), !l.quiet)).collect())
}
