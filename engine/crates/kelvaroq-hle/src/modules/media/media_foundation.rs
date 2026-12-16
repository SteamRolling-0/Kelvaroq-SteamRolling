// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::modules::storage::files;
use crate::modules::system::xgameruntime::{HRESULT, S_OK};
use crate::{HleExport, HleModule, hle_export};

const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
const E_POINTER: HRESULT = 0x8000_4003_u32 as i32;
const MF_E_UNSUPPORTED_SCHEME: HRESULT = 0xC00D_36C3_u32 as i32;

const IID_IUNKNOWN: [u8; 16] = guid(0x0000_0000, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IMF_SOURCE_RESOLVER: [u8; 16] = guid(
    0xFBE5_A32D,
    0xA497,
    0x4B61,
    [0xBB, 0x85, 0x97, 0xB1, 0xA8, 0x48, 0xA6, 0xE3],
);

const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> [u8; 16] {
    let (a, b, c) = (a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes());
    [
        a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6],
        d[7],
    ]
}

fn local(url: &[u16]) -> Result<Vec<u16>, (String, String)> {
    let text = String::from_utf16_lossy(url);
    let drive = |s: &str| {
        let b = s.as_bytes();
        b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
    };
    let host_of = |rest: &str| rest.split(['/', '\\']).next().unwrap_or("").to_string();
    let path = if let Some(rest) = text.strip_prefix(r"\\?\") {
        if !drive(rest) {
            return Err(("unc".into(), host_of(rest.trim_start_matches("UNC\\"))));
        }
        text.clone()
    } else if let Some(rest) = text.strip_prefix(r"\\").or_else(|| text.strip_prefix("//")) {
        return Err(("unc".into(), host_of(rest)));
    } else if drive(&text) {
        text.clone()
    } else if let Some((scheme, rest)) = text.split_once(':').filter(|(s, _)| {
        s.len() > 1
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c))
    }) {
        let scheme = scheme.to_ascii_lowercase();
        let authority = rest.strip_prefix("//");
        if scheme != "file" {
            return Err((scheme, authority.map(host_of).unwrap_or_default()));
        }
        let path = match authority {
            Some(rest) => {
                let host = host_of(rest);
                if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                    return Err((scheme, host));
                }
                &rest[host.len()..]
            }
            None => rest,
        };
        let path = decode_percent_escapes(path.trim_start_matches(['/', '\\'])).replace('/', "\\");
        if !drive(&path) {
            return Ok(nul_terminated(url));
        }
        path
    } else {
        return Ok(nul_terminated(url));
    };
    let wide: Vec<u16> = path.encode_utf16().collect();
    Ok(files::translate(&wide).unwrap_or_else(|| nul_terminated(&wide)))
}

fn nul_terminated(s: &[u16]) -> Vec<u16> {
    s.iter().copied().chain([0]).collect()
}

fn decode_percent_escapes(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok());
        match (b[i], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn checked(url: *const u16) -> Result<Vec<u16>, HRESULT> {
    if url.is_null() {
        return Err(E_POINTER);
    }
    let len = (0..)
        .take_while(|&i| unsafe { url.add(i).read() } != 0)
        .count();
    let wide = unsafe { std::slice::from_raw_parts(url, len) };
    local(wide).map_err(|(scheme, host)| {
        static REFUSED: Mutex<Option<HashSet<(String, String)>>> = Mutex::new(None);
        let mut refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
        if refused
            .get_or_insert_with(HashSet::new)
            .insert((scheme.clone(), host.clone()))
        {
            tracing::warn!(
                scheme,
                host,
                "media: refused a URL that is not a local file"
            );
        }
        MF_E_UNSUPPORTED_SCHEME
    })
}

#[repr(C)]
struct Host {
    vtable: *const usize,
}

impl Host {
    unsafe fn method<F: Copy>(this: *mut Host, n: usize) -> F {
        unsafe { std::mem::transmute_copy(&*(*this).vtable.add(n)) }
    }
}

#[repr(C)]
pub struct ResolverProxy {
    vtable: &'static Methods,
    host: *mut Host,
    refs: AtomicU32,
}

type Unknown = *mut c_void;

#[repr(C)]
struct Methods {
    query_interface:
        extern "system" fn(*mut ResolverProxy, *const [u8; 16], *mut *mut c_void) -> HRESULT,
    add_ref: extern "system" fn(*mut ResolverProxy) -> u32,
    release: extern "system" fn(*mut ResolverProxy) -> u32,
    create_object_from_url: extern "system" fn(
        *mut ResolverProxy,
        *const u16,
        u32,
        Unknown,
        *mut u32,
        *mut Unknown,
    ) -> HRESULT,
    create_object_from_byte_stream: extern "system" fn(
        *mut ResolverProxy,
        Unknown,
        *const u16,
        u32,
        Unknown,
        *mut u32,
        *mut Unknown,
    ) -> HRESULT,
    begin_create_object_from_url: extern "system" fn(
        *mut ResolverProxy,
        *const u16,
        u32,
        Unknown,
        *mut Unknown,
        Unknown,
        Unknown,
    ) -> HRESULT,
    end_create_object_from_url:
        extern "system" fn(*mut ResolverProxy, Unknown, *mut u32, *mut Unknown) -> HRESULT,
    begin_create_object_from_byte_stream: extern "system" fn(
        *mut ResolverProxy,
        Unknown,
        *const u16,
        u32,
        Unknown,
        *mut Unknown,
        Unknown,
        Unknown,
    ) -> HRESULT,
    end_create_object_from_byte_stream:
        extern "system" fn(*mut ResolverProxy, Unknown, *mut u32, *mut Unknown) -> HRESULT,
    cancel: extern "system" fn(*mut ResolverProxy, Unknown) -> HRESULT,
}

static METHODS: Methods = Methods {
    query_interface,
    add_ref,
    release,
    create_object_from_url,
    create_object_from_byte_stream,
    begin_create_object_from_url,
    end_create_object_from_url,
    begin_create_object_from_byte_stream,
    end_create_object_from_byte_stream,
    cancel,
};

fn host(this: *mut ResolverProxy) -> *mut Host {
    unsafe { (*this).host }
}

extern "system" fn query_interface(
    this: *mut ResolverProxy,
    iid: *const [u8; 16],
    out: *mut *mut c_void,
) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *iid };
    let found = iid == IID_IUNKNOWN || iid == IID_IMF_SOURCE_RESOLVER;
    unsafe {
        out.write(if found {
            this.cast()
        } else {
            std::ptr::null_mut()
        })
    };
    if !found {
        return E_NOINTERFACE;
    }
    add_ref(this);
    S_OK
}

