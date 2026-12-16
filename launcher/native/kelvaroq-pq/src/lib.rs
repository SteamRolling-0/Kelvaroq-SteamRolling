// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;

use aws_lc_rs::digest::{SHA384, digest};
use aws_lc_rs::signature::{
    ED25519, Ed25519KeyPair, KeyPair, ML_DSA_65, ML_DSA_65_SIGNING, PqdsaKeyPair, UnparsedPublicKey,
};

pub const KVPQ_ABI: u32 = 1;

pub const KVPQ_OK: i32 = 0;
pub const KVPQ_INVALID: i32 = 1;
pub const KVPQ_E_ARG: i32 = -1;
pub const KVPQ_E_SMALL: i32 = -2;
pub const KVPQ_E_KEY: i32 = -3;
pub const KVPQ_E_CRYPTO: i32 = -4;
pub const KVPQ_E_PANIC: i32 = -99;

pub const ED_PUBLIC: usize = 32;
pub const ED_SIGNATURE: usize = 64;
pub const ML_PUBLIC: usize = 1952;
pub const ML_SIGNATURE: usize = 3309;
pub const HYBRID_SIGNATURE: usize = ED_SIGNATURE + ML_SIGNATURE;
pub const KID: usize = 16;

const MAGIC: &[u8; 4] = b"KVPQ";
const BLOB_VERSION: u8 = 1;
const KID_DOMAIN: &[u8] = b"kvsig1-kid\0";

struct Identity {
    ed: Ed25519KeyPair,
    ml: PqdsaKeyPair,
}

