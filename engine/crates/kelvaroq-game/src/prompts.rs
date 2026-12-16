// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod hook;
mod keyboard;
pub mod keys;
mod letters;
mod live;
mod outline;
mod pictures;

use std::collections::{HashMap, HashSet};
use std::fmt;

use kelvaroq_formats::ui_movie::{Act, Clip, NewShape, UiMovie, Unlayered};

use keys::{Glyphs, Keycaps};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pictures {
    Title,
    PlayStation,
    Keyboard,
}

impl fmt::Display for Pictures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Title => "the title's own (Xbox)",
            Self::PlayStation => "PlayStation",
            Self::Keyboard => "keyboard",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left = 0,
    Right = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Symbol {
    Cross,
    Circle,
    Square,
    Triangle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Arrows(u8);

impl Arrows {
    pub(crate) const NONE: Self = Self(0);
    pub(crate) const UP: Self = Self(1);
    pub(crate) const DOWN: Self = Self(2);
    pub(crate) const LEFT: Self = Self(4);
    pub(crate) const RIGHT: Self = Self(8);
    pub(crate) const ALL: Self = Self(15);

    const fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(crate) fn has(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub(crate) fn each(self) -> impl Iterator<Item = Self> {
        [Self::UP, Self::DOWN, Self::LEFT, Self::RIGHT].into_iter().filter(move |&one| self.has(one))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pictured {
    Face(Symbol),
    Bumper(Side),
    Trigger(Side),
    Click(Side),
    View,
    Menu,
    Dpad(Arrows),
    Stick { side: Side, arrows: Arrows },
}

pub(crate) fn pictured(number: u32) -> Option<Pictured> {
    let stick = |side, arrows| Pictured::Stick { side, arrows };
    let (up, down, left, right) = (Arrows::UP, Arrows::DOWN, Arrows::LEFT, Arrows::RIGHT);
    Some(match number {
        4 => Pictured::Dpad(Arrows::UP),
        5 => Pictured::Dpad(Arrows::DOWN),
        6 => Pictured::Dpad(Arrows::LEFT),
        7 => Pictured::Dpad(Arrows::RIGHT),
        8 | 9 => Pictured::Dpad(Arrows::ALL),
        10 => Pictured::Dpad(Arrows::UP.and(Arrows::DOWN)),
        11 => Pictured::Dpad(Arrows::LEFT.and(Arrows::RIGHT)),
        12 => stick(Side::Left, up),
        13 => stick(Side::Left, down),
        14 => stick(Side::Left, left),
        15 => stick(Side::Left, right),
        18 => stick(Side::Left, up.and(down)),
        19 => stick(Side::Left, left.and(right)),
        16 => Pictured::Click(Side::Left),
        17 | 20 | 58 => stick(Side::Left, Arrows::ALL),
        21 => stick(Side::Right, up),
        22 => stick(Side::Right, down),
        23 => stick(Side::Right, left),
        24 => stick(Side::Right, right),
        27 => stick(Side::Right, up.and(down)),
        28 => stick(Side::Right, left.and(right)),
        25 => Pictured::Click(Side::Right),
        26 | 29 | 59 => stick(Side::Right, Arrows::ALL),
        30 => Pictured::Face(Symbol::Cross),
        31 => Pictured::Face(Symbol::Circle),
        32 => Pictured::Face(Symbol::Square),
        33 => Pictured::Face(Symbol::Triangle),
        34 => Pictured::Bumper(Side::Left),
        35 => Pictured::Trigger(Side::Left),
        36 => Pictured::Bumper(Side::Right),
        37 => Pictured::Trigger(Side::Right),
        38 => Pictured::Menu,
        39 => Pictured::View,
        _ => return None,
    })
}

const FACES: [u32; 4] = [30, 31, 32, 33];
const QUORUM: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotDrawn {
    OtherMovie,
    Untraceable,
    NothingFits,
    NoFont,
    Unlayered(Unlayered),
}

impl fmt::Display for NotDrawn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OtherMovie => f.write_str("not the icon movie"),
            Self::Untraceable => f.write_str("which shape each icon uses cannot be traced in it"),
            Self::NothingFits => f.write_str("none of its icons has the shapes the drawing needs"),
            Self::NoFont => f.write_str("no system font answered for the keys' letters (Segoe UI, Arial)"),
            Self::Unlayered(why) => write!(f, "its icons cannot hold the three drawings: {why}"),
        }
    }
}

fn number_of(name: &[u8]) -> Option<u32> {
    let digits = &name[name.iter().rposition(|&byte| byte == b'_')? + 1..];
    if digits.is_empty() || digits.len() > 4 || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Icon {
    clip: u16,
    pub(crate) pictured: Pictured,
    pub(crate) shapes: Vec<u16>,
}

pub(crate) struct IconSheet<'a> {
    pub(crate) movie: UiMovie<'a>,
    pub(crate) icons: Vec<Icon>,
}

fn layers_of(clip: &Clip) -> Option<Vec<u16>> {
    let mut put = Vec::with_capacity(clip.placed.len());
    for placement in &clip.placed {
        match placement.act {
            Act::Put(id) if placement.frame == 0 => put.push((placement.depth, id)),
            _ => return None,
        }
    }
    put.sort_unstable();
    if put.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return None;
    }
    Some(put.into_iter().map(|(_, id)| id).collect())
}

