// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::HashMap;
use std::mem::offset_of;
use std::sync::{Arc, Mutex, OnceLock};

use crate::device::object::{self, E_INVALIDARG, HRESULT, Iid, Object, PIPELINE, Table, This, guid};
use crate::textures::resource::PAGEABLE_IIDS;
use container_bytes::ContainerBytes;
use containers::shader;

const PIPELINE_INTERFACES: [Iid; 4] = [
    guid(
        0x765a30f3,
        0xf624,
        0x4c6f,
        [0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
pub(crate) struct ShaderBytecode {
    code: *const u8,
    size: usize,
}

#[repr(C)]
pub(crate) struct GraphicsPipelineStateDesc {
    root: This,
    stages: [ShaderBytecode; 5],
}

#[repr(C)]
pub(crate) struct ComputePipelineStateDesc {
    root: This,
    stage: ShaderBytecode,
}

pub(crate) struct Shader {
    pub(crate) stage: &'static str,
    pub(crate) hash: String,
    container: ContainerBytes,
    prune: Option<translator::Prune>,
    fp16: u8,
    fixed_rows: bool,
    effects: Option<u8>,
    carries: OnceLock<u8>,
    translated: OnceLock<Option<Translated>>,
    original: OnceLock<Arc<Shader>>,
    quad: OnceLock<Option<Translated>>,
}

impl std::fmt::Debug for Shader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.stage, self.hash)
    }
}

static KEPT: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

pub(crate) fn kept() -> [u64; 4] {
    use std::sync::atomic::Ordering::Relaxed;
    [
        KEPT[0].load(Relaxed),
        KEPT[1].load(Relaxed),
        KEPT[2].load(Relaxed),
        KEPT[3].load(Relaxed),
    ]
}

pub(crate) fn container_copies_saved() -> u64 {
    container_bytes::SHARED_BYTES.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) struct Translated {
    pub(crate) host: kelvaroq_shader::emit::HostShader,
    pub(crate) used: Vec<kelvaroq_shader::UsedResource>,
    pub(crate) stores: bool,
    pub(crate) stores_by_address: bool,
    pub(crate) stores_images: bool,
    pub(crate) threads: Option<[u32; 3]>,
    pub(crate) replaced: bool,
}

