// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::schema::{Choice, Data, Field, Form, Int, Record, Shape, field, variant};

const RVA: Shape = Shape::Int(Int::USIZE);
const COUNT: Shape = Shape::Int(Int::USIZE);
const BYTE: Shape = Shape::Int(Int::U8);
const BYTES: Shape = Shape::SliceOf(&BYTE);
const TABLE: Shape = Shape::IndexOf("subrender.tables");
const COPY: &str = "Debug, Clone, Copy";
const COPY_EQ: &str = "Debug, Clone, Copy, PartialEq, Eq";

pub const GUEST_FUNCTION: Record = Record {
    form: Form::Struct("crate::hooks::GuestFunction"),
    doc: "A guest function the engine detours or replaces.",
    derives: COPY,
    fields: &[
        field("rva", RVA, "RVA of its first instruction."),
        field("entry", BYTES, "The whole instructions at its entry."),
        field("rip_relative", Shape::SliceOf(&COUNT), "Offsets in `entry` of RIP-relative displacements."),
    ],
};

pub const GUEST_CALL: Record = Record {
    form: Form::Struct("crate::mips::GuestCall"),
    doc: "A direct `call rel32` of the guest's code: where it sits and its five bytes in the build.",
    derives: COPY,
    fields: &[
        field("rva", RVA, "RVA of the call instruction."),
        field("bytes", Shape::ArrayOf(&BYTE, 5), "The instruction as the unmodified build has it: `E8` and its displacement."),
    ],
};

const CODE_RANGE: Record = Record {
    form: Form::Struct("crate::task_graph::CodeRange"),
    doc: "Instructions checked as one range before redirecting the graph join.",
    derives: COPY,
    fields: &[
        field("rva", RVA, "First instruction relative to the image."),
        field("bytes", BYTES, "Expected bytes in the mapped image."),
    ],
};

pub const TASK_GRAPH: Record = Record {
    form: Form::Struct("crate::task_graph::TaskGraph"),
    doc: "Graph completion and ready queues of a known executable.",
    derives: COPY,
    fields: &[
        field("blake3", Shape::BuildDigest, "Digest of the original executable."),
        field("finish", Shape::Keyed(&CODE_RANGE), "Graph join, including the completion check and wait."),
        field("frame_call", Shape::Keyed(&CODE_RANGE), "Call from the frame loop that identifies its thread."),
        field("signal", Shape::Keyed(&CODE_RANGE), "Pool routine taking a target number of active workers."),
        field("pools", RVA, "Base of the pool descriptors."),
        field("layout", Shape::Sections(&CODE_RANGE, Some(5)), "Instructions defining pool, worker and queue layout."),
    ],
};

const VIEW_TEXTURE_SOURCE: Choice = Choice {
    path: "crate::mips::ViewTextureSource",
    doc: "Where a CPU view fill finds the texture it exposes.",
    derives: COPY,
    variants: &[
        variant("global", Data::Tuple(&[RVA]), "In the guest global at this RVA."),
        variant(
            "getter",
            Data::Named(&[
                field("call", RVA, "RVA of the accessor, which takes no argument."),
                field(
                    "thrice",
                    Shape::Bool,
                    "The guest calls it three times: to see whether there is a texture, to take it, then to \
                     read the blend mode that picks the layout.",
                ),
            ]),
            "From an accessor of the guest.",
        ),
    ],
};

const VIEW_LAYOUT_ENTRY: Choice = Choice {
    path: "crate::mips::ViewLayoutEntry",
    doc: "The entry of the guest's table of 20 CPU view layouts that a fill assigns; a texture in blend \
          mode 9 takes the entry ten places further on.",
    derives: COPY,
    variants: &[
        variant("fixed", Data::Tuple(&[COUNT]), "Always this entry."),
        variant(
            "by_height",
            Data::Named(&[
                field("height", Shape::Int(Int::U16), "The constant the guest compares the view's height with."),
                field("at", COUNT, "The entry when the comparison holds."),
                field("otherwise", COUNT, "The entry when it does not."),
            ]),
            "One of two entries, by a comparison of the view's height in the guest's code.",
        ),
    ],
};

