// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Addon {
    pub name: &'static str,
    pub key: u32,
}

impl Addon {
    const fn new(name: &'static str) -> Addon {
        Addon { name, key: key_of(name) }
    }
}

pub const FREE: [Addon; 2] = [Addon::new("specialedition"), Addon::new("preorderpack")];

pub const fn key_of(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        h = h.wrapping_add(bytes[i].to_ascii_lowercase() as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

pub fn by_key(key: u32) -> Option<usize> {
    FREE.iter().position(|a| a.key == key)
}

pub fn by_name(name: &str) -> Option<usize> {
    FREE.iter().position(|a| a.name.eq_ignore_ascii_case(name.trim()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DlcSettings {
    pub enabled: bool,
    pub off: [bool; FREE.len()],
}

impl Default for DlcSettings {
    fn default() -> Self {
        DlcSettings { enabled: true, off: [false; FREE.len()] }
    }
}

impl DlcSettings {
    pub fn owned(&self, i: usize) -> bool {
        self.enabled && self.off.get(i).is_some_and(|off| !off)
    }

    pub fn set(&mut self, i: usize, on: bool) {
        if let Some(off) = self.off.get_mut(i) {
            *off = !on;
        }
    }

    pub fn read_line(&mut self, key: &str, value: &str) {
        match key.trim() {
            "enabled" => {
                if let Some(on) = switch(value) {
                    self.enabled = on;
                }
            }
            "disabled" => {
                let list = value.trim().trim_start_matches('[').trim_end_matches(']');
                self.off = [false; FREE.len()];
                for word in list.split(',') {
                    if let Some(i) = by_name(word.trim().trim_matches(['"', '\''])) {
                        self.off[i] = true;
                    }
                }
            }
            _ => {}
        }
    }

    pub fn disabled(&self) -> Vec<&'static str> {
        FREE.iter().zip(self.off).filter(|(_, off)| *off).map(|(a, _)| a.name).collect()
    }

    pub fn text(&self) -> String {
        let disabled: Vec<String> = self.disabled().iter().map(|name| format!("\"{name}\"")).collect();
        format!(
            "[dlc]\n\
             # The add-ons that come with the game on the console ({}), taken at the next start.\n\
             # enabled = false: none of them; disabled: those left out.\n\
             enabled = {}\n\
             disabled = [{}]\n",
            FREE.map(|a| a.name).join(", "),
            self.enabled,
            disabled.join(", ")
        )
    }
}

fn switch(value: &str) -> Option<bool> {
    match value.trim().trim_matches('"').to_ascii_lowercase().as_str() {
        "true" | "on" | "1" | "yes" => Some(true),
        "false" | "off" | "0" | "no" => Some(false),
        _ => None,
    }
}
