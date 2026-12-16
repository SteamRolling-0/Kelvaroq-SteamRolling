// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) mod addons;
pub(crate) mod bindings;
mod applied;
mod capabilities;
mod driver_cache;
mod editor;
mod effects;
mod ffx_gi;
mod file;
mod graphics;
mod graphics_live;
mod lang;
mod locale;
mod measured;
mod menu;
mod notice;
mod offered;
pub(crate) mod padmap;
pub(crate) mod profile;
pub(crate) mod profile_text;
mod quality_change;
mod world_lod;
mod write_lock;

static MFG_DRIVER: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var_os("KELVAROQ_MFG_DRIVER").is_none_or(|v| v != "0"));

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use kelvaroq_game::hooks::GuestSettingsManager;
use kelvaroq_game::settings::{
    Kind, LEGACY_UI_AT, LEGACY_UI_SIZE_AT, PLAYER_OPTIONS, PlayerOption, SETTINGS_BLOCK_LEN,
    TakesEffect, Target, pack_size, unpack_size,
};

pub use effects::{arm_camera_vignette, camera_vignette_off, effects_live};
pub use ffx_gi::fixed_ultra_gi;
pub use graphics::{configure_display, read_route_setting, read_start_settings, select_console};
pub(crate) use menu::{CLEAR,CLOSE,CYCLE,DEFAULT,FIND,FIRST,LAST,PAD_BACK,PANEL,poll,search_typing};
pub use menu::{BACK, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RIGHT, TOGGLE, UP, input};
pub use quality_change::quality_reset;

pub fn graphics_folder() -> PathBuf {
    editor::path().parent().map(Path::to_path_buf).unwrap_or_default()
}

type Pick = Option<usize>;

#[derive(Clone)]
struct Opt {
    def: &'static PlayerOption,
    wanted: Pick,
    running: Pick,
    queued: Option<Pick>,
    title: Option<f64>,
    env: Option<(String, f64)>,
}

impl Opt {
    fn value(&self) -> Option<f64> {
        self.written().or(self.title)
    }

    fn written(&self) -> Option<f64> {
        self.env
            .as_ref()
            .map(|e| e.1)
            .or_else(|| self.running.map(|i| self.def.choices[i].value))
    }

    fn guest_paced_rate(&self) -> Option<u32> {
        if self.def.key != "frame_rate" {
            return None;
        }
        match self.written().or(self.title)? {
            20.0 | 120.0 => None,
            1000.0 if self.env.is_none() => None,
            v if (1.0..1000.0).contains(&v) => Some(v.round() as u32),
            _ => None,
        }
    }

    fn take_queued(&mut self, set_rate: impl FnOnce(Option<f64>, bool)) -> Option<Pick> {
        let pick = self.queued.take()?;
        self.running = pick;
        if self.def.key == "frame_rate" {
            set_rate(self.written(), self.env.is_some());
        }
        Some(pick)
    }

    fn apply_clock_cap(&self) {
        if self.def.key == "frame_rate" {
            kelvaroq_gpu::submission::frame::set_rate(self.written(), self.env.is_some());
        }
    }

    fn when(&self, live: bool) -> TakesEffect {
        match self.def.when {
            TakesEffect::Now | TakesEffect::Reset if !live && self.def.target.writes_guest_block() => {
                TakesEffect::Start("no hook of the condition of the settings manager's update")
            }
            TakesEffect::Now | TakesEffect::Reset if self.def.target.writes_guest_block() && rt_held(self.def.key) => {
                TakesEffect::Start("the title's ray-tracing settings change at a start")
            }
            TakesEffect::Now | TakesEffect::Reset if quality_held(self.def.key) => {
                TakesEffect::Start(
                    "lighting and its dependent resources are created together at startup",
                )
            }
            TakesEffect::Reset
                if matches!(self.def.target, Target::Upscaler | Target::UpscalerScale | Target::RenderScale)
                    && !kelvaroq_gpu::presentation::upscale::dlss::live() =>
            {
                TakesEffect::Start("neither DLSS nor FSR is there, or no hook of the title's frame reset")
            }
            _ if matches!(self.def.target, Target::FrameGeneration | Target::FrameGenerator)
                && kelvaroq_gpu::presentation::upscale::dlss::native_at_start() =>
            {
                TakesEffect::Start("the upscaler was off at the start: frame generation then runs with DLSS Quality, set up at the start")
            }
            _ if self.def.target == Target::FrameGenerator
                && self.wanted.is_some_and(|k| self.def.choices[k].text == "xess")
                    != kelvaroq_gpu::presentation::framegen::xefg::asked() =>
            {
                TakesEffect::Start("XeSS frame generation owns the swap chain from the start")
            }
            w => w,
        }
    }

    fn text(&self, pick: Pick) -> String {
        match pick {
            Some(i) => self.def.choices[i].text.to_owned(),
            None if let Some(ours) = self.def.target.describe_engine_default() => format!("default ({ours})"),
            None => match self.title {
                Some(v) => format!("title ({})", self.number(v)),
                None => "title".to_owned(),
            },
        }
    }

    fn number(&self, v: f64) -> String {
        choice_text(self.def, v)
    }
}

