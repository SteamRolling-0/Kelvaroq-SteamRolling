// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{Interface, PCWSTR, w};

use crate::overlay::design::fonts::{Embedded, File};
use crate::presentation::window::Script;

mod chinese;
pub use chinese::chinese_available;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Small = 0,
    Caps = 1,
    Body = 2,
    Strong = 3,
    Big = 4,
    Title = 5,
    Mono = 6,
    Pixel = 7,
    Figure = 8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    Text,
    Display,
    Mono,
    Pixel,
}

const STYLES: [(f32, i32, Family); 9] = [
    (size::CAPTION, 500, Family::Text),
    (size::TAG, 500, Family::Mono),
    (size::DETAIL, 500, Family::Text),
    (size::DETAIL, 600, Family::Text),
    (size::PAGE_TITLE, 500, Family::Mono),
    (size::CARD_TITLE, 600, Family::Display),
    (size::LABEL, 500, Family::Mono),
    (size::LABEL, 400, Family::Pixel),
    (size::DIALOG_TITLE, 500, Family::Mono),
];

use crate::overlay::design::tokens::size;

const WORD_SPACE: f32 = 0.27;

const MARKS: [f32; 3] = [14.0, 20.0, 56.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Small = 0,
    Header = 1,
    Large = 2,
}

const EXTRA: [char; 42] = [
    '\u{2013}', '\u{2014}', '\u{2019}', '\u{2026}', '\u{2022}', '\u{2190}', '\u{2191}', '\u{2192}',
    '\u{2193}', '\u{2039}', '\u{203A}', '\u{202F}', '\u{221E}', '\u{2009}', '\u{2260}', '\u{153}',
    '\u{2018}', '\u{201C}', '\u{201D}', '\u{201E}', '\u{152}', '\u{25cb}', '\u{25cf}', '\u{401}',
    '\u{451}', '\u{2212}', 'Ą', 'ą', 'Ć', 'ć', 'Ę', 'ę', 'Ł', 'ł', 'Ń', 'ń', 'Ś', 'ś', 'Ź', 'ź',
    'Ż', 'ż',
];

const CYRILLIC: std::ops::RangeInclusive<u32> = 0x410..=0x44F;

const BEFORE_EXTRA: usize = 95 + 96 + 64;

fn slot(c: char) -> Option<usize> {
    let n = c as u32;
    match n {
        0x20..=0x7E => Some(n as usize - 0x20),
        0xA0..=0xFF => Some(n as usize - 0xA0 + 95),
        _ if CYRILLIC.contains(&n) => Some((n - *CYRILLIC.start()) as usize + 95 + 96),
        _ => EXTRA.iter().position(|&e| e == c).map(|i| BEFORE_EXTRA + i),
    }
}

const SLOTS: usize = BEFORE_EXTRA + EXTRA.len();

