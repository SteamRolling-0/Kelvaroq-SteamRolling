// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(dead_code)]

use std::ffi::{c_char, c_void};

use windows::core::GUID;

pub(super) const SDK_VERSION: u64 = (2 << 48) | (14 << 32) | (16 << 16) | 0xfedc;

pub(super) const OK: i32 = 0;
pub(super) const WARN_OUT_OF_VRAM: i32 = 39;

pub(super) const FEATURE_REFLEX: u32 = 3;
pub(super) const FEATURE_PCL: u32 = 4;
pub(super) const FEATURE_DLSS_G: u32 = 1000;

pub(super) const BUFFER_DEPTH: u32 = 0;
pub(super) const BUFFER_MOTION_VECTORS: u32 = 1;
pub(super) const BUFFER_HUDLESS: u32 = 2;
pub(super) const BUFFER_BACKBUFFER: u32 = 53;

pub(super) const VALID_UNTIL_PRESENT: u32 = 1;

pub(super) const RESOURCE_TEXTURE: c_char = 0;

pub(super) const FALSE: c_char = 0;
pub(super) const TRUE: c_char = 1;
pub(super) const NOT_GIVEN: c_char = 2;

pub(super) const KEEP_NO_LIST_STATE: u64 = 1 << 0;
pub(super) const NO_DEBUG_TEXT: u64 = 1 << 1;
pub(super) const MANUAL_HOOKING: u64 = 1 << 2;
pub(super) const FACTORY_PROXY: u64 = 1 << 5;
pub(super) const TAGS_BY_FRAME: u64 = 1 << 7;

pub(super) const LOG_OFF: u32 = 0;
pub(super) const LOG_DEFAULT: u32 = 1;
pub(super) const LOG_VERBOSE: u32 = 2;
pub(super) const LOG_WARN: u32 = 1;
pub(super) const LOG_ERROR: u32 = 2;

pub(super) const ENGINE_CUSTOM: u32 = 0;
pub(super) const RENDER_API_D3D12: u32 = 1;

pub(super) const NEEDS_VSYNC_OFF: u32 = 1 << 3;
pub(super) const NEEDS_HARDWARE_SCHEDULING: u32 = 1 << 4;

pub(super) const DLSSG_OFF: u32 = 0;
pub(super) const DLSSG_ON: u32 = 1;

pub(super) const DLSSG_KEEP_WHEN_OFF: u32 = 1 << 3;

pub(super) const MARKER_SIMULATION_START: u32 = 0;
pub(super) const MARKER_SIMULATION_END: u32 = 1;
pub(super) const MARKER_SUBMIT_START: u32 = 2;
pub(super) const MARKER_SUBMIT_END: u32 = 3;
pub(super) const MARKER_PRESENT_START: u32 = 4;
pub(super) const MARKER_PRESENT_END: u32 = 5;

const PREFERENCES: GUID = GUID::from_u128(0x1ca10965_bf8e_432b_8da1_6716d879fb14);
const RESOURCE: GUID = GUID::from_u128(0x3a9d70cf_2418_4b72_8391_13f8721c7261);
const RESOURCE_TAG: GUID = GUID::from_u128(0x4c6a5aad_b445_496c_87ff_1af3845be653);
const CONSTANTS: GUID = GUID::from_u128(0xdcd35ad7_4e4a_4bad_a90c_e0c49eb23afe);
const VIEWPORT: GUID = GUID::from_u128(0x171b6435_9b3c_4fc8_9994_fbe52569aaa4);
const FEATURE_REQUIREMENTS: GUID = GUID::from_u128(0x66714097_ac6d_4bc6_8915_1e0f55a6b61f);
const FEATURE_VERSION: GUID = GUID::from_u128(0x6d5b51f0_076b_486d_9995_5a561043f5c1);
const ADAPTER_INFO: GUID = GUID::from_u128(0x0677315f_a746_4492_9f42_cb6142c9c3d4);
const DLSSG_OPTIONS: GUID = GUID::from_u128(0xfac5f1cb_2dfd_4f36_a1e6_3a9e865256c5);
const DLSSG_STATE: GUID = GUID::from_u128(0xcc8ac8e1_a179_44f5_97fa_e74112f9bc61);
const REFLEX_OPTIONS: GUID = GUID::from_u128(0xf03af81a_6d0b_4902_a651_c4965e215434);
const REFLEX_REPORT: GUID = GUID::from_u128(0x0d569b37_a1c8_4453_be4d_40f4de57952b);
const REFLEX_REPORT_2: GUID = GUID::from_u128(0x68bb0632_5e1c_402b_899d_b49f633c56c2);
const REFLEX_STATE: GUID = GUID::from_u128(0xf0bb5985_daf9_4728_b2fd_ae80a2bd7989);

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Head {
    pub next: *mut Head,
    pub kind: GUID,
    pub version: usize,
}