fn choice_text(def: &PlayerOption, v: f64) -> String {
    if let Some(c) = def.choices.iter().find(|c| (c.value - v).abs() < 1e-4) {
        return c.text.to_owned();
    }
    if let Target::OutputSize { .. } = def.target {
        let (w, h) = unpack_size(v);
        return format!("{w}x{h}");
    }
    let t = format!("{v:.3}");
    t.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn percent(part: Option<f64>) -> String {
    format!("{}%", (part.unwrap_or(1.0) * 100.0).round() as u32)
}

struct TitleOwn {
    console: &'static str,
    values: Vec<(&'static str, String)>,
}

static TITLE_OWN: std::sync::OnceLock<TitleOwn> = std::sync::OnceLock::new();

fn title_own() -> serde_json::Value {
    title_own_of(TITLE_OWN.get())
}

fn title_own_of(own: Option<&TitleOwn>) -> serde_json::Value {
    let Some(own) = own else { return serde_json::Value::Null };
    let values: serde_json::Map<String, serde_json::Value> =
        own.values.iter().map(|(key, text)| ((*key).to_owned(), serde_json::Value::from(text.as_str()))).collect();
    serde_json::json!({ "console": own.console, "values": values })
}

struct State {
    opts: Vec<Opt>,
    menu: menu::Menu,
    manager: Option<&'static GuestSettingsManager>,
    live: bool,
    applied: bool,
    lod_put: Option<u32>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static QUEUED: AtomicBool = AtomicBool::new(false);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn parse(s: &PlayerOption, value: &str) -> Option<Pick> {
    parse_with(s, value, frame_rate_20_offered())
}

fn parse_with(s: &PlayerOption, value: &str, offered: bool) -> Option<Pick> {
    if value.eq_ignore_ascii_case("default") {
        return Some(None);
    }
    let kept = |i: &usize| !withdrawn(s, s.choices[*i].value, offered);
    if let Some(i) = s
        .choices
        .iter()
        .position(|c| c.text.eq_ignore_ascii_case(value))
        .filter(kept)
    {
        return Some(Some(i));
    }
    let n = value.parse::<f64>().ok()?;
    s.choices
        .iter()
        .position(|c| (c.value - n).abs() < 1e-4)
        .filter(kept)
        .map(Some)
}

fn env(s: &PlayerOption) -> Option<(String, f64)> {
    let var = s.env?;
    let text = std::env::var(var).ok()?;
    let value = match s.target {
        Target::UpscalerScale => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| (0.33..=1.0).contains(v)),
        Target::RenderScale => s.choices.iter().find(|c| c.text == text.trim()).map(|c| c.value),
        Target::Field { kind: Kind::Bool, .. } if s.key == "motion_blur" => {
            effects::motion_blur_value(&text)
        }
        Target::Field { .. } => text
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|r| (1..=1000).contains(r) && !withdrawn(s, f64::from(*r), frame_rate_20_offered()))
            .map(f64::from),
        Target::Upscaler | Target::FrameGenerator => match text.trim() {
            "0" if s.target == Target::Upscaler => Some(0.0),
            "1" => Some(1.0),
            "2" => Some(2.0),
            "3" => Some(3.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        Target::Sharpening => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (0.0..=1.0).contains(v)),
        },
        Target::Reflex => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value),
        Target::FrameGeneration => match text.trim() {
            "0" => Some(0.0),
            "1" | "2" => Some(1.0),
            "3" => Some(2.0),
            "4" => Some(3.0),
            "5" => Some(4.0),
            "6" => Some(5.0),
            "8" => Some(7.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        Target::OutputSize { .. } => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value),
        Target::TextureDetail => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            "2" => Some(2.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        Target::DrawDistance | Target::CrowdDensity | Target::TrafficDensity => {
            let t = text.trim();
            let percent = t.strip_suffix('%').unwrap_or(t).trim().parse::<u32>().ok();
            s.choices.iter().find(|c| percent == Some((c.value * 100.0).round() as u32)).map(|c| c.value)
        }
    };
    match value {
        Some(v) => Some((text.trim().to_owned(), v)),
        None => {
            tracing::warn!("settings: {var}={text} is not a value this option takes, not used");
            None
        }
    }
}

fn ours(target: Target, value: Option<f64>) {
    use kelvaroq_gpu::presentation::reflex::{self, Mode};
    match target {
        Target::Reflex => reflex::set(match value {
            Some(0.0) => Mode::Off,
            Some(2.0) => Mode::Boost,
            _ => Mode::On,
        }),
        Target::FrameGeneration => {
            kelvaroq_gpu::presentation::framegen::dlssfg::ask(value.unwrap_or(0.0) as u32);
        }
        Target::Upscaler => kelvaroq_gpu::presentation::upscale::dlss::ask_upscaler(value.map(|v| v as u32)),
        Target::UpscalerScale => kelvaroq_gpu::presentation::upscale::dlss::ask_scale(value.unwrap_or(0.5)),
        Target::RenderScale => kelvaroq_gpu::presentation::upscale::dlss::ask_custom(value.unwrap_or(0.75)),
        Target::Sharpening => kelvaroq_gpu::presentation::upscale::sharpen::ask(value.unwrap_or(0.0)),
        Target::FrameGenerator if value == Some(3.0) => kelvaroq_gpu::presentation::framegen::xefg::choose_at_start(true),
        Target::FrameGenerator => {
            kelvaroq_gpu::presentation::framegen::xefg::choose_at_start(false);
            kelvaroq_gpu::presentation::framegen::dlssfg::ask_generator(value.map(|v| v as u32));
        }
        Target::TextureDetail => kelvaroq_gpu::memory::card_budget::ask_texture_detail(value.map(|v| v as u32)),
        Target::CrowdDensity => crate::population::set(crate::population::Group::Crowd, value),
        Target::TrafficDensity => crate::population::set(crate::population::Group::Traffic, value),
        Target::DrawDistance | Target::Field { .. } | Target::OutputSize { .. } => {}
    }
}

fn ours_status(target: Target) -> String {
    match target {
        Target::Reflex => kelvaroq_gpu::presentation::reflex::status(),
        Target::FrameGeneration => kelvaroq_gpu::presentation::framegen::dlssfg::status(),
        Target::Upscaler | Target::UpscalerScale | Target::RenderScale => kelvaroq_gpu::presentation::upscale::dlss::status(),
        Target::Sharpening => kelvaroq_gpu::presentation::upscale::sharpen::status(),
        Target::FrameGenerator => kelvaroq_gpu::presentation::framegen::dlssfg::status(),
        Target::TextureDetail => kelvaroq_gpu::memory::card_budget::texture_drop_status(),
        Target::DrawDistance
        | Target::CrowdDensity
        | Target::TrafficDensity
        | Target::Field { .. }
        | Target::OutputSize { .. } => String::new(),
    }
}

fn save(path: &Path, text: &str) -> std::io::Result<()> {
    let new = path.with_extension("ini.new");
    std::fs::write(&new, text)?;
    editor::rename_over(&new, path)
}

pub fn write_capabilities() {
    capabilities::write_now();
}

pub fn capabilities_path() -> PathBuf {
    capabilities::path()
}

pub fn watch_driver_cache(into: Option<PathBuf>, precompile: bool) {
    driver_cache::start(into, precompile);
}

pub fn driver_cache_last_check() {
    driver_cache::finish();
}

pub fn load(path: PathBuf) {
    quality_change::start();
    tracing::info!(
        "overlay KELVAROQ_F9_SIMPLE_CLOSE={} KELVAROQ_F9_BAND={}",
        u8::from(profile_text::simple_close_enabled()),
        u8::from(profile_text::band_enabled()),
    );
    let text = match std::fs::read(&path) {
        Ok(bytes) => {
            let (text, replaced) = file::decode(&bytes);
            if replaced {
                tracing::warn!(
                    "settings: {} holds bytes that are not text (a code page's letters): read with them replaced",
                    path.display()
                );
            }
            text
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let text = file::default_text();
            match save(&path, &text) {
                Ok(()) => println!(
                    "settings       {} written with its defaults",
                    path.display()
                ),
                Err(e) => tracing::warn!(
                    "settings: {} not written ({e}), the defaults are used",
                    path.display()
                ),
            }
            text
        }
        Err(e) => {
            tracing::warn!(
                "settings: {} not read ({e}), the defaults are used",
                path.display()
            );
            String::new()
        }
    };
    let file = file::File::parse(&text);
    let mut opts: Vec<Opt> = PLAYER_OPTIONS
        .iter()
        .map(|def| Opt {
            def,
            wanted: if def.key == "frame_rate" { parse(def, "unlocked").flatten() } else { None },
            running: None,
            queued: None,
            title: None,
            env: env(def),
        })
        .collect();
    for line in file.strays() {
        tracing::warn!(
            "settings: {} line {line}: not a `key = value` line, ignored",
            path.display()
        );
    }
    for e in file.entries() {
        let Some(o) = opts.iter_mut().find(|o| o.def.key == e.key) else {
            tracing::warn!(
                "settings: {} line {}: unknown key `{}`, ignored",
                path.display(),
                e.line,
                e.key
            );
            continue;
        };
        match parse(o.def, e.value) {
            Some(pick) => o.wanted = pick,
            None => tracing::warn!(
                "settings: {} line {}: `{}` is not a value of {} ({}), ignored",
                path.display(),
                e.line,
                e.value,
                e.key,
                file::values(o.def)
            ),
        }
    }
    graphics::load(&mut opts);
    for o in &mut opts {
        o.running = o.wanted;
        o.apply_clock_cap();
        ours(o.def.target, o.written());
    }
    let set: Vec<String> = opts
        .iter()
        .filter(|o| o.wanted.is_some())
        .map(|o| format!("{}={}", o.def.key, o.text(o.wanted)))
        .collect();
    let fixed: Vec<String> = opts
        .iter()
        .filter_map(|o| {
            o.env
                .as_ref()
                .map(|(t, _)| format!("{}={t} ({})", o.def.key, o.def.env.unwrap_or_default()))
        })
        .collect();
    println!(
        "settings       {}: {}{}",
        path.display(),
        if set.is_empty() {
            "every option at default (the title's own values)".to_owned()
        } else {
            format!(
                "{} of {} options set: {}",
                set.len(),
                opts.len(),
                set.join(", ")
            )
        },
        if fixed.is_empty() {
            String::new()
        } else {
            format!("; fixed by the environment: {}", fixed.join(", "))
        }
    );
    for o in opts.iter().filter(|o| matches!(o.def.target, Target::OutputSize { .. })) {
        let given = match (&o.env, o.running) {
            (Some((_, v)), _) => format!("{} from {}", o.number(*v), o.def.env.unwrap_or_default()),
            (None, Some(i)) => format!("{} from {}", o.def.choices[i].text, path.display()),
            (None, None) => match screen_fit(o) {
                Some((v, [w, h])) => format!(
                    "none chosen: {} where the title starts with it, the screen's ({w}x{h}), else the title's own",
                    o.number(v)
                ),
                None => "the title's own, its saved setting".to_owned(),
            },
        };
        println!("resolution     the title's output size this run: {given}");
    }
    *state() = Some(State {
        opts,
        menu: menu::Menu::new(),
        manager: None,
        live: false,
        applied: false,
        lod_put: None,
    });
    crate::modules::online::xstore::dlc_at_start();
    capabilities::start();
    notice::start();
}

pub fn hooked(manager: &'static GuestSettingsManager, live: bool) {
    if let Some(s) = state().as_mut() {
        s.manager = Some(manager);
        s.live = live;
    }
    #[cfg(feature = "diagnostics")]
    if live {
        let _ = count::TABLE.set(manager);
        kelvaroq_gpu::on_report(count::report);
    }
}

pub fn world_lod_at(address: usize) {
    world_lod::at(address);
}

const LOD_SCALE: &str = "lod_scale";

fn draw_part(opts: &[Opt]) -> Option<f64> {
    opts.iter().find(|o| o.def.target == Target::DrawDistance)?.written()
}

fn draw_distance_live(s: &State) -> bool {
    s.live && world_lod::known()
}

fn draw_distance_changed(s: &mut State) {
    if !draw_distance_live(s) {
        return;
    }
    if let Some(o) = s.opts.iter_mut().find(|o| o.def.key == LOD_SCALE)
        && o.queued.is_none()
    {
        o.queued = Some(o.running);
        QUEUED.store(true, Ordering::Release);
    }
}

#[cfg(feature = "diagnostics")]
mod count {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use kelvaroq_game::hooks::GuestSettingsManager;

    pub(super) static TABLE: OnceLock<&'static GuestSettingsManager> = OnceLock::new();
    static CALLS: AtomicU64 = AtomicU64::new(0);
    static ASKED: AtomicU64 = AtomicU64::new(0);
    static PENDING: AtomicU64 = AtomicU64::new(0);
    static RESTART: AtomicU64 = AtomicU64::new(0);
    static WAITING: AtomicU64 = AtomicU64::new(0);
    static HELD: AtomicU64 = AtomicU64::new(0);
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    static UNCHANGED: AtomicU64 = AtomicU64::new(0);

    /// # Safety
    /// As [`super::updating`].
    pub(super) unsafe fn entered(manager: usize) {
        CALLS.fetch_add(1, Relaxed);
        let Some(m) = TABLE.get() else { return };
        let (pending, restart) = unsafe {
            (
                ((manager + m.pending_flag_at) as *const u8).read() != 0,
                ((manager + m.restart_flag_at) as *const u8).read() != 0,
            )
        };
        PENDING.fetch_add(u64::from(pending), Relaxed);
        RESTART.fetch_add(u64::from(restart), Relaxed);
    }

    pub(super) fn asked() {
        ASKED.fetch_add(1, Relaxed);
    }

    pub(super) fn waiting() {
        WAITING.fetch_add(1, Relaxed);
    }

    pub(super) fn held() {
        HELD.fetch_add(1, Relaxed);
    }

    pub(super) fn given(changed: bool) {
        GIVEN.fetch_add(1, Relaxed);
        UNCHANGED.fetch_add(u64::from(!changed), Relaxed);
    }

    pub(super) fn report() {
        let take = |c: &AtomicU64| c.swap(0, Relaxed);
        let (calls, asked) = (take(&CALLS), take(&ASKED));
        let (pending, restart) = (take(&PENDING), take(&RESTART));
        let (waiting, held) = (take(&WAITING), take(&HELD));
        let (given, unchanged) = (take(&GIVEN), take(&UNCHANGED));
        let queued = super::QUEUED.load(Relaxed);
        if calls == 0 && given == 0 && !queued {
            return;
        }
        tracing::debug!(
            "settings manager's update since the last report: {calls} calls, at entry the pending flag set in \
             {pending} and the restart flag in {restart}; its condition asked {asked} times, {waiting} with a \
             change of ours waiting, {held} of them held by a flag; {given} sets given ({unchanged} taken as no \
             change); a change of ours waiting now: {}",
            if queued { "yes" } else { "no" }
        );
    }
}

unsafe fn read(block: *const u8, at: usize, kind: Kind) -> f64 {
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => f64::from(p.read()),
            Kind::U32 => f64::from(p.cast::<u32>().read_unaligned()),
            Kind::I32 => f64::from(p.cast::<i32>().read_unaligned()),
            Kind::F32 => f64::from(p.cast::<f32>().read_unaligned()),
        }
    }
}

