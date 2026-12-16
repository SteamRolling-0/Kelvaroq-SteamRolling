// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, VecDeque};

pub const NS: i64 = 1_000_000_000;

pub fn to_ns(ticks: i64, hz: i64) -> i64 {
    if hz <= 0 {
        return 0;
    }
    (i128::from(ticks) * i128::from(NS) / i128::from(hz)) as i64
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: String,
    pub name: String,
    pub ns: i64,
}

pub fn event(line: &str) -> Option<Event> {
    let kind = string_field(line, "event")?;
    let name = string_field(line, "name")?;
    let (ticks, hz) = (int_field(line, "qpc_ticks")?, int_field(line, "qpc_hz")?);
    (ticks > 0 && hz > 0).then(|| Event { kind, name, ns: to_ns(ticks, hz) })
}

fn after_key(line: &str, key: &str) -> Option<usize> {
    let quoted = format!("\"{key}\"");
    let at = line.find(&quoted)? + quoted.len();
    let rest = &line[at..];
    let colon = rest.find(|c: char| !c.is_whitespace())?;
    if !rest[colon..].starts_with(':') {
        return None;
    }
    let skip = rest[colon + 1..].find(|c: char| !c.is_whitespace())?;
    Some(at + colon + 1 + skip)
}

fn string_field(line: &str, key: &str) -> Option<String> {
    let at = after_key(line, key)?;
    let rest = line[at..].strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => out.push(chars.next()?),
            c => out.push(c),
        }
    }
    None
}

pub fn int_field(line: &str, key: &str) -> Option<i64> {
    let at = after_key(line, key)?;
    let rest = &line[at..];
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '-')).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Loading,
    Warmup,
    Flight,
    Night,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    pub zone: usize,
    pub warmup: bool,
    pub round: usize,
    pub seconds: f64,
}

pub type Window = (usize, i64, i64, usize);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Times {
    pub start_ns: i64,
    pub load: f64,
    pub pass: f64,
    pub exit: f64,
}

pub const PASS_SECONDS: f64 = 20.6;

pub fn times(text: &str) -> Option<Times> {
    Some(Times {
        start_ns: int_field(text, "start_qpc_ns")?,
        load: float_field(text, "load_seconds")?,
        pass: float_field(text, "pass_seconds")?,
        exit: float_field(text, "exit_seconds").unwrap_or(0.0),
    })
}

pub fn plan(text: &str) -> Option<Vec<(usize, bool, usize)>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("\"zone\"") {
        let object = &rest[at..];
        let end = object.find('}').unwrap_or(object.len());
        let one = &object[..end];
        let zone = usize::try_from(int_field(one, "zone")?).ok().filter(|&z| z >= 1)?;
        let warmup = bool_field(one, "warmup").unwrap_or(false);
        let round = if warmup { 0 } else { int_field(one, "round").and_then(|r| usize::try_from(r).ok()).filter(|&r| r >= 1).unwrap_or(1) };
        out.push((zone, warmup, round));
        rest = &object[end.min(object.len())..];
        if end == 0 {
            break;
        }
    }
    (!out.is_empty()).then_some(out)
}

pub fn compare(text: &str) -> Option<(usize, usize)> {
    let configs = usize::try_from(int_field(text, "configs")?).ok().filter(|n| (2..=4).contains(n))?;
    let config = usize::try_from(int_field(text, "config")?).ok().filter(|&k| (1..=configs).contains(&k))?;
    Some((config, configs))
}

