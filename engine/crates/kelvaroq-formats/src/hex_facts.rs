// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) const fn decode_hex<const N: usize>(text: &str) -> [u8; N] {
    let text = text.as_bytes();
    let mut bytes = [0u8; N];
    let mut digits = 0;
    let mut at = 0;
    let mut begun = false;
    let mut comment = false;
    while at < text.len() {
        let c = text[at];
        at += 1;
        if c == b'\n' {
            begun = false;
            comment = false;
            continue;
        }
        if comment || (!begun && matches!(c, b' ' | b'\t' | b'\r')) {
            continue;
        }
        if !begun {
            begun = true;
            if c == b'#' {
                comment = true;
                continue;
            }
        }
        let nibble = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => continue,
        };
        assert!(digits < 2 * N, "a fact file holds more bytes than its table");
        bytes[digits / 2] |= if digits & 1 == 0 { nibble << 4 } else { nibble };
        digits += 1;
    }
    assert!(digits == 2 * N, "a fact file holds fewer bytes than its table");
    bytes
}