unsafe fn write(block: *mut u8, at: usize, kind: Kind, v: f64) {
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => p.write(u8::from(v != 0.0)),
            Kind::U32 => p.cast::<u32>().write_unaligned(v as u32),
            Kind::I32 => p.cast::<i32>().write_unaligned(v as i32),
            Kind::F32 => p.cast::<f32>().write_unaligned(v as f32),
        }
    }
}

unsafe fn get(block: *const u8, target: Target) -> Option<f64> {
    unsafe {
        match target {
            Target::Field { at, kind } => Some(read(block, at, kind)),
            Target::OutputSize { width_at, height_at } => Some(pack_size(
                read(block, width_at, Kind::U32) as u32,
                read(block, height_at, Kind::U32) as u32,
            )),
            Target::UpscalerScale
            | Target::RenderScale
            | Target::Reflex
            | Target::Upscaler
            | Target::Sharpening
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::DrawDistance
            | Target::CrowdDensity
            | Target::TrafficDensity => None,
        }
    }
}

pub(crate) fn held_for_upscaler(def: &PlayerOption, v: f64) -> f64 {
    use kelvaroq_gpu::presentation::upscale::{dlss, reset};
    if def.key != "taa" {
        return v;
    }
    temporal_aa(v, reset::title_aa_guard(), || dlss::answers() || dlss::title_aa_asked_now())
}

