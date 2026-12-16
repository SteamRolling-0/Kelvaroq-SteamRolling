// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod layers;

pub use layers::{Still, Unlayered};

use std::collections::HashMap;
use std::ops::Range;

const END: u16 = 0;
const SHOW_FRAME: u16 = 1;
const DEFINE_SHAPE: u16 = 2;
const PLACE_OBJECT: u16 = 4;
const REMOVE_OBJECT: u16 = 5;
const DEFINE_BUTTON: u16 = 7;
const DEFINE_SHAPE_2: u16 = 22;
const PLACE_OBJECT_2: u16 = 26;
const REMOVE_OBJECT_2: u16 = 28;
const DEFINE_SHAPE_3: u16 = 32;
const DEFINE_BUTTON_2: u16 = 34;
const DEFINE_SPRITE: u16 = 39;
const PLACE_OBJECT_3: u16 = 70;
const SYMBOL_CLASS: u16 = 76;
const DEFINE_SHAPE_4: u16 = 83;

const LENGTH_FOLLOWS: u16 = 0x3F;

pub const HEADER_LEN: usize = 8;

const MOVES: u8 = 0x01;
const HAS_CHARACTER: u8 = 0x02;
const HAS_CLIP_DEPTH: u8 = 0x40;
const HAS_CLASS_NAME: u8 = 0x08;
const HAS_IMAGE: u8 = 0x10;

const WIDEST_FIELD: u32 = 31;
const WIDEST_DELTA: u32 = 17;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Malformed {
    NotAMovie,
    CutShort,
}

#[must_use]
pub fn is_movie(bytes: &[u8]) -> bool {
    let Some(header) = bytes.first_chunk::<HEADER_LEN>() else {
        return false;
    };
    let signed = matches!(&header[..3], b"GFX" | b"FWS");
    let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    signed && usize::try_from(length).is_ok_and(|length| length == bytes.len())
}

#[derive(Clone, Debug)]
struct TagSpan {
    code: u16,
    at: usize,
    body: Range<usize>,
}

fn le16(bytes: &[u8], at: usize) -> Result<u16, Malformed> {
    let pair = bytes.get(at..at.checked_add(2).ok_or(Malformed::CutShort)?);
    pair.map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or(Malformed::CutShort)
}

fn le32(bytes: &[u8], at: usize) -> Result<u32, Malformed> {
    let four = bytes.get(at..at.checked_add(4).ok_or(Malformed::CutShort)?);
    four.map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or(Malformed::CutShort)
}

fn byte(bytes: &[u8], at: usize) -> Result<u8, Malformed> {
    bytes.get(at).copied().ok_or(Malformed::CutShort)
}

fn tags_in(bytes: &[u8], from: usize, to: usize) -> Result<Vec<TagSpan>, Malformed> {
    let mut tags = Vec::new();
    let mut at = from;
    while at < to {
        let header = le16(bytes, at)?;
        let code = header >> 6;
        let (start, len) = if header & LENGTH_FOLLOWS == LENGTH_FOLLOWS {
            (at + 6, le32(bytes, at + 2)? as usize)
        } else {
            (at + 2, usize::from(header & LENGTH_FOLLOWS))
        };
        let end = start.checked_add(len).filter(|&end| end <= to).ok_or(Malformed::CutShort)?;
        tags.push(TagSpan { code, at, body: start..end });
        if code == END {
            break;
        }
        at = end;
    }
    Ok(tags)
}

struct BitReader<'a> {
    bytes: &'a [u8],
    bit: usize,
}

impl BitReader<'_> {
    fn unsigned(&mut self, width: u32) -> Result<u32, Malformed> {
        let mut value = 0u32;
        for _ in 0..width {
            let byte = byte(self.bytes, self.bit / 8)?;
            value = (value << 1) | u32::from((byte >> (7 - self.bit % 8)) & 1);
            self.bit += 1;
        }
        Ok(value)
    }

    fn signed(&mut self, width: u32) -> Result<i32, Malformed> {
        let raw = self.unsigned(width)?;
        if width == 0 {
            return Ok(0);
        }
        let unused = 32 - width;
        Ok(((raw << unused) as i32) >> unused)
    }

    fn bytes_used(&self) -> usize {
        self.bit.div_ceil(8)
    }
}

