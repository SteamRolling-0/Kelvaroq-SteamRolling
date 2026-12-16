// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

use kelvaroq_game::hooks::NativeActions;

use super::super::driving::Memory;
use super::names::{self, ANCHORS};
use crate::settings::bindings::Action;

const MAPPINGS: u32 = 16;
const SOURCES: u32 = 32;
pub(crate) const MOST: usize = 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Actions {
    pub base: u64,
    pub len: usize,
    pub index: Vec<Option<u16>>,
    pub ids: HashMap<u32, u16>,
}

impl Actions {
    pub(crate) fn of(&self, name: &str) -> Option<u16> {
        let id = *self.ids.get(&names::action_hash(name))?;
        self.index.get(usize::from(id)).copied().flatten()
    }

    pub(crate) fn at(&self, index: u16, l: &NativeActions) -> u64 {
        self.base + u64::from(index) * l.action_size as u64
    }
}

pub(crate) fn actions(m: &impl Memory, base: u64, l: &NativeActions) -> Option<Actions> {
    let controls = base + l.controls as u64;
    let array = m.object(controls + l.actions_at as u64)?;
    let scheme = m.u8(controls + l.scheme_at as u64)?;
    let mut ids = HashMap::with_capacity(l.ids);
    for id in 0..l.ids {
        let hash = m.u32(base + l.names as u64 + 4 * id as u64)?;
        ids.entry(hash).or_insert(id as u16);
    }
    let mut index = vec![None; l.ids];
    let mut len = 0usize;
    for (id, slot) in index.iter_mut().enumerate() {
        let at = controls + l.binding_at as u64 + 4 * id as u64;
        let (Some(i), Some(s)) = (m.u16(at), m.u8(at + 2)) else {
            continue;
        };
        if i == 0 || s == 0 || s != scheme || usize::from(i) >= MOST {
            continue;
        }
        *slot = Some(i);
        len = len.max(usize::from(i) + 1);
    }
    (len > 0).then_some(Actions {
        base: array,
        len,
        index,
        ids,
    })
}

pub(crate) fn sources(m: &impl Memory, action: u64, l: &NativeActions) -> Vec<(u32, Option<u32>)> {
    let mut out = Vec::new();
    let Some(count) = m.u32(action + 4).filter(|&c| c <= MAPPINGS) else {
        return out;
    };
    let Some(list) = m.object(action + 8) else {
        return out;
    };
    for i in 0..u64::from(count) {
        let Some(mapping) = m.object(list + 8 * i) else {
            continue;
        };
        let Some(set) = m.object(mapping + 0x10) else {
            continue;
        };
        let Some(n) = m.u32(set + 4).filter(|&n| n <= SOURCES) else {
            continue;
        };
        let Some(entries) = m.object(set + 8) else {
            continue;
        };
        for e in 0..u64::from(n) {
            let (Some(first), Some(second)) =
                (m.u32(entries + 12 * e), m.u32(entries + 12 * e + 4))
            else {
                continue;
            };
            let pair = (first, (second != l.no_source).then_some(second));
            if !out.contains(&pair) {
                out.push(pair);
            }
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chord {
    pub index: u16,
    pub first: Action,
    pub second: Action,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Table {
    pub actions: Actions,
    pub buttons: Vec<(Action, Vec<u16>)>,
    pub chords: Vec<Chord>,
    pub sources: Vec<(Action, u32)>,
}

impl Table {
    #[cfg(test)]
    pub(crate) fn of(&self, button: Action) -> &[u16] {
        self.buttons
            .iter()
            .find(|(b, _)| *b == button)
            .map_or(&[], |(_, v)| v.as_slice())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    NoActions,
    Anchor(&'static str),
}

pub(crate) fn read(m: &impl Memory, base: u64, l: &NativeActions) -> Result<Table, Refused> {
    let actions = actions(m, base, l).ok_or(Refused::NoActions)?;
    let mut anchor_sources: Vec<(Action, &'static str, Vec<u32>)> = Vec::new();
    for (button, name) in ANCHORS {
        let index = actions.of(name).ok_or(Refused::Anchor(name))?;
        let alone: Vec<u32> = sources(m, actions.at(index, l), l)
            .into_iter()
            .filter(|(_, second)| second.is_none())
            .map(|(s, _)| s)
            .collect();
        anchor_sources.push((button, name, alone));
    }
    let mut buttons_source: Vec<(Action, u32)> = Vec::new();
    for (i, (button, name, list)) in anchor_sources.iter().enumerate() {
        let own: Vec<u32> = list
            .iter()
            .copied()
            .filter(|s| {
                !anchor_sources
                    .iter()
                    .enumerate()
                    .any(|(j, (_, _, other))| j != i && other.contains(s))
            })
            .collect();
        match own.as_slice() {
            [one] => buttons_source.push((*button, *one)),
            _ => return Err(Refused::Anchor(name)),
        }
    }
    let button_of = |source: u32| {
        buttons_source
            .iter()
            .find(|(_, s)| *s == source)
            .map(|(b, _)| *b)
    };
    let mut buttons: Vec<(Action, Vec<u16>)> =
        ANCHORS.iter().map(|(b, _)| (*b, Vec::new())).collect();
    let mut chords = Vec::new();
    let mut seen = vec![false; actions.len];
    for index in actions.index.iter().flatten().copied() {
        if std::mem::replace(&mut seen[usize::from(index)], true) {
            continue;
        }
        for (first, second) in sources(m, actions.at(index, l), l) {
            let Some(first) = button_of(first) else {
                continue;
            };
            match second {
                None => {
                    if let Some((_, list)) = buttons.iter_mut().find(|(b, _)| *b == first)
                        && !list.contains(&index)
                    {
                        list.push(index);
                    }
                }
                Some(second) => {
                    if let Some(second) = button_of(second) {
                        let chord = Chord {
                            index,
                            first,
                            second,
                        };
                        if !chords.contains(&chord) {
                            chords.push(chord);
                        }
                    }
                }
            }
        }
    }
    Ok(Table {
        actions,
        buttons,
        chords,
        sources: buttons_source,
    })
}
