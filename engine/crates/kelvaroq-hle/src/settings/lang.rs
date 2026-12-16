// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use kelvaroq_gpu::presentation::window::extended_languages;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    En = 0,
    Fr = 1,
    Es = 2,
    De = 3,
    It = 4,
    PtBr = 5,
    Ru = 6,
    Pl = 7,
    ZhCn = 8,
}

impl Lang {
    pub const ALL: [Lang; 9] = [
        Lang::En,
        Lang::Fr,
        Lang::Es,
        Lang::De,
        Lang::It,
        Lang::PtBr,
        Lang::Ru,
        Lang::Pl,
        Lang::ZhCn,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Fr => "fr",
            Lang::Es => "es",
            Lang::De => "de",
            Lang::It => "it",
            Lang::PtBr => "pt-BR",
            Lang::Ru => "ru",
            Lang::Pl => "pl",
            Lang::ZhCn => "zh-CN",
        }
    }

    pub fn native(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Fr => "Français",
            Lang::Es => "Español",
            Lang::De => "Deutsch",
            Lang::It => "Italiano",
            Lang::PtBr => "Português (Brasil)",
            Lang::Ru => "Русский",
            Lang::Pl => "Polski",
            Lang::ZhCn => "简体中文",
        }
    }

    pub fn label(self, ui: Lang) -> &'static str {
        if self != Lang::ZhCn {
            return self.native();
        }
        match ui {
            Lang::En => "Chinese (Simplified)",
            Lang::Fr => "Chinois simplifié",
            Lang::Es => "Chino simplificado",
            Lang::De => "Chinesisch (vereinfacht)",
            Lang::It => "Cinese semplificato",
            Lang::PtBr => "Chinês simplificado",
            Lang::Ru => "Китайский (упрощённый)",
            Lang::Pl => "Chiński uproszczony",
            Lang::ZhCn => self.native(),
        }
    }

    pub fn of_code(code: &str) -> Option<Lang> {
        Lang::ALL
            .into_iter()
            .find(|l| l.code().eq_ignore_ascii_case(code.trim()) && l.offered())
    }

    fn offered(self) -> bool {
        !matches!(self, Lang::Pl | Lang::ZhCn) || extended_languages()
    }

    pub fn of_tag(tag: &str) -> Lang {
        let primary = tag.trim().split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
        match primary.as_str() {
            "fr" => Lang::Fr,
            "es" => Lang::Es,
            "de" => Lang::De,
            "it" => Lang::It,
            "pt" => Lang::PtBr,
            "ru" => Lang::Ru,
            "pl" if Lang::Pl.offered() => Lang::Pl,
            "zh" if kelvaroq_gpu::presentation::window::simplified_chinese(tag) => Lang::ZhCn,
            _ => Lang::En,
        }
    }

    pub fn comma(self) -> bool {
        !matches!(self, Lang::En | Lang::ZhCn)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Choice {
    #[default]
    System,
    Lang(Lang),
}

impl Choice {
    pub const ALL: [Choice; 10] = [
        Choice::System,
        Choice::Lang(Lang::En),
        Choice::Lang(Lang::Fr),
        Choice::Lang(Lang::Es),
        Choice::Lang(Lang::De),
        Choice::Lang(Lang::It),
        Choice::Lang(Lang::PtBr),
        Choice::Lang(Lang::Ru),
        Choice::Lang(Lang::Pl),
        Choice::Lang(Lang::ZhCn),
    ];

    pub fn offered() -> impl Iterator<Item = Choice> {
        Self::ALL.into_iter().filter(|c| match c {
            Choice::System => true,
            Choice::Lang(lang) => lang.offered(),
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Choice::System => "system",
            Choice::Lang(l) => l.code(),
        }
    }

    pub fn of_file(word: Option<&str>) -> Option<Choice> {
        let word = word?.trim();
        if word.eq_ignore_ascii_case("system") {
            return Some(Choice::System);
        }
        Lang::of_code(word).map(Choice::Lang)
    }

    pub fn resolve(self) -> Lang {
        let selected = match self {
            Choice::System => system(),
            Choice::Lang(l) => l,
        };
        if selected == Lang::ZhCn && !kelvaroq_gpu::overlay::menu::chinese_available() {
            Lang::En
        } else {
            selected
        }
    }
}

pub fn system() -> Lang {
    static SYSTEM: OnceLock<Lang> = OnceLock::new();
    *SYSTEM.get_or_init(|| system_tag().map_or(Lang::En, |t| Lang::of_tag(&t)))
}

#[cfg(windows)]
fn system_tag() -> Option<String> {
    use windows_sys::Win32::Globalization::{
        GetUserDefaultUILanguage, GetUserPreferredUILanguages, LCIDToLocaleName, MUI_LANGUAGE_NAME,
    };
    let (mut count, mut len) = (0u32, 0u32);
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, std::ptr::null_mut(), &mut len) != 0 && len > 0 {
            let mut buf = vec![0u16; len as usize];
            if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, buf.as_mut_ptr(), &mut len) != 0 {
                let first: Vec<u16> = buf.iter().copied().take_while(|&c| c != 0).collect();
                if !first.is_empty() {
                    return Some(String::from_utf16_lossy(&first));
                }
            }
        }
        let mut name = [0u16; 85];
        let n = LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), name.as_mut_ptr(), name.len() as i32, 0);
        (n > 1).then(|| String::from_utf16_lossy(&name[..n as usize - 1]))
    }
}