const CPU_VIEW_FILL: Record = Record {
    form: Form::Struct("crate::mips::CpuViewFill"),
    doc: "A guest function that fills a CPU sampling view, replaced whole. The view holds the address of \
          its texels at +8, `width | height << 32` at +16 and its layout object at +24.",
    derives: COPY,
    fields: &[
        field("function", Shape::Keyed(&GUEST_FUNCTION), "The fill function and its entry bytes."),
        field("view", RVA, "RVA of the view it fills."),
        field("texture", Shape::Choice(&VIEW_TEXTURE_SOURCE), "Where the texture comes from."),
        field("layout", Shape::Choice(&VIEW_LAYOUT_ENTRY), "The layout entry the view gets."),
    ],
};

const MIP_STREAM_CALLS: Record = Record {
    form: Form::Struct("crate::mips::MipStreamCalls"),
    doc: "RVAs of the guest functions the streamed texture replacements call. Each doc gives the \
          arguments in call order, then what comes back.",
    derives: COPY,
    fields: &[
        field(
            "pool_release",
            RVA,
            "(bytes): takes bytes off the streaming pool's count under the pager's lock, and breaks into \
             the debugger if the count would go below zero.",
        ),
        field("round_size", RVA, "(bytes) → the bytes an allocation of levels really takes."),
        field("file_offset", RVA, "(texture info, level entry) → where the level starts in its file."),
        field("file_object", RVA, "(file index) → the file object."),
        field("read", RVA, "(file, offset, destination, offset in the destination, size): a streamed read."),
        field("issued_seq", RVA, "() → the last stream sequence number issued."),
        field(
            "create_texture",
            RVA,
            "(owner, description, cpu, map, placement, binding, gpu, clear, packing, existing) → texture.",
        ),
        field("name_hash", RVA, "(texture info) → the 64-bit hash of the texture's name."),
        field(
            "take_storage",
            RVA,
            "(texture, source): hands the storage of one texture to the other, or frees it later.",
        ),
        field("release_ref", RVA, "(texture): drops one reference."),
        field("set_min_mip", RVA, "(texture, mode, first level): sets the first level the texture exposes."),
        field("slot_set_min_mip", RVA, "(slot index, first level): the same, through a slot."),
        field("level_bytes", RVA, "(class key, level entry) → bytes of the level."),
        field("requested_bytes", RVA, "(class key, slot index) → bytes the slot asks for."),
        field("push_free", RVA, "(texture info): puts its slot on the free list."),
        field(
            "d3d_desc",
            RVA,
            "(out, description, binding, blending allowed): writes the console's 56-byte resource \
             description.",
        ),
        field("view_alloc", RVA, "(&slot): takes a descriptor slot."),
        field("create_srv", RVA, "(resource, view description, slot): makes a shader resource view."),
        field(
            "view_desc",
            RVA,
            "(out, view description): codes a 40-byte view description as the 16 doublewords the \
             device's method 0x230 takes.",
        ),
        field(
            "create_placed_srv",
            RVA,
            "(resource description, view description, slot): method 0x230, then the record is published.",
        ),
        field("publish_record", RVA, "(slot): publishes the record to the samplers' heap."),
        field("dict_ready", RVA, "(dictionary) → true once it is loaded."),
        field("texture_by_hash", RVA, "(dictionary, hash) → texture."),
        field("readback_item", RVA, "(texture) → the readback item of its level 0."),
        field("item_free_dest", RVA, "(item): frees the copy destination it holds at +0x50."),
        field("item_free", RVA, "(item): its destructor, entry +8 of its virtual table."),
        field("bits_per_element", RVA, "(format) → bits of one element."),
        field(
            "linear_offset",
            RVA,
            "Entry +24 of the layout object's virtual table: an item in plain image mode reads its rows \
             through it.",
        ),
        field(
            "tls_init",
            RVA,
            "(): prepares the calling thread's static TLS block, its byte +8 at 0, which the guest checks \
             before it uses a readback item.",
        ),
        field("place_base", RVA, "(object, &map): places a resource."),
        field("needs_state_track", RVA, "(binding) → whether the resource needs its state tracked."),
        field("alloc_state_track", RVA, "(texture, levels, slices, binding): allocates that tracking."),
        field("plain_size", RVA, "(description) → bytes of every level, times the number of slices."),
        field("create_resource", RVA, "(texture, placement) → whether the resource was made."),
        field("view_init", RVA, "(view): sets the virtual table of the view object."),
        field("view_params_clamp", RVA, "(texture, packed out, parameters): clamps view parameters to the texture."),
        field("cpu_address_of", RVA, "(memory, resource) → CPU address."),
        field("release_parts", RVA, "(parts): releases them."),
        field("readback_sync_level", RVA, "(texture, level, copy out) → item: reads one level back at once."),
        field("new16", RVA, "(bytes) → memory aligned on 16 bytes."),
        field("item_free_source", RVA, "(item): frees its +0x18 once copied (byte +0x49)."),
        field(
            "array_reserve",
            RVA,
            "(array, count): makes room in a pointer array, laid out as its capacity at +0, its count at \
             +4 and its items at +8.",
        ),
        field("row_pitch", RVA, "(width, format, level) → bytes of a row."),
        field("slice_pitch", RVA, "(description, level) → bytes of a slice."),
        field("level_extent", RVA, "(extent, format, level) → the level's extent."),
        field("level_depth", RVA, "(depth, dimension, level) → the level's depth."),
        field(
            "archetype_drawable",
            RVA,
            "(archetype) → its drawable, looked up by its kind (+132) and its index (+88); 0 until it is \
             loaded.",
        ),
        field("alloc_aligned", RVA, "(alignment, bytes) → memory from the calling thread's allocator."),
        field("free", RVA, "(memory): frees what that allocator gave."),
    ],
};