fn float_field(line: &str, key: &str) -> Option<f64> {
    let at = after_key(line, key)?;
    let rest = &line[at..];
    let end = rest.find(|c: char| !(c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E'))).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn bool_field(line: &str, key: &str) -> Option<bool> {
    let rest = &line[after_key(line, key)?..];
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

#[derive(Debug)]
pub struct Run {
    pub passes: Vec<Pass>,
    pub times: Option<Times>,
    pub zones: usize,
    pub rounds: usize,
    pub events: usize,
    pub anchored: bool,
    pub pass: usize,
    pub zone: usize,
    pub warmup_pass: bool,
    pub round: usize,
    pub phase: Phase,
    left_phase: &'static str,
    since: i64,
    pub windows: Vec<Window>,
    open: Option<(usize, i64, usize)>,
    pub finished: Option<i64>,
    pub failed: bool,
    pub unified: bool,
}

impl Run {
    pub fn new(passes: Vec<Pass>, times: Option<Times>) -> Run {
        let zones = passes.iter().map(|p| p.zone).max().unwrap_or(0);
        let rounds = passes.iter().filter(|p| !p.warmup).map(|p| p.round).max().unwrap_or(1).max(1);
        Run {
            passes,
            times,
            zones,
            rounds,
            events: 0,
            anchored: false,
            pass: 0,
            zone: 0,
            warmup_pass: false,
            round: 0,
            phase: Phase::Loading,
            left_phase: "",
            since: 0,
            windows: Vec::new(),
            open: None,
            finished: None,
            failed: false,
            unified: false,
        }
    }

    pub fn measured(&self) -> usize {
        self.passes.iter().filter(|p| !p.warmup).count()
    }

    pub fn push(&mut self, e: &Event) {
        self.events += 1;
        match (e.kind.as_str(), e.name.as_str()) {
            ("anchor", _) => self.anchored = true,
            ("pass", n) => {
                if let Ok(n) = n.parse::<usize>() {
                    self.anchored = true;
                    self.pass = n;
                    let planned = self.passes.get(n.wrapping_sub(1)).copied();
                    self.zone = planned.map_or(n, |p| p.zone);
                    self.warmup_pass = planned.is_some_and(|p| p.warmup);
                    self.round = planned.map_or(1, |p| p.round);
                    self.phase = Phase::Warmup;
                    (self.left_phase, self.since) = ("pass", e.ns);
                }
            }
            ("phase", "warmup") => self.phase = Phase::Warmup,
            ("phase", "flight") => {
                self.phase = Phase::Flight;
                (self.left_phase, self.since) = ("flight", e.ns);
                self.open = (!self.warmup_pass).then_some((self.zone, e.ns, self.round));
            }
            ("checkpoint", "half") => self.phase = Phase::Night,
            ("finish", "flyover") => {
                (self.left_phase, self.since) = ("done", e.ns);
                if let Some((zone, start, round)) = self.open.take() {
                    self.windows.push((zone, start, e.ns, round));
                }
            }
            ("finish", "session") => {
                self.phase = Phase::Done;
                self.finished = Some(e.ns);
            }
            ("error", _) => {
                self.failed = true;
                self.phase = Phase::Done;
            }
            _ => {}
        }
    }

    fn pass_seconds(&self) -> f64 {
        self.times.map_or(PASS_SECONDS, |t| t.pass)
    }

    fn after(&self, from: usize) -> f64 {
        self.passes.get(from..).map_or(0.0, |rest| rest.iter().map(|p| self.pass_seconds() + p.seconds).sum())
    }

    pub fn total(&self) -> f64 {
        self.times.map_or(0.0, |t| t.load) + self.after(0)
    }

    pub fn seconds_left(&self, now: i64) -> Option<f64> {
        if self.finished.is_some() {
            return Some(0.0);
        }
        if self.failed {
            return None;
        }
        let elapsed = |since: i64| (now - since) as f64 / NS as f64;
        if self.pass == 0 {
            let t = self.times?;
            return Some((t.load - elapsed(t.start_ns)).max(0.0) + self.after(0));
        }
        let current = self.passes.get(self.pass - 1)?;
        let here = match self.left_phase {
            "pass" => (self.pass_seconds() - elapsed(self.since)).max(0.0) + current.seconds,
            "flight" => (current.seconds - elapsed(self.since)).max(0.0),
            _ => 0.0,
        };
        Some(here + self.after(self.pass))
    }

    pub fn flight_at(&self, ns: i64) -> Option<usize> {
        self.windows
            .iter()
            .find(|w| w.1 <= ns && ns < w.2)
            .map(|w| w.0)
            .or_else(|| self.open.filter(|o| o.1 <= ns).map(|o| o.0))
    }

    pub fn flown(&self) -> bool {
        self.measured() > 0 && self.windows.len() >= self.measured()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub ticks: i64,
    pub chain: u32,
    pub generated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub samples: usize,
    pub fps: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub displayed: Option<f64>,
    pub low1: Option<f64>,
    pub low01: Option<f64>,
    pub generated: bool,
}

fn summarize(ms: &[f64]) -> Option<Stats> {
    if ms.is_empty() {
        return None;
    }
    let mut s = ms.to_vec();
    s.sort_by(f64::total_cmp);
    let pick = |f: f64| s[((f * s.len() as f64).ceil() as usize).max(1) - 1];
    let sum: f64 = s.iter().sum();
    let low = |denom: usize| {
        let n = s.len().div_ceil(denom);
        (s.len() >= denom).then(|| 1000.0 * n as f64 / s[s.len() - n..].iter().sum::<f64>())
    };
    Some(Stats {
        samples: s.len(),
        fps: 1000.0 * s.len() as f64 / sum,
        p50: pick(0.50),
        p95: pick(0.95),
        p99: pick(0.99),
        displayed: None,
        low1: low(100),
        low01: low(1000),
        generated: false,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Results {
    pub complete: bool,
    pub overall: Option<Stats>,
    pub zones: Vec<Option<Stats>>,
    pub fps_of_zones: Option<f64>,
    pub series: Option<Series>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Series {
    pub rounds: usize,
    pub done: usize,
    pub fps: f64,
    pub spread: Option<f64>,
}

impl Results {
    pub fn headline(&self, unified: bool) -> Option<f64> {
        if unified {
            self.overall.map(|s| s.fps)
        } else {
            self.mean()
        }
    }

    pub fn mean(&self) -> Option<f64> {
        self.series.map(|s| s.fps).or(self.fps_of_zones).or(self.overall.map(|o| o.fps))
    }

    pub fn slowest(&self) -> Option<(usize, f64)> {
        self.zones
            .iter()
            .enumerate()
            .filter_map(|(i, z)| z.map(|z| (i + 1, z.fps)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }
}

pub fn compute(run: &Run, frames: &[Frame], hz: i64) -> Results {
    compute_over(run, &run.windows, run.measured(), frames, hz)
}

fn compute_over(run: &Run, windows: &[Window], measured: usize, frames: &[Frame], hz: i64) -> Results {
    let complete = run.finished.is_some() && windows.len() == measured;
    let mut results = Results { complete, overall: None, zones: Vec::new(), fps_of_zones: None, series: None };
    if windows.is_empty() || hz <= 0 {
        return results;
    }
    let mut generated = std::collections::HashSet::new();
    let mut shown: HashMap<u32, HashMap<usize, usize>> = HashMap::new();
    let mut by_chain: HashMap<u32, HashMap<usize, Vec<f64>>> = HashMap::new();
    let mut last: HashMap<u32, (i64, usize)> = HashMap::new();
    for f in frames {
        let ns = to_ns(f.ticks, hz);
        let Some((flight, &(zone, _, _, _))) = windows
            .iter()
            .enumerate()
            .find(|(_, w)| w.1 <= ns && ns < w.2)
        else {
            if !f.generated {
                last.remove(&f.chain);
            }
            continue;
        };
        *shown.entry(f.chain).or_default().entry(zone).or_default() += 1;
        if f.generated {
            generated.insert((f.chain, zone));
            continue;
        }
        let segment = if run.unified { flight } else { zone };
        if let Some(&(ticks, z)) = last.get(&f.chain)
            && z == segment
            && f.ticks > ticks
        {
            by_chain.entry(f.chain).or_default().entry(zone).or_default().push((f.ticks - ticks) as f64 * 1000.0 / hz as f64);
        }
        last.insert(f.chain, (f.ticks, segment));
    }
    let Some((&top, main)) = by_chain.iter().max_by_key(|(c, z)| (z.values().map(Vec::len).sum::<usize>(), std::cmp::Reverse(**c))) else {
        return results;
    };
    let displayed = |chain: u32, zones: &[&Window]| {
        let pictures = shown.get(&chain);
        let seconds: f64 = zones.iter().map(|w| (w.2 - w.1) as f64 / 1e9).sum();
        let n: usize = zones.iter().map(|w| pictures.and_then(|p| p.get(&w.0)).copied().unwrap_or(0)).sum();
        (seconds > 0.0 && n > 0).then(|| n as f64 / seconds)
    };
    let all: Vec<f64> = {
        let mut keys: Vec<&usize> = main.keys().collect();
        keys.sort();
        keys.into_iter().flat_map(|k| main[k].iter().copied()).collect()
    };
    results.overall = summarize(&all).map(|mut o| {
        o.generated = generated.iter().any(|&(chain, _)| chain == top);
        o.displayed = displayed(top, &windows.iter().collect::<Vec<_>>());
        o
    });
    for i in 1..=run.zones {
        let chain = if run.unified {
            by_chain.iter().filter_map(|(&chain,zones)| zones.get(&i).map(|v| (v.len(),std::cmp::Reverse(chain))))
                .max().map_or(top, |(_, c)| c.0)
        } else { top };
        let z = by_chain[&chain].get(&i).and_then(|l| summarize(l)).map(|mut z| {
            z.generated = generated.contains(&(chain,i));
            z.displayed = displayed(chain,&windows.iter().filter(|w| w.0 == i).collect::<Vec<_>>());
            z
        });
        results.zones.push(z);
    }
    if !results.zones.is_empty() && results.zones.iter().all(Option::is_some) {
        results.fps_of_zones = Some(results.zones.iter().flatten().map(|z| z.fps).sum::<f64>() / results.zones.len() as f64);
    }
    results
}

pub fn compute_series(run: &Run, frames: &[Frame], hz: i64) -> Results {
    let mut all = compute(run, frames, hz);
    if run.rounds <= 1 {
        return all;
    }
    let each: Vec<Results> = (1..=run.rounds)
        .map(|k| {
            let windows: Vec<Window> = run.windows.iter().copied().filter(|w| w.3 == k).collect();
            let measured = run.passes.iter().filter(|p| !p.warmup && p.round == k).count();
            compute_over(run, &windows, measured, frames, hz)
        })
        .collect();
    let done: Vec<Stats> = each.iter().filter(|r| r.complete).filter_map(|r| r.overall).collect();
    if done.is_empty() {
        return all;
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let of = |f: fn(&Stats) -> f64| mean(&done.iter().map(f).collect::<Vec<_>>());
    let lows = |v: &[Stats], pick: fn(&Stats) -> Option<f64>| {
        v.iter()
            .map(pick)
            .collect::<Option<Vec<_>>>()
            .map(|rates| mean(&rates))
    };
    let fps: Vec<f64> = done.iter().map(|s| s.fps).collect();
    let m = mean(&fps);
    let spread = (fps.len() >= 2).then(|| (fps.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / (fps.len() - 1) as f64).sqrt());
    let shown: Vec<f64> = done.iter().filter_map(|s| s.displayed).collect();
    all.overall = Some(Stats {
        samples: done.iter().map(|s| s.samples).sum(),
        low1: lows(&done, |s| s.low1),
        low01: lows(&done, |s| s.low01),
        generated: done.iter().any(|s| s.generated),
        fps: m,
        p50: of(|s| s.p50),
        p95: of(|s| s.p95),
        p99: of(|s| s.p99),
        displayed: (!shown.is_empty()).then(|| mean(&shown)),
    });
    all.zones = (0..run.zones)
        .map(|i| {
            let z: Vec<Stats> = each.iter().filter(|r| r.complete).filter_map(|r| r.zones.get(i).copied().flatten()).collect();
            (!z.is_empty()).then(|| {
                let of = |f: fn(&Stats) -> f64| mean(&z.iter().map(f).collect::<Vec<_>>());
                let shown: Vec<f64> = z.iter().filter_map(|s| s.displayed).collect();
                Stats {
                    samples: z.iter().map(|s| s.samples).sum(),
                    low1: lows(&z, |s| s.low1),
                    low01: lows(&z, |s| s.low01),
                    generated: z.iter().any(|s| s.generated),
                    fps: of(|s| s.fps),
                    p50: of(|s| s.p50),
                    p95: of(|s| s.p95),
                    p99: of(|s| s.p99),
                    displayed: (!shown.is_empty()).then(|| mean(&shown)),
                }
            })
        })
        .collect();
    all.complete = all.complete && done.len() == run.rounds;
    all.series = Some(Series { rounds: run.rounds, done: done.len(), fps: m, spread });
    all
}

#[derive(Debug, Default)]
pub struct Live {
    recent: VecDeque<Frame>,
    last: HashMap<u32, (i64, Option<usize>)>,
    slow: HashMap<u32, u32>,
    intervals: HashMap<u32, usize>,
    waiting: VecDeque<Frame>,
}

pub const SLOW_MS: f64 = 100.0;
pub const RECENT: i64 = 8;
pub const SETTLE_NS: i64 = NS;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub fps: Option<f64>,
    pub generated: f64,
    pub displayed: f64,
    pub times: Vec<f32>,
    pub slow: u32,
}

impl Live {
    pub fn push(&mut self, frame: Frame) {
        self.recent.push_back(frame);
        self.waiting.push_back(frame);
    }

    pub fn settle(&mut self, run: &Run, hz: i64, newest: i64) {
        while let Some(f) = self.waiting.front().copied() {
            let ns = to_ns(f.ticks, hz);
            if newest - ns < SETTLE_NS {
                break;
            }
            self.waiting.pop_front();
            let zone = run.flight_at(ns);
            if zone.is_none() {
                if !f.generated {
                    self.last.remove(&f.chain);
                }
                continue;
            }
            if f.generated {
                continue;
            }
            if let Some(&(ticks, z)) = self.last.get(&f.chain)
                && z == zone
                && f.ticks > ticks
            {
                *self.intervals.entry(f.chain).or_default() += 1;
                if (f.ticks - ticks) as f64 * 1000.0 / hz as f64 > SLOW_MS {
                    *self.slow.entry(f.chain).or_default() += 1;
                }
            }
            self.last.insert(f.chain, (f.ticks, zone));
        }
        while let Some(f) = self.recent.front() {
            if newest - to_ns(f.ticks, hz) <= RECENT * NS {
                break;
            }
            self.recent.pop_front();
        }
    }

    pub fn now(&self, hz: i64, newest: i64, seconds: i64) -> Now {
        let mut count: HashMap<u32, usize> = HashMap::new();
        for f in &self.recent {
            *count.entry(f.chain).or_default() += 1;
        }
        let Some(main) = count.iter().max_by_key(|(c, n)| (**n, std::cmp::Reverse(**c))).map(|(c, _)| *c) else {
            return Now::default();
        };
        let mut times = Vec::new();
        let (mut sum, mut n, mut generated, mut displayed) = (0.0f64, 0usize, 0usize, 0usize);
        let mut prev: Option<i64> = None;
        for f in self.recent.iter().filter(|f| f.chain == main) {
            let ns = to_ns(f.ticks, hz);
            if newest - ns < NS {
                displayed += 1;
            }
            if f.generated {
                if newest - ns <= NS {
                    generated += 1;
                }
                continue;
            }
            if let Some(p) = prev {
                let ms = (f.ticks - p) as f64 * 1000.0 / hz as f64;
                if newest - ns <= seconds * NS {
                    times.push(ms as f32);
                }
                if newest - ns <= NS {
                    sum += ms;
                    n += 1;
                }
            }
            prev = Some(f.ticks);
        }
        let slow_chain = self.intervals.iter().max_by_key(|(c, n)| (**n, std::cmp::Reverse(**c))).map(|(c, _)| *c);
        Now {
            fps: (n > 0 && sum > 0.0).then(|| 1000.0 * n as f64 / sum),
            generated: generated as f64,
            displayed: displayed as f64,
            times,
            slow: slow_chain.and_then(|c| self.slow.get(&c).copied()).unwrap_or(0),
        }
    }
}
