// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{ID3D12GraphicsCommandList, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R16G16B16A16_FLOAT};
use windows::core::Interface;

use crate::presentation::hdr;
use crate::presentation::upscale::ffx::{self, Header, OK, Resource};

const MOTION_VECTORS_AT_OUTPUT: u32 = 1 << 1;
const MOTION_VECTORS_JITTERED: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;
const HIGH_DYNAMIC_RANGE: u32 = 1 << 5;

const NO_SWAP_CHAIN: u32 = 1 << 3;

const HEADERS_VERSION: u32 = (4 << 22) | 2;

const CREATE_HUDLESS_FORMAT: u64 = 0x0002_0009;

const TRANSFER_SRGB: u32 = 0;
const TRANSFER_PQ: u32 = 1;
const TRANSFER_SCRGB: u32 = 2;

#[repr(C)]
struct CreateDesc {
    header: Header,
    flags: u32,
    display: [u32; 2],
    max_render: [u32; 2],
    format: u32,
}

#[repr(C)]
struct CreateVersion {
    header: Header,
    version: u32,
}

#[repr(C)]
struct CreateHudlessFormat {
    header: Header,
    format: u32,
}

#[repr(C)]
struct Configure {
    header: Header,
    swap_chain: *mut c_void,
    present_callback: *const c_void,
    present_callback_context: *mut c_void,
    generation_callback: *const c_void,
    generation_callback_context: *mut c_void,
    enabled: bool,
    allow_async: bool,
    hudless: Resource,
    flags: u32,
    only_generated: bool,
    rect: [i32; 4],
    frame: u64,
}

#[repr(C)]
struct Prepare {
    header: Header,
    frame: u64,
    flags: u32,
    list: *mut c_void,
    render: [u32; 2],
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    frame_ms: f32,
    reset: bool,
    near: f32,
    far: f32,
    fov: f32,
    meters: f32,
    depth: Resource,
    vectors: Resource,
    position: [f32; 3],
    up: [f32; 3],
    right: [f32; 3],
    forward: [f32; 3],
}

#[repr(C)]
struct Generate {
    header: Header,
    list: *mut c_void,
    picture: Resource,
    outputs: [Resource; 4],
    count: u32,
    reset: bool,
    transfer: u32,
    luminance: [f32; 2],
    rect: [i32; 4],
    frame: u64,
}

#[repr(C)]
#[derive(Default)]
struct MemoryUsage {
    total: u64,
    aliasable: u64,
}

#[repr(C)]
struct MemoryQuery {
    header: Header,
    usage: *mut MemoryUsage,
}

const _: () = {
    assert!(std::mem::size_of::<Resource>() == 48);
    assert!(std::mem::size_of::<CreateDesc>() == 40);
    assert!(std::mem::size_of::<Configure>() == 144);
    assert!(std::mem::size_of::<Prepare>() == 232);
    assert!(std::mem::size_of::<Generate>() == 312);
};

pub(crate) fn flags(depth_inverted: bool, vectors_jittered: bool, vectors_at_output: bool, picture: DXGI_FORMAT) -> u32 {
    flags_for(depth_inverted, vectors_jittered, vectors_at_output, colour_now(picture))
}