const MIP_STREAM_GLOBALS: Record = Record {
    form: Form::Struct("crate::mips::MipStreamGlobals"),
    doc: "The guest globals the streamed texture replacements read, by RVA, and the one name hash they \
          compare with. Five of them hold the single streamed texture the CPU reads back.",
    derives: COPY,
    fields: &[
        field("classes", RVA, "The array of 56-byte texture classes itself."),
        field("slots", RVA, "A pointer to the 16-byte slots."),
        field("jobs_pending", RVA, "The list of jobs that wait."),
        field("jobs_reading", RVA, "The list of jobs being read."),
        field("jobs_reading_tail", RVA, "The tail of that list."),
        field(
            "tracked",
            RVA,
            "A u16 bound: a texture owns a resource object when its field +0x12, minus 1, is below it.",
        ),
        field("readback_done", RVA, "A byte set once the readback is done."),
        field("readback_dict", RVA, "A u32: the dictionary the read back texture belongs to."),
        field("readback_texture", RVA, "A pointer to that texture."),
        field("readback_item", RVA, "A pointer to its readback item."),
        field("readback_table", RVA, "Its texels as the CPU reads them, 16 bytes each."),
        field(
            "readback_hash",
            Shape::Int(Int::U64),
            "The name hash the guest finds that texture by: an immediate of its code, a value and not an \
             offset.",
        ),
        field("tls_index", RVA, "The guest's static TLS slot, a u32."),
        field("loaded_vtable", RVA, "The virtual table of a loaded texture."),
        field("view_params_all", RVA, "The 16 bytes of view parameters that expose every level and slice."),
        field("virtual_free", RVA, "The import slot of `VirtualFree`."),
        field("view_layouts", RVA, "The table of 20 CPU view layouts."),
        field("layout_vtable", RVA, "The virtual table of the layout object."),
        field("default_view", RVA, "The texture view an object gets when its texture is missing."),
        field(
            "files",
            RVA,
            "Pointers to the level file records, indexed by byte +4 of a texture info. A record is 56 \
             bytes: its 8-byte texture infos at +0, the hash of the file's path at +36.",
        ),
    ],
};