fn wipe(bytes: &mut [u8]) {
    for b in bytes.iter_mut() {
        unsafe { ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

impl Identity {
    fn generate() -> Result<Self, i32> {
        let ed = Ed25519KeyPair::generate().map_err(|_| KVPQ_E_CRYPTO)?;
        let ml = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).map_err(|_| KVPQ_E_CRYPTO)?;
        Ok(Self { ed, ml })
    }

    fn to_blob(&self) -> Result<Vec<u8>, i32> {
        let ed = self.ed.to_pkcs8().map_err(|_| KVPQ_E_CRYPTO)?;
        let ml = self.ml.to_pkcs8v1().map_err(|_| KVPQ_E_CRYPTO)?;
        let (ed, ml) = (ed.as_ref(), ml.as_ref());
        let (Ok(ed_len), Ok(ml_len)) = (u16::try_from(ed.len()), u16::try_from(ml.len())) else {
            return Err(KVPQ_E_CRYPTO);
        };
        let mut blob = Vec::with_capacity(MAGIC.len() + 1 + 4 + ed.len() + ml.len());
        blob.extend_from_slice(MAGIC);
        blob.push(BLOB_VERSION);
        blob.extend_from_slice(&ed_len.to_le_bytes());
        blob.extend_from_slice(ed);
        blob.extend_from_slice(&ml_len.to_le_bytes());
        blob.extend_from_slice(ml);
        Ok(blob)
    }

    fn from_blob(blob: &[u8]) -> Result<Self, i32> {
        let rest = blob.strip_prefix(MAGIC.as_slice()).ok_or(KVPQ_E_KEY)?;
        let (&version, rest) = rest.split_first().ok_or(KVPQ_E_KEY)?;
        if version != BLOB_VERSION {
            return Err(KVPQ_E_KEY);
        }
        let (ed, rest) = field(rest)?;
        let (ml, rest) = field(rest)?;
        if !rest.is_empty() {
            return Err(KVPQ_E_KEY);
        }
        let ed = Ed25519KeyPair::from_pkcs8(ed).map_err(|_| KVPQ_E_KEY)?;
        let ml = PqdsaKeyPair::from_pkcs8(&ML_DSA_65_SIGNING, ml).map_err(|_| KVPQ_E_KEY)?;
        Ok(Self { ed, ml })
    }

    fn public_ed(&self) -> &[u8] {
        self.ed.public_key().as_ref()
    }

    fn public_ml(&self) -> &[u8] {
        self.ml.public_key().as_ref()
    }

    fn sign(&self, message: &[u8], out: &mut [u8; HYBRID_SIGNATURE]) -> Result<(), i32> {
        let ed = self.ed.try_sign(message).map_err(|_| KVPQ_E_CRYPTO)?;
        if ed.as_ref().len() != ED_SIGNATURE {
            return Err(KVPQ_E_CRYPTO);
        }
        out[..ED_SIGNATURE].copy_from_slice(ed.as_ref());
        let n = self.ml.sign(message, &mut out[ED_SIGNATURE..]).map_err(|_| KVPQ_E_CRYPTO)?;
        if n != ML_SIGNATURE {
            return Err(KVPQ_E_CRYPTO);
        }
        Ok(())
    }
}

fn field(bytes: &[u8]) -> Result<(&[u8], &[u8]), i32> {
    if bytes.len() < 2 {
        return Err(KVPQ_E_KEY);
    }
    let n = u16::from_le_bytes([bytes[0], bytes[1]]) as usize;
    let rest = &bytes[2..];
    if rest.len() < n || n == 0 {
        return Err(KVPQ_E_KEY);
    }
    Ok(rest.split_at(n))
}

pub fn kid(pk_ed: &[u8], pk_ml: &[u8]) -> [u8; KID] {
    let mut input = Vec::with_capacity(KID_DOMAIN.len() + pk_ed.len() + pk_ml.len());
    input.extend_from_slice(KID_DOMAIN);
    input.extend_from_slice(pk_ed);
    input.extend_from_slice(pk_ml);
    let hash = digest(&SHA384, &input);
    let mut out = [0u8; KID];
    out.copy_from_slice(&hash.as_ref()[..KID]);
    out
}

pub fn verify_hybrid(pk_ed: &[u8], pk_ml: &[u8], message: &[u8], signature: &[u8]) -> bool {
    if pk_ed.len() != ED_PUBLIC || pk_ml.len() != ML_PUBLIC || signature.len() != HYBRID_SIGNATURE {
        return false;
    }
    let ed = UnparsedPublicKey::new(&ED25519, pk_ed).verify(message, &signature[..ED_SIGNATURE]).is_ok();
    let ml = UnparsedPublicKey::new(&ML_DSA_65, pk_ml).verify(message, &signature[ED_SIGNATURE..]).is_ok();
    ed & ml
}

fn guarded(body: impl FnOnce() -> i32) -> i32 {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or(KVPQ_E_PANIC)
}

unsafe fn input<'a>(data: *const u8, len: usize) -> Option<&'a [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    if data.is_null() || len > isize::MAX as usize {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(data, len) })
}

#[unsafe(no_mangle)]
pub extern "C" fn kvpq_abi() -> u32 {
    KVPQ_ABI
}

/// # Safety
/// `out` points to `cap` writable bytes (or is null with `cap` 0); `out_len` points to a writable `usize`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kvpq_identity_new(out: *mut u8, cap: usize, out_len: *mut usize) -> i32 {
    guarded(|| {
        if out_len.is_null() || (out.is_null() && cap != 0) {
            return KVPQ_E_ARG;
        }
        let identity = match Identity::generate() {
            Ok(i) => i,
            Err(e) => return e,
        };
        let mut blob = match identity.to_blob() {
            Ok(b) => b,
            Err(e) => return e,
        };
        unsafe { *out_len = blob.len() };
        let status = if blob.len() > cap {
            KVPQ_E_SMALL
        } else {
            unsafe { ptr::copy_nonoverlapping(blob.as_ptr(), out, blob.len()) };
            KVPQ_OK
        };
        wipe(&mut blob);
        status
    })
}

