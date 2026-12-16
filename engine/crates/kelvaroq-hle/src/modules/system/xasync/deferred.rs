// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub(crate) struct Deferred {
    address: usize,
    call: Arc<AsyncCall>,
}

impl Deferred {
    pub(crate) fn saves_enabled() -> bool {
        static ON: LazyLock<bool> = LazyLock::new(|| {
            std::env::var_os("KELVAROQ_SAVE_BACKGROUND").is_some_and(|v| v == "1")
                && holds_call_state()
        });
        *ON
    }

    pub(crate) fn begin(block: *mut AsyncBlock, identity: *const c_void) -> Result<Self, HRESULT> {
        extern "system" fn status_only(_: u32, _: *const ProviderData) -> HRESULT {
            S_OK
        }
        let call = register_call(block, std::ptr::null_mut(), identity, status_only)?;
        Ok(Self {
            address: block as usize,
            call,
        })
    }

    pub(crate) fn cancelled(&self) -> bool {
        lock_unpoisoned(&self.call.state).completing
    }

    fn publish(self, hr: HRESULT) {
        complete_call(self.address as *mut AsyncBlock, self.call, hr, 0);
    }

    pub(crate) fn finish(self, hr: HRESULT) {
        extern "system" fn deliver(context: *mut c_void, _: bool) {
            let (pending, hr) = unsafe { *Box::from_raw(context.cast::<(Deferred, HRESULT)>()) };
            pending.publish(hr);
        }
        let context = Box::into_raw(Box::new((self, hr)));
        CALLBACK_POOL.submit(QueuedCallback::new(context.cast(), deliver));
    }
}