const fn replaced(key: &'static str, doc: &'static str) -> Field {
    field(key, Shape::Keyed(&GUEST_FUNCTION), doc)
}

pub const MIP_STREAM_PATCH: Record = Record {
    form: Form::Struct("crate::mips::MipStreamPatch"),
    doc: "How the engine takes over the guest's streamed texture levels in one exact executable: the \
          guest functions it replaces whole, the two calls it redirects, and the guest functions and \
          globals its replacements use. Addresses are RVAs; each replaced function carries its entry \
          bytes, compared before the jump is written. Arguments are given in call order.",
    derives: COPY,
    fields: &[
        field("blake3", Shape::BuildDigest, "BLAKE3 digest of the unmodified executable, in lowercase hex."),
        replaced(
            "residency_update",
            "Updates the resident levels of a streamed texture for one job and returns the stream \
             sequence number it issued. Replaced with the helpers only it calls: the level checks, the \
             texture made over a fresh range, the level drops, and the release of a fresh range a drop \
             reaches.",
        ),
        replaced("release_levels", "(texture info, entry): releases levels."),
        replaced("release_ready", "(class key, levels, old memory) → whether the release may go ahead."),
        replaced("drop_ready", "(texture info, levels) → whether the drop may go ahead."),
        replaced("swap_in", "(texture info, entry): puts new levels in place."),
        replaced(
            "slot_free_memory",
            "(texture info, address of the slot's texture field) → texture: frees a slot's memory; \
             replaced with the release of a fresh range.",
        ),
        replaced("gpu_address", "(texture) → its GPU address."),
        replaced("write_view", "(view, texture, parameters) → whether it wrote the texture's resource view."),
        replaced("rewrite_view", "(view, first level, mode): rewrites the level range of a view."),
        replaced("readback_once", "(): the single CPU readback of a texture found by its name hash."),
        replaced("init_loaded", "(texture, map) → texture: builds a loaded texture in place."),
        replaced("release", "(texture): releases a texture."),
        field("fills", Shape::Sections(&CPU_VIEW_FILL, Some(8)), "The eight CPU sampling view fills."),
        replaced(
            "bc_level0",
            "(texture) → block cache: reads level 0 of a block-compressed texture back at once.",
        ),
        replaced("wind_levels", "(entry): prepares the level readbacks of a wind entry."),
        replaced(
            "rows_from_memory",
            "(object): fills the doubleword rows of an archetype extension object from texture memory.",
        ),
        field(
            "ramp_address",
            Shape::Keyed(&GUEST_CALL),
            "In the CPU colour ramp sampler, which stays the guest's (4.3 KB of vector code), the call to \
             the function that gives the CPU address of a texture memory (memory, resource); redirected to \
             the engine.",
        ),
        field(
            "ramp_layout",
            Shape::Keyed(&GUEST_CALL),
            "In the same sampler, the call that makes a layout object from a description block; \
             redirected to the engine.",
        ),
        field("calls", Shape::Keyed(&MIP_STREAM_CALLS), "Guest functions the replacements call."),
        field("globals", Shape::Keyed(&MIP_STREAM_GLOBALS), "Guest globals the replacements read."),
    ],
};

const BY: Choice = Choice {
    path: "crate::subrender::By",
    doc: "What a per-thread table is indexed by.",
    derives: COPY_EQ,
    variants: &[
        variant("slot", Data::Unit, "The index byte plus the flag byte: six elements."),
        variant("worker", Data::Unit, "The index byte alone: five elements."),
        variant("thread", Data::Unit, "The thread's position among the recording threads: 0, 1, 2…"),
        variant("rank", Data::Unit, "The number of jobs in flight when a job is made."),
    ],
};

