// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod lookup;

use std::ffi::{CString, c_char, c_void};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use kelvaroq_formats::ui_movie::{HEADER_LEN, Still};

use super::keys::{Glyphs, Keycaps};
use super::{NotDrawn, Pictures, Redrawn, keyboard_copy, playstation_copy};

pub type Builder = unsafe extern "system" fn(*mut c_void, *mut usize, *const u8);
pub type AssignText = unsafe extern "system" fn(*mut usize, *const c_char);

#[derive(Clone, Copy)]
pub struct Wiring {
    pub builder: Builder,
    pub assign_text: AssignText,
    pub pictures: fn() -> Pictures,
    pub keycaps: fn() -> Keycaps,
    pub glyphs: fn() -> Option<Box<dyn Glyphs>>,
    pub frameless: fn() -> bool,
    pub trace: Option<fn(&str)>,
    pub report: fn(Report),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    Layered { tag: String, icons: usize, bytes: usize },
    Drawn { pictures: Pictures, tag: String, bytes: usize, icons: usize, keys: Option<String> },
    NotDrawn(Pictures, NotDrawn),
    NotLive(NotDrawn),
    LiveByAnswers {
        bytes: usize,
        room: usize,
    },
    Answering(Pictures),
    Full,
    InPlace {
        pictures: Pictures,
        bytes: usize,
        compressed: bool,
        room: usize,
    },
    Decoded {
        bytes: usize,
        head: String,
    },
    FromDecoded {
        head: String,
    },
}

const BY_ANOTHER_MOVIE: u32 = 3;
const NAME_AT: usize = 8;
const STRING_FLAGS: usize = 3;
const TEXT_AT: usize = 12;
const LONGEST_TEXT: usize = 511;
const LARGEST_MOVIE: usize = 160 << 10;
pub const MOST_COPIES: usize = 32;
const MOST_LEFT_ALONE: usize = 512;
const MOST_DECODED: usize = 4;
const TITLE_TAG: &str = "kelvaroq-xb/";
const PLAYSTATION_TAG: &str = "kelvaroq-ps/";
const KEYBOARD_TAG: &str = "kelvaroq-kb";
const LIVE_TAG: &str = "kelvaroq-live";
const NO_NAME: &str = "icons.gfx";

static WIRING: OnceLock<Wiring> = OnceLock::new();