fn temporal_aa(value: f64, guarded: bool, required: impl FnOnce() -> bool) -> f64 {
    if (guarded && value == 2.0) || (value == 0.0 && (guarded || required())) {
        1.0
    } else {
        value
    }
}

fn tell_scale(def: &PlayerOption, v: f64) {
    if def.key != "scaling_mode" {
        return;
    }
    if let Some(ratio) = def.choices.iter().find(|c| c.value == v).and_then(|c| ratio_of(c.text)) {
        kelvaroq_gpu::presentation::upscale::dlss::set_title_scale(ratio);
    }
}

fn ratio_of(text: &str) -> Option<f32> {
    let (a, b) = text.split_once('/')?;
    let (a, b) = (a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?);
    (b > 0.0).then_some(a / b)
}

unsafe fn put(block: *mut u8, target: Target, v: f64) {
    unsafe {
        match target {
            Target::Field { at, kind } => write(block, at, kind, v),
            Target::OutputSize { width_at, height_at } => {
                let (w, h) = unpack_size(v);
                write(block, width_at, Kind::U32, f64::from(w));
                write(block, height_at, Kind::U32, f64::from(h));
            }
            Target::UpscalerScale
            | Target::RenderScale
            | Target::Reflex
            | Target::Upscaler
            | Target::Sharpening
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::DrawDistance
            | Target::CrowdDensity
            | Target::TrafficDensity => {}
        }
    }
}

