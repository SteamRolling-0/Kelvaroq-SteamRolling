// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(crate) const DEFAULT_PROGRAMS: [u64; 7] = [
    0x488b_12f5_81b3_7bfc,
    0x6fad_2980_c277_4c90,
    0xbf41_04c2_4fc7_1d49,
    0xdf58_31eb_7400_953d,
    0x34fb_51b8_a031_0e82,
    0x8cb2_7ccf_2d50_c606,
    0x51b2_cf55_e244_b3f5,
];

const LINE: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq, Eq)]
struct Parsed {
    programs: Vec<u64>,
    invalid: Vec<String>,
}

fn parse_switch(value: Option<&str>) -> Parsed {
    let value = value.map_or("", str::trim);
    if value.is_empty() || value == "0" {
        return Parsed {
            programs: Vec::new(),
            invalid: Vec::new(),
        };
    }
    if value == "1" {
        return Parsed {
            programs: DEFAULT_PROGRAMS.to_vec(),
            invalid: Vec::new(),
        };
    }
    let mut programs = Vec::new();
    let mut invalid = Vec::new();
    for part in value.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match (part.len() == 16)
            .then(|| u64::from_str_radix(part, 16).ok())
            .flatten()
        {
            Some(hash) if !programs.contains(&hash) => programs.push(hash),
            Some(_) => {}
            None => invalid.push(part.to_owned()),
        }
    }
    Parsed { programs, invalid }
}

#[derive(Debug)]
struct Tally {
    programs: Vec<u64>,
    pictures: u64,
    seen_in: Vec<u64>,
    dispatches: Vec<u64>,
    open: Vec<u64>,
}

impl Tally {
    fn new(programs: Vec<u64>) -> Self {
        let n = programs.len();
        Self {
            programs,
            pictures: 0,
            seen_in: vec![0; n],
            dispatches: vec![0; n],
            open: vec![0; n],
        }
    }

    fn count(&mut self, hash: u64) {
        if let Some(i) = self.programs.iter().position(|&p| p == hash) {
            self.open[i] += 1;
        }
    }

    fn close_picture(&mut self) {
        self.pictures += 1;
        for (i, open) in self.open.iter_mut().enumerate() {
            if *open > 0 {
                self.seen_in[i] += 1;
                self.dispatches[i] += *open;
                *open = 0;
            }
        }
    }

    fn take_line(&mut self) -> String {
        let ran: Vec<String> = (0..self.programs.len())
            .filter(|&i| self.dispatches[i] > 0)
            .map(|i| {
                format!(
                    "{:016x} in {} frames, {} dispatches",
                    self.programs[i], self.seen_in[i], self.dispatches[i]
                )
            })
            .collect();
        let never: Vec<String> = (0..self.programs.len())
            .filter(|&i| self.dispatches[i] == 0)
            .map(|i| format!("{:016x}", self.programs[i]))
            .collect();
        let line = format!(
            "pass watch (KELVAROQ_PASS_WATCH): over {} frames: {}; never seen: {}",
            self.pictures,
            if ran.is_empty() {
                "none ran".to_owned()
            } else {
                ran.join("; ")
            },
            if never.is_empty() {
                "none".to_owned()
            } else {
                never.join(", ")
            },
        );
        self.pictures = 0;
        self.seen_in.fill(0);
        self.dispatches.fill(0);
        line
    }
}

struct Watch {
    tally: Mutex<Tally>,
    last_line: Mutex<Instant>,
}

fn watch() -> Option<&'static Watch> {
    static WATCH: OnceLock<Option<Watch>> = OnceLock::new();
    WATCH
        .get_or_init(|| {
            let parsed = parse_switch(std::env::var("KELVAROQ_PASS_WATCH").ok().as_deref());
            for bad in &parsed.invalid {
                tracing::warn!(element = %bad, "pass watch: KELVAROQ_PASS_WATCH element ignored, not 16 hexadecimal digits");
            }
            if parsed.programs.is_empty() {
                return None;
            }
            tracing::info!(programs = parsed.programs.len(), "pass watch: on (KELVAROQ_PASS_WATCH)");
            Some(Watch { tally: Mutex::new(Tally::new(parsed.programs)), last_line: Mutex::new(Instant::now()) })
        })
        .as_ref()
}

pub(crate) fn note_dispatch(hash: &str) {
    let Some(watch) = watch() else { return };
    if let Ok(hash) = u64::from_str_radix(hash, 16) {
        watch
            .tally
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .count(hash);
    }
}

pub(crate) fn presented() {
    let Some(watch) = watch() else { return };
    let mut tally = watch.tally.lock().unwrap_or_else(|e| e.into_inner());
    tally.close_picture();
    let mut last = watch.last_line.lock().unwrap_or_else(|e| e.into_inner());
    if last.elapsed() >= LINE {
        *last = Instant::now();
        tracing::info!("{}", tally.take_line());
    }
}