const ELEMENT_FILL: Choice = Choice {
    path: "crate::subrender::ElementFill",
    doc: "What an added element of a per-thread table starts as.",
    derives: COPY_EQ,
    variants: &[
        variant("zero", Data::Unit, "Zero bytes."),
        variant("ones", Data::Unit, "0xFF bytes: the guest's initialisers store −1."),
        variant(
            "copy",
            Data::Unit,
            "A copy of the build's last element, taken when the threads first start: no code has aimed at \
             that element alone yet, so it holds only what initialisers and loops over the whole table \
             wrote.",
        ),
    ],
};

const THREAD_TABLE: Record = Record {
    form: Form::Struct("crate::subrender::ThreadTable"),
    doc: "A static table of the guest with one element per recording thread, which the engine moves \
          where its added elements fit.",
    derives: COPY,
    fields: &[
        field("rva", RVA, "RVA of the table."),
        field("len", COUNT, "Its size in bytes."),
        field("stride", COUNT, "The size of one element."),
        field(
            "rows",
            Shape::SliceOf(&COUNT),
            "Offset of the first element of each row. Most tables have one row; the code reaches the \
             others from the first one's address.",
        ),
        field("by", Shape::Choice(&BY), "What the guest indexes it by."),
        field("fill", Shape::Choice(&ELEMENT_FILL), "What its added elements start as."),
        field("sites", Shape::Int(Int::U32), "How many instructions of the build address it."),
        field("extra", Shape::SliceOf(&Shape::Int(Int::U32)), "RVAs of instructions that reach it from a base outside it."),
        field(
            "fields",
            Shape::SliceOf(&Shape::Tuple(&[Shape::Int(Int::U32), Shape::Int(Int::I32)])),
            "32-bit displacements that reach it from a register holding an enclosing object that does not \
             move: (RVA, displacement).",
        ),
        field(
            "fix",
            Shape::SliceOf(&COUNT),
            "Offsets, inside an element, of pointers to that same element, to point at the copy instead.",
        ),
    ],
};

const PATCHED_INSTRUCTION: Record = Record {
    form: Form::Struct("crate::subrender::PatchedInstruction"),
    doc: "An instruction the engine patches in place.",
    derives: COPY,
    fields: &[
        field("rva", RVA, "RVA of the instruction."),
        field("old", BYTES, "Its bytes in the unmodified build."),
    ],
};

const ACT: Choice = Choice {
    path: "crate::subrender::Act",
    doc: "What the engine does for the added elements once the call that completes the build's last \
          element of an array (in rcx) returns.",
    derives: COPY_EQ,
    variants: &[
        variant("call", Data::Unit, "Makes the call again for each added element, with its address."),
        variant(
            "copy",
            Data::Unit,
            "Copies the last element into each added one, where the guest builds identical elements and \
             copies them itself (the viewports).",
        ),
    ],
};

const UNROLLED_LAST_CALL: Record = Record {
    form: Form::Struct("crate::subrender::UnrolledLastCall"),
    doc: "The last call of an unrolled sequence that builds or rewrites an array one element at a time, \
          five or six times over.",
    derives: COPY,
    fields: &[
        field("call", Shape::Keyed(&GUEST_CALL), "That call."),
        field("stride", COUNT, "The size of one element."),
        field("by", Shape::Choice(&BY), "What the array is indexed by."),
        field("act", Shape::Choice(&ACT), "What the engine does for the added elements."),
        field(
            "rows",
            Shape::SliceOf(&Shape::Int(Int::ISIZE)),
            "Offsets from the call's rcx to the last element of each array the sequence has just completed.",
        ),
        field(
            "into",
            Shape::Optional(&TABLE),
            "Index in `tables` of the array that receives the added elements, when rcx is a temporary the \
             guest copies from.",
        ),
    ],
};

