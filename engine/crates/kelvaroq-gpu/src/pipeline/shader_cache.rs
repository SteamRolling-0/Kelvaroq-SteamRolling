// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::content_cache::{Cache, Converter};
use super::translator::{self, Prune, Translator};
use kelvaroq_shader::emit::{HostShader, StaticSampler, UserData};
use kelvaroq_shader::resource::RootIndexedView;
use kelvaroq_shader::{HwStage, RootType};

static CACHE: OnceLock<Cache> = OnceLock::new();
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);

pub fn use_shader_cache(dir: PathBuf) {
    match Cache::open(dir) {
        Ok(cache) => {
            let _ = CACHE.set(cache);
        }
        Err(e) => tracing::warn!(error = %e, "shader cache: cannot be opened, every shader is translated afresh"),
    }
}

pub(crate) fn counts() -> (u64, u64) {
    (HITS.load(Ordering::Relaxed), MISSES.load(Ordering::Relaxed))
}

pub(super) fn build() -> &'static [u8; 32] {
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| {
        let translator = translator::chosen();
        let limit = translator.loop_limit();
        if limit != translator.default_loop_limit() {
            tracing::info!(
                limit,
                "KELVAROQ_SHADER_LOOP_LIMIT: translated loops stop sooner"
            );
        }
        if translator.mesh_early_outputs() {
            tracing::info!(
                "mesh outputs stored where their values are made (KELVAROQ_MESH_EARLY_OUTPUTS on by default, 0 off)"
            );
        } else {
            tracing::info!("KELVAROQ_MESH_EARLY_OUTPUTS=0: mesh outputs stored at their exports, as in test.37");
        }
        match translator.execz_wave_skip() {
            "off" => tracing::info!(
                "EXECZ regions: the scalar part stays behind the lane's test, as in test.37 \
                 (KELVAROQ_EXECZ_WAVE_SKIP off by default, auto or 1 on)"
            ),
            mode => tracing::info!(mode, "KELVAROQ_EXECZ_WAVE_SKIP: EXECZ regions run their scalar part for the wave"),
        }
        crate::submission::descriptor::host::probe_view_limit();
        build_for(translator)
    })
}

fn build_for(translator: Translator) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(translator.identity());
    hash.update(&super::code_digest::SHADER_CACHE);
    hash.update(&translator.loop_limit().to_le_bytes());
    hash.update(&translator.view_heap_limit().to_le_bytes());
    hash.update(&translator.view_title_limit().to_le_bytes());
    for name in translator.switches() {
        hash.update(name.as_bytes());
        hash.update(b"=");
        if let Some(value) = std::env::var_os(name) {
            hash.update(value.as_encoded_bytes());
        }
        hash.update(&[0]);
    }
    hash.update(translator::SWITCH.as_bytes());
    hash.update(b"=");
    hash.update(translator.name().as_bytes());
    hash.update(&[0]);
    hash.update(&translator.shader_opt().to_le_bytes());
    *hash.finalize().as_bytes()
}

pub(crate) fn host_shader(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| translator::chosen().translate(c).map_err(|e| e.to_string());
    translation(container, "shader.dxil", translate)
}

pub(crate) fn host_shader_quad_masked(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| translator::chosen().translate_quad_masked(c).map_err(|e| e.to_string());
    translation(container, "shader-quad-mask.dxil", translate)
}

pub(crate) fn host_shader_fp16(
    container: &[u8],
    quad_masked: bool,
    prune: Option<&Prune>,
    fp16: u8,
) -> Result<HostShader, String> {
    let p = prune.cloned();
    let translate = move |c: &[u8]| {
        let translator = translator::chosen();
        translator
            .with_fp16_exports(fp16, || {
                let made = || {
                    if quad_masked {
                        translator.translate_quad_masked(c)
                    } else {
                        translator.translate(c)
                    }
                };
                match &p {
                    Some(p) => translator.with_pruned_outputs(p, made),
                    None => made(),
                }
            })
            .map_err(|e| e.to_string())
    };
    let id = if quad_masked { "shader-quad-mask-fp16.dxil" } else { "shader-fp16.dxil" };
    let mut more = format!("16-bit float exports {fp16:#04x}").into_bytes();
    if let Some(p) = prune {
        more.extend_from_slice(&p.key());
    }
    translation_keyed(container, id, Some(&more), translate)
}