extern "system" fn add_ref(this: *mut ResolverProxy) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

extern "system" fn release(this: *mut ResolverProxy) -> u32 {
    let left = unsafe { (*this).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if left == 0 {
        let proxy = unsafe { Box::from_raw(this) };
        let release: extern "system" fn(*mut Host) -> u32 = unsafe { Host::method(proxy.host, 2) };
        release(proxy.host);
    }
    left
}

extern "system" fn create_object_from_url(
    this: *mut ResolverProxy,
    url: *const u16,
    flags: u32,
    props: Unknown,
    kind: *mut u32,
    object: *mut Unknown,
) -> HRESULT {
    let url = match checked(url) {
        Ok(url) => url,
        Err(error) => {
            if !object.is_null() {
                unsafe { object.write(std::ptr::null_mut()) };
            }
            return error;
        }
    };
    let host = host(this);
    let f: extern "system" fn(
        *mut Host,
        *const u16,
        u32,
        Unknown,
        *mut u32,
        *mut Unknown,
    ) -> HRESULT = unsafe { Host::method(host, 3) };
    f(host, url.as_ptr(), flags, props, kind, object)
}

extern "system" fn begin_create_object_from_url(
    this: *mut ResolverProxy,
    url: *const u16,
    flags: u32,
    props: Unknown,
    cookie: *mut Unknown,
    callback: Unknown,
    state: Unknown,
) -> HRESULT {
    let url = match checked(url) {
        Ok(url) => url,
        Err(error) => return error,
    };
    let host = host(this);
    let f: extern "system" fn(
        *mut Host,
        *const u16,
        u32,
        Unknown,
        *mut Unknown,
        Unknown,
        Unknown,
    ) -> HRESULT = unsafe { Host::method(host, 5) };
    f(host, url.as_ptr(), flags, props, cookie, callback, state)
}

extern "system" fn create_object_from_byte_stream(
    this: *mut ResolverProxy,
    stream: Unknown,
    url: *const u16,
    flags: u32,
    props: Unknown,
    kind: *mut u32,
    object: *mut Unknown,
) -> HRESULT {
    let host = host(this);
    let f: extern "system" fn(
        *mut Host,
        Unknown,
        *const u16,
        u32,
        Unknown,
        *mut u32,
        *mut Unknown,
    ) -> HRESULT = unsafe { Host::method(host, 4) };
    f(host, stream, url, flags, props, kind, object)
}

extern "system" fn end_create_object_from_url(
    this: *mut ResolverProxy,
    result: Unknown,
    kind: *mut u32,
    object: *mut Unknown,
) -> HRESULT {
    let host = host(this);
    let f: extern "system" fn(*mut Host, Unknown, *mut u32, *mut Unknown) -> HRESULT =
        unsafe { Host::method(host, 6) };
    f(host, result, kind, object)
}

#[allow(clippy::too_many_arguments)]
extern "system" fn begin_create_object_from_byte_stream(
    this: *mut ResolverProxy,
    stream: Unknown,
    url: *const u16,
    flags: u32,
    props: Unknown,
    cookie: *mut Unknown,
    callback: Unknown,
    state: Unknown,
) -> HRESULT {
    let host = host(this);
    let f: extern "system" fn(
        *mut Host,
        Unknown,
        *const u16,
        u32,
        Unknown,
        *mut Unknown,
        Unknown,
        Unknown,
    ) -> HRESULT = unsafe { Host::method(host, 7) };
    f(host, stream, url, flags, props, cookie, callback, state)
}

extern "system" fn end_create_object_from_byte_stream(
    this: *mut ResolverProxy,
    result: Unknown,
    kind: *mut u32,
    object: *mut Unknown,
) -> HRESULT {
    let host = host(this);
    let f: extern "system" fn(*mut Host, Unknown, *mut u32, *mut Unknown) -> HRESULT =
        unsafe { Host::method(host, 8) };
    f(host, result, kind, object)
}

extern "system" fn cancel(this: *mut ResolverProxy, cookie: Unknown) -> HRESULT {
    let host = host(this);
    let f: extern "system" fn(*mut Host, Unknown) -> HRESULT = unsafe { Host::method(host, 9) };
    f(host, cookie)
}

pub extern "system" fn MFCreateSourceResolver(out: *mut *mut ResolverProxy) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    static HOST_CREATE: OnceLock<Option<usize>> = OnceLock::new();
    let Some(create) =
        *HOST_CREATE.get_or_init(|| crate::host::function("mfplat.dll", "MFCreateSourceResolver"))
    else {
        return MF_E_UNSUPPORTED_SCHEME;
    };
    let create: extern "system" fn(*mut *mut Host) -> HRESULT =
        unsafe { std::mem::transmute(create) };
    let mut host = std::ptr::null_mut();
    let hr = create(&mut host);
    if hr < 0 || host.is_null() {
        return hr;
    }
    let proxy = Box::new(ResolverProxy {
        vtable: &METHODS,
        host,
        refs: AtomicU32::new(1),
    });
    unsafe { out.write(Box::into_raw(proxy)) };
    S_OK
}

