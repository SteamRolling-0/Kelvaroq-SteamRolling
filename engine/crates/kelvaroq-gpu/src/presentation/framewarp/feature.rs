// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::{CStr, c_void};

use windows::Win32::Graphics::Direct3D12::{ID3D12GraphicsCommandList, ID3D12Resource};
use windows::core::Interface;

use super::camera::{Pose, rows};
use crate::presentation::upscale::dlss::{self, Map, Params};

const FEATURE_ID: i32 = 15;

const OUTPUT_WIDTH: &CStr = c"Latewarp.Output.Width";
const OUTPUT_HEIGHT: &CStr = c"Latewarp.Output.Height";

const COLOUR: &CStr = c"Latewarp.HudlessColor";
const DEPTH: &CStr = c"Depth";
const OUTPUT: &CStr = c"Output";

const RECT_OWNERS: [&str; 3] = ["HudlessColor", "Depth", "Output"];
const RECT_FIELDS: [&str; 4] = ["Base.X", "Base.Y", "Width", "Height"];

fn rectangles() -> &'static [[std::ffi::CString; 4]; 3] {
    static NAMES: std::sync::OnceLock<[[std::ffi::CString; 4]; 3]> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        RECT_OWNERS.map(|owner| {
            RECT_FIELDS.map(|field| {
                std::ffi::CString::new(format!("Latewarp.{owner}.Subrect.{field}"))
                    .unwrap_or_default()
            })
        })
    })
}

const NOT_GIVEN: [&CStr; 5] = [
    c"Latewarp.Backbuffer",
    c"Latewarp.UIColorAlpha",
    c"MotionVectors",
    c"Latewarp.NoWarpMask",
    c"Latewarp.MatrixBuffer",
];

const CAMERAS: [&CStr; 4] = [
    c"Latewarp.WorldToViewMatrix",
    c"Latewarp.ViewToClipMatrix",
    c"Latewarp.PrevRenderedWorldToViewMatrix",
    c"Latewarp.PrevRenderedViewToClipMatrix",
];

const DEPTH_INVERTED: &CStr = c"Latewarp.DepthInverted";
const FRAME_NUMBER: &CStr = c"Latewarp.FrameID";
const ZERO_U32: [&CStr; 2] = [c"Latewarp.EvalFlags", c"Latewarp.UsePremultiplyUIAlpha"];
const ZERO_I32: [&CStr; 1] = [c"Latewarp.IsRenderedFrame"];

pub(crate) struct Part<'a> {
    pub(crate) texture: &'a ID3D12Resource,
    pub(crate) rect: [u32; 4],
}

pub(crate) struct Evaluation<'a> {
    pub(crate) colour: Part<'a>,
    pub(crate) depth: Part<'a>,
    pub(crate) output: Part<'a>,
    pub(crate) depth_inverted: bool,
    pub(crate) drawn: &'a Pose,
    pub(crate) shown: &'a Pose,
}

pub(crate) struct Feature {
    params: *mut Params,
    handle: *mut c_void,
    made_for: [u32; 2],
    frame: u32,
    matrices: Box<[[f32; 16]; 4]>,
}

unsafe impl Send for Feature {}

fn core() -> Result<(&'static dlss::Ngx, std::sync::MutexGuard<'static, ()>), String> {
    let ngx = dlss::ngx().ok_or("NGX is not ready")?;
    Ok((ngx, dlss::lock()))
}

fn answered(result: u32, what: impl FnOnce() -> String) -> Result<(), String> {
    if dlss::succeeded(result) {
        Ok(())
    } else {
        Err(format!("{} ({result:#x})", what()))
    }
}

impl Feature {
    pub(crate) fn new() -> Result<Feature, String> {
        let (ngx, _held) = core()?;
        let mut params = std::ptr::null_mut();
        answered(unsafe { (ngx.allocate)(&mut params) }, || {
            "NGX gave no parameter map".to_owned()
        })?;
        if params.is_null() {
            return Err("NGX gave an empty parameter map".to_owned());
        }
        Ok(Feature {
            params,
            handle: std::ptr::null_mut(),
            made_for: [0; 2],
            frame: 0,
            matrices: Box::new([[0.0; 16]; 4]),
        })
    }

    fn map(&self, ngx: &dlss::Ngx) -> Map {
        Map {
            params: self.params,
            layout: ngx.layout,
        }
    }

    pub(crate) fn made_for(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        size: [u32; 2],
    ) -> Result<bool, String> {
        if !self.handle.is_null() && self.made_for == size {
            return Ok(false);
        }
        self.release();
        let (ngx, _held) = core()?;
        let map = self.map(ngx);
        map.set_u32(OUTPUT_WIDTH, size[0]);
        map.set_u32(OUTPUT_HEIGHT, size[1]);
        let refused = || {
            format!(
                "NGX refused to make feature {FEATURE_ID} for {}x{}",
                size[0], size[1]
            )
        };
        let mut handle = std::ptr::null_mut();
        answered(
            unsafe { (ngx.create)(list.as_raw(), FEATURE_ID, self.params, &mut handle) },
            refused,
        )?;
        if handle.is_null() {
            return Err(refused());
        }
        self.handle = handle;
        self.made_for = size;
        Ok(true)
    }

    pub(crate) fn evaluate(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        e: &Evaluation<'_>,
    ) -> Result<(), String> {
        if self.handle.is_null() {
            return Err("the feature is not made".to_owned());
        }
        let (ngx, _held) = core()?;
        let map = self.map(ngx);
        *self.matrices = [
            rows(&e.shown.from_world),
            rows(&e.shown.to_clip),
            rows(&e.drawn.from_world),
            rows(&e.drawn.to_clip),
        ];
        for (name, part) in [(COLOUR, &e.colour), (DEPTH, &e.depth), (OUTPUT, &e.output)] {
            map.set_resource(name, part.texture.as_raw());
        }
        for (names, part) in rectangles().iter().zip([&e.colour, &e.depth, &e.output]) {
            for (name, value) in names.iter().zip(part.rect) {
                map.set_u32(name, value);
            }
        }
        for name in NOT_GIVEN {
            map.set_resource(name, std::ptr::null_mut());
        }
        for (name, matrix) in CAMERAS.iter().zip(self.matrices.iter()) {
            map.set_pointer(name, matrix.as_ptr().cast());
        }
        map.set_i32(DEPTH_INVERTED, i32::from(e.depth_inverted));
        for name in ZERO_U32 {
            map.set_u32(name, 0);
        }
        for name in ZERO_I32 {
            map.set_i32(name, 0);
        }
        self.frame = self.frame.wrapping_add(1);
        map.set_u32(FRAME_NUMBER, self.frame);
        let done =
            unsafe { (ngx.evaluate)(list.as_raw(), self.handle, self.params, std::ptr::null()) };
        answered(done, || {
            format!("NGX's evaluation of feature {FEATURE_ID} failed")
        })
    }

    pub(crate) fn release(&mut self) {
        let handle = std::mem::replace(&mut self.handle, std::ptr::null_mut());
        self.made_for = [0; 2];
        if let (false, Ok((ngx, _held))) = (handle.is_null(), core()) {
            unsafe { (ngx.release)(handle) };
        }
    }
}

impl Drop for Feature {
    fn drop(&mut self) {
        self.release();
        if let Ok((ngx, _held)) = core() {
            unsafe { (ngx.destroy)(self.params) };
        }
    }
}
