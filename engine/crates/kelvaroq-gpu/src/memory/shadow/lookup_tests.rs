// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn entry(end: u64) -> Entry<()> {
    Entry { end, shadow: None, taken: false, upload: false, object: None, trimmed: 0, back: false }
}

#[test]
fn holding_span_preserves_overlaps_and_cache_bounds() {
    let mut map = BTreeMap::new();
    for i in 0..90 {
        let base = (i / 3) * 8;
        map.insert((base, i as usize), entry(base + [48, 24, 8][i as usize % 3]));
    }
    for address in 0..264 {
        for len in [1, 8, 16, 24, 45, 64] {
            let end = address + len;
            let answer = holding_span(&map, address, end);
            assert_eq!(answer.as_ref().map(|h| h.key), holding(&map, address, end));
            if let Some(hit) = answer {
                assert!(std::ptr::eq(hit.entry, &map[&hit.key]));
                let last = map.keys().filter(|k| k.0 <= address).next_back().unwrap().0;
                let passed = map.iter().filter(|(k, _)| **k > hit.key && k.0 <= address)
                    .map(|(_, e)| e.end).max().unwrap_or(0);
                assert_eq!(hit.from, last.max(passed));
                let upper = map.keys().find(|k| k.0 > address).map_or(u64::MAX, |k| k.0);
                assert_eq!(next_start(&map, address), upper);
            }
        }
    }
}

#[test]
fn trimmed_view_cannot_hide_a_larger_alias() {
    let mut map = BTreeMap::from([((100, 0), entry(129)), ((100, 1), entry(127))]);
    assert_eq!(padding_candidate(&map, 100, 132).unwrap().end, 129);
    assert!(padding_candidate(&map, 101, 133).is_none());
    map.insert((99, 0), entry(132));
    assert!(padding_candidate(&map, 100, 132).is_none());
    map.remove(&(99, 0));
    map.insert((100, 2), entry(135));
    assert!(padding_candidate(&map, 100, 132).is_none());
}

#[test]
fn predecessor_search_still_has_a_64_entry_limit() {
    let mut map = BTreeMap::from([((0, 0), entry(200))]);
    for i in 1..64 {
        map.insert((i, 0), entry(i + 1));
    }
    assert_eq!(holding_span(&map, 100, 110).unwrap().key, (0, 0));
    map.insert((64, 0), entry(65));
    assert!(holding_span(&map, 100, 110).is_none());
    assert_eq!(next_start(&map, u64::MAX), u64::MAX);
}
