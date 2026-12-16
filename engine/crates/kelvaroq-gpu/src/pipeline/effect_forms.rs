// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};

use super::{FUNCTIONS, Pipeline, Shader, make, screen_effects};
use crate::device::object::{Object, This};

const CHOICES: usize = 1 << screen_effects::Effect::ALL.len();

pub(super) struct Forms {
    carries: u8,
    by_choice: [OnceLock<Box<Pipeline>>; CHOICES],
}

impl Forms {
    fn of(shaders: &[Arc<Shader>]) -> Option<Box<Forms>> {
        let carries = shaders.iter().fold(0, |bits, s| bits | s.carries());
        (carries != 0).then(|| {
            Box::new(Forms {
                carries,
                by_choice: [const { OnceLock::new() }; CHOICES],
            })
        })
    }
}

pub(crate) fn with_effects(this: This, in_force: u8) -> This {
    if this.is_null() {
        return this;
    }
    let p = super::pipeline(this);
    if p.builder || p.shaders.is_empty() {
        return this;
    }
    let Some(forms) = p.forms.get_or_init(|| Forms::of(&p.shaders)) else {
        return this;
    };
    let out = screen_effects::left_out_by(in_force) & forms.carries;
    if out == screen_effects::start_choice() & forms.carries {
        return this;
    }
    let form = forms.by_choice[usize::from(out)].get_or_init(|| p.form(out));
    std::ptr::from_ref::<Pipeline>(form).cast()
}

impl Pipeline {
    fn form(&self, out: u8) -> Box<Pipeline> {
        let shaders: Vec<Arc<Shader>> = self.shaders.iter().map(|s| program_form(s, out)).collect();
        let host = make::live_form(&self.host, shaders.clone(), out);
        tracing::debug!(
            shaders = ?self.shaders,
            key = host.key(),
            "screen effects: a pipeline's form for a choice changed while the title runs"
        );
        Box::new(Pipeline {
            object: Object::new(&FUNCTIONS),
            packet: [0; 8],
            shaders,
            bound: AtomicBool::new(true),
            host,
            quad: OnceLock::new(),
            builder: false,
            forms: OnceLock::from(None),
        })
    }
}

fn program_form(s: &Arc<Shader>, out: u8) -> Arc<Shader> {
    let mine = out & s.carries();
    if mine == screen_effects::start_choice() & s.carries() {
        return s.clone();
    }
    type Made = HashMap<(&'static str, String, u8), Arc<Shader>>;
    static MADE: Mutex<Option<Made>> = Mutex::new(None);
    MADE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .entry((s.stage, s.hash.clone(), mine))
        .or_insert_with(|| {
            Arc::new(Shader {
                stage: s.stage,
                hash: s.hash.clone(),
                container: s.container.clone(),
                prune: s.prune.clone(),
                fp16: s.fp16,
                fixed_rows: s.fixed_rows,
                effects: Some(mine),
                carries: OnceLock::from(s.carries()),
                translated: OnceLock::new(),
                original: OnceLock::new(),
                quad: OnceLock::new(),
            })
        })
        .clone()
}

impl Shader {
    pub(super) fn carries(&self) -> u8 {
        *self
            .carries
            .get_or_init(|| screen_effects::carried(&self.container))
    }

    pub(super) fn edited_copy(&self) -> Option<Arc<[u8]>> {
        match self.effects {
            None => screen_effects::edited(&self.container),
            Some(out) => screen_effects::edited_for(&self.container, out),
        }
    }
}