impl Head {
    const fn of(kind: GUID, version: usize) -> Head {
        Head { next: std::ptr::null_mut(), kind, version }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Version {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.build)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Extent {
    pub top: u32,
    pub left: u32,
    pub width: u32,
    pub height: u32,
}

pub(super) type LogCallback = unsafe extern "C" fn(kind: u32, message: *const c_char);

pub(super) type ErrorCallback = unsafe extern "C" fn(error: *const i32);

#[repr(C)]
pub(super) struct Preferences {
    pub head: Head,
    pub show_console: bool,
    pub log_level: u32,
    pub plugin_paths: *const *const u16,
    pub plugin_path_count: u32,
    pub log_path: *const u16,
    pub allocate: *const c_void,
    pub release: *const c_void,
    pub log: Option<LogCallback>,
    pub flags: u64,
    pub features: *const u32,
    pub feature_count: u32,
    pub application_id: u32,
    pub engine: u32,
    pub engine_version: *const c_char,
    pub project_id: *const c_char,
    pub render_api: u32,
}

impl Preferences {
    pub(super) fn new() -> Preferences {
        Preferences {
            head: Head::of(PREFERENCES, 1),
            show_console: false,
            log_level: LOG_OFF,
            plugin_paths: std::ptr::null(),
            plugin_path_count: 0,
            log_path: std::ptr::null(),
            allocate: std::ptr::null(),
            release: std::ptr::null(),
            log: None,
            flags: 0,
            features: std::ptr::null(),
            feature_count: 0,
            application_id: 0,
            engine: ENGINE_CUSTOM,
            engine_version: std::ptr::null(),
            project_id: std::ptr::null(),
            render_api: RENDER_API_D3D12,
        }
    }
}

#[repr(C)]
pub(super) struct Resource {
    pub head: Head,
    pub kind: c_char,
    pub native: *mut c_void,
    pub memory: *mut c_void,
    pub view: *mut c_void,
    pub state: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub mips: u32,
    pub layers: u32,
    pub address: u64,
    pub flags: u32,
    pub usage: u32,
    pub internal_flags: u16,
    pub reserved: u16,
}

impl Resource {
    pub(super) fn texture(native: *mut c_void, state: u32) -> Resource {
        Resource {
            head: Head::of(RESOURCE, 1),
            kind: RESOURCE_TEXTURE,
            native,
            memory: std::ptr::null_mut(),
            view: std::ptr::null_mut(),
            state,
            width: 0,
            height: 0,
            format: 0,
            mips: 0,
            layers: 0,
            address: 0,
            flags: 0,
            usage: 0,
            internal_flags: 0,
            reserved: 0,
        }
    }
}

#[repr(C)]
pub(super) struct ResourceTag {
    pub head: Head,
    pub resource: *mut Resource,
    pub buffer: u32,
    pub lifecycle: u32,
    pub extent: Extent,
}

impl ResourceTag {
    pub(super) fn new(resource: *mut Resource, buffer: u32, extent: Extent) -> ResourceTag {
        ResourceTag { head: Head::of(RESOURCE_TAG, 1), resource, buffer, lifecycle: VALID_UNTIL_PRESENT, extent }
    }
}

#[repr(C)]
pub(super) struct Constants {
    pub head: Head,
    pub view_to_clip: [[f32; 4]; 4],
    pub clip_to_view: [[f32; 4]; 4],
    pub clip_to_lens_clip: [[f32; 4]; 4],
    pub clip_to_earlier_clip: [[f32; 4]; 4],
    pub earlier_clip_to_clip: [[f32; 4]; 4],
    pub jitter: [f32; 2],
    pub vectors_scale: [f32; 2],
    pub pinhole_offset: [f32; 2],
    pub position: [f32; 3],
    pub up: [f32; 3],
    pub right: [f32; 3],
    pub forward: [f32; 3],
    pub near: f32,
    pub far: f32,
    pub fov: f32,
    pub aspect: f32,
    pub vectors_invalid_value: f32,
    pub depth_inverted: c_char,
    pub camera_motion_included: c_char,
    pub vectors_3d: c_char,
    pub reset: c_char,
    pub orthographic: c_char,
    pub vectors_dilated: c_char,
    pub vectors_jittered: c_char,
    pub least_depth_separation: f32,
}

impl Constants {
    pub(super) fn new() -> Constants {
        const IDENTITY: [[f32; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
        Constants {
            head: Head::of(CONSTANTS, 2),
            view_to_clip: IDENTITY,
            clip_to_view: IDENTITY,
            clip_to_lens_clip: IDENTITY,
            clip_to_earlier_clip: IDENTITY,
            earlier_clip_to_clip: IDENTITY,
            jitter: [0.0; 2],
            vectors_scale: [1.0; 2],
            pinhole_offset: [0.0; 2],
            position: [0.0; 3],
            up: [0.0, 1.0, 0.0],
            right: [1.0, 0.0, 0.0],
            forward: [0.0, 0.0, 1.0],
            near: 0.1,
            far: 1000.0,
            fov: 1.0,
            aspect: 1.0,
            vectors_invalid_value: 0.0,
            depth_inverted: FALSE,
            camera_motion_included: TRUE,
            vectors_3d: FALSE,
            reset: FALSE,
            orthographic: FALSE,
            vectors_dilated: FALSE,
            vectors_jittered: FALSE,
            least_depth_separation: 40.0,
        }
    }
}

#[repr(C)]
pub(super) struct Viewport {
    pub head: Head,
    pub value: u32,
}

impl Viewport {
    pub(super) const fn new(value: u32) -> Viewport {
        Viewport { head: Head::of(VIEWPORT, 1), value }
    }
}

#[repr(C)]
pub(super) struct FeatureRequirements {
    pub head: Head,
    pub flags: u32,
    pub most_cpu_threads: u32,
    pub most_viewports: u32,
    pub required_tag_count: u32,
    pub required_tags: *const u32,
    pub os_detected: Version,
    pub os_required: Version,
    pub driver_detected: Version,
    pub driver_required: Version,
    pub vk_compute_queues: u32,
    pub vk_graphics_queues: u32,
    pub vk_device_extension_count: u32,
    pub vk_device_extensions: *const *const c_char,
    pub vk_instance_extension_count: u32,
    pub vk_instance_extensions: *const *const c_char,
    pub vk_features12_count: u32,
    pub vk_features12: *const *const c_char,
    pub vk_features13_count: u32,
    pub vk_features13: *const *const c_char,
    pub vk_optical_flow_queues: u32,
}

impl FeatureRequirements {
    pub(super) fn new() -> FeatureRequirements {
        FeatureRequirements {
            head: Head::of(FEATURE_REQUIREMENTS, 2),
            flags: 0,
            most_cpu_threads: 0,
            most_viewports: 0,
            required_tag_count: 0,
            required_tags: std::ptr::null(),
            os_detected: Version::default(),
            os_required: Version::default(),
            driver_detected: Version::default(),
            driver_required: Version::default(),
            vk_compute_queues: 0,
            vk_graphics_queues: 0,
            vk_device_extension_count: 0,
            vk_device_extensions: std::ptr::null(),
            vk_instance_extension_count: 0,
            vk_instance_extensions: std::ptr::null(),
            vk_features12_count: 0,
            vk_features12: std::ptr::null(),
            vk_features13_count: 0,
            vk_features13: std::ptr::null(),
            vk_optical_flow_queues: 0,
        }
    }
}

#[repr(C)]
pub(super) struct FeatureVersion {
    pub head: Head,
    pub streamline: Version,
    pub ngx: Version,
}

impl FeatureVersion {
    pub(super) fn new() -> FeatureVersion {
        FeatureVersion { head: Head::of(FEATURE_VERSION, 1), streamline: Version::default(), ngx: Version::default() }
    }
}

#[repr(C)]
pub(super) struct AdapterInfo {
    pub head: Head,
    pub luid: *mut u8,
    pub luid_size: u32,
    pub vk_physical_device: *mut c_void,
}

impl AdapterInfo {
    pub(super) fn new(luid: *mut u8, luid_size: u32) -> AdapterInfo {
        AdapterInfo { head: Head::of(ADAPTER_INFO, 1), luid, luid_size, vk_physical_device: std::ptr::null_mut() }
    }
}

#[repr(C)]
pub(super) struct DlssgOptions {
    pub head: Head,
    pub mode: u32,
    pub generated: u32,
    pub flags: u32,
    pub dynamic_width: u32,
    pub dynamic_height: u32,
    pub back_buffers: u32,
    pub vectors_depth_width: u32,
    pub vectors_depth_height: u32,
    pub color_width: u32,
    pub color_height: u32,
    pub color_format: u32,
    pub vectors_format: u32,
    pub depth_format: u32,
    pub hudless_format: u32,
    pub ui_format: u32,
    pub on_error: Option<ErrorCallback>,
    pub reserved15: c_char,
    pub queue_parallelism: u32,
    pub ui_recomposition: c_char,
    pub dynamic_target_rate: f32,
}

impl DlssgOptions {
    pub(super) fn new(mode: u32) -> DlssgOptions {
        DlssgOptions {
            head: Head::of(DLSSG_OPTIONS, 5),
            mode,
            generated: 1,
            flags: 0,
            dynamic_width: 0,
            dynamic_height: 0,
            back_buffers: 0,
            vectors_depth_width: 0,
            vectors_depth_height: 0,
            color_width: 0,
            color_height: 0,
            color_format: 0,
            vectors_format: 0,
            depth_format: 0,
            hudless_format: 0,
            ui_format: 0,
            on_error: None,
            reserved15: NOT_GIVEN,
            queue_parallelism: 0,
            ui_recomposition: FALSE,
            dynamic_target_rate: 0.0,
        }
    }
}

#[repr(C)]
pub(super) struct DlssgState {
    pub head: Head,
    pub estimated_vram: u64,
    pub status: u32,
    pub least_width_or_height: u32,
    pub presented: u32,
    pub most_generated: u32,
    pub reserved4: c_char,
    pub vsync_available: c_char,
    pub inputs_fence: *mut c_void,
    pub inputs_fence_value: u64,
    pub dynamic_available: c_char,
}

impl DlssgState {
    pub(super) fn new() -> DlssgState {
        DlssgState {
            head: Head::of(DLSSG_STATE, 4),
            estimated_vram: 0,
            status: 0,
            least_width_or_height: 0,
            presented: 0,
            most_generated: 0,
            reserved4: FALSE,
            vsync_available: FALSE,
            inputs_fence: std::ptr::null_mut(),
            inputs_fence_value: 0,
            dynamic_available: FALSE,
        }
    }
}

#[repr(C)]
pub(super) struct ReflexOptions {
    pub head: Head,
    pub mode: u32,
    pub frame_limit_us: u32,
    pub use_markers: bool,
    pub virtual_key: u16,
    pub thread: u32,
}

impl ReflexOptions {
    pub(super) fn new(mode: u32) -> ReflexOptions {
        ReflexOptions { head: Head::of(REFLEX_OPTIONS, 1), mode, frame_limit_us: 0, use_markers: true, virtual_key: 0, thread: 0 }
    }
}

pub(super) const REFLEX_REPORTS: usize = 64;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct ReflexReport {
    pub head: Head,
    pub frame: u64,
    pub input_sample: u64,
    pub simulation_start: u64,
    pub simulation_end: u64,
    pub submit_start: u64,
    pub submit_end: u64,
    pub present_start: u64,
    pub present_end: u64,
    pub driver_start: u64,
    pub driver_end: u64,
    pub queue_start: u64,
    pub queue_end: u64,
    pub gpu_start: u64,
    pub gpu_end: u64,
    pub gpu_active_us: u32,
    pub gpu_frame_us: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct ReflexReport2 {
    pub head: Head,
    pub camera_made: u64,
    pub cross_adapter_copy_us: u32,
}

#[repr(C)]
pub(super) struct ReflexState {
    pub head: Head,
    pub low_latency_available: bool,
    pub latency_report_available: bool,
    pub stats_window_message: u32,
    pub reports: [ReflexReport; REFLEX_REPORTS],
    pub flash_indicator_driver_controlled: bool,
    pub reports2: [ReflexReport2; REFLEX_REPORTS],
}

impl ReflexState {
    pub(super) fn new() -> Box<ReflexState> {
        let report = ReflexReport {
            head: Head::of(REFLEX_REPORT, 1),
            frame: 0,
            input_sample: 0,
            simulation_start: 0,
            simulation_end: 0,
            submit_start: 0,
            submit_end: 0,
            present_start: 0,
            present_end: 0,
            driver_start: 0,
            driver_end: 0,
            queue_start: 0,
            queue_end: 0,
            gpu_start: 0,
            gpu_end: 0,
            gpu_active_us: 0,
            gpu_frame_us: 0,
        };
        let report2 = ReflexReport2 { head: Head::of(REFLEX_REPORT_2, 1), camera_made: 0, cross_adapter_copy_us: 0 };
        Box::new(ReflexState {
            head: Head::of(REFLEX_STATE, 2),
            low_latency_available: false,
            latency_report_available: false,
            stats_window_message: 0,
            reports: [report; REFLEX_REPORTS],
            flash_indicator_driver_controlled: false,
            reports2: [report2; REFLEX_REPORTS],
        })
    }
}

#[repr(C)]
pub(super) struct FrameToken {
    _opaque: [u8; 0],
}

pub(super) type Init = unsafe extern "C" fn(*const Preferences, u64) -> i32;
pub(super) type IsFeatureSupported = unsafe extern "C" fn(u32, *const AdapterInfo) -> i32;
pub(super) type GetFeatureRequirements = unsafe extern "C" fn(u32, *mut FeatureRequirements) -> i32;
pub(super) type GetFeatureVersion = unsafe extern "C" fn(u32, *mut FeatureVersion) -> i32;
pub(super) type SetTagForFrame =
    unsafe extern "C" fn(*const FrameToken, *const Viewport, *const ResourceTag, u32, *mut c_void) -> i32;
pub(super) type SetConstants = unsafe extern "C" fn(*const Constants, *const FrameToken, *const Viewport) -> i32;
pub(super) type UpgradeInterface = unsafe extern "C" fn(*mut *mut c_void) -> i32;
pub(super) type GetNativeInterface = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> i32;
pub(super) type GetFeatureFunction = unsafe extern "C" fn(u32, *const c_char, *mut *mut c_void) -> i32;
pub(super) type GetNewFrameToken = unsafe extern "C" fn(*mut *mut FrameToken, *const u32) -> i32;
pub(super) type SetD3DDevice = unsafe extern "C" fn(*mut c_void) -> i32;

pub(super) type DlssgSetOptions = unsafe extern "C" fn(*const Viewport, *const DlssgOptions) -> i32;
pub(super) type DlssgGetState = unsafe extern "C" fn(*const Viewport, *mut DlssgState, *const DlssgOptions) -> i32;
pub(super) type ReflexSetOptions = unsafe extern "C" fn(*const ReflexOptions) -> i32;
pub(super) type ReflexSleep = unsafe extern "C" fn(*const FrameToken) -> i32;
pub(super) type ReflexGetState = unsafe extern "C" fn(*mut ReflexState) -> i32;
pub(super) type PclSetMarker = unsafe extern "C" fn(u32, *const FrameToken) -> i32;

pub(super) fn result_name(result: i32) -> &'static str {
    const NAMES: [&str; 40] = [
        "eOk",
        "eErrorIO",
        "eErrorDriverOutOfDate",
        "eErrorOSOutOfDate",
        "eErrorOSDisabledHWS",
        "eErrorDeviceNotCreated",
        "eErrorNoSupportedAdapterFound",
        "eErrorAdapterNotSupported",
        "eErrorNoPlugins",
        "eErrorVulkanAPI",
        "eErrorDXGIAPI",
        "eErrorD3DAPI",
        "eErrorNRDAPI",
        "eErrorNVAPI",
        "eErrorReflexAPI",
        "eErrorNGXFailed",
        "eErrorJSONParsing",
        "eErrorMissingProxy",
        "eErrorMissingResourceState",
        "eErrorInvalidIntegration",
        "eErrorMissingInputParameter",
        "eErrorNotInitialized",
        "eErrorComputeFailed",
        "eErrorInitNotCalled",
        "eErrorExceptionHandler",
        "eErrorInvalidParameter",
        "eErrorMissingConstants",
        "eErrorDuplicatedConstants",
        "eErrorMissingOrInvalidAPI",
        "eErrorCommonConstantsMissing",
        "eErrorUnsupportedInterface",
        "eErrorFeatureMissing",
        "eErrorFeatureNotSupported",
        "eErrorFeatureMissingHooks",
        "eErrorFeatureFailedToLoad",
        "eErrorFeatureWrongPriority",
        "eErrorFeatureMissingDependency",
        "eErrorFeatureManagerInvalidState",
        "eErrorInvalidState",
        "eWarnOutOfVRAM",
    ];
    usize::try_from(result).ok().and_then(|i| NAMES.get(i)).copied().unwrap_or("an unknown result")
}

pub(super) fn dlssg_status_words(status: u32) -> String {
    const WORDS: [&str; 6] = [
        "the swap chain's buffers are too small",
        "Reflex is not seen at run time",
        "the swap chain's HDR format is not taken",
        "the frame's constants are not valid",
        "GetCurrentBackBufferIndex was not called on the swap chain",
        "reserved bit 5",
    ];
    let said: Vec<&str> = WORDS.iter().enumerate().filter(|(bit, _)| status & (1 << bit) != 0).map(|(_, w)| *w).collect();
    if said.is_empty() { format!("status {status:#x}") } else { said.join("; ") }
}

const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<Head>() == 32);
    assert!(offset_of!(Head, kind) == 8);
    assert!(offset_of!(Head, version) == 24);

    assert!(offset_of!(Preferences, show_console) == 32);
    assert!(offset_of!(Preferences, log_level) == 36);
    assert!(offset_of!(Preferences, plugin_paths) == 40);
    assert!(offset_of!(Preferences, plugin_path_count) == 48);
    assert!(offset_of!(Preferences, log_path) == 56);
    assert!(offset_of!(Preferences, log) == 80);
    assert!(offset_of!(Preferences, flags) == 88);
    assert!(offset_of!(Preferences, features) == 96);
    assert!(offset_of!(Preferences, feature_count) == 104);
    assert!(offset_of!(Preferences, application_id) == 108);
    assert!(offset_of!(Preferences, engine) == 112);
    assert!(offset_of!(Preferences, engine_version) == 120);
    assert!(offset_of!(Preferences, project_id) == 128);
    assert!(offset_of!(Preferences, render_api) == 136);
    assert!(size_of::<Preferences>() == 144);

    assert!(offset_of!(Resource, kind) == 32);
    assert!(offset_of!(Resource, native) == 40);
    assert!(offset_of!(Resource, state) == 64);
    assert!(offset_of!(Resource, address) == 88);
    assert!(offset_of!(Resource, flags) == 96);
    assert!(offset_of!(Resource, internal_flags) == 104);
    assert!(size_of::<Resource>() == 112);

    assert!(offset_of!(ResourceTag, resource) == 32);
    assert!(offset_of!(ResourceTag, buffer) == 40);
    assert!(offset_of!(ResourceTag, lifecycle) == 44);
    assert!(offset_of!(ResourceTag, extent) == 48);
    assert!(size_of::<ResourceTag>() == 64);

    assert!(offset_of!(Constants, view_to_clip) == 32);
    assert!(offset_of!(Constants, earlier_clip_to_clip) == 288);
    assert!(offset_of!(Constants, jitter) == 352);
    assert!(offset_of!(Constants, vectors_scale) == 360);
    assert!(offset_of!(Constants, pinhole_offset) == 368);
    assert!(offset_of!(Constants, position) == 376);
    assert!(offset_of!(Constants, up) == 388);
    assert!(offset_of!(Constants, right) == 400);
    assert!(offset_of!(Constants, forward) == 412);
    assert!(offset_of!(Constants, near) == 424);
    assert!(offset_of!(Constants, far) == 428);
    assert!(offset_of!(Constants, fov) == 432);
    assert!(offset_of!(Constants, aspect) == 436);
    assert!(offset_of!(Constants, vectors_invalid_value) == 440);
    assert!(offset_of!(Constants, depth_inverted) == 444);
    assert!(offset_of!(Constants, vectors_jittered) == 450);
    assert!(offset_of!(Constants, least_depth_separation) == 452);
    assert!(size_of::<Constants>() == 456);

    assert!(offset_of!(Viewport, value) == 32);
    assert!(size_of::<Viewport>() == 40);

    assert!(offset_of!(FeatureRequirements, required_tags) == 48);
    assert!(offset_of!(FeatureRequirements, os_detected) == 56);
    assert!(offset_of!(FeatureRequirements, driver_required) == 92);
    assert!(offset_of!(FeatureRequirements, vk_compute_queues) == 104);
    assert!(offset_of!(FeatureRequirements, vk_device_extensions) == 120);
    assert!(offset_of!(FeatureRequirements, vk_optical_flow_queues) == 176);
    assert!(size_of::<FeatureRequirements>() == 184);

    assert!(offset_of!(FeatureVersion, streamline) == 32);
    assert!(offset_of!(FeatureVersion, ngx) == 44);
    assert!(size_of::<FeatureVersion>() == 56);

    assert!(offset_of!(AdapterInfo, luid) == 32);
    assert!(offset_of!(AdapterInfo, luid_size) == 40);
    assert!(offset_of!(AdapterInfo, vk_physical_device) == 48);
    assert!(size_of::<AdapterInfo>() == 56);

    assert!(offset_of!(DlssgOptions, mode) == 32);
    assert!(offset_of!(DlssgOptions, generated) == 36);
    assert!(offset_of!(DlssgOptions, flags) == 40);
    assert!(offset_of!(DlssgOptions, back_buffers) == 52);
    assert!(offset_of!(DlssgOptions, color_width) == 64);
    assert!(offset_of!(DlssgOptions, ui_format) == 88);
    assert!(offset_of!(DlssgOptions, on_error) == 96);
    assert!(offset_of!(DlssgOptions, reserved15) == 104);
    assert!(offset_of!(DlssgOptions, queue_parallelism) == 108);
    assert!(offset_of!(DlssgOptions, ui_recomposition) == 112);
    assert!(offset_of!(DlssgOptions, dynamic_target_rate) == 116);
    assert!(size_of::<DlssgOptions>() == 120);

    assert!(offset_of!(DlssgState, estimated_vram) == 32);
    assert!(offset_of!(DlssgState, status) == 40);
    assert!(offset_of!(DlssgState, least_width_or_height) == 44);
    assert!(offset_of!(DlssgState, presented) == 48);
    assert!(offset_of!(DlssgState, most_generated) == 52);
    assert!(offset_of!(DlssgState, vsync_available) == 57);
    assert!(offset_of!(DlssgState, inputs_fence) == 64);
    assert!(offset_of!(DlssgState, inputs_fence_value) == 72);
    assert!(offset_of!(DlssgState, dynamic_available) == 80);
    assert!(size_of::<DlssgState>() == 88);

    assert!(offset_of!(ReflexOptions, mode) == 32);
    assert!(offset_of!(ReflexOptions, frame_limit_us) == 36);
    assert!(offset_of!(ReflexOptions, use_markers) == 40);
    assert!(offset_of!(ReflexOptions, virtual_key) == 42);
    assert!(offset_of!(ReflexOptions, thread) == 44);
    assert!(size_of::<ReflexOptions>() == 48);

    assert!(offset_of!(ReflexReport, frame) == 32);
    assert!(offset_of!(ReflexReport, simulation_start) == 48);
    assert!(offset_of!(ReflexReport, gpu_end) == 136);
    assert!(offset_of!(ReflexReport, gpu_active_us) == 144);
    assert!(size_of::<ReflexReport>() == 152);
    assert!(offset_of!(ReflexReport2, cross_adapter_copy_us) == 40);
    assert!(size_of::<ReflexReport2>() == 48);
    assert!(offset_of!(ReflexState, latency_report_available) == 33);
    assert!(offset_of!(ReflexState, stats_window_message) == 36);
    assert!(offset_of!(ReflexState, reports) == 40);
    assert!(offset_of!(ReflexState, flash_indicator_driver_controlled) == 40 + 152 * 64);
    assert!(offset_of!(ReflexState, reports2) == 9776);
    assert!(size_of::<ReflexState>() == 9776 + 48 * 64);
};
