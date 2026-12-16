use super::{HostShader, Translator, current};
use current::{Container, FourCC, HwStage, native::StageIo, structure};
use std::sync::OnceLock;

pub(in crate::pipeline) const PROGRAMS: [u64; 5] = [
    0x40bc_5fd0_52ac_fdf4,
    0xf8f7_1293_0c60_6707,
    0x294e_7cdd_91eb_d1f1,
    0xbc76_c37f_9fa3_672b,
    0x12b0_005a_30bc_18a9,
];
const RULE: &[u8] = b"single-wave tile branches v1";

fn requested(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

pub(in crate::pipeline) fn enabled() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| requested(std::env::var("KELVAROQ_WAVE64_EXACT").ok().as_deref()))
        && current::emit::host_uses_wave32()
        && super::chosen() == Translator::Current
}

pub(super) fn selected(translator: Translator, container: &[u8]) -> bool {
    if translator != Translator::Current || !enabled() {
        return false;
    }
    let digest = blake3::hash(container);
    PROGRAMS.contains(&u64::from_be_bytes(
        digest.as_bytes()[..8].try_into().unwrap(),
    ))
}

pub(super) fn rules(active: bool, base: [u8; 32]) -> [u8; 32] {
    if !active {
        return base;
    }
    let mut h = blake3::Hasher::new();
    h.update(RULE);
    h.update(&base);
    *h.finalize().as_bytes()
}

pub(in crate::pipeline) fn feed_context(h: &mut blake3::Hasher) {
    if enabled() {
        h.update(RULE);
        for hash in PROGRAMS {
            h.update(&hash.to_be_bytes());
        }
    }
}

pub(super) fn translate(container: &[u8]) -> Option<HostShader> {
    let c = Container::parse(container).ok()?;
    let native = current::native_programs(c.part(FourCC::DXIL)?.data)
        .ok()?
        .into_iter()
        .find(|p| p.stage == HwStage::Cs)?;
    emit(&c, &native)
}

pub(super) fn emit(c: &Container, native: &current::NativeProgram) -> Option<HostShader> {
    let StageIo::Cs(cs) = &native.io else {
        return None;
    };
    if !native.wave64 || cs.threads.iter().product::<u32>() != 64 {
        return None;
    }
    structure::without_live_quads(|| {
        let original = current::spill::build(native).ok()?;
        let queries = current::emit::host_queries()
            .then(|| current::emit::sites::substituted(c, native, &original))
            .flatten();
        let p = queries.as_ref().unwrap_or(&original);
        let ordinary = structure::structure(p).ok()?;
        let branches = ordinary
            .wave_any
            .iter()
            .enumerate()
            .filter_map(|(block, vote)| vote.map(|_| block))
            .collect();
        let wide = structure::structure_wide(p, &branches).ok()?;
        let io = current::io::raise(p, native).ok()?;
        let res = current::resource::track(p, &native.layout, native.stage, Some(&wide)).ok()?;
        let shader = current::emit::emit(c, native, p, &wide, &io, &res).ok()?;
        (current::emit::pinned_wave(&shader.dxil) != Some(64)).then_some(shader)
    })
}
