// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    AsyncBlock, Attempt, HRESULT, S_OK, SUBMIT, UPDATE_LIMIT, Update, failure, saved, xasync,
};
use std::sync::OnceLock;
use std::sync::mpsc::{self, SyncSender};

type Work = Box<dyn FnOnce() + Send>;
static WRITER: OnceLock<Option<SyncSender<Work>>> = OnceLock::new();

pub(super) fn enabled() -> bool {
    xasync::Deferred::saves_enabled()
}

pub(super) fn start() -> Option<SyncSender<Work>> {
    let (send, receive) = mpsc::sync_channel::<Work>(2);
    std::thread::Builder::new()
        .name("kelvaroq-save".into())
        .spawn(move || {
            for work in receive {
                work();
            }
        })
        .ok()?;
    Some(send)
}

pub(in crate::modules::storage::xgamesave) fn drain() {
    if let Some(Some(writer)) = WRITER.get() {
        let (send, done) = mpsc::channel();
        if writer
            .send(Box::new(move || {
                let _ = send.send(());
            }))
            .is_ok()
        {
            let _ = done.recv();
        }
    }
}

pub(super) fn fits(update: &Update) -> bool {
    update
        .changes
        .iter()
        .try_fold(UPDATE_LIMIT, |left, (_, data)| {
            left.checked_sub(data.as_ref().map_or(0, Vec::len))
        })
        .is_some()
}

pub(super) fn enqueue(update: &Update, block: *mut AsyncBlock) -> Option<HRESULT> {
    if !fits(update) {
        return None;
    }
    let writer = WRITER.get_or_init(start).as_ref()?;
    Some(schedule(writer, update, block))
}

pub(super) fn schedule(
    writer: &SyncSender<Work>,
    update: &Update,
    block: *mut AsyncBlock,
) -> HRESULT {
    let status = match xasync::Deferred::begin(block, (&raw const SUBMIT).cast()) {
        Ok(status) => status,
        Err(hr) => return hr,
    };
    let mut attempt = Attempt::begin(update.watch.as_ref());
    let snapshot = Update {
        watch: None,
        name: update.name.clone(),
        dir: update.dir.clone(),
        display: update.display.clone(),
        changes: update.changes.clone(),
    };
    let started = failure::start();
    let job = Box::new(move || {
        if status.cancelled() {
            return;
        }
        let hr = match snapshot.submit(&mut attempt) {
            Ok(()) => {
                saved(&snapshot.name, &mut attempt);
                S_OK
            }
            Err(error) => error.report(started),
        };
        attempt.submitted();
        attempt.finish(hr, S_OK);
        status.finish(hr);
    });
    if let Err(undelivered) = writer.send(job) {
        (undelivered.0)();
    }
    S_OK
}
