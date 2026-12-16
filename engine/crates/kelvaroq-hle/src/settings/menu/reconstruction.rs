// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Item, State, editor, model, tr};
use kelvaroq_gpu::overlay::menu::{Control, Line};
use kelvaroq_gpu::presentation::upscale::{dlss, regeneration as amd, rr};

fn available() -> bool {
    amd::provider().is_some()
}

pub(super) fn items(s: &State, page: usize) -> Vec<Item> {
    let mut rows = model::items(s, page);
    if page == 1 && available() {
        rows.retain(|i| *i != Item::DlssRr);
        if dlss::applied().0 == "fsr" {
            let at = rows
                .iter()
                .position(|i| *i == Item::Kicker("panel.frame_generation"))
                .unwrap_or(rows.len());
            rows.insert(at, Item::DlssRr);
        }
    }
    rows
}

pub(super) fn reason(s: &State, item: Item) -> Option<String> {
    if item != Item::DlssRr || !available() {
        return model::reason(s, item);
    }
    if amd::forced().is_some() {
        return Some(super::locale::format(
            &tr("menu.status.forced"),
            &["KELVAROQ_FSR_RR"],
        ));
    }
    if amd::asked() {
        return None;
    }
    use kelvaroq_gpu::raytracing::structures::{Standing, standing};
    if amd::failed() || dlss::applied().0 != "fsr" {
        return Some(tr("menu.fsr_rr.inactive"));
    }
    if !matches!(standing(), Standing::On) {
        return Some(tr("menu.dlss_rr.why.rt_off"));
    }
    None
}

pub(super) fn detail(s: &State, item: Item) -> model::Detail {
    if item != Item::DlssRr || !available() {
        return model::detail(s, item);
    }
    let lock = reason(s, item);
    let active = amd::asked();
    let line = Line {
        label: tr("menu.fsr_rr"),
        badge: String::new(),
        enabled: lock.is_none(),
        value: tr(if active { "on" } else { "off" }),
        control: Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(active),
        },
    };
    let status = lock.unwrap_or_else(|| {
        tr(if !active {
            "menu.status.live"
        } else if amd::running() {
            "menu.fsr_rr.running"
        } else {
            "menu.fsr_rr.inactive"
        })
    });
    let d = model::Detail {
        line,
        status,
        help: tr("menu.fsr_rr.help"),
        later: false,
    };
    model::with_held(s, item, d)
}

pub(super) fn key() -> &'static str {
    if available() { editor::FSR_RR } else { editor::DLSS_RR }
}

pub(super) fn adopt(on: bool) {
    if available() {
        amd::set_setting(on);
    } else {
        rr::set_setting(on);
    }
}

pub(super) fn asked() -> bool {
    if available() {
        amd::asked()
    } else {
        rr::setting()
    }
}

pub(super) fn set(s: &State, on: bool) -> std::io::Result<()> {
    if !available() {
        return super::dlss_rr(s, on);
    }
    editor::fsr_rr(&s.opts, on)?;
    amd::set_setting(on);
    Ok(())
}