fn char_of(slot: usize) -> char {
    match slot {
        0..95 => char::from(0x20 + slot as u8),
        95..191 => char::from(0xA0 + (slot - 95) as u8),
        191..BEFORE_EXTRA => char::from_u32(*CYRILLIC.start() + (slot - 191) as u32).unwrap_or('?'),
        _ => EXTRA[slot - BEFORE_EXTRA],
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Glyph {
    pub advance: f32,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub x: u32,
    pub y: u32,
}

pub(crate) struct Face {
    pub ascent: f32,
    pub descent: f32,
    pub cap: f32,
    glyphs: Vec<Option<Glyph>>,
    extra: &'static [char],
}

impl Face {
    pub fn glyph(&self, c: char) -> Option<&Glyph> {
        self.own(c).or_else(|| self.glyphs[slot('?')?].as_ref())
    }

    pub fn own(&self, c: char) -> Option<&Glyph> {
        slot(c)
            .or_else(|| self.extra.binary_search(&c).ok().map(|n| SLOTS + n))
            .and_then(|s| self.glyphs[s].as_ref())
    }
}

pub(crate) struct Font {
    pub scale: f32,
    pub script: Script,
    pub faces: Vec<Face>,
    pub marks: Vec<Glyph>,
    pub width: u32,
    pub pixels: Vec<u8>,
}

impl Font {
    pub fn face(&self, style: Style) -> &Face {
        &self.faces[style as usize]
    }

    pub fn mark(&self, m: Mark) -> &Glyph {
        &self.marks[m as usize]
    }

    pub fn measure(&self, style: Style, text: &str, tracking: f32) -> f32 {
        let face = self.face(style);
        let mut width = 0.0;
        let mut count = 0usize;
        for c in text.chars() {
            width += face.glyph(c).map_or(0.0, |g| g.advance);
            count += 1;
        }
        width + tracking * count.saturating_sub(1) as f32
    }
}

pub(crate) struct Shelf {
    width: u32,
    x: u32,
    y: u32,
    row: u32,
}

impl Shelf {
    pub fn new(width: u32) -> Shelf {
        Shelf { width, x: 1, y: 1, row: 0 }
    }

    pub fn place(&mut self, w: u32, h: u32) -> (u32, u32) {
        if self.x + w + 1 > self.width {
            self.x = 1;
            self.y += self.row + 1;
            self.row = 0;
        }
        let at = (self.x, self.y);
        self.x += w + 1;
        self.row = self.row.max(h);
        at
    }

    pub fn height(&self) -> u32 {
        self.y + self.row + 1
    }
}

fn family(collection: &IDWriteFontCollection, names: &[PCWSTR]) -> Option<(IDWriteFontFamily, usize)> {
    names.iter().enumerate().find_map(|(i, name)| {
        let mut index = 0;
        let mut exists = windows::core::BOOL(0);
        unsafe {
            collection.FindFamilyName(*name, &mut index, &mut exists).ok()?;
            if !exists.as_bool() {
                return None;
            }
            Some((collection.GetFontFamily(index).ok()?, i))
        }
    })
}

type Bitmap = (windows::Win32::Foundation::RECT, Vec<u8>);

fn rasterize(factory: &IDWriteFactory, face: &IDWriteFontFace, size: f32, index: u16) -> Option<Bitmap> {
    let advance = 0.0f32;
    let run = DWRITE_GLYPH_RUN {
        fontFace: std::mem::ManuallyDrop::new(Some(face.clone())),
        fontEmSize: size,
        glyphCount: 1,
        glyphIndices: &index,
        glyphAdvances: &advance,
        glyphOffsets: std::ptr::null(),
        isSideways: false.into(),
        bidiLevel: 0,
    };
    let result = unsafe {
        let gray = factory.cast::<IDWriteFactory2>().ok().and_then(|f2| {
            let analysis = f2
                .CreateGlyphRunAnalysis(
                    &run,
                    None,
                    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                    DWRITE_MEASURING_MODE_NATURAL,
                    DWRITE_GRID_FIT_MODE_DEFAULT,
                    DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                    0.0,
                    0.0,
                )
                .ok()?;
            let bounds = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1).ok()?;
            let (w, h) = (
                (bounds.right - bounds.left).max(0) as usize,
                (bounds.bottom - bounds.top).max(0) as usize,
            );
            let mut pixels = vec![0u8; w * h];
            if w * h > 0 {
                analysis.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &bounds, &mut pixels).ok()?;
            }
            Some((bounds, pixels))
        });
        gray.or_else(|| {
            let analysis = factory
                .CreateGlyphRunAnalysis(
                    &run,
                    1.0,
                    None,
                    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                    DWRITE_MEASURING_MODE_NATURAL,
                    0.0,
                    0.0,
                )
                .ok()?;
            let bounds = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_CLEARTYPE_3x1).ok()?;
            let (w, h) = (
                (bounds.right - bounds.left).max(0) as usize,
                (bounds.bottom - bounds.top).max(0) as usize,
            );
            let mut three = vec![0u8; w * h * 3];
            if w * h > 0 {
                analysis
                    .CreateAlphaTexture(DWRITE_TEXTURE_CLEARTYPE_3x1, &bounds, &mut three)
                    .ok()?;
            }
            let pixels = three
                .chunks_exact(3)
                .map(|p| ((u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3) as u8)
                .collect();
            Some((bounds, pixels))
        })
    };
    let _ = std::mem::ManuallyDrop::into_inner(run.fontFace);
    result
}

