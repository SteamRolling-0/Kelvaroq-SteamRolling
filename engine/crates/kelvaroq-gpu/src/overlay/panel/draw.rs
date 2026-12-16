// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::too_many_arguments)]

use super::super::design::Corner;
use super::super::menu::font::{Font, Mark, Style};

pub(crate) const SOLID: u32 = 0;
pub(crate) const GLYPH: u32 = 1;
pub(crate) const BOX: u32 = 2;
pub(crate) const OUTLINE: u32 = 3;
pub(crate) const LINE: u32 = 4;
pub(crate) const STROKE: u32 = 5;
pub(crate) const CUT: u32 = 6;
pub(crate) const CUT_OUTLINE: u32 = 7;
pub(crate) const GLOW: u32 = 8;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Vertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: u32,
    pub shape: [f32; 4],
    pub mode: u32,
}

const _: () = assert!(size_of::<Vertex>() == 40);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    fn grow(&self, by: f32) -> Rect {
        Rect::new(self.x - by, self.y - by, self.w + 2.0 * by, self.h + 2.0 * by)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rgba(pub u32);

impl Rgba {
    pub const fn hex(rgb: u32, alpha: f32) -> Rgba {
        let a = (alpha * 255.0 + 0.5) as u32;
        let a = if a > 255 { 255 } else { a };
        Rgba(((rgb >> 16) & 0xff) | (rgb & 0xff00) | ((rgb & 0xff) << 16) | (a << 24))
    }
    pub fn fade(self, f: f32) -> Rgba {
        let a = ((self.0 >> 24) as f32 * f.clamp(0.0, 1.0) + 0.5) as u32;
        Rgba((self.0 & 0x00ff_ffff) | (a.min(255) << 24))
    }
}

#[derive(Default)]
pub(crate) struct DrawList {
    pub verts: Vec<Vertex>,
    pub fade: f32,
}

impl DrawList {
    pub fn new() -> DrawList {
        DrawList { verts: Vec::new(), fade: 1.0 }
    }

    pub fn clear(&mut self) {
        self.verts.clear();
        self.fade = 1.0;
    }

    pub fn quads(&self) -> usize {
        self.verts.len() / 4
    }

    pub fn shift(&mut self, from: usize, dx: f32, dy: f32) {
        for v in &mut self.verts[from..] {
            v.pos[0] += dx;
            v.pos[1] += dy;
        }
    }

    pub(super) fn outline_glyphs(&mut self, start: usize, scale: f32) {
        let end = self.verts.len();
        let d = scale.round().max(1.0);
        for at in (start..end).step_by(4) {
            if self.verts[at].mode != GLYPH {
                continue;
            }
            for (dx, dy) in [(-d, 0.0), (d, 0.0), (0.0, -d), (0.0, d)] {
                for j in at..at + 4 {
                    let mut v = self.verts[j];
                    v.pos[0] += dx;
                    v.pos[1] += dy;
                    v.color &= 0xff00_0000;
                    self.verts.push(v);
                }
            }
        }
        self.verts[start..].rotate_left(end - start);
    }

    fn quad(&mut self, pos: [[f32; 2]; 4], uv: [[f32; 2]; 4], color: [Rgba; 4], shape: [f32; 4], mode: u32) {
        let fade = self.fade;
        for i in 0..4 {
            self.verts.push(Vertex { pos: pos[i], uv: uv[i], color: color[i].fade(fade).0, shape, mode });
        }
    }

    fn corners(r: Rect) -> [[f32; 2]; 4] {
        [[r.x, r.y], [r.right(), r.y], [r.x, r.bottom()], [r.right(), r.bottom()]]
    }

    pub fn rect(&mut self, r: Rect, color: Rgba) {
        self.quad(Self::corners(r), [[0.0; 2]; 4], [color; 4], [0.0; 4], SOLID);
    }

    pub fn quad_colours(&mut self, corners: [[f32; 2]; 4], colours: [Rgba; 4]) {
        self.quad(corners, [[0.0; 2]; 4], colours, [0.0; 4], SOLID);
    }

    fn rounded(&mut self, r: Rect, radius: f32, soft: f32, colors: [Rgba; 4], mode: u32, extra: f32) {
        let margin = soft.max(1.0) + 1.0;
        let outer = r.grow(margin);
        let (hw, hh) = (r.w / 2.0, r.h / 2.0);
        let local = [
            [-hw - margin, -hh - margin],
            [hw + margin, -hh - margin],
            [-hw - margin, hh + margin],
            [hw + margin, hh + margin],
        ];
        let radius = radius.min(hw).min(hh).max(0.0);
        let shape = [hw, hh, radius, if mode == OUTLINE { extra } else { soft }];
        self.quad(Self::corners(outer), local, colors, shape, mode);
    }

    pub fn cut(&mut self, r: Rect, cut: f32, corners: Corner, color: Rgba) {
        self.cut_shade(r, cut, corners, [color; 4]);
    }

    pub fn cut_shade(&mut self, r: Rect, cut: f32, corners: Corner, colors: [Rgba; 4]) {
        let cut = cut.min(r.w).min(r.h).max(0.0);
        self.shaped(r, [r.w / 2.0, r.h / 2.0, cut, 0.5], colors, CUT | (corners.0 << 8));
    }

    pub fn cut_outline(&mut self, r: Rect, cut: f32, corners: Corner, thickness: f32, color: Rgba) {
        let cut = cut.min(r.w).min(r.h).max(0.0);
        self.shaped(r, [r.w / 2.0, r.h / 2.0, cut, thickness], [color; 4], CUT_OUTLINE | (corners.0 << 8));
    }

    pub fn glow(&mut self, centre: [f32; 2], radii: [f32; 2], color: Rgba) {
        let (rx, ry) = (radii[0].max(1.0), radii[1].max(1.0));
        let r = Rect::new(centre[0] - rx, centre[1] - ry, 2.0 * rx, 2.0 * ry);
        let local = [[-rx, -ry], [rx, -ry], [-rx, ry], [rx, ry]];
        self.quad(Self::corners(r), local, [color; 4], [rx, ry, 0.0, 0.0], GLOW);
    }

    fn shaped(&mut self, r: Rect, shape: [f32; 4], colors: [Rgba; 4], mode: u32) {
        let margin = 2.0;
        let outer = r.grow(margin);
        let (hw, hh) = (r.w / 2.0, r.h / 2.0);
        let local = [
            [-hw - margin, -hh - margin],
            [hw + margin, -hh - margin],
            [-hw - margin, hh + margin],
            [hw + margin, hh + margin],
        ];
        self.quad(Self::corners(outer), local, colors, shape, mode);
    }

    pub fn shadow(&mut self, r: Rect, radius: f32, blur: f32, color: Rgba) {
        self.rounded(r, radius, blur, [color; 4], BOX, 0.0);
    }

    pub fn outline(&mut self, r: Rect, radius: f32, thickness: f32, color: Rgba) {
        self.rounded(r, radius, 0.5, [color; 4], OUTLINE, thickness);
    }

    pub fn line(&mut self, a: [f32; 2], b: [f32; 2], width: f32, color: Rgba) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-3 {
            return;
        }
        let half = width / 2.0;
        let reach = half + 1.0;
        let (nx, ny) = (-dy / len * reach, dx / len * reach);
        self.quad(
            [[a[0] + nx, a[1] + ny], [b[0] + nx, b[1] + ny], [a[0] - nx, a[1] - ny], [b[0] - nx, b[1] - ny]],
            [[0.0, reach], [len, reach], [0.0, -reach], [len, -reach]],
            [color; 4],
            [half, 0.0, 0.0, 0.0],
            LINE,
        );
    }

    pub fn stroke(&mut self, a: [f32; 2], b: [f32; 2], width: f32, color: Rgba) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt();
        let (ux, uy) = if len > 1e-4 { (dx / len, dy / len) } else { (1.0, 0.0) };
        let half = width / 2.0;
        let reach = half + 1.0;
        let at = |along: f32, across: f32| [a[0] + ux * along - uy * across, a[1] + uy * along + ux * across];
        self.quad(
            [at(-reach, reach), at(len + reach, reach), at(-reach, -reach), at(len + reach, -reach)],
            [[-reach, reach], [len + reach, reach], [-reach, -reach], [len + reach, -reach]],
            [color; 4],
            [half, len, 0.0, 0.0],
            STROKE,
        );
    }

    fn atlas_box(&mut self, x0: f32, y0: f32, g: &super::super::menu::font::Glyph, color: Rgba) {
        let (w, h) = (g.width as f32, g.height as f32);
        let (u0, v0) = (g.x as f32, g.y as f32);
        self.quad(
            [[x0, y0], [x0 + w, y0], [x0, y0 + h], [x0 + w, y0 + h]],
            [[u0, v0], [u0 + w, v0], [u0, v0 + h], [u0 + w, v0 + h]],
            [color; 4],
            [0.0; 4],
            GLYPH,
        );
    }

    pub fn text(&mut self, font: &Font, style: Style, x: f32, y: f32, text: &str, color: Rgba, tracking: f32) -> f32 {
        self.text_until(font, style, x, y, text, color, tracking, f32::INFINITY)
    }

    pub fn text_until(
        &mut self,
        font: &Font,
        style: Style,
        x: f32,
        y: f32,
        text: &str,
        color: Rgba,
        tracking: f32,
        limit: f32,
    ) -> f32 {
        let face = font.face(style);
        let mut pen = x;
        let baseline = y.round();
        for c in text.chars() {
            let Some(g) = face.glyph(c) else { continue };
            if pen + g.advance > limit {
                break;
            }
            if g.width > 0 && g.height > 0 {
                self.atlas_box(pen.round() + g.left as f32, baseline + g.top as f32, g, color);
            }
            pen += g.advance + tracking;
        }
        pen - tracking
    }

    pub fn mark(&mut self, font: &Font, m: Mark, x: f32, y: f32, color: Rgba) -> f32 {
        let g = *font.mark(m);
        let x0 = x.round();
        self.atlas_box(x0, y.round(), &g, color);
        x0 + g.advance
    }

    pub fn text_right(&mut self, font: &Font, style: Style, right: f32, y: f32, text: &str, color: Rgba, tracking: f32) -> f32 {
        let x = right - font.measure(style, text, tracking);
        self.text(font, style, x, y, text, color, tracking);
        x
    }

    pub fn text_centred(&mut self, font: &Font, style: Style, cx: f32, y: f32, text: &str, color: Rgba) {
        let x = cx - font.measure(style, text, 0.0) / 2.0;
        self.text(font, style, x, y, text, color, 0.0);
    }
}