const RT_SHADOWS: [&str; 4] = ["rt_directional_shadows", "rt_local_shadows", "rt_lod_light_shadows", "rt_dynamic_shadows"];

const RT_STRUCTURES: &str = "bvh_quality";

fn rt_shadows_follow_host() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("KELVAROQ_RT_OFF_TITLE_SHADOWS").is_ok_and(|v| v.trim() == "0"))
}

fn rt_held(key: &str) -> bool {
    static LIVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let live = *LIVE.get_or_init(|| std::env::var("KELVAROQ_TITLE_RT_LIVE").is_ok_and(|v| v.trim() == "1"));
    !live && is_rt_setting(key)
}

fn quality_held(key: &str) -> bool {
    static HOLD: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var("KELVAROQ_DEFER_QUALITY")
            .ok()
            .is_none_or(|v| v.trim() != "0")
    });
    *HOLD
        && matches!(
            key,
            "global_illumination_quality"
                | "lighting_quality"
                | "mirror_quality"
                | "particle_quality"
                | "subsurface_scatter_quality"
                | "tessellation"
                | "volumetrics_quality"
                | "volumetrics_lighting_quality"
                | "water_quality"
                | "water_lighting_quality"
                | "water_simulation_quality"
                | "water_surface_wave_sim_quality"
                | "water_tessellation_quality"
        )
}

fn is_rt_setting(key: &str) -> bool {
    key.starts_with("rt_") || matches!(key, "reflection_quality" | "bvh_quality")
}

fn unlisted_output(def: &PlayerOption, was: f64) -> Option<f64> {
    if !matches!(def.target, Target::OutputSize { .. }) || def.choices.iter().any(|c| (c.value - was).abs() < 0.5) {
        return None;
    }
    let (w, h) = unpack_size(was);
    if w < 1280 || h < 720 {
        return None;
    }
    let own = console_output();
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        let (ow, oh) = unpack_size(own);
        println!(
            "resolution     the title's saved output size {w}x{h} is none of its modes (left by the display aspect \"screen\"): {ow}x{oh}, the console's own"
        );
    }
    Some(own)
}