fn wanted(style: usize, slot: usize) -> bool {
    let figures_only =
        STYLES[style].2 == Family::Pixel || style == Style::Big as usize || style == Style::Figure as usize;
    !figures_only || slot < 95 || (slot < SLOTS && matches!(char_of(slot), '\u{2013}' | '\u{2014}'))
}

struct Loaded {
    face: IDWriteFontFace,
    metrics: DWRITE_FONT_METRICS,
    indices: Vec<u16>,
    designs: Vec<DWRITE_GLYPH_METRICS>,
}

fn load(face: IDWriteFontFace, codepoints: &[u32]) -> windows::core::Result<Loaded> {
    unsafe {
        let mut metrics = DWRITE_FONT_METRICS::default();
        face.GetMetrics(&mut metrics);
        let mut indices = vec![0u16; codepoints.len()];
        face.GetGlyphIndices(codepoints.as_ptr(), codepoints.len() as u32, indices.as_mut_ptr())?;
        let mut designs = vec![DWRITE_GLYPH_METRICS::default(); indices.len()];
        face.GetDesignGlyphMetrics(indices.as_ptr(), indices.len() as u32, designs.as_mut_ptr(), false)?;
        Ok(Loaded { face, metrics, indices, designs })
    }
}

fn system_face(family: &IDWriteFontFamily, weight: i32) -> windows::core::Result<IDWriteFontFace> {
    unsafe {
        family
            .GetFirstMatchingFont(DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)?
            .CreateFontFace()
    }
}

fn system_fonts() -> windows::core::Result<(IDWriteFactory, IDWriteFontCollection)> {
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut collection = None;
        factory.GetSystemFontCollection(&mut collection, false)?;
        Ok((factory, collection.ok_or_else(windows::core::Error::empty)?))
    }
}

