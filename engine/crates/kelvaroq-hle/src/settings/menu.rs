// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod list;
pub(super) mod model;
mod reconstruction;
mod scale;
mod search;
mod staged;
use super::{
    Pick, QUEUED, State,
    bindings::{self, Capture, Outcome, Reserved},
    editor, lang, locale, padmap, profile,
    profile_text::{MouseSettings, PadEffectSettings, PromptStyle},
    quality_change::{self, Stage},
    state,
};
use kelvaroq_game::settings::TakesEffect;
use kelvaroq_gpu::overlay::{
    self,
    menu::{Held, Hit, Quit, Sheet, VISIBLE, Waiting},
};
use list::Open;
use model::{Item, SEARCH, TABS, tr};
use reconstruction::{detail, items};
use crate::modules::media;
use std::time::{Duration, Instant};

pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 16;
pub const BACK: u32 = 32;
pub const PREV_PAGE: u32 = 64;
pub const NEXT_PAGE: u32 = 128;
pub const TOGGLE: u32 = 256;
pub const DEFAULT: u32 = 512;
pub const CLEAR: u32 = 1024;
pub const FIRST: u32 = 2048;
pub const LAST: u32 = 4096;
pub const CLOSE: u32 = 8192;
pub(crate) const CYCLE: u32 = 16384;
pub(crate) const FIND: u32 = 32768;
pub(crate) const PANEL: u32 = 65536;
pub(crate) const PAD_BACK: u32 = 131072;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RailAt {
    page: usize,
    rail: bool,
    quit: Quit,
    relaunch: Quit,
    held: Held,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Page,
    Held,
    Relaunch,
    Quit,
}

impl RailAt {
    #[cfg(test)]
    fn on(page: usize) -> RailAt {
        RailAt { page, rail: true, quit: Quit::Off, relaunch: Quit::Off, held: Held::Off }
    }

    fn spot(&self) -> Spot {
        if self.quit != Quit::Off {
            Spot::Quit
        } else if self.relaunch != Quit::Off {
            Spot::Relaunch
        } else if self.held != Held::Off {
            Spot::Held
        } else {
            Spot::Page
        }
    }

    fn go(&mut self, spot: Spot) {
        self.quit = if spot == Spot::Quit { Quit::Focused } else { Quit::Off };
        self.relaunch = if spot == Spot::Relaunch { Quit::Focused } else { Quit::Off };
        self.held = if spot == Spot::Held { Held::Apply } else { Held::Off };
    }
}

fn foot(waiting: bool) -> &'static [Spot] {
    if waiting { &[Spot::Held, Spot::Relaunch, Spot::Quit] } else { &[Spot::Relaunch, Spot::Quit] }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RailDone {
    Taken,
    Close,
    Quit,
    Relaunch,
    Apply,
    Cancel,
    List,
}