fn rectangle(bytes: &[u8]) -> Result<([i32; 4], usize), Malformed> {
    let mut bits = BitReader { bytes, bit: 0 };
    let width = bits.unsigned(5)?;
    let mut sides = [0; 4];
    for side in &mut sides {
        *side = bits.signed(width)?;
    }
    Ok((sides, bits.bytes_used()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Put(u16),
    Mask(u16),
    Swap(u16),
    Alter,
    Take,
    ByClass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub frame: u32,
    pub depth: u16,
    pub act: Act,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub id: u16,
    pub frames: u16,
    pub placed: Vec<Placed>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeFacts {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub colour: Option<[u8; 4]>,
}

fn is_shape(code: u16) -> bool {
    matches!(code, DEFINE_SHAPE | DEFINE_SHAPE_2 | DEFINE_SHAPE_3 | DEFINE_SHAPE_4)
}

fn timeline_of(bytes: &[u8], tags: &[TagSpan]) -> Result<Vec<Placed>, Malformed> {
    let mut found = Vec::new();
    let mut frame = 0u32;
    for tag in tags {
        let body = bytes.get(tag.body.clone()).ok_or(Malformed::CutShort)?;
        let (depth, act) = match tag.code {
            SHOW_FRAME => {
                frame += 1;
                continue;
            }
            PLACE_OBJECT => (le16(body, 2)?, Act::Put(le16(body, 0)?)),
            PLACE_OBJECT_2 => {
                let flags = byte(body, 0)?;
                let depth = le16(body, 1)?;
                let character = (flags & HAS_CHARACTER != 0).then(|| le16(body, 3)).transpose()?;
                (depth, act_of(flags, character, false))
            }
            PLACE_OBJECT_3 => {
                let (flags, more) = (byte(body, 0)?, byte(body, 1)?);
                let depth = le16(body, 2)?;
                let mut at = 4;
                let named = more & HAS_CLASS_NAME != 0
                    || (more & HAS_IMAGE != 0 && flags & HAS_CHARACTER != 0);
                if named {
                    let rest = body.get(at..).ok_or(Malformed::CutShort)?;
                    at += rest.iter().position(|&b| b == 0).ok_or(Malformed::CutShort)? + 1;
                }
                let character = (flags & HAS_CHARACTER != 0).then(|| le16(body, at)).transpose()?;
                (depth, act_of(flags, character, named))
            }
            REMOVE_OBJECT => (le16(body, 2)?, Act::Take),
            REMOVE_OBJECT_2 => (le16(body, 0)?, Act::Take),
            _ => continue,
        };
        found.push(Placed { frame, depth, act });
    }
    Ok(found)
}

fn act_of(flags: u8, character: Option<u16>, named: bool) -> Act {
    match (character, flags & MOVES != 0) {
        (Some(id), true) => Act::Swap(id),
        (Some(id), false) if flags & HAS_CLIP_DEPTH != 0 => Act::Mask(id),
        (Some(id), false) => Act::Put(id),
        (None, false) if named => Act::ByClass,
        (None, _) => Act::Alter,
    }
}

pub struct UiMovie<'a> {
    bytes: &'a [u8],
    first_tag: usize,
    tags: Vec<TagSpan>,
    shapes: HashMap<u16, Vec<usize>>,
}

impl<'a> UiMovie<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, Malformed> {
        if !is_movie(bytes) {
            return Err(Malformed::NotAMovie);
        }
        let (_, frame) = rectangle(bytes.get(HEADER_LEN..).ok_or(Malformed::CutShort)?)?;
        let first_tag = HEADER_LEN + frame + 4;
        let tags = tags_in(bytes, first_tag, bytes.len())?;
        let mut shapes: HashMap<u16, Vec<usize>> = HashMap::new();
        for (index, tag) in tags.iter().enumerate().filter(|(_, tag)| is_shape(tag.code)) {
            shapes.entry(le16(bytes, tag.body.start)?).or_default().push(index);
        }
        Ok(Self { bytes, first_tag, tags, shapes })
    }

    fn bodies(&self, code: u16) -> impl Iterator<Item = &'a [u8]> + '_ {
        let bytes = self.bytes;
        self.tags.iter().filter(move |tag| tag.code == code).map(move |tag| &bytes[tag.body.clone()])
    }

    #[must_use]
    pub fn definitions(&self, id: u16) -> usize {
        self.shapes.get(&id).map_or(0, Vec::len)
    }

    pub fn shape_ids(&self) -> impl Iterator<Item = u16> + '_ {
        self.shapes.keys().copied()
    }

    #[must_use]
    pub fn shape(&self, id: u16) -> Option<ShapeFacts> {
        let [index] = self.shapes.get(&id)?.as_slice() else {
            return None;
        };
        let tag = &self.tags[*index];
        shape_facts(tag.code, self.bytes.get(tag.body.start + 2..tag.body.end)?).ok()
    }

    #[must_use]
    pub fn has_buttons(&self) -> bool {
        self.tags.iter().any(|tag| matches!(tag.code, DEFINE_BUTTON | DEFINE_BUTTON_2))
    }

    pub fn root(&self) -> Result<Vec<Placed>, Malformed> {
        timeline_of(self.bytes, &self.tags)
    }

    pub fn clips(&self) -> Result<Vec<Clip>, Malformed> {
        self.bodies(DEFINE_SPRITE)
            .map(|body| -> Result<Clip, Malformed> {
                let own = tags_in(body, 4, body.len())?;
                Ok(Clip { id: le16(body, 0)?, frames: le16(body, 2)?, placed: timeline_of(body, &own)? })
            })
            .collect()
    }

    pub fn class_names(&self) -> Result<Vec<(u16, &'a [u8])>, Malformed> {
        let mut names = Vec::new();
        for body in self.bodies(SYMBOL_CLASS) {
            let mut at = 2;
            for _ in 0..le16(body, 0)? {
                let id = le16(body, at)?;
                let text = body.get(at + 2..).ok_or(Malformed::CutShort)?;
                let len = text.iter().position(|&b| b == 0).ok_or(Malformed::CutShort)?;
                names.push((id, &text[..len]));
                at += 2 + len + 1;
            }
        }
        Ok(names)
    }

    #[must_use]
    pub fn with_shapes(&self, new: &[NewShape]) -> Option<Vec<u8>> {
        let mut by_tag: HashMap<usize, &NewShape> = HashMap::with_capacity(new.len());
        for shape in new {
            let [index] = self.shapes.get(&shape.id)?.as_slice() else {
                return None;
            };
            if by_tag.insert(*index, shape).is_some() {
                return None;
            }
        }
        let mut out = Vec::with_capacity(self.bytes.len() + new.len() * 64);
        out.extend_from_slice(&self.bytes[..self.first_tag]);
        for (index, tag) in self.tags.iter().enumerate() {
            match by_tag.get(&index) {
                Some(shape) => shape.write_tag(&mut out),
                None => out.extend_from_slice(&self.bytes[tag.at..tag.body.end]),
            }
        }
        let listed = self.tags.last().map_or(self.first_tag, |tag| tag.body.end);
        out.extend_from_slice(&self.bytes[listed..]);
        let len = u32::try_from(out.len()).ok()?;
        out[4..8].copy_from_slice(&len.to_le_bytes());
        Some(out)
    }
}

