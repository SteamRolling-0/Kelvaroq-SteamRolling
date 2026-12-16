// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dxbc::{Container, FourCC};
use crate::ir::Reg;

pub(crate) struct Code {
    pub len: usize,
    pub fnv: u64,
    pub from: usize,
    pub to: usize,
    pub words: &'static [u32],
    pub every_host: bool,
}

pub(crate) const CODE: &[Code] = include!("by_hash/code.rs");

const SHADOW_ATLAS: &[Code] = include!("by_hash/shadow_atlas.rs");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileRole {
    Writer,
    Reader,
}

pub(crate) struct WideTile {
    pub role: TileRole,
    pub code: Code,
}

pub(crate) const WIDE_TILES: &[WideTile] = include!("by_hash/wide_tiles.rs");

const DEFRAG_SCAN: &[u32] = include!("by_hash/defrag_scan.rs");

const S_NOP: u32 = 0xBF80_0000;

fn code_rules(code: &[u8]) -> impl Iterator<Item = &'static Code> {
    let (len, fnv) = (code.len(), code_key(code));
    CODE.iter()
        .filter(|r| r.every_host || super::host_uses_wave32())
        .filter(move |r| r.len == len && r.fnv == fnv)
        .chain(SHADOW_ATLAS.iter().filter(move |r| r.len == len && r.fnv == fnv && crate::shadow_atlas::enabled()))
        .chain(wide_tiles_for(len, fnv))
}

pub(crate) fn wide_tiles_for(len: usize, fnv: u64) -> impl Iterator<Item = &'static Code> {
    let on = crate::wide_tiles::enabled();
    WIDE_TILES.iter().map(|t| &t.code).filter(move |r| on && r.len == len && r.fnv == fnv)
}

pub(crate) fn wide_tile_role(code: &[u8]) -> Option<TileRole> {
    let (len, fnv) = (code.len(), code_key(code));
    WIDE_TILES.iter().find(|t| t.code.len == len && t.code.fnv == fnv).map(|t| t.role)
}

pub(crate) fn replace_code(code: &mut [u8]) {
    let rules: Vec<&Code> = code_rules(code).collect();
    for rule in rules {
        let words = rule.words.iter().copied().chain(std::iter::repeat(S_NOP));
        for (at, word) in (rule.from..rule.to).step_by(4).zip(words) {
            code[at..at + 4].copy_from_slice(&word.to_le_bytes());
        }
    }
}

