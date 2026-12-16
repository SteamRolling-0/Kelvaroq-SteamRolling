// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};

use crate::device::object::This;
use crate::submission::queue;
use crate::textures::resource::{self, HostTexture};

enum Role {
    Colour(u64),
    Output(u64),
    Base,
}

struct Event {
    texture: Weak<HostTexture>,
    frame: u64,
    role: Role,
}

static EVENTS: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());

fn note(texture: &Arc<HostTexture>, frame: u64, role: Role) {
    let mut events = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    if events.len() == 24 {
        events.pop_front();
    }
    events.push_back(Event {
        texture: Arc::downgrade(texture),
        frame,
        role,
    });
}

pub(crate) fn dispatched(list: u64, colour: This, output: This) {
    if super::item::enabled() {
        let frame = queue::presented();
        for (resource, role) in [(colour, Role::Colour(list)), (output, Role::Output(list))] {
            if let Some(copy) = resource::host_copy_made(resource) {
                note(&copy, frame, role);
            }
        }
    }
}

pub(crate) fn presented(texture: &Arc<HostTexture>, frame: u64) {
    if super::item::enabled() {
        note(texture, frame, Role::Base);
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Recent {
    pub(crate) colour: Option<(u64, u64)>,
    pub(crate) output: Option<(u64, u64)>,
    pub(crate) base: Option<u64>,
}

pub(crate) fn recent(texture: &Arc<HostTexture>) -> Recent {
    let texture = Arc::downgrade(texture);
    let mut recent = Recent::default();
    let events = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    for event in events.iter().filter(|e| e.texture.ptr_eq(&texture)) {
        match event.role {
            Role::Colour(list) => recent.colour = Some((event.frame, list)),
            Role::Output(list) => recent.output = Some((event.frame, list)),
            Role::Base => recent.base = Some(event.frame),
        }
    }
    recent
}
