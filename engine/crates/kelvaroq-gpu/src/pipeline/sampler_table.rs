// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) struct Entry {
    pub(crate) filter: u32,
    pub(crate) address: [u32; 3],
    pub(crate) mip_lod_bias: u32,
    pub(crate) max_anisotropy: u32,
    pub(crate) comparison: u32,
    pub(crate) border: u32,
    pub(crate) min_lod: u32,
    pub(crate) max_lod: u32,
}

impl Entry {
    pub(crate) const fn of(v: [u32; 10]) -> Entry {
        Entry {
            filter: v[0],
            address: [v[1], v[2], v[3]],
            mip_lod_bias: v[4],
            max_anisotropy: v[5],
            comparison: v[6],
            border: v[7],
            min_lod: v[8],
            max_lod: v[9],
        }
    }

    pub(crate) const fn values(&self) -> [u32; 10] {
        let [u, v, w] = self.address;
        [
            self.filter,
            u,
            v,
            w,
            self.mip_lod_bias,
            self.max_anisotropy,
            self.comparison,
            self.border,
            self.min_lod,
            self.max_lod,
        ]
    }
}

const LOD_12: u32 = 0x4140_0000;
const MINUS_HALF: u32 = 0xBF00_0000;
const MINUS_ONE_AND_A_HALF: u32 = 0xBFC0_0000;
const FLOAT_MAX: u32 = 0x7F7F_FFFF;

pub(crate) const LINEAR_CLAMP: Entry = Entry::of([0x15, 3, 3, 3, 0, 0, 1, 0, 0, FLOAT_MAX]);

pub(crate) const TABLE: [Entry; 26] = [
    Entry::of([0x00, 1, 1, 1, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x00, 3, 3, 3, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x00, 4, 4, 1, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x00, 4, 4, 4, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x14, 1, 1, 1, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x14, 1, 1, 4, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x14, 3, 3, 3, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x14, 4, 4, 4, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x15, 1, 1, 1, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x15, 1, 1, 1, MINUS_HALF, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x15, 3, 1, 1, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x15, 3, 3, 1, 0, 1, 1, 0, 0, LOD_12]),
    LINEAR_CLAMP,
    Entry::of([0x15, 3, 3, 3, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x15, 3, 4, 1, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x15, 4, 4, 1, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x15, 4, 4, 3, 0, 1, 1, 2, 0, LOD_12]),
    Entry::of([0x15, 4, 4, 4, 0, 1, 1, 0, 0, LOD_12]),
    Entry::of([0x15, 4, 4, 4, 0, 1, 1, 2, 0, LOD_12]),
    Entry::of([0x55, 1, 1, 1, 0, 4, 1, 0, 0, LOD_12]),
    Entry::of([0x55, 1, 1, 1, MINUS_ONE_AND_A_HALF, 2, 1, 0, 0, LOD_12]),
    Entry::of([0x55, 3, 3, 3, 0, 4, 1, 0, 0, LOD_12]),
    Entry::of([0x55, 3, 3, 3, 0, 8, 1, 0, 0, LOD_12]),
    Entry::of([0x55, 4, 4, 4, 0, 4, 1, 0, 0, LOD_12]),
    Entry::of([0x95, 3, 3, 3, 0, 1, 4, 0, 0, LOD_12]),
    Entry::of([0x95, 4, 4, 3, 0, 1, 4, 2, 0, LOD_12]),
];

pub(crate) fn encoding() -> Vec<u8> {
    let mut bytes = b"kelvaroq static sampler table\n".to_vec();
    bytes.extend_from_slice(&(TABLE.len() as u32).to_le_bytes());
    for value in TABLE.iter().flat_map(Entry::values) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

pub(crate) fn version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| blake3::hash(&encoding()).to_hex()[..32].to_owned())
}

pub(crate) fn place(entry: &Entry) -> Option<usize> {
    TABLE.binary_search(entry).ok()
}

pub(crate) fn line(entry: &Entry) -> String {
    let mut text = String::new();
    for (i, value) in entry.values().iter().enumerate() {
        if i > 0 {
            text.push(' ');
        }
        text += &format!("{value:x}");
    }
    text
}

