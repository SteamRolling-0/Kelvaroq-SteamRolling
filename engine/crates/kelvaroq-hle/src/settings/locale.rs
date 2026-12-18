// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::OnceLock;

use super::lang::Lang;

const FILES: [&str; Lang::ALL.len()] = [
    include_str!("locales/en.json"),
    include_str!("locales/fr.json"),
    include_str!("locales/es.json"),
    include_str!("locales/de.json"),
    include_str!("locales/it.json"),
    include_str!("locales/pt-BR.json"),
    include_str!("locales/ru.json"),
    include_str!("locales/pl.json"),
    include_str!("locales/zh-CN.json"),
];

fn table(lang: Lang) -> &'static HashMap<String, String> {
    static TABLES: [OnceLock<HashMap<String, String>>; FILES.len()] =
        [const { OnceLock::new() }; FILES.len()];
    TABLES[lang as usize].get_or_init(|| {
        let mut table: HashMap<String, String> = serde_json::from_str(FILES[lang as usize]).expect("bundled translations");
        let mut extra: HashMap<String, HashMap<String, String>> =
            serde_json::from_str(include_str!("regeneration.json")).expect("regeneration translations");
        table.extend(extra.remove(lang.code()).expect("regeneration language"));
        table
    })
}

pub(crate) fn get(lang: Lang, key: &str) -> Option<&'static str> {
    table(lang).get(key).map(String::as_str)
}
pub(crate) fn text(lang: Lang, key: &str) -> &'static str {
    or_english(get(lang, key), key)
}
fn or_english<'a>(spoken: Option<&'a str>, key: &str) -> &'a str {
    spoken.or_else(|| get(Lang::En, key)).unwrap_or("")
}
pub(crate) fn format(text: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        match tail[1..]
            .find('}')
            .and_then(|end| tail[1..1 + end].parse::<usize>().ok().map(|n| (n, end)))
        {
            Some((n, end)) => {
                out.push_str(args.get(n).copied().unwrap_or(""));
                rest = &tail[end + 2..];
            }
            None => {
                out.push('{');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_credits_include_steamrolling_in_every_language() {
        for lang in Lang::ALL {
            let credit = get(lang, "menu.about.credits").expect("localized About credits exist");
            assert!(credit.contains("SteamRolling"), "{}: {credit}", lang.code());
        }
    }
}
