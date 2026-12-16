// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::palette::{INK, MUTED};
use super::{Block, DASH, DrawList, Sample, Style, Words, c, card_full_words, gib, vram_cache};
use crate::memory::card_budget::{
    Source,
    pressure::{WARN_BY_SOURCE, Warning},
};
use crate::overlay::notice::wrap;
use std::borrow::Cow;

pub(super) fn advice<'a>(w: &'a Words, st: &Sample, by_source: bool) -> Option<Cow<'a, str>> {
    match st.warning? {
        Warning::CommitFull => return Some(Cow::Borrowed(&w.warn_commit)),
        Warning::OverBudget | Warning::CardFull => {}
    }
    if by_source {
        match st.vram_source? {
            Source::Dxgi => return Some(Cow::Borrowed(&w.warn_dxgi)),
            Source::Launcher => return Some(Cow::Borrowed(&w.warn_launcher)),
            Source::Margin => return Some(Cow::Borrowed(&w.warn_margin)),
            Source::Physical => {}
        }
    }
    Some(Cow::Owned(card_full_words(
        w,
        st.upscaling.running(),
        st.suited,
    )))
}

fn amounts(w: &Words, usage: Option<(u64, u64)>, capacity: u64) -> [String; 3] {
    let size = |bytes: Option<u64>, digits| match bytes {
        Some(n) => format!("{} {}", w.number(gib(n), digits), w.memory_unit),
        None => DASH.to_string(),
    };
    let used = usage.map(|(used, _)| used);
    let budget = usage.map(|(_, budget)| budget).filter(|&n| n > 0);
    let total = (capacity > 0).then_some(capacity);
    let digits = if capacity.is_multiple_of(1 << 30) {
        0
    } else {
        1
    };
    let exact = match budget {
        Some(bytes) if *crate::overlay::adapter::ENABLED && !bytes.is_multiple_of(1 << 30) => {
            format!(
                "{} {}",
                bytes >> 20,
                crate::overlay::perf::translated("panel.mib")
            )
        }
        _ => size(budget, 1),
    };
    [size(used, 1), exact, size(total, digits)]
}

fn limit_line(w: &Words, limit: u64) -> String {
    use crate::overlay::perf::translated;
    let size = if limit.is_multiple_of(1024) {
        format!("{} {}", limit / 1024, w.memory_unit)
    } else {
        format!("{limit} {}", translated("panel.mib"))
    };
    format!("{} {size}", translated("panel.limit"))
}

fn fraction(usage: Option<(u64, u64)>) -> Option<f32> {
    let (used, budget) = usage?;
    (budget > 0).then(|| used as f32 / budget as f32)
}

impl Block<'_> {
    pub(super) fn budget_source(&mut self, out: &mut DrawList, st: &Sample) {
        if *WARN_BY_SOURCE
            && let Some(source) = st.vram_source
            && st.vram.is_some_and(|(_, budget)| budget > 0)
        {
            for line in wrap(
                self.font,
                Style::Small,
                st.words.vram_source(source),
                self.w,
            ) {
                self.note(out, &line);
            }
        }
    }

    pub(super) fn vram_details(&mut self, out: &mut DrawList, st: &Sample, with_gauge: bool) {
        let w = &st.words;
        let labels = [&w.vram_used, &w.vram_budget, &w.vram_total];
        let values = amounts(w, st.vram, st.vram_capacity);
        let widths = [0, 1, 2].map(|i| {
            self.font
                .measure(Style::Small, labels[i], 0.0)
                .max(self.font.measure(Style::Mono, &values[i], 0.0))
        });
        let gap = (self.w - widths.iter().sum::<f32>()) / 2.0;
        if gap >= 6.0 * self.s {
            let h = self.pitch();
            let label_y = self.base(Style::Small, h);
            self.y += h;
            let value_y = self.base(Style::Mono, h);
            self.y += h;
            let mut x = self.x;
            for ((label, value), width) in labels.into_iter().zip(&values).zip(widths) {
                let centre = x + width / 2.0;
                out.text_centred(
                    self.font,
                    Style::Small,
                    centre,
                    label_y,
                    label,
                    c(MUTED, 1.0),
                );
                out.text_centred(self.font, Style::Mono, centre, value_y, value, c(INK, 1.0));
                x += width + gap;
            }
        } else {
            for (label, value) in labels.into_iter().zip(&values) {
                self.row(out, label, value, INK);
            }
        }
        if with_gauge {
            self.bar(out, fraction(st.vram));
        }
        self.budget_source(out, st);
        if with_gauge && let Some(cache) = vram_cache(w, st.vram_cache) {
            self.note(out, &cache);
        }
        if *crate::overlay::adapter::ENABLED
            && let Some(limit) = crate::overlay::adapter::limit_mib()
        {
            let line = limit_line(w, limit);
            for part in wrap(self.font, Style::Small, &line, self.w) {
                self.note(out, &part);
            }
        }
        for line in wrap(self.font, Style::Small, &w.vram_help, self.w) {
            self.note(out, &line);
        }
    }
}
