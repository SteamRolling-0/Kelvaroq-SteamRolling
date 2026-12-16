// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;

pub const SWITCH: &str = "KELVAROQ_WIDE_TILES";

pub const ON_BY_DEFAULT: bool = true;

thread_local! {
    static WITHOUT: Cell<bool> = const { Cell::new(false) };
}

pub fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    !WITHOUT.get() && *ENABLED.get_or_init(|| chosen(std::env::var(SWITCH).ok().as_deref()))
}

fn chosen(value: Option<&str>) -> bool {
    match value.map(str::trim) {
        Some("0") => false,
        Some("1") => true,
        _ => ON_BY_DEFAULT,
    }
}

pub fn without<T>(f: impl FnOnce() -> T) -> T {
    let was = WITHOUT.replace(true);
    let r = f();
    WITHOUT.set(was);
    r
}

pub fn old_word(x: u32, y: u32, flags: u32) -> u32 {
    (y << 8) | x | (flags << 16)
}

pub fn old_fields(word: u32) -> (u32, u32, u32) {
    (word & 0xFF, (word >> 8) & 0xFF, word >> 16)
}

pub fn word(x: u32, y: u32, flags: u32) -> u32 {
    x | (y << 9) | ((flags << 16) & 0xFFFE_0000)
}

pub fn fields(word: u32) -> (u32, u32, u32) {
    (word & 0x1FF, (word >> 9) & 0xFF, (word >> 16) | 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_reads_zero_as_the_titles_word() {
        assert_eq!(chosen(None), ON_BY_DEFAULT);
        assert_eq!(chosen(Some("")), ON_BY_DEFAULT);
        assert!(!chosen(Some("0")) && !chosen(Some(" 0 ")));
        assert!(chosen(Some("1")));
    }

    #[test]
    fn without_holds_on_this_thread_while_it_runs() {
        let before = enabled();
        assert!(!without(enabled));
        assert_eq!(enabled(), before);
        assert!(without(|| without(|| !enabled()) && !enabled()));
        assert_eq!(enabled(), before);
    }

    #[test]
    fn the_widened_word_decodes_as_the_titles_below_256_and_whole_up_to_511() {
        let flags = [
            0x0001, 0x0003, 0x2005, 0x4001, 0x8001, 0xFFFF, 0x7FFF, 0x0A41,
        ];
        for y in 0..256 {
            for x in 0..512 {
                for &f in &flags {
                    assert_eq!(fields(word(x, y, f)), (x, y, f), "({x}, {y}, {f:#x})");
                    if x < 256 {
                        assert_eq!(fields(word(x, y, f)), old_fields(old_word(x, y, f)));
                    }
                }
            }
        }
        assert_eq!(old_fields(old_word(256 + 7, 4, 1)), (7, 5, 1));
    }
}