fn unheld_output(def: &PlayerOption, was: f64) -> Option<f64> {
    if !matches!(def.target, Target::OutputSize { .. })
        || !def.choices.iter().any(|c| (c.value - was).abs() < 0.5)
        || output_held(was)
    {
        return None;
    }
    let held = pool_output();
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        let ((w, h), (hw, hh)) = (unpack_size(was), unpack_size(held));
        println!(
            "resolution     the title's saved output size {w}x{h} is not the one its UI targets' pool holds this run: \
             {hw}x{hh}, given instead"
        );
    }
    Some(held)
}

fn console_output() -> f64 {
    let [w, h] = kelvaroq_game::output::console_output(series_s());
    pack_size(w, h)
}

fn series_s() -> bool {
    kelvaroq_gpu::device::console::current() == kelvaroq_gpu::device::console::Console::SeriesS
}

fn pool_output() -> f64 {
    match kelvaroq_gpu::presentation::display::title_output() {
        Some([w, h]) => pack_size(w, h),
        None => console_output(),
    }
}

fn output_held(v: f64) -> bool {
    (v - pool_output()).abs() < 0.5
}

static SIZABLE: AtomicBool = AtomicBool::new(false);

pub fn pool_sizable(yes: bool) {
    SIZABLE.store(yes, Ordering::Relaxed);
}

pub(crate) fn pool_can_be_sized() -> bool {
    SIZABLE.load(Ordering::Relaxed)
}

fn output_starts(v: f64) -> bool {
    let (w, h) = unpack_size(v);
    (v - console_output()).abs() < 0.5
        || (SIZABLE.load(Ordering::Relaxed)
            && kelvaroq_game::output::plan_ui_pool(series_s(), [w, h]).is_some_and(|l| l.starts()))
}

pub fn chosen_output() -> Option<[u32; 2]> {
    use kelvaroq_gpu::presentation::display;
    if display::chosen_size().is_some()
        && let display::Output::Listed(bounds) = display::output_for(display::shape())
    {
        let [w, h] = kelvaroq_game::output::listed_inside(bounds);
        return output_starts(pack_size(w, h)).then_some([w, h]);
    }
    let guard = state();
    let o = guard.as_ref()?.opts.iter().find(|o| matches!(o.def.target, Target::OutputSize { .. }))?;
    let (v, fitted) = match o.written() {
        Some(v) => (v, None),
        None => {
            let (v, screen) = screen_fit(o)?;
            (v, Some(screen))
        }
    };
    if (v - console_output()).abs() < 0.5 || !output_starts(v) {
        return None;
    }
    let (w, h) = unpack_size(v);
    if let Some([sw, sh]) = fitted {
        println!(
            "resolution     no resolution chosen: the title's output is {w}x{h}, the largest of its sizes within the \
             screen ({sw}x{sh}), as the console gives it on a television of that size, not its own {} \
             (KELVAROQ_OUTPUT_FIT=0: the title's own)",
            choice_text(o.def, console_output())
        );
    }
    Some([w, h])
}

fn offer_frame_20(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub(crate) fn frame_rate_20_offered() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| offer_frame_20(std::env::var("KELVAROQ_FRAME_RATE_20").ok().as_deref()))
}

pub(crate) fn withdrawn(def: &PlayerOption, value: f64, offered: bool) -> bool {
    !offered && def.key == "frame_rate" && (value - 20.0).abs() < 1e-4
}

fn output_fit_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !matches!(std::env::var("KELVAROQ_OUTPUT_FIT").as_deref().map(str::trim), Ok("0")))
}

fn screen_fit(o: &Opt) -> Option<(f64, [u32; 2])> {
    if o.env.is_some() || o.running.is_some() || !output_fit_on() {
        return None;
    }
    let screen = kelvaroq_gpu::presentation::display::screen_size()?;
    let [w, h] = fit_under_own(series_s(), screen)?;
    Some((pack_size(w, h), screen))
}

fn fit_under_own(series_s: bool, screen: [u32; 2]) -> Option<[u32; 2]> {
    let own = kelvaroq_game::output::console_output(series_s);
    let [w, h] = kelvaroq_game::output::recommended(series_s, screen);
    (u64::from(w) * u64::from(h) < u64::from(own[0]) * u64::from(own[1])).then_some([w, h])
}

fn screen_given() -> bool {
    if kelvaroq_gpu::presentation::display::chosen_size().is_some() {
        return true;
    }
    !PLAYER_OPTIONS
        .iter()
        .filter(|s| matches!(s.target, Target::OutputSize { .. }))
        .flat_map(|s| s.choices)
        .any(|c| output_held(c.value))
}

fn pool_held(o: &Opt, v: f64) -> f64 {
    let held = pool_output();
    if !matches!(o.def.target, Target::OutputSize { .. }) || output_held(v) {
        return v;
    }
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        println!(
            "resolution     {} is not an output the title starts with on {}: its UI targets' pool holds two of {} \
             (the title stops at its check when another size leaves more than 2 MiB of it, title+0x247AF2D); \
             {}, given instead, the window scales the picture to the screen",
            o.number(v),
            kelvaroq_gpu::device::console::current().name(),
            o.number(held),
            o.number(held),
        );
    }
    held
}

