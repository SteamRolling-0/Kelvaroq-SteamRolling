// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::{State, lang, locale};
use super::model::{self, Item, TABS};

pub(super) const KEYS: [&str; 35] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z", "\u{c9}", "\u{c8}", "\u{c0}", "\u{c7}", "'", "-", SPACE,
    ERASE, DONE,
];
pub(super) const COLUMNS: usize = 7;
pub(super) const SPACE: &str = kelvaroq_gpu::overlay::menu::KEY_SPACE;
pub(super) const ERASE: &str = kelvaroq_gpu::overlay::menu::KEY_ERASE;
pub(super) const DONE: &str = kelvaroq_gpu::overlay::menu::KEY_DONE;
pub(super) const LONGEST: usize = 40;

pub(in crate::settings) struct Search {
    pub query: String,
    pub rows: Vec<Item>,
    pub from: usize,
    pub keyboard: Option<usize>,
    pub pad: bool,
}

impl Search {
    pub(super) fn new(from: usize, pad: bool) -> Self {
        Search { query: String::new(), rows: Vec::new(), from, keyboard: pad.then_some(0), pad }
    }

    pub(super) fn pages(&self) -> Vec<usize> {
        self.rows.iter().filter_map(|item| if let Item::Heading(page) = item { Some(*page) } else { None }).collect()
    }

    pub(super) fn page_of(&self, at: usize) -> Option<usize> {
        self.rows.get(..=at.min(self.rows.len().saturating_sub(1)))?.iter().rev().find_map(|item| match item {
            Item::Heading(page) => Some(*page),
            _ => None,
        })
    }

    pub(super) fn found(&self) -> usize {
        self.rows.iter().filter(|item| !matches!(item, Item::Heading(_))).count()
    }
}

pub(super) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => out.push('a'),
            'ç' => out.push('c'),
            'è' | 'é' | 'ê' | 'ë' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' => out.push('i'),
            'ñ' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => out.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            'ß' => out.push_str("ss"),
            'ё' => out.push('е'),
            c if c.is_alphanumeric() => out.push(c),
            _ => out.push(' '),
        }
    }
    out
}

pub(super) fn matches(query: &str, texts: &[String]) -> bool {
    let query = fold(query);
    let mut words = query.split_whitespace().peekable();
    if words.peek().is_none() {
        return false;
    }
    let texts: Vec<String> = texts.iter().map(|t| fold(t)).collect();
    words.all(|word| texts.iter().any(|text| text.split_whitespace().any(|w| w.starts_with(word))))
}

fn texts(s: &State, item: Item) -> Vec<String> {
    let mut out = Vec::new();
    let player = lang::current();
    for spoken in [player, lang::Lang::En] {
        if spoken == lang::Lang::En && player == lang::Lang::En && !out.is_empty() {
            break;
        }
        lang::speaking(spoken, || {
            let (detail, keys) = model::asked(|| super::detail(s, item));
            out.push(detail.line.label);
            out.push(detail.help);
            let own = if let Item::Setting(i) = item { Some(s.opts[i].def.key.to_owned()) } else { None };
            for key in own.into_iter().chain(keys) {
                if let Some(words) = locale::get(spoken, &format!("search.{key}")).filter(|w| !w.is_empty()) {
                    out.push(words.to_owned());
                }
            }
        });
    }
    out
}

pub(super) fn find(s: &State, query: &str) -> Vec<Item> {
    let mut rows = Vec::new();
    if fold(query).split_whitespace().next().is_none() {
        return rows;
    }
    for page in 0..TABS.len() {
        let mut rows_of_page = super::items(s, page);
        if page == 3 && s.menu.by_quit && !rows_of_page.contains(&Item::Restart) {
            rows_of_page.push(Item::Restart);
        }
        let found: Vec<Item> = rows_of_page
            .into_iter()
            .filter(|item| !matches!(item, Item::Missing(_) | Item::Unavailable(_) | Item::Kicker(_) | Item::Apply))
            .filter(|&item| matches(query, &texts(s, item)))
            .collect();
        if !found.is_empty() {
            rows.push(Item::Heading(page));
            rows.extend(found);
        }
    }
    rows
}

pub(super) fn typed(vk: u8, shift: bool) -> Option<char> {
    #[cfg(all(windows, not(test)))]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, MAPVK_VK_TO_VSC, MapVirtualKeyExW, ToUnicodeEx};
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        let window = kelvaroq_gpu::presentation::window::game_window().unwrap_or(std::ptr::null_mut());
        unsafe {
            let thread = if window.is_null() { 0 } else { GetWindowThreadProcessId(window, std::ptr::null_mut()) };
            let layout = GetKeyboardLayout(thread);
            let mut state = [0u8; 256];
            if shift {
                state[0x10] = 0x80;
                state[0xA0] = 0x80;
            }
            let scan = MapVirtualKeyExW(u32::from(vk), MAPVK_VK_TO_VSC, layout);
            let mut out = [0u16; 4];
            let n = ToUnicodeEx(u32::from(vk), scan, state.as_ptr(), out.as_mut_ptr(), out.len() as i32, 4, layout);
            if n == 1 {
                return char::from_u32(u32::from(out[0])).filter(|c| !c.is_control());
            }
            if n != 0 {
                return None;
            }
        }
    }
    let c = match vk {
        b'A'..=b'Z' => char::from(if shift { vk } else { vk.to_ascii_lowercase() }),
        b'0'..=b'9' => char::from(vk),
        0x60..=0x69 => char::from(b'0' + (vk - 0x60)),
        0x20 => ' ',
        0xBD | 0x6D => '-',
        0xDE => '\'',
        _ => return None,
    };
    Some(c)
}