pub(crate) fn host_shader_pruned(container: &[u8], quad_masked: bool, prune: &Prune) -> Result<HostShader, String> {
    let p = prune.clone();
    let translate = move |c: &[u8]| {
        let translator = translator::chosen();
        translator
            .with_pruned_outputs(&p, || {
                if quad_masked {
                    translator.translate_quad_masked(c)
                } else {
                    translator.translate(c)
                }
            })
            .map_err(|e| e.to_string())
    };
    let id = if quad_masked { "shader-quad-mask-pruned.dxil" } else { "shader-pruned.dxil" };
    translation_keyed(container, id, Some(&prune.key()), translate)
}

pub(crate) fn host_shader_wave_retry(container: &[u8], unpinned: bool) -> Result<HostShader, String> {
    let translator = translator::chosen();
    let translate = |c: &[u8]| translator.translate(c).map_err(|e| e.to_string());
    if unpinned {
        translator.with_wave_unpinned(|| translation(container, "shader-unpinned.dxil", translate))
    } else {
        translator.with_host_wave(32, || translation(container, "shader-host-wave32.dxil", translate))
    }
}

fn translation(
    container: &[u8],
    id: &'static str,
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    translation_keyed(container, id, None, translate)
}

fn translation_keyed(
    container: &[u8],
    id: &'static str,
    more: Option<&[u8]>,
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    crate::raytracing::structures::queries();
    let translator = translator::chosen();
    let fixed: Vec<u8>;
    let more = if translator.fixed_rows_asked() {
        fixed = [more.unwrap_or_default(), b" constant user-data rows"].concat();
        Some(&fixed[..])
    } else {
        more
    };
    match CACHE.get() {
        Some(cache) => cached(
            cache,
            id,
            build(),
            translator.host_profile().key(),
            u8::from(translator.differs_by_diagnostics(container))
                | u8::from(translator.differs_without_queries(container)) << 1,
            &match more {
                Some(more) => {
                    let mut h = blake3::Hasher::new();
                    h.update(&translator.rules_for(container));
                    h.update(more);
                    *h.finalize().as_bytes()
                }
                None => translator.rules_for(container),
            },
            container,
            translate,
        ),
        None => translate(container),
    }
}

struct Translate<F> {
    id: &'static str,
    translate: F,
    ran: AtomicBool,
}

impl<F: Fn(&[u8]) -> Result<HostShader, String> + Send + Sync> Converter for Translate<F> {
    fn id(&self) -> &'static str {
        self.id
    }
    fn version(&self) -> u32 {
        3
    }
    fn convert(&self, input: &[u8]) -> anyhow::Result<Vec<u8>> {
        self.ran.store(true, Ordering::Relaxed);
        let shader = (self.translate)(&input[KEYED..]).map_err(anyhow::Error::msg)?;
        let _zone = kelvaroq_tracy::zone!("shader cache: encode");
        Ok(encode(&shader))
    }
}

const KEYED: usize = 32 + 1 + 1 + 32;

fn key_input(build: &[u8; 32], profile: u8, marks: u8, rules: &[u8; 32], container: &[u8]) -> Vec<u8> {
    [&build[..], &[profile], &[marks], &rules[..], container].concat()
}

fn cached(
    cache: &Cache,
    id: &'static str,
    build: &[u8; 32],
    profile: u8,
    marks: u8,
    rules: &[u8; 32],
    container: &[u8],
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    let input = key_input(build, profile, marks, rules, container);
    debug_assert_eq!(input.len(), KEYED + container.len());
    let converter = Translate {
        id,
        translate,
        ran: AtomicBool::new(false),
    };
    for _ in 0..2 {
        let path = cache
            .get_or_convert(&converter, &input)
            .map_err(|e| format!("{e:#}"))?;
        let read = {
            let _zone = kelvaroq_tracy::zone!("shader cache: read");
            std::fs::read(&path).ok().and_then(|b| decode(&b))
        };
        if let Some(shader) = read {
            let (counter, what) = if converter.ran.load(Ordering::Relaxed) {
                (&MISSES, "translated and cached")
            } else {
                (&HITS, "from the cache")
            };
            counter.fetch_add(1, Ordering::Relaxed);
            tracing::trace!(path = %path.display(), "shader cache: {what}");
            return Ok(shader);
        }
        tracing::debug!(path = %path.display(), "shader cache: entry unreadable, translated again");
        let _ = std::fs::remove_file(&path);
    }
    MISSES.fetch_add(1, Ordering::Relaxed);
    (converter.translate)(container)
}