#[cfg(not(windows))]
fn system_tag() -> Option<String> {
    std::env::var("LANG").ok()
}

pub fn launcher() -> Option<Lang> {
    static START: OnceLock<Option<Lang>> = OnceLock::new();
    *START.get_or_init(|| {
        let tag = std::env::var("KELVAROQ_LANGUAGE").ok()?;
        let tag = tag.trim();
        if tag.is_empty() || tag.eq_ignore_ascii_case("system") || tag.eq_ignore_ascii_case("auto") {
            return None;
        }
        Some(Lang::of_code(tag).unwrap_or_else(|| Lang::of_tag(tag)))
    })
}

static CHOSEN: AtomicU8 = AtomicU8::new(0);

fn encode(c: Choice) -> u8 {
    1 + Choice::ALL.iter().position(|&x| x == c).unwrap_or(0) as u8
}

pub fn choice() -> Choice {
    match CHOSEN.load(Ordering::Acquire) {
        0 => {
            let c = launcher()
                .map(Choice::Lang)
                .or_else(|| read_choice(super::editor::path()))
                .unwrap_or(Choice::Lang(Lang::En));
            let _ = CHOSEN.compare_exchange(0, encode(c), Ordering::AcqRel, Ordering::Acquire);
            choice()
        }
        n => Choice::ALL[usize::from(n - 1).min(Choice::ALL.len() - 1)],
    }
}

pub fn adopt(c: Choice) {
    CHOSEN.store(encode(c), Ordering::Release);
    publish();
}

pub fn current() -> Lang {
    SPOKEN.with(std::cell::Cell::get).unwrap_or_else(|| choice().resolve())
}

thread_local! {
    static SPOKEN: std::cell::Cell<Option<Lang>> = const { std::cell::Cell::new(None) };
}

pub fn speaking<T>(lang: Lang, work: impl FnOnce() -> T) -> T {
    struct Back(Option<Lang>);
    impl Drop for Back {
        fn drop(&mut self) {
            SPOKEN.with(|s| s.set(self.0));
        }
    }
    let _back = Back(SPOKEN.with(|s| s.replace(Some(lang))));
    work()
}

pub fn publish() {
    let code = current().code();
    tracing::info!(language = code, "settings: the menu and the panel speak {code}");
    kelvaroq_gpu::presentation::window::set_language(code);
}

pub fn read_choice(path: &Path) -> Option<Choice> {
    let text = std::fs::read_to_string(path).ok()?;
    let fields = serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')).ok()?;
    if fields["format"].as_str() == Some(super::editor::FORMAT) {
        Choice::of_file(fields["language"].as_str())
    } else {
        None
    }
}