fn flags_for(depth_inverted: bool, vectors_jittered: bool, vectors_at_output: bool, colour: Colour) -> u32 {
    let mut flags = 0;
    for (on, flag) in [
        (depth_inverted, DEPTH_INVERTED),
        (vectors_jittered, MOTION_VECTORS_JITTERED),
        (vectors_at_output, MOTION_VECTORS_AT_OUTPUT),
        (colour.hdr, HIGH_DYNAMIC_RANGE),
    ] {
        if on {
            flags |= flag;
        }
    }
    flags
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Colour {
    pub hdr: bool,
    pub transfer: u32,
    pub luminance: [f32; 2],
}

impl Colour {
    const SDR: Colour = Colour { hdr: false, transfer: TRANSFER_SRGB, luminance: [0.0, 0.0] };
}

pub(crate) fn colour(format: DXGI_FORMAT, transfer: hdr::Transfer) -> Colour {
    match transfer {
        hdr::Transfer::Pq { min, max } if format == hdr::FORMAT => Colour { hdr: true, transfer: TRANSFER_PQ, luminance: [min, max] },
        _ if format == DXGI_FORMAT_R16G16B16A16_FLOAT => Colour { hdr: true, transfer: TRANSFER_SCRGB, luminance: [0.0, 80.0] },
        _ => Colour::SDR,
    }
}

fn colour_now(format: DXGI_FORMAT) -> Colour {
    colour(format, hdr::transfer(format))
}

pub(crate) struct Context {
    handle: ffx::Context,
    next: AtomicU64,
    format: DXGI_FORMAT,
    pub(crate) provider: ffx::Offered,
    pub(crate) memory: u64,
    in_present: Box<InPresent>,
}

struct InPresent {
    handle: ffx::Context,
    colour: Colour,
}

unsafe impl Send for Context {}
unsafe impl Sync for Context {}

impl Drop for Context {
    fn drop(&mut self) {
        let Some(api) = ffx::api() else { return };
        let result = unsafe { (api.destroy)(&mut self.handle, std::ptr::null()) };
        if result != OK {
            tracing::warn!(result, "FSR frame generation: the context could not be destroyed");
        }
    }
}

pub(crate) struct Frame<'a> {
    pub swap_chain: *mut c_void,
    pub depth: &'a ID3D12Resource,
    pub vectors: &'a ID3D12Resource,
    pub picture: &'a ID3D12Resource,
    pub output: &'a ID3D12Resource,
    pub size: [u32; 2],
    pub format: DXGI_FORMAT,
    pub render: [u32; 2],
    pub jitter: [f32; 2],
    pub vectors_scale: [f32; 2],
    pub planes: [f32; 2],
    pub fov: f32,
    pub frame_ms: f32,
    pub reset: bool,
    pub position: [f32; 3],
    pub up: [f32; 3],
    pub right: [f32; 3],
    pub forward: [f32; 3],
    pub hudless: Option<&'a ID3D12Resource>,
}

impl Context {
    pub(crate) fn make(size: [u32; 2], format: DXGI_FORMAT, render: [u32; 2], flags: u32, hudless: Option<DXGI_FORMAT>) -> Result<Context, String> {
        let api = ffx::api().ok_or("no FidelityFX runtime")?;
        let colour = colour_now(format);
        let flags = if colour.hdr { flags | HIGH_DYNAMIC_RANGE } else { flags & !HIGH_DYNAMIC_RANGE };
        let mut backend = ffx::backend().ok_or("no host device")?;
        let mut hudless_format = CreateHudlessFormat { header: Header::new(CREATE_HUDLESS_FORMAT), format: 0 };
        if let Some(own) = hudless.map(ffx::surface_format).filter(|&own| own != 0 && own != ffx::surface_format(format)) {
            hudless_format.format = own;
            backend.header.next = &mut hudless_format.header;
        }
        let mut version =
            CreateVersion { header: Header { kind: ffx::CREATE_FRAMEGENERATION_VERSION, next: &mut backend.header }, version: HEADERS_VERSION };
        let mut desc = CreateDesc {
            header: Header { kind: ffx::CREATE_FRAMEGENERATION, next: &mut version.header },
            flags,
            display: size,
            max_render: render,
            format: ffx::surface_format(format),
        };
        let mut handle: ffx::Context = std::ptr::null_mut();
        let result = unsafe { (api.create)(&mut handle, &mut desc.header, std::ptr::null()) };
        if result != OK || handle.is_null() {
            return Err(format!("the context could not be made (FidelityFX {result})"));
        }
        let provider = ffx::provider(&mut handle).unwrap_or_else(|| ffx::Offered { id: 0, name: "?".to_owned() });
        let mut usage = MemoryUsage::default();
        let mut query = MemoryQuery { header: Header::new(ffx::QUERY_FRAMEGENERATION_GPU_MEMORY_USAGE), usage: &mut usage };
        let memory = if unsafe { (api.query)(&mut handle, &mut query.header) } == OK { usage.total } else { 0 };
        if colour.hdr {
            tracing::info!(
                format = format.0,
                transfer = colour.transfer,
                luminance = ?colour.luminance,
                "FSR frame generation: the pictures are high dynamic range (transfer 1 PQ, 2 scRGB; luminances in nits)"
            );
        }
        let in_present = Box::new(InPresent { handle, colour });
        Ok(Context { handle, next: AtomicU64::new(0), format, provider, memory, in_present })
    }

