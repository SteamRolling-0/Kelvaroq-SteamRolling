// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use super::submit::{FINISHED, STARTED};

static DEFERRED_DROPS: Mutex<Vec<(u64, DeferredDrop)>> = Mutex::new(Vec::new());

struct DeferredDrop(#[allow(dead_code)] Box<dyn std::any::Any>);
unsafe impl Send for DeferredDrop {}

pub(crate) fn references(object: &impl Interface) -> u32 {
    type RefCountFn = unsafe extern "system" fn(*mut std::ffi::c_void) -> u32;
    let raw = object.as_raw();
    unsafe {
        let methods = *raw.cast::<*const [RefCountFn; 3]>();
        ((*methods)[1])(raw);
        ((*methods)[2])(raw)
    }
}

fn is_noting_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_NOTE_BUFFERS").is_some_and(|v| v == "1"))
}

pub(crate) fn note_buffer(what: &'static str, buffer: &ID3D12Resource, size: u64) {
    if size < (1 << 20) || !is_noting_on() {
        return;
    }
    let at = unsafe { buffer.GetGPUVirtualAddress() };
    tracing::debug!(target: "kelvaroq_gpu::host", what, size, at = format_args!("{at:#x}"), "noted host objects: a buffer made");
    Gone::attach(buffer, what, format!("size={size} at={at:#x}"));
}

pub(crate) fn note_texture(what: &'static str, texture: &ID3D12Resource) {
    if !is_noting_on() {
        return;
    }
    let Some(host) = host() else { return };
    let (desc, size) = unsafe {
        let desc = texture.GetDesc();
        (desc, host.device.GetResourceAllocationInfo(0, &[desc]).SizeInBytes)
    };
    if size < (1 << 20) {
        return;
    }
    let shape = format!(
        "size={size} {}x{}x{} levels={} format={} flags={:#x}",
        desc.Width, desc.Height, desc.DepthOrArraySize, desc.MipLevels, desc.Format.0, desc.Flags.0
    );
    tracing::debug!(target: "kelvaroq_gpu::host", what, "noted host objects: a texture made, {shape}");
    Gone::attach(texture, what, shape);
}

#[repr(C)]
struct Gone {
    methods: &'static GoneVtbl,
    refs: AtomicU32,
    what: &'static str,
    shape: String,
    #[cfg(feature = "diagnostics")]
    object: usize,
}

#[repr(C)]
struct GoneVtbl {
    query: unsafe extern "system" fn(*mut std::ffi::c_void, *const windows::core::GUID, *mut *mut std::ffi::c_void) -> windows::core::HRESULT,
    add_ref: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
}

const GONE_GUID: windows::core::GUID = windows::core::GUID::from_u128(0x5d1c_7a3e_9b42_4f0e_8c61_2a7d_e3b9_0f14);

static GONE_VTBL: GoneVtbl = GoneVtbl { query: Gone::query, add_ref: Gone::add_ref, release: Gone::release };

impl Gone {
    fn attach(object: &ID3D12Resource, what: &'static str, shape: String) {
        Gone::attach_keyed(object, &GONE_GUID, what, shape);
    }

    fn attach_keyed(object: &ID3D12Resource, key: &windows::core::GUID, what: &'static str, shape: String) {
        let gone = Box::into_raw(Box::new(Gone {
            methods: &GONE_VTBL,
            refs: AtomicU32::new(1),
            what,
            shape,
            #[cfg(feature = "diagnostics")]
            object: object.as_raw() as usize,
        }));
        let unknown = unsafe { windows::core::IUnknown::from_raw(gone.cast()) };
        if let Err(e) = unsafe { object.SetPrivateDataInterface(key, &unknown) } {
            tracing::warn!(target: "kelvaroq_gpu::host", error = %e, what, "noted host objects: one takes no private data; its end is not said");
        }
    }

