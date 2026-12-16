// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use crate::device::object::{
    self, ADAPTER, DXGI_DEVICE, E_INVALIDARG, FACTORY, HRESULT, Iid, MORE_DATA, NOT_FOUND, OUTPUT,
    Object, S_OK, Table, This, guid,
};

pub(crate) const DXGI_DEVICE_INTERFACES: [Iid; 3] = [
    guid(
        0x54ec77fa,
        0x1377,
        0x44e6,
        [0x8c, 0x32, 0x88, 0xfd, 0x5f, 0x44, 0xc8, 0x4c],
    ),
    guid(
        0x77db970f,
        0x6276,
        0x48ba,
        [0xba, 0x28, 0x07, 0x01, 0x43, 0xb4, 0x39, 0x2c],
    ),
    guid(
        0x05008617,
        0xfbfd,
        0x4051,
        [0xa7, 0x90, 0x14, 0x48, 0x84, 0xb4, 0xf6, 0xa9],
    ),
];
const ADAPTER_INTERFACES: [Iid; 3] = [
    guid(
        0x2411e7e1,
        0x12ac,
        0x4ccf,
        [0xbd, 0x14, 0x97, 0x98, 0xe8, 0x53, 0x4d, 0xc0],
    ),
    guid(
        0x29038f61,
        0x3839,
        0x4626,
        [0x91, 0xfd, 0x08, 0x68, 0x79, 0x01, 0x1a, 0x05],
    ),
    guid(
        0x0aa1ae0a,
        0xfa0e,
        0x4b84,
        [0x86, 0x44, 0xe0, 0x5f, 0xf8, 0xe5, 0xac, 0xb5],
    ),
];
const FACTORY_INTERFACES: [Iid; 3] = [
    guid(
        0x7b7166ec,
        0x21c7,
        0x44ae,
        [0xb2, 0x1a, 0xc9, 0xae, 0x32, 0x1a, 0xe3, 0x69],
    ),
    guid(
        0x770aae78,
        0xf26f,
        0x4dba,
        [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
    ),
    guid(
        0x50c83a1c,
        0xe072,
        0x4c48,
        [0x87, 0xb0, 0x36, 0x30, 0xfa, 0x36, 0xa6, 0xd0],
    ),
];
const OUTPUT_INTERFACES: [Iid; 1] = [guid(
    0xae02eedb,
    0xc735,
    0x4690,
    [0x8d, 0x52, 0x5a, 0x8d, 0xc2, 0x02, 0x13, 0xaa],
)];

static DEVICE: Object = Object::new(&DXGI_DEVICE_VTABLE);
static SOLE_ADAPTER: Object = Object::new(&DXGI_ADAPTER_VTABLE);
static FACTORY_OBJECT: Object = Object::new(&DXGI_FACTORY_VTABLE);
static SOLE_OUTPUT: Object = Object::new(&DXGI_OUTPUT_VTABLE);

pub(crate) fn device() -> This {
    &DEVICE
}

fn query(kind: usize, iid: *const Iid, known: &[Iid], found: This, out: *mut This) -> HRESULT {
    object::answer(kind, iid, object::is(iid, known).then_some(found), out)
}

extern "system" fn device_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    if crate::device::title_device::is_device_interface(iid) {
        return object::answer(DXGI_DEVICE, iid, Some(crate::device::title_device::device()), out);
    }
    query(DXGI_DEVICE, iid, &DXGI_DEVICE_INTERFACES, this, out)
}
extern "system" fn get_dxgi_device_parent(_: This, iid: *const Iid, out: *mut This) -> HRESULT {
    query(DXGI_DEVICE, iid, &ADAPTER_INTERFACES, &SOLE_ADAPTER, out)
}
extern "system" fn get_device_adapter(_: This, out: *mut This) -> HRESULT {
    object::answer(DXGI_DEVICE, &ADAPTER_INTERFACES[0], Some(&SOLE_ADAPTER), out)
}

extern "system" fn query_adapter_interface(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    query(ADAPTER, iid, &ADAPTER_INTERFACES, this, out)
}
extern "system" fn get_adapter_parent(_: This, iid: *const Iid, out: *mut This) -> HRESULT {
    query(ADAPTER, iid, &FACTORY_INTERFACES, &FACTORY_OBJECT, out)
}
extern "system" fn enum_outputs(_: This, index: u32, out: *mut This) -> HRESULT {
    if index != 0 {
        return NOT_FOUND;
    }
    object::answer(ADAPTER, &OUTPUT_INTERFACES[0], Some(&SOLE_OUTPUT), out)
}

