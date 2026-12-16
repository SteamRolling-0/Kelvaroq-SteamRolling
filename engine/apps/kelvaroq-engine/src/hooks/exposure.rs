// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_game::hooks::{CameraGuard, CameraVignette, find_build_hooks};
use kelvaroq_hle::settings::{arm_camera_vignette, camera_vignette_off, effects_live};
use kelvaroq_image::Section;
use kelvaroq_loader::LoadedImage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    Keep,
    Skip,
    Arm,
}

fn plan(live: bool, off: bool) -> Plan {
    match (live, off) {
        (true, _) => Plan::Arm,
        (false, true) => Plan::Skip,
        (false, false) => Plan::Keep,
    }
}

fn covers_guard(section: &Section, guard: &CameraGuard) -> bool {
    let len = section.virtual_size.min(section.file_size);
    section.characteristics & object::pe::IMAGE_SCN_MEM_EXECUTE.0 != 0
        && section.rva <= guard.branch
        && guard.resume < section.rva.saturating_add(len)
}

pub(crate) fn install(hash: &str, image: &LoadedImage) {
    let live = effects_live();
    for state in [CameraVignette::Aim, CameraVignette::Speed] {
        let off = camera_vignette_off(state);
        let chosen = plan(live, off);
        if chosen == Plan::Keep {
            continue;
        }
        let Some(guard) = find_build_hooks(hash)
            .and_then(|build| build.camera_guards.iter().find(|g| g.state == state))
        else {
            if off {
                tracing::warn!(?state, "camera vignette kept: unknown build");
            } else {
                tracing::debug!(
                    ?state,
                    "camera vignette: unknown build, its row waits for the next start"
                );
            }
            continue;
        };
        let info = image.info();
        let executable = info
            .sections
            .iter()
            .any(|section| covers_guard(section, guard));
        let Some((before, after)) = guard
            .instructions(info.size_of_image)
            .filter(|_| executable)
        else {
            tracing::warn!(?state, "camera vignette kept: invalid code range");
            continue;
        };
        let address = image.base() + guard.branch as usize;
        if chosen == Plan::Arm {
            match unsafe { arm_camera_vignette(state, address, before[1]) } {
                Ok(true) => {
                    tracing::info!(?state, "camera vignette and metering shift skipped, live")
                }
                Ok(false) => tracing::debug!(?state, "camera vignette armed, live"),
                Err(error) => tracing::warn!(?state, %error, "camera vignette kept"),
            }
            continue;
        }
        match unsafe { kelvaroq_loader::patch(address, &before, &after) } {
            Ok(()) => tracing::info!(?state, "camera vignette and metering shift skipped"),
            Err(error) => tracing::warn!(?state, %error, "camera vignette kept"),
        }
    }
}