pub fn arm(wiring: Wiring) -> Option<Builder> {
    WIRING.set(wiring).ok()?;
    Some(requested)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Set {
    Title,
    PlayStation,
    Keyboard(Box<Keycaps>),
    Live(Box<Keycaps>),
}

impl Set {
    fn pictures(&self) -> Option<Pictures> {
        match self {
            Set::Title => Some(Pictures::Title),
            Set::PlayStation => Some(Pictures::PlayStation),
            Set::Keyboard(_) => Some(Pictures::Keyboard),
            Set::Live(_) => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rejected {
    Movie,
    Live,
    Fixed(Pictures),
}

impl Rejected {
    fn for_set(set: &Set) -> Self {
        set.pictures().map_or(Self::Live, Self::Fixed)
    }
}

struct Kept {
    original: Box<[u8]>,
    set: Set,
    copy: &'static [u8],
    tag: String,
}

struct Seen {
    kept: Vec<Kept>,
    left_alone: Vec<(Rejected, usize, u64)>,
    store: Option<(usize, usize)>,
    answering: Option<Pictures>,
    full: bool,
    decoded: Vec<Box<[u8]>>,
    from_decoded: bool,
    redrawn_in_place: bool,
}

static SEEN: Mutex<Seen> = Mutex::new(Seen {
    kept: Vec::new(),
    left_alone: Vec::new(),
    store: None,
    answering: None,
    full: false,
    decoded: Vec::new(),
    from_decoded: false,
    redrawn_in_place: false,
});

fn seen() -> MutexGuard<'static, Seen> {
    SEEN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn fingerprint(bytes: &[u8]) -> u64 {
    let mix = |hash: u64, word: u64| (hash ^ word).wrapping_mul(0x0100_0000_01B3).rotate_left(29);
    let (words, tail) = bytes.as_chunks::<8>();
    let start = 0x6B65_6C76_6172_6F71 ^ bytes.len() as u64;
    let hash = words.iter().fold(start, |hash, word| mix(hash, u64::from_le_bytes(*word)));
    tail.iter().fold(hash, |hash, &byte| mix(hash, u64::from(byte)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    address: usize,
    len: usize,
}

impl Held {
    fn parse(text: &str) -> Option<Self> {
        let (fields, _tag) = text.strip_prefix("memory:$")?.split_once(':')?;
        let mut fields = fields.split(',');
        let address = usize::from_str_radix(fields.next()?, 16).ok()?;
        let len: usize = fields.next()?.parse().ok()?;
        (address != 0 && (HEADER_LEN..=LARGEST_MOVIE).contains(&len)).then_some(Self { address, len })
    }
}

unsafe fn text_of(string: usize) -> Option<String> {
    let block = string & !STRING_FLAGS;
    if block == 0 {
        return None;
    }
    let text = block.checked_add(TEXT_AT)? as *const u8;
    let mut bytes = Vec::new();
    for index in 0..=LONGEST_TEXT {
        let byte = unsafe { text.add(index).read() };
        if byte == 0 {
            return String::from_utf8(bytes).ok().filter(|text| !text.is_empty());
        }
        bytes.push(byte);
    }
    None
}

unsafe extern "system" fn requested(this: *mut c_void, out: *mut usize, request: *const u8) {
    let Some(wiring) = WIRING.get() else {
        return;
    };
    unsafe { (wiring.builder)(this, out, request) };
    if out.is_null() || request.is_null() {
        return;
    }
    let kind = unsafe { request.cast::<u32>().read_unaligned() };
    if let Some(trace) = wiring.trace {
        let (name, answer) = unsafe { (text_of(request.add(NAME_AT).cast::<usize>().read_unaligned()), text_of(out.read())) };
        let answer: Option<String> = answer.map(|a| a.chars().take(96).collect());
        trace(&format!("request kind={kind} name={name:?} answer={answer:?}"));
    }
    if kind != BY_ANOTHER_MOVIE {
        return;
    }
    let Some(held) = (unsafe { text_of(out.read()) }).as_deref().and_then(Held::parse) else {
        return;
    };
    let pictures = (wiring.pictures)();
    let keep_title = seen().redrawn_in_place;
    let was_ours = || seen().store == Some((held.address, held.len));
    let Some((copy, tag)) = (unsafe { select(wiring, held, pictures, keep_title, lookup::enabled()) }) else {
        if was_ours() {
            note_answer(wiring, Pictures::Title);
        }
        return;
    };
    let name = unsafe { text_of(request.add(NAME_AT).cast::<usize>().read_unaligned()) };
    let address = format!(
        "memory:${:016X},{},0:{tag}{}",
        copy.as_ptr() as usize,
        copy.len(),
        name.as_deref().unwrap_or(NO_NAME)
    );
    let Ok(address) = CString::new(address) else {
        return;
    };
    unsafe { (wiring.assign_text)(out, address.as_ptr()) };
    note_answer(wiring, pictures);
}

fn note_answer(wiring: &Wiring, pictures: Pictures) {
    let before = seen().answering.replace(pictures);
    if before != Some(pictures) {
        (wiring.report)(Report::Answering(pictures));
    }
}

fn tag_for(set: &Set, kept: &[Kept]) -> String {
    match set {
        Set::Live(_) => format!("{LIVE_TAG}{}/", kept.len() + 1),
        Set::Title => TITLE_TAG.to_owned(),
        Set::PlayStation => PLAYSTATION_TAG.to_owned(),
        Set::Keyboard(_) => match kept.iter().filter(|kept| matches!(kept.set, Set::Keyboard(_))).count() {
            0 => format!("{KEYBOARD_TAG}/"),
            before => format!("{KEYBOARD_TAG}{}/", before + 1),
        },
    }
}

fn still(wiring: &Wiring) -> Still {
    if (wiring.frameless)() { Still::AnyForm } else { Still::DeclaredFrame }
}

unsafe fn select(wiring: &Wiring, held: Held, pictures: Pictures, keep_title: bool, live: bool) -> Option<(&'static [u8], String)> {
    let caps = std::cell::LazyCell::new(|| Box::new((wiring.keycaps)()));
    if live {
        // SAFETY: the store's lease covers both attempts.
        if let Some(movie) = unsafe { copy_for(wiring, held, &Set::Live(caps.clone())) } {
            return Some(movie);
        }
    }
    let set = match pictures {
        Pictures::Title if !keep_title => return None,
        Pictures::Title => Set::Title,
        Pictures::PlayStation => Set::PlayStation,
        Pictures::Keyboard => Set::Keyboard(caps.clone()),
    };
    unsafe { copy_for(wiring, held, &set) }
}

unsafe fn copy_for(wiring: &Wiring, held: Held, set: &Set) -> Option<(&'static [u8], String)> {
    let stored = unsafe { std::slice::from_raw_parts(held.address as *const u8, held.len) };
    let plain = super::plain_movie(stored);
    let instead = if plain.is_none() {
        let mut seen = seen();
        let found = seen.decoded.iter().find(|movie| movie.len() == held.len).cloned();
        let say = found.is_some() && !std::mem::replace(&mut seen.from_decoded, true);
        drop(seen);
        if say {
            (wiring.report)(Report::FromDecoded { head: super::facts(stored) });
        }
        found
    } else {
        let movie = plain.as_deref();
        let seen = seen();
        let ours = seen.kept.iter().find(|kept| movie == Some(kept.copy));
        ours.map(|kept| kept.original.clone())
    };
    let bytes: &[u8] = instead.as_deref().unwrap_or(stored);
    let pictures = set.pictures();
    let print = {
        let mut seen = seen();
        if let Some(kept) = seen.kept.iter().find(|kept| *kept.original == *bytes && kept.set == *set) {
            let found = (kept.copy, kept.tag.clone());
            seen.store = Some((held.address, held.len));
            return Some(found);
        }
        let print = fingerprint(bytes);
        let left = |&(of, len, left_print): &(Rejected, usize, u64)| {
            (of == Rejected::Movie || of == Rejected::for_set(set)) && len == bytes.len() && left_print == print
        };
        if seen.left_alone.iter().any(left) {
            return None;
        }
        if seen.kept.len() >= MOST_COPIES {
            let said = std::mem::replace(&mut seen.full, true);
            drop(seen);
            if !said {
                (wiring.report)(Report::Full);
            }
            return None;
        }
        print
    };
    let original: Box<[u8]> = bytes.into();
    let drawn = match super::plain_movie(&original) {
        None => Err(NotDrawn::OtherMovie),
        Some(movie) => match set {
            Set::Title if super::is_icon_movie(&movie) => Ok(Redrawn {
                bytes: movie.into_owned(),
                icons: 0,
                font: None,
            }),
            Set::Title => Err(NotDrawn::OtherMovie),
            Set::PlayStation => playstation_copy(&movie),
            Set::Keyboard(caps) => keyboard_copy(&movie, caps, wiring.glyphs),
            Set::Live(caps) => super::live::movie(&movie, caps, wiring.glyphs, still(wiring)),
        },
    };
    let mut seen = seen();
    match drawn {
        Ok(redrawn) => {
            if let Some(kept) = seen.kept.iter().find(|kept| kept.original == original && kept.set == *set) {
                let found = (kept.copy, kept.tag.clone());
                seen.store = Some((held.address, held.len));
                return Some(found);
            }
            if seen.kept.len() >= MOST_COPIES {
                return None;
            }
            let icons = redrawn.icons;
            let keys = match set {
                Set::Keyboard(caps) => Some(format!("{}: {}", redrawn.font.as_deref().unwrap_or("?"), caps.summary())),
                Set::Title | Set::PlayStation | Set::Live(_) => None,
            };
            let copy: &'static [u8] = Box::leak(redrawn.bytes.into_boxed_slice());
            let tag = tag_for(set, &seen.kept);
            seen.kept.push(Kept { original, set: set.clone(), copy, tag: tag.clone() });
            seen.store = Some((held.address, held.len));
            drop(seen);
            let report = match pictures {
                Some(pictures) => Report::Drawn { pictures, tag: tag.clone(), bytes: copy.len(), icons, keys },
                None => Report::Layered { tag: tag.clone(), icons, bytes: copy.len() },
            };
            (wiring.report)(report);
            Some((copy, tag))
        }
        Err(why) => {
            if seen.left_alone.len() >= MOST_LEFT_ALONE {
                seen.left_alone.remove(0);
            }
            let of = match why {
                NotDrawn::OtherMovie => Rejected::Movie,
                NotDrawn::Untraceable if pictures.is_some() => Rejected::Movie,
                _ => Rejected::for_set(set),
            };
            seen.left_alone.push((of, bytes.len(), print));
            drop(seen);
            if why != NotDrawn::OtherMovie {
                (wiring.report)(pictures.map_or(Report::NotLive(why), |pictures| Report::NotDrawn(pictures, why)));
            }
            if let Some(trace) = wiring.trace {
                trace(&format!("a movie of {} bytes left alone ({why}): {}", held.len, super::facts(&original)));
            }
            None
        }
    }
}

pub fn decoded(out: &mut [u8]) -> bool {
    let room = out.len();
    if !(HEADER_LEN..=LARGEST_MOVIE).contains(&room) || !matches!(&out[..3], b"GFX" | b"CFX" | b"FWS" | b"CWS") {
        return false;
    }
    let Some(wiring) = WIRING.get() else {
        return false;
    };
    let print = fingerprint(out);
    let known = {
        let seen = seen();
        if seen.left_alone.iter().any(|&(of, len, left)| of == Rejected::Movie && len == room && left == print) {
            return false;
        }
        seen.decoded.iter().any(|movie| **movie == *out)
    };
    if !known {
        if !super::plain_movie(out).is_some_and(|movie| super::is_icon_movie(&movie)) {
            let mut seen = seen();
            if seen.left_alone.len() >= MOST_LEFT_ALONE {
                seen.left_alone.remove(0);
            }
            seen.left_alone.push((Rejected::Movie, room, print));
            return false;
        }
        let mut seen = seen();
        if seen.decoded.len() >= MOST_DECODED {
            seen.decoded.remove(0);
        }
        seen.decoded.push(Box::from(&*out));
        drop(seen);
        (wiring.report)(Report::Decoded { bytes: room, head: super::facts(out) });
    }
    let pictures = (wiring.pictures)();
    let held = Held { address: out.as_ptr() as usize, len: room };
    let live = lookup::enabled();
    let Some((copy, tag)) = (unsafe { select(wiring, held, pictures, false, live) }) else { return false };
    let live_copy = tag.starts_with(LIVE_TAG);
    let (copy, fitted) = match fit(copy, room, !live_copy) {
        Some(fitted) => (copy, Some(fitted)),
        None if live_copy => {
            (wiring.report)(Report::LiveByAnswers { bytes: copy.len(), room });
            let Some((fixed, _)) = (unsafe { select(wiring, held, pictures, false, false) }) else { return false };
            (fixed, fit(fixed, room, true))
        }
        None => (copy, None),
    };
    let Some((fitted, compressed)) = fitted else {
        (wiring.report)(Report::InPlace { pictures, bytes: copy.len(), compressed: true, room });
        return false;
    };
    out[..fitted.len()].copy_from_slice(&fitted);
    out[fitted.len()..].fill(0);
    seen().redrawn_in_place = true;
    (wiring.report)(Report::InPlace { pictures, bytes: fitted.len(), compressed, room });
    true
}

fn fit(movie: &[u8], room: usize, compress: bool) -> Option<(std::borrow::Cow<'_, [u8]>, bool)> {
    if movie.len() <= room {
        return Some((std::borrow::Cow::Borrowed(movie), false));
    }
    if !compress {
        return None;
    }
    let letters: &[u8; 3] = match movie.get(..3)? {
        b"GFX" => b"CFX",
        b"FWS" => b"CWS",
        _ => return None,
    };
    let length = u32::try_from(movie.len()).ok()?;
    let body = &movie[HEADER_LEN..];
    let mut packed = vec![0u8; zlib_rs::compress_bound(body.len())];
    let (stream, code) = zlib_rs::compress_slice(&mut packed, body, zlib_rs::DeflateConfig::best_compression());
    if code != zlib_rs::ReturnCode::Ok || HEADER_LEN + stream.len() > room {
        return None;
    }
    let mut out = Vec::with_capacity(HEADER_LEN + stream.len());
    out.extend_from_slice(letters);
    out.push(movie[3]);
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(stream);
    Some((std::borrow::Cow::Owned(out), true))
}