unsafe fn legacy_ui(block: *mut u8, first: bool) {
    let (w, h) = unpack_size(pool_output());
    let stage = kelvaroq_gpu::presentation::display::title_stage();
    let legacy = stage.is_some() || kelvaroq_game::output::legacy_ui(series_s(), [w, h]);
    let [lw, lh] = stage.unwrap_or(kelvaroq_game::output::LEGACY_UI_SIZE);
    unsafe {
        write(block, LEGACY_UI_AT, Kind::Bool, f64::from(u8::from(legacy)));
        if legacy {
            write(block, LEGACY_UI_SIZE_AT, Kind::U32, f64::from(lw));
            write(block, LEGACY_UI_SIZE_AT + 4, Kind::U32, f64::from(lh));
        }
    }
    if first && legacy && (!series_s() || stage.is_some()) {
        if kelvaroq_gpu::presentation::display::interface_centred() {
            println!(
                "resolution     the title's interface laid out at {lw}x{lh}, the console's, and centred at its shape over \
                 its {w}x{h} output (the legacy UI flag, as Series S's preset has it; KELVAROQ_WIDE_UI=edges: the \
                 screen's edges)"
            );
        } else {
            println!(
                "resolution     the title's interface laid out at {lw}x{lh} and scaled onto its {w}x{h} output (the legacy \
                 UI flag, as Series S's preset has it)"
            );
        }
    }
}

/// # Safety
/// `block` must be the title's settings block, [`SETTINGS_BLOCK_LEN`] bytes,
/// writable, and not read by another thread meanwhile.
pub unsafe fn applying(block: *mut u8) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let first = !s.applied;
    s.applied = true;
    let lod_put = s.lod_put;
    let mut ours = Vec::new();
    let mut own = Vec::new();
    for o in &mut s.opts {
        let Some(was) = (unsafe { get(block, o.def.target) }) else {
            continue;
        };
        if first {
            own.push((o.def.key, o.number(was)));
        }
        o.apply_clock_cap();
        let screen = match o.def.target {
            Target::OutputSize { .. } => kelvaroq_gpu::presentation::display::title_output().map(|[w, h]| pack_size(w, h)),
            _ => None,
        };
        match screen
            .or_else(|| o.written())
            .or_else(|| unlisted_output(o.def, was))
            .or_else(|| unheld_output(o.def, was))
        {
            None if o.def.key == LOD_SCALE && lod_put == Some((was as f32).to_bits()) => {
                if let Some(own) = o.title {
                    unsafe { put(block, o.def.target, own) };
                }
            }
            None => {
                let was_console = ffx_gi::console_value(o.def, was, o.title);
                o.title = Some(was_console);
                tell_scale(o.def, was_console);
                let held = ffx_gi::settle(o.def, None, held_for_upscaler(o.def, was_console));
                if held != was {
                    if o.def.key == "taa" {
                        tracing::info!(requested = was, effective = held, "settings: title temporal AA");
                    }
                    unsafe { put(block, o.def.target, held) };
                }
            }
            Some(v) => {
                let v = held_for_upscaler(o.def, pool_held(o, v));
                let v = ffx_gi::settle(o.def, Some(v), v);
                tell_scale(o.def, v);
                if first {
                    o.title = Some(was);
                }
                unsafe { put(block, o.def.target, v) };
                if first {
                    ours.push(format!(
                        "{} {} (the title's {})",
                        o.def.key,
                        o.number(v),
                        o.number(was)
                    ));
                }
                if o.def.env == Some("KELVAROQ_FRAME_RATE") && o.env.is_some() && was != v {
                    println!(
                        "frame rate     the title's settings held a cap of {was} frames a second: made {v} (KELVAROQ_FRAME_RATE)"
                    );
                }
            }
        }
    }
    quality_change::applied(&s.opts, first, |target| unsafe { get(block, target) });
    if first {
        let console = if series_s() { "series-s" } else { "series-x" };
        let _ = TITLE_OWN.set(TitleOwn { console, values: own });
    }
    let part = draw_part(&s.opts);
    let given = s.opts.iter().find(|o| o.def.key == LOD_SCALE).and_then(|o| {
        let v = world_lod::scaled(o.value()?, part)?;
        unsafe { put(block, o.def.target, v) };
        if first {
            ours.push(format!("lod_scale {} (draw distance {}, the title's {})", o.number(v), percent(part), o.number(o.value()?)));
        }
        Some(v)
    });
    s.lod_put = given.map(|v| (v as f32).to_bits());
    world_lod::hold(given);
    unsafe { legacy_ui(block, first) };
    if rt_shadows_follow_host() && kelvaroq_gpu::raytracing::structures::title_shadows_off() {
        let mut off = Vec::new();
        for key in RT_SHADOWS {
            let Some(o) = s.opts.iter().find(|o| o.def.key == key) else { continue };
            if o.written().is_some() {
                continue;
            }
            unsafe { put(block, o.def.target, 0.0) };
            off.push(key);
        }
        if first && !off.is_empty() {
            ours.push(format!("{} 0 (host ray tracing off)", off.join(", ")));
        }
    }
    if kelvaroq_gpu::raytracing::structures::title_structures_unused()
        && let Some(o) = s.opts.iter().find(|o| o.def.key == RT_STRUCTURES)
        && o.written().is_none()
    {
        unsafe { put(block, o.def.target, 0.0) };
        if first {
            ours.push(format!("{RT_STRUCTURES} 0 (host ray tracing off, nothing builds the structures)"));
        }
    }
    if first {
        println!(
            "settings       the title's first settings apply: {}",
            if ours.is_empty() {
                "nothing of ours in it".to_owned()
            } else {
                format!("ours put in: {}", ours.join(", "))
            }
        );
    }
}