impl Shader {
    pub(crate) fn translated(&self) -> Option<&Translated> {
        timed(
            &self.translated,
            || {
                let zone = kelvaroq_tracy::zone!("shader translation", "{} {}", self.stage, self.hash);
                let edited = self.edited_copy();
                let mut from_copy = edited.is_some();
                let source = edited.as_deref().unwrap_or(&self.container);
                let mut done = translate(source, false, self.prune.as_ref(), self.fp16, self.fixed_rows);
                if done.is_err() && from_copy {
                    tracing::warn!(
                        stage = self.stage,
                        hash = %self.hash,
                        "screen effects: the edited copy does not translate, the title's program is used"
                    );
                    from_copy = false;
                    done = translate(&self.container, false, self.prune.as_ref(), self.fp16, self.fixed_rows);
                }
                let source: &[u8] = if from_copy { source } else { &self.container };
                drop(zone);
                let mut without = false;
                if let Err(e) = &done
                    && let Some(t) = untranslated(&self.container, &self.hash, self.stage)
                {
                    tracing::debug!(
                        stage = self.stage,
                        hash = %self.hash,
                        error = %e,
                        "shader: does not translate, its replacement is used without a translation"
                    );
                    done = Ok(t);
                    without = true;
                }
                if lists_form_first(from_copy, without, self.fixed_rows)
                    && done.as_ref().is_ok_and(|t| shader_replace::needs_lists_form(&self.hash, self.stage, &t.host))
                {
                    match translate(&self.container, false, self.prune.as_ref(), self.fp16, true) {
                        Ok(lists) => {
                            tracing::debug!(
                                stage = self.stage,
                                hash = %self.hash,
                                "shader: translated in the lists' form for its replacement"
                            );
                            done = Ok(lists);
                        }
                        Err(e) => tracing::warn!(
                            stage = self.stage,
                            hash = %self.hash,
                            error = %e,
                            "shader: its lists' form does not translate, its replacement is refused and its translation \
                             runs"
                        ),
                    }
                }
                if let Some(dir) = std::env::var_os("KELVAROQ_SHADER_SAVE") {
                    let dir = std::path::PathBuf::from(dir);
                    let _ = std::fs::create_dir_all(&dir);
                    let stem = format!("{}.{}", self.hash, self.stage);
                    let _ = std::fs::write(dir.join(format!("{stem}.cdxil")), source);
                    if let Ok(t) = &done {
                        let _ = std::fs::write(dir.join(format!("{stem}.dxil")), &t.host.dxil);
                    }
                }
                match &mut done {
                    Ok(t) => {
                        let applied = if from_copy {
                            None
                        } else {
                            shader_replace::apply_with_original(&self.hash, self.stage, &mut t.host)
                        };
                        t.replaced = applied.is_some();
                        if let Some((_, original)) = applied {
                            if !without && replacement_retry::enabled() {
                                self.keep_original(t, original);
                            }
                        } else if without {
                            done = Err("it does not translate, and its replacement was refused".to_owned());
                        }
                    }
                    Err(_) => crate::pipeline::shader_replace::untranslated(&self.hash, self.stage),
                }
                if let Ok(t) = &done {
                    crate::textures::views::halves::translated(&self.hash, self.stage, &t.host);
                    #[cfg(feature = "diagnostics")]
                    if let [made, left] = t.host.lds_meetings
                        && made + left > 0
                    {
                        use std::sync::atomic::Ordering::Relaxed;
                        LDS_MEETING_COUNTS[0].fetch_add(1, Relaxed);
                        LDS_MEETING_COUNTS[1].fetch_add(u64::from(made), Relaxed);
                        LDS_MEETING_COUNTS[2].fetch_add(u64::from(left), Relaxed);
                        tracing::debug!(
                            hash = %self.hash,
                            made,
                            left,
                            "console waves in two host waves: LDS meetings made, and left out where no LDS write lies \
                             since they met"
                        );
                    }
                    KEPT[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    KEPT[3].fetch_add(t.host.dxil.len() as u64, std::sync::atomic::Ordering::Relaxed);
                }
                match &done {
                    Ok(t) => tracing::trace!(
                        stage = self.stage,
                        hash = %self.hash,
                        user_data = t.host.user_data.len(),
                        samplers = t.host.samplers.len(),
                        "shader: translated"
                    ),
                    Err(e) => {
                        tracing::warn!(
                            stage = self.stage,
                            hash = %self.hash,
                            error = %e,
                            "shader: does not translate, its pipelines' draws are dropped"
                        );
                        untranslated_because(&self.hash, "translation", e);
                    }
                }
                if let Some(e) = translator::chosen().live_quads_fell_back() {
                    tracing::debug!(
                        hash = %self.hash,
                        error = %e,
                        "killed lanes: leave at the kill in this program, which does not translate with them going on \
                         with their quad"
                    );
                }
                #[cfg(feature = "diagnostics")]
                if done.is_ok() && self.stage == "pixel" {
                    let kills = translator::chosen().live_quad_kills(&self.container);
                    if kills > 0 {
                        use std::sync::atomic::Ordering::Relaxed;
                        LIVE_QUADS[0].fetch_add(1, Relaxed);
                        LIVE_QUADS[1].fetch_add(kills as u64, Relaxed);
                        tracing::trace!(hash = %self.hash, kills, "killed lanes go on with their quad");
                    }
                }
                #[cfg(feature = "diagnostics")]
                if done.is_ok() {
                    use std::sync::atomic::Ordering::Relaxed;
                    for (k, n) in translator::chosen().lane_reads(&self.container).into_iter().enumerate() {
                        if n > 0 {
                            LANE_READ_COUNTS[2 * k].fetch_add(1, Relaxed);
                            LANE_READ_COUNTS[2 * k + 1].fetch_add(n as u64, Relaxed);
                        }
                    }
                }
                done.ok()
            },
        )
    }

    pub(crate) fn quad_translated(&self) -> Option<&Translated> {
        timed(
            &self.quad,
            || {
                if self.stage != "pixel" || self.translated()?.replaced {
                    if self.stage == "pixel" {
                        tracing::warn!(
                            hash = %self.hash,
                            "quad mask variant: none for a replaced pixel program, its draws with a quad sample \
                             mask are drawn whole"
                        );
                        untranslated_because(&self.hash, "quad mask variant", "none for a replaced pixel program");
                    }
                    return None;
                }
                let zone = kelvaroq_tracy::zone!("shader translation (quad mask variant)", "{}", self.hash);
                let edited = self.edited_copy();
                let source = edited.as_deref().unwrap_or(&self.container);
                let done = translate(source, true, self.prune.as_ref(), self.fp16, self.fixed_rows);
                drop(zone);
                match done {
                    Ok(t) => {
                        let first = is_depth_before_shader(&self.container);
                        let stores = t.stores || t.stores_images;
                        tracing::trace!(
                            hash = %self.hash,
                            depth_tested_first_on_the_console = first,
                            stores,
                            "quad mask variant: translated"
                        );
                        #[cfg(feature = "diagnostics")]
                        crate::submission::draw::quad_variant_translated(first, stores);
                        Some(t)
                    }
                    Err(e) => {
                        tracing::warn!(
                            hash = %self.hash,
                            error = %e,
                            "quad mask variant: does not translate, draws with a quad sample mask are drawn whole"
                        );
                        untranslated_because(&self.hash, "quad mask variant", &e);
                        None
                    }
                }
            },
        )
    }
}

pub(crate) static TRANSLATION_NS: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

fn timed(cell: &OnceLock<Option<Translated>>, init: impl FnOnce() -> Option<Translated>) -> Option<&Translated> {
    if let Some(t) = cell.get() {
        return t.as_ref();
    }
    let began = std::time::Instant::now();
    let mut made_here = false;
    let t = cell.get_or_init(|| {
        made_here = true;
        init()
    });
    let ns = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
    TRANSLATION_NS[usize::from(!made_here)].fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
    t.as_ref()
}

static TRANSLATE_ERRORS: Mutex<Option<HashMap<(String, &'static str), String>>> = Mutex::new(None);

fn untranslated_because(hash: &str, form: &'static str, error: &str) {
    TRANSLATE_ERRORS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert((hash.to_owned(), form), error.to_owned());
}

pub(crate) fn untranslated_error(hash: &str, form: &'static str) -> Option<String> {
    TRANSLATE_ERRORS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()?
        .get(&(hash.to_owned(), form))
        .cloned()
}

fn is_depth_before_shader(container: &[u8]) -> bool {
    use kelvaroq_shader::{Container, FourCC, HwStage, native::StageIo};
    let Some(programs) = Container::parse(container)
        .ok()
        .and_then(|c| kelvaroq_shader::native_programs(c.part(FourCC::DXIL)?.data).ok())
    else {
        return false;
    };
    programs.iter().any(|p| {
        matches!((p.stage, &p.io), (HwStage::Ps, StageIo::Ps { db_shader_control, .. })
            if db_shader_control & 1 << 12 != 0 && db_shader_control & (0b111 | 1 << 8) == 0)
    })
}

pub(crate) fn quad_mask_stage(first: &Shader) -> Option<Arc<Shader>> {
    let dxil = &first.translated()?.host.dxil;
    let translator = translator::chosen();
    let made = if first.fixed_rows {
        translator.with_fixed_rows(|| translator.quad_mask_ps(dxil))
    } else {
        translator.quad_mask_ps(dxil)
    };
    let host = match made {
        Ok(host) => host,
        Err(e) => {
            tracing::warn!(first = %first.hash, error = %e, "quad mask variant: no pixel stage made");
            untranslated_because(&first.hash, "quad mask stage", &e.to_string());
            return None;
        }
    };
    let translated = OnceLock::new();
    let _ = translated.set(Some(Translated {
        host,
        used: Vec::new(),
        stores: false,
        stores_by_address: false,
        stores_images: false,
        threads: None,
        replaced: false,
    }));
    Some(Arc::new(Shader {
        stage: "pixel",
        hash: format!("{}-quad-mask", first.hash),
        container: ContainerBytes::default(),
        prune: None,
        fp16: 0,
        fixed_rows: first.fixed_rows,
        effects: first.effects,
        carries: OnceLock::new(),
        translated,
        original: OnceLock::new(),
        quad: OnceLock::new(),
    }))
}

fn lists_form_first(from_copy: bool, without: bool, fixed_rows: bool) -> bool {
    !from_copy && !without && !fixed_rows
}

fn untranslated(container: &[u8], hash: &str, stage: &str) -> Option<Translated> {
    use kelvaroq_shader::{Container, FourCC};
    let c = Container::parse(container).ok()?;
    let programs = kelvaroq_shader::native_programs(c.part(FourCC::DXIL)?.data).ok()?;
    use kelvaroq_shader::HwStage;
    let native = programs.iter().find(|p| matches!(p.stage, HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs))?;
    let host = crate::pipeline::shader_replace::without_translation(hash, stage, native)?;
    Some(native_half(host, programs))
}

fn translate(
    container: &[u8],
    quad_masked: bool,
    prune: Option<&translator::Prune>,
    fp16: u8,
    fixed_rows: bool,
) -> Result<Translated, String> {
    if fixed_rows {
        return translator::chosen().with_fixed_rows(|| translate(container, quad_masked, prune, fp16, false));
    }
    use kelvaroq_shader::{Container, FourCC};
    crate::submission::descriptor::host::probe_view_limit();
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let programs = match c.part(FourCC::DXIL) {
        Some(part) => kelvaroq_shader::native_programs(part.data).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    let host = content_cache::retained::lookup(|| match (prune, fp16) {
        (Some(prune), 0) => shader_cache::host_shader_pruned(container, quad_masked, prune),
        (None, 0) if quad_masked => shader_cache::host_shader_quad_masked(container),
        (None, 0) => shader_cache::host_shader(container),
        (prune, fp16) => shader_cache::host_shader_fp16(container, quad_masked, prune, fp16),
    })?;
    Ok(native_half(host, programs))
}

fn native_half(host: kelvaroq_shader::emit::HostShader, programs: Vec<kelvaroq_shader::NativeProgram>) -> Translated {
    use kelvaroq_shader::HwStage;
    let stores = programs.is_empty() || programs.iter().any(stores);
    let stores_by_address = programs.is_empty() || programs.iter().any(stores_by_address);
    let stores_images = programs.is_empty() || programs.iter().any(stores_images);
    let threads = programs.iter().find_map(|p| match p.io {
        kelvaroq_shader::native::StageIo::Cs(cs) => Some(cs.threads),
        _ => None,
    });
    let used = programs
        .into_iter()
        .find(|p| {
            matches!(
                p.stage,
                HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs
            )
        })
        .map(|p| p.used)
        .unwrap_or_default();
    Translated { host, used, stores, stores_by_address, stores_images, threads, replaced: false }
}

fn of_builder(shaders: &[Arc<Shader>]) -> bool {
    use kelvaroq_shader::{Container, FourCC};
    let [shader] = shaders else { return false };
    if shader.stage != "compute" {
        return false;
    }
    let Ok(c) = Container::parse(&shader.container) else {
        return false;
    };
    c.part(FourCC::DXIL)
        .and_then(|part| kelvaroq_shader::native_programs(part.data).ok())
        .is_some_and(|programs| programs.iter().any(kelvaroq_shader::spill::is_spilled))
}

pub(crate) fn is_builder(this: This) -> bool {
    !this.is_null() && pipeline(this).builder
}

fn stores(program: &kelvaroq_shader::NativeProgram) -> bool {
    use kelvaroq_shader::gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return true;
    };
    code.iter().any(|i| {
        let name = i.name();
        match i.encoding {
            Encoding::Mubuf
            | Encoding::Mtbuf
            | Encoding::Smem
            | Encoding::Flat
            | Encoding::Global => name.is_none_or(|n| {
                (n.contains("store") || n.contains("atomic")) && !n.contains("scratch")
            }),
            Encoding::Sop1 => name.is_none_or(|n| matches!(n, "s_setpc_b64" | "s_swappc_b64")),
            _ => false,
        }
    })
}

fn stores_images(program: &kelvaroq_shader::NativeProgram) -> bool {
    use kelvaroq_shader::gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return true;
    };
    code.iter().any(|i| {
        matches!(i.encoding, Encoding::Mimg) && i.name().is_none_or(|n| n.contains("store") || n.contains("atomic"))
    })
}

fn stores_by_address(program: &kelvaroq_shader::NativeProgram) -> bool {
    use kelvaroq_shader::gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return true;
    };
    code.iter().any(|i| {
        let name = i.name();
        match i.encoding {
            Encoding::Smem | Encoding::Flat | Encoding::Global => {
                name.is_none_or(|n| (n.contains("store") || n.contains("atomic")) && !n.contains("scratch"))
            }
            Encoding::Sop1 => name.is_none_or(|n| matches!(n, "s_setpc_b64" | "s_swappc_b64")),
            _ => false,
        }
    })
}

