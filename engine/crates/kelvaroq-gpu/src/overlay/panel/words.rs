// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::perf::translated;
use crate::memory::card_budget::Source;
use crate::memory::host_pools::Pool;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Words {
    pub comma: bool,
    pub percent: String,
    pub hide: String,
    pub views: [String; 2],
    pub frame_time: String,
    pub memory_unit: String,
    pub key: String,
    pub badge: String,
    pub pacing: [String; 8],
    pub fps: String,
    pub fps_unit: String,
    pub frames: String,
    pub console_line: String,
    pub cpu: String,
    pub cores: String,
    pub efficient: String,
    pub threads: String,
    pub total: String,
    pub process: String,
    pub busiest: String,
    pub submit: String,
    pub gpu: String,
    pub driver: String,
    pub vram: String,
    pub vram_used: String,
    pub vram_budget: String,
    pub vram_total: String,
    pub vram_help: String,
    vram_sources: [String; 4],
    pub vram_cache: String,
    pub shared: String,
    pub card_time: String,
    pub card_wait: String,
    pub busy: String,
    pub sensors: String,
    pub memory: String,
    pub ram: String,
    pub private: String,
    pub working_set: String,
    pub commit: String,
    pub textures: String,
    pub on_card: String,
    pub in_pc: String,
    pub config: String,
    pub os: String,
    pub output: String,
    pub game_output: String,
    pub profile: String,
    pub consoles: [String; 2],
    pub reflex: String,
    pub reflex_levels: [String; 3],
    pub upscaler: String,
    pub title_aa: String,
    pub modes: [String; 6],
    pub render: String,
    pub dynamic: String,
    pub frame_generation: String,
    pub off: String,
    pub shown: String,
    pub rendered: String,
    pub fg_suspended: String,
    pub fg_low_base: String,
    pub fg_vram: String,
    pub pipelines: String,
    pub compiling: String,
    pub queued: String,
    pub waiting: String,
    pub engine: String,
    pub play_time: String,
    pub pools_title: String,
    pub pools: [String; 14],
    pub warn_card: String,
    pub warn_dxgi: String,
    pub warn_margin: String,
    pub warn_launcher: String,
    pub warn_commit: String,
    pub arc_load: String,
    pub warn_rt: String,
    pub warn_card_upscaled: String,
    pub pools_rest: String,
    pub bench_sizes: [String; 2],
    pub ray_tracing: String,
    pub target: String,
    pub limiter: String,
    pub limits: [String; 6],
}

fn pool_key(pool: Pool) -> &'static str {
    match pool {
        Pool::Streamed => "panel.adv.pools.0",
        Pool::Textures => "panel.adv.pools.1",
        Pool::Copies => "panel.adv.pools.2",
        Pool::RayTracing => "panel.adv.pools.5",
        Pool::FedHeap => "panel.adv.pool.fed_heap",
        Pool::Geometry => "panel.adv.pool.geometry",
        Pool::Bind => "panel.adv.pool.bind",
        Pool::FrameGen => "panel.adv.pool.frame_gen",
        Pool::Sharpen => "panel.adv.pool.sharpen",
        Pool::Upload => "panel.adv.pool.upload",
        Pool::ReadBack => "panel.adv.pool.read_back",
        Pool::Diagnostics => "panel.adv.pool.diagnostics",
        Pool::AliasPool => "panel.adv.pool.alias_pool",
    }
}

impl Words {
    pub fn load() -> Words {
        Self::from_translator(translated)
    }

