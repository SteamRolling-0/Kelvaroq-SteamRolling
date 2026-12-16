// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use super::host::GraphicsState;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on_from(std::env::var_os("KELVAROQ_PIPELINE_STATE_SHARE").as_deref()))
}

fn on_from(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

static STATES: Table = Table::new();

pub(crate) fn open() -> Window<'static> {
    if on() { STATES.open() } else { Window(None) }
}

pub(crate) fn share(identity: &[u8], build: impl FnOnce() -> GraphicsState) -> Arc<GraphicsState> {
    STATES.share(identity, build)
}

struct Table(Mutex<Option<Open>>);

#[derive(Default)]
struct Open {
    windows: usize,
    asked: u64,
    states: HashMap<Box<[u8]>, Kept>,
}

struct Kept(Arc<GraphicsState>);

unsafe impl Send for Kept {}

#[must_use = "the window closes when dropped"]
pub(crate) struct Window<'a>(Option<&'a Table>);

impl Drop for Window<'_> {
    fn drop(&mut self) {
        if let Some(table) = self.0 {
            table.close();
        }
    }
}

impl Table {
    const fn new() -> Table {
        Table(Mutex::new(None))
    }

    fn open(&self) -> Window<'_> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(Open::default).windows += 1;
        Window(Some(self))
    }

    fn close(&self) {
        let closed = {
            let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(table) = open.as_mut() else { return };
            table.windows -= 1;
            if table.windows > 0 {
                return;
            }
            open.take()
        };
        if let Some(closed) = closed
            && closed.asked > 0
        {
            tracing::info!(
                asked = closed.asked,
                distinct = closed.states.len(),
                "pipelines: graphics states shared while the list was read (KELVAROQ_PIPELINE_STATE_SHARE)"
            );
        }
    }

    #[allow(clippy::arc_with_non_send_sync)]
    fn share(&self, identity: &[u8], build: impl FnOnce() -> GraphicsState) -> Arc<GraphicsState> {
        let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(table) = open.as_mut() else {
            drop(open);
            return Arc::new(build());
        };
        table.asked += 1;
        if let Some(kept) = table.states.get(identity) {
            return kept.0.clone();
        }
        let state = Arc::new(build());
        table.states.insert(identity.into(), Kept(state.clone()));
        state
    }
}
