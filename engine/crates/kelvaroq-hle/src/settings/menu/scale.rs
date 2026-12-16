// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Item, Pick, State, editor, list::Entry, model, tr};
use kelvaroq_game::settings::Target;

pub(super) fn enabled() -> bool {
    std::env::var("KELVAROQ_SCALE_ULTRAQ").as_deref() != Ok("0")
}

const STOP: &str = "77%";

struct Mode {
    custom: usize,
    slider: usize,
    stop: usize,
}

impl Mode {
    fn for_row(s: &State, i: usize, show: bool) -> Option<Self> {
        let mode = s.opts[i].def;
        if !show || mode.target != Target::UpscalerScale {
            return None;
        }
        let up = s
            .opts
            .iter()
            .position(|o| o.def.target == Target::Upscaler)?;
        if model::wanted(s, up).is_some_and(|k| s.opts[up].def.choices[k].text == "off") {
            return None;
        }
        let slider = s
            .opts
            .iter()
            .position(|o| o.def.target == Target::RenderScale)?;
        Some(Self {
            custom: mode.choices.iter().position(|c| c.text == "custom")?,
            slider,
            stop: s.opts[slider]
                .def
                .choices
                .iter()
                .position(|c| c.text == STOP)?,
        })
    }

    fn changes(&self, s: &State, i: usize, entry: Entry) -> Option<[(usize, Pick); 2]> {
        let scale = match entry {
            Entry::UltraQuality => Some(self.stop),
            Entry::Choice(Some(k))
                if k == self.custom && model::wanted(s, self.slider) == Some(self.stop) =>
            {
                let slider = s.opts[self.slider].def;
                slider
                    .choices
                    .iter()
                    .position(|c| Some(c.text) == slider.target.describe_engine_default())
            }
            _ => return None,
        };
        Some([(self.slider, scale), (i, Some(self.custom))])
    }
}

pub(super) fn entries(s: &State, i: usize) -> Vec<Entry> {
    let o = &s.opts[i];
    let mut list: Vec<_> = model::list_picks(o)
        .into_iter()
        .map(Entry::Choice)
        .collect();
    if Mode::for_row(s, i, enabled()).is_some()
        && let Some(at) = list.iter().position(
            |entry| matches!(entry, Entry::Choice(Some(k)) if o.def.choices[*k].text == "dlaa"),
        )
    {
        list.insert(at, Entry::UltraQuality);
    }
    list
}

pub(super) fn selected(s: &State, i: usize) -> Entry {
    let pick = model::wanted(s, i);
    if let Some(mode) = Mode::for_row(s, i, enabled())
        && pick == Some(mode.custom)
        && model::wanted(s, mode.slider) == Some(mode.stop)
    {
        return Entry::UltraQuality;
    }
    Entry::Choice(pick)
}

impl Entry {
    pub(super) fn label(self, s: &State, i: usize) -> String {
        match self {
            Entry::Choice(pick) => model::pick_label(s, &s.opts[i], pick),
            Entry::UltraQuality => tr("choice.ultra_quality"),
        }
    }

    pub(super) fn reason(self, s: &State, i: usize) -> Option<String> {
        match self {
            Entry::Choice(pick) => pick.and_then(|k| model::choice_reason(s, &s.opts[i], k)),
            Entry::UltraQuality => {
                let mode = Mode::for_row(s, i, enabled())?;
                model::reason(s, Item::Setting(mode.slider))
                    .or_else(|| model::choice_reason(s, &s.opts[mode.slider], mode.stop))
            }
        }
    }

    pub(super) fn choose(self, s: &mut State, i: usize) {
        let Some(changes) =
            Mode::for_row(s, i, enabled()).and_then(|mode| mode.changes(s, i, self))
        else {
            if let Entry::Choice(pick) = self {
                super::choose(s, i, pick);
            }
            return;
        };
        for (row, pick) in changes {
            if let Some(why) = model::reason(s, Item::Setting(row))
                .or_else(|| pick.and_then(|k| model::choice_reason(s, &s.opts[row], k)))
            {
                s.menu.note = Some(why);
                return;
            }
        }
        if changes
            .iter()
            .all(|&(row, pick)| model::wanted(s, row) == pick)
        {
            return;
        }
        if model::heavy(s, i) {
            for (row, pick) in changes {
                super::choose(s, row, pick);
            }
        } else if let Err(e) = editor::edit(&s.opts, |f| {
            for (row, pick) in changes {
                editor::put(f, s.opts[row].def, pick)?;
            }
            Ok(())
        }) {
            s.menu.note = Some(super::refused(editor::path(), &e));
        } else {
            for (row, pick) in changes {
                super::apply(s, row, pick);
            }
        }
    }
}