const HEAP_VIEWPORTS: Record = Record {
    form: Form::Struct("crate::subrender::HeapViewports"),
    doc: "Per-slot viewports the guest allocates on its heap: seven identical ones, indexed by the \
          thread's slot, or by the next slot when the thread has a current viewport.",
    derives: COPY,
    fields: &[
        field("table", TABLE, "Index in `tables` of the array of pointers to them."),
        field("create", RVA, "RVA of the function after which the engine allocates the added threads' viewports."),
        field("refresh", RVA, "RVA of the function after which it copies the last viewport into the added ones."),
        field("allocate", RVA, "RVA of the guest's allocator aligned on 16 bytes (size → address)."),
        field("size", COUNT, "The size of one viewport."),
    ],
};

const ASYNC_COMPUTE_QUEUE: Record = Record {
    form: Form::Struct("crate::subrender::AsyncComputeQueue"),
    doc: "The asynchronous compute queue object, which ends with one event per slot. The engine grows \
          the object and makes the added events once its constructor returns.",
    derives: COPY,
    fields: &[
        field("alloc", Shape::Keyed(&PATCHED_INSTRUCTION), "`mov ecx, size` before the allocation."),
        field("free", Shape::Keyed(&PATCHED_INSTRUCTION), "`mov edx, size` before the sized free."),
        field("size", COUNT, "The object's size in the build."),
        field("construct", Shape::Keyed(&GUEST_CALL), "The call to its constructor, the object in rcx."),
        field("events_at", COUNT, "Offset of the event array."),
        field("event_create", RVA, "RVA of the factory of auto-reset events (→ handle)."),
    ],
};

const PARTICLE_MANAGER: Record = Record {
    form: Form::Struct("crate::subrender::ParticleManager"),
    doc: "The particle manager, which holds three per-worker arrays. The engine grows the object and \
          moves the arrays to its new end.",
    derives: COPY,
    fields: &[
        field("alloc", Shape::Keyed(&PATCHED_INSTRUCTION), "`mov ecx, size` before the allocation."),
        field("free", Shape::Keyed(&PATCHED_INSTRUCTION), "`mov edx, size` before the sized free."),
        field("size", COUNT, "The object's size in the build."),
        field("constructor", RVA, "RVA of its constructor."),
        field(
            "arrays",
            Shape::ArrayOf(&Shape::Tuple(&[COUNT, COUNT, BYTE]), 3),
            "Each array's offset, element size and fill byte.",
        ),
        field(
            "uses",
            Shape::SliceOf(&Shape::Tuple(&[RVA, Shape::Below(3)])),
            "32-bit displacements that address one of the arrays: (RVA, which array).",
        ),
    ],
};

const GROWN_OBJECT: Record = Record {
    form: Form::Tuple,
    doc: "An object grown for the added elements.",
    derives: COPY,
    fields: &[
        field("site", Shape::Keyed(&PATCHED_INSTRUCTION), "The size operand at the allocation or at the sized free."),
        field("size", Shape::Int(Int::U32), "The size that holds the added elements."),
    ],
};

