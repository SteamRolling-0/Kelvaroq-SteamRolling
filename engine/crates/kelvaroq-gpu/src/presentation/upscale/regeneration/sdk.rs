// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Frame, ffx};
use ffx::{Header, Resource};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

const EFFECT: u64 = 0x0005_0000;
const VERSION: u32 = (1 << 22) | (2 << 12) | 1;
const DIRECT: u32 = (1 << 1) | (1 << 2);
const RESET: u32 = 1;
const LINEAR_ALBEDO: u32 = 2;

#[repr(C)]
struct Create {
    header: Header,
    version: u32,
    size: [u32; 2],
    signals: u32,
    checkerboard: u32,
    flags: u32,
}

#[repr(C)]
struct Signal {
    header: Header,
    input: Resource,
    output: Resource,
    origin: u32,
}

#[repr(C)]
struct Dispatch {
    header: Header,
    list: *mut c_void,
    depth: Resource,
    motion: Resource,
    normals: Resource,
    specular: Resource,
    diffuse: Resource,
    scale: [f32; 3],
    jitter: [f32; 2],
    camera_delta: [f32; 3],
    view: [[f32; 4]; 4],
    projection: [[f32; 4]; 4],
    bounds: [f32; 2],
    size: [u32; 2],
    frame: u32,
    flags: u32,
}

const _: () = {
    assert!(size_of::<Create>() == 40);
    assert!(size_of::<Signal>() == 120);
    assert!(std::mem::offset_of!(Dispatch, scale) == 264);
    assert!(std::mem::offset_of!(Dispatch, view) == 296);
    assert!(size_of::<Dispatch>() == 448);
};

fn pinned() -> bool {
    use std::path::PathBuf;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    const LOADER: &str = "amd_fidelityfx_loader_dx12.dll";
    const EFFECT_DLL: &str = "amd_fidelityfx_denoiser_dx12.dll";
    fn loaded(name: &str) -> Option<PathBuf> {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut path = [0u16; 32768];
        let module = unsafe { GetModuleHandleW(name.as_ptr()) };
        if module.is_null() {
            return None;
        }
        let n =
            unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) } as usize;
        if n == 0 || n >= path.len() {
            return None;
        }
        String::from_utf16(&path[..n]).ok().map(PathBuf::from)
    }
    let Some(loader) = loaded(LOADER) else {
        return false;
    };
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let beside = exe.with_file_name(EFFECT_DLL);
    let dll = loader.with_file_name(EFFECT_DLL);
    if beside != dll && beside.exists() || loaded(EFFECT_DLL).is_some_and(|p| p != dll) {
        return false;
    }
    [
        (
            loader,
            39184,
            "caad22187ba608284ec912135202ae15506be944ad2e3c1689ad944631c417c7",
        ),
        (
            dll,
            8993552,
            "ebdd36fafd6f01aa98a5321306bffbc89d7c68d7c90abda542a88f86dc5fb0dc",
        ),
    ]
    .into_iter()
    .all(|(path, size, hash)| {
        path.metadata().is_ok_and(|m| m.len() == size)
            && std::fs::read(path).is_ok_and(|b| blake3::hash(&b).to_hex().as_str() == hash)
    })
}

pub(super) fn provider() -> Option<String> {
    if !pinned() {
        return None;
    }
    let chosen = ffx::selection(EFFECT)?;
    let version = chosen.number()?;
    (version[0] == 1 && version >= [1, 2, 1]).then(|| chosen.label())
}

pub(super) struct Model {
    api: &'static ffx::Api,
    handle: std::sync::Mutex<ffx::Context>,
}

unsafe impl Send for Model {}
unsafe impl Sync for Model {}

impl Drop for Model {
    fn drop(&mut self) {
        let handle = self.handle.get_mut().unwrap_or_else(|e| e.into_inner());
        unsafe {
            (self.api.destroy)(handle, null());
        }
    }
}

