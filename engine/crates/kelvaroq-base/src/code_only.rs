// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub fn code_only(source: &str) -> Vec<u8> {
    let b = source.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    let mut space = false;
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            space = true;
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let mut depth = 0usize;
            while i < b.len() {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            space = true;
            continue;
        }
        if c.is_ascii_whitespace() {
            space = true;
            i += 1;
            continue;
        }
        if space && !out.is_empty() {
            out.push(b' ');
        }
        space = false;
        let end = literal_end(b, i, i > 0 && word(b[i - 1]));
        out.extend_from_slice(&b[i..end]);
        i = end;
    }
    out
}

fn literal_end(b: &[u8], i: usize, after_word: bool) -> usize {
    let c = b[i];
    if !after_word && (c == b'r' || (c == b'b' && b.get(i + 1) == Some(&b'r'))) {
        let mut j = i + if c == b'b' { 2 } else { 1 };
        let mut hashes = 0;
        while b.get(j) == Some(&b'#') {
            hashes += 1;
            j += 1;
        }
        if b.get(j) == Some(&b'"') {
            j += 1;
            while j < b.len() {
                if b[j] == b'"' && b.get(j + 1..j + 1 + hashes).is_some_and(|t| t.iter().all(|&h| h == b'#')) {
                    return j + 1 + hashes;
                }
                j += 1;
            }
            return b.len();
        }
    }
    if c == b'"' {
        let mut j = i + 1;
        while j < b.len() && b[j] != b'"' {
            if b[j] == b'\\' {
                j += 1;
            }
            j += 1;
        }
        return (j + 1).min(b.len());
    }
    if c == b'\'' {
        if b.get(i + 1) == Some(&b'\\') {
            let mut j = i + 3;
            while j < b.len() && b[j] != b'\'' {
                j += 1;
            }
            return (j + 1).min(b.len());
        }
        if let Some(&first) = b.get(i + 1) {
            let len = match first {
                0x00..=0x7f => 1,
                0xc0..=0xdf => 2,
                0xe0..=0xef => 3,
                _ => 4,
            };
            if b.get(i + 1 + len) == Some(&b'\'') {
                return i + 2 + len;
            }
        }
    }
    i + 1
}
