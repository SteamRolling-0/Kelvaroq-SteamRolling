use super::host::{GraphicsState, HostPipeline, Refusal};
use super::{Shader, Translated};
use kelvaroq_shader::emit::HostShader;
use std::sync::{Arc, LazyLock, OnceLock};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG};
use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_INVALID_CALL, DXGI_ERROR_UNSUPPORTED};

pub(super) fn enabled() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| {
        std::env::var("KELVAROQ_SHADER_REPLACE_RETRY").map_or(true, |s| s.trim() != "0")
    });
    *ON
}

impl Shader {
    pub(super) fn keep_original(&self, source: &Translated, host: HostShader) {
        let translated = Translated {
            host,
            used: source.used.clone(),
            stores: source.stores,
            stores_by_address: source.stores_by_address,
            stores_images: source.stores_images,
            threads: source.threads,
            replaced: false,
        };
        let _ = self.original.set(Arc::new(Self {
            stage: self.stage,
            hash: self.hash.clone(),
            container: self.container.clone(),
            prune: self.prune.clone(),
            fp16: self.fp16,
            fixed_rows: self.fixed_rows,
            effects: self.effects,
            carries: OnceLock::new(),
            translated: OnceLock::from(Some(translated)),
            original: OnceLock::new(),
            quad: OnceLock::new(),
        }));
    }
}

type Created<T> = Result<T, Option<Refusal>>;

fn retry<T>(
    shaders: &[Arc<Shader>],
    mut create: impl FnMut(&[Arc<Shader>], bool) -> Created<T>,
) -> Created<T> {
    let first = create(shaders, false);
    let Err(Some(Refusal::Host { what, error, .. })) = &first else {
        return first;
    };
    if !enabled()
        || !matches!(
            error.code(),
            E_FAIL | E_INVALIDARG | DXGI_ERROR_INVALID_CALL | DXGI_ERROR_UNSUPPORTED
        )
        || (*what != "root signature" && super::guard::stopped())
        || !shaders.iter().any(|s| s.original.get().is_some())
    {
        return first;
    }
    let originals: Vec<_> = shaders
        .iter()
        .map(|s| s.original.get().unwrap_or(s).clone())
        .collect();
    tracing::warn!(?shaders, %what, %error, "retrying a refused pipeline with its original shader translations");
    create(&originals, true)
}

impl HostPipeline {
    pub(in crate::pipeline) fn with_replacements(
        shaders: &[Arc<Shader>],
        graphics: Option<&GraphicsState>,
        quad: bool,
    ) -> Created<Self> {
        let _scope = super::shader_gate::scope(shaders);
        let kept = super::direct_guard::kept_on_lists(shaders);
        let shaders = kept.as_deref().unwrap_or(shaders);
        retry(shaders, |stages, fallback| {
            let mut pipeline =
                Self::new(stages, graphics, quad).ok_or_else(super::host::take_refusal)?;
            if fallback {
                for stage in &mut pipeline.stages {
                    if stage.heap_structures && !stage.translated().replaced {
                        stage.heap_structures = false;
                    }
                }
            }
            Ok(pipeline)
        })
    }
}
