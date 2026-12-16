// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;

use crate::device::object::{
    self, E_INVALIDARG, E_NOINTERFACE, E_NOTIMPL, HRESULT, Iid, Object, S_FALSE, S_OK, Table, This,
    guid, format_guid,
};
use crate::device::{dxgi, fence, root, signature};
use crate::textures::resource;
use crate::pipeline;
use crate::submission::{descriptor, frame, list, query, queue};

const UNSUPPORTED: HRESULT = 0x887A_0004_u32 as i32;

pub static IID: Iid = guid(
    0x189819f1,
    0x1db6,
    0x4b57,
    [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7],
);

const DEVICE_LEVEL_INTERFACES: [Iid; 9] = [
    guid(
        0x77acce80,
        0x638e,
        0x4e65,
        [0x88, 0x95, 0xc1, 0xf2, 0x33, 0x86, 0x86, 0x3e],
    ),
    guid(
        0x30baa41e,
        0xb15b,
        0x475c,
        [0xa0, 0xbb, 0x1a, 0xf5, 0xc5, 0xb6, 0x43, 0x28],
    ),
    guid(
        0x81dadc15,
        0x2bad,
        0x4392,
        [0x93, 0xc5, 0x10, 0x13, 0x45, 0xc4, 0xaa, 0x98],
    ),
    guid(
        0xe865df17,
        0xa9ee,
        0x46f9,
        [0xa4, 0x63, 0x30, 0x98, 0x31, 0x5a, 0xa2, 0xe5],
    ),
    guid(
        0x8b4f173b,
        0x2fea,
        0x4b80,
        [0x8f, 0x58, 0x43, 0x07, 0x19, 0x1a, 0xb9, 0x5d],
    ),
    guid(
        0xc70b221b,
        0x40e4,
        0x4a17,
        [0x89, 0xaf, 0x02, 0x5a, 0x07, 0x27, 0xa6, 0xdc],
    ),
    guid(
        0x5c014b53,
        0x68a1,
        0x4b9b,
        [0x8b, 0xd1, 0xdd, 0x60, 0x46, 0xb9, 0x35, 0x8b],
    ),
    guid(
        0x728f1fa2,
        0xea11,
        0x4a9f,
        [0x9b, 0x52, 0x9b, 0x42, 0xa4, 0x84, 0xd5, 0xc9],
    ),
    guid(
        0x5405c344,
        0xd457,
        0x444e,
        [0xb4, 0xdd, 0x23, 0x66, 0xe4, 0x5a, 0xee, 0x39],
    ),
];

pub(crate) fn is_device_interface(iid: *const Iid) -> bool {
    object::is(iid, &[IID]) || object::is(iid, &DEVICE_LEVEL_INTERFACES)
}

pub const CHECKED_VERSION: u32 = 0x0002_0004;

const HIGHEST_FEATURE_LEVEL: u32 = 0xc200;

#[repr(C)]
pub struct Device {
    object: Object,
    null_constant_buffer: u64,
    out_of_line: [u32; 16],
}
const _: () = assert!(size_of::<Device>() == 0x58);