pub fn code_key(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Rules {
    pub swizzle_exec: bool,
    pub unread: &'static [Unread],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unread {
    pub join: usize,
    pub from: usize,
    pub regs: &'static [Reg],
}

const TABLE: &[(u64, &str, Rules)] = include!("by_hash/rules.rs");

fn key(c: &Container) -> Option<u64> {
    let code = c.part(FourCC::DXIL)?.data;
    let hash = blake3::hash(code);
    let mut first = [0u8; 8];
    first.copy_from_slice(&hash.as_bytes()[..8]);
    Some(u64::from_be_bytes(first))
}

pub(super) fn rules(c: &Container) -> Rules {
    let Some(key) = key(c) else {
        return Rules::default();
    };
    let Some(row) = TABLE.iter().find(|row| row.0 == key) else {
        return Rules::default();
    };
    row.2
}

thread_local! {
    static CURRENT: std::cell::Cell<Rules> =
        const { std::cell::Cell::new(Rules { swizzle_exec: false, unread: &[] }) };
}

pub(super) struct Entered(Rules);

impl Drop for Entered {
    fn drop(&mut self) {
        CURRENT.set(self.0);
    }
}

pub(super) fn enter(rules: Rules) -> Entered {
    Entered(CURRENT.replace(rules))
}

pub(super) fn current() -> Rules {
    CURRENT.get()
}

thread_local! {
    static HASH: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(super) struct EnteredHash(u64);

impl Drop for EnteredHash {
    fn drop(&mut self) {
        HASH.set(self.0);
    }
}

pub(super) fn enter_hash(hash: u64) -> EnteredHash {
    EnteredHash(HASH.replace(hash))
}

pub(super) fn current_hash() -> u64 {
    HASH.get()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    WaveWide,
    LanePairs,
    ConsoleBranches,
    WaveWideMade,
    LocalWaves,
}

const WHOLE: &[(u64, Rule)] = include!("by_hash/whole.rs");

const SHADOW_TILED: &[u64] = include!("by_hash/shadow_tiled.rs");

#[cfg(test)]
thread_local! {
    pub(super) static TEST_SHADOW_TILED: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

fn shadow_tiled_of(h: u64) -> bool {
    #[cfg(test)]
    if TEST_SHADOW_TILED.get() == Some(h) {
        return true;
    }
    SHADOW_TILED.contains(&h)
}

pub(super) fn pairs_refused(c: &Container) -> bool {
    pairs_refused_of(hash(c))
}

fn pairs_refused_of(h: u64) -> bool {
    shadow_tiled_of(h) && !super::shadow_tiled_pairs()
}

const IDLE_LDS_READS: &[u64] = include!("by_hash/idle_lds_reads.rs");

pub(super) fn idle_lds_reads(c: &Container) -> bool {
    idle_lds_reads_of(hash(c))
}

fn idle_lds_reads_of(h: u64) -> bool {
    IDLE_LDS_READS.contains(&h) || tile_lds_of(h).is_some()
}

const TILE_LDS: &[(u64, bool)] = include!("by_hash/tile_lds.rs");

const SSR_PREPASS: &[u64] = include!("by_hash/ssr_prepass.rs");

#[cfg(test)]
thread_local! {
    pub(super) static TEST_TILE_LDS: std::cell::Cell<Option<(u64, bool)>> = const { std::cell::Cell::new(None) };
    pub(super) static TEST_SSR_PREPASS: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

fn tile_lds_of(h: u64) -> Option<bool> {
    if super::tile_lds_meetings() {
        return None;
    }
    #[cfg(test)]
    if let Some((t, pairs)) = TEST_TILE_LDS.get()
        && t == h
    {
        return Some(pairs);
    }
    TILE_LDS.iter().find(|e| e.0 == h).map(|e| e.1)
}

fn ssr_prepass_of(h: u64) -> bool {
    if super::ssr_prepass_meetings() {
        return false;
    }
    #[cfg(test)]
    if TEST_SSR_PREPASS.get() == Some(h) {
        return true;
    }
    SSR_PREPASS.contains(&h)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RayIdReads {
    pub id_read: usize,
    pub miss: u32,
    pub reads: &'static [usize],
}

const RAY_ID_READS: &[(u64, RayIdReads)] = include!("by_hash/ray_id_reads.rs");

#[cfg(test)]
thread_local! {
    pub(super) static TEST_RAY_ID_READS: std::cell::Cell<Option<(u64, RayIdReads)>> = const { std::cell::Cell::new(None) };
}

pub(super) fn ray_id_reads_of(h: u64) -> Option<RayIdReads> {
    if !super::lower::ray_id_reads::on() {
        return None;
    }
    #[cfg(test)]
    if let Some((t, entry)) = TEST_RAY_ID_READS.get()
        && t == h
    {
        return Some(entry);
    }
    RAY_ID_READS.iter().find(|e| e.0 == h).map(|e| e.1)
}

pub(super) fn ray_id_reads() -> Option<RayIdReads> {
    ray_id_reads_of(current_hash())
}

const EXACT_FIRST_LANE: &[u64] = include!("by_hash/exact_first_lane.rs");

const ALIKE: &[u64] = include!("by_hash/alike.rs");

const HALF_WAVE_LDS: &[u64] = include!("by_hash/half_wave_lds.rs");

const BATCHED_LANE_READS: &[u64] = include!("by_hash/batched_lane_reads.rs");

const COUNTED_VIEWS: &[u64] = include!("by_hash/counted_views.rs");

const CHOSEN_SAMPLERS: &[u64] = include!("by_hash/chosen_samplers.rs");

const OWN_BARRIERS: &[(u64, u32)] = include!("by_hash/own_barriers.rs");

const ORDERED_VIEWS: &[u64] = include!("by_hash/ordered_views.rs");

const EXCHANGED_ADDS: &[u64] = include!("by_hash/exchanged_adds.rs");

const BOUNDED_SCALAR_READS: &[u64] = include!("by_hash/bounded_scalar_reads.rs");

fn bounded_scalar_reads() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_BOUNDED_SCALAR_READS_ON.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_BOUNDED_SCALAR_READS").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_BOUNDED_SCALAR_READS_ON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(super) static TEST_BOUNDED_SCALAR_READS: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

fn bounded_scalar_reads_of(h: u64) -> bool {
    if !bounded_scalar_reads() {
        return false;
    }
    #[cfg(test)]
    if TEST_BOUNDED_SCALAR_READS.get() == Some(h) {
        return true;
    }
    BOUNDED_SCALAR_READS.contains(&h)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Lowering {
    pub alike: bool,
    pub halves: bool,
    pub batch: bool,
    pub counted: bool,
    pub chosen_samplers: bool,
    pub own_barriers: Option<u32>,
    pub ordered_views: bool,
    pub exchanged_adds: bool,
    pub exact_first_lane: bool,
    pub bounded_scalar_reads: bool,
}

pub(super) fn lowering(c: &Container) -> Lowering {
    lowering_of(hash(c))
}

fn lowering_of(h: u64) -> Lowering {
    Lowering {
        alike: ALIKE.contains(&h),
        halves: HALF_WAVE_LDS.contains(&h),
        batch: BATCHED_LANE_READS.contains(&h),
        counted: COUNTED_VIEWS.contains(&h),
        chosen_samplers: CHOSEN_SAMPLERS.contains(&h),
        own_barriers: OWN_BARRIERS.iter().find(|e| e.0 == h).map(|e| e.1),
        ordered_views: ORDERED_VIEWS.contains(&h),
        exchanged_adds: EXCHANGED_ADDS.contains(&h),
        exact_first_lane: EXACT_FIRST_LANE.contains(&h),
        bounded_scalar_reads: bounded_scalar_reads_of(h),
    }
}

thread_local! {
    static LOWERING: std::cell::Cell<Lowering> =
        const { std::cell::Cell::new(Lowering {
            alike: false,
            halves: false,
            batch: false,
            counted: false,
            chosen_samplers: false,
            own_barriers: None,
            ordered_views: false,
            exchanged_adds: false,
            exact_first_lane: false,
            bounded_scalar_reads: false,
        }) };
}

pub(super) struct EnteredLowering(Lowering);

impl Drop for EnteredLowering {
    fn drop(&mut self) {
        LOWERING.set(self.0);
    }
}

pub(super) fn enter_lowering(l: Lowering) -> EnteredLowering {
    EnteredLowering(LOWERING.replace(l))
}

pub(super) fn current_lowering() -> Lowering {
    LOWERING.get()
}

pub(super) const STRIPPED_GONE: &[u64] = include!("by_hash/stripped_gone.rs");

pub(super) fn stripped_gone(c: &Container) -> bool {
    stripped_gone_of(hash(c))
}

fn stripped_gone_of(h: u64) -> bool {
    STRIPPED_GONE.contains(&h) || pairs_refused_of(h)
}

pub(super) fn hash(c: &Container) -> u64 {
    let h = blake3::hash(c.raw);
    u64::from_be_bytes(h.as_bytes()[..8].try_into().expect("8 bytes"))
}

pub(super) fn rule(c: &Container) -> Option<Rule> {
    rule_of(hash(c))
}

fn rule_of(h: u64) -> Option<Rule> {
    if shadow_tiled_of(h) {
        return super::shadow_tiled_pairs().then_some(Rule::LanePairs);
    }
    if tile_lds_of(h) == Some(true) || ssr_prepass_of(h) {
        return Some(Rule::LanePairs);
    }
    WHOLE.iter().find(|e| e.0 == h).map(|e| e.1)
}

pub const NO_RULES: [u8; 32] = [0; 32];

pub fn rules_for(container: &[u8]) -> [u8; 32] {
    let Ok(c) = Container::parse(container) else {
        return NO_RULES;
    };
    let h = hash(&c);
    let mut f = Feed(blake3::Hasher::new());
    let mut any = false;
    let decoded = super::translated(&c).ok();
    let program = decoded.as_ref().map(|d| &d.program);
    for rule in program.iter().flat_map(|p| code_rules(&p.code)) {
        let Code { len, fnv, from, to, words, every_host } = rule;
        f.u64(1);
        f.usize(*len);
        f.u64(*fnv);
        f.usize(*from);
        f.usize(*to);
        f.list(words, |f, &w| f.u32(w));
        f.bool(*every_host);
        any = true;
    }
    let r = rules(&c);
    if r != Rules::default() {
        let Rules { swizzle_exec, unread } = r;
        f.u64(2);
        f.bool(swizzle_exec);
        f.list(unread, |f, u| {
            let Unread { join, from, regs } = u;
            f.usize(*join);
            f.usize(*from);
            f.list(regs, |f, &r| f.reg(r));
        });
        any = true;
    }
    if let Some(rule) = rule_of(h) {
        f.u64(3);
        f.u64(match rule {
            Rule::WaveWide => 0,
            Rule::LanePairs => 1,
            Rule::ConsoleBranches => 2,
            Rule::WaveWideMade => 3,
            Rule::LocalWaves if super::lane_slots() => 5,
            Rule::LocalWaves => 4,
        });
        any = true;
    }
    let l = lowering_of(h);
    if (Lowering { exact_first_lane: false, bounded_scalar_reads: false, ..l }) != Lowering::default() {
        let Lowering {
            alike,
            halves,
            batch,
            counted,
            chosen_samplers,
            own_barriers,
            ordered_views,
            exchanged_adds,
            exact_first_lane: _,
            bounded_scalar_reads: _,
        } = l;
        f.u64(4);
        for on in [alike, halves, batch, counted, chosen_samplers] {
            f.bool(on);
        }
        match own_barriers {
            None => f.u64(0),
            Some(dwords) => {
                f.u64(1);
                f.u32(dwords);
            }
        }
        f.bool(ordered_views);
        f.bool(exchanged_adds);
        any = true;
    }
    if l.exact_first_lane {
        f.u64(9);
        any = true;
    }
    if l.bounded_scalar_reads {
        f.u64(13);
        any = true;
    }
    if idle_lds_reads_of(h) {
        f.u64(5);
        any = true;
    }
    if stripped_gone_of(h) {
        f.u64(6);
        any = true;
    }
    if pairs_refused_of(h) {
        f.u64(10);
        any = true;
    }
    if let Some(RayIdReads {
        id_read,
        miss,
        reads,
    }) = ray_id_reads_of(h)
    {
        f.u64(11);
        f.usize(id_read);
        f.u32(miss);
        f.list(reads, |f, &at| f.usize(at));
        any = true;
    }
    if let Some(d) = &decoded
        && d.program.stage == crate::native::HwStage::Ps
        && super::color_slots::compact_exports()
        && super::color_slots::spread(d.cb_shader_mask)
    {
        f.u64(12);
        any = true;
    }
    any |= super::sites::feed(h, &mut f);
    if any { *f.0.finalize().as_bytes() } else { NO_RULES }
}

pub(super) struct Feed(blake3::Hasher);

impl Feed {
    pub(super) fn u64(&mut self, v: u64) {
        self.0.update(&v.to_le_bytes());
    }

    pub(super) fn usize(&mut self, v: usize) {
        self.u64(v as u64);
    }

    pub(super) fn u32(&mut self, v: u32) {
        self.u64(u64::from(v));
    }

    pub(super) fn u8(&mut self, v: u8) {
        self.u64(u64::from(v));
    }

    pub(super) fn bool(&mut self, v: bool) {
        self.u64(u64::from(v));
    }

    pub(super) fn reg(&mut self, r: Reg) {
        match r {
            Reg::S(n) => {
                self.u64(0);
                self.u8(n);
            }
            Reg::Scc => self.u64(1),
            Reg::V(n) => {
                self.u64(2);
                self.u8(n);
            }
        }
    }

    pub(super) fn list<T>(&mut self, items: &[T], mut each: impl FnMut(&mut Self, &T)) {
        self.usize(items.len());
        for item in items {
            each(self, item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BOUNDED_SCALAR_READS, EXACT_FIRST_LANE, IDLE_LDS_READS, Lowering, Rule, SHADOW_TILED, SSR_PREPASS, STRIPPED_GONE, TILE_LDS, WHOLE,
        idle_lds_reads_of, lowering_of, pairs_refused_of, rule_of, rules_for, stripped_gone_of,
    };

    #[test]
    fn a_program_has_one_entry_in_each_table() {
        for (n, &(h, _)) in WHOLE.iter().enumerate() {
            assert!(!WHOLE[..n].iter().any(|e| e.0 == h), "{h:016x} twice in WHOLE");
        }
        for (n, &h) in IDLE_LDS_READS.iter().enumerate() {
            assert!(!IDLE_LDS_READS[..n].contains(&h), "{h:016x} twice in IDLE_LDS_READS");
        }
    }

    #[test]
    fn the_tiled_shadow_programs_are_lane_pairs() {
        for asked in [None, Some(true), Some(false)] {
            let was = super::super::TEST_SHADOW_TILED_PAIRS.replace(asked);
            the_eleven_are_lane_pairs();
            super::super::TEST_SHADOW_TILED_PAIRS.set(was);
        }
    }

    fn the_eleven_are_lane_pairs() {
        let pairs = [
            0x804b_342c_b4b9_d1e9,
            0x65de_113e_23fa_4fdd,
            0x466e_c41d_3f9d_24c0,
            0x56f3_bf2d_9388_e5a7,
            0x31d7_0320_7b51_549a,
            0x240c_b516_c1af_0bc3,
            0xb4b0_4272_3270_7598,
            0x1d44_a723_bdeb_bf27,
            0xabd7_a221_0689_8c66,
            0xab54_55fc_6abb_804f,
            0xd7db_5773_1ada_919b,
        ];
        for h in pairs {
            assert_eq!(rule_of(h), Some(Rule::LanePairs), "{h:016x}");
        }
        assert_eq!(rule_of(0x191e_caed_66ee_a3b1), None, "the replaced CS_ShadowRenderTiledCascades");
    }

    #[test]
    fn the_six_tiled_shadow_programs_refuse_lane_pairs_unless_asked() {
        let six = [
            0xf133_e35e_fed2_a48a,
            0x20b7_8ee1_2ecd_b57d,
            0xce79_e9eb_a7ae_0348,
            0xfa0b_d10a_35bf_ef3c,
            0x922e_1d0e_e1e1_9a85,
            0xbe6c_e5d8_49d5_1127,
        ];
        assert_eq!(SHADOW_TILED, six);
        let mode = |pairs: Option<bool>, h: u64| {
            let was = super::super::TEST_SHADOW_TILED_PAIRS.replace(pairs);
            let r = (rule_of(h), pairs_refused_of(h), stripped_gone_of(h));
            super::super::TEST_SHADOW_TILED_PAIRS.set(was);
            r
        };
        for h in six {
            assert!(!WHOLE.iter().any(|e| e.0 == h) && !STRIPPED_GONE.contains(&h), "{h:016x} in another table");
            for general in [None, Some(false)] {
                assert_eq!(mode(general, h), (None, true, true), "{h:016x}: the general form");
            }
            assert_eq!(mode(Some(true), h), (Some(Rule::LanePairs), false, false), "{h:016x}, BREAK: lane pairs as before");
        }
        for other in [0x804b_342c_b4b9_d1e9, 0x191e_caed_66ee_a3b1, 0x0a5e_cfee_6b79_e13b] {
            assert_eq!(mode(Some(false), other), mode(Some(true), other), "{other:016x}");
            assert!(!mode(Some(false), other).1, "{other:016x}");
        }
    }

    #[test]
    fn the_exact_first_lane_list_names_its_programs_once() {
        for (n, &h) in EXACT_FIRST_LANE.iter().enumerate() {
            assert!(!EXACT_FIRST_LANE[..n].contains(&h), "{h:016x} twice in EXACT_FIRST_LANE");
            assert!(lowering_of(h).exact_first_lane, "{h:016x}");
            assert!(rule_of(h) != Some(Rule::LanePairs), "{h:016x}: a tiled shadow program");
        }
        assert_eq!(lowering_of(0x65de_113e_23fa_4fdd), Lowering::default(), "CS_ShadowRenderTiledMisc keeps the shortcut");
        assert_eq!(rules_for(&[]), super::NO_RULES);
    }

    #[test]
    fn the_tile_and_ssr_programs_follow_their_switches() {
        let with = |meetings: bool, f: &dyn Fn() -> bool| {
            let tile = super::super::TEST_TILE_LDS_MEETINGS.replace(Some(meetings));
            let ssr = super::super::TEST_SSR_PREPASS_MEETINGS.replace(Some(meetings));
            let r = f();
            super::super::TEST_SSR_PREPASS_MEETINGS.set(ssr);
            super::super::TEST_TILE_LDS_MEETINGS.set(tile);
            r
        };
        assert_eq!(TILE_LDS.len(), 4);
        for &(h, pairs) in TILE_LDS {
            assert!(!IDLE_LDS_READS.contains(&h) && !WHOLE.iter().any(|e| e.0 == h), "{h:016x} in another table");
            assert!(with(false, &|| idle_lds_reads_of(h) && (rule_of(h) == Some(Rule::LanePairs)) == pairs), "{h:016x}");
            let named = || idle_lds_reads_of(h) || rule_of(h).is_some() || stripped_gone_of(h) || lowering_of(h) != Lowering::default();
            assert!(with(true, &|| !named()), "{h:016x}, meetings: still named by a table");
        }
        assert_eq!(SSR_PREPASS.len(), 2);
        for &h in SSR_PREPASS {
            assert!(!WHOLE.iter().any(|e| e.0 == h), "{h:016x} in WHOLE");
            assert!(IDLE_LDS_READS.contains(&h) && STRIPPED_GONE.contains(&h), "{h:016x}: the fallback's tables");
            assert!(with(false, &|| rule_of(h) == Some(Rule::LanePairs)), "{h:016x}");
            assert!(with(true, &|| rule_of(h).is_none() && stripped_gone_of(h)), "{h:016x}, meetings");
        }
        for name in ["KELVAROQ_TILE_LDS_FORM", "KELVAROQ_SSR_PREPASS_FORM"] {
            assert!(crate::SWITCHES.contains(&name), "{name} out of the cache key");
        }
    }

    #[test]
    fn the_bounded_scalar_reads_name_the_decoration_blur_alone() {
        let with = |on: bool, h: u64| {
            let was = super::TEST_BOUNDED_SCALAR_READS_ON.replace(Some(on));
            let l = lowering_of(h);
            super::TEST_BOUNDED_SCALAR_READS_ON.set(was);
            l
        };
        assert_eq!(BOUNDED_SCALAR_READS, [0xfd67_a8f1_ed9d_bd52, 0x99c7_7b68_6a2d_332c]);
        for &h in BOUNDED_SCALAR_READS {
            assert_eq!(with(true, h), Lowering { bounded_scalar_reads: true, ..Lowering::default() }, "{h:016x}");
            assert_eq!(with(false, h), Lowering::default(), "{h:016x}, BREAK");
            assert!(rule_of(h).is_none() && !idle_lds_reads_of(h) && !stripped_gone_of(h), "{h:016x} in another table");
        }
        assert!(!with(true, 0xfd67_a8f1_ed9d_bd53).bounded_scalar_reads);
        assert!(!crate::SWITCHES.contains(&"KELVAROQ_BOUNDED_SCALAR_READS"), "a switch that keys every translation");
    }

    #[test]
    fn the_shadow_mask_programs_are_wave_wide() {
        for h in [0x0a5e_cfee_6b79_e13b, 0xbc76_c37f_9fa3_672b, 0x12b0_005a_30bc_18a9] {
            assert_eq!(rule_of(h), Some(Rule::WaveWide), "{h:016x}");
            assert!(IDLE_LDS_READS.contains(&h), "{h:016x}");
        }
    }
}