const PHASE_QUEUE: Record = Record {
    form: Form::Struct("crate::subrender::PhaseQueue"),
    doc: "How the guest hands its parallel render phases to the recording threads: the four calls the \
          engine redirects to order a wave and to raise its critical phases, the guest functions they \
          reach, the ring of queued tasks, the fields of a phase record, and the phases' weights before \
          they are measured. A queued task is a record whose first word is its phase record.",
    derives: COPY,
    fields: &[
        field(
            "wave_lock",
            Shape::Keyed(&GUEST_CALL),
            "In the function that starts the render phases, the call that locks the task queue before a \
             wave queued in the ring is handed out (the queue's mutex in rcx).",
        ),
        field(
            "wake",
            Shape::Keyed(&GUEST_CALL),
            "In the same function, the call that sets a recording thread's start event (in rcx) for the \
             first parallel task of a wave.",
        ),
        field(
            "pick_lock",
            Shape::Keyed(&GUEST_CALL),
            "In a recording thread's loop, the call that locks the task queue before the thread takes the \
             task at the ring's head.",
        ),
        field(
            "run",
            Shape::Keyed(&GUEST_CALL),
            "In the same loop, once the task is taken and its wait is over, the call that runs it: the task \
             in rcx, the thread's two contexts in rdx and r8.",
        ),
        field(
            "queue_lock",
            RVA,
            "RVA of the lock function both lock calls reach (the mutex in rcx).",
        ),
        field(
            "set_event",
            RVA,
            "RVA of the guest's event setter the wake call reaches (event → nonzero).",
        ),
        field(
            "run_task",
            RVA,
            "RVA of the task runner the run call reaches.",
        ),
        field(
            "ring",
            RVA,
            "RVA of the ring of queued task pointers; a null pointer ends a wave.",
        ),
        field("ring_len", COUNT, "Slots in the ring, a power of two."),
        field("ring_write", RVA, "RVA of the ring's write index (u32)."),
        field(
            "ring_read",
            RVA,
            "RVA of the ring's read index (u32); the head is the slot after it.",
        ),
        field("ring_count", RVA, "RVA of the count of queued slots (u32)."),
        field(
            "phase_wait",
            COUNT,
            "Offset in a phase record of its wait semaphore: null when the phase waits for nothing, \
             otherwise the phase may start once the semaphore's count (i32, first) is negative.",
        ),
        field(
            "phase_function",
            COUNT,
            "Offset in a phase record of its function's address.",
        ),
        field(
            "phase_id",
            COUNT,
            "Offset in a phase record of its number (u32).",
        ),
        field(
            "lighting",
            RVA,
            "RVA of the lighting phase's function: a critical phase.",
        ),
        field(
            "rt_bvh",
            Shape::Tuple(&[RVA, Shape::Int(Int::U32)]),
            "The ray tracing structures' build, a critical phase: its function's RVA and its number.",
        ),
        field(
            "weights",
            Shape::SliceOf(&Shape::Tuple(&[RVA, Shape::Int(Int::U32)])),
            "Weights in microseconds of the costly phase functions, by RVA, used until a phase is \
             measured; a function not listed weighs nothing.",
        ),
        field(
            "weights_by_id",
            Shape::SliceOf(&Shape::Tuple(&[
                RVA,
                Shape::Int(Int::U32),
                Shape::Int(Int::U32),
            ])),
            "Weights of a phase function for one phase number: (RVA, number, microseconds), before \
             `weights`.",
        ),
    ],
};

