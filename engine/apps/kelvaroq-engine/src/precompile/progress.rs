// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kelvaroq_hle::modules::graphics::d3d12x::offline::AtWork;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Starting,
    Building,
    Saving,
    Done,
    Cancelled,
    Failed,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Phase::Starting => "starting",
            Phase::Building => "building",
            Phase::Saving => "saving",
            Phase::Done => "done",
            Phase::Cancelled => "cancelled",
            Phase::Failed => "failed",
        }
    }
}

pub(crate) fn path_for(pipelines: &Path) -> Option<PathBuf> {
    let set = std::env::var_os("KELVAROQ_PRECOMPILE_PROGRESS");
    match set {
        Some(v) if v == "0" => None,
        Some(v) if !v.is_empty() => Some(PathBuf::from(v)),
        _ => Some(pipelines.join("precompile-progress.json")),
    }
}

pub(crate) struct Progress {
    path: Option<PathBuf>,
    threads: usize,
    at_work: Option<AtWork>,
    time_left: Option<Option<Duration>>,
    began: Instant,
    building_since: Option<Instant>,
    written: Option<Instant>,
    phase: Phase,
    done: usize,
    total: usize,
    failed: usize,
    recent: VecDeque<(Instant, usize)>,
}

impl Progress {
    pub(crate) fn new(path: Option<PathBuf>) -> io::Result<Progress> {
        let mut p = Progress {
            path,
            threads: 0,
            at_work: None,
            time_left: None,
            began: Instant::now(),
            building_since: None,
            written: None,
            phase: Phase::Starting,
            done: 0,
            total: 0,
            failed: 0,
            recent: VecDeque::new(),
        };
        p.write()?;
        Ok(p)
    }

    pub(crate) fn threads(&mut self, threads: usize) {
        self.threads = threads;
    }

    pub(crate) fn at_work(&mut self, at_work: AtWork) {
        self.at_work = Some(at_work);
    }

    pub(crate) fn time_left(&mut self, answer: Option<Option<Duration>>) {
        self.time_left = answer;
    }

    pub(crate) fn counts(&mut self, done: usize, total: usize, failed: usize) {
        let now = Instant::now();
        if self.phase == Phase::Starting && total > 0 {
            self.phase = Phase::Building;
            self.building_since = Some(now);
        }
        (self.done, self.total, self.failed) = (done, total, failed);
        self.recent.push_back((now, done));
        while self
            .recent
            .front()
            .is_some_and(|&(t, _)| now - t > Duration::from_secs(60))
            && self.recent.len() > 2
        {
            self.recent.pop_front();
        }
        if self
            .written
            .is_none_or(|t| now - t >= Duration::from_millis(200))
        {
            let _ = self.write();
        }
    }

    pub(crate) fn phase(&mut self, phase: Phase) -> io::Result<()> {
        if phase == Phase::Building && self.building_since.is_none() {
            self.building_since = Some(Instant::now());
        }
        self.phase = phase;
        for _ in 0..4 {
            match self.write() {
                Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => {
                    std::thread::sleep(Duration::from_millis(50))
                }
                result => return result,
            }
        }
        self.write()
    }

    fn per_second(&self) -> f64 {
        match (self.recent.front(), self.recent.back()) {
            (Some(&(t0, d0)), Some(&(t1, d1))) if t1 > t0 => {
                (d1 - d0) as f64 / (t1 - t0).as_secs_f64()
            }
            _ => 0.0,
        }
    }

    fn eta(&self) -> Option<Duration> {
        match self.time_left {
            Some(answer) => by_costs(self.done, self.total, self.building_since.is_some(), answer),
            None => eta(
                self.done,
                self.total,
                self.building_since.map(|t| t.elapsed()),
                self.per_second(),
            ),
        }
    }

    fn eta_basis(&self) -> &'static str {
        if self.time_left.is_some() { "costs" } else { "rate" }
    }

    fn json(&self) -> String {
        let fraction = if self.total == 0 {
            1.0
        } else {
            self.done as f64 / self.total as f64
        };
        let eta = self
            .eta()
            .map_or("null".to_owned(), |d| d.as_millis().to_string());
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        format!(
            "{{\"schema\":1,\"pid\":{},\"phase\":\"{}\",\"source\":\"created\",\"done\":{},\"total\":{},\"failed\":{},\
             \"fraction\":{:.4},\"elapsed_ms\":{},\"eta_ms\":{},\"eta_basis\":\"{}\",\"per_second\":{:.2},\"threads\":{},{},\"updated_unix_ms\":{}}}\n",
            std::process::id(),
            self.phase.name(),
            self.done,
            self.total,
            self.failed,
            fraction,
            self.began.elapsed().as_millis(),
            eta,
            self.eta_basis(),
            self.per_second(),
            self.threads,
            at_work_fields(self.at_work.as_ref()),
            unix
        )
    }

    fn write(&mut self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        self.written = Some(Instant::now());
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let result = std::fs::File::create(&tmp)
            .and_then(|mut f| f.write_all(self.json().as_bytes()))
            .and_then(|()| std::fs::rename(&tmp, path));
        if result.is_err() {
            let _ = std::fs::remove_file(tmp);
        }
        result
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        if matches!(
            self.phase,
            Phase::Starting | Phase::Building | Phase::Saving
        ) {
            self.phase = Phase::Failed;
            let _ = self.write();
        }
    }
}

fn at_work_fields(w: Option<&AtWork>) -> String {
    let text = |v: Option<&str>| v.map_or("null".to_owned(), |v| format!("\"{v}\""));
    let (busy, allowed, floor, cap, started, free_mb, bound) =
        w.map_or((0, 0, 0, 0, 0, 0, "null".to_owned()), |w| {
            (
                w.busy,
                w.allowed,
                w.floor,
                w.cap,
                w.started,
                w.free_mb,
                format!("\"{}\"", w.bound.name()),
            )
        });
    let card_cap = w.map_or(0, |w| w.card_cap);
    let (vendor, arch, reason) = (
        text(w.and_then(|w| w.card_vendor)),
        text(w.and_then(|w| w.card_arch)),
        text(w.and_then(|w| w.card_cap_reason)),
    );
    format!(
        "\"threads_at_work\":{busy},\"threads_allowed\":{allowed},\"threads_floor\":{floor},\"threads_cap\":{cap},\
         \"threads_started\":{started},\"free_mb\":{free_mb},\"threads_bound\":{bound},\"threads_card_cap\":{card_cap},\
         \"card_vendor\":{vendor},\"card_arch\":{arch},\"card_cap_reason\":{reason}"
    )
}

fn by_costs(done: usize, total: usize, building: bool, answer: Option<Duration>) -> Option<Duration> {
    if !building {
        return None;
    }
    if total == 0 || done >= total {
        return Some(Duration::ZERO);
    }
    answer
}

pub(crate) fn eta(
    done: usize,
    total: usize,
    building: Option<Duration>,
    per_second: f64,
) -> Option<Duration> {
    let building = building?;
    if total == 0 || done >= total {
        return Some(Duration::ZERO);
    }
    if building < Duration::from_secs(5) || done * 100 < total || per_second <= 0.0 {
        return None;
    }
    Some(Duration::from_secs_f64((total - done) as f64 / per_second))
}