    fn from_translator(t: impl Fn(&str) -> String) -> Words {
        let n = |key: &str, i: usize| t(&format!("{key}.{i}"));
        Words {
            comma: t("comma") == ",",
            percent: t("panel.percent"),
            hide: t("panel.hide"),
            views: [t("panel.adv.views.0"), t("panel.adv.views.1")],
            frame_time: t("panel.frame_time"),
            memory_unit: t(if super::super::perf::unified_metrics() {
                "panel.binary_unit"
            } else {
                "panel.memory_unit"
            }),
            key: t("cycle_key"),
            badge: t("panel.adv.badge"),
            pacing: std::array::from_fn(|i| n("panel.adv.pacing", i)),
            fps: t("panel.adv.fps"),
            fps_unit: t("panel.fps_unit"),
            frames: t("panel.adv.frames"),
            console_line: t("panel.adv.console_line"),
            cpu: t("panel.adv.cpu"),
            cores: t("panel.adv.cores"),
            efficient: t("panel.adv.efficient"),
            threads: t("panel.adv.threads"),
            total: t("panel.adv.total"),
            process: t("panel.adv.process"),
            busiest: t("panel.adv.busiest"),
            submit: t(if super::super::perf::unified_metrics() {
                "panel.submit_time"
            } else {
                "panel.adv.submit"
            }),
            gpu: t("panel.adv.gpu"),
            driver: t("panel.adv.driver"),
            vram: t("panel.adv.vram"),
            vram_used: t("panel.vram.used"),
            vram_budget: t("panel.vram.budget"),
            vram_total: t("panel.vram.total"),
            vram_help: t("panel.vram.help"),
            vram_sources: [
                Source::Dxgi,
                Source::Launcher,
                Source::Margin,
                Source::Physical,
            ]
            .map(|source| t(source.label_key())),
            vram_cache: t("panel.vram_cache"),
            shared: t("panel.adv.shared"),
            card_time: t(if super::super::perf::unified_metrics() {
                "panel.gpu_time"
            } else {
                "panel.adv.card_time"
            }),
            card_wait: t("panel.adv.card_wait"),
            busy: t("panel.adv.busy"),
            sensors: t("panel.adv.sensors"),
            memory: t("panel.adv.memory"),
            ram: t("panel.adv.ram"),
            private: t("panel.adv.private"),
            working_set: t("panel.adv.working_set"),
            commit: t("panel.adv.commit"),
            textures: t("panel.adv.textures"),
            on_card: t("panel.adv.on_card"),
            in_pc: t("panel.adv.in_pc"),
            config: t("panel.adv.config"),
            os: t("panel.adv.os"),
            output: t("panel.adv.output"),
            game_output: t("panel.adv.game_output"),
            profile: t("panel.adv.profile"),
            consoles: std::array::from_fn(|i| n("panel.consoles", i)),
            reflex: t("panel.adv.reflex"),
            reflex_levels: std::array::from_fn(|i| n("panel.reflex_levels", i)),
            upscaler: t("panel.upscaler"),
            title_aa: t("panel.title_aa"),
            modes: std::array::from_fn(|i| n("panel.dlss_modes", i)),
            render: t("panel.adv.render"),
            dynamic: t("panel.adv.dynamic"),
            frame_generation: t("panel.frame_generation"),
            off: t("panel.off"),
            shown: t("panel.shown"),
            rendered: t(if super::super::perf::unified_metrics() {
                "panel.rendered"
            } else {
                "panel.adv.rendered"
            }),
            fg_suspended: t("panel.fg_suspended"),
            fg_low_base: t("panel.fg_suspended.low_base"),
            fg_vram: t("panel.fg_suspended.vram"),
            pipelines: t("panel.adv.pipelines"),
            compiling: t("ui.compiling"),
            queued: t("panel.adv.queued"),
            waiting: t("panel.adv.waiting"),
            engine: t("panel.adv.engine"),
            play_time: t("panel.adv.play_time"),
            pools_title: t("panel.adv.pools_title"),
            pools: std::array::from_fn(|i| match crate::memory::host_pools::POOLS.get(i) {
                Some(&pool) => t(pool_key(pool)),
                None => t("panel.adv.pools.6"),
            }),
            warn_card: t("panel.warn.vram_full"),
            warn_dxgi: t("panel.warn.dxgi"),
            warn_margin: t("panel.warn.margin"),
            warn_launcher: t("panel.warn.launcher"),
            warn_commit: t("panel.warn.commit_full"),
            arc_load: t("panel.warn.arc_load"),
            warn_rt: t("panel.warn.rt_unavailable"),
            warn_card_upscaled: t("panel.warn.vram_full_upscaled"),
            pools_rest: t("panel.adv.pools.rest"),
            bench_sizes: std::array::from_fn(|i| n("panel.bench_sizes", i)),
            ray_tracing: t("panel.adv.rt"),
            target: t("panel.adv.target"),
            limiter: t("panel.limiter"),
            limits: std::array::from_fn(|i| n("panel.limit", i)),
        }
    }

    pub fn number(&self, value: f32, digits: usize) -> String {
        if !value.is_finite() {
            return DASH.to_string();
        }
        let text = format!("{:.digits$}", value.max(0.0));
        if self.comma { text.replace('.', ",") } else { text }
    }

    pub fn vram_source(&self, source: Source) -> &str {
        &self.vram_sources[source as usize]
    }

    pub fn percent(&self, value: f32) -> String {
        self.percent.replace("{0}", &self.number(value, 0))
    }

    pub fn mode(&self, mode: usize) -> String {
        let word = self.modes.get(mode).map_or("", String::as_str);
        match crate::presentation::upscale::dlss::chosen_custom().filter(|_| mode == 5) {
            Some(part) => format!("{word} {}", self.percent(part as f32)),
            None => word.to_owned(),
        }
    }

    pub fn pool(&self, pool: Option<Pool>) -> &str {
        &self.pools[pool.map_or(crate::memory::host_pools::POOLS.len(), |p| p as usize)]
    }
}

pub(crate) const DASH: char = '\u{2013}';

#[cfg(test)]
pub(in crate::overlay) const LOCALES: [(&str, &str); 9] = [
    ("en", include_str!("../../../../kelvaroq-hle/src/settings/locales/en.json")),
    ("fr", include_str!("../../../../kelvaroq-hle/src/settings/locales/fr.json")),
    ("es", include_str!("../../../../kelvaroq-hle/src/settings/locales/es.json")),
    ("de", include_str!("../../../../kelvaroq-hle/src/settings/locales/de.json")),
    ("it", include_str!("../../../../kelvaroq-hle/src/settings/locales/it.json")),
    ("pt-BR", include_str!("../../../../kelvaroq-hle/src/settings/locales/pt-BR.json")),
    ("ru", include_str!("../../../../kelvaroq-hle/src/settings/locales/ru.json")),
    ("pl", include_str!("../../../../kelvaroq-hle/src/settings/locales/pl.json")),
    ("zh-CN", include_str!("../../../../kelvaroq-hle/src/settings/locales/zh-CN.json")),
];

#[cfg(test)]
impl Words {
    pub(in crate::overlay) fn for_test(file: &str) -> Words {
        Self::from_translator(|key| {
            let prefix = format!("\"{key}\": \"");
            file.split_once(&prefix)
                .and_then(|(_, rest)| rest.split_once('"'))
                .map_or_else(String::new, |(value, _)| value.to_owned())
        })
    }
}