pub(crate) fn in_root_part(part: &[u8]) -> Option<Vec<Entry>> {
    const SAMPLER: usize = 13 * 4;
    let word = |at: usize| -> Option<u32> {
        let bytes = part.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    if !matches!(word(0)?, 1 | 2) {
        return None;
    }
    let (count, first) = (word(12)? as usize, word(16)? as usize);
    if count > part.len() / SAMPLER {
        return None;
    }
    (0..count)
        .map(|i| {
            let at = first.checked_add(i * SAMPLER)?;
            part.get(at..at.checked_add(SAMPLER)?)?;
            let mut values = [0u32; 10];
            for (k, value) in values.iter_mut().enumerate() {
                *value = word(at + 4 * k)?;
            }
            Some(Entry::of(values))
        })
        .collect()
}

pub(crate) fn switched_on(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Naming {
    AsBefore,
    Table,
    NoBlob(Vec<Entry>),
}

pub(crate) fn naming(samplers: Option<&[Entry]>, on: bool, made_first: bool) -> Naming {
    if !on {
        return Naming::AsBefore;
    }
    let Some(samplers) = samplers else {
        return Naming::NoBlob(Vec::new());
    };
    if samplers.is_empty() {
        return Naming::AsBefore;
    }
    let mut outside: Vec<Entry> = samplers.iter().copied().filter(|s| place(s).is_none()).collect();
    outside.sort_unstable();
    outside.dedup();
    if outside.is_empty() && made_first { Naming::Table } else { Naming::NoBlob(outside) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEASURED: &str = "\
14 3 3 3 0 1 1 0 0 41400000
0 3 3 3 0 1 1 0 0 41400000
15 3 3 3 0 0 1 0 0 7f7fffff
15 3 3 3 0 1 1 0 0 41400000
14 1 1 1 0 1 1 0 0 41400000
95 3 3 3 0 1 4 0 0 41400000
15 4 4 4 0 1 1 0 0 41400000
15 1 1 1 0 1 1 0 0 41400000
0 4 4 4 0 1 1 0 0 41400000
55 1 1 1 0 4 1 0 0 41400000
0 1 1 1 0 1 1 0 0 41400000
95 4 4 3 0 1 4 2 0 41400000
15 4 4 3 0 1 1 2 0 41400000
14 4 4 4 0 1 1 0 0 41400000
0 4 4 1 0 1 1 0 0 41400000
15 3 1 1 0 1 1 0 0 41400000
14 1 1 4 0 1 1 0 0 41400000
15 3 3 1 0 1 1 0 0 41400000
15 1 1 1 bf000000 1 1 0 0 41400000
55 3 3 3 0 8 1 0 0 41400000
55 3 3 3 0 4 1 0 0 41400000
15 4 4 1 0 1 1 0 0 41400000
15 3 4 1 0 1 1 0 0 41400000
15 4 4 4 0 1 1 2 0 41400000
55 1 1 1 bfc00000 2 1 0 0 41400000
55 4 4 4 0 4 1 0 0 41400000
";

    fn read(line: &str) -> Option<Entry> {
        let mut values = [0u32; 10];
        let mut words = line.split(' ');
        for value in &mut values {
            *value = u32::from_str_radix(words.next()?, 16).ok()?;
        }
        words.next().is_none().then_some(Entry::of(values))
    }

    fn root_part(version: u32, samplers: &[Entry]) -> Vec<u8> {
        let mut words = vec![version, 0, 24, samplers.len() as u32, 24, 0];
        for (i, s) in samplers.iter().enumerate() {
            words.extend(s.values());
            words.extend([i as u32, 7, 0]);
        }
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn the_table_is_in_ascending_order_with_no_entry_twice() {
        for pair in TABLE.windows(2) {
            assert!(pair[0] < pair[1], "{} then {}", line(&pair[0]), line(&pair[1]));
        }
        for (i, entry) in TABLE.iter().enumerate() {
            assert_eq!(place(entry), Some(i));
            assert_eq!(Entry::of(entry.values()), *entry);
        }
    }

    #[test]
    fn the_table_is_the_measured_samplers_and_the_layer_s_own() {
        let measured: Vec<Entry> = MEASURED.lines().map(|l| read(l).unwrap_or_else(|| panic!("{l}"))).collect();
        assert_eq!(measured.len(), 26);
        for (text, entry) in MEASURED.lines().zip(&measured) {
            assert_eq!(line(entry), text, "a line reads back as written");
            assert!(place(entry).is_some(), "{text} is in the table");
        }
        let mut sorted = measured.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, TABLE, "the table is the measured samplers, each once, in order");
        assert!(place(&LINEAR_CLAMP).is_some(), "the layer's own");
    }

    #[test]
    fn the_table_s_version_is_frozen() {
        assert_eq!(encoding().len(), 30 + 4 + 26 * 40);
        assert_eq!(
            version(),
            "e21f825940bc354e0022d475301bb364",
            "a change of the table makes a new version: every blob named with it is made again"
        );
    }

    #[test]
    fn a_root_part_s_static_samplers_are_read_in_their_order() {
        let samplers = [TABLE[24], LINEAR_CLAMP, TABLE[9]];
        for version in [1, 2] {
            assert_eq!(in_root_part(&root_part(version, &samplers)), Some(samplers.to_vec()));
        }
        assert_eq!(in_root_part(&root_part(2, &[])), Some(Vec::new()));
        assert_eq!(in_root_part(&root_part(3, &samplers)), None);
        let whole = root_part(2, &samplers);
        assert_eq!(in_root_part(&whole[..whole.len() - 1]), None, "a sampler cut short");
        assert_eq!(in_root_part(&whole[..20]), None, "a header cut short");
        let mut far = whole.clone();
        far[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(in_root_part(&far), None, "samplers past the end");
        let mut many = whole;
        many[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(in_root_part(&many), None, "more samplers than bytes");
    }

    #[test]
    fn the_switch_is_on_unless_0() {
        assert!(switched_on(None), "on by default");
        for on in ["1", "", "yes", "true", " 0", "0 ", "2"] {
            assert!(switched_on(Some(std::ffi::OsStr::new(on))), "{on:?}");
        }
        assert!(!switched_on(Some(std::ffi::OsStr::new("0"))), "0 turns it off");
    }

    #[test]
    fn the_naming_of_a_blob_follows_its_static_samplers() {
        let unknown = Entry::of([0x15, 1, 1, 1, 0, 16, 1, 0, 0, LOD_12]);
        assert_eq!(place(&unknown), None);
        let known = [TABLE[24], TABLE[0]];
        assert_eq!(naming(Some(&[]), true, true), Naming::AsBefore);
        assert_eq!(naming(Some(&known), true, true), Naming::Table);
        assert_eq!(naming(Some(&[known[0], unknown, unknown]), true, true), Naming::NoBlob(vec![unknown]));
        assert_eq!(naming(Some(&known), true, false), Naming::NoBlob(Vec::new()));
        assert_eq!(naming(None, true, true), Naming::NoBlob(Vec::new()));
        for samplers in [Some(&known[..]), Some(&[unknown][..]), Some(&[][..]), None] {
            assert_eq!(naming(samplers, false, true), Naming::AsBefore);
        }
    }
}
