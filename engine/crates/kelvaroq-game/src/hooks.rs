// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod camera;
mod map_stage;
mod native_actions;
mod reflections;
mod wide_ui;

pub use camera::{CameraGuard, CameraVignette};
pub use map_stage::MapCursorStage;
pub use native_actions::NativeActions;
pub use reflections::ReflectionSites;
pub use wide_ui::{DESIGN, NO_BORDER, SHOW_ALL, STRETCH, USE_SCISSOR, WideUiSites};

#[derive(Debug, Clone, Copy)]
pub struct GuestFunction {
    pub rva: usize,
    pub entry: &'static [u8],
    pub rip_relative: &'static [usize],
}

#[derive(Debug, Clone, Copy)]
pub struct HostedBufferObjects {
    pub create: GuestFunction,
    pub lock: GuestFunction,
    pub graphics_root_view: GuestFunction,
    pub compute_root_view: GuestFunction,
    pub bvh_geometry: GuestFunction,
    pub uav_alias: GuestFunction,
    pub loads: &'static [PatchedLoad],
    pub calls: HostedBufferCalls,
    pub globals: HostedBufferGlobals,
    pub graphics_address_at: usize,
    pub graphics_size_at: usize,
    pub graphics_dirty_at: usize,
    pub graphics_page_at: usize,
    pub compute_address_at: usize,
    pub compute_size_at: usize,
    pub compute_dirty_at: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct PatchedLoad {
    pub rva: usize,
    pub old: &'static [u8],
    pub new: &'static [u8],
}

#[derive(Debug, Clone, Copy)]
pub struct HostedBufferCalls {
    pub alloc_gpu_memory: usize,
    pub free_gpu_memory: usize,
    pub wants_d3d_resource: usize,
    pub check_hresult: usize,
    pub view_pool_alloc: usize,
    pub transient_page_release: usize,
    pub plane_layout: usize,
    pub bits_per_element: usize,
    pub new_rw: usize,
    pub alias_make_views: usize,
    pub alias_views_release: usize,
    pub buffer_release: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct HostedBufferGlobals {
    pub device: usize,
    pub device_main: usize,
    pub resource_iid: usize,
    pub buffer_desc: usize,
    pub window_a: usize,
    pub window_size: usize,
    pub window_b: usize,
    pub placed_vtable: usize,
    pub vertex_vtable: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct StreamedChunkEvents {
    pub place: GuestFunction,
    pub release: GuestFunction,
    pub release_map: GuestFunction,
    pub window_a: usize,
    pub window_size: usize,
    pub window_b: usize,
    pub vertex_copy_fills: [GuestFunction; 3],
}

#[derive(Debug, Clone, Copy)]
pub struct WriteCombinedBrackets {
    pub ring_lock: GuestFunction,
    pub unlock: GuestFunction,
    pub release: GuestFunction,
    pub ring_fill: GuestFunction,
    pub taken_rings: [GuestFunction; 4],
    pub object_rings: [GuestFunction; 1],
    pub buffer_release: GuestFunction,
    pub watched_rings: LockedWriteRings,
}

#[derive(Debug, Clone, Copy)]
pub struct LockedWriteRings {
    pub rings: &'static [usize],
    pub thread_flags: usize,
    pub thread_mask: u8,
    pub live_counter: usize,
    pub snapshot_counter: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct FrameViewports {
    pub table: usize,
    pub record: usize,
    pub index: [usize; 2],
    pub thread_flags: usize,
    pub thread_mask: u32,
    pub camera: usize,
    pub perspective: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct TargetPoolLimits {
    pub wc_heap: [(usize, u64); 2],
    pub wc_heap_allocator: usize,
    pub wc_heap_alloc: GuestFunction,
    pub wc_heap_free: GuestFunction,
    pub alias_pages: [(usize, u8, u32); 2],
    pub alias_page_table: usize,
    pub alias_page_table_uses: [(usize, [u8; 3]); 4],
}

#[derive(Debug, Clone, Copy)]
pub struct ScreenModes {
    pub spare_mode: usize,
    pub spare_mode_stock: [u32; 4],
    pub ui_pool: usize,
    pub ui_pool_stock: u32,
    pub ui_pool_s: usize,
    pub ui_pool_s_stock: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiPoolSite {
    pub rva: usize,
    pub opcode: u8,
    pub stock: u32,
}

impl UiPoolSite {
    pub const fn code(&self, pool: u32) -> [u8; 5] {
        let n = pool.to_le_bytes();
        [self.opcode, n[0], n[1], n[2], n[3]]
    }
}

impl ScreenModes {
    pub const fn ui_pool_site(&self, series_s: bool) -> UiPoolSite {
        if series_s {
            UiPoolSite {
                rva: self.ui_pool_s,
                opcode: 0xB8,
                stock: self.ui_pool_s_stock,
            }
        } else {
            UiPoolSite {
                rva: self.ui_pool,
                opcode: 0xB9,
                stock: self.ui_pool_stock,
            }
        }
    }

    pub fn shape_pool(&self, series_s: bool, output: [u32; 2]) -> (UiPoolSite, u32) {
        let legacy_ui = crate::output::legacy_ui(series_s, output);
        (
            self.ui_pool_site(series_s),
            crate::output::size_pool(legacy_ui, output),
        )
    }
}

pub const fn ui_pool_bytes(width: u32, height: u32) -> u32 {
    ((ui_target_bytes(width, height) * 2).next_multiple_of(2 << 20)) as u32
}

const fn ui_target_bytes(width: u32, height: u32) -> u64 {
    width.div_ceil(128) as u64 * height.div_ceil(128) as u64 * 0x1_0000
}

const _: () = assert!(ui_pool_bytes(3840, 2160) == 0x400_0000);
const _: () = assert!(
    ((ui_target_bytes(3840, 2160) + ui_target_bytes(1920, 1080)) * 2).next_multiple_of(2 << 20) == 0x520_0000
);
const _: () = assert!(
    crate::output::stock(false).pool == 0x400_0000
        && crate::output::stock(true).pool == 0x520_0000
        && crate::output::size_pool(false, [3840, 2160]) == ui_pool_bytes(3840, 2160)
);

#[derive(Debug, Clone, Copy)]
pub struct UpscalerChoice {
    pub pick: GuestFunction,
    pub caps: usize,
    pub frame_sizes: GuestFunction,
    pub render_size: GuestFunction,
    pub reset_sizes: GuestFunction,
    pub reset_request: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct CpuReadTextures {
    pub view_init: GuestFunction,
    pub views_setup: GuestFunction,
    pub target_create: GuestFunction,
    pub targets_a_clear: GuestFunction,
    pub copy_from_texture: GuestFunction,
    pub free_copy_dest: GuestFunction,
    pub query_item_create: GuestFunction,
    pub query_read: GuestCall,
    pub calls: CpuReadCalls,
    pub globals: CpuReadGlobals,
    pub region_sample: GuestFunction,
    pub set_b_sample: GuestFunction,
    pub set_b: WaterSampleSlots,
    pub set_a_sample: GuestFunction,
    pub set_a_pointers: &'static [usize],
}

pub use crate::mips::GuestCall;

#[derive(Debug, Clone, Copy)]
pub struct RainVolumeHeights {
    pub prepare: GuestFunction,
    pub reads: [GuestCall; 2],
    pub range_at: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct CpuReadCalls {
    pub bits_per_element: usize,
    pub thread_id: usize,
    pub uav_target_create: usize,
    pub uav_target_create_square: usize,
    pub query_item_buffer: usize,
    pub fill_watersystemheightmap: usize,
    pub fill_heightmap_bc7: usize,
    pub fill_rgba8_256x128: usize,
    pub gpu_address: usize,
    pub cmdlist_begin: usize,
    pub free: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct CpuReadGlobals {
    pub region_map_layout: usize,
    pub views: [usize; 3],
    pub query_sampler: usize,
    pub query_scale: usize,
    pub context_list: usize,
    pub context_begin: usize,
    pub tls_thread_id: usize,
    pub tls_thread_id_set: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct WaterSampleSlots {
    pub slot: usize,
    pub kinds: [(usize, usize, usize); 3],
    pub record: usize,
    pub pointers: [usize; 2],
    pub written: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct VideoFrameDone {
    pub writeback: GuestFunction,
    pub no_textures_at: usize,
    pub state_at: usize,
    pub playing: u8,
    pub set_at: usize,
    pub sets_at: usize,
    pub set_stride: usize,
    pub plane_stride: usize,
    pub sets: u32,
    pub planes: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct MipDecisionCounters {
    pub add_entry: GuestFunction,
    pub eligible: GuestFunction,
    pub lower_caps: GuestFunction,
    pub expire: GuestFunction,
    pub release: GuestFunction,
    pub record_init: GuestFunction,
    pub set_band: GuestFunction,
    pub slots: usize,
    pub classes: usize,
    pub limits: usize,
    pub starved: usize,
    pub pressure: usize,
    pub reserve: usize,
    pub used: usize,
    pub budget: usize,
    pub step: usize,
    pub view: usize,
    pub scales: usize,
    pub mip_bias: usize,
    pub motion: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct GuestSettingsManager {
    pub apply: GuestFunction,
    pub update: GuestFunction,
    pub needs_update: GuestFunction,
    pub current_at: usize,
    pub pending_flag_at: usize,
    pub restart_flag_at: usize,
    pub set_slot: usize,
    pub world_lod_scale: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct PagerEntryPoints {
    pub init: GuestFunction,
    pub alloc_map: GuestFunction,
    pub free_map: GuestFunction,
    pub span_encode: GuestFunction,
    pub readback_dest: GuestFunction,
    pub readback_calls: ReadbackDestCalls,
    pub lock: usize,
    pub lock_fn: usize,
    pub unlock_fn: usize,
    pub used: usize,
    pub budget: usize,
    pub starved: usize,
    pub peak: usize,
    pub categories: usize,
    pub prereserved: usize,
    pub prereserved_size: usize,
    pub window_a: usize,
    pub window_size: usize,
    pub window_b: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct ReadbackDestCalls {
    pub substitute: usize,
    pub blocks: usize,
    pub bits: usize,
    pub getter: usize,
    pub set_getter: usize,
    pub copy_wanted: usize,
    pub new16: usize,
    pub plain_size: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct SharedViewTables {
    pub binds: [GuestFunction; 2],
    pub written: usize,
    pub blocks: usize,
    pub rings: Option<GuestFunction>,
}

#[derive(Debug, Clone, Copy)]
pub struct DescriptorTableSites {
    pub fills: [GuestFunction; 2],
    pub objects: usize,
    pub count: usize,
    pub made: usize,
    pub layout_at: usize,
    pub table_at: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct FramePhases {
    pub invoke: GuestFunction,
    pub id: usize,
    pub names: &'static [(u32, &'static str)],
}

#[derive(Debug, Clone, Copy)]
pub struct HeapWriteEvents {
    pub writeback: GuestFunction,
    pub flip: GuestFunction,
    pub enqueue_lists: GuestFunction,
    pub enqueue_batch: GuestFunction,
    pub discard_batch: GuestFunction,
    pub kick: GuestFunction,
    pub kick_async: GuestFunction,
    pub end_phase_submit: GuestFunction,
    pub material_create: GuestFunction,
    pub material_set_param: GuestFunction,
    pub material_copy_param: GuestFunction,
    pub material_set_texture: GuestFunction,
    pub material_rebuild_textures: GuestFunction,
    pub material_bind: GuestFunction,
    pub hit_record: GuestFunction,
    pub hit_table_at: usize,
    pub record_rebuild: GuestFunction,
    pub drawpacket_build: GuestFunction,
    pub view_finish: GuestFunction,
    pub view_items: ViewInstanceLists,
    pub frame_heaps: FrameHeapLayout,
    pub transient: TransientPagePool,
    pub materials: MaterialConstantSlots,
    pub record_pool: RecordPoolLayout,
    pub draw_record_at: usize,
    pub draw_record: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct ViewInstanceLists {
    pub view_at: usize,
    pub lists: usize,
    pub list_stride: usize,
    pub count_at: usize,
    pub entries_at: usize,
    pub entry: usize,
    pub entry_entity_at: usize,
    pub skip_at: usize,
    pub skip_bit: u8,
    pub item_count_at: usize,
    pub items_at: usize,
    pub items_most: usize,
    pub item_key_at: usize,
    pub view_shift: u32,
    pub sub_shift: u32,
    pub sub_mask: u32,
    pub lod_lists_at: usize,
    pub lods: usize,
    pub list_entry: usize,
    pub record_count_at: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct ViewEntryFill {
    pub function: GuestFunction,
    pub pools: usize,
    pub pool_type_at: usize,
    pub pool_base_at: usize,
    pub pool_stride_at: usize,
    pub pool_generations_at: usize,
    pub map_groups: usize,
    pub map_count: usize,
    pub map_table: usize,
    pub readers: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct FrameHeapLayout {
    pub base: usize,
    pub state: usize,
    pub buffers: usize,
    pub buffer_stride: usize,
    pub buffer_slots: usize,
    pub sizes: usize,
    pub counts: usize,
    pub written_back: [usize; 3],
    pub cards: [usize; 1],
    pub gpupool: usize,
    pub gpupool_size: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct TransientPagePool {
    pub pool_base: usize,
    pub pool_size: usize,
    pub page_count: usize,
    pub page_size: usize,
    pub batch_entries_at: usize,
    pub entry_next_at: usize,
    pub entry_freed_at: usize,
    pub page_next_at: usize,
    pub page_memory_at: usize,
    pub entry_taken_at: usize,
    pub page_next_taken_at: usize,
    pub page_at: usize,
    pub cursor_at: usize,
    pub left_at: usize,
    pub trim: usize,
    pub context_cmdbuf_at: usize,
    pub submit_flag_at: usize,
    pub submit_flag: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct MaterialConstantSlots {
    pub handles_at: usize,
    pub handle: usize,
    pub stamp_at: usize,
    pub block_count_at: usize,
    pub block_sizes_at: usize,
    pub params_at: usize,
    pub param_stride: usize,
    pub param_block_at: usize,
    pub param_kind_at: usize,
    pub param_constant: u8,
    pub table_slots_at: usize,
    pub table_slot: usize,
    pub view_index_base: usize,
    pub bind_root_at: usize,
    pub bind_view_at: usize,
    pub bind_textures_at: usize,
    pub no_root_constant: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct RecordPoolLayout {
    pub rebuild_at: usize,
    pub index_mask: u64,
    pub pool: usize,
    pub records_at: usize,
    pub stride_at: usize,
    pub record: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct SpeechProbes {
    pub line_play: GuestFunction,
    pub prepare_sound: GuestFunction,
    pub prepare_with_dsp: GuestFunction,
}

#[derive(Debug, Clone, Copy)]
pub struct MouseHooks {
    pub look: MouseLook,
    pub hud: MouseHud,
    pub map: MouseMap,
    pub menus: MouseMenus,
    pub gestures: StickGestures,
    pub zoom: Option<StickZoom>,
    pub turn_limit: Option<PatchedLoad>,
}

#[derive(Debug, Clone, Copy)]
pub struct StickZoom {
    pub source: u32,
    pub zoom: &'static [u32],
    pub movement: &'static [u32],
}

#[derive(Debug, Clone, Copy)]
pub struct StickGestures {
    pub controls_count: usize,
    pub controls: usize,
    pub control_size: u64,
    pub control_hash_at: u64,
    pub sources: usize,
    pub group_size: u64,
    pub records_at: u64,
    pub record_size: u64,
    pub lists_at: [(u64, u64); 2],
    pub mapping_control_at: u64,
    pub mapping_active_at: u64,
    pub right_stick: [u32; 2],
    pub gestures: &'static [u32],
}

#[derive(Debug, Clone, Copy)]
pub struct MouseLook {
    pub look_pull: GuestFunction,
    pub heading_at: usize,
    pub pitch_at: usize,
    pub zoom_at: usize,
    pub weight_at: usize,
    pub time_at: usize,
    pub flag_at: usize,
    pub engine_clock: usize,
    pub frontend: usize,
    pub user_pause: usize,
    pub menu_pause: usize,
    pub system_pause: usize,
    pub other_pause: usize,
    pub modal_manager: usize,
    pub modal_count_at: usize,
    pub local_player: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct MouseHud {
    pub manager: usize,
    pub entries_at: usize,
    pub count_at: usize,
    pub state_slot: usize,
    pub state_function: usize,
    pub state_at: usize,
    pub shown_state: u8,
    pub suppress_at: usize,
    pub visibility_at: usize,
    pub pause_menu: u32,
    pub shop_menu: u32,
    pub weapon_wheel: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct MouseMap {
    pub manager: usize,
    pub handler_vtable: usize,
    pub update: GuestFunction,
    pub bind_input: GuestFunction,
    pub unbind_input: GuestFunction,
    pub destructor: GuestFunction,
    pub get_camera_site: usize,
    pub get_camera: usize,
    pub center_cursor_site: usize,
    pub add_target_delta: GuestFunction,
    pub zoom_step_pivot: GuestFunction,
    pub screen_to_world: GuestFunction,
    pub set_interior_mode: GuestFunction,
    pub on_drag_post: GuestFunction,
    pub set_cursor_norm: GuestFunction,
    pub init_cursor: GuestFunction,
    pub set_cursor_active: GuestFunction,
    pub mark_panned: GuestFunction,
    pub reset_idle: GuestFunction,
}

#[derive(Debug, Clone, Copy)]
pub struct PadEffects {
    pub apply_entry: usize,
    pub apply: GuestFunction,
    pub classes: usize,
    pub class_stride: usize,
    pub value_bytes: &'static [u8],
    pub throttle_notch: Option<ThrottleNotch>,
}

#[derive(Debug, Clone, Copy)]
pub struct ThrottleNotch {
    pub call: GuestCall,
    pub producer: GuestFunction,
    pub name_load: usize,
    pub source: u32,
    pub source_type: u32,
    pub ped_vehicle: GuestFunction,
    pub vehicle_flags: GuestFunction,
    pub vehicle_gears: GuestFunction,
    pub control_mode: GuestFunction,
    pub chooser: GuestFunction,
    pub gate: GuestFunction,
    pub find: GuestFunction,
    pub get: GuestFunction,
}

#[derive(Debug, Clone, Copy)]
pub struct MouseMenus {
    pub screens_loop: GuestFunction,
    pub widget_bounds: GuestFunction,
    pub controller_focusable: GuestFunction,
    pub manager_focusable: GuestFunction,
    pub dynamic_list: GuestFunction,
    pub list_item_id: GuestFunction,
    pub controller_process_focus: GuestFunction,
    pub controller_set_target: GuestFunction,
    pub manager_process_focus: GuestFunction,
    pub manager_set_target: GuestFunction,
}

#[derive(Debug, Clone, Copy)]
pub struct PromptHooks {
    pub builder_slot: usize,
    pub builder: GuestFunction,
    pub assign_text: GuestFunction,
    pub definition: GuestFunction,
}

#[derive(Debug, Clone, Copy)]
pub struct CameraCenter {
    pub call_site: usize,
    pub update: usize,
    pub heading_at: u64,
    pub pitch_at: u64,
    pub output_at: u64,
    pub output_copy_at: u64,
    pub springs_at: [u64; 4],
    pub blend_at: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct SeatLayout {
    pub local_player: usize,
    pub entity_type_at: u64,
    pub entity_handle_at: u64,
    pub ped_type: u8,
    pub vehicle_type: u8,
    pub handle_index: u32,
    pub handle_kind: u32,
    pub kind_shift: u32,
    pub ped_kind: u32,
    pub vehicle_kind: u32,
    pub ped_stride: usize,
    pub ped_map: usize,
    pub ped_pools: usize,
    pub in_vehicle: usize,
    pub in_vehicle_flags_at: u64,
    pub in_vehicle_bit: u32,
    pub in_vehicle_at: u64,
    pub boarded: usize,
    pub boarded_flag_at: u64,
    pub boarded_at: u64,
    pub registry: usize,
    pub registry_stride: usize,
    pub registry_count_at: usize,
    pub registry_seats_at: usize,
    pub registry_map_at: usize,
    pub registry_pools_at: usize,
    pub seats_at: u64,
    pub driver_seat_at: u64,
    pub seat_refs_at: u64,
    pub ped_pool: usize,
    pub ped_pool_other: usize,
    pub pool_storage_at: u64,
    pub pool_size_at: u64,
    pub pool_flags_at: u64,
    pub pool_mask_at: u64,
    pub flag_generation: u32,
    pub ref_generation: u32,
    pub model_at: u64,
    pub model_kind_at: u64,
    pub vehicle_model: u8,
    pub model_type_at: u64,
    pub aircraft_types: u32,
    pub boat_types: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct PopulationDensity {
    pub ambient_peds: DensityExit,
    pub scenario_peds: DensityExit,
    pub vehicles: DensityExit,
    pub parked_vehicles: DensityExit,
}

#[derive(Debug, Clone, Copy)]
pub struct DensityExit {
    pub rva: usize,
    pub old: [u8; 8],
}

impl DensityExit {
    pub const fn opcode(&self) -> u8 {
        self.old[2]
    }

    pub const fn operand(&self) -> usize {
        let disp = i32::from_le_bytes([self.old[4], self.old[5], self.old[6], self.old[7]]);
        (self.rva as i64 + 8 + disp as i64) as usize
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BuildHooks {
    pub fence_wait: Option<(GuestFunction, usize)>,
    pub blake3: &'static str,
    pub pieces: Option<HostedBufferObjects>,
    pub streamed: Option<StreamedChunkEvents>,
    pub stream_pager: Option<PagerEntryPoints>,
    pub render_phases: Option<FramePhases>,
    pub render_phases_create: Option<GuestFunction>,
    pub ingame_tick: Option<GuestFunction>,
    pub post_frame_token: Option<GuestFunction>,
    pub global_tables: Option<SharedViewTables>,
    pub descriptor_tables: Option<DescriptorTableSites>,
    pub wcheap: Option<WriteCombinedBrackets>,
    pub upscaler_mode: Option<UpscalerChoice>,
    pub capacities: Option<TargetPoolLimits>,
    pub screen_modes: Option<ScreenModes>,
    pub subrender: Option<&'static crate::subrender::RecordingThreadPatch>,
    pub viewports: Option<FrameViewports>,
    pub bvh_alloc: Option<GuestFunction>,
    pub bvh_free: Option<GuestFunction>,
    pub bvh_arena: Option<usize>,
    pub bvh_alloc_fail: Option<usize>,
    pub view_pool_free: Option<GuestFunction>,
    pub stream_band: Option<GuestFunction>,
    pub settings: Option<GuestSettingsManager>,
    pub copy_back: Option<CpuReadTextures>,
    pub mip_counts: Option<MipDecisionCounters>,
    pub video_planes: Option<VideoFrameDone>,
    pub heap_events: Option<HeapWriteEvents>,
    pub view_entry_fill: Option<ViewEntryFill>,
    pub rain_height_range: Option<RainVolumeHeights>,
    pub reflections: Option<ReflectionSites>,
    pub population: Option<PopulationDensity>,
    pub weather: Option<crate::weather::TitleWeather>,
    pub speech: Option<SpeechProbes>,
    pub mouse: Option<MouseHooks>,
    pub map_stage: Option<MapCursorStage>,
    pub camera_guards: &'static [CameraGuard],
    pub wide_ui: Option<WideUiSites>,
    pub pad_effects: Option<PadEffects>,
    pub prompts: Option<PromptHooks>,
    pub seat: Option<SeatLayout>,
    pub camera_center: Option<CameraCenter>,
    pub native_actions: Option<NativeActions>,
    pub constant_alignments: &'static [usize],
}

const BUILD_HOOKS: &[BuildHooks] = &[BuildHooks {
    fence_wait: Some((
        GuestFunction {
            rva: 0x4fb_0ad0,
            entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55],
            rip_relative: &[],
        },
        0x10_a330,
    )),
    blake3: "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93",
    constant_alignments: &[0x4D9_F530, 0x4EE_CCD0, 0x3_78DD, 0x4_C11D, 0x248_D6ED, 0x248_D79D],
    pieces: Some(HostedBufferObjects {
        create: GuestFunction {
            rva: 0x006_DC20,
            entry: &[0x41, 0x57, 0x41, 0x56, 0x56],
            rip_relative: &[],
        },
        lock: GuestFunction {
            rva: 0x512_1690,
            entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55],
            rip_relative: &[],
        },
        graphics_root_view: GuestFunction {
            rva: 0x4F8_0240,
            entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20],
            rip_relative: &[],
        },
        compute_root_view: GuestFunction {
            rva: 0x248_FF90,
            entry: &[0x4C, 0x8B, 0x0D, 0x29, 0xDB, 0x98, 0x07],
            rip_relative: &[3],
        },
        bvh_geometry: GuestFunction {
            rva: 0x4EE_0430,
            entry: &[0x41, 0x57, 0x41, 0x56, 0x56],
            rip_relative: &[],
        },
        uav_alias: GuestFunction {
            rva: 0x06E_B570,
            entry: &[0x41, 0x56, 0x56, 0x57, 0x53],
            rip_relative: &[],
        },
        loads: &[
            PatchedLoad { rva: 0x003_3EF9, old: &[0x48, 0x8B, 0x50, 0x18], new: &[0x48, 0x8B, 0x50, 0x38] },
            PatchedLoad { rva: 0x003_433E, old: &[0x49, 0x8B, 0x51, 0x18], new: &[0x49, 0x8B, 0x51, 0x38] },
            PatchedLoad { rva: 0x09D_3995, old: &[0x48, 0x8B, 0x50, 0x18], new: &[0x48, 0x8B, 0x50, 0x38] },
            PatchedLoad { rva: 0x0EF_5F6F, old: &[0x48, 0x8B, 0x50, 0x18], new: &[0x48, 0x8B, 0x50, 0x38] },
            PatchedLoad { rva: 0x142_01C5, old: &[0x48, 0x8B, 0x56, 0x18], new: &[0x48, 0x8B, 0x56, 0x38] },
            PatchedLoad { rva: 0x39D_B069, old: &[0x49, 0x8B, 0x57, 0x18], new: &[0x49, 0x8B, 0x57, 0x38] },
            PatchedLoad { rva: 0x39D_B2F6, old: &[0x48, 0x8B, 0x57, 0x18], new: &[0x48, 0x8B, 0x57, 0x38] },
            PatchedLoad { rva: 0x3A0_0EFC, old: &[0x48, 0x8B, 0x50, 0x18], new: &[0x48, 0x8B, 0x50, 0x38] },
            PatchedLoad { rva: 0x43C_5937, old: &[0x49, 0x8B, 0x54, 0x24, 0x18], new: &[0x49, 0x8B, 0x54, 0x24, 0x38] },
            PatchedLoad { rva: 0x4B9_5C27, old: &[0x48, 0x8B, 0x57, 0x18], new: &[0x48, 0x8B, 0x57, 0x38] },
            PatchedLoad { rva: 0x4E9_6CBB, old: &[0x48, 0x8B, 0x50, 0x18], new: &[0x48, 0x8B, 0x50, 0x38] },
            PatchedLoad { rva: 0x4F8_01C6, old: &[0x48, 0x8B, 0x50, 0x18], new: &[0x48, 0x8B, 0x50, 0x38] },
            PatchedLoad { rva: 0x325_A33B, old: &[0x48, 0x8B, 0x50, 0x18], new: &[0x48, 0x8B, 0x50, 0x38] },
        ],
        calls: HostedBufferCalls {
            alloc_gpu_memory: 0x247_4690,
            free_gpu_memory: 0x010_86B0,
            wants_d3d_resource: 0x55A_C2B0,
            check_hresult: 0x4E9_B660,
            view_pool_alloc: 0x006_DE60,
            transient_page_release: 0x4DA_9F50,
            plane_layout: 0x512_1980,
            bits_per_element: 0x4D9_F3C0,
            new_rw: 0x06E_BAA0,
            alias_make_views: 0x06E_B6B0,
            alias_views_release: 0x119_0230,
            buffer_release: 0x4FA_F600,
        },
        globals: HostedBufferGlobals {
            device: 0x75D_F048,
            device_main: 0x875_9D00,
            resource_iid: 0x63F_A690,
            buffer_desc: 0x615_C080,
            window_a: 0x9E1_DAC0,
            window_size: 0x9E1_DAC8,
            window_b: 0x9E1_DAD0,
            placed_vtable: 0x61E_0350,
            vertex_vtable: 0x65F_6FB0,
        },
        graphics_address_at: 0xDA40,
        graphics_size_at: 0xDA60,
        graphics_dirty_at: 0x24,
        graphics_page_at: 0x4_7A00,
        compute_address_at: 0xDAC0,
        compute_size_at: 0xDAE0,
        compute_dirty_at: 0x1_252C,
    }),
    streamed: Some(StreamedChunkEvents {
        place: GuestFunction {
            rva: 0x50F_75C0,
            entry: &[0x48, 0x8B, 0x05, 0xF9, 0x64, 0xD2, 0x04],
            rip_relative: &[3],
        },
        release: GuestFunction {
            rva: 0x4F8_EB60,
            entry: &[0x48, 0x81, 0xEC, 0x98, 0x00, 0x00, 0x00],
            rip_relative: &[],
        },
        release_map: GuestFunction {
            rva: 0x4F8_EA40,
            entry: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53],
            rip_relative: &[],
        },
        window_a: 0x9E1_DAC0,
        window_size: 0x9E1_DAC8,
        window_b: 0x9E1_DAD0,
        vertex_copy_fills: [
            GuestFunction { rva: 0x9B_1CC0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], rip_relative: &[] },
            GuestFunction { rva: 0xF8_33E0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], rip_relative: &[] },
            GuestFunction { rva: 0x336_1680, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], rip_relative: &[] },
        ],
    }),
    stream_pager: Some(PagerEntryPoints {
        init: GuestFunction { rva: 0x1E6_C110, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], rip_relative: &[] },
        alloc_map: GuestFunction { rva: 0x14_C640, entry: &[0x41, 0x56, 0x56, 0x57, 0x53], rip_relative: &[] },
        free_map: GuestFunction { rva: 0x4F8_ED40, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        span_encode: GuestFunction { rva: 0x4FF_D920, entry: &[0x41, 0x56, 0x56, 0x57, 0x53], rip_relative: &[] },
        readback_dest: GuestFunction {
            rva: 0x97_99E0,
            entry: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53],
            rip_relative: &[],
        },
        readback_calls: ReadbackDestCalls {
            substitute: 0x248_4B20,
            blocks: 0x515_1F10,
            bits: 0x4D9_F3C0,
            getter: 0x97_9BC0,
            set_getter: 0x19_C380,
            copy_wanted: 0x4F6_68F0,
            new16: 0x4F9_7130,
            plain_size: 0x97_9820,
        },
        lock: 0x71B_FAD8,
        lock_fn: 0x4B40,
        unlock_fn: 0x4D9_DAB0,
        used: 0x98D_26D8,
        budget: 0x9C3_E060,
        starved: 0x98D_26D0,
        peak: 0x75D_DB98,
        categories: 0x98D_26E0,
        prereserved: 0x71B_F970,
        prereserved_size: 0x71B_F980,
        window_a: 0x9E1_DAC0,
        window_size: 0x9E1_DAC8,
        window_b: 0x9E1_DAD0,
    }),
    render_phases_create: Some(GuestFunction { rva: 0x1D8_7EF0, entry: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57], rip_relative: &[] }),
    ingame_tick: Some(GuestFunction { rva: 0x81_2620, entry: &[0x56, 0x48, 0x83, 0xEC, 0x30], rip_relative: &[] }),
    post_frame_token: Some(GuestFunction {
        rva: 0x248_44D0,
        entry: &[0x48, 0x83, 0xEC, 0x58, 0x48, 0x8B, 0x05, 0x2D, 0x9E, 0x86, 0x04],
        rip_relative: &[7],
    }),
    render_phases: Some(FramePhases {
        invoke: GuestFunction { rva: 0x43C_3890, entry: &[0x8B, 0x51, 0x18, 0x48, 0x8B, 0x41, 0x08], rip_relative: &[] },
        id: 0x1C,
        names: &[
            (1, "lighting"),
            (2, "radar"),
            (6, "video"),
            (7, "script"),
            (9, "trees"),
            (10, "scene"),
            (11, "scene, water"),
            (15, "scene, post effects"),
            (17, "water surface"),
            (18, "reflection map"),
            (19, "indirect lighting"),
            (21, "paraboloid shadows"),
            (22, "cascade shadows"),
            (23, "cascade shadows 0"),
            (24, "cascade shadows 1"),
            (25, "cascade shadows 2"),
            (26, "cascade shadows 3"),
            (29, "phone"),
            (30, "hud"),
            (31, "front end"),
            (32, "preamble"),
            (33, "terrain virtual texture"),
            (34, "height map"),
            (35, "g-buffer"),
            (38, "ped damage"),
            (40, "rain update"),
            (41, "rain collision map"),
            (43, "mirror reflection"),
            (44, "trail map"),
            (45, "meshlet flush"),
            (46, "ray-traced local shadows"),
            (47, "ray-traced directional shadows"),
            (48, "hair cascade shadows"),
            (59, "lens distortion"),
            (62, "begin of the frame's draws"),
            (64, "end of the frame's draws"),
            (65, "g-buffer, depth prepass"),
            (66, "g-buffer, first"),
            (69, "g-buffer, batch lod"),
            (70, "g-buffer, lod"),
            (73, "g-buffer, cutout"),
            (74, "g-buffer, decals"),
            (76, "g-buffer, trees"),
            (77, "g-buffer, grass"),
            (79, "g-buffer, hair"),
            (82, "g-buffer, last"),
        ],
    }),
    global_tables: Some(SharedViewTables {
        binds: [
            GuestFunction { rva: 0x4D_5880, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], rip_relative: &[] },
            GuestFunction { rva: 0x10_2830, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], rip_relative: &[] },
        ],
        written: 0x765_1190,
        blocks: 62,
        rings: Some(GuestFunction { rva: 0xCC_8170, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], rip_relative: &[] }),
    }),
    descriptor_tables: Some(DescriptorTableSites {
        fills: [
            GuestFunction { rva: 0x4D9_EFD0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], rip_relative: &[] },
            GuestFunction { rva: 0x4EE_C8E0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], rip_relative: &[] },
        ],
        objects: 0x765_0D90,
        count: 124,
        made: 0x765_118C,
        layout_at: 8,
        table_at: 0x10,
    }),
    wcheap: Some(WriteCombinedBrackets {
        ring_lock: GuestFunction {
            rva: 0x512_1550,
            entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20],
            rip_relative: &[],
        },
        unlock: GuestFunction {
            rva: 0x4E8_ABE0,
            entry: &[0x49, 0x89, 0xC8, 0x48, 0x8B, 0x49, 0x10],
            rip_relative: &[],
        },
        release: GuestFunction {
            rva: 0x4FA_FE10,
            entry: &[0x56, 0x48, 0x83, 0xEC, 0x20],
            rip_relative: &[],
        },
        ring_fill: GuestFunction {
            rva: 0x249_59D0,
            entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54],
            rip_relative: &[],
        },
        taken_rings: [
            GuestFunction {
                rva: 0x5D1_58A0,
                entry: &[0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x80, 0x00, 0x00, 0x00],
                rip_relative: &[],
            },
            GuestFunction {
                rva: 0x22_C990,
                entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54],
                rip_relative: &[],
            },
            GuestFunction {
                rva: 0x15E_1170,
                entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x60],
                rip_relative: &[],
            },
            GuestFunction {
                rva: 0xCB_C970,
                entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x50],
                rip_relative: &[],
            },
        ],
        object_rings: [GuestFunction {
            rva: 0xCB_BFE0,
            entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x58],
            rip_relative: &[],
        }],
        buffer_release: GuestFunction {
            rva: 0x4FA_FDB0,
            entry: &[0x56, 0x48, 0x83, 0xEC, 0x40],
            rip_relative: &[],
        },
        watched_rings: LockedWriteRings {
            rings: &[0x7BE_0328, 0xAB5_6208],
            thread_flags: 0x12D8,
            thread_mask: 6,
            live_counter: 0xABC_E29C,
            snapshot_counter: 0xABC_E2A8,
        },
    }),
    viewports: Some(FrameViewports {
        table: 0xA94_BBB0,
        record: 0x730,
        index: [0xA21_0D10, 0xA21_0D14],
        thread_flags: 0x12D8,
        thread_mask: 0x26,
        camera: 0xC0,
        perspective: 0x6D0,
    }),
    subrender: Some(&crate::subrender::RECORDING_THREAD_PATCH),
    capacities: Some(TargetPoolLimits {
        wc_heap: [(0x618_6268, 0x4FD0_0000), (0x618_62B8, 0x8970_0000)],
        wc_heap_allocator: 0x71C_2808,
        wc_heap_alloc: GuestFunction {
            rva: 0x221_A620,
            entry: &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28],
            rip_relative: &[],
        },
        wc_heap_free: GuestFunction { rva: 0x53E_A000, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20], rip_relative: &[] },
        alias_pages: [(0x1D4_88AC, 0xB8, 0x1290), (0x1D4_88B1, 0xBE, 0x2C60)],
        alias_page_table: 0x75E_AEE0,
        alias_page_table_uses: [
            (0x247_3FA1, [0x4C, 0x8D, 0x1D]),
            (0x247_4079, [0x4C, 0x8D, 0x1D]),
            (0x247_40EC, [0x4C, 0x8D, 0x1D]),
            (0x5EB_278D, [0x4C, 0x8D, 0x05]),
        ],
    }),
    screen_modes: Some(ScreenModes {
        spare_mode: 0x615_C0D0,
        spare_mode_stock: [1664, 936, 60, 1],
        ui_pool: 0x247_AD4A,
        ui_pool_stock: 0x400_0000,
        ui_pool_s: 0x247_AD45,
        ui_pool_s_stock: 0x520_0000,
    }),
    upscaler_mode: Some(UpscalerChoice {
        pick: GuestFunction {
            rva: 0x7E_93F0,
            entry: &[0x48, 0x83, 0xEC, 0x28, 0x80, 0x3D, 0x6D, 0xF0, 0x3A, 0x07, 0x00],
            rip_relative: &[6],
        },
        caps: 0x7B9_846C,
        frame_sizes: GuestFunction {
            rva: 0x7E_92F0,
            entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54],
            rip_relative: &[],
        },
        render_size: GuestFunction {
            rva: 0x28E_F680,
            entry: &[0x41, 0x56, 0x56, 0x57, 0x53],
            rip_relative: &[],
        },
        reset_sizes: GuestFunction {
            rva: 0x261_92A0,
            entry: &[0x56, 0x48, 0x81, 0xEC, 0x10, 0x02, 0x00, 0x00],
            rip_relative: &[],
        },
        reset_request: 0x75D_E420,
    }),
    bvh_alloc: Some(GuestFunction { rva: 0x56A_BF90, entry: &[0x48, 0x83, 0xEC, 0x28, 0xB2, 0x01], rip_relative: &[] }),
    bvh_free: Some(GuestFunction { rva: 0xBF_AFB0, entry: &[0x56, 0x48, 0x83, 0xEC, 0x20], rip_relative: &[] }),
    bvh_arena: Some(0x842_0808),
    bvh_alloc_fail: Some(0x840_DB20),
    view_pool_free: Some(GuestFunction {
        rva: 0x4FB_0580,
        entry: &[0x48, 0x89, 0xC8, 0x48, 0x2B, 0x05, 0x5E, 0x6F, 0x63, 0x02],
        rip_relative: &[6],
    }),
    stream_band: Some(GuestFunction { rva: 0x4F5_0520, entry: &[0x45, 0x85, 0xC0, 0x74, 0x2C], rip_relative: &[] }),
    settings: Some(GuestSettingsManager {
        apply: GuestFunction {
            rva: 0x1D7_0C40,
            entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53],
            rip_relative: &[],
        },
        update: GuestFunction { rva: 0xCA_B420, entry: &[0x56, 0x48, 0x83, 0xEC, 0x20], rip_relative: &[] },
        needs_update: GuestFunction { rva: 0x4F_6C90, entry: &[0x8B, 0x91, 0x40, 0x08, 0x00, 0x00, 0xB0, 0x01], rip_relative: &[] },
        current_at: 0x848,
        pending_flag_at: 0x2488,
        restart_flag_at: 0x248B,
        set_slot: 0x40,
        world_lod_scale: 0xA15_E200,
    }),
    copy_back: Some(CpuReadTextures {
        view_init: GuestFunction { rva: 0x1FE_2E30, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20], rip_relative: &[] },
        views_setup: GuestFunction { rva: 0x4F4_1850, entry: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53], rip_relative: &[] },
        target_create: GuestFunction { rva: 0x291_3410, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x38], rip_relative: &[] },
        targets_a_clear: GuestFunction {
            rva: 0x5EB_EA10,
            entry: &[0x48, 0x83, 0xEC, 0x28, 0x48, 0x63, 0x05, 0xBD, 0x57, 0x7F, 0x01],
            rip_relative: &[],
        },
        copy_from_texture: GuestFunction { rva: 0x97_9650, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30], rip_relative: &[] },
        free_copy_dest: GuestFunction { rva: 0x1F7_9130, entry: &[0x56, 0x48, 0x83, 0xEC, 0x20], rip_relative: &[] },
        query_item_create: GuestFunction { rva: 0x292_60E0, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30], rip_relative: &[] },
        query_read: GuestCall { rva: 0x149_1356, bytes: [0xE8, 0xE5, 0x15, 0xB4, 0x03] },
        calls: CpuReadCalls {
            bits_per_element: 0x4D9_F3C0,
            thread_id: 0x63F0,
            uav_target_create: 0x291_34E0,
            uav_target_create_square: 0x291_34B0,
            query_item_buffer: 0x1FB_66C0,
            fill_watersystemheightmap: 0xB_4760,
            fill_heightmap_bc7: 0xB_46E0,
            fill_rgba8_256x128: 0xB_4670,
            gpu_address: 0x4EC_C8F0,
            cmdlist_begin: 0x18_8430,
            free: 0x4D9_C130,
        },
        globals: CpuReadGlobals {
            region_map_layout: 0x7EC_8940,
            views: [0x7ED_03D0, 0x7EC_8950, 0x7ED_0410],
            query_sampler: 0x7EC_8678,
            query_scale: 0xA91_D740,
            context_list: 0x1_27C8,
            context_begin: 0x1_2780,
            tls_thread_id: 0x1438,
            tls_thread_id_set: 0x1440,
        },
        region_sample: GuestFunction { rva: 0x51D_CFF0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], rip_relative: &[] },
        set_b_sample: GuestFunction { rva: 0x4_7640, entry: &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53], rip_relative: &[] },
        set_b: WaterSampleSlots {
            slot: 0x7B9_9A38,
            kinds: [(0x7B9_96B0, 0x40, 1), (0x7B9_9770, 0x78, 2), (0x7B9_98D8, 0x40, 1)],
            record: 0x38,
            pointers: [0x10, 0x28],
            written: 0x30,
        },
        set_a_sample: GuestFunction { rva: 0x124_E100, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        set_a_pointers: &[0x20, 0x38, 0x60, 0x78, 0xA0, 0xB8],
    }),
    mip_counts: Some(MipDecisionCounters {
        add_entry: GuestFunction { rva: 0xF_CFB0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        eligible: GuestFunction { rva: 0xF_CF00, entry: &[0x56, 0x57, 0x81, 0xE1, 0xFF, 0x0F, 0x00, 0x00], rip_relative: &[] },
        lower_caps: GuestFunction { rva: 0x3E4_5000, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        expire: GuestFunction { rva: 0x4E4_63F0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        release: GuestFunction { rva: 0x4E3_AF50, entry: &[0x56, 0x48, 0x83, 0xEC, 0x20], rip_relative: &[] },
        record_init: GuestFunction { rva: 0x51A_C1F0, entry: &[0x41, 0x56, 0x56, 0x57, 0x55], rip_relative: &[] },
        set_band: GuestFunction { rva: 0x4DA_C230, entry: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57], rip_relative: &[] },
        slots: 0x9C3_E108,
        classes: 0x9C3_E1D0,
        limits: 0x9C3_E1C0,
        starved: 0x98D_26D0,
        pressure: 0x98C_C2A6,
        reserve: 0x98C_C298,
        used: 0x98D_26D8,
        budget: 0x9C3_E060,
        step: 0xAB5_D020,
        view: 0x712_8818,
        scales: 0x712_8834,
        mip_bias: 0x75B_3120,
        motion: 0x98D_7800,
    }),
    video_planes: Some(VideoFrameDone {
        writeback: GuestFunction { rva: 0x532_F140, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20], rip_relative: &[] },
        no_textures_at: 408,
        state_at: 452,
        playing: 9,
        set_at: 108,
        sets_at: 112,
        set_stride: 80,
        plane_stride: 16,
        sets: 3,
        planes: 5,
    }),
    heap_events: Some(HeapWriteEvents {
        writeback: GuestFunction { rva: 0x4E4_B670, entry: &[0x48, 0x8D, 0x44, 0x0A, 0xFF], rip_relative: &[] },
        flip: GuestFunction { rva: 0x267_84B0, entry: &[0x0F, 0xB6, 0x05, 0x4D, 0x5E, 0x13, 0x05], rip_relative: &[3] },
        enqueue_lists: GuestFunction { rva: 0x2A_42D0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        enqueue_batch: GuestFunction { rva: 0x60_7530, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        discard_batch: GuestFunction { rva: 0x1F_6130, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        kick: GuestFunction { rva: 0x5_7300, entry: &[0x41, 0x57, 0x41, 0x56, 0x56], rip_relative: &[] },
        kick_async: GuestFunction { rva: 0x9_4460, entry: &[0x41, 0x57, 0x41, 0x56, 0x56], rip_relative: &[] },
        end_phase_submit: GuestFunction { rva: 0x6_0780, entry: &[0x56, 0x53, 0x48, 0x83, 0xEC, 0x28], rip_relative: &[] },
        material_create: GuestFunction { rva: 0x4F9_66A0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        material_set_param: GuestFunction { rva: 0x4F9_6890, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        material_copy_param: GuestFunction { rva: 0x128_08C0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54], rip_relative: &[] },
        material_set_texture: GuestFunction { rva: 0x4F6_69B0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54], rip_relative: &[] },
        material_rebuild_textures: GuestFunction { rva: 0x249_A790, entry: &[0x55, 0x41, 0x57, 0x41, 0x56], rip_relative: &[] },
        material_bind: GuestFunction { rva: 0x4DA_8BD0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        hit_record: GuestFunction { rva: 0x4EE_0570, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        hit_table_at: 64,
        record_rebuild: GuestFunction { rva: 0x4F3_F640, entry: &[0x41, 0x56, 0x56, 0x57, 0x53], rip_relative: &[] },
        drawpacket_build: GuestFunction { rva: 0x35A_3B80, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        view_finish: GuestFunction { rva: 0x3_1890, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        view_items: ViewInstanceLists {
            view_at: 0x184,
            lists: 0x856_3F08,
            list_stride: 16,
            count_at: 4,
            entries_at: 8,
            entry: 24,
            entry_entity_at: 8,
            skip_at: 0x33C,
            skip_bit: 4,
            item_count_at: 0x2B0,
            items_at: 0x160,
            items_most: 23,
            item_key_at: 0xA0,
            view_shift: 25,
            sub_shift: 23,
            sub_mask: 3,
            lod_lists_at: 0x28,
            lods: 4,
            list_entry: 4,
            record_count_at: 32,
        },
        frame_heaps: FrameHeapLayout {
            base: 0x77A_E310,
            state: 0x77A_E340,
            buffers: 0x77A_E1D0,
            buffer_stride: 0x18,
            buffer_slots: 3,
            sizes: 0x77A_E260,
            counts: 0x77A_E280,
            written_back: [1, 2, 3],
            cards: [4],
            gpupool: 0x77A_E390,
            gpupool_size: 0x77A_E398,
        },
        transient: TransientPagePool {
            pool_base: 0x75D_F1B8,
            pool_size: 0x75D_F1D0,
            page_count: 0x75D_F1C8,
            page_size: 0x75D_F1CC,
            batch_entries_at: 0x58,
            entry_next_at: 0x70,
            entry_freed_at: 0x68,
            page_next_at: 0x38,
            page_memory_at: 0x10,
            entry_taken_at: 0x60,
            page_next_taken_at: 0x30,
            page_at: 0x88,
            cursor_at: 0x90,
            left_at: 0x98,
            trim: 0x80,
            context_cmdbuf_at: 0x1_2780,
            submit_flag_at: 0xC,
            submit_flag: 1,
        },
        materials: MaterialConstantSlots {
            handles_at: 0x30,
            handle: 16,
            stamp_at: 8,
            block_count_at: 0,
            block_sizes_at: 24,
            params_at: 80,
            param_stride: 16,
            param_block_at: 8,
            param_kind_at: 12,
            param_constant: 3,
            table_slots_at: 3325,
            table_slot: 4,
            view_index_base: 0xA94_3AA8,
            bind_root_at: 0,
            bind_view_at: 1,
            bind_textures_at: 2,
            no_root_constant: 0xFF,
        },
        record_pool: RecordPoolLayout {
            rebuild_at: 16,
            index_mask: 0x3F_FFFF,
            pool: 0x8F2_37C8,
            records_at: 16,
            stride_at: 32,
            record: 48,
        },
        draw_record_at: 0x60,
        draw_record: 92,
    }),
    view_entry_fill: Some(ViewEntryFill {
        function: GuestFunction { rva: 0x50E_B750, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        pools: 0xABB_E7C0,
        pool_type_at: 0x30,
        pool_base_at: 0,
        pool_stride_at: 8,
        pool_generations_at: 0x28,
        map_groups: 0x876_FC48,
        map_count: 0x876_FC4C,
        map_table: 0x876_FC50,
        readers: 0x8D7_A9B0,
    }),
    reflections: Some(reflections::SITES),
    rain_height_range: Some(RainVolumeHeights {
        prepare: GuestFunction { rva: 0x200_E050, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x38], rip_relative: &[] },
        reads: [
            GuestCall { rva: 0x359_DEFD, bytes: [0xE8, 0x2E, 0xB5, 0xC0, 0xFD] },
            GuestCall { rva: 0x359_DF10, bytes: [0xE8, 0x1B, 0xB5, 0xC0, 0xFD] },
        ],
        range_at: 0xF50,
    }),
    population: Some(PopulationDensity {
        ambient_peds: DensityExit { rva: 0x4ED_4F08, old: [0xC5, 0xFA, 0x59, 0x05, 0x60, 0x09, 0xF0, 0x01] },
        scenario_peds: DensityExit { rva: 0xE_9F48, old: [0xC5, 0xFA, 0x59, 0x05, 0x28, 0xB9, 0xCE, 0x06] },
        vehicles: DensityExit { rva: 0x513_F348, old: [0xC5, 0xFA, 0x5D, 0x05, 0xCC, 0x89, 0x36, 0x05] },
        parked_vehicles: DensityExit { rva: 0x4F5_66C0, old: [0xC5, 0xFA, 0x59, 0x05, 0x74, 0x16, 0x55, 0x05] },
    }),
    weather: Some(crate::weather::TitleWeather {
        update: GuestFunction {
            rva: 0x237_0F50,
            entry: &[0x56, 0x48, 0x83, 0xEC, 0x50],
            rip_relative: &[],
        },
        hold_elapsed: GuestFunction {
            rva: 0x237_10A0,
            entry: &[0x56, 0x48, 0x83, 0xEC, 0x40],
            rip_relative: &[],
        },
        drop_persistent: GuestFunction {
            rva: 0x3EB_8510,
            entry: &[0x8B, 0x0D, 0xB6, 0xDC, 0xC8, 0x06],
            rip_relative: &[2],
        },
        drop_forced: GuestFunction {
            rva: 0x237_0E70,
            entry: &[0x48, 0x83, 0xEC, 0x28, 0xC5, 0xF0, 0x57, 0xC9],
            rip_relative: &[],
        },
        clock: 0xAB5_CDC0,
        forced: 0xAB4_61CC,
        frozen: 0xAB4_61D0,
        hold_until: 0xAB4_61C8,
        timed_target: 0xAB4_61B0,
        scripted: 0xAB4_61E8,
        dynamic_off: 0x751_B110,
        pins: WEATHER_PINS,
        save_slots: "SARC",
    }),
    speech: Some(SpeechProbes {
        line_play: GuestFunction { rva: 0x1AA_9BB0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
        prepare_sound: GuestFunction { rva: 0x2A9_B810, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54], rip_relative: &[] },
        prepare_with_dsp: GuestFunction { rva: 0x2A9_C100, entry: &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53], rip_relative: &[] },
    }),
    pad_effects: Some(PadEffects {
        apply_entry: 0x65F_1CF0,
        apply: GuestFunction { rva: 0xC1_6250, entry: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53], rip_relative: &[] },
        classes: 0x65F_0A90,
        class_stride: 0x20,
        value_bytes: &[8, 8, 0, 8, 8, 8, 8, 16, 8, 16, 8],
        throttle_notch: Some(ThrottleNotch {
            call: GuestCall { rva: 0xD1_AB6A, bytes: [0xE8, 0xA1, 0x09, 0x00, 0x00] },
            producer: GuestFunction {
                rva: 0xD1_B510,
                entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53],
                rip_relative: &[],
            },
            name_load: 0xD1_B5C4,
            source: 0x737E_6262,
            source_type: 0xBDD7_E983,
            ped_vehicle: GuestFunction {
                rva: 0x4DD_7540,
                entry: &[0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00],
                rip_relative: &[],
            },
            vehicle_flags: GuestFunction {
                rva: 0x4EC_2D10,
                entry: &[0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x04, 0x00],
                rip_relative: &[],
            },
            vehicle_gears: GuestFunction {
                rva: 0x4E2_4670,
                entry: &[0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x04, 0x00],
                rip_relative: &[],
            },
            control_mode: GuestFunction { rva: 0x74_F3B0, entry: &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x31, 0xD2], rip_relative: &[] },
            chooser: GuestFunction {
                rva: 0xD1_BC90,
                entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53],
                rip_relative: &[],
            },
            gate: GuestFunction { rva: 0xD1_BAB0, entry: &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x89, 0xCE, 0x45, 0x84, 0xC0], rip_relative: &[] },
            find: GuestFunction {
                rva: 0xD1_B0B0,
                entry: &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8D, 0x79, 0x08],
                rip_relative: &[],
            },
            get: GuestFunction {
                rva: 0xD1_B010,
                entry: &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8D, 0x71, 0x08],
                rip_relative: &[],
            },
        }),
    }),
    mouse: Some(MouseHooks {
        look: MouseLook {
            look_pull: GuestFunction { rva: 0xE4_E3D0, entry: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53], rip_relative: &[] },
            heading_at: 0x00,
            pitch_at: 0x04,
            zoom_at: 0x30,
            weight_at: 0x8C,
            time_at: 0x90,
            flag_at: 0x94,
            engine_clock: 0xABB_EF40,
            frontend: 0x984_8C01,
            user_pause: 0xABB_E2E0,
            menu_pause: 0xABB_E2E1,
            system_pause: 0x744_6278,
            other_pause: 0x745_3ED0,
            modal_manager: 0x9E2_4DF8,
            modal_count_at: 0x14,
            local_player: 0xAB5_6E38,
        },
        turn_limit: Some(PatchedLoad { rva: 0x87_52D4, old: &[0x0F, 0x87, 0x26, 0x03, 0, 0], new: &[0x90; 6] }),
        hud: MouseHud {
            manager: 0x999_ABD8,
            entries_at: 0x20,
            count_at: 0x28,
            state_slot: 0x28,
            state_function: 0x4DF_8430,
            state_at: 0x3A,
            shown_state: 2,
            suppress_at: 0x38,
            visibility_at: 0x34,
            pause_menu: 0x01C4_6AD2,
            shop_menu: 0x4CE0_2008,
            weapon_wheel: 0x2C79_0E9C,
        },
        map: MouseMap {
            manager: 0x74F_C260,
            handler_vtable: 0x61B_AE50,
            update: GuestFunction { rva: 0x232_2EA0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], rip_relative: &[] },
            bind_input: GuestFunction { rva: 0x232_3DF0, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40], rip_relative: &[] },
            unbind_input: GuestFunction {
                rva: 0x232_2A20,
                entry: &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x83, 0x79, 0x48, 0x00],
                rip_relative: &[],
            },
            destructor: GuestFunction { rva: 0x232_2DC0, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28], rip_relative: &[] },
            get_camera_site: 0x232_2EC3,
            get_camera: 0x232_4020,
            center_cursor_site: 0x232_3392,
            add_target_delta: GuestFunction { rva: 0x22D_AAC0, entry: &[0x56, 0x48, 0x83, 0xEC, 0x60], rip_relative: &[] },
            zoom_step_pivot: GuestFunction {
                rva: 0x22D_AF20,
                entry: &[0x48, 0x83, 0xEC, 0x28, 0x48, 0x83, 0xB9, 0xC0, 0x01, 0x00, 0x00, 0x00],
                rip_relative: &[],
            },
            screen_to_world: GuestFunction { rva: 0x22D_A8C0, entry: &[0x56, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x89, 0xCE], rip_relative: &[] },
            set_interior_mode: GuestFunction { rva: 0x22D_A980, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48], rip_relative: &[] },
            on_drag_post: GuestFunction { rva: 0x22C_9BE0, entry: &[0x56, 0x48, 0x83, 0xEC, 0x40, 0xC4, 0xE2, 0x79], rip_relative: &[] },
            set_cursor_norm: GuestFunction { rva: 0x232_46D0, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x50, 0xC5], rip_relative: &[] },
            init_cursor: GuestFunction { rva: 0x232_4060, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x48, 0x48, 0x89], rip_relative: &[] },
            set_cursor_active: GuestFunction { rva: 0x232_40C0, entry: &[0x48, 0x81, 0xC1, 0x59, 0x01, 0x00, 0x00, 0x45], rip_relative: &[] },
            mark_panned: GuestFunction { rva: 0x232_4120, entry: &[0x38, 0x91, 0x5B, 0x01, 0x00, 0x00, 0x75, 0x01], rip_relative: &[] },
            reset_idle: GuestFunction { rva: 0x22D_DFC0, entry: &[0xC7, 0x81, 0xB8, 0x04, 0x00, 0x00, 0x00, 0x00], rip_relative: &[] },
        },
        menus: MouseMenus {
            screens_loop: GuestFunction { rva: 0x22B_F310, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20], rip_relative: &[] },
            widget_bounds: GuestFunction { rva: 0x108_ABF0, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x48], rip_relative: &[] },
            controller_focusable: GuestFunction { rva: 0x232_F250, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8D], rip_relative: &[] },
            manager_focusable: GuestFunction { rva: 0x2A2_95F0, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8D], rip_relative: &[] },
            dynamic_list: GuestFunction { rva: 0x8E_84E0, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8D], rip_relative: &[] },
            list_item_id: GuestFunction { rva: 0x2A2_BC50, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x89, 0xD6], rip_relative: &[] },
            controller_process_focus: GuestFunction {
                rva: 0x232_E580,
                entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57],
                rip_relative: &[],
            },
            controller_set_target: GuestFunction { rva: 0x232_F300, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], rip_relative: &[] },
            manager_process_focus: GuestFunction { rva: 0x2A2_8670, entry: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53], rip_relative: &[] },
            manager_set_target: GuestFunction { rva: 0x2A2_8820, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57], rip_relative: &[] },
        },
        gestures: StickGestures {
            controls_count: 0xAB7_7BD4,
            controls: 0xAB7_7BD8,
            control_size: 0x160,
            control_hash_at: 0x128,
            sources: 0xAB7_7E80,
            group_size: 0x790,
            records_at: 0x10,
            record_size: 0x78,
            lists_at: [(0x0C, 0x10), (0x1C, 0x20)],
            mapping_control_at: 0x18,
            mapping_active_at: 0x41,
            right_stick: [0x3012, 0x3013],
            gestures: &[
                0xBD20_44F6,
                0x1AAA_E62A,
                0x4FD4_E558,
                0x95F2_F193,
                0x39CE_21F8,
                0x4B91_C57F,
            ],
        },
        zoom: Some(StickZoom {
            source: 0x3011,
            zoom: &[0x7ABC_6A66, 0xA5BD_CD3C, 0x4305_93AA],
            movement: &[0xFDA8_3190, 0x8FD0_15D8, 0xD277_82E3, 0x8A81_C00C],
        }),
    }),
    prompts: Some(PromptHooks {
        builder_slot: 0x62F_3388,
        definition: GuestFunction { rva: 0x58F_2B90, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x60], rip_relative: &[] },
        builder: GuestFunction {
            rva: 0x1A3_0040,
            entry: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40],
            rip_relative: &[],
        },
        assign_text: GuestFunction { rva: 0x0EB_BA60, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE], rip_relative: &[] },
    }),
    seat: Some(SeatLayout {
        local_player: 0xAB5_6E38,
        entity_type_at: 0x30,
        entity_handle_at: 0x9C,
        ped_type: 3,
        vehicle_type: 2,
        handle_index: 0x1_FFFF,
        handle_kind: 0x3E_0000,
        kind_shift: 17,
        ped_kind: 0x6_0000,
        vehicle_kind: 0x4_0000,
        ped_stride: 0xABB_EECC,
        ped_map: 0xABB_EED8,
        ped_pools: 0xABB_EEE8,
        in_vehicle: 0x47,
        in_vehicle_flags_at: 0x10,
        in_vehicle_bit: 0x20,
        in_vehicle_at: 0x898,
        boarded: 0x46,
        boarded_flag_at: 0xDB2,
        boarded_at: 0xDA0,
        registry: 0xABB_F3B0,
        registry_stride: 0x238,
        registry_count_at: 0x14,
        registry_seats_at: 0x77,
        registry_map_at: 0x20,
        registry_pools_at: 0x30,
        seats_at: 0x40,
        driver_seat_at: 0,
        seat_refs_at: 0x44,
        ped_pool: 0xABB_6918,
        ped_pool_other: 0xABB_E7D8,
        pool_storage_at: 0,
        pool_size_at: 8,
        pool_flags_at: 0x28,
        pool_mask_at: 0x30,
        flag_generation: 0x07FE_0000,
        ref_generation: 0xFFFE_0000,
        model_at: 0x20,
        model_kind_at: 0x99,
        vehicle_model: 5,
        model_type_at: 0x1DC,
        aircraft_types: 0x62,
        boat_types: 0x0E00,
    }),
    camera_guards: &[
        CameraGuard { state: CameraVignette::Aim, branch: 0x49_6ab6, resume: 0x49_6adf },
        CameraGuard { state: CameraVignette::Speed, branch: 0x49_6b51, resume: 0x49_6b96 },
    ],
    map_stage: Some(MapCursorStage {
        cursor_px_site: 0x232_46FC,
        cursor_px: 0x232_4770,
        viewport_cursor_site: 0x232_4757,
        viewport_cursor: 0x2A7_EBE0,
        hover_site: 0x232_3009,
        hover: 0x232_4D50,
        pick_site: 0x232_4198,
        pick: 0x22D_A890,
        world_site: 0x232_4F38,
        world: 0x2A7_EB60,
        cursor_get: GuestFunction { rva: 0x232_40D0, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30], rip_relative: &[] },
        cursor_norm_get: GuestFunction { rva: 0x232_4330, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30], rip_relative: &[] },
        screen_source: GuestFunction { rva: 0x232_43C0, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28], rip_relative: &[] },
        screen_size: GuestFunction { rva: 0x22D_A840, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30], rip_relative: &[] },
    }),
    wide_ui: Some(WideUiSites {
        view_update: GuestFunction {
            rva: 0x13C_C090,
            entry: &[0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xC8, 0x00, 0x00, 0x00],
            rip_relative: &[],
        },
        scale_mode_read: (0x13C_C16F, [0x8B, 0x86, 0xF0, 0x00, 0x00, 0x00, 0x48, 0x83, 0xF8, 0x03]),
        scale_mode_at: 0xF0,
        viewport_at: 0xB0,
        scissor_at: 0xC0,
        viewport_flags_at: 0xD0,
        canvas_layout: GuestFunction { rva: 0x12A_4FB0, entry: &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53], rip_relative: &[] },
        design_site: 0x12A_5002,
        design_getter: 0x7B_CD50,
        fit_at: 0xE8,
        fit_cast: GuestFunction { rva: 0x7B_D780, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28], rip_relative: &[] },
        fit_mode_at: 0x1C,
        design_at: 0x98,
        own_design_at: 0x155,
    }),
    camera_center: Some(CameraCenter {
        call_site: 0x7C_5EE1,
        update: 0xB6_9900,
        heading_at: 0xD8,
        pitch_at: 0xE0,
        output_at: 0xE8,
        output_copy_at: 0xF0,
        springs_at: [0x48, 0x64, 0x80, 0x9C],
        blend_at: 0x178,
    }),
    native_actions: Some(native_actions::SITES),
}];

