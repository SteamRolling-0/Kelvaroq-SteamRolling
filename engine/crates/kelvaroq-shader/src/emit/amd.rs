use super::bitcode::{Attr, Md, V};
use super::shader::{Shader, flags};
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AmdProfile(u8);

impl AmdProfile {
    const SCALAR: u8 = 1;
    const LEAVE: u8 = 2;
    const COHERENT: u8 = 4;

    pub fn select(vendor: u32, device: u32, scalar: bool, leave: bool, coherent: bool) -> Self {
        let rdna2 = matches!(device, 0x73a0..=0x73ff | 0x7420..=0x743f);
        if vendor != 0x1002 || !(rdna2 || matches!(device, 0x7440..=0x74ff | 0x7540..=0x75ff)) {
            return Self::default();
        }
        let mut bits = 0;
        if scalar {
            bits |= Self::SCALAR;
        }
        if rdna2 && leave {
            bits |= Self::LEAVE;
        }
        if coherent {
            bits |= Self::COHERENT;
        }
        Self(bits)
    }

    pub fn key(self) -> u8 {
        self.0
    }

    pub(super) fn scalar(self) -> bool {
        self.0 & Self::SCALAR != 0
    }

    pub(super) fn leave(self) -> bool {
        self.0 & Self::LEAVE != 0
    }

    pub(super) fn coherent(self) -> bool {
        self.0 & Self::COHERENT != 0
    }
}

static ACTIVE: AtomicU8 = AtomicU8::new(0);

pub fn set_amd_profile(profile: AmdProfile) {
    ACTIVE.store(profile.0, Ordering::Relaxed);
}

pub fn amd_profile() -> AmdProfile {
    #[cfg(test)]
    if let Some(p) = TEST.get() {
        return p;
    }
    AmdProfile(ACTIVE.load(Ordering::Relaxed))
}

#[cfg(test)]
thread_local! {
    static TEST: std::cell::Cell<Option<AmdProfile>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) fn on<R>(p: AmdProfile, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<AmdProfile>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST.set(self.0);
        }
    }
    let _restore = Restore(TEST.replace(Some(p)));
    f()
}

pub(super) fn heap_index(
    shader: &mut Shader,
    block: usize,
    index: V,
    sampler: bool,
    nonuniform: bool,
) -> V {
    if !shader.pixel || sampler || nonuniform || !shader.m.vector_slot(index) {
        return index;
    }
    shader.flags |= flags::WAVE_OPS;
    shader.op(
        block,
        "waveReadLaneFirst.i32",
        Attr::NoUnwind,
        shader.t.i32,
        118,
        &[index],
    )
}

pub(super) fn cohere(shader: &mut Shader) -> bool {
    shader.threads.is_some() && shader.mesh.is_none() && shader.m.coherent_uavs()
}

pub(super) fn root_flags(shader: &mut Shader, mut fields: Vec<Option<Md>>) -> Vec<Option<Md>> {
    let yes = shader.m.bool(true);
    fields[7] = Some(shader.m.md_value(yes));
    fields
}

pub fn amd_sources() -> &'static [u8; 32] {
    const FULL: [u8; 32] = include!(concat!(env!("OUT_DIR"), "/amd_sources.rs"));
    &FULL
}
