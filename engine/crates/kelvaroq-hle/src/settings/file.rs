// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_game::settings::{OptionPage, PLAYER_OPTIONS, PlayerOption, TakesEffect};

pub(super) struct File {
    lines: Vec<String>,
}

pub(super) struct Entry<'a> {
    pub(super) line: usize,
    pub(super) key: &'a str,
    pub(super) value: &'a str,
}

fn entry(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with([';', '#', '[']) {
        return None;
    }
    let (key, value) = t.split_once('=')?;
    let value = value.split([';', '#']).next().unwrap_or("");
    Some((key.trim(), value.trim()))
}

pub(super) fn section(page: OptionPage) -> &'static str {
    match page {
        OptionPage::Picture => "picture",
        OptionPage::Untested => "untested",
    }
}

pub(super) fn decode(bytes: &[u8]) -> (String, bool) {
    fn utf16(bytes: &[u8], word: fn([u8; 2]) -> u16) -> (String, bool) {
        let words = bytes.chunks_exact(2).map(|w| word([w[0], w[1]]));
        let mut replaced = !bytes.len().is_multiple_of(2);
        let text: String = char::decode_utf16(words)
            .map(|c| {
                c.unwrap_or_else(|_| {
                    replaced = true;
                    char::REPLACEMENT_CHARACTER
                })
            })
            .collect();
        (text, replaced)
    }
    let (text, replaced) = match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] | rest => match String::from_utf8_lossy(rest) {
            std::borrow::Cow::Borrowed(text) => (text.to_owned(), false),
            std::borrow::Cow::Owned(text) => (text, true),
        },
    };
    match text.strip_prefix('\u{FEFF}') {
        Some(rest) => (rest.to_owned(), replaced),
        None => (text, replaced),
    }
}

impl File {
    pub(super) fn parse(text: &str) -> File {
        File {
            lines: text.lines().map(str::to_owned).collect(),
        }
    }

    pub(super) fn strays(&self) -> impl Iterator<Item = usize> + '_ {
        self.lines.iter().enumerate().filter_map(|(i, l)| {
            let t = l.trim();
            let plain = t.is_empty()
                || t.starts_with([';', '#'])
                || (t.starts_with('[') && t.ends_with(']'));
            (!plain && entry(l).is_none()).then_some(i + 1)
        })
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = Entry<'_>> {
        self.lines.iter().enumerate().filter_map(|(i, l)| {
            entry(l).map(|(key, value)| Entry {
                line: i + 1,
                key,
                value,
            })
        })
    }
}

pub(super) fn values(setting: &PlayerOption) -> String {
    let numbers: Vec<Option<i64>> = setting
        .choices
        .iter()
        .map(|c| match c.text.strip_suffix('%') {
            Some(p) => p.parse::<i64>().ok().filter(|&n| n as f64 / 100.0 == c.value),
            None => c.text.parse::<i64>().ok().filter(|&n| n as f64 == c.value),
        })
        .collect();
    let consecutive = numbers.len() > 4
        && numbers.iter().all(Option::is_some)
        && numbers
            .windows(2)
            .all(|w| w[1].unwrap() == w[0].unwrap() + 1);
    if consecutive {
        return format!(
            "default, {} to {}",
            setting.choices[0].text,
            setting.choices[setting.choices.len() - 1].text
        );
    }
    let mut out = String::from("default");
    for c in setting.choices {
        out.push_str(", ");
        out.push_str(c.text);
    }
    out
}

pub(super) fn when(when: TakesEffect) -> String {
    match when {
        TakesEffect::Now => "Takes effect at once.".into(),
        TakesEffect::Reset => "Takes effect at once: the title makes its renderer's resources again.".into(),
        TakesEffect::Start(why) => format!("Takes effect at the next start ({why})."),
    }
}

pub(super) fn default_text() -> String {
    let mut out = String::from(
        "; The compatibility layer's settings for this title: the title's graphics settings, which the
; console build has no menu for, and the layer's own options.
;
; `default` leaves the title's own value (the layer's, for one of the layer's options): with every key at
; default this file changes nothing. The menu over the game (F10) shows the same options and writes
; each change here at once, keeping these comments. An environment variable that sets the same thing
; (each option's comment names it) wins over this file. Unknown keys and values not listed are
; reported in the log and ignored.
",
    );
    for page in [OptionPage::Picture, OptionPage::Untested] {
        out.push('\n');
        match page {
            OptionPage::Picture => out.push_str("; Settings whose effect was read in the title's code.\n"),
            OptionPage::Untested => out.push_str(
                "; Untested: settings the title reads whose effect on this host is not known. Quality levels:\n\
                 ; low, medium, high, ultra.\n",
            ),
        }
        out.push_str(&format!("[{}]\n", section(page)));
        for s in PLAYER_OPTIONS.iter().filter(|s| s.page == page) {
            out.push('\n');
            out.push_str(&format!("; {}. {}\n", s.label, s.about));
            let mut tail = format!("Values: {}. {}", values(s), when(s.when));
            if let Some(var) = s.env {
                tail.push_str(&format!(" {var} wins over it."));
            }
            out.push_str(&format!("; {tail}\n"));
            out.push_str(&format!("{} = default\n", s.key));
        }
    }
    out
}
