// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};

pub(crate) fn keep_room() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = keep_room_asked(std::env::var("KELVAROQ_KEEP_ROOM").ok().as_deref());
        tracing::info!(
            on,
            "retained room: the vectors a frame empties {} (KELVAROQ_KEEP_ROOM=0: made new each time, as before; on by \
             default)",
            if on { "keep their capacity for the next frame" } else { "are dropped and made again" }
        );
        on
    })
}

pub(crate) fn keep_room_asked(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some("0" | "off" | "false"))
}

pub(crate) struct Room<T> {
    kept: Mutex<Vec<Vec<T>>>,
    most: usize,
    places: usize,
}

unsafe impl<T> Send for Room<T> {}
unsafe impl<T> Sync for Room<T> {}

impl<T> Room<T> {
    pub(crate) const fn new(most: usize, places: usize) -> Self {
        Room { kept: Mutex::new(Vec::new()), most, places }
    }

    pub(crate) fn take(&self, at_least: usize) -> Vec<T> {
        self.take_if(keep_room(), at_least)
    }

    pub(crate) fn give(&self, v: Vec<T>) {
        self.give_if(keep_room(), v)
    }

    fn take_if(&self, on: bool, at_least: usize) -> Vec<T> {
        if !on {
            return Vec::new();
        }
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let mut v = kept.unwrap_or_default();
        v.reserve(at_least);
        v
    }

    fn give_if(&self, on: bool, mut v: Vec<T>) {
        v.clear();
        if !on || v.capacity() == 0 || v.capacity() > self.places {
            return;
        }
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if kept.len() < self.most {
            kept.push(v);
        }
    }

    #[cfg(test)]
    fn kept(&self) -> usize {
        self.kept.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}