fn rail_action(r: &mut RailAt, act: u32, pages: usize, waiting: bool) -> RailDone {
    if act & CLOSE != 0 {
        return RailDone::Close;
    }
    if !waiting && r.held != Held::Off {
        r.go(Spot::Relaunch);
    }
    let spot = r.spot();
    if act & BACK != 0 {
        if matches!(r.quit, Quit::Asking { .. }) {
            r.quit = Quit::Focused;
        } else if matches!(r.relaunch, Quit::Asking { .. }) {
            r.relaunch = Quit::Focused;
        } else if r.rail && spot != Spot::Quit && act & PAD_BACK != 0 {
            r.go(Spot::Quit);
        } else if r.rail {
            return RailDone::Close;
        } else {
            r.rail = true;
        }
        return RailDone::Taken;
    }
    let p = r.page as i32;
    let dir = if act & (UP | LEFT | PREV_PAGE) != 0 { -1 } else { 1 };
    let moves = act & (UP | DOWN | PREV_PAGE | NEXT_PAGE) != 0;
    if spot != Spot::Page {
        let sideways = act & (LEFT | RIGHT) != 0 && !moves;
        match spot {
            Spot::Held if sideways => {
                r.held = if r.held == Held::Apply { Held::Cancel } else { Held::Apply };
                return RailDone::Taken;
            }
            Spot::Held if act & CONFIRM != 0 => {
                return if r.held == Held::Cancel { RailDone::Cancel } else { RailDone::Apply };
            }
            Spot::Relaunch | Spot::Quit => {
                let state = if spot == Spot::Quit { r.quit } else { r.relaunch };
                let next = match state {
                    Quit::Asking { yes } if sideways => Some(Quit::Asking { yes: !yes }),
                    Quit::Asking { yes: true } if act & CONFIRM != 0 => {
                        return if spot == Spot::Quit { RailDone::Quit } else { RailDone::Relaunch };
                    }
                    Quit::Asking { yes: false } if act & CONFIRM != 0 => Some(Quit::Focused),
                    Quit::Focused if act & CONFIRM != 0 => Some(Quit::Asking { yes: false }),
                    _ => None,
                };
                if let Some(next) = next {
                    if spot == Spot::Quit {
                        r.quit = next;
                    } else {
                        r.relaunch = next;
                    }
                    return RailDone::Taken;
                }
            }
            _ => {}
        }
        if moves {
            if act & (PREV_PAGE | NEXT_PAGE) != 0 {
                r.go(Spot::Page);
                r.page = (p + dir).rem_euclid(pages as i32) as usize;
            } else {
                let order = foot(waiting);
                let at = order.iter().position(|&o| o == spot).unwrap_or(0) as i32 + dir;
                if at < 0 {
                    r.go(Spot::Page);
                    r.page = pages - 1;
                } else if at as usize >= order.len() {
                    r.go(Spot::Page);
                    r.page = 0;
                } else {
                    r.go(order[at as usize]);
                }
            }
        }
        return RailDone::Taken;
    }
    if r.rail && act & (UP | DOWN) != 0 && act & (PREV_PAGE | NEXT_PAGE) == 0 {
        let next = p + dir;
        if next < 0 {
            r.go(Spot::Quit);
        } else if next >= pages as i32 {
            r.go(foot(waiting)[0]);
        } else {
            r.page = next as usize;
        }
        return RailDone::Taken;
    }
    if act & (PREV_PAGE | NEXT_PAGE) != 0 {
        r.page = (p + dir).rem_euclid(pages as i32) as usize;
        return RailDone::Taken;
    }
    if r.rail {
        if act & (CONFIRM | RIGHT) != 0 {
            r.rail = false;
        }
        return RailDone::Taken;
    }
    RailDone::List
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelKey {
    Cycle,
    Advanced,
}

fn pressed_since(held: u32, previous: &mut u32) -> u32 {
    held & !std::mem::replace(previous, held)
}

fn panel_step(now: Option<bool>, key: PanelKey, p: &profile::Profile, bench: bool) -> Option<bool> {
    match key {
        PanelKey::Cycle => overlay::panel_cycle(now, p.opens_wide(bench), p.simple_close && !bench),
        PanelKey::Advanced => (now != Some(true)).then_some(true),
    }
}

fn panel_key(key: PanelKey) {
    let p = profile::current();
    let now = overlay::perf::visible().then(overlay::perf::advanced);
    let vk = match key {
        PanelKey::Cycle => p.cycle_key,
        PanelKey::Advanced => p.hotkey,
    };
    let name = bindings::key_name(vk);
    let bench = overlay::bench_runs();
    let (panel, views) = if bench { ("benchmark panel", ["compact", "full"]) } else { ("performance panel", ["simple view", "advanced view"]) };
    match panel_step(now, key, &p, bench) {
        None => {
            if now.is_some() {
                overlay::perf::toggle();
            }
            tracing::info!("{panel}: hidden by {name}");
        }
        Some(advanced) => {
            overlay::perf::configure(advanced, p.hidden);
            let view = views[usize::from(advanced)];
            if now.is_none() {
                overlay::perf::toggle();
                tracing::info!("{panel}: shown ({view}) by {name}");
            } else {
                tracing::info!("{panel}: {view} by {name}");
            }
        }
    }
}

static TYPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn search_typing() -> bool {
    TYPING.load(std::sync::atomic::Ordering::Relaxed)
}

const SWALLOW_MOST: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct Menu {
    open: bool,
    rail: bool,
    page: usize,
    at: [usize; TABS.len() + 1],
    first: [usize; TABS.len() + 1],
    slot: usize,
    pub(super) launch: Option<editor::Launch>,
    held: u32,
    keys: Vec<u8>,
    repeat: Option<(u32, Instant)>,
    swallow: bool,
    swallow_at: Option<Instant>,
    capture: Option<Capture>,
    key_context: bindings::Context,
    pad_capture: Option<padmap::Capture>,
    pad_down: u32,
    hotkey: Option<PanelKey>,
    note: Option<String>,
    refresh: Option<Instant>,
    mouse: Option<(f32, f32)>,
    drag: Option<Hit>,
    last: Option<Sheet>,
    quit: Quit,
    relaunch: Quit,
    changes: Held,
    restart: Option<Instant>,
    pub(super) explicit: bool,
    pub(super) by_quit: bool,
    search: Option<search::Search>,
    staged: staged::Staged,
    dropdown: Option<Open>,
}

fn close(s: &mut State) {
    if s.menu.open {
        tracing::info!("settings menu: closed");
    }
    s.menu.dropdown = None;
    if s.menu.explicit {
        if s.menu.staged.waiting() {
            tracing::info!(held = s.menu.staged.count(), "settings menu: closed with changes held until Apply");
        }
    } else {
        commit(s, "the menu closed");
    }
    s.menu.open = false;
    s.menu.capture = None;
    s.menu.pad_capture = None;
    s.menu.hotkey = None;
    s.menu.note = None;
    s.menu.swallow = true;
    s.menu.swallow_at = Some(Instant::now());
    s.menu.repeat = None;
    s.menu.last = None;
    s.menu.drag = None;
    s.menu.leave_foot();
    s.menu.restart = None;
    leave_search(s);
    overlay::hide();
}

const RESTART_AGAIN: std::time::Duration = std::time::Duration::from_secs(5);

fn explicit_of(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

fn by_quit_of(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

impl Menu {
    pub(in crate::settings) fn new() -> Menu {
        let explicit = explicit_of(std::env::var("KELVAROQ_F10_APPLY").ok().as_deref());
        tracing::info!(explicit, "settings menu: changes {}", if explicit { "wait for Apply" } else { "given as chosen" });
        let by_quit = by_quit_of(std::env::var("KELVAROQ_RESTART_BY_QUIT").ok().as_deref());
        let row = if by_quit {
            "where a change waits"
        } else {
            "at all times"
        };
        tracing::info!(
            by_quit,
            "settings menu: the restart over the quit button; its row {row}"
        );
        Menu {
            explicit,
            by_quit,
            ..Menu::default()
        }
    }

    pub(super) fn on_foot(&self) -> bool {
        self.quit != Quit::Off || self.relaunch != Quit::Off || self.changes != Held::Off
    }

    pub(super) fn leave_foot(&mut self) {
        self.quit = Quit::Off;
        self.relaunch = Quit::Off;
        self.changes = Held::Off;
    }

    pub(super) fn restart_armed(&self) -> bool {
        self.restart.is_some_and(|at| at.elapsed() < RESTART_AGAIN)
    }
}

fn restart(s: &mut State) {
    s.menu.rail = true;
    s.menu.leave_foot();
    s.menu.relaunch = Quit::Asking { yes: false };
}

fn relaunch(s: &mut State) {
    if crate::modules::storage::xgamesave::saving() {
        tracing::info!("settings menu: restart held back: a save is being written");
        s.menu.relaunch = Quit::Focused;
        s.menu.note = Some(tr("menu.restart.saving"));
        return;
    }
    if s.menu.staged.waiting() {
        if s.menu.explicit {
            give_held(s, "the restart");
        } else {
            commit(s, "the restart");
        }
        if s.menu.staged.waiting() {
            s.menu.relaunch = Quit::Focused;
            return;
        }
    }
    tracing::info!("settings menu: restart the game (the rail's restart button)");
    close(s);
    crate::modules::system::lifecycle::restart();
}

fn save_line() -> String {
    use crate::modules::storage::xgamesave;
    if xgamesave::saving() {
        return tr("menu.restart.saving");
    }
    match xgamesave::since_last_save() {
        Some(ago) => locale::format(&tr("menu.restart.saved"), &[&(ago.as_secs() / 60).max(1).to_string()]),
        None => tr("menu.restart.unsaved"),
    }
}

fn quit(s: &mut State) {
    tracing::info!("settings menu: quit the game (the menu's quit button)");
    close(s);
    crate::modules::system::lifecycle::quit(crate::modules::system::lifecycle::Quit::Menu);
}

fn show(s: &mut State) {
    if let Some(open) = &s.menu.dropdown
        && !items(s, s.menu.page).contains(&Item::Setting(open.opt))
    {
        s.menu.dropdown = None;
    }
    let m = &s.menu;
    let page = m.page;
    let list = items(s, page);
    let mut at = m.at[page];
    if page != SEARCH && matches!(list.get(at), Some(Item::Kicker(_))) && at + 1 < list.len() {
        at += 1;
    }
    let first = m.first[page];
    let on_quit = m.on_foot();
    let focus = list.get(at).filter(|_| !on_quit).map(|&item| detail(s, item));
    let tabs: Vec<_> = TABS.iter().map(|key| tr(key)).collect();
    let mut rail = tabs.clone();
    rail[1] = tr("menu.page.upscaling.rail");
    let found = m.search.as_ref();
    let shown = found.map_or(page, |f| f.page_of(at).or_else(|| f.pages().first().copied()).unwrap_or(f.from));
    let mut status = if m.pad_capture.is_some() {
        m.note.clone().unwrap_or_else(|| tr("menu.pad.press"))
    } else if m.hotkey.is_some() || m.capture.is_some() {
        m.note.clone().unwrap_or_else(|| tr("menu.capture.press"))
    } else if on_quit {
        m.note.clone().unwrap_or_else(|| {
            if m.relaunch != Quit::Off {
                save_line()
            } else if m.changes != Held::Off {
                tr("menu.apply.help")
            } else {
                String::new()
            }
        })
    } else {
        let locked = m.dropdown.as_ref().and_then(|open| {
            open.picks.get(open.focus)?.reason(s, open.opt)
        });
        m.note
            .clone()
            .or(locked)
            .or_else(|| focus.as_ref().map(|f| f.status.clone()))
            .unwrap_or_default()
    };
    if m.note.is_none()
        && !m.rail
        && focus.as_ref().is_some_and(|f| f.line.enabled)
        && let Some(Item::Setting(i)) = list.get(at)
    {
        status = model::with_driver(status, model::driver_status(s.opts[*i].def.target));
    }
    use crate::modules::input::gameinput::{Family, last_family};
    let (a, b, shoulders, top) = match last_family() {
        Family::PlayStation => ("×", "○", "L1 / R1", "△"),
        Family::Nintendo => ("B", "A", "L / R", "X"),
        Family::Xbox => ("A", "B", "LB / RB", "Y"),
    };
    let search = found.map(|f| overlay::menu::Search {
        query: f.query.clone(),
        label: tr("search.title"),
        count: if search::fold(&f.query).trim().is_empty() {
            String::new()
        } else if f.found() == 0 {
            tr("search.none")
        } else {
            locale::format(&tr("search.count"), &[&f.found().to_string()])
        },
        hint: if f.pad { b.to_owned() } else { tr("search.escHint") },
        pages: f.pages(),
        keyboard: f.keyboard.map(|k| (search::KEYS.iter().map(|key| (*key).to_owned()).collect(), k)),
        typing: !f.pad || f.keyboard.is_some(),
    });
    let view = match last_family() {
        Family::PlayStation => "Create",
        Family::Nintendo => "\u{2212}",
        Family::Xbox => "View",
    };
    let searching = found.is_some();
    let dropdown = m.dropdown.as_ref().and_then(|open| {
        let now = scale::selected(s, open.opt);
        Some(overlay::menu::Dropdown {
            row: list.iter().position(|item| *item == Item::Setting(open.opt))?,
            names: open
                .picks
                .iter()
                .map(|&pick| (pick.label(s, open.opt), pick.reason(s, open.opt).is_none()))
                .collect(),
            picked: open.picks.iter().position(|&pick| pick == now),
            focus: open.focus,
            first: open.first,
        })
    });
    let on_slider = !m.rail && matches!(list.get(at), Some(&Item::Setting(i)) if model::slider(&s.opts[i]));
    let footer = if dropdown.is_some() {
        format!("Enter / {a}  {}      Esc / {b}  {}", tr("menu.hint.choose"), tr("menu.hint.cancel"))
    } else {
        format!(
            "← →  {}{}      Enter / {a}  {}      Esc / {b}  {}      {shoulders} · Tab  {}{}",
            tr("menu.hint.change"),
            if on_slider { format!("      {} / {top}  {}", tr("key.delete"), tr("menu.hint.default")) } else { String::new() },
            tr("menu.hint.choose"),
            tr("back"),
            tr("menu.hint.pages"),
            if searching { String::new() } else { format!("      Ctrl+F / {view}  {}", tr("search.title")) }
        )
    };
    let sheet = Sheet {
        tabs: rail,
        page: shown,
        rail_focus: m.rail && !searching,
        title: if searching { String::new() } else { tabs[page].clone() },
        settings: tr("settings"),
        subtitle: if searching {
            String::new()
        } else if page == TABS.len() - 1 {
            tr("menu.page.about.about")
        } else {
            page_subtitle(page)
        },
        lines: list.iter().skip(first).take(VISIBLE).map(|&item| detail(s, item).line).collect(),
        first,
        count: list.len(),
        selected: at,
        label: if m.quit != Quit::Off {
            tr("menu.quit")
        } else if m.relaunch != Quit::Off {
            tr("menu.restart")
        } else if m.changes != Held::Off {
            tr("menu.apply.title")
        } else {
            focus.as_ref().map_or_else(|| if searching { String::new() } else { tr("credits") }, |f| f.line.label.clone())
        },
        help: if m.relaunch != Quit::Off {
            let mut help = tr("menu.restart.help");
            if m.explicit && m.staged.waiting() {
                help.push(' ');
                help.push_str(&tr("menu.restart.held"));
            }
            help
        } else if m.changes != Held::Off {
            model::held_summary(s)
        } else if on_quit {
            String::new()
        } else {
            focus.as_ref().map_or_else(|| if searching { String::new() } else { tr("menu.about.credits") }, |f| f.help.clone())
        },
        locked: focus.as_ref().is_some_and(|f| !f.line.enabled),
        later: focus.as_ref().is_some_and(|f| f.later),
        status,
        footer,
        search,
        quit: m.quit,
        quit_words: ["menu.quit", "menu.quit.ask", "menu.quit.yes", "menu.quit.no"].map(tr),
        relaunch: m.relaunch,
        relaunch_words: ["menu.restart", "menu.restart.ask", "menu.quit.yes", "menu.quit.no"].map(tr),
        waiting: (m.explicit && m.staged.waiting()).then(|| Waiting {
            apply: locale::format(&tr("menu.apply.count"), &[&m.staged.count().to_string()]),
            cancel: tr("menu.apply.cancel"),
            focus: m.changes,
        }),
        dropdown,
    };
    if m.last.as_ref() != Some(&sheet) {
        s.menu.last = Some(sheet.clone());
        overlay::show_menu(sheet);
    }
}

fn choose(s: &mut State, i: usize, to: Pick) {
    choose_with_clock(s, i, to, Instant::now);
}

fn choose_with_clock(s: &mut State, i: usize, to: Pick, now: impl FnOnce() -> Instant) {
    let opt = &s.opts[i];
    if let Some(why) = model::reason(s, Item::Setting(i)).or_else(|| to.and_then(|k| model::choice_reason(s, opt, k))) {
        s.menu.note = Some(why);
        return;
    }
    if let Some((level, lift)) = model::latency_pick(s, i, to) {
        if let Err(e) = editor::vendor_latency(&s.opts, level, lift) {
            s.menu.note = Some(refused(editor::path(), &e));
            return;
        }
        if lift {
            kelvaroq_gpu::presentation::antilag::set(true);
        }
        let mut next = s.menu.launch.unwrap_or_else(editor::startup);
        next.vendor_latency = level;
        update_launch(s, next);
        tracing::info!(level, lift, "settings menu: the card maker's low latency asked for the next start");
    }
    if (s.menu.explicit && !model::given_at_once(&s.opts[i])) || model::heavy(s, i) {
        if model::wanted(s, i) != to {
            let in_force = s.opts[i].wanted;
            keeping_focus(s, |s| s.menu.staged.put(i, to, in_force, now()));
            let stage = if to == in_force {
                Stage::Cancelled
            } else {
                Stage::Held
            };
            quality_change::choice(&s.opts[i], to, stage);
            let until = if s.menu.explicit { "until Apply" } else { "given 1.5 s after the last change, or by Apply" };
            tracing::info!("settings menu: {}={} held ({until})", s.opts[i].def.key, s.opts[i].text(to));
        }
        return;
    }
    let opt = &s.opts[i];
    if opt.wanted == to {
        return;
    }
    let def = opt.def;
    if let Err(e) = editor::setting(&s.opts, def, to) {
        s.menu.note = Some(refused(editor::path(), &e));
        return;
    }
    apply(s, i, to);
}

fn commit_due(s: &mut State, now: Instant) -> bool {
    if !s.menu.staged.due(now) {
        return false;
    }
    commit(s, "1.5 s with no change");
    true
}

fn commit(s: &mut State, why: &str) {
    if !s.menu.staged.waiting() {
        return;
    }
    let changes: Vec<(usize, Pick)> = s.menu.staged.pending()
        .filter(|&(i, to)| {
            s.opts[i].wanted != to
                && model::reason(s, Item::Setting(i)).is_none()
                && to.is_none_or(|k| model::choice_reason(s, &s.opts[i], k).is_none())
        })
        .collect();
    keeping_focus(s, |s| drop(s.menu.staged.take()));
    if changes.is_empty() {
        return;
    }
    let sharpening = s.opts.iter().position(|o| o.def.key == "upscaler_sharpening");
    let mut changes = changes;
    if let Err(e) = editor::edit(&s.opts, |f| {
        for &(i, to) in &changes {
            editor::put(f, s.opts[i].def, to)?;
        }
        let upscaler: Option<&'static str> = changes
            .iter()
            .find(|&&(i, _)| s.opts[i].def.key == "upscaler")
            .and_then(|&(i, to)| to.map(|k| s.opts[i].def.choices[k].text));
        if let (Some(upscaler), Some(sharp)) = (upscaler, sharpening)
            && !changes.iter().any(|&(j, _)| j == sharp)
            && let Some(kept) = editor::remembered_sharpen(f, upscaler)
        {
            let def = s.opts[sharp].def;
            let pick = kept.and_then(|v| def.choices.iter().position(|c| (c.value - v).abs() < 1e-6));
            editor::put(f, def, pick)?;
            changes.push((sharp, pick));
        }
        Ok(())
    }) {
        s.menu.note = Some(refused(editor::path(), &e));
        return;
    }
    let said: Vec<String> = changes.iter().map(|&(i, to)| format!("{}={}", s.opts[i].def.key, s.opts[i].text(to))).collect();
    for (i, to) in changes {
        apply(s, i, to);
    }
    tracing::info!("settings menu: the held choices given together ({why}): {}", said.join(", "));
}

fn row_free(item: Item, k: usize) -> bool {
    item != Item::Shape || kelvaroq_gpu::presentation::display::Shape::ALL.get(k).is_some_and(|shape| shape.verified())
}

fn hold_row(s: &mut State, item: Item, k: usize) {
    let Some((names, now)) = model::row_choices(s, item) else { return };
    let Some(name) = names.get(k).cloned() else { return };
    keeping_focus(s, |s| s.menu.staged.put_row(item, k, now, Instant::now()));
    let label = detail(s, item).line.label;
    tracing::info!("settings menu: {label} = {name} held until Apply");
}

fn hold_step(s: &mut State, item: Item, d: i32) {
    let Some((names, now)) = model::row_choices(s, item) else { return };
    let n = names.len() as i32;
    let shown = s.menu.staged.row(item).unwrap_or(now) as i32;
    let way = if d < 0 { -1 } else { 1 };
    if let Some(k) = (1..=n).map(|j| (shown + way * j).rem_euclid(n) as usize).find(|&k| row_free(item, k)) {
        hold_row(s, item, k);
    }
}

fn row_field(s: &State, item: Item, k: usize) -> Option<(bool, String, serde_json::Value)> {
    use kelvaroq_gpu::memory::pager::texture_budget::WORDS;
    use kelvaroq_gpu::presentation::display::{Aspect, Shape, WideUi};
    use kelvaroq_gpu::presentation::hdr::{self, Mode};
    use kelvaroq_gpu::presentation::upscale::sharpen::Sharpener;
    use kelvaroq_gpu::textures::anisotropy::Level;
    use serde_json::json;
    let on = k == 1;
    let file = |key: &str, value: serde_json::Value| Some((false, key.to_owned(), value));
    let shown = |(key, value): (&str, serde_json::Value)| Some((true, key.to_owned(), value));
    match item {
        Item::Tearing => shown(("tearing", json!(on))),
        Item::Shape => shown(("shape", json!(Shape::ALL.get(k)?.word()))),
        Item::WideUi => shown(("wide_ui", json!(WideUi::ALL.get(k)?.word()))),
        Item::Aspect => shown(("aspect", json!(Aspect::ALL.get(k)?.word()))),
        Item::Hdr => shown(editor::hdr_field(*Mode::ALL.get(k)?)),
        Item::HdrPeak => shown(editor::hdr_peak_field(*hdr::PEAKS.get(k)?)),
        Item::HdrPaper => shown(editor::hdr_paper_white_field(*hdr::PAPER_WHITES.get(k)?)),
        Item::HdrBlack => shown(editor::hdr_black_field(*hdr::BLACKS.get(k)?)),
        Item::Console => file("console_request", json!(editor::CONSOLES.get(k)?)),
        Item::Preset => file("dlss_preset", json!(editor::PRESETS.get(k)?)),
        Item::Vram => {
            let saved = s.menu.launch.unwrap_or_else(editor::startup).limit;
            file("vram_limit_mb", json!(*model::vram_limits(saved).get(k)?))
        }
        Item::AliasShare => file("alias_share", json!(editor::ALIAS_SHARES.get(k)?)),
        Item::TextureBudget => file("texture_budget", json!(WORDS.get(k)?)),
        Item::Anisotropy => file(editor::ANISOTROPY, json!(Level::ALL.get(k)?.word())),
        Item::DlssSharpener => file(editor::DLSS_SHARPENER, json!(Sharpener::ALL.get(k)?.word())),
        Item::RayTracing => file("ray_tracing_mode", json!(if on { "dxr" } else { "off" })),
        Item::RtOffLight => file("rt_off_light", json!(editor::RT_OFF_LIGHTS.get(k)?)),
        Item::ScreenEffect(at) => file(editor::SCREEN_EFFECTS.get(usize::from(at))?.0, json!(on)),
        Item::DlssFgRoute => file("dlss_fg_rtx2030", json!(on)),
        Item::XefgMfg => file("xefg_mfg", json!(on)),
        Item::FgAuto => file(editor::FG_AUTO, json!(on)),
        Item::CapFrames => file(editor::CAP_FRAMES, json!(editor::CAP_FRAMES_WORDS.get(k)?)),
        Item::AntiLag => file(editor::ANTI_LAG, json!(on)),
        Item::DlssRr => file(reconstruction::key(), json!(on)),
        Item::MfgUnlocker => file("mfg_unlocker", json!(on)),
        Item::Priority => file("process_priority", json!(editor::PRIORITIES.get(k)?)),
        Item::Cores => file("cpu_placement", json!(editor::PLACEMENTS.get(k)?)),
        Item::Ecores => file("efficient_cores", json!(editor::ECORES.get(k)?)),
        Item::PipelineWorkers => file("pipeline_workers", json!(editor::WORKERS.get(k)?)),
        Item::KeepAwake => file("keep_awake", json!(on)),
        _ => None,
    }
}

fn adopt_row(s: &mut State, item: Item, k: usize) {
    use kelvaroq_gpu::memory::pager::texture_budget::{Mode as Budget, WORDS};
    use kelvaroq_gpu::presentation::upscale::sharpen::{self, Sharpener};
    use kelvaroq_gpu::presentation::{display, hdr};
    use kelvaroq_gpu::textures::anisotropy::{self, Level};
    let on = k == 1;
    let mut l = s.menu.launch.unwrap_or_else(editor::startup);
    match item {
        Item::Tearing => display::tearing::set_next(on),
        Item::Shape => display::Shape::ALL.get(k).into_iter().for_each(|&v| display::set_next_shape(v)),
        Item::WideUi => display::WideUi::ALL.get(k).into_iter().for_each(|&v| display::set_next_wide_ui(v)),
        Item::Aspect => display::Aspect::ALL.get(k).into_iter().for_each(|&v| display::set_aspect(v)),
        Item::Hdr => hdr::Mode::ALL.get(k).into_iter().for_each(|&v| hdr::set_next_mode(v)),
        Item::HdrPeak => hdr::PEAKS.get(k).into_iter().for_each(|&v| hdr::set_next_peak(v)),
        Item::HdrPaper => hdr::PAPER_WHITES.get(k).into_iter().for_each(|&v| hdr::set_next_paper(v)),
        Item::HdrBlack => hdr::BLACKS.get(k).into_iter().for_each(|&v| hdr::set_next_black(v)),
        Item::Console => l.console = k,
        Item::Preset => l.preset = k,
        Item::Vram => l.limit = model::vram_limits(l.limit).get(k).copied().unwrap_or(l.limit),
        Item::AliasShare => l.alias_share = k,
        Item::TextureBudget => WORDS.get(k).into_iter().for_each(|w| l.texture_budget = Budget::parse(w)),
        Item::Anisotropy => Level::ALL
            .get(k)
            .into_iter()
            .for_each(|&level| anisotropy::set(level)),
        Item::DlssSharpener => Sharpener::ALL
            .get(k)
            .into_iter()
            .for_each(|&sharpener| sharpen::set(sharpener)),
        Item::RayTracing => l.rt_off = !on,
        Item::RtOffLight => l.light_off = on,
        Item::ScreenEffect(at) => l.effects_off[usize::from(at)] = !on,
        Item::DlssFgRoute => l.fg_route = on,
        Item::XefgMfg => l.xefg_mfg_off = !on,
        Item::FgAuto => kelvaroq_gpu::presentation::framegen::automatic::set_setting(on),
        Item::CapFrames => kelvaroq_gpu::submission::frame::set_cap_frames(k == 0),
        Item::AntiLag => kelvaroq_gpu::presentation::antilag::set(on),
        Item::DlssRr => reconstruction::adopt(on),
        Item::MfgUnlocker => l.mfg_unlocker_off = !on,
        Item::Priority => {
            use crate::modules::system::priority::{self, Priority};
            Priority::ALL.get(k).into_iter().for_each(|&p| priority::set(p));
        }
        Item::Cores => l.placement = k,
        Item::Ecores => l.ecores = k,
        Item::PipelineWorkers => l.workers = k,
        Item::KeepAwake => l.keep_awake_off = !on,
        _ => {}
    }
    if matches!(
        item,
        Item::Console
            | Item::Preset
            | Item::Vram
            | Item::AliasShare
            | Item::TextureBudget
            | Item::RayTracing
            | Item::DlssFgRoute
            | Item::XefgMfg
            | Item::MfgUnlocker
            | Item::Cores
            | Item::Ecores
            | Item::PipelineWorkers
            | Item::KeepAwake
            | Item::RtOffLight
            | Item::ScreenEffect(_)
    ) {
        update_launch(s, l);
    }
}

fn performance_row(s: &mut State, item: Item, k: usize) -> std::io::Result<()> {
    let Some((names, now)) = model::row_choices(s, item) else { return Ok(()) };
    if k == now || k >= names.len() {
        return Ok(());
    }
    let Some((_, key, value)) = row_field(s, item, k) else { return Ok(()) };
    editor::launch(&s.opts, &key, value.clone())?;
    adopt_row(s, item, k);
    tracing::info!("settings menu: {key}={value}");
    Ok(())
}

fn give_held(s: &mut State, why: &str) {
    if !s.menu.staged.waiting() {
        return;
    }
    s.menu.note = None;
    let settings: Vec<(usize, Pick)> = s
        .menu
        .staged
        .pending()
        .filter(|&(i, to)| {
            s.opts[i].wanted != to
                && model::reason(s, Item::Setting(i)).is_none()
                && to.is_none_or(|k| model::choice_reason(s, &s.opts[i], k).is_none())
        })
        .collect();
    let rows: Vec<(Item, usize)> = s
        .menu
        .staged
        .rows()
        .filter(|&(item, k)| {
            reconstruction::reason(s, item).is_none()
                && row_free(item, k)
                && model::row_choices(s, item).is_some_and(|(names, now)| k < names.len() && k != now)
        })
        .collect();
    let fields: Vec<(bool, String, serde_json::Value)> = rows.iter().filter_map(|&(item, k)| row_field(s, item, k)).collect();
    let addons: Vec<(Item, usize)> = rows.iter().copied().filter(|(item, _)| matches!(item, Item::Dlc | Item::DlcAddon(_))).collect();
    let sharpening = s.opts.iter().position(|o| o.def.key == "upscaler_sharpening");
    let mut settings = settings;
    if !settings.is_empty() || !fields.is_empty() {
        let written = editor::edit(&s.opts, |f| {
            for &(i, to) in &settings {
                editor::put(f, s.opts[i].def, to)?;
            }
            let upscaler: Option<&'static str> = settings
                .iter()
                .find(|&&(i, _)| s.opts[i].def.key == "upscaler")
                .and_then(|&(i, to)| to.map(|k| s.opts[i].def.choices[k].text));
            if let (Some(upscaler), Some(sharp)) = (upscaler, sharpening)
                && !settings.iter().any(|&(j, _)| j == sharp)
                && let Some(kept) = editor::remembered_sharpen(f, upscaler)
            {
                let def = s.opts[sharp].def;
                let pick = kept.and_then(|v| def.choices.iter().position(|c| (c.value - v).abs() < 1e-6));
                editor::put(f, def, pick)?;
                settings.push((sharp, pick));
            }
            for (display, key, value) in &fields {
                if *display {
                    editor::put_display(f, key, value.clone())?;
                } else {
                    f.insert(key.clone(), value.clone());
                }
            }
            Ok(())
        });
        if let Err(e) = written {
            s.menu.note = Some(refused(editor::path(), &e));
            return;
        }
    }
    let addons_kept = !addons.is_empty()
        && match profile::edit(|p| {
            for &(item, k) in &addons {
                chip(item, k, p);
            }
        }) {
            Ok(()) => false,
            Err(e) => {
                s.menu.note = Some(refused(profile::path(), &e));
                true
            }
        };
    keeping_focus(s, |s| s.menu.staged.clear());
    if addons_kept {
        for &(item, k) in &addons {
            let now = model::row_choices(s, item).map_or(usize::MAX, |(_, now)| now);
            s.menu.staged.put_row(item, k, now, Instant::now());
        }
    }
    let mut said: Vec<String> = settings.iter().map(|&(i, to)| format!("{}={}", s.opts[i].def.key, s.opts[i].text(to))).collect();
    for (i, to) in settings {
        apply(s, i, to);
    }
    for &(item, k) in &rows {
        if addons_kept && matches!(item, Item::Dlc | Item::DlcAddon(_)) {
            continue;
        }
        said.push(format!("{}={}", detail(s, item).line.label, model::row_choices(s, item).and_then(|(names, _)| names.into_iter().nth(k)).unwrap_or_default()));
        adopt_row(s, item, k);
    }
    tracing::info!("settings menu: the held changes given together ({why}): {}", said.join(", "));
    s.menu.changes = Held::Off;
    if model::waits_anywhere(s) {
        s.menu.rail = true;
        s.menu.leave_foot();
        s.menu.relaunch = Quit::Focused;
        if s.menu.note.is_none() {
            s.menu.note = Some(tr("menu.apply.next"));
        }
    } else if s.menu.note.is_none() {
        s.menu.note = Some(tr("menu.apply.done"));
    }
}

fn drop_held(s: &mut State) {
    let n = s.menu.staged.count();
    let settings: Vec<usize> = s.menu.staged.pending().map(|(i, _)| i).collect();
    for i in settings {
        quality_change::choice(&s.opts[i], s.opts[i].wanted, Stage::Cancelled);
    }
    keeping_focus(s, |s| s.menu.staged.clear());
    s.menu.changes = Held::Off;
    s.menu.note = Some(tr("menu.apply.dropped"));
    tracing::info!(n, "settings menu: the held changes dropped (the rail's Cancel)");
}

fn keeping_focus(s: &mut State, change: impl FnOnce(&mut State)) {
    let p = s.menu.page;
    let before = items(s, p).get(s.menu.at[p]).copied();
    change(s);
    let after = items(s, p);
    match before.and_then(|item| after.iter().position(|&now| now == item)) {
        Some(at) => s.menu.at[p] = at,
        None if before == Some(Item::Apply) => s.menu.at[p] = s.menu.at[p].saturating_sub(1),
        None => {}
    }
    s.menu.at[p] = s.menu.at[p].min(after.len().saturating_sub(1));
    reveal(s, after.len());
}

fn open_list(s: &mut State, i: usize) {
    s.menu.dropdown = Some(Open::new(i, scale::entries(s, i), scale::selected(s, i)));
    tracing::info!("settings menu: the list of {} opened", s.opts[i].def.key);
}

fn list_actions(s: &mut State, act: u32, click: Option<Hit>, wheel: i32) -> bool {
    let Some(open) = s.menu.dropdown.as_mut() else { return false };
    let i = open.opt;
    let step = if let Some(hit) = click {
        open.click(hit)
    } else if wheel != 0 {
        open.wheel(wheel);
        list::Step::Stay
    } else {
        open.act(act)
    };
    match step {
        list::Step::Stay => {}
        list::Step::Cancel => s.menu.dropdown = None,
        list::Step::CloseMenu => close(s),
        list::Step::Pick(to) => {
            if let Some(why) = to.reason(s, i) {
                s.menu.note = Some(why);
            } else {
                s.menu.dropdown = None;
                to.choose(s, i);
            }
        }
    }
    true
}

pub(super) fn apply(s: &mut State, i: usize, to: Pick) {
    if s.menu.staged.get(i).is_some() {
        tracing::info!("settings menu: {} changed by another program: the choice held for it is dropped", s.opts[i].def.key);
        keeping_focus(s, |s| s.menu.staged.put(i, to, to, Instant::now()));
    }
    let opt = &mut s.opts[i];
    let def = opt.def;
    let when = opt.when(s.live);
    opt.wanted = to;
    match when {
        TakesEffect::Start(_) => quality_change::choice(opt, to, Stage::NextStart),
        _ if def.target.writes_guest_block() => {
            opt.queued = Some(to);
            quality_change::choice(opt, to, Stage::Queued);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
        }
        _ => {
            opt.running = to;
            super::ours(def.target, opt.written());
            if def.target == kelvaroq_game::settings::Target::DrawDistance {
                super::draw_distance_changed(s);
            }
        }
    }
}

fn bulk(s: &mut State, recommended: bool) {
    keeping_focus(s, |s| s.menu.staged.clear());
    if recommended && launcher_recommended(s) {
        return;
    }
    let series_s = kelvaroq_gpu::device::console::current() == kelvaroq_gpu::device::console::Console::SeriesS;
    let output = kelvaroq_gpu::presentation::display::screen_size()
        .map(|screen| kelvaroq_game::output::recommended(series_s, screen));
    let output_text = output.map(|[w, h]| format!("{w}x{h}"));
    let mut changes = Vec::new();
    for (i, o) in s.opts.iter().enumerate() {
        if model::reason(s, Item::Setting(i)).is_some() {
            continue;
        }
        let pick = if recommended {
            let text = match o.def.key {
                "frame_rate" => "60",
                "resolution" => match output_text.as_deref() {
                    Some(text) => text,
                    None => continue,
                },
                "upscaler_mode" => output.map_or("performance", kelvaroq_game::output::recommended_mode),
                "reflex" => "on",
                "frame_generation" => "off",
                "upscaler" => {
                    if kelvaroq_gpu::presentation::upscale::dlss::not_offered(1).is_none() {
                        "dlss"
                    } else {
                        "off"
                    }
                }
                _ => continue,
            };
            let Some(k) = o.def.choices.iter().position(|c| c.text == text) else {
                continue;
            };
            Some(k)
        } else {
            let text = match o.def.key {
                "upscaler" | "frame_generation" | "upscaler_sharpening" => "off",
                "upscaler_mode" => "quality",
                "texture_detail" => "full",
                _ => "",
            };
            o.def.choices.iter().position(|c| c.text == text)
        };
        if pick != o.wanted {
            changes.push((i, pick));
        }
    }
    if let Err(e) = editor::edit(&s.opts, |f| {
        for &(i, to) in &changes {
            editor::put(f, s.opts[i].def, to)?;
        }
        Ok(())
    }) {
        s.menu.note = Some(refused(editor::path(), &e));
        return;
    }
    for (i, to) in changes {
        apply(s, i, to);
    }
}

fn launcher_recommended(s: &mut State) -> bool {
    let Some((block, picks)) = super::graphics::recommended(&s.opts) else {
        return false;
    };
    let changes: Vec<(usize, Pick)> = picks
        .into_iter()
        .enumerate()
        .filter(|&(i, pick)| pick != s.opts[i].wanted && model::reason(s, Item::Setting(i)).is_none())
        .collect();
    if let Err(e) = editor::edit(&s.opts, |f| {
        super::graphics::over(f, &block);
        Ok(())
    }) {
        s.menu.note = Some(refused(editor::path(), &e));
        return true;
    }
    for (i, to) in changes {
        apply(s, i, to);
    }
    if let Some(on) = block.get(editor::FG_AUTO).and_then(|v| super::graphics::fg_auto_of(Some(v))) {
        kelvaroq_gpu::presentation::framegen::automatic::set_setting(on);
    }
    if let Some(on) = block.get(editor::FSR_RR).and_then(|v| super::graphics::fsr_rr_of(Some(v))) {
        kelvaroq_gpu::presentation::upscale::regeneration::set_setting(on);
    }
    if let Some(on) = block.get(editor::DLSS_RR).and_then(|v| super::graphics::dlss_rr_of(Some(v))) {
        kelvaroq_gpu::presentation::upscale::rr::set_setting(on);
    }
    if let Some(v) = block.get(editor::FRAME_WARP) {
        crate::framewarp::set_setting(super::graphics::frame_warp_of(Some(v)));
    }
    if let Some(v) = block.get(editor::FRAME_WARP_REACH) {
        crate::framewarp::set_reach(super::graphics::frame_warp_reach_of(Some(v)));
    }
    if let Some(v) = block.get(editor::FRAME_WARP_EDGES) {
        crate::framewarp::set_edges(super::graphics::frame_warp_edges_of(Some(v)));
    }
    if let Some(v) = block.get(editor::ANISOTROPY) {
        kelvaroq_gpu::textures::anisotropy::set(super::graphics::anisotropy_of(Some(v)));
    }
    if let Some(v) = block.get(editor::DLSS_SHARPENER) {
        kelvaroq_gpu::presentation::upscale::sharpen::set(super::graphics::dlss_sharpener_of(
            Some(v),
        ));
    }
    true
}

fn step(s: &mut State, item: Item, d: i32) {
    if matches!(item, Item::Heading(_)) {
        return;
    }
    if let Some(why) = reconstruction::reason(s, item) {
        s.menu.note = Some(why);
        return;
    }
    if s.menu.explicit && model::held_row(item) {
        hold_step(s, item, d);
        return;
    }
    let result = match item {
        Item::Setting(i) if model::slider(&s.opts[i]) => {
            let o = &model::view(s, i);
            let to = (model::slider_at(o) as i32 + d).clamp(0, o.def.choices.len() as i32 - 1) as usize;
            choose(s, i, Some(to));
            return;
        }
        Item::Setting(i) if model::listed(&s.opts[i]) => {
            let o = &s.opts[i];
            let picks = scale::entries(s, i);
            let now = scale::selected(s, i);
            let (n, at) = (picks.len() as i32, picks.iter().position(|&pick| pick == now).unwrap_or(0) as i32);
            let mut over = Vec::new();
            let next = (1..n).map(|k| picks[(at + k * d).rem_euclid(n) as usize]).find(|pick| {
                let free = pick.reason(s, i).is_none();
                if !free && let list::Entry::Choice(Some(k)) = *pick {
                    over.push(k);
                }
                free
            });
            let note = model::stepped_over(s, o, &over);
            if let Some(to) = next {
                to.choose(s, i);
            }
            if s.menu.note.is_none() {
                s.menu.note = note;
            }
            return;
        }
        Item::Setting(i) => {
            let o = &s.opts[i];
            let n = o.def.choices.len() as i32 + 1;
            let at = model::wanted(s, i).map_or(0, |k| k as i32 + 1);
            let mut over = Vec::new();
            let next = (1..=n).map(|k| ((at + k * d).rem_euclid(n) as usize).checked_sub(1)).find(|pick| {
                let free = pick.is_none_or(|k| model::choice_reason(s, o, k).is_none());
                over.extend(pick.filter(|_| !free));
                free
            });
            let note = model::stepped_over(s, o, &over);
            if let Some(to) = next {
                choose(s, i, to);
            }
            if s.menu.note.is_none() {
                s.menu.note = note;
            }
            return;
        }
        Item::SimpleTopCenter => profile::edit(|p| p.simple_top_center = !p.simple_top_center),
        Item::View => profile::edit(|p| p.advanced = !p.advanced),
        Item::SimpleClose => profile::edit(|p| p.simple_close = !p.simple_close),
        Item::SimpleBackground => profile::edit(|p| p.simple_background = !p.simple_background),
        Item::Opacity => {
            profile::edit(|p| p.opacity = profile::opacity_percent(i32::from(p.opacity) + d * 5))
        }
        Item::PanelScale => {
            profile::edit(|p| p.scale = (i32::from(p.scale) + d * 25).clamp(50, 200) as u8)
        }
        Item::Section(n) => profile::edit(|p| p.hidden ^= 1 << n),
        Item::PrepOverlay => profile::edit(|p| p.prep_fullscreen = !p.prep_fullscreen),
        Item::ShaderBadge => profile::edit(|p| p.shader_badge = !p.shader_badge),
        Item::BenchSize => profile::edit(|p| p.bench_full = !p.bench_full),
        Item::Measure => {
            kelvaroq_gpu::diag::session::set_from_menu(!kelvaroq_gpu::diag::session::measuring());
            return;
        }
        Item::Tearing => set_tearing(s, !kelvaroq_gpu::presentation::display::tearing::next()),
        Item::AntiLag => anti_lag(s, !kelvaroq_gpu::presentation::antilag::asked()),
        Item::FrameWarp => frame_warp(s, !crate::framewarp::setting()),
        Item::FrameWarpReach => {
            use crate::framewarp::{REACHES, reach};
            let at = REACHES
                .iter()
                .position(|&tenths| tenths == reach())
                .unwrap_or(0) as i32;
            frame_warp_reach(s, (at + d).rem_euclid(REACHES.len() as i32) as usize)
        }
        Item::FrameWarpEdges => {
            use crate::framewarp::{Edges, edges};
            let at = Edges::ALL.iter().position(|&e| e == edges()).unwrap_or(0) as i32;
            frame_warp_edges(s, (at + d).rem_euclid(Edges::ALL.len() as i32) as usize)
        }
        Item::Anisotropy => {
            use kelvaroq_gpu::textures::anisotropy::{Level, wanted};
            let n = Level::ALL.len() as i32;
            anisotropic_filtering(s, (wanted().index() as i32 + d).rem_euclid(n) as usize)
        }
        Item::DlssSharpener => {
            use kelvaroq_gpu::presentation::upscale::sharpen::{Sharpener, wanted};
            let n = Sharpener::ALL.len() as i32;
            dlss_sharpener(s, (wanted().index() as i32 + d).rem_euclid(n) as usize)
        }
        Item::FgAuto => fg_auto(s, !kelvaroq_gpu::presentation::framegen::automatic::on()),
        Item::CapFrames => cap_frames(s, !kelvaroq_gpu::submission::frame::cap_frames_setting()),
        Item::DlssRr => reconstruction::set(s, !reconstruction::asked()),
        Item::IgnoreKbm => profile::edit(|p| p.ignore_kbm = !p.ignore_kbm),
        Item::MouseEnabled => profile::edit(|p| p.mouse.enabled = !p.mouse.enabled),
        Item::MouseSensitivity => profile::edit(|p| p.mouse.sensitivity = MouseSettings::step(p.mouse.sensitivity, d)),
        Item::MouseInvert => profile::edit(|p| p.mouse.invert_y = !p.mouse.invert_y),
        Item::WheelInvert => profile::edit(|p| p.mouse.wheel_invert = !p.mouse.wheel_invert),
        Item::WheelZoom => profile::edit(|p| p.mouse.wheel_zoom = !p.mouse.wheel_zoom),
        Item::NativeKbm => profile::edit(|p| p.native.enabled = !p.native.enabled),
        Item::VehicleCamera => profile::edit(|p| {
            use crate::settings::profile_text::VehicleCamera;
            let at = VehicleCamera::ALL.iter().position(|&m| m == p.mouse.vehicle_camera).unwrap_or(0) as i32;
            p.mouse.vehicle_camera = VehicleCamera::ALL[(at + d).rem_euclid(VehicleCamera::ALL.len() as i32) as usize];
        }),
        Item::PadMenu => profile::edit(|p| {
            use crate::settings::profile_text::MenuOpen;
            let at = MenuOpen::ALL.iter().position(|&way| way == p.menu_open).unwrap_or(0) as i32;
            p.menu_open = MenuOpen::ALL[(at + d).rem_euclid(MenuOpen::ALL.len() as i32) as usize];
        }),
        Item::Prompts => profile::edit(|p| {
            let at = PromptStyle::ALL.iter().position(|&style| style == p.prompts).unwrap_or(0) as i32;
            p.prompts = PromptStyle::ALL[(at + d).rem_euclid(PromptStyle::ALL.len() as i32) as usize];
        }),
        Item::PadTriggers => profile::edit(|p| p.dualsense.adaptive_triggers = !p.dualsense.adaptive_triggers),
        Item::PadIntensity => {
            profile::edit(|p| p.dualsense.trigger_intensity = PadEffectSettings::step(p.dualsense.trigger_intensity, d))
        }
        Item::PadLight => profile::edit(|p| p.dualsense.light_bar = !p.dualsense.light_bar),
        Item::PadHaptics => profile::edit(|p| p.dualsense.haptics = !p.dualsense.haptics),
        Item::PadVibration => {
            profile::edit(|p| p.dualsense.vibration_intensity = PadEffectSettings::step(p.dualsense.vibration_intensity, d))
        }
        Item::Dlc => profile::edit(|p| p.dlc.enabled = !p.dlc.enabled),
        Item::DlcAddon(i) => profile::edit(|p| {
            let i = usize::from(i);
            let off = p.dlc.off.get(i).copied().unwrap_or(false);
            p.dlc.set(i, off);
        }),
        Item::Recommended | Item::Reset => {
            bulk(s, item == Item::Recommended);
            return;
        }
        Item::Restart => {
            restart(s);
            return;
        }
        Item::TextureBudget => {
            use kelvaroq_gpu::memory::pager::texture_budget::{Mode, WORDS};
            let mut l = s.menu.launch.unwrap_or_else(editor::startup);
            let at = WORDS.iter().position(|&w| w == l.texture_budget.word()).unwrap_or(0);
            let next = WORDS[(at as i32 + d).rem_euclid(WORDS.len() as i32) as usize];
            l.texture_budget = Mode::parse(next);
            editor::launch(&s.opts, "texture_budget", serde_json::json!(next)).map(|()| s.menu.launch = Some(l))
        }
        Item::Console | Item::Preset | Item::Vram | Item::AliasShare => {
            let mut l = s.menu.launch.unwrap_or_else(editor::startup);
            let (field, value) = if item == Item::AliasShare {
                l.alias_share = (l.alias_share as i32 + d).rem_euclid(editor::ALIAS_SHARES.len() as i32) as usize;
                ("alias_share", serde_json::json!(editor::ALIAS_SHARES[l.alias_share]))
            } else if item == Item::Console {
                l.console = (l.console as i32 + d).rem_euclid(editor::CONSOLES.len() as i32) as usize;
                ("console_request", serde_json::json!(editor::CONSOLES[l.console]))
            } else if item == Item::Preset {
                l.preset = (l.preset as i32 + d).rem_euclid(editor::PRESETS.len() as i32) as usize;
                ("dlss_preset", serde_json::json!(editor::PRESETS[l.preset]))
            } else {
                l.limit = kelvaroq_gpu::memory::card_budget::limits::next_mib(l.limit, d);
                ("vram_limit_mb", serde_json::json!(l.limit))
            };
            editor::launch(&s.opts, field, value).map(|()| s.menu.launch = Some(l))
        }
        Item::DlssFgRoute => {
            let on = !s.menu.launch.unwrap_or_else(editor::startup).fg_route;
            fg_route(s, on)
        }
        Item::XefgMfg => {
            let on = !s.menu.launch.unwrap_or_else(editor::startup).xefg_mfg_off;
            xefg_mfg(s, !on)
        }
        Item::RayTracing => {
            let on = !s.menu.launch.unwrap_or_else(editor::startup).rt_off;
            ray_tracing(s, !on)
        }
        Item::RtOffLight => {
            let off = s.menu.launch.unwrap_or_else(editor::startup).light_off;
            rt_off_light(s, !off)
        }
        Item::ScreenEffect(at) => {
            let off = s.menu.launch.unwrap_or_else(editor::startup).effects_off[usize::from(at)];
            screen_effect(s, at, off)
        }
        Item::Priority | Item::Cores | Item::Ecores | Item::PipelineWorkers | Item::KeepAwake | Item::MfgUnlocker => {
            let Some((names, now)) = model::row_choices(s, item) else { return };
            let n = names.len().max(1) as i32;
            performance_row(s, item, (now as i32 + d).rem_euclid(n) as usize)
        }
        Item::Language(c) => editor::language(&s.opts, c).map(|()| lang::adopt(c)),
        Item::Display => {
            tracing::info!(direction = d, "display: the mode switched by the settings menu (its Display mode row)");
            overlay::toggle_fullscreen()
        }
        Item::Aspect => {
            let next = kelvaroq_gpu::presentation::display::aspect().step(d);
            editor::display_field(&s.opts, "aspect", serde_json::json!(next.word()))
                .map(|()| kelvaroq_gpu::presentation::display::set_aspect(next))
        }
        Item::Shape => {
            use kelvaroq_gpu::presentation::display::Shape;
            let (n, at) = (Shape::ALL.len() as i32, kelvaroq_gpu::presentation::display::next_shape().index() as i32);
            let next = (1..=n).map(|k| (at + d.signum() * k).rem_euclid(n) as usize).find(|&k| Shape::ALL[k].verified());
            match next {
                Some(k) => shape(s, k),
                None => return,
            }
        }
        Item::WideUi => {
            use kelvaroq_gpu::presentation::display::{WideUi, next_wide_ui};
            let n = WideUi::ALL.len() as i32;
            wide_ui(
                s,
                (next_wide_ui().index() as i32 + d.signum()).rem_euclid(n) as usize,
            )
        }
        Item::Hdr => {
            use kelvaroq_gpu::presentation::hdr::{Mode, next_mode};
            hdr_mode(s, (next_mode().index() as i32 + d).rem_euclid(Mode::ALL.len() as i32) as usize)
        }
        Item::HdrPeak => {
            use kelvaroq_gpu::presentation::hdr::{PEAKS, next_peak};
            let at = PEAKS.iter().position(|&nits| nits == next_peak()).unwrap_or(0) as i32;
            hdr_peak(s, (at + d).rem_euclid(PEAKS.len() as i32) as usize)
        }
        Item::HdrPaper => {
            use kelvaroq_gpu::presentation::hdr::{PAPER_WHITES, next_paper};
            let at = PAPER_WHITES.iter().position(|&nits| nits == next_paper()).unwrap_or(0) as i32;
            hdr_paper(s, (at + d).rem_euclid(PAPER_WHITES.len() as i32) as usize)
        }
        Item::HdrBlack => {
            use kelvaroq_gpu::presentation::hdr::{BLACKS, next_black};
            let at = BLACKS.iter().position(|&units| units == next_black()).unwrap_or(0) as i32;
            hdr_black(s, (at + d).rem_euclid(BLACKS.len() as i32) as usize)
        }
        Item::Corner => profile::edit(|p| p.corner = (p.corner as i32 + d).rem_euclid(4) as usize),
        Item::BenchPlace => {
            let places = crate::settings::profile_text::BENCH_PLACES.len() as i32;
            profile::edit(|p| p.bench_place = (p.bench_place as i32 + d).rem_euclid(places) as usize)
        }
        Item::Perf => {
            overlay::perf::toggle();
            return;
        }
        Item::Bind(_) => {
            s.menu.slot = 1 - s.menu.slot;
            return;
        }
        Item::Hotkey => {
            s.menu.hotkey = Some(PanelKey::Advanced);
            return;
        }
        Item::CycleKey => {
            s.menu.hotkey = Some(PanelKey::Cycle);
            return;
        }
        Item::ResetKeys => {
            let context = s.menu.key_context;
            profile::edit(|p| p.layout_mut(context).reset_in(context))
        }
        Item::KeyContext => {
            let all = bindings::Context::ALL;
            s.menu.key_context = all[(s.menu.key_context as i32 + d).rem_euclid(all.len() as i32) as usize];
            s.menu.capture = None;
            return;
        }
        Item::KeyLayout => profile::edit(|p| layout(p, usize::from(model::key_layout(p) != Some(1)))),
        Item::PadButton(b) => {
            s.menu.pad_capture = Some(padmap::Capture { console: b });
            return;
        }
        Item::ResetPad => profile::edit(|p| p.pad.reset()),
        Item::PadHeading
        | Item::Missing(_)
        | Item::Heading(_)
        | Item::Kicker(_)
        | Item::RenderLine
        | Item::Limiter
        | Item::Apply => return,
        Item::RenderAt => {
            s.menu.page = 1;
            s.menu.rail = false;
            return;
        }
        Item::Unavailable(_) => {
            model::toggle_unavailable(s.menu.page);
            return;
        }
        Item::SoundDevice => sound_device(s, d),
        Item::SoundVolume | Item::SoundMute | Item::SoundChannels | Item::SoundLatency => {
            let (at, n) = match item {
                Item::SoundVolume => (i32::from(media::session::volume().unwrap_or(100) / 5), 21),
                Item::SoundMute => (i32::from(media::session::mute_unfocused()), 2),
                Item::SoundChannels => (
                    model::CHANNELS.iter().position(|&c| c == media::audio_endpoint::channels()).unwrap_or(0) as i32,
                    model::CHANNELS.len() as i32,
                ),
                _ => (
                    model::LATENCIES.iter().position(|&l| l == media::audio::latency()).unwrap_or(0) as i32,
                    model::LATENCIES.len() as i32,
                ),
            };
            let next = if item == Item::SoundVolume { (at + d).clamp(0, n - 1) } else { (at + d).rem_euclid(n) };
            sound(s, item, next as usize);
            return;
        }
    };
    if let Err(e) = result {
        s.menu.note = match item {
            Item::Display => {
                tracing::warn!("settings: display mode not changed: {e}");
                None
            }
            Item::Console
            | Item::Preset
            | Item::Vram
            | Item::AliasShare
            | Item::TextureBudget
            | Item::DlssFgRoute
            | Item::XefgMfg
            | Item::RayTracing
            | Item::RtOffLight
            | Item::ScreenEffect(_)
            | Item::Priority
            | Item::Cores
            | Item::Ecores
            | Item::PipelineWorkers
            | Item::KeepAwake
            | Item::MfgUnlocker
            | Item::Language(_)
            | Item::Aspect
            | Item::Shape
            | Item::WideUi
            | Item::Tearing
            | Item::Hdr
            | Item::HdrPeak
            | Item::HdrPaper
            | Item::HdrBlack
            | Item::SoundDevice
            | Item::AntiLag
            | Item::FrameWarp
            | Item::FrameWarpReach
            | Item::FrameWarpEdges
            | Item::Anisotropy
            | Item::DlssSharpener
            | Item::FgAuto
            | Item::CapFrames
            | Item::DlssRr => Some(refused(editor::path(), &e)),
            _ => Some(refused(profile::path(), &e)),
        };
    }
}

fn sound(s: &mut State, item: Item, k: usize) {
    use crate::modules::media::{audio, audio_endpoint, session};
    if let Some(why) = model::reason(s, item) {
        s.menu.note = Some(why);
        return;
    }
    let result = match item {
        Item::SoundVolume => {
            let v = (k.min(20) * 5) as u8;
            editor::audio_fields(&s.opts, &[("volume", serde_json::json!(v))]).map(|()| session::set_volume(v))
        }
        Item::SoundMute => {
            let on = k == 1;
            editor::audio_fields(&s.opts, &[("mute_unfocused", serde_json::json!(on))]).map(|()| session::set_mute_unfocused(on))
        }
        Item::SoundChannels => {
            let c = model::CHANNELS[k.min(model::CHANNELS.len() - 1)];
            editor::audio_fields(&s.opts, &[("channels", serde_json::json!(c.word()))]).map(|()| audio_endpoint::set_channels(c))
        }
        Item::SoundLatency => {
            let l = model::LATENCIES[k.min(model::LATENCIES.len() - 1)];
            editor::audio_fields(&s.opts, &[("latency", serde_json::json!(l.word()))]).map(|()| audio::set_latency(l))
        }
        _ => return,
    };
    if let Err(e) = result {
        s.menu.note = Some(refused(editor::path(), &e));
    }
}

fn pad_choice(s: &mut State, item: Item, k: usize) {
    if let Some(why) = model::reason(s, item) {
        s.menu.note = Some(why);
        return;
    }
    let result = profile::edit(|p| match item {
        Item::Prompts => p.prompts = PromptStyle::ALL[k.min(PromptStyle::ALL.len() - 1)],
        Item::PadTriggers => p.dualsense.adaptive_triggers = k == 1,
        Item::PadIntensity => {
            if p.dualsense.adaptive_triggers {
                p.dualsense.trigger_intensity = PadEffectSettings::STEPS[k.min(PadEffectSettings::STEPS.len() - 1)];
            }
        }
        Item::PadLight => p.dualsense.light_bar = k == 1,
        Item::PadHaptics => p.dualsense.haptics = k == 1,
        Item::PadVibration => {
            p.dualsense.vibration_intensity = PadEffectSettings::STEPS[k.min(PadEffectSettings::STEPS.len() - 1)];
        }
        _ => {}
    });
    if let Err(e) = result {
        s.menu.note = Some(refused(profile::path(), &e));
    }
}

fn sound_device(s: &State, d: i32) -> std::io::Result<()> {
    use crate::modules::media::{audio_endpoint, session};
    let outputs = session::outputs();
    let at = audio_endpoint::chosen()
        .and_then(|(id, _)| outputs.iter().position(|(o, _)| o.eq_ignore_ascii_case(&id)))
        .map_or(0, |i| i + 1);
    let n = outputs.len() as i32 + 1;
    let pick = ((at as i32 + d).rem_euclid(n) as usize).checked_sub(1).map(|i| &outputs[i]);
    let fields = match pick {
        Some((id, name)) => [("device", serde_json::json!(id)), ("device_name", serde_json::json!(name))],
        None => [("device", serde_json::json!("default")), ("device_name", serde_json::Value::Null)],
    };
    editor::audio_fields(&s.opts, &fields)?;
    audio_endpoint::set_device(pick.map(|(id, name)| (id.as_str(), name.as_str())));
    Ok(())
}

fn chip(item: Item, k: usize, p: &mut profile::Profile) -> bool {
    match item {
        Item::SimpleTopCenter => p.simple_top_center = k == 1,
        Item::View => p.advanced = k == 1,
        Item::SimpleClose => p.simple_close = k == 1,
        Item::SimpleBackground => p.simple_background = k == 1,
        Item::PrepOverlay if k < 2 => p.prep_fullscreen = k == 1,
        Item::BenchSize => p.bench_full = k == 1,
        Item::IgnoreKbm => p.ignore_kbm = k == 1,
        Item::MouseEnabled => p.mouse.enabled = k == 1,
        Item::MouseInvert => p.mouse.invert_y = k == 1,
        Item::WheelInvert => p.mouse.wheel_invert = k == 1,
        Item::WheelZoom => p.mouse.wheel_zoom = k == 1,
        Item::NativeKbm => p.native.enabled = k == 1,
        Item::VehicleCamera => {
            use crate::settings::profile_text::VehicleCamera;
            p.mouse.vehicle_camera = VehicleCamera::ALL[k.min(VehicleCamera::ALL.len() - 1)];
        }
        Item::Dlc => p.dlc.enabled = k == 1,
        Item::DlcAddon(i) => p.dlc.set(usize::from(i), k == 1),
        Item::PadMenu => {
            use crate::settings::profile_text::MenuOpen;
            p.menu_open = MenuOpen::ALL[k.min(MenuOpen::ALL.len() - 1)];
        }
        _ => return false,
    }
    true
}

fn layout(p: &mut profile::Profile, k: usize) {
    if k == 1 {
        p.keys = crate::settings::bindings::Bindings::action();
        p.mouse.enabled = true;
    } else {
        p.keys = crate::settings::bindings::Bindings::classic();
    }
}

fn fg_route(s: &mut State, on: bool) -> std::io::Result<()> {
    let mut l = s.menu.launch.unwrap_or_else(editor::startup);
    if l.fg_route == on {
        return Ok(());
    }
    l.fg_route = on;
    editor::launch(&s.opts, "dlss_fg_rtx2030", serde_json::json!(on))?;
    s.menu.launch = Some(l);
    tracing::info!(on, "settings menu: DLSS frame generation on an RTX 20 or 30 at the next start");
    Ok(())
}

fn xefg_mfg(s: &mut State, on: bool) -> std::io::Result<()> {
    let mut l = s.menu.launch.unwrap_or_else(editor::startup);
    let off = !on;
    if l.xefg_mfg_off == off {
        return Ok(());
    }
    l.xefg_mfg_off = off;
    editor::launch(&s.opts, "xefg_mfg", serde_json::json!(on))?;
    s.menu.launch = Some(l);
    tracing::info!(on, "settings menu: XeSS frame generation at 3x and 4x at the next start");
    Ok(())
}

fn ray_tracing(s: &mut State, on: bool) -> std::io::Result<()> {
    let mut l = s.menu.launch.unwrap_or_else(editor::startup);
    if l.rt_off == !on {
        return Ok(());
    }
    l.rt_off = !on;
    editor::launch(
        &s.opts,
        "ray_tracing_mode",
        serde_json::json!(if on { "dxr" } else { "off" }),
    )?;
    update_launch(s, l);
    tracing::info!(on, "settings menu: host ray tracing at the next start");
    Ok(())
}

fn rt_off_light(s: &mut State, off: bool) -> std::io::Result<()> {
    let mut next = s.menu.launch.unwrap_or_else(editor::startup);
    if next.light_off != off {
        let word = editor::RT_OFF_LIGHTS[usize::from(off)];
        editor::launch(&s.opts, "rt_off_light", serde_json::json!(word))?;
        next.light_off = off;
        s.menu.launch = Some(next);
    }
    Ok(())
}

fn screen_effect(s: &mut State, at: u8, kept: bool) -> std::io::Result<()> {
    let at = usize::from(at);
    let mut l = s.menu.launch.unwrap_or_else(editor::startup);
    let Some(key) = l.set_effect(at, kept) else {
        return Ok(());
    };
    editor::launch(&s.opts, key, serde_json::json!(kept))?;
    update_launch(s, l);
    if super::effects::live_row(at) {
        tracing::info!(effect = key, kept, "settings menu: a screen effect, live");
    } else {
        tracing::info!(
            effect = key,
            kept,
            "settings menu: a screen effect at the next start"
        );
    }
    Ok(())
}

fn anti_lag(s: &State, on: bool) -> std::io::Result<()> {
    editor::anti_lag(&s.opts, on)?;
    kelvaroq_gpu::presentation::antilag::set(on);
    tracing::info!(on, "settings menu: AMD Anti-Lag 2");
    Ok(())
}

fn frame_warp(s: &State, on: bool) -> std::io::Result<()> {
    editor::frame_warp(&s.opts, editor::frame_warp_field(on))?;
    crate::framewarp::set_setting(on);
    tracing::info!(on, "settings menu: Frame Warp");
    Ok(())
}

fn frame_warp_reach(s: &State, k: usize) -> std::io::Result<()> {
    let Some(&tenths) = crate::framewarp::REACHES.get(k) else {
        return Ok(());
    };
    editor::frame_warp(&s.opts, editor::frame_warp_reach_field(tenths))?;
    crate::framewarp::set_reach(tenths);
    tracing::info!(tenths, "settings menu: Frame Warp's turn limit");
    Ok(())
}

fn frame_warp_edges(s: &State, k: usize) -> std::io::Result<()> {
    let Some(&edges) = crate::framewarp::Edges::ALL.get(k) else {
        return Ok(());
    };
    editor::frame_warp(&s.opts, editor::frame_warp_edges_field(edges))?;
    crate::framewarp::set_edges(edges);
    tracing::info!(edges = edges.word(), "settings menu: Frame Warp's edges");
    Ok(())
}

fn anisotropic_filtering(s: &State, k: usize) -> std::io::Result<()> {
    use kelvaroq_gpu::textures::anisotropy::{self, Level};
    let Some(&level) = Level::ALL.get(k) else {
        return Ok(());
    };
    editor::anisotropy(&s.opts, level)?;
    anisotropy::set(level);
    tracing::info!(level = level.word(), "settings menu: anisotropic filtering");
    Ok(())
}

fn dlss_sharpener(s: &State, k: usize) -> std::io::Result<()> {
    use kelvaroq_gpu::presentation::upscale::sharpen::{self, Sharpener};
    let Some(&sharpener) = Sharpener::ALL.get(k) else {
        return Ok(());
    };
    editor::dlss_sharpener(&s.opts, sharpener)?;
    sharpen::set(sharpener);
    tracing::info!(
        sharpener = sharpener.word(),
        "settings menu: DLSS's sharpener"
    );
    Ok(())
}

fn fg_auto(s: &State, on: bool) -> std::io::Result<()> {
    editor::fg_auto(&s.opts, on)?;
    kelvaroq_gpu::presentation::framegen::automatic::set_setting(on);
    tracing::info!(on, "settings menu: frame generation's automatic mode");
    Ok(())
}

fn cap_frames(s: &State, displayed: bool) -> std::io::Result<()> {
    editor::cap_frames(&s.opts, displayed)?;
    kelvaroq_gpu::submission::frame::set_cap_frames(displayed);
    tracing::info!(displayed, "settings menu: the frames the frame-rate limit counts");
    Ok(())
}

fn dlss_rr(s: &State, on: bool) -> std::io::Result<()> {
    editor::dlss_rr(&s.opts, on)?;
    kelvaroq_gpu::presentation::upscale::rr::set_setting(on);
    tracing::info!(on, "settings menu: DLSS Ray Reconstruction");
    Ok(())
}

fn shape(s: &State, k: usize) -> std::io::Result<()> {
    use kelvaroq_gpu::presentation::display::{self, Shape};
    let Some(&next) = Shape::ALL.get(k) else { return Ok(()) };
    editor::display_field(&s.opts, "shape", serde_json::json!(next.word()))?;
    display::set_next_shape(next);
    tracing::info!(shape = next.word(), "settings menu: the output shape at the next start");
    Ok(())
}

fn set_tearing(s: &State, allowed: bool) -> std::io::Result<()> {
    editor::display_field(&s.opts, "tearing", serde_json::Value::Bool(allowed))?;
    kelvaroq_gpu::presentation::display::tearing::set_next(allowed);
    Ok(())
}

fn wide_ui(s: &State, k: usize) -> std::io::Result<()> {
    use kelvaroq_gpu::presentation::display::{self, WideUi};
    let Some(&next) = WideUi::ALL.get(k) else {
        return Ok(());
    };
    editor::display_field(&s.opts, "wide_ui", serde_json::json!(next.word()))?;
    display::set_next_wide_ui(next);
    tracing::info!(
        choice = next.word(),
        "settings menu: the interface on a wide shape at the next start"
    );
    Ok(())
}

fn hdr_mode(s: &State, k: usize) -> std::io::Result<()> {
    use kelvaroq_gpu::presentation::hdr::{self, Mode};
    let Some(&next) = Mode::ALL.get(k) else { return Ok(()) };
    let (key, value) = editor::hdr_field(next);
    editor::display_field(&s.opts, key, value)?;
    hdr::set_next_mode(next);
    tracing::info!(hdr = next.word(), "settings menu: HDR at the next start");
    Ok(())
}

fn hdr_peak(s: &State, k: usize) -> std::io::Result<()> {
    use kelvaroq_gpu::presentation::hdr;
    let Some(&nits) = hdr::PEAKS.get(k) else { return Ok(()) };
    let (key, value) = editor::hdr_peak_field(nits);
    editor::display_field(&s.opts, key, value)?;
    hdr::set_next_peak(nits);
    tracing::info!(nits, "settings menu: the HDR peak at the next start");
    Ok(())
}

fn hdr_paper(s: &State, k: usize) -> std::io::Result<()> {
    use kelvaroq_gpu::presentation::hdr;
    let Some(&nits) = hdr::PAPER_WHITES.get(k) else { return Ok(()) };
    let (key, value) = editor::hdr_paper_white_field(nits);
    editor::display_field(&s.opts, key, value)?;
    hdr::set_next_paper(nits);
    tracing::info!(nits, "settings menu: the HDR paper white at the next start");
    Ok(())
}

fn hdr_black(s: &State, k: usize) -> std::io::Result<()> {
    use kelvaroq_gpu::presentation::hdr;
    let Some(&units) = hdr::BLACKS.get(k) else { return Ok(()) };
    let (key, value) = editor::hdr_black_field(units);
    editor::display_field(&s.opts, key, value)?;
    hdr::set_next_black(units);
    tracing::info!(units, "settings menu: the HDR black level at the next start");
    Ok(())
}

fn select(s: &mut State, item: Item) {
    if matches!(
        item,
        Item::Heading(_) | Item::Kicker(_) | Item::RenderLine | Item::Limiter
    ) {
        return;
    }
    if let Some(why) = reconstruction::reason(s, item) {
        s.menu.note = Some(why);
        return;
    }
    if let Item::Bind(a) = item {
        s.menu.capture = Some(Capture::new(a, s.menu.slot));
    } else if item == Item::Apply {
        commit(s, "the Apply row");
    } else if let Item::Setting(i) = item
        && model::listed(&s.opts[i])
    {
        open_list(s, i);
    } else {
        if item == Item::Display {
            tracing::info!("settings menu: the Display mode row chosen (confirm, or a click on the row)");
        }
        step(s, item, 1);
    }
}

fn reveal(s: &mut State, n: usize) {
    let p = s.menu.page;
    let at = s.menu.at[p];
    s.menu.first[p] = s.menu.first[p]
        .clamp(at.saturating_sub(VISIBLE - 1), at)
        .min(n.saturating_sub(VISIBLE));
}

fn open_search(s: &mut State, pad: bool) {
    if let Some(found) = s.menu.search.as_mut() {
        if pad {
            found.pad = true;
            found.keyboard = Some(found.keyboard.unwrap_or(0));
        }
        return;
    }
    let from = s.menu.page;
    s.menu.search = Some(search::Search::new(from, pad));
    s.menu.page = SEARCH;
    s.menu.at[SEARCH] = 0;
    s.menu.first[SEARCH] = 0;
    s.menu.rail = false;
    s.menu.leave_foot();
    s.menu.note = None;
    TYPING.store(true, std::sync::atomic::Ordering::Relaxed);
    tracing::info!(pad, "settings menu: search opened");
}

fn leave_search(s: &mut State) {
    if let Some(found) = s.menu.search.take() {
        s.menu.page = found.from;
        TYPING.store(false, std::sync::atomic::Ordering::Relaxed);
        tracing::info!(found = found.found(), "settings menu: search closed");
    }
}

pub(super) fn update_launch(s: &mut State, next: editor::Launch) {
    let previous = s.menu.launch.replace(next).unwrap_or_else(editor::startup);
    super::effects::follow(next);
    if previous.rt_off != next.rt_off
        && let Some(found) = &s.menu.search
    {
        let focus = found.rows.get(s.menu.at[SEARCH]).copied();
        let query = found.query.clone();
        set_query(s, query);
        if let Some(item) = focus
            && let Some(found) = &s.menu.search
            && let Some(at) = found.rows.iter().position(|&row| row == item)
        {
            s.menu.at[SEARCH] = at;
        }
    }
}

fn set_query(s: &mut State, query: String) {
    let rows = search::find(s, &query);
    let focus = usize::from(!rows.is_empty());
    if let Some(found) = s.menu.search.as_mut() {
        found.query = query;
        found.rows = rows;
    }
    s.menu.at[SEARCH] = focus;
    s.menu.first[SEARCH] = 0;
}

fn press_key(s: &mut State, k: usize) {
    let Some(found) = s.menu.search.as_mut() else { return };
    found.pad = true;
    let mut query = found.query.clone();
    match search::KEYS.get(k).copied() {
        Some(search::DONE) => {
            found.keyboard = None;
            return;
        }
        Some(search::ERASE) => {
            query.pop();
        }
        Some(search::SPACE) => query.push(' '),
        Some(key) => query.extend(key.chars().flat_map(char::to_lowercase)),
        None => return,
    }
    if query.chars().count() <= search::LONGEST {
        set_query(s, query);
    }
}

fn search_keys(s: &mut State, pressed: u32, keys: &[u8], fresh: &[u8]) -> bool {
    let held = |list: &[u8]| keys.iter().any(|k| list.contains(k));
    let (ctrl, alt, shift) = (held(&[0x11, 0xA2, 0xA3]), held(&[0x12, 0xA4, 0xA5]), held(&[0x10, 0xA0, 0xA1]));
    if s.menu.capture.is_some() || s.menu.hotkey.is_some() || s.menu.pad_capture.is_some() || s.menu.dropdown.is_some() {
        return false;
    }
    if pressed & FIND != 0 {
        if let Some(found) = s.menu.search.as_mut().filter(|found| found.keyboard.is_some()) {
            found.keyboard = None;
        } else {
            open_search(s, true);
        }
        return true;
    }
    if ctrl && !alt && fresh.contains(&b'F') {
        open_search(s, false);
        return true;
    }
    if s.menu.search.is_none() {
        if !ctrl && !alt && fresh.iter().any(|k| matches!(k, 0xBF | 0x6F)) {
            open_search(s, false);
            return true;
        }
        return false;
    }
    if ctrl || alt {
        return false;
    }
    let Some(found) = s.menu.search.as_mut() else { return false };
    let mut query = found.query.clone();
    let mut changed = false;
    for &vk in fresh {
        if vk == 0x08 {
            changed |= query.pop().is_some();
        } else if let Some(c) = search::typed(vk, shift)
            && query.chars().count() < search::LONGEST
        {
            query.push(c);
            changed = true;
        }
    }
    if !changed {
        return false;
    }
    found.pad = false;
    set_query(s, query);
    true
}

fn search_actions(s: &mut State, act: u32, click: Option<Hit>, list: &[Item]) -> bool {
    if s.menu.on_foot() {
        return false;
    }
    if let Some(hit) = click {
        match hit {
            Hit::Field => {
                if let Some(found) = s.menu.search.as_mut()
                    && found.pad
                {
                    found.keyboard = Some(found.keyboard.unwrap_or(0));
                }
            }
            Hit::Key(k) => {
                if let Some(found) = s.menu.search.as_mut() {
                    found.keyboard = Some(k);
                }
                press_key(s, k);
            }
            Hit::Tab(i) => {
                let page = s.menu.search.as_ref().and_then(|found| found.pages().get(i).copied());
                if let Some(at) = page.and_then(|page| list.iter().position(|item| *item == Item::Heading(page))) {
                    s.menu.at[SEARCH] = (at + 1).min(list.len() - 1);
                    s.menu.first[SEARCH] = at;
                    reveal(s, list.len());
                }
            }
            Hit::Row(i) | Hit::Step(i, _) | Hit::Choice(i, _) if matches!(list.get(i), Some(Item::Heading(_))) => {}
            Hit::Quit => {
                leave_search(s);
                return false;
            }
            _ => return false,
        }
        return true;
    }
    let Some(found) = s.menu.search.as_mut() else { return false };
    if act & BACK != 0 {
        if found.query.is_empty() {
            leave_search(s);
        } else {
            if found.pad {
                found.keyboard = Some(found.keyboard.unwrap_or(0));
            }
            set_query(s, String::new());
        }
        return true;
    }
    if let Some(k) = found.keyboard {
        let (cols, n) = (search::COLUMNS as i32, search::KEYS.len() as i32);
        let k = k as i32;
        let to = if act & LEFT != 0 {
            Some(k - k % cols + (k % cols - 1).rem_euclid(cols))
        } else if act & RIGHT != 0 {
            Some(k - k % cols + (k % cols + 1).rem_euclid(cols))
        } else if act & UP != 0 {
            Some((k - cols).rem_euclid(n))
        } else if act & DOWN != 0 {
            Some((k + cols).rem_euclid(n))
        } else {
            None
        };
        if let Some(to) = to {
            found.keyboard = Some(to as usize);
        } else if act & CONFIRM != 0 {
            press_key(s, k as usize);
        } else if act & CLEAR != 0 {
            let mut query = found.query.clone();
            if query.pop().is_some() {
                set_query(s, query);
            }
        }
        return act & (UP | DOWN | LEFT | RIGHT | CONFIRM | CLEAR | DEFAULT | FIRST | LAST | PREV_PAGE | NEXT_PAGE) != 0;
    }
    let n = list.len();
    let movement = act & (UP | DOWN | FIRST | LAST | PREV_PAGE | NEXT_PAGE);
    if movement == 0 {
        return false;
    }
    if n == 0 {
        return true;
    }
    let at = s.menu.at[SEARCH].min(n - 1) as i32;
    let back = act & (UP | PREV_PAGE) != 0;
    let to = if act & (PREV_PAGE | NEXT_PAGE) != 0 {
        let headings: Vec<usize> = (0..n).filter(|&i| matches!(list[i], Item::Heading(_))).collect();
        let mine = headings.iter().rposition(|&h| h as i32 <= at).unwrap_or(0);
        let next = if back { (mine + headings.len() - 1) % headings.len() } else { (mine + 1) % headings.len() };
        headings[next] as i32 + 1
    } else if act & FIRST != 0 {
        1
    } else if act & LAST != 0 {
        n as i32 - 1
    } else {
        let dir = if back { -1 } else { 1 };
        let mut to = (at + dir).rem_euclid(n as i32);
        if matches!(list[to as usize], Item::Heading(_)) {
            to = (to + dir).rem_euclid(n as i32);
        }
        to
    };
    let to = (to.max(0) as usize).min(n - 1);
    s.menu.at[SEARCH] = to;
    reveal(s, n);
    if s.menu.first[SEARCH] == to && to > 0 && matches!(list[to - 1], Item::Heading(_)) {
        s.menu.first[SEARCH] = to - 1;
    }
    true
}

fn actions(s: &mut State, act: u32, click: Option<Hit>, wheel: i32) {
    super::graphics::reread(s, true);
    let p = s.menu.page;
    let list = items(s, p);
    let n = list.len();
    if p != SEARCH && matches!(list.get(s.menu.at[p]), Some(Item::Kicker(_))) && s.menu.at[p] + 1 < n {
        s.menu.at[p] += 1;
    }
    let at = s.menu.at[p];
    let item = list.get(at).copied();
    s.menu.note = None;
    if list_actions(s, act, click, wheel) {
        return;
    }
    if s.menu.search.is_some() && search_actions(s, act, click, &list) {
        return;
    }
    if let Some(hit) = click {
        if !matches!(hit, Hit::Quit | Hit::QuitAnswer(_) | Hit::Card) {
            s.menu.quit = Quit::Off;
        }
        if !matches!(hit, Hit::Relaunch | Hit::RelaunchAnswer(_) | Hit::Card) {
            s.menu.relaunch = Quit::Off;
        }
        if hit != Hit::Card {
            s.menu.changes = Held::Off;
        }
        match hit {
            Hit::Quit => {
                s.menu.rail = true;
                s.menu.relaunch = Quit::Off;
                s.menu.quit = Quit::Asking { yes: false };
            }
            Hit::QuitAnswer(true) => quit(s),
            Hit::QuitAnswer(false) => s.menu.quit = Quit::Focused,
            Hit::Relaunch => {
                s.menu.rail = true;
                s.menu.quit = Quit::Off;
                s.menu.relaunch = Quit::Asking { yes: false };
            }
            Hit::RelaunchAnswer(true) => relaunch(s),
            Hit::RelaunchAnswer(false) => s.menu.relaunch = Quit::Focused,
            Hit::Waiting(apply) => {
                s.menu.rail = true;
                if apply {
                    give_held(s, "the rail's Apply");
                } else {
                    drop_held(s);
                }
            }
            Hit::Close | Hit::Outside => close(s),
            Hit::Tab(i) => {
                s.menu.page = i;
                s.menu.rail = false;
            }
            Hit::Choice(i, k) if i < n => {
                s.menu.at[p] = i;
                s.menu.rail = false;
                match list[i] {
                    item if s.menu.explicit && model::held_row(item) => match reconstruction::reason(s, item) {
                        Some(why) => s.menu.note = Some(why),
                        None if !row_free(item, k) => s.menu.note = Some(model::untested_reason()),
                        None => hold_row(s, item, k),
                    },
                    Item::Setting(o) if model::slider(&s.opts[o]) => {
                        let opt = &s.opts[o];
                        let to = (0..=k.min(opt.def.choices.len() - 1)).rev().find(|&j| model::choice_reason(s, opt, j).is_none());
                        if let Some(to) = to {
                            choose(s, o, Some(to));
                        }
                    }
                    Item::Setting(o) if k <= s.opts[o].def.choices.len() => choose(s, o, k.checked_sub(1)),
                    item @ Item::Bind(_) => {
                        s.menu.slot = k.min(1);
                        select(s, item);
                    }
                    item @ Item::PadButton(_) => select(s, item),
                    item @ (Item::SoundVolume | Item::SoundMute | Item::SoundChannels | Item::SoundLatency) => {
                        sound(s, item, k)
                    }
                    Item::Shape if model::reason(s, Item::Shape).is_none() => {
                        if !kelvaroq_gpu::presentation::display::Shape::ALL.get(k).is_some_and(|shape| shape.verified()) {
                            s.menu.note = Some(model::untested_reason());
                        } else if let Err(e) = shape(s, k) {
                            s.menu.note = Some(refused(editor::path(), &e));
                        }
                    }
                    Item::Tearing if model::reason(s, Item::Tearing).is_none() => {
                        if let Err(e) = set_tearing(s, k == 1) {
                            s.menu.note = Some(refused(editor::path(), &e));
                        }
                    }
                    Item::WideUi if model::reason(s, Item::WideUi).is_none() => {
                        if let Err(e) = wide_ui(s, k) {
                            s.menu.note = Some(refused(editor::path(), &e));
                        }
                    }
                    Item::KeyLayout if model::reason(s, Item::KeyLayout).is_none() => {
                        if let Err(e) = profile::edit(|p| layout(p, k)) {
                            s.menu.note = Some(refused(profile::path(), &e));
                        }
                    }
                    Item::KeyContext if model::reason(s, Item::KeyContext).is_none() => {
                        s.menu.key_context = bindings::Context::ALL[k.min(bindings::Context::ALL.len() - 1)];
                        s.menu.capture = None;
                    }
                    Item::AntiLag => {
                        if let Err(e) = anti_lag(s, k == 1) {
                            s.menu.note = Some(refused(editor::path(), &e));
                        }
                    }
                    item @ (Item::FrameWarp | Item::FrameWarpReach | Item::FrameWarpEdges) => {
                        let written = match item {
                            Item::FrameWarp => frame_warp(s, k == 1),
                            Item::FrameWarpReach => frame_warp_reach(s, k),
                            _ => frame_warp_edges(s, k),
                        };
                        if let Err(e) = written {
                            s.menu.note = Some(refused(editor::path(), &e));
                        }
                    }
                    Item::Anisotropy => match model::reason(s, Item::Anisotropy) {
                        Some(why) => s.menu.note = Some(why),
                        None => {
                            if let Err(e) = anisotropic_filtering(s, k) {
                                s.menu.note = Some(refused(editor::path(), &e));
                            }
                        }
                    },
                    Item::DlssSharpener => match model::reason(s, Item::DlssSharpener) {
                        Some(why) => s.menu.note = Some(why),
                        None => {
                            if let Err(e) = dlss_sharpener(s, k) {
                                s.menu.note = Some(refused(editor::path(), &e));
                            }
                        }
                    },
                    Item::FgAuto => match model::reason(s, Item::FgAuto) {
                        Some(why) => s.menu.note = Some(why),
                        None => {
                            if let Err(e) = fg_auto(s, k == 1) {
                                s.menu.note = Some(refused(editor::path(), &e));
                            }
                        }
                    },
                    Item::CapFrames => match model::reason(s, Item::CapFrames) {
                        Some(why) => s.menu.note = Some(why),
                        None => {
                            if let Err(e) = cap_frames(s, k == 0) {
                                s.menu.note = Some(refused(editor::path(), &e));
                            }
                        }
                    },
                    Item::DlssRr => match reconstruction::reason(s, Item::DlssRr) {
                        Some(why) => s.menu.note = Some(why),
                        None => {
                            if let Err(e) = reconstruction::set(s, k == 1) {
                                s.menu.note = Some(refused(editor::path(), &e));
                            }
                        }
                    },
                    item @ (Item::View
                    | Item::SimpleClose
                    | Item::SimpleBackground
                    | Item::SimpleTopCenter
                    | Item::PrepOverlay
                    | Item::BenchSize
                    | Item::IgnoreKbm
                    | Item::MouseEnabled
                    | Item::MouseInvert
                    | Item::WheelInvert
                    | Item::WheelZoom
                    | Item::NativeKbm
                    | Item::VehicleCamera
                    | Item::PadMenu
                    | Item::Dlc
                    | Item::DlcAddon(_))
                        if model::reason(s, item).is_none() =>
                    {
                        if let Err(e) = profile::edit(|p| {
                            chip(item, k, p);
                        }) {
                            s.menu.note = Some(refused(profile::path(), &e));
                        }
                    }
                    item @ (Item::Prompts
                    | Item::PadTriggers
                    | Item::PadIntensity
                    | Item::PadLight
                    | Item::PadHaptics
                    | Item::PadVibration) => pad_choice(s, item, k),
                    item @ (Item::Hdr | Item::HdrPeak | Item::HdrPaper | Item::HdrBlack) => match model::reason(s, item) {
                        Some(why) => s.menu.note = Some(why),
                        None => {
                            let written = match item {
                                Item::Hdr => hdr_mode(s, k),
                                Item::HdrPeak => hdr_peak(s, k),
                                Item::HdrPaper => hdr_paper(s, k),
                                _ => hdr_black(s, k),
                            };
                            if let Err(e) = written {
                                s.menu.note = Some(refused(editor::path(), &e));
                            }
                        }
                    },
                    Item::DlssFgRoute => match model::reason(s, Item::DlssFgRoute) {
                        Some(why) => s.menu.note = Some(why),
                        None => {
                            if let Err(e) = fg_route(s, k == 1) {
                                s.menu.note = Some(refused(editor::path(), &e));
                            }
                        }
                    },
                    Item::XefgMfg => match model::reason(s, Item::XefgMfg) {
                        Some(why) => s.menu.note = Some(why),
                        None => {
                            if let Err(e) = xefg_mfg(s, k == 1) {
                                s.menu.note = Some(refused(editor::path(), &e));
                            }
                        }
                    },
                    item @ (Item::RayTracing | Item::RtOffLight) => match model::reason(s, item) {
                        Some(why) => s.menu.note = Some(why),
                        None => {
                            let written = if item == Item::RtOffLight {
                                rt_off_light(s, k == 1)
                            } else {
                                ray_tracing(s, k == 1)
                            };
                            if let Err(e) = written {
                                s.menu.note = Some(refused(editor::path(), &e));
                            }
                        }
                    },
                    Item::ScreenEffect(at) => match model::reason(s, Item::ScreenEffect(at)) {
                        Some(why) => s.menu.note = Some(why),
                        None => {
                            if let Err(e) = screen_effect(s, at, k == 1) {
                                s.menu.note = Some(refused(editor::path(), &e));
                            }
                        }
                    },
                    item @ (Item::Priority
                    | Item::Cores
                    | Item::Ecores
                    | Item::PipelineWorkers
                    | Item::KeepAwake
                    | Item::MfgUnlocker) => match model::reason(s, item) {
                        Some(why) => s.menu.note = Some(why),
                        None => {
                            if let Err(e) = performance_row(s, item, k) {
                                s.menu.note = Some(refused(editor::path(), &e));
                            }
                        }
                    },
                    _ => {}
                }
            }
            Hit::Row(i) | Hit::Step(i, _) if i < n => {
                s.menu.at[p] = i;
                s.menu.rail = false;
                if let Hit::Step(_, d) = hit {
                    if list[i] == Item::Display {
                        tracing::info!(d, "settings menu: the Display mode row stepped by a click on its arrows");
                    }
                    step(s, list[i], d);
                } else {
                    select(s, list[i]);
                }
            }
            Hit::Scroll(v) => s.menu.first[p] = usize::from(v) * n.saturating_sub(VISIBLE) / 1000,
            _ => {}
        }
        return;
    }
    if wheel != 0 {
        s.menu.first[p] = (s.menu.first[p] as i32 - wheel * 3).clamp(0, n.saturating_sub(VISIBLE) as i32) as usize;
        return;
    }
    let mut rail = RailAt { page: p, rail: s.menu.rail, quit: s.menu.quit, relaunch: s.menu.relaunch, held: s.menu.changes };
    let before = rail;
    let waiting = s.menu.explicit && s.menu.staged.waiting();
    match rail_action(&mut rail, act, TABS.len(), waiting) {
        RailDone::Close => {
            close(s);
            return;
        }
        RailDone::Quit => {
            quit(s);
            return;
        }
        RailDone::Relaunch => {
            relaunch(s);
            return;
        }
        RailDone::Apply => {
            give_held(s, "the rail's Apply");
            return;
        }
        RailDone::Cancel => {
            drop_held(s);
            return;
        }
        RailDone::Taken => {
            (s.menu.page, s.menu.rail, s.menu.quit, s.menu.relaunch, s.menu.changes) =
                (rail.page, rail.rail, rail.quit, rail.relaunch, rail.held);
            if (rail.quit, rail.relaunch, rail.held) != (before.quit, before.relaunch, before.held) {
                tracing::info!(quit = ?rail.quit, restart = ?rail.relaunch, held = ?rail.held, "settings menu: the rail's buttons");
            }
            return;
        }
        RailDone::List => {}
    }
    let dir = if act & (UP | LEFT | PREV_PAGE) != 0 { -1 } else { 1 };
    let Some(item) = item else {
        return;
    };
    if act & (FIRST | LAST | UP | DOWN) != 0 {
        s.menu.at[p] = if act & FIRST != 0 {
            0
        } else if act & LAST != 0 {
            n - 1
        } else {
            (at as i32 + dir).rem_euclid(n as i32) as usize
        };
        let list = items(s, p);
        if let Some(Item::Kicker(_)) = list.get(s.menu.at[p]) {
            let dir = if act & (UP | LAST) != 0 { -1 } else { 1 };
            s.menu.at[p] = (s.menu.at[p] as i32 + dir).rem_euclid(n as i32) as usize;
        }
        reveal(s, n);
    } else if act & (LEFT | RIGHT) != 0 {
        if item == Item::Display {
            tracing::info!(act = format_args!("{act:#x}"), "settings menu: the Display mode row stepped by a direction (keys, pad or wheel)");
        }
        step(s, item, dir);
    } else if act & CONFIRM != 0 {
        select(s, item);
    } else if act & (DEFAULT | CLEAR) != 0 && reconstruction::reason(s, item).is_none() {
        match item {
            Item::Setting(i) => choose(s, i, None),
            Item::Bind(a) => {
                let (slot, context) = (s.menu.slot, s.menu.key_context);
                let result = profile::edit(|p| {
                    if act & CLEAR != 0 {
                        p.layout_mut(context).clear(a, slot);
                    } else {
                        p.layout_mut(context).reset_action_in(a, context);
                    }
                });
                if let Err(e) = result {
                    s.menu.note = Some(refused(profile::path(), &e));
                }
            }
            Item::PadButton(b) if act & DEFAULT != 0 => {
                if let Err(e) = profile::edit(|p| p.pad.reset_one(b)) {
                    s.menu.note = Some(refused(profile::path(), &e));
                }
            }
            _ => {}
        }
    }
}

fn capture(s: &mut State, vk: u8, swap: bool) {
    if let Some(which) = s.menu.hotkey {
        if vk == 0x1b {
            s.menu.hotkey = None;
            return;
        }
        let name = bindings::key_name(vk);
        let p = profile::current();
        let (other, what) = match which {
            PanelKey::Cycle => (p.hotkey, "the key that cycles the panel"),
            PanelKey::Advanced => (p.cycle_key, "the advanced panel's key"),
        };
        if bindings::Context::ALL.into_iter().any(|c| profile::panel_key_refused(vk, other, p.layout(c))) {
            tracing::info!(
                "settings menu: {name} refused as {what} (it takes Insert, F1 to F6, F9, F12 to F24 or a punctuation key, none of the stand-in pad's nor the panel's other key)"
            );
            s.menu.note = Some(tr("panel.key_refused"));
            return;
        }
        match profile::edit(|p| match which {
            PanelKey::Cycle => p.cycle_key = vk,
            PanelKey::Advanced => p.hotkey = vk,
        }) {
            Ok(()) => {
                tracing::info!("settings menu: {what} is now {name} ({})", profile::path().display());
                s.menu.held |= match which {
                    PanelKey::Cycle => PANEL,
                    PanelKey::Advanced => CYCLE,
                };
                s.menu.note = None;
            }
            Err(e) => s.menu.note = Some(refused(profile::path(), &e)),
        }
        s.menu.hotkey = None;
        return;
    }
    let Some(cap) = s.menu.capture.as_mut() else {
        return;
    };
    let (action, slot, context) = (cap.action, cap.slot, s.menu.key_context);
    let p = profile::current();
    let mut keys = *p.layout(context);
    if vk == 0x2e {
        keys.clear(cap.action, cap.slot);
    } else {
        let outcome = if !swap && vk != 0 && vk == p.cycle_key {
            Outcome::Refused { key: vk, why: Reserved::Panel }
        } else if swap {
            cap.swap(&mut keys, p.hotkey)
        } else {
            cap.press(vk, &mut keys, p.hotkey)
        };
        match outcome {
            Outcome::Cancelled => {
                s.menu.capture = None;
                s.menu.note = None;
                return;
            }
            Outcome::Taken { key, by, slot: other } => {
                tracing::info!(
                    "settings menu: {} is {} key {}: pressed again it moves to {} key {}, Tab swaps them",
                    bindings::key_name(key),
                    by.name(),
                    other + 1,
                    action.name(),
                    slot + 1
                );
                s.menu.note = Some(
                    locale::format(&tr("menu.capture.taken"), &[&tr(&format!("bind.{}", by.name()))])
                        + "  Tab · "
                        + &tr("menu.capture.swap"),
                );
                return;
            }
            Outcome::Refused { key, why } => {
                tracing::info!("settings menu: {} refused for {} ({why:?})", bindings::key_name(key), action.name());
                s.menu.note = Some(tr(match why {
                    Reserved::Panel => "menu.capture.reserved.panel",
                    Reserved::Window => "menu.capture.reserved.window",
                    Reserved::System => "menu.capture.reserved.system",
                }));
                return;
            }
            Outcome::Bound { .. } => {}
        }
    }
    match profile::edit(|p| *p.layout_mut(context) = keys) {
        Ok(()) => {
            let now = keys.keys(action)[slot];
            tracing::info!(
                "settings menu: {} key {} ({}) is now {} ({})",
                action.name(),
                slot + 1,
                context.word(),
                if now == 0 { "none".to_owned() } else { bindings::key_name(now) },
                profile::path().display()
            );
            s.menu.note = None;
        }
        Err(e) => s.menu.note = Some(refused(profile::path(), &e)),
    }
    s.menu.capture = None;
}

fn pad_capture(s: &mut State, pressed: u32) {
    let Some(cap) = s.menu.pad_capture else {
        return;
    };
    let mut map = profile::current().pad;
    match cap.press(pressed, &mut map) {
        None => return,
        Some(padmap::Outcome::Kept | padmap::Outcome::Cancelled) => s.menu.note = None,
        Some(padmap::Outcome::Swapped { physical, with }) => {
            s.menu.note = match profile::edit(|p| p.pad = map) {
                Ok(()) => {
                    tracing::info!(
                        "settings: the controller's {} plays {} now, and what played it plays {} ([pad])",
                        physical.name(),
                        cap.console.name(),
                        with.name()
                    );
                    Some(locale::format(&tr("menu.pad.swapped"), &[&model::pad_label(with)]))
                }
                Err(e) => Some(refused(profile::path(), &e)),
            };
        }
    }
    s.menu.pad_capture = None;
}

fn refused(file: &std::path::Path, e: &std::io::Error) -> String {
    tracing::warn!("settings: {} not written: {e}", file.display());
    tr("menu.file_refused").replace("{0}", &file.display().to_string())
}

pub(crate) fn poll(held: u32, anything: bool, keys: &[u8], pointer: Option<(f32, f32)>, wheel: i32, pad: u32) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return false;
    };
    super::graphics::reread(s, false);
    super::applied::look_once_a_second(&s.opts);
    super::measured::look(&s.opts);
    let pressed = pressed_since(held, &mut s.menu.held);
    let fresh: Vec<u8> = keys.iter().copied().filter(|k| !s.menu.keys.contains(k)).collect();
    let new_key = fresh.first().copied();
    s.menu.keys.clear();
    s.menu.keys.extend_from_slice(keys);
    let pad_pressed = pad & !s.menu.pad_down;
    s.menu.pad_down = pad;
    let now = Instant::now();
    if !s.menu.explicit && commit_due(s, now) && s.menu.open {
        show(s);
    }
    if s.menu.open && s.menu.pad_capture.is_some() {
        if matches!(new_key, Some(0x1b | 2)) {
            s.menu.pad_capture = None;
            s.menu.note = None;
            show(s);
        } else if pad_pressed != 0 {
            pad_capture(s, pad_pressed);
            show(s);
        }
        return true;
    }
    if s.menu.open && (s.menu.capture.is_some() || s.menu.hotkey.is_some()) {
        if let Some(vk) = new_key {
            capture(s, vk, vk == 9 && s.menu.capture.as_ref().is_some_and(Capture::awaiting_swap));
            show(s);
        } else if pressed & (BACK | CLOSE) != 0 {
            s.menu.capture = None;
            s.menu.hotkey = None;
            s.menu.note = None;
            show(s);
        }
        return true;
    }
    if pressed & (PANEL | CYCLE) != 0 {
        panel_key(if pressed & PANEL != 0 { PanelKey::Cycle } else { PanelKey::Advanced });
        if s.menu.open {
            show(s);
        }
    }
    if pressed & TOGGLE != 0 {
        if s.menu.open {
            close(s);
        } else {
            s.menu.open = true;
            tracing::info!("settings menu: opened");
            s.menu.rail = true;
            s.menu.mouse = pointer;
            show(s);
        }
        return true;
    }
    if !s.menu.open {
        s.menu.swallow &= anything && s.menu.swallow_at.is_none_or(|at| now.duration_since(at) < SWALLOW_MOST);
        return s.menu.swallow;
    }
    if search_keys(s, pressed, keys, &fresh) {
        show(s);
        return true;
    }
    let mut act = pressed;
    let directions = UP | DOWN | LEFT | RIGHT;
    if pressed & directions != 0 {
        let d = pressed & directions;
        s.menu.repeat = Some((d & d.wrapping_neg(), now + Duration::from_millis(350)));
    } else if let Some((d, at)) = s.menu.repeat {
        if held & d == 0 {
            s.menu.repeat = None;
        } else if now >= at {
            act |= d;
            s.menu.repeat = Some((d, now + Duration::from_millis(90)));
        }
    }
    let p = s.menu.page;
    let hit = pointer.and_then(|(x, y)| s.menu.last.as_ref().map(|sheet| overlay::menu::hit(x, y, sheet)));
    let click = if new_key == Some(1) {
        s.menu.drag = hit.filter(|part| match *part {
            Hit::Scroll(_) => true,
            Hit::Choice(i, _) => s
                .menu
                .last
                .as_ref()
                .and_then(|sheet| sheet.lines.get(i.checked_sub(sheet.first)?))
                .is_some_and(|line| line.enabled && matches!(line.control, overlay::menu::Control::Slider { .. })),
            _ => false,
        });
        hit
    } else if keys.contains(&1) && pointer != s.menu.mouse {
        hit.filter(|part| match (s.menu.drag, *part) {
            (Some(Hit::Scroll(_)), Hit::Scroll(_)) => true,
            (Some(Hit::Choice(row, _)), Hit::Choice(i, _)) => i == row,
            _ => false,
        })
    } else {
        if !keys.contains(&1) {
            s.menu.drag = None;
        }
        None
    };
    if new_key == Some(2) {
        act |= BACK;
    }
    let mut dirty = false;
    if pointer != s.menu.mouse {
        s.menu.mouse = pointer;
        if let Some(open) = s.menu.dropdown.as_mut() {
            if let Some(Hit::Entry(k)) = hit {
                dirty = open.hover(k);
            }
        } else if let Some(Hit::Row(i) | Hit::Step(i, _) | Hit::Choice(i, _)) = hit {
            dirty = s.menu.at[p] != i || s.menu.rail;
            s.menu.at[p] = i;
            s.menu.rail = false;
            s.menu.leave_foot();
        }
    }
    if act != 0 || click.is_some() || wheel != 0 {
        actions(s, act, click, wheel);
        dirty = true;
    }
    if s.menu.refresh.is_none_or(|t| now >= t) {
        s.menu.refresh = Some(now + Duration::from_secs(1));
        dirty = true;
    }
    if dirty && s.menu.open {
        show(s);
    }
    true
}

fn page_subtitle(page: usize) -> String {
    let f10 = format!("{}.f10", TABS[page]);
    if locale::get(lang::current(), &f10).is_some() {
        tr(&f10)
    } else {
        tr(&format!("{}.about", TABS[page]))
    }
}

pub fn input(held: u32, anything: bool) -> bool {
    poll(held, anything, &[], None, 0, 0)
}