const MAGIC: &[u8; 4] = b"VSH2";
const STAGES: [HwStage; 8] = [
    HwStage::Ls,
    HwStage::Hs,
    HwStage::Es,
    HwStage::Gs,
    HwStage::Vs,
    HwStage::Ps,
    HwStage::Ms,
    HwStage::Cs,
];

fn root_code(r: RootType) -> u32 {
    match r {
        RootType::Constants => 0,
        RootType::Descriptor => 1,
        RootType::Table => 2,
        RootType::ImmediateSampler => 3,
        RootType::ResourceHeap => 4,
        RootType::SamplerHeap => 5,
        RootType::Other(x) => 6 + x,
    }
}

fn root_type(code: u32) -> RootType {
    match code {
        0 => RootType::Constants,
        1 => RootType::Descriptor,
        2 => RootType::Table,
        3 => RootType::ImmediateSampler,
        4 => RootType::ResourceHeap,
        5 => RootType::SamplerHeap,
        x => RootType::Other(x - 6),
    }
}

fn encode(s: &HostShader) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let word = |out: &mut Vec<u8>, v: u32| out.extend(v.to_le_bytes());
    let stage = STAGES.iter().position(|&x| x == s.stage).unwrap_or(0) as u32;
    word(&mut out, stage);
    word(&mut out, s.dxil.len() as u32);
    out.extend(&s.dxil);
    word(&mut out, s.user_data.len() as u32);
    for u in &s.user_data {
        for v in [u.index, u32::from(u.slot), root_code(u.root), u.dword] {
            word(&mut out, v);
        }
    }
    word(&mut out, s.samplers.len() as u32);
    for sampler in &s.samplers {
        for &v in sampler {
            word(&mut out, v);
        }
    }
    word(&mut out, s.static_samplers.len() as u32);
    for t in &s.static_samplers {
        let [u, v, w] = t.address;
        let words = [
            t.filter,
            u,
            v,
            w,
            t.mip_lod_bias.to_bits(),
            t.max_anisotropy,
            t.comparison,
            t.border,
            t.min_lod.to_bits(),
            t.max_lod.to_bits(),
        ];
        for v in words {
            word(&mut out, v);
        }
    }
    for slots in [&s.root_cbvs, &s.root_srvs, &s.root_uavs] {
        word(&mut out, slots.len() as u32);
        out.extend(slots);
    }
    word(&mut out, s.root_indexed_views.len() as u32);
    for view in &s.root_indexed_views {
        for value in [
            u32::from(view.table_slot),
            u32::from(view.constant_slot),
            view.constant_dword,
            view.byte_offset,
            u32::from(view.shift),
        ] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.half_views.len() as u32);
    for &(slot, dword) in &s.half_views {
        word(&mut out, u32::from(slot));
        word(&mut out, dword);
    }
    word(&mut out, s.half_accesses);
    for n in s.lds_meetings {
        word(&mut out, n);
    }
    word(&mut out, s.constant_reads.len() as u32);
    for &(slot, dword, end, computed) in &s.constant_reads {
        for value in [u32::from(slot), dword, end, computed] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.slot_views.len() as u32);
    for &(slot, entry) in &s.slot_views {
        word(&mut out, u32::from(slot));
        word(&mut out, entry);
    }
    word(&mut out, s.direct_cbvs.len() as u32);
    for &(slot, entry, end) in &s.direct_cbvs {
        for value in [u32::from(slot), entry, end] {
            word(&mut out, value);
        }
    }
    out
}