pub(crate) fn icon_sheet(bytes: &[u8]) -> Result<IconSheet<'_>, NotDrawn> {
    let movie = UiMovie::open(bytes).map_err(|_| NotDrawn::OtherMovie)?;
    let names = movie.class_names().map_err(|_| NotDrawn::OtherMovie)?;
    let mut numbers = HashSet::new();
    let mut numbered: HashMap<u16, u32> = HashMap::new();
    for (id, name) in names {
        let Some(number) = number_of(name).filter(|&number| pictured(number).is_some()) else {
            continue;
        };
        if numbers.insert(number) {
            numbered.entry(id).or_insert(number);
        }
    }
    if numbers.len() < QUORUM || !FACES.iter().all(|face| numbers.contains(face)) {
        return Err(NotDrawn::OtherMovie);
    }
    if movie.has_buttons() {
        return Err(NotDrawn::Untraceable);
    }
    let clips = movie.clips().map_err(|_| NotDrawn::Untraceable)?;
    let root = movie.root().map_err(|_| NotDrawn::Untraceable)?;
    let mut placed: HashMap<u16, usize> = HashMap::new();
    for placement in clips.iter().flat_map(|clip| &clip.placed).chain(&root) {
        match placement.act {
            Act::Put(id) | Act::Mask(id) | Act::Swap(id) => *placed.entry(id).or_default() += 1,
            Act::Alter | Act::Take => {}
            Act::ByClass => return Err(NotDrawn::Untraceable),
        }
    }
    let mut still = 0;
    let mut icons = Vec::new();
    for clip in &clips {
        let Some(&number) = numbered.get(&clip.id) else {
            continue;
        };
        let (Some(shapes), Some(pictured)) = (layers_of(clip), pictured(number)) else {
            continue;
        };
        if shapes.len() >= 2 {
            still += 1;
        }
        let own = |&shape: &u16| {
            movie.definitions(shape) == 1 && movie.shape(shape).is_some() && placed.get(&shape) == Some(&1)
        };
        if shapes.iter().all(own) {
            icons.push(Icon { clip: clip.id, pictured, shapes });
        }
    }
    if still < QUORUM {
        return Err(NotDrawn::OtherMovie);
    }
    Ok(IconSheet { movie, icons })
}

const MOST_INFLATED: usize = 4 << 20;

pub(crate) fn plain_movie(bytes: &[u8]) -> Option<std::borrow::Cow<'_, [u8]>> {
    use std::borrow::Cow;
    let header = bytes.first_chunk::<8>()?;
    let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    match &header[..3] {
        b"GFX" | b"FWS" if (8..=bytes.len()).contains(&length) => Some(Cow::Borrowed(&bytes[..length])),
        letters @ (b"CFX" | b"CWS") if (9..=MOST_INFLATED).contains(&length) => {
            let body = crate::inflate::exact(&bytes[8..], length - 8, true)?;
            let mut out = Vec::with_capacity(length);
            out.extend_from_slice(if letters == b"CFX" { b"GFX" } else { b"FWS" });
            out.push(header[3]);
            out.extend_from_slice(&(length as u32).to_le_bytes());
            out.extend_from_slice(&body);
            Some(Cow::Owned(out))
        }
        _ => None,
    }
}

