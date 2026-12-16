// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::sync::{LazyLock, Once};

use kelvaroq_shader::emit::HostShader;

#[derive(Default)]
struct Pending {
    shader: Option<HostShader>,
    refused: bool,
}

thread_local! {
    static CURRENT: RefCell<Option<Pending>> = const { RefCell::new(None) };
}

struct Restore(Option<Pending>);

impl Drop for Restore {
    fn drop(&mut self) {
        CURRENT.replace(self.0.take());
    }
}

pub(in crate::pipeline) fn translated(shader: &HostShader) {
    CURRENT.with_borrow_mut(|current| {
        if let Some(pending) = current {
            pending.shader = Some(shader.clone());
            pending.refused = false;
        }
    });
}

pub(super) fn write_failed(_: &anyhow::Error) {
    CURRENT.with_borrow_mut(|current| {
        if let Some(pending) = current {
            pending.refused = true;
        }
    });
}

type Translation = Result<HostShader, String>;

pub(in crate::pipeline) fn lookup(convert: impl FnOnce() -> Translation) -> Translation {
    static ON: LazyLock<bool> = LazyLock::new(|| {
        std::env::var_os("KELVAROQ_SHADER_WRITE_RECOVERY").is_none_or(|v| v != "0")
    });
    scoped(*ON, convert)
}

fn scoped(enabled: bool, convert: impl FnOnce() -> Translation) -> Translation {
    let _restore = Restore(CURRENT.replace(enabled.then(Pending::default)));
    convert().or_else(|error| {
        let Some(Pending {
            shader: Some(shader),
            refused: true,
        }) = CURRENT.take()
        else {
            return Err(error);
        };
        static WARNING: Once = Once::new();
        WARNING.call_once(
            || tracing::warn!(%error, "shader publication failed, keeping the in-memory result"),
        );
        Ok(shader)
    })
}
