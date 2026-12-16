use std::cell::Cell;
use std::sync::{LazyLock, Mutex, MutexGuard};

static ENABLED: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("KELVAROQ_FG_GRAPHICS_TURN")
        .ok()
        .is_none_or(|v| v.trim() != "0")
});

static GRAPHICS: Mutex<()> = Mutex::new(());
thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn inside() -> bool {
    INSIDE.get()
}

#[must_use]
pub(crate) struct Turn {
    guard: Option<MutexGuard<'static, ()>>,
}

impl Turn {
    pub(crate) fn begin() -> Self {
        let acquire = *ENABLED && !inside() && !super::INSIDE.get();
        if acquire {
            super::super::issue::unlined_call();
        }
        Self::take(&GRAPHICS, acquire)
    }

    fn take(lock: &'static Mutex<()>, enabled: bool) -> Self {
        let guard = enabled.then(|| lock.lock().unwrap_or_else(|e| e.into_inner()));
        if guard.is_some() {
            INSIDE.set(true);
        }
        Self { guard }
    }

    pub(crate) fn held(&self) -> bool {
        self.guard.is_some()
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if self.held() {
            INSIDE.set(false);
        }
    }
}

pub(crate) fn call<R>(call: impl FnOnce() -> R) -> R {
    let _turn = Turn::begin();
    super::serial(call)
}