    unsafe extern "system" fn query(
        this: *mut std::ffi::c_void,
        iid: *const windows::core::GUID,
        out: *mut *mut std::ffi::c_void,
    ) -> windows::core::HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        unsafe {
            if !iid.is_null() && *iid == windows::core::IUnknown::IID {
                Gone::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut std::ffi::c_void) -> u32 {
        unsafe { &*this.cast::<Gone>() }.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release(this: *mut std::ffi::c_void) -> u32 {
        let left = unsafe { &*this.cast::<Gone>() }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            let gone = unsafe { Box::from_raw(this.cast::<Gone>()) };
            #[cfg(feature = "diagnostics")]
            if gone.what == crate::diag::view_targets::GONE_TAG {
                crate::diag::view_targets::mark_object_gone(gone.object, &gone.shape);
                return left;
            }
            tracing::debug!(target: "kelvaroq_gpu::host", what = gone.what, "noted host objects: one gone, {}", gone.shape);
            #[cfg(feature = "diagnostics")]
            if gone.what == NULLED_TEXTURE_TAG {
                let mut let_go = NULLED_TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(map) = let_go.as_mut() {
                    map.remove(&gone.object);
                    NULLED_TEXTURE_COUNT.store(map.len(), Ordering::Relaxed);
                }
            }
        }
        left
    }
}

#[cfg(feature = "diagnostics")]
const VIEW_TARGET_GUID: windows::core::GUID = windows::core::GUID::from_u128(0x5d1c_7a3e_9b42_4f0e_8c61_2a7d_e3b9_0f16);

#[cfg(feature = "diagnostics")]
pub(crate) fn watch_shown(object: &ID3D12Resource, shape: String) {
    Gone::attach_keyed(object, &VIEW_TARGET_GUID, crate::diag::view_targets::GONE_TAG, shape);
}

#[cfg(feature = "diagnostics")]
static NULLED_TEXTURES: Mutex<Option<FastMap<usize, String>>> = Mutex::new(None);
#[cfg(feature = "diagnostics")]
static NULLED_TEXTURE_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(feature = "diagnostics")]
const NULLED_TEXTURE_TAG: &str = "a texture let go at a held slot's null";
#[cfg(feature = "diagnostics")]
const NULLED_TEXTURE_GUID: windows::core::GUID = windows::core::GUID::from_u128(0x5d1c_7a3e_9b42_4f0e_8c61_2a7d_e3b9_0f15);

