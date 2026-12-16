// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Duration;

use super::Stage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    En,
    Fr,
    Es,
    De,
    It,
    Pt,
    Ru,
    Pl,
    ZhCn,
}

impl Language {
    pub fn from_tag(tag: &str) -> Self {
        let main = tag.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
        match main.as_str() {
            "fr" => Language::Fr,
            "es" => Language::Es,
            "de" => Language::De,
            "it" => Language::It,
            "pt" => Language::Pt,
            "ru" => Language::Ru,
            "pl" if crate::presentation::window::extended_languages() => Language::Pl,
            "zh" if crate::presentation::window::simplified_chinese(tag)
                && crate::overlay::menu::chinese_available() =>
            {
                Language::ZhCn
            }
            _ => Language::En,
        }
    }

    pub fn user() -> Self {
        let launcher = || {
            std::env::var("KELVAROQ_LANGUAGE").ok().filter(|s| {
                let s = s.trim();
                !s.is_empty() && !s.eq_ignore_ascii_case("auto") && !s.eq_ignore_ascii_case("system")
            })
        };
        let tag = crate::presentation::window::language().or_else(launcher);
        Self::from_tag(tag.as_deref().unwrap_or("en"))
    }

    pub fn stage(self, stage: Stage) -> &'static str {
        use Language::*;
        match (stage, self) {
            (Stage::Starting, En) => "Starting the engine",
            (Stage::Starting, Fr) => "Démarrage du moteur",
            (Stage::Starting, Es) => "Iniciando el motor",
            (Stage::Starting, De) => "Engine wird gestartet",
            (Stage::Starting, It) => "Avvio del motore",
            (Stage::Starting, Pt) => "Iniciando o motor",
            (Stage::Starting, ZhCn) => "正在启动引擎",
            (Stage::Starting, Pl) => "Uruchamianie silnika",
            (Stage::Starting, Ru) => "Запуск движка",
            (Stage::Shaders, En) => "Startup shaders",
            (Stage::Shaders, Fr) => "Shaders pour démarrer",
            (Stage::Shaders, Es) => "Shaders para arrancar",
            (Stage::Shaders, De) => "Shader für den Start",
            (Stage::Shaders, It) => "Shader per l'avvio",
            (Stage::Shaders, Pt) => "Shaders para iniciar",
            (Stage::Shaders, ZhCn) => "启动着色器",
            (Stage::Shaders, Pl) => "Shadery startowe",
            (Stage::Shaders, Ru) => "Шейдеры для запуска",
            (Stage::Loading, En) => "Loading the game",
            (Stage::Loading, Fr) => "Chargement du jeu",
            (Stage::Loading, Es) => "Cargando el juego",
            (Stage::Loading, De) => "Spiel wird geladen",
            (Stage::Loading, It) => "Caricamento del gioco",
            (Stage::Loading, Pt) => "Carregando o jogo",
            (Stage::Loading, ZhCn) => "正在加载游戏",
            (Stage::Loading, Pl) => "Wczytywanie gry",
            (Stage::Loading, Ru) => "Загрузка игры",
        }
    }

    fn shaders_word(self) -> &'static str {
        match self {
            Language::De => "Shader",
            Language::ZhCn => "着色器：",
            Language::Pl => "Shadery:",
            Language::Ru => "шейдеры:",
            _ => "shaders",
        }
    }

    fn estimating(self) -> &'static str {
        match self {
            Language::ZhCn => "正在估算…",
            Language::En => "estimating…",
            Language::Pl => "Szacowanie…",
            Language::Fr => "estimation…",
            Language::Es => "calculando…",
            Language::De => "wird berechnet …",
            Language::It => "stima in corso…",
            Language::Pt => "estimando…",
            Language::Ru => "оценка…",
        }
    }

    fn left(self, d: Duration) -> String {
        let s = d.as_secs();
        let under_minute = s < 60;
        let (n, unit_s) = if under_minute { (s.div_ceil(5).max(1) * 5, true) } else { (s.div_ceil(60), false) };
        match (self, unit_s) {
            (Language::ZhCn, true) => format!("还需约 {n} 秒"),
            (Language::ZhCn, false) => format!("还需约 {n} 分钟"),
            (Language::Pl, true) => format!("pozostało ok. {n} s"),
            (Language::Pl, false) => format!("pozostało ok. {n} min"),
            (Language::En, true) => format!("about {n} s left"),
            (Language::En, false) => format!("about {n} min left"),
            (Language::Fr, true) => format!("environ {n} s restantes"),
            (Language::Fr, false) => format!("environ {n} min restantes"),
            (Language::Es, true) => format!("unos {n} s restantes"),
            (Language::Es, false) => format!("unos {n} min restantes"),
            (Language::De, true) => format!("noch etwa {n} s"),
            (Language::De, false) => format!("noch etwa {n} Min."),
            (Language::It, true) => format!("circa {n} s rimanenti"),
            (Language::It, false) => format!("circa {n} min rimanenti"),
            (Language::Pt, true) => format!("cerca de {n} s restantes"),
            (Language::Pt, false) => format!("cerca de {n} min restantes"),
            (Language::Ru, true) => format!("осталось около {n} с"),
            (Language::Ru, false) => format!("осталось около {n} мин"),
        }
    }

    pub fn number(self, n: u64) -> String {
        let sep = match self {
            Language::En | Language::ZhCn => ",",
            Language::Fr => "\u{202f}",
            Language::Ru | Language::Pl => "\u{a0}",
            _ => ".",
        };
        let digits = n.to_string();
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push_str(sep);
            }
            out.push(c);
        }
        out
    }

    pub fn detail(self, stage: Stage, done: u64, total: u64, left: Option<Duration>, estimating: bool) -> String {
        if total == 0 || (stage == Stage::Loading && done >= total) {
            return String::new();
        }
        let count = format!("{} / {}", self.number(done), self.number(total));
        let count = match (stage, self) {
            (Stage::Loading, Language::Ru | Language::Pl | Language::ZhCn) => {
                format!("{} {count}", self.shaders_word())
            }
            (Stage::Loading, _) => format!("{count} {}", self.shaders_word()),
            _ => count,
        };
        if done >= total {
            return count;
        }
        match left {
            Some(d) => format!("{count}  ·  {}", self.left(d)),
            None if estimating => format!("{count}  ·  {}", self.estimating()),
            None => count,
        }
    }
}
