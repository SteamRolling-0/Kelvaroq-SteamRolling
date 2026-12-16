// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub type DeviceId = [u8; 32];

pub const NO_USER: u64 = 0;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub device: DeviceId,
    pub old_user: u64,
    pub new_user: u64,
}

const _: () = assert!(size_of::<Change>() == 48);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Associations {
    user: u64,
    added: bool,
    seated: Vec<DeviceId>,
}

impl Associations {
    pub fn new(user: u64) -> Associations {
        Associations {
            user,
            added: false,
            seated: Vec::new(),
        }
    }

    pub fn seat(&mut self, device: DeviceId) -> Vec<Change> {
        if device == [0; 32] || self.seated.contains(&device) {
            return Vec::new();
        }
        self.seated.push(device);
        if self.added { vec![self.change(device)] } else { Vec::new() }
    }

    pub fn add_user(&mut self) -> Vec<Change> {
        if std::mem::replace(&mut self.added, true) {
            return Vec::new();
        }
        self.replay()
    }

    pub fn replay(&self) -> Vec<Change> {
        if !self.added {
            return Vec::new();
        }
        self.seated.iter().map(|&device| self.change(device)).collect()
    }

    pub fn find(&self, device: &DeviceId) -> bool {
        self.added && self.seated.contains(device)
    }

    fn change(&self, device: DeviceId) -> Change {
        Change {
            device,
            old_user: NO_USER,
            new_user: self.user,
        }
    }
}