    pub(crate) fn generate(&self, list: &ID3D12GraphicsCommandList, f: &Frame) -> Result<(), String> {
        let api = ffx::api().ok_or("no FidelityFX runtime")?;
        let frame = self.next.fetch_add(1, Relaxed);
        let rect = [0, 0, f.size[0] as i32, f.size[1] as i32];
        let mut handle = self.handle;
        let configure = Configure {
            header: Header::new(ffx::CONFIGURE_FRAMEGENERATION),
            swap_chain: f.swap_chain,
            present_callback: std::ptr::null(),
            present_callback_context: std::ptr::null_mut(),
            generation_callback: std::ptr::null(),
            generation_callback_context: std::ptr::null_mut(),
            enabled: true,
            allow_async: false,
            hudless: f.hudless.map_or(Resource::NONE, |t| ffx::resource(t, ffx::STATE_COMPUTE_READ)),
            flags: NO_SWAP_CHAIN,
            only_generated: false,
            rect,
            frame,
        };
        let result = unsafe { (api.configure)(&mut handle, &configure.header) };
        if result != OK {
            return Err(format!("configuring returned FidelityFX {result}"));
        }
        let prepare = Prepare {
            header: Header::new(ffx::DISPATCH_FRAMEGENERATION_PREPARE_V2),
            frame,
            flags: NO_SWAP_CHAIN,
            list: list.as_raw(),
            render: f.render,
            jitter: f.jitter,
            vectors_scale: f.vectors_scale.map(|v| if v == 0.0 { 1.0 } else { v }),
            frame_ms: f.frame_ms,
            reset: f.reset,
            near: f.planes[0],
            far: f.planes[1],
            fov: f.fov,
            meters: 0.0,
            depth: ffx::resource(f.depth, ffx::STATE_COMPUTE_READ),
            vectors: ffx::resource(f.vectors, ffx::STATE_COMPUTE_READ),
            position: f.position,
            up: f.up,
            right: f.right,
            forward: f.forward,
        };
        let result = unsafe { (api.dispatch)(&mut handle, &prepare.header) };
        if result != OK {
            return Err(format!("the preparation returned FidelityFX {result}"));
        }
        let mut outputs = [Resource::NONE; 4];
        outputs[0] = ffx::resource(f.output, ffx::STATE_UNORDERED_ACCESS);
        let colour = if f.format == self.format { self.in_present.colour } else { colour_now(f.format) };
        let generate = Generate {
            header: Header::new(ffx::DISPATCH_FRAMEGENERATION),
            list: list.as_raw(),
            picture: ffx::resource(f.picture, ffx::STATE_COMPUTE_READ),
            outputs,
            count: 1,
            reset: f.reset,
            transfer: colour.transfer,
            luminance: colour.luminance,
            rect,
            frame,
        };
        let result = unsafe { (api.dispatch)(&mut handle, &generate.header) };
        if result != OK {
            return Err(format!("the generation returned FidelityFX {result}"));
        }
        Ok(())
    }