/// # Safety
/// `manager` must be the title's settings manager.
#[cfg(feature = "diagnostics")]
pub unsafe fn updating(manager: usize) {
    unsafe { count::entered(manager) };
}

/// # Safety
/// `manager` must be the title's settings manager, at the entry of its
/// update's condition.
pub unsafe fn asking(manager: usize) {
    #[cfg(feature = "diagnostics")]
    count::asked();
    world_lod::keep();
    if !QUEUED.load(Ordering::Acquire) {
        return;
    }
    #[cfg(feature = "diagnostics")]
    count::waiting();
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let Some(m) = s.manager else { return };
    let busy = unsafe {
        ((manager + m.pending_flag_at) as *const u8).read() != 0
            || ((manager + m.restart_flag_at) as *const u8).read() != 0
    };
    if busy {
        quality_change::busy(&s.opts);
        #[cfg(feature = "diagnostics")]
        count::held();
        return;
    }
    let mut copy = vec![0u128; SETTINGS_BLOCK_LEN.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    unsafe {
        std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, SETTINGS_BLOCK_LEN)
    };
    let mut given = Vec::new();
    let part = draw_part(&s.opts);
    let mut lod_given = None;
    let mut rate_given = None;
    let mut quality = quality_change::Batch::default();
    for o in &mut s.opts {
        let Some(pick) = o.take_queued(kelvaroq_gpu::submission::frame::set_rate) else {
            continue;
        };
        if o.def.key == "frame_rate" {
            rate_given = Some(o.guest_paced_rate());
        }
        if o.def.target.writes_guest_block()
            && let Some(v) = pick.map(|i| o.def.choices[i].value).or(o.title)
        {
            let v = if o.def.key == LOD_SCALE {
                let scaled = world_lod::scaled(v, part);
                lod_given = Some(scaled);
                scaled.unwrap_or(v)
            } else {
                v
            };
            if o.def.key == "taa" && kelvaroq_gpu::presentation::upscale::reset::title_aa_guard() {
                tracing::info!(
                    requested = v,
                    effective = held_for_upscaler(o.def, v),
                    "settings: title temporal AA"
                );
                continue;
            }
            let v = held_for_upscaler(o.def, v);
            unsafe { put(block, o.def.target, v) };
            quality.include(o);
            tell_scale(o.def, v);
            given.push(format!("{}={}", o.def.key, o.number(v)));
        }
    }
    if let Some(o) = s.opts.iter().find(|o| o.def.key == "taa" && o.def.target.writes_guest_block())
        && let Some(requested) = o.value()
    {
        let effective = held_for_upscaler(o.def, requested);
        let current = unsafe { get(block, o.def.target) };
        let guarded = kelvaroq_gpu::presentation::upscale::reset::title_aa_guard();
        if (guarded && current != Some(effective)) || (!guarded && requested != effective) {
            unsafe { put(block, o.def.target, effective) };
            given.push(format!("taa={}", o.number(effective)));
        }
    }
    if let Some(o) = s.opts.iter().find(|o| o.def.key == ffx_gi::KEY && o.def.target.writes_guest_block())
        && o.written().is_none()
        && let Some(console) = o.title
    {
        let v = ffx_gi::settle(o.def, None, console);
        if unsafe { get(block, o.def.target) }.is_some_and(|now| now != v) {
            unsafe { put(block, o.def.target, v) };
            given.push(format!("{}={}", o.def.key, o.number(v)));
        }
    }
    if let Some(scaled) = lod_given {
        s.lod_put = scaled.map(|v| (v as f32).to_bits());
        world_lod::hold(scaled);
    }
    QUEUED.store(false, Ordering::Release);
    drop(guard);
    if given.is_empty() {
        return;
    }
    if let Some(rate) = rate_given {
        kelvaroq_gpu::submission::frame::live_rate(rate);
    }
    let changed = unsafe {
        let vtable = *(manager as *const usize);
        let set: extern "system" fn(usize, usize) -> u8 =
            std::mem::transmute(*((vtable + m.set_slot) as *const usize));
        set(manager, block as usize)
    };
    quality.submitted(changed & 1 != 0, |target| unsafe { get(block, target) });
    #[cfg(feature = "diagnostics")]
    count::given(changed & 1 != 0);
    println!(
        "settings       given at once to the title's settings manager ({}): {}{}",
        thread(),
        given.join(", "),
        if changed & 1 != 0 {
            ""
        } else {
            "; it took no change"
        }
    );
    drop(copy);
}

fn thread() -> String {
    let id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    format!("thread {id}")
}

#[test]
fn offer_frame_20_unless_disabled() {
    assert!(offer_frame_20(None));
    assert!(offer_frame_20(Some("1")));
    assert!(!offer_frame_20(Some(" 0 ")));
}
