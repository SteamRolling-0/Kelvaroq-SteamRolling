use super::{Opt, Target, dlss, fg_route_shown, reflex, tr};
use kelvaroq_gpu::{
    memory::card_budget,
    overlay::adapter,
    presentation::{
        antilag,
        framegen::{offer::Tier, unlocker},
        low_latency::{self, Row, Unarmed},
    },
};

#[cfg(test)]
thread_local! {
    static SIMULATED: std::cell::Cell<Option<Tier>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(in crate::settings::menu) fn simulate<T>(card: Tier, run: impl FnOnce() -> T) -> T {
    struct Reset(Option<Tier>);
    impl Drop for Reset {
        fn drop(&mut self) {
            SIMULATED.set(self.0);
        }
    }
    let _reset = Reset(SIMULATED.replace(Some(card)));
    run()
}

pub(super) fn tier() -> Option<Tier> {
    if !*adapter::ENABLED {
        return None;
    }
    #[cfg(test)]
    if let Some(card) = SIMULATED.get() {
        return Some(card);
    }
    Some(adapter::current().unwrap_or(Tier::Unknown))
}

pub(super) fn reflex_visible() -> bool {
    tier().is_none_or(|t| reflex::offered_on(adapter::nvidia(t)))
}

pub(super) fn latency_row() -> Option<Row> {
    if !low_latency::one_row() {
        return None;
    }
    let row = match tier() {
        Some(Tier::Amd) => Some(Row::AntiLag),
        Some(Tier::Intel) => Some(Row::Xell),
        Some(_) => None,
        None => low_latency::row(),
    };
    row.filter(|&r| r != Row::Reflex)
}

pub(super) fn latency_visible() -> bool {
    match latency_row() {
        Some(Row::AntiLag) => {
            preview()
                || antilag::unavailable().is_none()
                || (antilag::reporting() && antilag::state().is_some())
        }
        Some(_) => true,
        None => reflex_visible(),
    }
}

pub(super) fn latency_lock(row: Row) -> Option<String> {
    if preview() {
        return None;
    }
    match row {
        Row::Reflex => None,
        Row::AntiLag => match antilag::state().filter(|state| state.locked())? {
            antilag::State::Bypassed => match antilag::unarmed() {
                Some(why @ Unarmed::Switched(_)) => Some(switched_note(why)),
                Some(Unarmed::OnRequest(_)) => None,
                None => Some(tr("menu.antilag.bypassed")),
            },
            state => Some(tr(state.label())),
        },
        Row::Xell => match low_latency::xell_armed() {
            Err(why @ Unarmed::Switched(_)) => Some(switched_note(why)),
            Err(Unarmed::OnRequest(_)) => None,
            Ok(()) => low_latency::xell_unavailable().map(str::to_owned),
        },
    }
}

pub(super) fn latency_waits(row: Row) -> bool {
    if preview() {
        return false;
    }
    let why = match row {
        Row::Reflex => None,
        Row::AntiLag => antilag::unarmed(),
        Row::Xell => low_latency::xell_armed().err(),
    };
    matches!(why, Some(Unarmed::OnRequest(_)))
}

pub(super) fn latency_shows_off(row: Row, waits: bool, next: bool, allowed: bool) -> bool {
    (waits && !next) || (row == Row::AntiLag && !allowed)
}

fn switched_note(why: Unarmed) -> String {
    super::locale::format(&tr("menu.status.forced"), &[&low_latency::assignment(why)])
}

pub(super) fn anti_lag_status() -> String {
    if preview() || !antilag::reporting() {
        return String::new();
    }
    antilag::state()
        .filter(|state| !state.locked())
        .map_or_else(String::new, |now| format!("SDK \u{b7} {}", tr(now.label())))
}

pub(super) fn frame_warp_visible() -> bool {
    tier().is_none_or(|t| matches!(t, Tier::Rtx20 | Tier::Rtx30 | Tier::Rtx40 | Tier::Rtx50))
}

pub(super) fn preview() -> bool {
    #[cfg(test)]
    if SIMULATED.get().is_some() {
        return true;
    }
    false
}

pub(super) fn amd() -> bool {
    tier().is_none_or(|t| t == Tier::Amd)
}

pub(super) fn route_visible() -> bool {
    tier().map_or_else(fg_route_shown, |t| matches!(t, Tier::Rtx20 | Tier::Rtx30))
}

pub(super) fn mfg_unlocker_visible() -> bool {
    tier().map_or_else(|| unlocker::family() == Tier::Rtx40.word(), |t| t == Tier::Rtx40)
}

pub(super) fn dlss_lock() -> Option<String> {
    match tier()? {
        Tier::Amd | Tier::Intel | Tier::Unknown => Some(tr("panel.nvidia_only")),
        Tier::OtherNvidia => Some(tr("panel.rtx_only")),
        _ if !preview() && dlss::not_offered(1).is_some() => Some(tr("panel.nvidia_refused")),
        _ => None,
    }
}

pub(super) fn generator_lock() -> Option<String> {
    let card = tier()?;
    if !adapter::nvidia(card) {
        return Some(tr("panel.nvidia_only"));
    }
    if matches!(card, Tier::OtherNvidia)
        || (matches!(card, Tier::Rtx20 | Tier::Rtx30) && dlss::native_at_start())
    {
        return Some(tr("panel.fg_native"));
    }
    None
}

pub(super) fn unprobed_multiplier(s: &super::State, generated: u32) -> Option<String> {
    let card = tier()?;
    use kelvaroq_gpu::presentation::framegen::xefg;
    let generator = s.opts.iter().position(|o| o.def.target == Target::FrameGenerator)
        .and_then(|i| {
            let opt = super::view(s, i);
            opt.env.as_ref().map(|(_, v)| *v as u32)
                .or_else(|| opt.wanted.map(|k| opt.def.choices[k].value as u32))
        });
    if generator == Some(2) {
        return multiplier_limit("FSR", 2, generated);
    }
    let xess = generator.map_or_else(xefg::asked, |v| v == 3);
    if xess && generated > 0 && xefg::offered().is_some() && !preview() {
        return super::multiplier_reason(generated);
    }
    unprobed_limit(card, xess, generated)
}

fn unprobed_limit(card: Tier, xess: bool, generated: u32) -> Option<String> {
    let (name, most) = if xess {
        ("XeSS", 2)
    } else {
        match card {
            Tier::Rtx50 => ("DLSS", 4),
            Tier::Rtx40 => ("DLSS", 2),
            _ => ("FSR", 2),
        }
    };
    multiplier_limit(name, most, generated)
}

fn multiplier_limit(name: &str, most: u32, generated: u32) -> Option<String> {
    (generated >= most)
        .then(|| super::locale::format(&tr("fg.limit_most"), &[name, &format!("×{most}")]))
}

pub(super) fn choice_note(o: &Opt) -> Option<String> {
    match o.def.target {
        Target::Upscaler => dlss_lock(),
        Target::FrameGenerator => generator_lock(),
        _ => None,
    }
}

pub(super) fn applied_memory_row(saved: u64, pending: bool) -> (String, String, String) {
    let sample = card_budget::limits::applied_mib();
    let fixed = card_budget::budget_fixed();
    let (value, help) = memory_text(saved, adapter::limit_mib(), fixed, pending, sample);
    (tr("panel.limit"), value, help)
}

fn memory_text(
    saved: u64,
    active: Option<u64>,
    fixed: bool,
    pending: bool,
    sample: Option<(u64, u64)>,
) -> (String, String) {
    let Some((budget, target)) = sample else {
        return (
            limit_name(if fixed {
                active.unwrap_or_default()
            } else {
                saved
            }),
            tr("panel.limit_help"),
        );
    };
    let (current, detail) = if let Some(cap) = active {
        (size(budget), format!("{} {}", tr("panel.limit"), size(cap)))
    } else {
        let amount = if target.is_multiple_of(1024) {
            size(target)
        } else {
            format!("{} {}", super::gigabytes(target), tr("panel.binary_unit"))
        };
        let auto = super::locale::format(&tr("panel.vram_auto"), &[&amount]);
        let reserve = super::locale::format(&tr("panel.vram_reserve"), &[&size(budget - target)]);
        (auto, reserve)
    };
    if pending && !fixed {
        (
            limit_name(saved),
            format!("{} {current} · {detail}", tr("panel.budget_now")),
        )
    } else {
        (
            current,
            format!("{} {} · {detail}", tr("panel.budget_now"), size(budget)),
        )
    }
}

pub(super) fn limit_name(mib: u64) -> String {
    if mib == 0 {
        tr("menu.prompts.auto")
    } else {
        size(mib)
    }
}

fn size(mib: u64) -> String {
    if mib.is_multiple_of(1024) {
        format!("{} {}", mib / 1024, tr("panel.binary_unit"))
    } else {
        format!("{mib} {}", tr("panel.mib"))
    }
}

pub(super) fn forced_budget() -> String {
    if *card_budget::limits::WIDE {
        tr("panel.global_budget")
    } else if *adapter::ENABLED {
        tr("panel.budget_forced")
    } else {
        super::locale::format(&tr("menu.status.forced"), &["--card-budget"])
    }
}

fn budget_help(details: Option<(u64, Option<&str>)>) -> String {
    let Some((budget, source)) = details else {
        return tr("panel.limit_help");
    };
    let reason = match source {
        Some(key) => format!("{}.", tr(key)),
        None => tr("panel.limit_help"),
    };
    format!("{} {}. {reason}", tr("panel.budget_now"), size(budget))
}

pub(super) fn memory_row(saved: u64) -> (String, String, String) {
    let mut help = budget_help(adapter::budget_details());
    if let Some(cap) = adapter::limit_mib()
        && cap != saved
        && !card_budget::budget_fixed()
    {
        help = format!("{} {} · {help}", tr("panel.limit"), size(cap));
    }
    let limit = if card_budget::budget_fixed() {
        adapter::limit_mib().unwrap_or_default()
    } else {
        saved
    };
    (
        tr("panel.limit"),
        if limit == 0 {
            tr("menu.hint.default")
        } else {
            size(limit)
        },
        help,
    )
}
