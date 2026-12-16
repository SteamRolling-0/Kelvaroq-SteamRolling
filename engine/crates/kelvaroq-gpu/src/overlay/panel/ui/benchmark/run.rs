// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Write as _;

use crate::overlay::bench::{self, Ask, Look, Said};
use crate::overlay::kit;
use crate::overlay::menu::font::{Font, Style};
use crate::overlay::menu::icon::{self, Icon};

use super::super::super::draw::{DrawList, Rect};
use super::super::palette::*;
use super::super::{Inputs, c, fit_left};

pub(super) fn run(
    out: &mut DrawList,
    i: &Inputs,
    look: Option<&Look>,
    said: &Said,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
) -> f32 {
    let font = i.font;
    let right = x + width;
    let (small, strong, mono) = (
        font.face(Style::Small),
        font.face(Style::Strong),
        font.face(Style::Mono),
    );
    let mid = y + 11.0 * s;
    let mut name_at = x;
    if let Some(l) = look.filter(|l| l.zone > 0) {
        let pixel = font.face(Style::Pixel);
        let e = out.text(
            font,
            Style::Pixel,
            x,
            mid + pixel.cap / 2.0,
            &format!("{:02}", l.zone),
            c(ACCENT, 1.0),
            0.0,
        );
        let caps = font.face(Style::Caps);
        let mut e = out.text(
            font,
            Style::Caps,
            e + 4.0 * s,
            mid + caps.cap / 2.0,
            &format!("/ {:02}", l.zones),
            c(FAINT, 1.0),
            0.0,
        );
        let accent = crate::overlay::design::dark::ACCENT;
        if l.configs > 1 && l.config >= 1 {
            let words = said
                .config
                .replace("{0}", &l.config.to_string())
                .replace("{1}", &l.configs.to_string());
            e = kit::tag(out, font, &words, e + 8.0 * s, mid, s, accent).right();
        }
        if l.rounds > 1 && l.round >= 1 && !l.warmup_pass {
            let words = said
                .run
                .replace("{0}", &l.round.to_string())
                .replace("{1}", &l.rounds.to_string());
            e = kit::tag(out, font, &words, e + 8.0 * s, mid, s, accent).right();
        }
        name_at = e + 10.0 * s;
    }
    let mut room_end = right;
    if let Some(left) = look.and_then(|l| l.left).filter(|&l| l >= 1.0) {
        let n = bench::clock(left);
        let tw = kit::sentence_width(font, Style::Small, &said.left, &n);
        let tx = right - tw;
        kit::sentence(
            out,
            font,
            Style::Small,
            tx,
            mid + small.cap / 2.0,
            &said.left,
            &n,
            c(MUTED, 1.0),
            c(INK, 1.0),
        );
        let isz = (13.0 * s).round();
        let ix = (tx - isz - 5.0 * s).round();
        icon::draw(
            out,
            Icon::Timer,
            ix,
            (mid - isz / 2.0).round(),
            isz,
            c(MUTED, 1.0),
        );
        room_end = ix - 10.0 * s;
    }
    let name = match look {
        Some(l) if l.zone > 0 => l.zone_name.unwrap_or(""),
        Some(l) => bench::phase_words(l, said)[0],
        None => said.loading.as_str(),
    };
    fit_left(
        out,
        font,
        Style::Strong,
        name_at,
        mid + strong.cap / 2.0,
        name,
        room_end - name_at,
        c(INK, 1.0),
    );
    let mut y = y + 22.0 * s;
    if let Some(l) = look {
        let mid = y + 9.0 * s;
        let tone = if l.now.slow > 0 { WARM } else { MUTED };
        let count = out.text_right(
            font,
            Style::Mono,
            right,
            mid + mono.cap / 2.0,
            &l.now.slow.to_string(),
            c(if l.now.slow > 0 { WARM } else { INK }, 1.0),
            0.0,
        );
        let label = out.text_right(
            font,
            Style::Small,
            count - 8.0 * s,
            mid + small.cap / 2.0,
            &said.slow,
            c(MUTED, 1.0),
            0.0,
        );
        let isz = (13.0 * s).round();
        let ix = (label - isz - 5.0 * s).round();
        icon::draw(
            out,
            Icon::Warning,
            ix,
            (mid - isz / 2.0).round(),
            isz,
            c(tone, 1.0),
        );
        let mut phase = String::new();
        if l.zone > 0 {
            phase.push_str(bench::phase_words(l, said)[0]);
        }
        if l.pass > 0 {
            if !phase.is_empty() {
                phase.push_str(" \u{B7} ");
            }
            let _ = write!(
                phase,
                "{}",
                said.pass
                    .replace("{0}", &l.pass.to_string())
                    .replace("{1}", &l.passes.to_string())
            );
        }
        fit_left(
            out,
            font,
            Style::Small,
            x,
            mid + small.cap / 2.0,
            &phase,
            ix - 10.0 * s - x,
            c(MUTED, 1.0),
        );
        y += 18.0 * s;
        if let Some(ask) = l.asked {
            y = asked(out, font, said, ask, x, y + 6.0 * s, width, s);
        }
    }
    let bar = Rect::new(
        x.round(),
        (y + 6.0 * s).round(),
        width.round(),
        (3.0 * s).max(2.0).round(),
    );
    kit::progress(out, bar, 0.0, look.map_or(0.0, |l| l.progress));
    bar.bottom()
}

fn asked(
    out: &mut DrawList,
    font: &Font,
    said: &Said,
    ask: Ask,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
) -> f32 {
    let words = match ask {
        Ask::Camera => &said.camera,
        Ask::FirstScreens => &said.first_screens,
        Ask::Dialog => &said.dialog,
        Ask::Other => &said.waiting,
    };
    let body = font.face(Style::Body);
    let isz = (14.0 * s).round();
    let tx = x + isz + 8.0 * s;
    let lines = crate::overlay::notice::wrap(font, Style::Body, words, x + width - tx);
    let pitch = (body.cap * 1.9).round();
    icon::draw(
        out,
        Icon::Warning,
        x.round(),
        (y + body.cap / 2.0 - isz / 2.0).round(),
        isz,
        c(WARM, 1.0),
    );
    for (k, line) in lines.iter().enumerate() {
        out.text(
            font,
            Style::Body,
            tx,
            (y + body.cap + pitch * k as f32).round(),
            line,
            c(INK, 1.0),
            0.0,
        );
    }
    y + body.cap + pitch * (lines.len().max(1) - 1) as f32 + body.descent
}