#[repr(C)]
struct Pipeline {
    object: Object,
    packet: [u32; 8],
    shaders: Vec<Arc<Shader>>,
    bound: std::sync::atomic::AtomicBool,
    host: Arc<make::Pending>,
    quad: OnceLock<Arc<make::Pending>>,
    builder: bool,
    forms: OnceLock<Option<Box<effect_forms::Forms>>>,
}
const _: () = assert!(offset_of!(Pipeline, packet) == 0x10);

const GRAPHICS_STAGE_NAMES: [&str; 5] = ["vertex", "pixel", "domain", "hull", "geometry"];

fn pipeline<'a>(this: This) -> &'a Pipeline {
    unsafe { &*this.cast::<Pipeline>() }
}

pub(crate) fn bound(this: This) {
    if this.is_null() {
        return;
    }
    let p = pipeline(this);
    if p.bound.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let frame = crate::submission::frame::current();
    for shader in &p.shaders {
        tracing::trace!(pipeline = ?this, frame, stage = shader.stage, size = shader.container.len(), hash = %shader.hash, "pipeline: first bind");
    }
}

pub(crate) fn program_hashes<'a>(this: This) -> impl Iterator<Item = &'a str> {
    let shaders: &'a [Arc<Shader>] = if this.is_null() { &[] } else { &pipeline(this).shaders };
    shaders.iter().map(|s| s.hash.as_str())
}

