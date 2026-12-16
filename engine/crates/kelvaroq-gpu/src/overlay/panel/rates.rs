// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rates {
    pub headline: Option<f32>,
    pub generation: Option<Generation>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Generation {
    pub rendered: Option<f32>,
    pub multiplier: u32,
}

pub(crate) fn rates(rendered: f32, displayed: f32, generated_each: Option<u32>) -> Rates {
    let counted = |v: f32| (v.is_finite() && v > 0.0).then_some(v);
    let (rendered, displayed) = (counted(rendered), counted(displayed));
    let Some(generated) = generated_each.filter(|&n| n > 0) else {
        return Rates { headline: rendered, generation: None };
    };
    let both = rendered.is_some() && displayed.is_some();
    Rates {
        headline: if both { displayed } else { rendered },
        generation: Some(Generation { rendered: rendered.filter(|_| both), multiplier: generated + 1 }),
    }
}

impl Rates {
    pub(crate) fn headline_ms(&self, title_ms: f32) -> f32 {
        let shown = self.generation.is_some_and(|g| g.rendered.is_some());
        match self.headline {
            Some(rate) if shown => 1000.0 / rate,
            _ => title_ms,
        }
    }
}
