// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

#[derive(Clone, Copy)]
pub(super) enum Cause {
    Stage,
    Standing,
    Build,
    Record,
    Translate,
    Reused,
    Own,
}

const LABELS: [&str; 14] = [
    "stage",
    "standing",
    "build",
    "record",
    "translate",
    "reused",
    "plain",
    "twins",
    "bytes",
    "twins+bytes",
    "past",
    "twins+past",
    "bytes+past",
    "twins+bytes+past",
];

#[derive(Default, Clone, Copy)]
struct Sample {
    calls: u64,
    ns: u64,
}

type Row = [Sample; LABELS.len()];
static ROWS: Mutex<Vec<Arc<Mutex<Row>>>> = Mutex::new(Vec::new());

thread_local! {
    static MINE: Arc<Mutex<Row>> = {
        let row = Arc::new(Mutex::new(Row::default()));
        ROWS.lock().unwrap_or_else(|e| e.into_inner()).push(row.clone());
        row
    };
}

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_RECORD_CENSUS").is_some_and(|v| v == "1"))
}

pub(super) struct Timer(Option<Instant>);

impl Timer {
    #[inline]
    pub(super) fn start() -> Self {
        Self(enabled().then(Instant::now))
    }

    #[inline]
    pub(super) fn end(self, cause: Cause) {
        if let Some(start) = self.0 {
            record(start, cause as usize);
        }
    }

    #[inline]
    pub(super) fn replacements(self, twins: bool, bytes: bool, past: bool) {
        if let Some(start) = self.0 {
            record(start, bucket(twins, bytes, past));
        }
    }
}

fn bucket(twins: bool, bytes: bool, past: bool) -> usize {
    Cause::Own as usize + usize::from(twins) + 2 * usize::from(bytes) + 4 * usize::from(past)
}

#[cold]
fn record(start: Instant, index: usize) {
    let ns = start.elapsed().as_nanos() as u64;
    MINE.with(|row| {
        let mut row = row.lock().unwrap_or_else(|e| e.into_inner());
        row[index].calls += 1;
        row[index].ns += ns;
    });
}

fn drain(rows: &mut Vec<Arc<Mutex<Row>>>) -> Row {
    let mut total = Row::default();
    rows.retain(|row| {
        let mut source = row.lock().unwrap_or_else(|e| e.into_inner());
        for (sum, entry) in total.iter_mut().zip(source.iter_mut()) {
            sum.calls += entry.calls;
            sum.ns += entry.ns;
            *entry = Sample::default();
        }
        Arc::strong_count(row) > 1
    });
    total
}

fn summary(row: Row) -> String {
    use std::fmt::Write;
    let mut line = String::new();
    for (name, sample) in LABELS.iter().zip(row) {
        let ms = sample.ns as f64 / 1e6;
        let mean = sample.ns as f64 / sample.calls.max(1) as f64;
        let _ = write!(line, " {name}={}/{ms:.4}/{mean:.1}", sample.calls);
    }
    line
}

pub(in crate::submission) fn boundary(frame: u64) {
    if enabled() {
        let row = drain(&mut ROWS.lock().unwrap_or_else(|e| e.into_inner()));
        if row.iter().any(|s| s.calls != 0) {
            tracing::info!(frame, "record census (calls/ms/mean ns){}", summary(row));
        }
    }
}

#[cfg(test)]
pub(super) fn check_stream(draws: u64, stand: bool) {
    let rows = drain(&mut ROWS.lock().unwrap_or_else(|e| e.into_inner()));
    let calls = |cause: Cause| rows[cause as usize].calls;
    assert_eq!(calls(Cause::Stage), draws);
    assert_eq!(calls(Cause::Standing) + calls(Cause::Build), draws);
    assert!(calls(Cause::Standing) > 0 && calls(Cause::Build) > 0);
    assert!(calls(Cause::Translate) > 0);
    assert_eq!(calls(Cause::Reused) != 0, stand);
    assert!(rows[bucket(false, false, false)].calls > 0);
    assert!(rows[bucket(false, false, true)].calls > 0);
    assert_eq!(
        rows[Cause::Reused as usize..]
            .iter()
            .map(|s| s.calls)
            .sum::<u64>(),
        draws
    );
    println!("record census (calls/ms/mean ns){}", summary(rows));
}
