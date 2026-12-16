// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::device::object::{self, E_NOTIMPL, FENCE, HRESULT, Iid, Object, S_OK, Table, This, guid};
use crate::textures::resource::PAGEABLE_IIDS;

pub mod title_wait;

pub(crate) const FENCE_INTERFACES: [Iid; 4] = [
    guid(
        0x0a753dcf,
        0xc4d8,
        0x4b91,
        [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
struct Fence {
    object: Object,
    value: AtomicU64,
    flags: u32,
    waiters: Mutex<Vec<(u64, usize)>>,
    address_wait: Option<title_wait::Access>,
}

fn fence<'a>(this: This) -> &'a Fence {
    unsafe { &*this.cast::<Fence>() }
}

unsafe fn is_own(this: This) -> bool {
    unsafe { this.cast::<*const *const ()>().read() == FUNCTIONS.0.as_ptr() }
}

pub(crate) extern "system" fn create(
    _: This,
    initial: u64,
    flags: u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::debug!(initial, flags, "fence: made");
    let fence = Box::new(Fence {
        object: Object::new(&FUNCTIONS),
        value: AtomicU64::new(initial),
        flags,
        waiters: Mutex::new(Vec::new()),
        address_wait: title_wait::enabled().then(title_wait::Access::default),
    });
    object::hand_out(FENCE, fence, iid, &FENCE_INTERFACES, out)
}

fn set_event(event: usize) {
    unsafe { windows_sys::Win32::System::Threading::SetEvent(event as *mut c_void) };
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    object::answer(
        FENCE,
        iid,
        object::is(iid, &FENCE_INTERFACES).then_some(this),
        out,
    )
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Fence>(this)
}
extern "system" fn completed(this: This) -> u64 {
    crate::host::ahead::observe(crate::host::ahead::Observe::Fence);
    let _zone = kelvaroq_tracy::zone_fine!("fence: completed value");
    fence(this).value.load(Ordering::Acquire)
}
pub(crate) fn value(this: This) -> u64 {
    fence(this).value.load(Ordering::Acquire)
}
extern "system" fn set_event_on_completion(this: This, value: u64, event: *mut c_void) -> HRESULT {
    crate::host::ahead::observe(crate::host::ahead::Observe::Event);
    let _zone = kelvaroq_tracy::zone!("fence: SetEventOnCompletion");
    let fence = fence(this);
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    if fence.value.load(Ordering::Acquire) >= value {
        if !event.is_null() {
            set_event(event as usize);
        }
        return S_OK;
    }
    if event.is_null() {
        if crate::host::late() {
            drop(waiters);
            crate::host::settle_for_fence();
            if fence.value.load(Ordering::Acquire) >= value {
                return S_OK;
            }
            tracing::warn!(value, "fence: a blocking wait (no event) is not implemented; refused");
            return E_NOTIMPL;
        }
        tracing::warn!(value, "fence: a blocking wait (no event) is not implemented; refused");
        return E_NOTIMPL;
    }
    waiters.push((value, event as usize));
    #[cfg(feature = "diagnostics")]
    crate::diag::copy_counts::record_fence_request(event as usize);
    S_OK
}
pub(crate) fn set(this: This, value: u64) {
    let fence = fence(this);
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    fence.value.store(value, Ordering::Release);
    if let Some(access) = &fence.address_wait {
        access.moved();
    }
    crate::diag::frame_waits::retire_fence_signals(this as usize, value);
    waiters.retain(|&(wanted, event)| {
        let reached = wanted <= value;
        if reached {
            set_event(event);
            #[cfg(feature = "diagnostics")]
            crate::diag::copy_counts::record_fence_signal(event);
        }
        !reached
    });
}
pub(crate) struct Kept {
    at: usize,
    counted: bool,
}

impl Kept {
    pub(crate) fn new(fence: This) -> Self {
        Self::with(fence, held_refs())
    }

    pub(crate) fn with(fence: This, counted: bool) -> Self {
        if counted {
            object::add_ref(fence);
        }
        Kept { at: fence as usize, counted }
    }

    pub(crate) fn this(&self) -> This {
        self.at as This
    }

    pub(crate) fn at(&self) -> usize {
        self.at
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        if self.counted {
            release(self.this());
        }
    }
}

fn held_refs() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_HELD_FENCE_REFS").ok().is_none_or(|v| v.trim() != "0"))
}

pub(crate) extern "system" fn signal(this: This, value: u64) -> HRESULT {
    crate::host::ahead::observe(crate::host::ahead::Observe::CpuSignal);
    set(this, value);
    crate::submission::queue::release_held(false, crate::submission::queue::Releaser::Fence);
    S_OK
}

extern "system" fn creation_flags(this: This) -> u32 {
    fence(this).flags
}
extern "system" fn gpu_address(this: This) -> u64 {
    let fence = fence(this);
    if let Some(access) = &fence.address_wait
        && !title_wait::take_poll_read(this.cast())
    {
        access.expose();
    }
    fence.value.as_ptr() as u64
}

static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<FENCE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const ();
    f[8] = completed as *const ();
    f[9] = set_event_on_completion as *const ();
    f[10] = signal as *const ();
    f[11] = creation_flags as *const ();
    f[12] = gpu_address as *const ();
    Table(f)
};