pub fn facts(bytes: &[u8]) -> String {
    let head = &bytes[..bytes.len().min(8)];
    let Some(plain) = plain_movie(bytes) else { return format!("not a movie (its first bytes {head:02x?})") };
    let Ok(movie) = UiMovie::open(&plain) else { return format!("not a movie that opens (its first bytes {head:02x?})") };
    let Ok(names) = movie.class_names() else { return "a movie without a class table".to_owned() };
    let mut classes = 0;
    let mut numbers = HashSet::new();
    let mut numbered: HashMap<u16, u32> = HashMap::new();
    let mut samples = Vec::new();
    for (id, name) in names {
        classes += 1;
        if samples.len() < 6 {
            samples.push(String::from_utf8_lossy(name).into_owned());
        }
        if let Some(number) = number_of(name).filter(|&n| pictured(n).is_some())
            && numbers.insert(number)
        {
            numbered.entry(id).or_insert(number);
        }
    }
    let faces = FACES.iter().all(|face| numbers.contains(face));
    let still = movie.clips().map_or(0, |clips| {
        clips.iter().filter(|clip| numbered.contains_key(&clip.id) && layers_of(clip).is_some_and(|l| l.len() >= 2)).count()
    });
    format!(
        "{classes} classes (first: {samples:?}), {} known numbers (quorum {QUORUM}), A B X Y {}, buttons {}, still icons {still}",
        numbers.len(),
        if faces { "all named" } else { "not all named" },
        if movie.has_buttons() { "yes" } else { "no" },
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Redrawn {
    pub bytes: Vec<u8>,
    pub icons: usize,
    pub font: Option<String>,
}

fn redrawn(read: &IconSheet<'_>, draw: impl Fn(&Icon) -> Option<Vec<NewShape>>) -> Result<Redrawn, NotDrawn> {
    let mut shapes = Vec::new();
    let mut icons = 0;
    for icon in &read.icons {
        if let Some(new) = draw(icon) {
            shapes.extend(new);
            icons += 1;
        }
    }
    if icons == 0 {
        return Err(NotDrawn::NothingFits);
    }
    let bytes = read.movie.with_shapes(&shapes).ok_or(NotDrawn::Untraceable)?;
    Ok(Redrawn { bytes, icons, font: None })
}

pub(crate) fn is_icon_movie(movie: &[u8]) -> bool {
    !matches!(icon_sheet(movie), Err(NotDrawn::OtherMovie))
}

pub fn playstation_copy(movie: &[u8]) -> Result<Redrawn, NotDrawn> {
    let read = icon_sheet(movie)?;
    let disc = |side| {
        let all = Pictured::Stick { side, arrows: Arrows::ALL };
        read.icons.iter().find(|icon| icon.pictured == all).and_then(|icon| icon.shapes.first().copied())
    };
    let painter = pictures::Painter::new(&read.movie, [disc(Side::Left), disc(Side::Right)]);
    redrawn(&read, |icon| painter.redraw(icon.pictured, &icon.shapes))
}

pub fn keyboard_copy(
    movie: &[u8],
    caps: &Keycaps,
    glyphs: impl FnOnce() -> Option<Box<dyn Glyphs>>,
) -> Result<Redrawn, NotDrawn> {
    let read = icon_sheet(movie)?;
    let glyphs = glyphs().ok_or(NotDrawn::NoFont)?;
    let painter = keyboard::Painter::new(&read.movie, caps, &*glyphs);
    let mut copy = redrawn(&read, |icon| painter.redraw(icon.pictured, &icon.shapes))?;
    copy.font = Some(glyphs.name().to_owned());
    Ok(copy)
}
