// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Class {
    Slow = 0,
    Kept = 1,
    Listed = 2,
    Background = 3,
}

pub(crate) const CLASSES: [Class; 4] = [Class::Slow, Class::Kept, Class::Listed, Class::Background];

impl Class {
    fn words(self) -> &'static str {
        match self {
            Class::Slow => "noted slow, made first",
            Class::Kept => "kept for draws or asked for",
            Class::Listed => "listed or created, not asked for",
            Class::Background => "background, waited for by nothing",
        }
    }
}

pub(crate) fn class_of(ahead: bool, slow: bool, kept_or_asked: bool) -> Class {
    if ahead {
        Class::Background
    } else if slow {
        Class::Slow
    } else if kept_or_asked {
        Class::Kept
    } else {
        Class::Listed
    }
}

pub(crate) fn waited_for(queued: u64, title_waits: u64) -> u64 {
    queued.max(title_waits)
}

pub(crate) struct Report {
    pub(crate) over: Duration,
    pub(crate) workers: u64,
    pub(crate) by_class: [(Duration, u64); 4],
    pub(crate) waited_for: u64,
    pub(crate) background_left: u64,
    pub(crate) title_waits: u64,
}

pub(crate) fn text(r: &Report) -> String {
    let total: Duration = r.by_class.iter().map(|(d, _)| *d).sum();
    let room = r.over.as_secs_f64() * r.workers as f64;
    let share = if room > 0.0 { (total.as_secs_f64() / room * 100.0).round() } else { 0.0 };
    let classes: Vec<String> = CLASSES
        .iter()
        .zip(r.by_class.iter())
        .map(|(c, (d, n))| format!("{} {:.1} s ({n})", c.words(), d.as_secs_f64()))
        .collect();
    format!(
        "pipeline workers over the last {:.1} s: {:.1} s of makings on {} workers ({share:.0} % of their time): {}; \
         still to make: {} waited for (the menu's hold and the render phases wait for these), {} in the background; \
         title threads waiting now {}",
        r.over.as_secs_f64(),
        total.as_secs_f64(),
        r.workers,
        classes.join(", "),
        r.waited_for,
        r.background_left,
        r.title_waits,
    )
}
