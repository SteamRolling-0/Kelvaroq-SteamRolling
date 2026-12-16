// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Write as _;

use crate::overlay::menu::font::{Font, Style};

use super::super::super::draw::DrawList;
use super::super::super::words::DASH;
use super::super::palette::*;
use super::super::{
    ABOVE_TITLE, Block, Inputs, TITLE_LINE, VRAM_LABEL, c, fit_left, fit_right, metrics, ms, used,
    vram_cache,
};
use super::{GAP, ROW_PAD, divider};

pub(super) type Section = fn(&mut DrawList, &mut Block, &Inputs);

pub(super) fn pair(
    out: &mut DrawList,
    i: &Inputs,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
    one: Section,
    two: Section,
) -> f32 {
    let gap = GAP * s;
    let column = (width - gap) / 2.0;
    let mut left = tight(i.font, x, column, y, s);
    let mut right = tight(i.font, x + column + gap, column, y, s);
    one(out, &mut left, i);
    two(out, &mut right, i);
    let bottom = left.y.max(right.y);
    divider(out, x + column + gap / 2.0, y, bottom, s);
    bottom
}

pub(super) fn stacked(
    out: &mut DrawList,
    i: &Inputs,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
    one: Section,
    two: Section,
) -> f32 {
    let mut b = tight(i.font, x, width, y, s);
    one(out, &mut b, i);
    two(out, &mut b, i);
    b.y
}

fn tight(font: &Font, x: f32, w: f32, y: f32, s: f32) -> Block<'_> {
    let mut b = Block::new(font, x, w, y, s);
    b.row_pad = ROW_PAD;
    b
}

impl Block<'_> {
    fn title_named(&mut self, out: &mut DrawList, title: &str, name: &str) {
        if !self.first {
            self.y += (ABOVE_TITLE * self.s).round();
        }
        self.first = false;
        let h = (TITLE_LINE * self.s).round();
        let upper = title.to_uppercase();
        let end = fit_left(
            out,
            self.font,
            Style::Caps,
            self.x,
            self.base(Style::Caps, h),
            &upper,
            self.w,
            c(FAINT, 1.0),
        );
        let room = self.x + self.w - end - 10.0 * self.s;
        if !name.is_empty() && room > 12.0 * self.s {
            let style = [Style::Body, Style::Small]
                .into_iter()
                .find(|&st| self.font.measure(st, name, 0.0) <= room)
                .unwrap_or(Style::Small);
            fit_right(
                out,
                self.font,
                style,
                self.x + self.w,
                self.base(style, h),
                name,
                room,
                c(INK, 1.0),
            );
        }
        self.y += h;
    }

    fn row_noted(
        &mut self,
        out: &mut DrawList,
        label: &str,
        note: Option<&str>,
        value: &str,
        tone: u32,
    ) {
        let Some(note) = note else {
            return self.row(out, label, value, tone);
        };
        self.first = false;
        let h = self.pitch();
        let s = self.s;
        let value_w = self.font.measure(Style::Mono, value, 0.0).min(self.w * 0.6);
        let base = self.base(Style::Small, h);
        let room = self.w - value_w - 10.0 * s;
        let e = fit_left(
            out,
            self.font,
            Style::Small,
            self.x,
            base,
            label,
            room,
            c(MUTED, 1.0),
        );
        let note_room = self.x + room - e - 6.0 * s;
        if note_room > 12.0 * s {
            fit_left(
                out,
                self.font,
                Style::Small,
                e + 6.0 * s,
                base,
                note,
                note_room,
                c(FAINT, 1.0),
            );
        }
        fit_right(
            out,
            self.font,
            Style::Mono,
            self.x + self.w,
            self.base(Style::Mono, h),
            value,
            value_w,
            c(tone, 1.0),
        );
        self.y += h;
    }
}

pub(super) fn cpu(out: &mut DrawList, b: &mut Block, i: &Inputs) {
    let (w, st) = (&*i.sample.words, i.sample);
    b.title_named(out, &w.cpu, i.info.map_or("", |i| i.cpu.as_str()));
    for (label, value, hot) in [
        (&w.total, st.cpu_total, 90.0),
        (&w.process, st.cpu_process, 90.0),
        (&w.busiest, st.cpu_busiest, 95.0),
    ] {
        let text = value.map_or_else(|| DASH.to_string(), |v| w.percent(v));
        b.row(
            out,
            label,
            &text,
            if value.is_some_and(|v| v >= hot) {
                WARM
            } else {
                INK
            },
        );
    }
    b.row(out, &w.submit, &ms(w, i.per_second[0]), INK);
}

pub(super) fn gpu(out: &mut DrawList, b: &mut Block, i: &Inputs) {
    let (w, st) = (&*i.sample.words, i.sample);
    b.title_named(out, &w.gpu, i.info.map_or("", |i| i.gpu.as_str()));
    let busy = metrics::gpu_load(i);
    b.row(
        out,
        &w.busy,
        &busy.map_or_else(|| DASH.to_string(), |v| w.percent(v)),
        INK,
    );
    if let Some(v) = i.card {
        b.row(out, &w.card_time, &ms(w, Some(v)), INK);
    }
    b.row(out, &w.card_wait, &ms(w, i.per_second[1]), INK);
    if st.gpu_temp.is_some() || st.gpu_clock.is_some() || st.gpu_power.is_some() {
        let mut t = String::new();
        let mut sep = "";
        if let Some(temp) = st.gpu_temp {
            let _ = write!(t, "{temp} \u{B0}C");
            sep = " \u{B7} ";
        }
        if let Some(clock) = st.gpu_clock {
            let _ = write!(t, "{sep}{clock} MHz");
            sep = " \u{B7} ";
        }
        if let Some(power) = st.gpu_power {
            let _ = write!(t, "{sep}{power:.0} W");
        }
        b.row(
            out,
            &w.sensors,
            &t,
            if st.gpu_temp.is_some_and(|c| c >= 85) {
                WARM
            } else {
                INK
            },
        );
    }
}

pub(super) fn memory(out: &mut DrawList, b: &mut Block, i: &Inputs) {
    let (w, st) = (&*i.sample.words, i.sample);
    b.title(out, &w.memory);
    b.row(out, &w.ram, &used(w, st.ram), INK);
    b.bar(
        out,
        st.ram
            .map(|(used, total)| used as f32 / total.max(1) as f32),
    );
    if *VRAM_LABEL {
        b.vram_details(out, st, true);
    } else {
        let cache = vram_cache(w, st.vram_cache);
        b.row_noted(out, &w.vram, cache.as_deref(), &used(w, st.vram), INK);
        b.bar(
            out,
            st.vram
                .map(|(used, budget)| used as f32 / budget.max(1) as f32),
        );
        b.budget_source(out, st);
    }
    b.row(out, &w.shared, &used(w, st.shared), INK);
}

pub(super) fn config(out: &mut DrawList, b: &mut Block, i: &Inputs) {
    let (w, st) = (&*i.sample.words, i.sample);
    b.title(out, &w.config);
    metrics::configuration(out, b, st, true);
    let rays = if st.rt_unavailable || crate::raytracing::structures::title_shadows_off() {
        w.off.as_str()
    } else {
        "DXR"
    };
    let rays = if super::super::unified_metrics() && !st.scene {
        "–"
    } else {
        rays
    };
    b.row(out, &w.ray_tracing, rays, INK);
}