pub(crate) static DEVICE: Device = Device {
    object: Object::new(&FUNCTIONS),
    null_constant_buffer: 0,
    out_of_line: [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
};

pub(crate) fn device() -> This {
    (&raw const DEVICE).cast()
}

pub extern "system" fn create(
    _adapter: *const c_void,
    parameters: *const u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    if parameters.is_null() || iid.is_null() {
        return E_INVALIDARG;
    }
    let (version, iid) = unsafe { (parameters.read(), &*iid) };
    tracing::info!(version = format_args!("{version:#x}"), "device: D3D12.X device made");
    if version != CHECKED_VERSION {
        tracing::warn!(
            version = format_args!("{version:#x}"),
            "device: its layouts were checked against version {CHECKED_VERSION:#x} only"
        );
    }
    if !is_device_interface(iid) {
        tracing::warn!(iid = %format_guid(iid), "device: asked for as an unknown interface; refused");
        return E_NOINTERFACE;
    }
    if out.is_null() {
        return S_FALSE;
    }
    if *iid == DEVICE_LEVEL_INTERFACES[8] {
        NEWER.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    object::answer(object::DEVICE, iid, Some(device()), out)
}

static NEWER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn newer() -> bool {
    NEWER.load(std::sync::atomic::Ordering::Relaxed)
}

extern "system" fn query_interface(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = if is_device_interface(iid) {
        Some(this)
    } else if object::is(iid, &dxgi::DXGI_DEVICE_INTERFACES) {
        Some(dxgi::device())
    } else {
        None
    };
    object::answer(object::DEVICE, iid, found, out)
}

#[repr(C)]
pub struct VirtualMemory {
    flags: u32,
    page_table_pages: u32,
    preserved_bytes: u32,
    lowest: u64,
    highest: u64,
}
const _: () = assert!(size_of::<VirtualMemory>() == 0x20);

pub extern "system" fn configure_virtual_memory(config: *mut VirtualMemory) -> HRESULT {
    let Some(config) = (unsafe { config.as_mut() }) else {
        return E_INVALIDARG;
    };
    tracing::debug!(
        flags = config.flags,
        page_table_pages = config.page_table_pages,
        preserved_bytes = config.preserved_bytes,
        "device: the title's graphics virtual memory configuration"
    );
    (config.lowest, config.highest) = query_user_address_range();
    S_OK
}

fn query_user_address_range() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
    let mut info: SYSTEM_INFO = unsafe { std::mem::zeroed() };
    unsafe { GetSystemInfo(&mut info) };
    (
        info.lpMinimumApplicationAddress as u64,
        info.lpMaximumApplicationAddress as u64,
    )
}

extern "system" fn node_count(_: This) -> u32 {
    1
}

#[repr(C)]
struct FeatureLevels {
    count: u32,
    requested: *const u32,
    highest: u32,
}

const OPTIONS: [u32; 16] = [1, 1, 2, 3, 3, 1, 1, 1, 3, 40, 0, 0, 0, 0, 1, 2];

extern "system" fn check_feature_support(
    _: This,
    feature: u32,
    data: *mut c_void,
    size: u32,
) -> HRESULT {
    const OPTIONS_QUERY: u32 = 0;
    const ARCHITECTURE: u32 = 1;
    const FEATURE_LEVELS: u32 = 2;
    const FORMAT_SUPPORT: u32 = 3;
    const MULTISAMPLE: u32 = 4;
    let expected = match feature {
        OPTIONS_QUERY => size_of_val(&OPTIONS),
        ARCHITECTURE => 16,
        FEATURE_LEVELS => size_of::<FeatureLevels>(),
        FORMAT_SUPPORT => 12,
        MULTISAMPLE => 16,
        _ => {
            tracing::warn!(feature, size, "device: a feature query not implemented; refused");
            return E_NOTIMPL;
        }
    };
    if data.is_null() || size as usize != expected {
        return E_INVALIDARG;
    }
    match feature {
        OPTIONS_QUERY => {
            unsafe { data.cast::<[u32; 16]>().write_unaligned(OPTIONS) };
            S_OK
        }
        ARCHITECTURE => {
            let a = unsafe { &mut *data.cast::<[u32; 4]>() };
            if a[0] != 0 {
                return E_INVALIDARG; // node 0 is the only node
            }
            a[1..].copy_from_slice(&[0, 1, 1]);
            S_OK
        }
        FORMAT_SUPPORT => {
            let q = unsafe { &mut *data.cast::<[u32; 3]>() };
            q[1] = 0x7fff_ffff;
            q[2] = 0xffff;
            S_OK
        }
        MULTISAMPLE => {
            let q = unsafe { &mut *data.cast::<[u32; 4]>() };
            q[3] = u32::from(matches!(q[1], 1 | 2 | 4 | 8));
            S_OK
        }
        _ => pick_feature_level(data),
    }
}

fn pick_feature_level(data: *mut c_void) -> HRESULT {
    let query = unsafe { &mut *data.cast::<FeatureLevels>() };
    if query.requested.is_null() {
        return E_INVALIDARG;
    }
    let requested = unsafe { std::slice::from_raw_parts(query.requested, query.count as usize) };
    match requested
        .iter()
        .copied()
        .filter(|&l| l <= HIGHEST_FEATURE_LEVEL)
        .max()
    {
        Some(level) => {
            query.highest = level;
            S_OK
        }
        None => UNSUPPORTED,
    }
}

extern "system" fn refuse_library_pipeline<const SLOT: usize>(
    _: This,
    _desc: *const u8,
    _iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    library_tries::tried(usize::from(SLOT == 0x218));
    if !out.is_null() {
        unsafe { *out = std::ptr::null() };
    }
    E_NOTIMPL
}

mod library_tries {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    static TRIES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    static LAST_MS: AtomicU64 = AtomicU64::new(0);
    static ACTIVE: AtomicBool = AtomicBool::new(false);
    static BEGAN: Mutex<([u64; 2], (u64, u64))> = Mutex::new(([0; 2], (0, 0)));

    fn now_ms() -> u64 {
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_millis() as u64
    }

    pub(super) fn tried(which: usize) {
        if !ACTIVE.swap(true, Ordering::AcqRel) {
            let tries = [TRIES[0].load(Ordering::Relaxed), TRIES[1].load(Ordering::Relaxed)];
            *BEGAN.lock().unwrap_or_else(|e| e.into_inner()) = (tries, crate::pipeline::created_counts());
            LAST_MS.store(now_ms(), Ordering::Relaxed);
            let watch = std::thread::Builder::new().name("kelvaroq-library-tries".into()).spawn(|| loop {
                std::thread::sleep(Duration::from_millis(500));
                if now_ms().saturating_sub(LAST_MS.load(Ordering::Relaxed)) >= 2_000 {
                    said();
                    ACTIVE.store(false, Ordering::Release);
                    return;
                }
            });
            if watch.is_err() {
                ACTIVE.store(false, Ordering::Release);
            }
        }
        TRIES[which].fetch_add(1, Ordering::Relaxed);
        LAST_MS.store(now_ms(), Ordering::Relaxed);
    }

    fn said() {
        let (tries0, created0) = *BEGAN.lock().unwrap_or_else(|e| e.into_inner());
        let now = [TRIES[0].load(Ordering::Relaxed), TRIES[1].load(Ordering::Relaxed)];
        let created = crate::pipeline::created_counts();
        let (a, b) = (now[0] - tries0[0], now[1] - tries0[1]);
        let (g, c) = (created.0 - created0.0, created.1 - created0.1);
        let tries = a + b;
        let creations = g + c;
        tracing::info!(
            tries,
            tries_0x1c8 = a,
            tries_0x218 = b,
            creations,
            creations_graphics = g,
            creations_compute = c,
            more_tries_than_creations = tries.saturating_sub(creations),
            tries_in_all = now[0] + now[1],
            creations_in_all = created.0 + created.1,
            "pipelines: the title's fast path into its precompiled library, refused, and the creations of the same              burst (each try should be followed by a creation: more tries than creations would be library entries              the title does not create)"
        );
    }
}

static FUNCTIONS: Table<160> = {
    let mut f = object::d3d12_object(object::missing_table::<{ object::DEVICE }, 160>());
    f[0] = query_interface as *const ();
    f[7] = node_count as *const ();
    f[8] = queue::create as *const ();
    f[9] = list::create_allocator as *const ();
    f[12] = list::create_list as *const ();
    f[10] = pipeline::create_graphics_pipeline_state as *const ();
    f[11] = pipeline::create_compute_pipeline_state as *const ();
    f[13] = check_feature_support as *const ();
    f[14] = descriptor::create_heap as *const ();
    f[15] = descriptor::increment_size as *const ();
    f[16] = root::create as *const ();
    f[17] = descriptor::create_cbv as *const ();
    f[18] = descriptor::create_srv as *const ();
    f[19] = descriptor::create_uav as *const ();
    f[20] = descriptor::create_rtv as *const ();
    f[21] = descriptor::create_dsv as *const ();
    f[22] = descriptor::create_sampler as *const ();
    f[23] = descriptor::copy as *const ();
    f[24] = descriptor::copy_simple as *const ();
    f[25] = resource::allocation_info as *const ();
    f[26] = resource::custom_heap_properties as *const ();
    f[27] = resource::create_committed as *const ();
    f[28] = resource::create_heap as *const ();
    f[29] = resource::create_placed as *const ();
    f[36] = fence::create as *const ();
    f[38] = resource::copyable_footprints as *const ();
    f[39] = query::create as *const ();
    f[41] = signature::create as *const ();
    f[48] = queue::create_x as *const ();
    f[57] = refuse_library_pipeline::<0x1c8> as *const ();
    f[61] = descriptor::create_sampler_x as *const ();
    f[62] = pipeline::create_compute_pipeline_state_x as *const ();
    f[67] = refuse_library_pipeline::<0x218> as *const ();
    f[69] = object::ignore as *const ();
    f[70] = descriptor::create_placed_srv as *const ();
    f[71] = descriptor::create_placed_uav as *const ();
    f[73] = list::create_list_x as *const ();
    f[76] = resource::create_committed as *const ();
    f[78] = frame::set_interval as *const ();
    f[79] = frame::schedule as *const ();
    f[80] = frame::wait as *const ();
    f[81] = frame::statistics as *const ();
    f[86] = pipeline::create_stream as *const ();
    f[108] = resource::allocation_info2 as *const ();
    f[127] = resource::create_committed3 as *const ();
    f[133] = resource::create_at_address as *const ();
    Table(f)
};