mod absent {
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use std::time::Instant;

    use crate::modules::system::xgameruntime::{HRESULT, S_OK};

    const E_NOTIMPL: HRESULT = 0x8000_4001_u32 as i32;
    const NOT_THERE: HRESULT = 0xC00D_36B0_u32 as i32;

    fn said() {
        static SAID: OnceLock<()> = OnceLock::new();
        SAID.get_or_init(|| {
            tracing::warn!(
                "media: the title asked for Media Foundation, which this Windows does not have (an N edition \
                 without the Media Feature Pack): what it would play is skipped"
            );
        });
    }

    fn none(out: *mut *mut c_void) -> HRESULT {
        said();
        if !out.is_null() {
            unsafe { out.write(std::ptr::null_mut()) };
        }
        NOT_THERE
    }

    pub(super) extern "system" fn startup(_version: u32, _flags: u32) -> HRESULT {
        said();
        E_NOTIMPL
    }

    pub(super) extern "system" fn shutdown() -> HRESULT {
        S_OK
    }

    pub(super) extern "system" fn create_attributes(out: *mut *mut c_void, _size: u32) -> HRESULT {
        none(out)
    }

    pub(super) extern "system" fn create_media_type(out: *mut *mut c_void) -> HRESULT {
        none(out)
    }

    pub(super) extern "system" fn create_reader(_source: *mut c_void, _attributes: *mut c_void, out: *mut *mut c_void) -> HRESULT {
        none(out)
    }

    pub(super) extern "system" fn system_time() -> i64 {
        static START: OnceLock<Instant> = OnceLock::new();
        (START.get_or_init(Instant::now).elapsed().as_nanos() / 100) as i64
    }
}

pub(crate) fn module() -> HleModule {
    let mut exports = vec![hle_export!(MFCreateSourceResolver)];
    if crate::platform::media_foundation() {
        return HleModule { name: "media", dlls: &["mfplat.dll"], exports };
    }
    tracing::warn!(
        "media: this Windows has no Media Foundation (an N edition without the Media Feature Pack): the title's \
         media calls fail and what it would play is skipped; the Media Feature Pack brings them back"
    );
    let export = |name, address: usize| HleExport { name, address };
    exports.extend([
        export("MFStartup", absent::startup as *const () as usize),
        export("MFShutdown", absent::shutdown as *const () as usize),
        export("MFCreateAttributes", absent::create_attributes as *const () as usize),
        export("MFCreateMediaType", absent::create_media_type as *const () as usize),
        export("MFGetSystemTime", absent::system_time as *const () as usize),
        export("MFCreateSourceReaderFromMediaSource", absent::create_reader as *const () as usize),
    ]);
    HleModule { name: "media", dlls: &["mfplat.dll", "mfreadwrite.dll"], exports }
}
