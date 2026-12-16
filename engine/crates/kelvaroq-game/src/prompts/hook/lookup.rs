use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{Pictures, WIRING};

const PROBE: &[u8] = b"kelvaroq.ui.PromptFamily";

pub static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

type Lookup = unsafe extern "system" fn(usize, usize, *mut c_void, *const u8, u32);

pub(super) fn enabled() -> bool {
    ORIGINAL.load(Ordering::Acquire) != 0
}

/// # Safety
/// Installed only at the verified lookup entry. The five guest arguments have
/// its ABI and the name is readable for the supplied byte length.
pub unsafe extern "system" fn definition(
    vm: usize,
    domain: usize,
    result: *mut c_void,
    name: *const u8,
    len: u32,
) {
    let original: Lookup = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    let probe = len as usize == PROBE.len()
        && !name.is_null()
        && !result.is_null()
        && unsafe { std::slice::from_raw_parts(name, PROBE.len()) } == PROBE;
    let replacement: Option<&[u8]> = if probe {
        WIRING.get().and_then(|wiring| match (wiring.pictures)() {
            Pictures::Keyboard => Some(b"String".as_slice()),
            Pictures::PlayStation => Some(b"Number".as_slice()),
            Pictures::Title => None,
        })
    } else {
        None
    };
    let (name, len) = replacement.map_or((name, len), |s| (s.as_ptr(), s.len() as u32));
    unsafe { original(vm, domain, result, name, len) };
}