const WEATHER_PINS: &[crate::weather::Pin] = {
    use crate::weather::Pin;
    &[
        Pin {
            rva: 0x237_0F55,
            bytes: &[0x83, 0x3D, 0xB4, 0xA1, 0x1A, 0x05, 0x00],
            disp_at: 2,
            names: 0x751_B110,
        },
        Pin {
            rva: 0x237_0F62,
            bytes: &[0x80, 0x3D, 0x67, 0x52, 0x7D, 0x08, 0x00],
            disp_at: 2,
            names: 0xAB4_61D0,
        },
        Pin {
            rva: 0x237_0F8E,
            bytes: &[0xE8, 0xDD, 0xF9, 0xFF, 0xFF],
            disp_at: 1,
            names: 0x237_0970,
        },
        Pin {
            rva: 0x237_0F9B,
            bytes: &[0x83, 0x3D, 0x2A, 0x52, 0x7D, 0x08, 0x00],
            disp_at: 2,
            names: 0xAB4_61CC,
        },
        Pin {
            rva: 0x237_1038,
            bytes: &[0xC5, 0xFC, 0x10, 0x05, 0x80, 0xBD, 0x7E, 0x08],
            disp_at: 4,
            names: 0xAB5_CDC0,
        },
        Pin {
            rva: 0x237_104C,
            bytes: &[0xE8, 0x4F, 0x00, 0x00, 0x00],
            disp_at: 1,
            names: 0x237_10A0,
        },
        Pin {
            rva: 0x237_1055,
            bytes: &[0xC7, 0x05, 0x69, 0x51, 0x7D, 0x08, 0x00, 0x00, 0x00, 0x00],
            disp_at: 2,
            names: 0xAB4_61C8,
        },
        Pin {
            rva: 0x237_0976,
            bytes: &[0x8B, 0x05, 0x6C, 0x58, 0x7D, 0x08],
            disp_at: 2,
            names: 0xAB4_61E8,
        },
        Pin {
            rva: 0x237_098C,
            bytes: &[0x8B, 0x35, 0x5A, 0x58, 0x7D, 0x08],
            disp_at: 2,
            names: 0xAB4_61EC,
        },
        Pin {
            rva: 0x237_1B69,
            bytes: &[0x8B, 0x0D, 0x41, 0x46, 0x7D, 0x08],
            disp_at: 2,
            names: 0xAB4_61B0,
        },
        Pin {
            rva: 0x237_0ECF,
            bytes: &[0x89, 0x0D, 0xDB, 0x52, 0x7D, 0x08],
            disp_at: 2,
            names: 0xAB4_61B0,
        },
        Pin {
            rva: 0x237_10DF,
            bytes: &[0x8B, 0x35, 0xE3, 0x50, 0x7D, 0x08],
            disp_at: 2,
            names: 0xAB4_61C8,
        },
        Pin {
            rva: 0x3EB_8510,
            bytes: &[0x8B, 0x0D, 0xB6, 0xDC, 0xC8, 0x06],
            disp_at: 2,
            names: 0xAB4_61CC,
        },
        Pin {
            rva: 0x3EB_851C,
            bytes: &[0xE9, 0xEF, 0x86, 0x4B, 0xFE],
            disp_at: 1,
            names: 0x237_0C10,
        },
        Pin {
            rva: 0x237_0CA1,
            bytes: &[0xE8, 0xCA, 0x01, 0x00, 0x00],
            disp_at: 1,
            names: 0x237_0E70,
        },
        Pin {
            rva: 0x237_0E80,
            bytes: &[0xC7, 0x05, 0x42, 0x53, 0x7D, 0x08, 0xFF, 0xFF, 0xFF, 0xFF],
            disp_at: 2,
            names: 0xAB4_61CC,
        },
        Pin {
            rva: 0x237_0E8A,
            bytes: &[0xE8, 0x21, 0x00, 0x00, 0x00],
            disp_at: 1,
            names: 0x237_0EB0,
        },
        Pin {
            rva: 0x237_0E8F,
            bytes: &[0xC6, 0x05, 0x3A, 0x53, 0x7D, 0x08, 0x00],
            disp_at: 2,
            names: 0xAB4_61D0,
        },
    ]
};

pub fn find_build_hooks(blake3_hex: &str) -> Option<&'static BuildHooks> {
    BUILD_HOOKS.iter().find(|h| h.blake3.eq_ignore_ascii_case(blake3_hex))
}
