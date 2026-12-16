// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::fmt;

const SLOW_US: u64 = 250_000;
const HISTORY: usize = 20;
const CHUNK: usize = 4;
const REPORTS: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Span {
    pub start: u64,
    pub end: u64,
}

impl Span {
    fn duration(self) -> u64 {
        self.end - self.start
    }
}

pub(super) fn peak(slot: &mut Option<Span>, sample: Span) -> bool {
    if sample.end < sample.start || slot.is_some_and(|s| s.duration() >= sample.duration()) {
        return false;
    }
    *slot = Some(sample);
    true
}

#[derive(Default)]
pub(super) struct Events {
    pub curtain: bool,
    pub gap: Option<Span>,
    pub next: Option<&'static str>,
    pub object_prep: Option<Span>,
    pub value: Option<Span>,
    pub fence: Option<Span>,
    pub unmet_values: u32,
    pub flushed_fences: u32,
    pub flushed_runs: u32,
    pub release: Option<Span>,
    pub title_calls: u32,
    pub generated_calls: u32,
    pub title_present: Option<Span>,
    pub generated_present: Option<Span>,
}

impl Events {
    pub fn presented(&mut self, generated: bool, call: Span) {
        let (count, longest) = if generated {
            (&mut self.generated_calls, &mut self.generated_present)
        } else {
            (&mut self.title_calls, &mut self.title_present)
        };
        *count = count.saturating_add(1);
        peak(longest, call);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Gpu {
    pub busy_us: u64,
    pub span_us: u64,
    pub split_us: Option<[u64; 3]>,
}

#[derive(Debug, PartialEq, Eq)]
enum Sample {
    Pending,
    Missing,
    Measured { lag: u64, gpu: Gpu },
}

struct Frame {
    title: u64,
    timed: Option<u64>,
    interval: Option<Span>,
    deferred: bool,
    suspended: bool,
    events: Events,
    sample: Sample,
}

#[derive(Default)]
pub(super) struct Series {
    previous: Option<(u64, u64)>,
    last_send: Option<u64>,
    pub events: Events,
    pending: VecDeque<Frame>,
    run: u64,
    chunk: Vec<Frame>,
    reports: usize,
}

impl Series {
    pub fn send(&mut self, now: u64, origin: &'static str) {
        if let Some(start) = self.last_send.replace(now)
            && peak(&mut self.events.gap, Span { start, end: now })
        {
            self.events.next = Some(origin);
        }
    }

    pub fn end(
        &mut self,
        title: u64,
        timed: Option<u64>,
        end: u64,
        deferred: bool,
        suspended: bool,
    ) {
        let interval = self
            .previous
            .replace((title, end))
            .and_then(|(prior, start)| {
                (prior.checked_add(1) == Some(title) && start <= end).then_some(Span { start, end })
            });
        if self.pending.len() == HISTORY {
            self.pending.pop_front();
            self.run = 0;
            self.chunk.clear();
        }
        self.pending.push_back(Frame {
            title,
            timed,
            interval,
            deferred,
            suspended,
            events: std::mem::take(&mut self.events),
            sample: if timed.is_some() {
                Sample::Pending
            } else {
                Sample::Missing
            },
        });
    }

    pub fn card(&mut self, timed: u64, ended: u64, gpu: Option<Gpu>) {
        let Some(lag) = ended.checked_sub(timed) else {
            return;
        };
        if let Some(frame) = self.pending.iter_mut().find(|f| f.timed == Some(timed))
            && frame.sample == Sample::Pending
        {
            frame.sample = match gpu {
                Some(gpu) => Sample::Measured { lag, gpu },
                None => Sample::Missing,
            };
        }
    }

    pub fn next(&mut self, finish: bool) -> Option<Report> {
        while let Some(first) = self.pending.front() {
            if first.sample == Sample::Pending && self.pending.len() < HISTORY && !finish {
                return None;
            }
            let mut frame = self.pending.pop_front()?;
            if frame.sample == Sample::Pending {
                frame.sample = Sample::Missing;
            }
            if frame.interval.is_some_and(|i| i.duration() >= SLOW_US) {
                self.run = self.run.saturating_add(1);
                self.chunk.push(frame);
                if self.chunk.len() == CHUNK {
                    return self.take();
                }
            } else if let Some(report) = self.recovered() {
                return Some(report);
            }
        }
        if finish { self.recovered() } else { None }
    }

    fn recovered(&mut self) -> Option<Report> {
        let report = self.take();
        self.run = 0;
        report
    }

    fn take(&mut self) -> Option<Report> {
        if self.run < 2 || self.chunk.is_empty() || self.reports == REPORTS {
            self.chunk.clear();
            return None;
        }
        self.reports += 1;
        Some(Report {
            run: self.run,
            frames: std::mem::take(&mut self.chunk),
            limit: self.reports == REPORTS,
        })
    }
}

pub(super) struct Report {
    run: u64,
    frames: Vec<Frame>,
    pub limit: bool,
}

struct Range(Option<Span>);

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(s) => write!(f, "{}..{}", s.start, s.end),
            None => f.write_str("?"),
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "consecutive={} unit=us", self.run)?;
        for frame in &self.frames {
            let Some(interval) = frame.interval else {
                continue;
            };
            let e = &frame.events;
            write!(
                f,
                " [title={} end={} dt={} curtain={} deferred={} suspended={} \
                 title_calls={} generated_calls={} present={} generated_present={} \
                 release={} value={} fence={} unmet_values={} flushed_fences={} flushed_runs={} \
                 send_gap={} next={} object_prep={}",
                frame.title,
                interval.end,
                interval.duration(),
                e.curtain,
                frame.deferred,
                frame.suspended,
                e.title_calls,
                e.generated_calls,
                Range(e.title_present),
                Range(e.generated_present),
                Range(e.release),
                Range(e.value),
                Range(e.fence),
                e.unmet_values,
                e.flushed_fences,
                e.flushed_runs,
                Range(e.gap),
                e.next.unwrap_or("?"),
                Range(e.object_prep),
            )?;
            if let Some(id) = frame.timed {
                write!(f, " gpu_frame={id}")?;
            }
            match frame.sample {
                Sample::Measured { lag, gpu } => {
                    write!(f, " lag={lag} busy={} span={}", gpu.busy_us, gpu.span_us)?;
                    match gpu.split_us {
                        Some([before, after, objects]) => {
                            write!(
                                f,
                                " unsent={before} sent={after} unsent_to_objects={objects}"
                            )?;
                        }
                        None => f.write_str(" split=?")?,
                    }
                }
                Sample::Missing | Sample::Pending => f.write_str(" gpu=?")?,
            }
            f.write_str("]")?;
        }
        Ok(())
    }
}