pub(crate) fn available(this: This) -> bool {
    !this.is_null() && pipeline(this).host.available()
}

pub(crate) fn host_pipeline<'a>(this: This) -> Option<zones::Lease<'a>> {
    if this.is_null() {
        return None;
    }
    pipeline(this).host.acquire()
}

pub(crate) fn quad_pipeline<'a>(this: This) -> Option<zones::Lease<'a>> {
    if this.is_null() {
        return None;
    }
    let p = pipeline(this);
    p.quad.get_or_init(|| make::shared(make::Pending::quad_of(&p.host))).acquire()
}

pub(crate) fn making() -> u64 {
    make::waiting()
}

pub(crate) fn waited_for() -> u64 {
    make::waited_for()
}

pub(crate) use make::shared_count;

pub(crate) fn host_counts() -> [u64; 4] {
    use std::sync::atomic::Ordering::Relaxed;
    [blobs::MADE.load(Relaxed), blobs::LOADED.load(Relaxed), make::making_now(), make::waiting()]
}

pub(crate) fn kept_pipelines() -> [u64; 3] {
    make::kept_counts()
}

#[cfg(feature = "diagnostics")]
static DROPS_BY_REASON: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

fn parse_skip_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|hash| !hash.is_empty())
        .filter_map(|hash| {
            if hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                Some(hash.to_ascii_lowercase())
            } else {
                tracing::warn!(
                    hash,
                    "KELVAROQ_SKIP_PIPELINES: expects 16-digit shader hashes, this one is ignored"
                );
                None
            }
        })
        .collect()
}