#[repr(C)]
struct AdapterDescription {
    name: [u16; 128],
    vendor: u32,
    device: u32,
    subsystem: u32,
    revision: u32,
    dedicated_video_memory: usize,
    dedicated_system_memory: usize,
    shared_system_memory: usize,
    luid: [u32; 2],
}
const _: () = assert!(size_of::<AdapterDescription>() == 0x130);

const AMD: u32 = 0x1002;

extern "system" fn describe_adapter(_: This, out: *mut AdapterDescription) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let mut name = [0; 128];
    for (slot, unit) in name.iter_mut().zip("Kelvaroq console GPU".encode_utf16()) {
        *slot = unit;
    }
    let (gpu_optimal, standard) = crate::device::console::current().title_memory();
    let description = AdapterDescription {
        name,
        vendor: AMD,
        device: 0,
        subsystem: 0,
        revision: 0,
        dedicated_video_memory: gpu_optimal,
        dedicated_system_memory: 0,
        shared_system_memory: standard,
        luid: [1, 0],
    };
    unsafe { out.write(description) };
    S_OK
}

extern "system" fn query_factory_interface(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    query(FACTORY, iid, &FACTORY_INTERFACES, this, out)
}
extern "system" fn enum_adapters(_: This, index: u32, out: *mut This) -> HRESULT {
    if index != 0 {
        return NOT_FOUND;
    }
    object::answer(FACTORY, &ADAPTER_INTERFACES[0], Some(&SOLE_ADAPTER), out)
}

extern "system" fn query_output_interface(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    query(OUTPUT, iid, &OUTPUT_INTERFACES, this, out)
}
extern "system" fn get_output_parent(_: This, iid: *const Iid, out: *mut This) -> HRESULT {
    query(OUTPUT, iid, &ADAPTER_INTERFACES, &SOLE_ADAPTER, out)
}

static DXGI_DEVICE_VTABLE: Table<32> = {
    let mut f = object::missing_table::<DXGI_DEVICE, 32>();
    f[0] = device_query as *const ();
    f[6] = get_dxgi_device_parent as *const ();
    f[7] = get_device_adapter as *const ();
    Table(f)
};

static DXGI_ADAPTER_VTABLE: Table<24> = {
    let mut f = object::missing_table::<ADAPTER, 24>();
    f[0] = query_adapter_interface as *const ();
    f[6] = get_adapter_parent as *const ();
    f[7] = enum_outputs as *const ();
    f[8] = describe_adapter as *const ();
    Table(f)
};

static DXGI_FACTORY_VTABLE: Table<32> = {
    let mut f = object::missing_table::<FACTORY, 32>();
    f[0] = query_factory_interface as *const ();
    f[7] = enum_adapters as *const ();
    f[12] = enum_adapters as *const ();
    Table(f)
};

#[repr(C)]
struct Mode {
    width: u32,
    height: u32,
    refresh: [u32; 2],
    format: u32,
    scanlines: u32,
    scaling: u32,
    flags: u32,
}
const _: () = assert!(size_of::<Mode>() == 32);

fn resolve_mode_size() -> (u32, u32) {
    static SIZE: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
    *SIZE.get_or_init(|| {
        let size = crate::presentation::display::title_output().map_or((3840, 2160), |[w, h]| (w, h));
        tracing::info!(width = size.0, height = size.1, "display: the mode reported to the title");
        size
    })
}

extern "system" fn modes(
    _: This,
    _format: u32,
    _flags: u32,
    count: *mut u32,
    out: *mut Mode,
) -> HRESULT {
    let Some(count) = (unsafe { count.as_mut() }) else {
        return E_INVALIDARG;
    };
    if out.is_null() {
        *count = 1;
        return S_OK;
    }
    if *count < 1 {
        return MORE_DATA;
    }
    *count = 1;
    let (width, height) = resolve_mode_size();
    let mode = Mode {
        width,
        height,
        refresh: [60, 1],
        format: 0,
        scanlines: 1,
        scaling: 0,
        flags: 0,
    };
    unsafe { out.write(mode) };
    S_OK
}

static DXGI_OUTPUT_VTABLE: Table<32> = {
    let mut f = object::missing_table::<OUTPUT, 32>();
    f[0] = query_output_interface as *const ();
    f[6] = get_output_parent as *const ();
    f[21] = modes as *const ();
    Table(f)
};