    pub(crate) fn hand_over(&self, list: &ID3D12GraphicsCommandList, swap_chain: *mut c_void, f: &Handed) -> Result<(), String> {
        let api = ffx::api().ok_or("no FidelityFX runtime")?;
        let frame = self.next.fetch_add(1, Relaxed);
        let mut handle = self.handle;
        let configure = Configure {
            header: Header::new(ffx::CONFIGURE_FRAMEGENERATION),
            swap_chain,
            present_callback: std::ptr::null(),
            present_callback_context: std::ptr::null_mut(),
            generation_callback: generate_in_present as *const c_void,
            generation_callback_context: std::ptr::from_ref::<InPresent>(&*self.in_present).cast_mut().cast(),
            enabled: true,
            allow_async: false,
            hudless: f.hudless.map_or(Resource::NONE, |t| ffx::resource(t, ffx::STATE_COMPUTE_READ)),
            flags: 0,
            only_generated: false,
            rect: f.rect,
            frame,
        };
        let result = unsafe { (api.configure)(&mut handle, &configure.header) };
        if result != OK {
            return Err(format!("configuring returned FidelityFX {result}"));
        }
        let prepare = Prepare {
            header: Header::new(ffx::DISPATCH_FRAMEGENERATION_PREPARE_V2),
            frame,
            flags: 0,
            list: list.as_raw(),
            render: f.render,
            jitter: f.jitter,
            vectors_scale: f.vectors_scale.map(|v| if v == 0.0 { 1.0 } else { v }),
            frame_ms: f.frame_ms,
            reset: f.reset,
            near: f.planes[0],
            far: f.planes[1],
            fov: f.fov,
            meters: 0.0,
            depth: ffx::resource(f.depth, ffx::STATE_COMPUTE_READ),
            vectors: ffx::resource(f.vectors, ffx::STATE_COMPUTE_READ),
            position: f.position,
            up: f.up,
            right: f.right,
            forward: f.forward,
        };
        let result = unsafe { (api.dispatch)(&mut handle, &prepare.header) };
        if result != OK {
            return Err(format!("the preparation returned FidelityFX {result}"));
        }
        Ok(())
    }

    pub(crate) fn hand_nothing(&self, swap_chain: *mut c_void) -> Result<(), String> {
        let api = ffx::api().ok_or("no FidelityFX runtime")?;
        let mut handle = self.handle;
        let configure = Configure {
            header: Header::new(ffx::CONFIGURE_FRAMEGENERATION),
            swap_chain,
            present_callback: std::ptr::null(),
            present_callback_context: std::ptr::null_mut(),
            generation_callback: std::ptr::null(),
            generation_callback_context: std::ptr::null_mut(),
            enabled: false,
            allow_async: false,
            hudless: Resource::NONE,
            flags: 0,
            only_generated: false,
            rect: [0; 4],
            frame: self.next.load(Relaxed),
        };
        let result = unsafe { (api.configure)(&mut handle, &configure.header) };
        if result != OK {
            return Err(format!("configuring off returned FidelityFX {result}"));
        }
        Ok(())
    }
}

pub(crate) struct Handed<'a> {
    pub depth: &'a ID3D12Resource,
    pub vectors: &'a ID3D12Resource,
    pub render: [u32; 2],
    pub jitter: [f32; 2],
    pub vectors_scale: [f32; 2],
    pub planes: [f32; 2],
    pub fov: f32,
    pub frame_ms: f32,
    pub reset: bool,
    pub position: [f32; 3],
    pub up: [f32; 3],
    pub right: [f32; 3],
    pub forward: [f32; 3],
    pub rect: [i32; 4],
    pub hudless: Option<&'a ID3D12Resource>,
}

unsafe extern "C" fn generate_in_present(params: *mut Generate, context: *mut c_void) -> u32 {
    let Some(api) = ffx::api() else { return ffx::ERROR };
    if params.is_null() || context.is_null() {
        return ffx::PARAMETER;
    }
    let own = unsafe { &*context.cast::<InPresent>() };
    let params = unsafe { &mut *params };
    (params.transfer, params.luminance) = colour_in_present(own.colour, (params.transfer, params.luminance));
    let mut handle = own.handle;
    unsafe { (api.dispatch)(&mut handle, &params.header) }
}

fn colour_in_present(colour: Colour, filled: (u32, [f32; 2])) -> (u32, [f32; 2]) {
    if colour.hdr { (colour.transfer, colour.luminance) } else { filled }
}