/// # Safety
/// `blob` points to `blob_len` readable bytes; each non-null output points to its length in writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kvpq_identity_public(
    blob: *const u8,
    blob_len: usize,
    pk_ed: *mut u8,
    pk_ml: *mut u8,
    kid_out: *mut u8,
) -> i32 {
    guarded(|| {
        let Some(blob) = (unsafe { input(blob, blob_len) }) else {
            return KVPQ_E_ARG;
        };
        let identity = match Identity::from_blob(blob) {
            Ok(i) => i,
            Err(e) => return e,
        };
        let (ed, ml) = (identity.public_ed(), identity.public_ml());
        if ed.len() != ED_PUBLIC || ml.len() != ML_PUBLIC {
            return KVPQ_E_CRYPTO;
        }
        let k = kid(ed, ml);
        unsafe {
            if !pk_ed.is_null() {
                ptr::copy_nonoverlapping(ed.as_ptr(), pk_ed, ED_PUBLIC);
            }
            if !pk_ml.is_null() {
                ptr::copy_nonoverlapping(ml.as_ptr(), pk_ml, ML_PUBLIC);
            }
            if !kid_out.is_null() {
                ptr::copy_nonoverlapping(k.as_ptr(), kid_out, KID);
            }
        }
        KVPQ_OK
    })
}

/// # Safety
/// The pointers hold their lengths in readable (inputs) or writable (`kid_out`) bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kvpq_kid(pk_ed: *const u8, pk_ml: *const u8, kid_out: *mut u8) -> i32 {
    guarded(|| {
        if pk_ed.is_null() || pk_ml.is_null() || kid_out.is_null() {
            return KVPQ_E_ARG;
        }
        let (ed, ml) = unsafe { (std::slice::from_raw_parts(pk_ed, ED_PUBLIC), std::slice::from_raw_parts(pk_ml, ML_PUBLIC)) };
        let k = kid(ed, ml);
        unsafe { ptr::copy_nonoverlapping(k.as_ptr(), kid_out, KID) };
        KVPQ_OK
    })
}

/// # Safety
/// `blob` and `message` point to their lengths in readable bytes (`message` may be null when `message_len` is 0);
/// `sig` points to 3373 writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kvpq_sign(
    blob: *const u8,
    blob_len: usize,
    message: *const u8,
    message_len: usize,
    sig: *mut u8,
) -> i32 {
    guarded(|| {
        if sig.is_null() {
            return KVPQ_E_ARG;
        }
        let (Some(blob), Some(message)) = (unsafe { input(blob, blob_len) }, unsafe { input(message, message_len) })
        else {
            return KVPQ_E_ARG;
        };
        let identity = match Identity::from_blob(blob) {
            Ok(i) => i,
            Err(e) => return e,
        };
        let mut out = [0u8; HYBRID_SIGNATURE];
        if let Err(e) = identity.sign(message, &mut out) {
            return e;
        }
        unsafe { ptr::copy_nonoverlapping(out.as_ptr(), sig, HYBRID_SIGNATURE) };
        KVPQ_OK
    })
}

/// # Safety
/// Each pointer holds its length in readable bytes (`message` may be null when `message_len` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kvpq_verify(
    pk_ed: *const u8,
    pk_ml: *const u8,
    message: *const u8,
    message_len: usize,
    sig: *const u8,
    sig_len: usize,
) -> i32 {
    guarded(|| {
        if pk_ed.is_null() || pk_ml.is_null() || sig.is_null() {
            return KVPQ_E_ARG;
        }
        let Some(message) = (unsafe { input(message, message_len) }) else {
            return KVPQ_E_ARG;
        };
        if sig_len != HYBRID_SIGNATURE {
            return KVPQ_INVALID;
        }
        let (ed, ml, s) = unsafe {
            (
                std::slice::from_raw_parts(pk_ed, ED_PUBLIC),
                std::slice::from_raw_parts(pk_ml, ML_PUBLIC),
                std::slice::from_raw_parts(sig, HYBRID_SIGNATURE),
            )
        };
        if verify_hybrid(ed, ml, message, s) { KVPQ_OK } else { KVPQ_INVALID }
    })
}