fn skipped_shader(shaders: &[Arc<Shader>]) -> Option<&str> {
    static SKIP_LIST: OnceLock<Vec<String>> = OnceLock::new();
    let hashes = SKIP_LIST.get_or_init(|| {
        let value = std::env::var("KELVAROQ_SKIP_PIPELINES").unwrap_or_default();
        parse_skip_list(&value)
    });
    let walks = crate::raytracing::absent::walks_left_out();
    if hashes.is_empty() && !walks {
        return None;
    }
    shaders
        .iter()
        .find(|shader| hashes.contains(&shader.hash) || (walks && crate::raytracing::absent::walk_skipped(&shader.hash)))
        .map(|shader| shader.hash.as_str())
}

pub(crate) fn is_skipped(this: This) -> bool {
    !this.is_null() && skipped_shader(&pipeline(this).shaders).is_some()
}

#[cfg(feature = "diagnostics")]
pub(crate) fn note_drop(this: This) {
    let why = if this.is_null() {
        Some("no pipeline set".to_owned())
    } else {
        let p = pipeline(this);
        skipped_shader(&p.shaders)
            .map(|hash| format!("skipped shader {hash}"))
            .or_else(|| {
                let why = make::missing(&p.host);
                if why.as_deref() == Some("being made") {
                    make::note_dropped(&p.host);
                }
                why
            })
    };
    if let Some(why) = why {
        note_why_of(this, why);
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn note_why(why: String) {
    note_why_of(std::ptr::null_mut(), why);
}

#[cfg(feature = "diagnostics")]
pub(crate) fn note_why_of(this: This, why: String) {
    crate::diag::capture::op(0, || {
        let mut line = format!("DROPPED {why}");
        if !this.is_null() {
            let p = pipeline(this);
            for shader in &p.shaders {
                line.push_str(" | ");
                line.push_str(&shader.hash);
                if p.builder {
                    line.push_str(" (the structure builder's)");
                }
            }
        }
        line
    });
    let mut drops = DROPS_BY_REASON.lock().unwrap_or_else(|e| e.into_inner());
    *drops.get_or_insert_with(HashMap::new).entry(why).or_default() += 1;
}

#[cfg(feature = "diagnostics")]
pub(crate) fn take_drops() -> Vec<(String, u64)> {
    let drops = DROPS_BY_REASON.lock().unwrap_or_else(|e| e.into_inner()).take();
    let mut drops: Vec<(String, u64)> = drops.into_iter().flatten().collect();
    drops.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    drops
}

fn copy(stage: &'static str, code: &ShaderBytecode) -> Option<Arc<Shader>> {
    if code.code.is_null() || code.size == 0 {
        return None;
    }
    Some(shader(stage, unsafe {
        std::slice::from_raw_parts(code.code, code.size)
    }))
}

fn hand_out(
    shaders: Vec<Arc<Shader>>,
    graphics: Option<Arc<host::GraphicsState>>,
    mut record: created::Record,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::trace!(?shaders, "pipeline: created");
    let host = make::Pending::new(shaders.clone(), graphics);
    let builder = of_builder(&shaders);
    let host = if builder || shaders.is_empty() {
        Arc::new(host)
    } else {
        for s in &shaders {
            record.shader(s);
        }
        created::note(host.key(), &record, &shaders);
        make::created(host)
    };
    let quad = OnceLock::new();
    let pipeline = Box::new(Pipeline {
        object: Object::new(&FUNCTIONS),
        packet: [0; 8],
        host,
        quad,
        builder,
        shaders,
        bound: std::sync::atomic::AtomicBool::new(false),
        forms: OnceLock::new(),
    });
    object::hand_out(PIPELINE, pipeline, iid, &PIPELINE_INTERFACES, out)
}

pub(crate) extern "system" fn create_graphics_pipeline_state(
    _: This,
    desc: *const GraphicsPipelineStateDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    let stages = GRAPHICS_STAGE_NAMES.iter().zip(&desc.stages);
    let shaders = stages.filter_map(|(s, c)| copy(s, c)).collect();
    hand_out(shaders, None, created::Record::new(false), iid, out)
}

pub(crate) extern "system" fn create_compute_pipeline_state(
    _: This,
    desc: *const ComputePipelineStateDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    hand_out(
        copy("compute", &desc.stage).into_iter().collect(),
        None,
        created::Record::new(false),
        iid,
        out,
    )
}

pub(crate) extern "system" fn create_compute_pipeline_state_x(
    this: This,
    desc: *const ComputePipelineStateDesc,
    _extensions: u32,
    _extended: *const u8,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    create_compute_pipeline_state(this, desc, iid, out)
}

#[repr(C)]
pub(crate) struct StreamDesc {
    size: usize,
    stream: *const u8,
}

fn subobject(kind: u32) -> Option<(usize, Option<&'static str>)> {
    let stage = |name| Some((24, Some(name)));
    match kind {
        1 => stage("vertex"),
        2 => stage("pixel"),
        3 => stage("domain"),
        4 => stage("hull"),
        5 => stage("geometry"),
        6 => stage("compute"),
        23 => stage("amplification"),
        24 => stage("mesh"),
        0 => Some((16, None)),
        12 | 19 => Some((24, None)),
        7 | 15 => Some((40, None)),
        8 => Some((336, None)),
        10 => Some((48, None)),
        11 => Some((56, None)),
        17 => Some((16, None)),
        21 => Some((64, None)),
        22 => Some((32, None)),
        9 | 13 | 14 | 16 | 18 | 20 => Some((8, None)),
        _ => None,
    }
}

unsafe fn shader_code(stream: *const u8, at: usize) -> ShaderBytecode {
    unsafe { stream.add(at + 8).cast::<ShaderBytecode>().read_unaligned() }
}

pub(crate) extern "system" fn create_stream(
    _: This,
    desc: *const StreamDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    if desc.stream.is_null() {
        return E_INVALIDARG;
    }
    let mut shaders = Vec::new();
    let mut graphics = host::GraphicsState::default();
    let mut record = created::Record::new(true);
    let mut at = 0;
    while at + 8 <= desc.size {
        let kind = unsafe { desc.stream.add(at).cast::<u32>().read_unaligned() };
        let Some((size, stage)) = subobject(kind) else {
            tracing::warn!(
                kind,
                at,
                "pipeline subobject: of unknown size, the rest of the description is ignored"
            );
            break;
        };
        if let Some(stage) = stage {
            let code = unsafe { shader_code(desc.stream, at) };
            shaders.extend(copy(stage, &code));
        }
        unsafe {
            if graphics.read(kind, desc.stream.add(at)) {
                record.subobject(kind, desc.stream.add(at), size);
            }
        }
        at += size;
    }
    let graphics = shared_state::share(record.state(), || graphics);
    hand_out(shaders, Some(graphics), record, iid, out)
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = object::is(iid, &PIPELINE_INTERFACES).then_some(this);
    object::answer(PIPELINE, iid, found, out)
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Pipeline>(this)
}

static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<PIPELINE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const ();
    Table(f)
};

mod blobs;
mod container_bytes;
mod containers;
mod created;
mod effect_forms;
pub(crate) use effect_forms::with_effects;
mod guard;
pub(crate) use guard::{AmdArch, amd_arch, is_rdna3, is_rdna4};
pub(crate) mod host;
mod make;
mod pressure;
pub(crate) use make::zones;
mod shared_state;
pub use make::skip;
pub use make::{set_worker_setting, workers_forced};
pub(crate) use make::retry::{EMERGENCY_MB, held_back_counts as emergency_holds, slot_counts as compile_slots};
mod sampler_table;
mod time_left;
pub(crate) mod sampler_order;
pub(crate) mod intel;
pub mod manifest;
pub mod offline;
pub mod prepare;
pub mod proof;
pub(crate) mod translator;
pub(crate) mod amd;
pub mod content_cache;
pub mod shader_cache;
pub mod shader_replace;
mod replacement_retry;
pub(crate) mod direct_guard;
mod shader_gate;
pub mod screen_effects;

mod code_digest {
    include!(concat!(env!("OUT_DIR"), "/code_digest.rs"));
}

pub(crate) fn save_lists_soon() {
    blobs::request_list_save();
}

pub(crate) fn removal_note() -> String {
    blobs::removal_note()
}

pub fn stacks_at_stall(walk: fn() -> String) {
    crate::diag::stall::set_stack_walker(walk);
}

pub fn use_pipeline_cache(dir: std::path::PathBuf) {
    containers::resolve_once();
    blobs::use_pipeline_cache(dir);
}

pub fn use_shared_store(dir: std::path::PathBuf) {
    blobs::use_shared_store(dir);
}

pub use created::recorded_pipeline_count;

pub fn feed_watchdog_at(at: usize) {
    make::feed_watchdog_at(at);
}

pub(crate) fn first_draw_line() {
    make::first_draw_line();
}

pub(crate) fn splash_counts() -> (u64, u64) { make::splash_counts() }

pub(crate) fn start_time_left() -> Option<std::time::Duration> { make::start_time_left() }

pub(crate) fn bench_fields() -> (String, u64) {
    make::bench_fields()
}

pub(crate) fn report_blob_pressure(seconds: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    let [absent, refused, damaged] = blobs::driver::pressure_counts();
    let loaded = blobs::LOADED.load(Relaxed);
    tracing::info!(
        seconds, loaded, absent, refused, damaged,
        "pipeline blob reuse and cold builds during startup memory pressure"
    );
}

pub(crate) fn compiled_total() -> u64 { blobs::compiled_total() }

pub(crate) fn made_total() -> u64 { make::splash_counts().0 }

pub(crate) fn launch_prepared() -> bool { make::launch_prepared() }

pub(crate) fn held_once() -> bool { make::held_once() }

pub use make::menu::{hold_menu_devices, phase_wait_ready};

pub fn holding_input() -> bool {
    make::holding_input()
}

pub fn wait_until_all_made() {
    make::wait_until_all_made();
}

pub(crate) fn created_counts() -> (u64, u64) {
    make::created_counts()
}

pub fn stop_making(limit: std::time::Duration) -> (u64, u64) {
    make::stop_making(limit)
}

pub fn save_pipeline_cache() {
    make::stalls::save();
    make::recent::save();
    blobs::end();
    blobs::append_creation_list();
    manifest::session::write_now();
}

#[cfg(feature = "diagnostics")]
pub(crate) fn blobs_report() {
    blobs::report();
}

#[cfg(feature = "diagnostics")]
static LIVE_QUADS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

#[cfg(feature = "diagnostics")]
static LDS_MEETING_COUNTS: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

#[cfg(feature = "diagnostics")]
pub(crate) fn lds_meetings_report() {
    use std::sync::atomic::Ordering::Relaxed;
    tracing::debug!(
        "compute programs whose console waves are two host waves meeting around their LDS accesses: {} \
         translated since the start, {} meetings made in them and {} left out where no LDS write lies since \
         they met (each named in a line \"console waves in two host waves\")",
        LDS_MEETING_COUNTS[0].load(Relaxed),
        LDS_MEETING_COUNTS[1].load(Relaxed),
        LDS_MEETING_COUNTS[2].load(Relaxed)
    );
}

#[cfg(feature = "diagnostics")]
static LANE_READ_COUNTS: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];

#[cfg(feature = "diagnostics")]
pub(crate) fn lane_reads_report() {
    use std::sync::atomic::Ordering::Relaxed;
    let n = |k: usize| LANE_READ_COUNTS[k].load(Relaxed);
    tracing::debug!(
        "cross-lane reads as the console's, translated since the start: pixel programs reading within their \
         quads through quad operations (helper lanes included) {} ({} reads); compute programs sampling by \
         gradients from their quads {} ({} samples); compute programs permuting within each half of a wave of \
         64 {} ({} permutes)",
        n(0),
        n(1),
        n(2),
        n(3),
        n(4),
        n(5)
    );
}

#[cfg(feature = "diagnostics")]
pub(crate) fn live_quads_report() {
    use std::sync::atomic::Ordering::Relaxed;
    tracing::debug!(
        "pixel programs whose killed lanes go on with their quad (structure::live_quad_sources): {} \
         translated since the start, {} kills in them (each named in a line \"killed lanes go on \
         with their quad\")",
        LIVE_QUADS[0].load(Relaxed),
        LIVE_QUADS[1].load(Relaxed)
    );
}