fn shape_facts(code: u16, body: &[u8]) -> Result<ShapeFacts, Malformed> {
    let ([left, right, top, bottom], mut at) = rectangle(body)?;
    if code == DEFINE_SHAPE_4 {
        let (_, edges) = rectangle(body.get(at..).ok_or(Malformed::CutShort)?)?;
        at += edges + 1;
    }
    let mut count = u16::from(byte(body, at)?);
    at += 1;
    if count == 0xFF && code != DEFINE_SHAPE {
        count = le16(body, at)?;
        at += 2;
    }
    let colour = match (count, body.get(at)) {
        (1.., Some(0)) if matches!(code, DEFINE_SHAPE | DEFINE_SHAPE_2) => {
            let rgb = body.get(at + 1..at + 4).ok_or(Malformed::CutShort)?;
            Some([rgb[0], rgb[1], rgb[2], 0xFF])
        }
        (1.., Some(0)) => {
            let rgba = body.get(at + 1..at + 5).ok_or(Malformed::CutShort)?;
            Some([rgba[0], rgba[1], rgba[2], rgba[3]])
        }
        _ => None,
    };
    Ok(ShapeFacts { left, top, right, bottom, colour })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Twips {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Line(Twips),
    Quad { via: Twips, to: Twips },
}

impl Step {
    fn end(self) -> Twips {
        match self {
            Self::Line(to) | Self::Quad { to, .. } => to,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loop {
    pub from: Twips,
    pub steps: Vec<Step>,
}

impl Loop {
    fn closed(&self) -> bool {
        self.steps.last().is_some_and(|step| step.end() == self.from)
    }

    fn points(&self) -> impl Iterator<Item = Twips> + '_ {
        let inner = self.steps.iter().flat_map(|step| match *step {
            Step::Line(to) => [to, to],
            Step::Quad { via, to } => [via, to],
        });
        std::iter::once(self.from).chain(inner)
    }
}

#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    len: usize,
}

impl BitWriter {
    fn put(&mut self, value: u32, width: u32) {
        for bit in (0..width).rev() {
            if self.len.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if (value >> bit) & 1 == 1 {
                let last = self.bytes.len() - 1;
                self.bytes[last] |= 0x80 >> (self.len % 8);
            }
            self.len += 1;
        }
    }

    fn put_signed(&mut self, value: i32, width: u32) {
        self.put(value as u32, width);
    }

    fn put_bytes(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
        self.len = self.bytes.len() * 8;
    }
}

fn signed_width(values: impl IntoIterator<Item = i32>) -> u32 {
    let own = |value: i32| 32 - (if value < 0 { !value } else { value }).leading_zeros() + 1;
    values.into_iter().map(own).max().unwrap_or(1)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewShape {
    id: u16,
    body: Vec<u8>,
}

impl NewShape {
    #[must_use]
    pub fn id(&self) -> u16 {
        self.id
    }

    #[must_use]
    pub fn tag_bytes(&self) -> Vec<u8> {
        let mut tag = Vec::with_capacity(self.body.len() + 6);
        self.write_tag(&mut tag);
        tag
    }

    fn write_tag(&self, out: &mut Vec<u8>) {
        out.extend(((DEFINE_SHAPE_3 << 6) | LENGTH_FOLLOWS).to_le_bytes());
        out.extend((self.body.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.body);
    }

    #[must_use]
    pub fn solid(id: u16, colour: [u8; 4], loops: &[Loop]) -> Option<Self> {
        if !loops.iter().all(Loop::closed) {
            return None;
        }
        let points = || loops.iter().flat_map(|outline| outline.points());
        let bounds = [
            points().map(|p| p.x).min().unwrap_or(0),
            points().map(|p| p.x).max().unwrap_or(0),
            points().map(|p| p.y).min().unwrap_or(0),
            points().map(|p| p.y).max().unwrap_or(0),
        ];
        let mut bits = BitWriter::default();
        bits.put_bytes(&id.to_le_bytes());
        let width = signed_width(bounds);
        if width > WIDEST_FIELD {
            return None;
        }
        bits.put(width, 5);
        for side in bounds {
            bits.put_signed(side, width);
        }
        bits.put_bytes(&[1, 0x00]);
        bits.put_bytes(&colour);
        bits.put_bytes(&[0, 0x10]);
        for (index, outline) in loops.iter().enumerate() {
            bits.put(0, 1);
            bits.put(if index == 0 { 0b00011 } else { 0b00001 }, 5);
            let width = signed_width([outline.from.x, outline.from.y]);
            if width > WIDEST_FIELD {
                return None;
            }
            bits.put(width, 5);
            bits.put_signed(outline.from.x, width);
            bits.put_signed(outline.from.y, width);
            if index == 0 {
                bits.put(1, 1);
            }
            let mut at = outline.from;
            for step in &outline.steps {
                edge(&mut bits, at, *step)?;
                at = step.end();
            }
        }
        bits.put(0, 6);
        Some(Self { id, body: bits.bytes })
    }
}

fn edge(bits: &mut BitWriter, at: Twips, step: Step) -> Option<()> {
    let delta = |from: Twips, to: Twips| Some([to.x.checked_sub(from.x)?, to.y.checked_sub(from.y)?]);
    match step {
        Step::Line(to) => {
            let [dx, dy] = delta(at, to)?;
            if dx == 0 && dy == 0 {
                return Some(());
            }
            let width = signed_width([dx, dy]).max(2);
            if width > WIDEST_DELTA {
                return None;
            }
            bits.put(0b11, 2);
            bits.put(width - 2, 4);
            match (dx, dy) {
                (_, 0) => {
                    bits.put(0b00, 2);
                    bits.put_signed(dx, width);
                }
                (0, _) => {
                    bits.put(0b01, 2);
                    bits.put_signed(dy, width);
                }
                _ => {
                    bits.put(1, 1);
                    bits.put_signed(dx, width);
                    bits.put_signed(dy, width);
                }
            }
        }
        Step::Quad { via, to } => {
            let [cx, cy] = delta(at, via)?;
            let [ax, ay] = delta(via, to)?;
            let width = signed_width([cx, cy, ax, ay]).max(2);
            if width > WIDEST_DELTA {
                return None;
            }
            bits.put(0b10, 2);
            bits.put(width - 2, 4);
            for value in [cx, cy, ax, ay] {
                bits.put_signed(value, width);
            }
        }
    }
    Some(())
}