impl Model {
    pub(super) fn new(size: [u32; 2]) -> Result<Self, String> {
        let api = ffx::api().ok_or("no runtime")?;
        let mut backend = ffx::backend().ok_or("no device")?;
        let mut desc = Create {
            header: Header {
                kind: EFFECT | 1,
                next: &mut backend.header,
            },
            version: VERSION,
            size,
            signals: DIRECT,
            checkerboard: 0,
            flags: 0,
        };
        let mut handle = null_mut();
        let rc = unsafe { (api.create)(&mut handle, &mut desc.header, null()) };
        if rc != ffx::OK || handle.is_null() {
            return Err(format!("denoiser creation refused ({rc})"));
        }
        Ok(Self {
            api,
            handle: std::sync::Mutex::new(handle),
        })
    }

    pub(super) fn record(&self, header: &Header) -> u32 {
        let mut handle = self.handle.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { (self.api.dispatch)(&mut *handle, header) }
    }
}

pub(super) struct Signals<'a> {
    pub guides: &'a [ID3D12Resource; 3],
    pub depth: &'a ID3D12Resource,
    pub motion: &'a ID3D12Resource,
    pub noisy: &'a [ID3D12Resource; 2],
    pub clean: &'a [ID3D12Resource; 2],
}

pub(super) fn evaluate(
    list: *mut c_void,
    data: Signals<'_>,
    now: &Frame,
    previous: Option<&Frame>,
    dispatch: impl FnOnce(&Header) -> u32,
) -> u32 {
    let read = |r| ffx::resource(r, ffx::STATE_COMPUTE_READ);
    let signal = |kind, i: usize| Signal {
        header: Header::new(kind),
        input: read(&data.noisy[i]),
        output: ffx::resource(&data.clean[i], ffx::STATE_UNORDERED_ACCESS),
        origin: 0,
    };
    let mut diffuse = signal(EFFECT | 0x44, 0);
    let mut specular = signal(EFFECT | 0x45, 1);
    diffuse.header.next = &mut specular.header;
    let old = previous.unwrap_or(now);
    let d = Dispatch {
        header: Header {
            kind: EFFECT | 0x41,
            next: &mut diffuse.header,
        },
        list,
        depth: read(data.depth),
        motion: read(data.motion),
        normals: read(&data.guides[2]),
        specular: read(&data.guides[1]),
        diffuse: read(&data.guides[0]),
        scale: [1.0; 3],
        jitter: now.jitter,
        camera_delta: std::array::from_fn(|i| old.position[i] - now.position[i]),
        view: now.matrices.world_to_view,
        projection: now.matrices.view_to_clip,
        bounds: now.bounds,
        size: now.size,
        frame: now.index as u32,
        flags: LINEAR_ALBEDO | if previous.is_none() { RESET } else { 0 },
    };
    dispatch(&d.header)
}

#[cfg(test)]
pub(super) fn simulated(header: &Header, reset: bool) -> u32 {
    unsafe {
        let d = &*std::ptr::from_ref(header).cast::<Dispatch>();
        assert_eq!(d.header.kind, 0x50041);
        assert_eq!(d.flags, 2 | u32::from(reset));
        assert_eq!(d.scale, [1.0; 3]);
        assert!(!d.list.is_null());
        assert_eq!(d.depth.description.format, 28);
        assert_eq!(d.motion.description.format, 4);
        let mut link = d.header.next;
        for kind in [0x50044, 0x50045] {
            assert!(!link.is_null());
            let s = &*link.cast::<Signal>();
            assert_eq!(s.header.kind, kind);
            assert_eq!(s.input.state, ffx::STATE_COMPUTE_READ);
            assert_eq!(s.output.state, ffx::STATE_UNORDERED_ACCESS);
            assert_ne!(s.input.resource, s.output.resource);
            link = s.header.next;
        }
        assert!(link.is_null());
    }
    ffx::OK
}