pub const RECORDING_THREAD_PATCH: Record = Record {
    form: Form::Struct("crate::subrender::RecordingThreadPatch"),
    doc: "How the engine adds recording threads to the five of one exact build: the per-thread tables \
          it moves, the instructions it patches, and the guest functions it calls or follows.",
    derives: COPY,
    fields: &[
        field("tables", Shape::Sections(&THREAD_TABLE, None), "The per-thread static tables."),
        field("wait_semaphores", TABLE, "Index in `tables` of the wait semaphores."),
        field("semaphore_create", RVA, "RVA of the semaphore factory (initial value → handle)."),
        field(
            "replay",
            Shape::SliceOf(&Shape::Tuple(&[RVA, Shape::Int(Int::U32)])),
            "Functions that update every slot when called outside a recording thread; the loader replays \
             them for the added slots. With 0 the function is called again once per added slot; otherwise \
             it writes only the first slot and sets these dirty bits in all of them, and the engine sets \
             the bits in the added slots' words.",
        ),
        field("dirty_words", TABLE, "Index in `tables` of the dirty words: three rows of one word per slot."),
        field("run_phases", RVA, "RVA of the function that starts the render phases; its first call starts the threads."),
        field(
            "count",
            Shape::Keyed(&PATCHED_INSTRUCTION),
            "`mov [count], 5`: the immediate is the last four bytes.",
        ),
        field(
            "index_store",
            Shape::Keyed(&PATCHED_INSTRUCTION),
            "`mov byte [rax + flag], 1` in the worker's loop, the thread's number in sil and its TLS block \
             in rax; rsi is dead after it.",
        ),
        field(
            "tag_index",
            Shape::Keyed(&PATCHED_INSTRUCTION),
            "`movzx r10d, byte [rax + index]` in the tagged wait: r10 becomes the waiter's tag minus one and \
             its semaphore number.",
        ),
        field(
            "rank_bounds",
            Shape::Sections(&PATCHED_INSTRUCTION, Some(3)),
            "`cmp reg, 4` against the highest rank that has a page reservation.",
        ),
        field("async_compute", Shape::Keyed(&PATCHED_INSTRUCTION), "`mov byte [asynchronous compute flag], 1`."),
        field("async_queue", Shape::Keyed(&ASYNC_COMPUTE_QUEUE), "The asynchronous compute queue object."),
        field(
            "context_slots",
            Shape::Keyed(&PATCHED_INSTRUCTION),
            "`mov byte [mask], 0x1F`, one bit per recording thread context. A context takes its queue slot \
             (+0x12300 of the context) from this mask when it is made, and one without a slot indexes \
             with −1; the mask is one byte, which caps the threads at eight.",
        ),
        field(
            "track_slots",
            Shape::Sections(&PATCHED_INSTRUCTION, Some(6)),
            "The six instructions that index a texture state record by queue slot. The record holds five \
             first-use pointers at +0 and five worker record pointers at +0x28. In order: the load of the \
             first kind into r12, its store from r12 and the clearing of the second kind (record r13, slot \
             rdi); then the load of the second kind into rbx, its store from rbx and the clearing of the \
             first kind (record r14, slot r12).",
        ),
        field(
            "shadow_views",
            Shape::Sections(&PATCHED_INSTRUCTION, Some(2)),
            "The two sites that pick this thread's depth target view for the shadows of local lights, in \
             an array `[12 rows][5]` of 16-byte {views, count} pairs indexed by the index byte. Each is \
             `mov rax, [rax + rdx]` (rax 16 times the index byte, rdx the row) followed by the load of \
             view rcx, into r12 at the first site and r15 at the second.",
        ),
        field("track_made", Shape::Keyed(&GUEST_CALL), "The call that clears a freshly allocated record, in rcx."),
        field(
            "built",
            Shape::Sections(&UNROLLED_LAST_CALL, None),
            "Last calls of the unrolled sequences that build per-thread arrays.",
        ),
        field("slot_viewports", Shape::Keyed(&HEAP_VIEWPORTS), "The per-slot viewports on the guest's heap."),
        field(
            "grown",
            Shape::Sections(&GROWN_OBJECT, None),
            "Objects that end, or are made to end, with a per-worker array: the size operand at the \
             allocation or at the sized free, and the size that holds the added elements.",
        ),
        field(
            "reset",
            Shape::Tuple(&[RVA, TABLE]),
            "A function that sets the build's five elements of a table to −1 one by one, and that table's \
             index in `tables`; the engine does the same for the added elements once it returns.",
        ),
        field("particles", Shape::Keyed(&PARTICLE_MANAGER), "The particle manager."),
        field("flag_at", COUNT, "Offset of the flag byte in the TLS block."),
        field("index_at", COUNT, "Offset of the index byte in the TLS block."),
        field(
            "added",
            BYTES,
            "Index bytes the added threads get, in order: consecutive, and high enough to land past all \
             the build keeps after the first row of any table.",
        ),
        field(
            "phases",
            Shape::Keyed(&PHASE_QUEUE),
            "How the guest hands the parallel render phases to the recording threads, for their order \
             and the priority of the critical ones.",
        ),
    ],
};