pub(crate) fn build(scale: f32, script: Script) -> windows::core::Result<Font> {
    let scale = scale.clamp(0.5, 4.0);
    let (factory, collection) = system_fonts()?;
    let (extra, chinese) = if script == Script::Chinese {
        let face = chinese::face(&collection).ok_or_else(windows::core::Error::empty)?;
        (chinese::characters(), Some(face))
    } else {
        (&[][..], None)
    };
    let embedded = Embedded::new(&factory)
        .map_err(|e| tracing::warn!(error = %e, "overlay: the embedded typefaces could not be loaded, the system's are used"))
        .ok();
    let text_names = [w!("Segoe UI Variable Text"), w!("Segoe UI"), w!("Tahoma"), w!("Arial")];
    let display_names = [w!("Segoe UI Variable Display"), w!("Segoe UI"), w!("Tahoma"), w!("Arial")];
    let mono_names = [w!("Cascadia Mono"), w!("Consolas"), w!("Segoe UI")];
    let (text_family, _) = family(&collection, &text_names).ok_or_else(windows::core::Error::empty)?;
    let display_family = family(&collection, &display_names).map_or_else(|| text_family.clone(), |(f, _)| f);
    let mono_family = family(&collection, &mono_names).map_or_else(|| text_family.clone(), |(f, _)| f);
    let codepoints: Vec<u32> = (0..SLOTS).map(|s| char_of(s) as u32).collect();
    let chinese = chinese
        .map(|face| {
            let codes: Vec<u32> = extra.iter().copied().map(u32::from).collect();
            load(face, &codes)
        })
        .transpose()?;
    let mut shelf = Shelf::new(1024);
    let mut bitmaps = Vec::new();
    let mut faces = Vec::new();
    for (style, &(size, weight, kind)) in STYLES.iter().enumerate() {
        let px = if kind == Family::Pixel {
            ((size * scale / 8.0).round().max(1.0)) * 8.0
        } else {
            (size * scale * 2.0).round() / 2.0
        };
        let file = match kind {
            Family::Text | Family::Display => File::text(weight),
            Family::Mono => File::Mono,
            Family::Pixel => File::Pixel,
        };
        let system = match kind {
            Family::Text => &text_family,
            Family::Display => &display_family,
            Family::Mono | Family::Pixel => &mono_family,
        };
        let own = if script == Script::Cyrillic && kind != Family::Pixel {
            None
        } else {
            embedded.as_ref().and_then(|e| e.face(file).ok())
        };
        let primary = own.map_or_else(|| system_face(system, weight), Ok)?;
        let primary = load(primary, &codepoints)?;
        let fallback = load(system_face(&text_family, weight)?, &codepoints)?;
        let em = |l: &Loaded| px / f32::from(l.metrics.designUnitsPerEm.max(1));
        let mut glyphs = Vec::with_capacity(SLOTS + extra.len());
        let fixed = (0..SLOTS).map(|s| {
            (
                if primary.indices[s] != 0 {
                    &primary
                } else {
                    &fallback
                },
                s,
            )
        });
        let more = chinese
            .iter()
            .flat_map(|face| (0..extra.len()).map(move |s| (face, s)));
        for (slot, (from, index_in_face)) in fixed.chain(more).enumerate() {
            let index = from.indices[index_in_face];
            if index == 0 || !wanted(style, slot) {
                glyphs.push(None);
                continue;
            }
            let advance = from.designs[index_in_face].advanceWidth as f32 * em(from);
            let Some((bounds, pixels)) = rasterize(&factory, &from.face, px, index) else {
                glyphs.push(Some(Glyph {
                    advance,
                    ..Default::default()
                }));
                continue;
            };
            let (w, h) = (
                (bounds.right - bounds.left).max(0) as u32,
                (bounds.bottom - bounds.top).max(0) as u32,
            );
            let (x, y) = if w * h > 0 { shelf.place(w, h) } else { (0, 0) };
            if w * h > 0 {
                bitmaps.push((x, y, w, h, pixels));
            }
            glyphs.push(Some(Glyph {
                advance,
                left: bounds.left,
                top: bounds.top,
                width: w,
                height: h,
                x,
                y,
            }));
        }
        if kind == Family::Mono {
            let figures: Vec<usize> = ('0'..='9').filter_map(slot).collect();
            let widest = figures.iter().filter_map(|&s| glyphs[s].map(|g| g.advance)).fold(0.0f32, f32::max);
            for &s in &figures {
                if let Some(g) = &mut glyphs[s] {
                    g.left += ((widest - g.advance) / 2.0).round() as i32;
                    g.advance = widest;
                }
            }
        }
        if matches!(kind, Family::Text | Family::Display) {
            for c in [' ', '\u{a0}'] {
                if let Some(g) = slot(c).and_then(|s| glyphs[s].as_mut()) {
                    g.advance = g.advance.max((px * WORD_SPACE).round());
                }
            }
        }
        let e = em(&primary);
        faces.push(Face {
            ascent: f32::from(primary.metrics.ascent) * e,
            descent: f32::from(primary.metrics.descent) * e,
            cap: f32::from(primary.metrics.capHeight) * e,
            glyphs,
            extra,
        });
    }
    drop(embedded);
    let mut marks = Vec::with_capacity(MARKS.len());
    for &h in &MARKS {
        let (w, mh, pixels) = super::mark::raster((h * scale).round());
        let (x, y) = shelf.place(w, mh);
        bitmaps.push((x, y, w, mh, pixels));
        marks.push(Glyph {
            advance: w as f32,
            left: 0,
            top: 0,
            width: w,
            height: mh,
            x,
            y,
        });
    }
    let width = 1024;
    let height = shelf.height().next_multiple_of(4);
    let mut pixels = vec![0u8; (width * height) as usize];
    for (x, y, w, h, bitmap) in bitmaps {
        for row in 0..h {
            let at = ((y + row) * width + x) as usize;
            pixels[at..at + w as usize].copy_from_slice(&bitmap[(row * w) as usize..((row + 1) * w) as usize]);
        }
    }
    Ok(Font {
        scale,
        script,
        faces,
        marks,
        width,
        pixels,
    })
}
