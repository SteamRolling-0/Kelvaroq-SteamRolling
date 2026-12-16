// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    Rcp = 1,
    Bounds = 2,
    Ints = 4,
    Class = 8,
    Alike = 16,
    Procedural = 32,
}

pub const PIECES: [(Piece, &str); 6] = [
    (Piece::Rcp, "rcp"),
    (Piece::Bounds, "bounds"),
    (Piece::Ints, "ints"),
    (Piece::Class, "class"),
    (Piece::Alike, "alike"),
    (Piece::Procedural, "procedural"),
];

const ALL: u32 = 63;

thread_local! {
    static OFF: Cell<u32> = const { Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_ON: Cell<Option<u32>> = const { Cell::new(None) };
}

fn switched() -> u32 {
    static ON: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse(std::env::var("KELVAROQ_EXACT").ok().as_deref()))
}

fn parse(value: Option<&str>) -> u32 {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return ALL;
    };
    if value == "0" {
        return 0;
    }
    let mut on = ALL;
    for name in value.split(',').map(str::trim) {
        if let Some(name) = name.strip_prefix('-')
            && let Some(&(p, _)) = PIECES.iter().find(|(_, n)| *n == name)
        {
            on &= !(p as u32);
        }
    }
    on
}

pub(crate) fn on(piece: Piece) -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ON.get() {
        return on & piece as u32 != 0 && OFF.get() & piece as u32 == 0;
    }
    switched() & piece as u32 != 0 && OFF.get() & piece as u32 == 0
}

pub fn without<T>(f: impl FnOnce() -> T) -> T {
    let was = OFF.replace(ALL);
    let r = f();
    OFF.set(was);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_turns_pieces_off_by_name() {
        assert_eq!(parse(None), ALL);
        assert_eq!(parse(Some(" ")), ALL);
        assert_eq!(parse(Some("0")), 0);
        assert_eq!(parse(Some("-rcp,-class")), ALL & !(Piece::Rcp as u32 | Piece::Class as u32));
        assert_eq!(parse(Some("-nothing")), ALL);
        assert_eq!(PIECES.iter().fold(0, |m, (p, _)| m | *p as u32), ALL);
    }

    #[test]
    fn without_turns_every_piece_off_on_this_thread_only_while_it_runs() {
        TEST_ON.set(Some(ALL));
        assert!(on(Piece::Rcp));
        let inside = without(|| PIECES.iter().any(|(p, _)| on(*p)));
        assert!(!inside);
        assert!(on(Piece::Rcp));
        TEST_ON.set(None);
    }
}