#[cfg(feature = "diagnostics")]
pub(crate) fn let_go_at_null(texture: &ID3D12Resource, slot: u32, handle: u64, showed: &str, others: impl FnOnce() -> (usize, Vec<u32>)) {
    const HEAP_WALKS_PER_FRAME: u64 = 8;
    const NULLED_LINES_MAX: u64 = 4000;
    static HEAP_WALKS: Mutex<(u64, u64)> = Mutex::new((u64::MAX, 0));
    static SAID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let raw = texture.as_raw() as usize;
    let frame = crate::submission::frame::current();
    let beside = references(texture).saturating_sub(2);
    let d = unsafe { texture.GetDesc() };
    let shape = format!(
        "{}x{}x{} levels={} format={} flags={:#x}",
        d.Width, d.Height, d.DepthOrArraySize, d.MipLevels, d.Format.0, d.Flags.0
    );
    let slots = if beside == 0 {
        "none looked for".to_string()
    } else {
        let look = {
            let mut looks = HEAP_WALKS.lock().unwrap_or_else(|e| e.into_inner());
            if looks.0 != frame {
                *looks = (frame, 0);
            }
            looks.1 += 1;
            looks.1 <= HEAP_WALKS_PER_FRAME
        };
        if look {
            let (n, first) = others();
            format!("{n} {first:?}")
        } else {
            "not looked for (the frame's walks are spent)".to_string()
        }
    };
    let said = format!(
        "slot {slot} at {handle:#x}, frame {frame}, {shape}, object {raw:#x}; it showed {showed}; references beside the slot's {beside} (other slots of the heap, lists, staged views, the texture's owner); other slots that keep it: {slots}"
    );
    let first = {
        let mut let_go = NULLED_TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
        let map = let_go.get_or_insert_with(Default::default);
        let first = map.insert(raw, said.clone()).is_none();
        NULLED_TEXTURE_COUNT.store(map.len(), Ordering::Relaxed);
        first
    };
    if SAID.fetch_add(1, Ordering::Relaxed) < NULLED_LINES_MAX {
        tracing::trace!(target: "kelvaroq_gpu::host", "freed view slots: a held slot's null lets go of a host texture{}: {said}", if first { "" } else { " (let go by another such null before)" });
    }
    if first {
        name(texture, || format!("let go at null: slot {slot} frame {frame} {shape}"));
        Gone::attach_keyed(texture, &NULLED_TEXTURE_GUID, NULLED_TEXTURE_TAG, said);
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn shown_after_let_go(texture: &ID3D12Resource, slot: u32, by: &str) {
    if NULLED_TEXTURE_COUNT.load(Ordering::Relaxed) == 0 {
        return;
    }
    static SAID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let let_go = NULLED_TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(said) = let_go.as_ref().and_then(|map| map.get(&(texture.as_raw() as usize)))
        && SAID.fetch_add(1, Ordering::Relaxed) < 400
    {
        tracing::debug!(
            target: "kelvaroq_gpu::host",
            "freed view slots: slot {slot} is made ({by}) of a host texture a held slot's null let go of (frame {}): {said}",
            crate::submission::frame::current()
        );
    }
}

pub(crate) fn retire<T: 'static>(object: T) {
    let started = STARTED.load(Ordering::Acquire);
    if may_go(started, FINISHED.load(Ordering::Acquire)) || super::fence_state::lost() {
        DROP_COUNTS[0].fetch_add(1, Ordering::Relaxed);
        drop(object);
        return;
    }
    DROP_COUNTS[1].fetch_add(1, Ordering::Relaxed);
    DEFERRED_DROPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((started, DeferredDrop(Box::new(object))));
}

pub(crate) fn may_go(started: u64, finished: u64) -> bool {
    started <= finished
}

pub(crate) fn retired_waiting() -> usize {
    DEFERRED_DROPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .len()
}

pub(super) fn bury(finished: u64) {
    let done: Vec<(u64, DeferredDrop)> = {
        let mut retired = DEFERRED_DROPS.lock().unwrap_or_else(|e| e.into_inner());
        if retired.is_empty() {
            return;
        }
        let (done, keep) = std::mem::take(&mut *retired)
            .into_iter()
            .partition(|(at, _)| may_go(*at, finished));
        *retired = keep;
        done
    };
    super::submit_check::dropping(finished, done.len(), || done.iter().map(|(at, _)| *at).max());
    drop(done);
}

#[cfg(test)]
pub(crate) fn test_submissions(started: u64, finished: u64) {
    STARTED.store(started, Ordering::Release);
    FINISHED.store(finished, Ordering::Release);
    bury(finished);
}

pub(super) static DROP_COUNTS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

#[cfg(feature = "diagnostics")]
pub(crate) fn heap_kind(resource: &ID3D12Resource) -> String {
    let mut heap = D3D12_HEAP_PROPERTIES::default();
    if unsafe { resource.GetHeapProperties(Some(&mut heap), None) }.is_err() {
        return "heap unknown (reserved?)".into();
    }
    match heap.Type.0 {
        1 => "default".into(),
        2 => "upload (PC memory)".into(),
        3 => "readback (PC memory)".into(),
        5 => "gpu-upload (card memory)".into(),
        4 => format!(
            "custom {} cpu-page {}",
            match heap.MemoryPoolPreference.0 {
                1 => "L0 (PC memory)",
                2 => "L1 (card memory)",
                _ => "pool unknown",
            },
            match heap.CPUPageProperty.0 {
                1 => "not-available",
                2 => "write-combine",
                3 => "write-back",
                _ => "unknown",
            }
        ),
        t => format!("type {t}"),
    }
}

fn is_aftermath_on() -> bool {
    #[cfg(feature = "aftermath")]
    return crate::diag::aftermath::wants_dumps();
    #[cfg(not(feature = "aftermath"))]
    false
}

pub(crate) fn names_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        dred_on() || page_faults_on() || is_aftermath_on() || std::env::var_os("KELVAROQ_NAME_OBJECTS").is_some()
    })
}

pub(crate) fn name(object: &impl Interface, text: impl FnOnce() -> String) {
    if names_on()
        && let Ok(object) = object.cast::<ID3D12Object>()
    {
        let _ = unsafe { object.SetName(&windows::core::HSTRING::from(text())) };
    }
}