fn decode(bytes: &[u8]) -> Option<HostShader> {
    struct Reader<'a>(&'a [u8]);
    impl<'a> Reader<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let (head, rest) = self.0.split_at_checked(n)?;
            self.0 = rest;
            Some(head)
        }
        fn word(&mut self) -> Option<u32> {
            Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
        }
        fn list(&mut self) -> Option<Vec<u8>> {
            let n = self.word()? as usize;
            Some(self.take(n)?.to_vec())
        }
    }
    let mut r = Reader(bytes);
    if r.take(4)? != MAGIC {
        return None;
    }
    let stage = *STAGES.get(r.word()? as usize)?;
    let dxil = r.list()?;
    let n = r.word()? as usize;
    let mut user_data = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        user_data.push(UserData {
            index: r.word()?,
            slot: u8::try_from(r.word()?).ok()?,
            root: root_type(r.word()?),
            dword: r.word()?,
        });
    }
    let n = r.word()? as usize;
    let mut samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        samplers.push([r.word()?, r.word()?, r.word()?, r.word()?]);
    }
    let n = r.word()? as usize;
    let mut static_samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        static_samplers.push(StaticSampler {
            filter: r.word()?,
            address: [r.word()?, r.word()?, r.word()?],
            mip_lod_bias: f32::from_bits(r.word()?),
            max_anisotropy: r.word()?,
            comparison: r.word()?,
            border: r.word()?,
            min_lod: f32::from_bits(r.word()?),
            max_lod: f32::from_bits(r.word()?),
        });
    }
    let root_cbvs = r.list()?;
    let root_srvs = r.list()?;
    let root_uavs = r.list()?;
    let n = r.word()? as usize;
    let mut root_indexed_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        root_indexed_views.push(RootIndexedView {
            table_slot: u8::try_from(r.word()?).ok()?,
            constant_slot: u8::try_from(r.word()?).ok()?,
            constant_dword: r.word()?,
            byte_offset: r.word()?,
            shift: u8::try_from(r.word()?).ok().filter(|&s| s < 32)?,
        });
    }
    let n = r.word()? as usize;
    let mut half_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        half_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let half_accesses = r.word()?;
    let lds_meetings = [r.word()?, r.word()?];
    let n = r.word()? as usize;
    let mut constant_reads = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        constant_reads.push((u8::try_from(r.word()?).ok()?, r.word()?, r.word()?, r.word()?));
    }
    let n = r.word()? as usize;
    let mut slot_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        slot_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let n = r.word()? as usize;
    let mut direct_cbvs = Vec::with_capacity(n.min(kelvaroq_shader::emit::DIRECT_CBVS));
    for _ in 0..n {
        direct_cbvs.push((u8::try_from(r.word()?).ok()?, r.word()?, r.word()?));
    }
    r.0.is_empty().then_some(HostShader {
        stage,
        dxil,
        user_data,
        samplers,
        static_samplers,
        root_cbvs,
        root_srvs,
        root_uavs,
        root_indexed_views,
        half_views,
        half_accesses,
        lds_meetings,
        constant_reads,
        slot_views,
        direct_cbvs,
    })
}

#[cfg(test)]
mod tests {
    use super::{KEYED, key_input};
    use kelvaroq_shader::emit::{HostProfile, Vendor};

    #[test]
    fn the_key_tells_every_host_profile_apart() {
        let (build, rules, container) = ([7; 32], [9; 32], b"DXBC and the rest".as_slice());
        let mut keys = std::collections::HashSet::new();
        for vendor in Vendor::ALL {
            for wave32 in [false, true] {
                let profile = HostProfile { vendor, wave32 }.key();
                let key = key_input(&build, profile, 0, &rules, container);
                assert_eq!(key.len(), KEYED + container.len());
                assert_eq!(&key[KEYED..], container);
                assert_eq!(key, key_input(&build, profile, 0, &rules, container), "{vendor:?}, waves of 32 {wave32}");
                assert!(keys.insert(key), "{vendor:?}, waves of 32 {wave32}: a key another profile has");
            }
        }
        assert_eq!(keys.len(), 8);
    }

    fn made_by(k: u8) -> kelvaroq_shader::emit::HostShader {
        kelvaroq_shader::emit::HostShader {
            stage: kelvaroq_shader::HwStage::Cs,
            dxil: vec![k; 8],
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            direct_cbvs: Vec::new(),
        }
    }

    #[test]
    fn the_two_translators_never_share_an_entry() {
        use crate::pipeline::content_cache::Cache;
        use crate::pipeline::translator::Translator;
        use std::sync::atomic::{AtomicU32, Ordering};
        let keys = [Translator::Current, Translator::Next].map(super::build_for);
        assert_ne!(keys[0], keys[1]);
        let dir = std::env::temp_dir().join(format!("kelvaroq-two-translators-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = Cache::open(&dir).expect("a cache folder");
        let container = b"DXBC and a console program".as_slice();
        let made = [AtomicU32::new(0), AtomicU32::new(0)];
        let read = |k: u8| {
            let translate = |_: &[u8]| {
                made[usize::from(k)].fetch_add(1, Ordering::Relaxed);
                Ok(made_by(k))
            };
            super::cached(&cache, "shader.dxil", &keys[usize::from(k)], 0, 0, &[0; 32], container, translate)
                .expect("translated or read back")
        };
        for _ in 0..3 {
            assert_eq!(read(0), made_by(0));
            assert_eq!(read(1), made_by(1));
        }
        assert_eq!([0, 1].map(|k: usize| made[k].load(Ordering::Relaxed)), [1, 1]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
