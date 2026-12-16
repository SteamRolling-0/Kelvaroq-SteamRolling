// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;

use super::driving::Seat;
use super::{KeyState, PadState, fallback_with, with_keys};
use crate::settings::bindings::{self, Bindings, Context};

#[derive(Debug, Default)]
pub(super) struct Carried {
    context: Context,
    held: Vec<u8>,
    keys: Vec<(u8, Context)>,
}

impl Carried {
    pub(super) const fn new() -> Carried {
        Carried { context: Context::OnFoot, held: Vec::new(), keys: Vec::new() }
    }

    pub(super) fn pad(&mut self, keys: &[KeyState], context: Context, layout: impl Fn(Context) -> Bindings) -> PadState {
        let down = |vk: u8| keys.iter().any(|k| k.virtual_key == vk);
        self.keys.retain(|&(vk, _)| down(vk));
        if context != self.context {
            let before = self.context;
            for &vk in &self.held {
                if down(vk) && !self.keys.iter().any(|&(k, _)| k == vk) {
                    self.keys.push((vk, before));
                }
            }
            self.context = context;
        }
        self.keys.retain(|&(_, c)| c != context);
        self.held = keys.iter().map(|k| k.virtual_key).collect();

        let carried = |vk: u8| self.keys.iter().any(|&(k, _)| k == vk);
        let fresh: Vec<KeyState> = keys.iter().filter(|k| !carried(k.virtual_key)).copied().collect();
        let mut pad = in_context(&fresh, &layout(context), context);
        let mut contexts: Vec<Context> = Vec::new();
        for &(_, c) in &self.keys {
            if !contexts.contains(&c) {
                contexts.push(c);
            }
        }
        for c in contexts {
            let held: Vec<KeyState> = keys.iter().filter(|k| self.keys.contains(&(k.virtual_key, c))).copied().collect();
            pad = with_keys(pad, &in_context(&held, &layout(c), c));
        }
        pad
    }
}

pub(super) fn in_context(keys: &[KeyState], table: &Bindings, context: Context) -> PadState {
    if context == Context::OnFoot {
        return fallback_with(keys, table, Seat::OnFoot, bindings::at, false);
    }
    let bound: Vec<KeyState> = keys
        .iter()
        .filter(|k| !bindings::MOUSE_BUTTONS.contains(&k.virtual_key) || table.holder(k.virtual_key, None).is_some())
        .copied()
        .collect();
    fallback_with(&bound, table, Seat::OnFoot, bindings::at, false)
}

static CARRIED: Mutex<Carried> = Mutex::new(Carried::new());

pub(super) fn pad(keys: &[KeyState], context: Context, on_foot: Bindings) -> PadState {
    let layout = |c: Context| if c == Context::OnFoot { on_foot } else { layout_now(c) };
    CARRIED.lock().unwrap_or_else(|e| e.into_inner()).pad(keys, context, layout)
}

fn layout_now(context: Context) -> Bindings {
    if *crate::settings::profile::KEYS_FIXED {
        Bindings::of_context(context)
    } else {
        *crate::settings::profile::current().layout(context)
    }
}
