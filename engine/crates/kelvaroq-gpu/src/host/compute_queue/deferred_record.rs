use super::recording::Recording;
use super::*;
use crate::host::vendor_profile::{self, Lever};
use crate::submission::barriers::{GlobalBarrier, TextureBarrier};
use crate::submission::record_workers;
use std::collections::{HashMap, VecDeque};
use std::panic::Location;
use std::sync::{Arc, Condvar, MutexGuard};
use windows::core::Interface;

pub(crate) type Call = Box<dyn Fn(&ID3D12GraphicsCommandList7) + Send>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pipe {
    Graphics,
    Compute,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arg {
    Srv,
    Cbv,
    Uav,
    Table,
}

#[derive(Clone, Copy)]
pub(super) struct Span {
    from: u32,
    count: u32,
}

pub(super) enum Command {
    Heaps(Vec<Option<ID3D12DescriptorHeap>>),
    InlineHeaps([Option<ID3D12DescriptorHeap>; 2], usize),
    Root(Pipe, ID3D12RootSignature),
    Pipeline(ID3D12PipelineState),
    View(Pipe, Arg, u32, u64),
    Constants(Pipe, u32, Span, u32),
    Word(Pipe, u32, u32, u32),
    Dispatch(u32, u32, u32),
    Draw(u32, u32, u32, u32),
    DrawIndexed(u32, u32, u32, i32, u32),
    Mesh(u32, u32, u32),
    Topology(i32),
    VertexBuffers(u32, Span),
    IndexBuffer(D3D12_INDEX_BUFFER_VIEW),
    Viewports(Span),
    Scissors(Span),
    BlendFactor(Option<[f32; 4]>),
    StencilRef(u32),
    DepthBounds(f32, f32),
    Global(GlobalBarrier),
    Barriers(Box<Enhanced>),
    LegacyBarriers(OwnedBarriers),
    Copy(ID3D12Resource, u64, ID3D12Resource, u64, u64),
    CopyTexture(OwnedCopy),
    Transition(ID3D12Resource, D3D12_RESOURCE_STATES, D3D12_RESOURCE_STATES),
    Marker(Vec<u16>),
    Call(Call),
}

impl Command {
    fn heaps(heaps: &[Option<ID3D12DescriptorHeap>], inline: bool) -> Self {
        if inline && heaps.len() <= 2 {
            let mut pair = [None, None];
            pair[..heaps.len()].clone_from_slice(heaps);
            Self::InlineHeaps(pair, heaps.len())
        } else {
            Self::Heaps(heaps.to_vec())
        }
    }

    pub(super) fn work(&self) -> u8 {
        use super::recording::work;
        match self {
            Command::Heaps(_)
            | Command::InlineHeaps(..)
            | Command::Root(..)
            | Command::Pipeline(_)
            | Command::View(..)
            | Command::Constants(..)
            | Command::Word(..)
            | Command::Topology(_)
            | Command::VertexBuffers(..)
            | Command::IndexBuffer(_)
            | Command::Viewports(_)
            | Command::Scissors(_)
            | Command::BlendFactor(_)
            | Command::StencilRef(_)
            | Command::DepthBounds(..) => 0,
            Command::Dispatch(..) | Command::Draw(..) | Command::DrawIndexed(..) | Command::Mesh(..) => work::DRAW,
            Command::Copy(..) | Command::CopyTexture(..) => work::COPY,
            Command::Global(_) | Command::Barriers(_) | Command::LegacyBarriers(_) | Command::Transition(..) => work::BARRIER,
            Command::Call(_) | Command::Marker(_) => work::OTHER,
        }
    }
}

pub(super) struct Enhanced {
    globals: Vec<GlobalBarrier>,
    textures: Vec<TextureBarrier>,
    _pins: Vec<ID3D12Resource>,
}

unsafe impl Send for Enhanced {}

impl Enhanced {
    pub(super) fn new(globals: &[GlobalBarrier], textures: &[TextureBarrier]) -> Self {
        let pins = textures
            .iter()
            .filter_map(|t| unsafe { ID3D12Resource::from_raw_borrowed(&t.resource) }.cloned())
            .collect();
        Self { globals: globals.to_vec(), textures: textures.to_vec(), _pins: pins }
    }
}

#[derive(Default)]
struct PipeReplay {
    signature: Option<ID3D12RootSignature>,
    params: HashMap<u32, RootParam>,
}

enum RootParam {
    View(Arg, u64),
    Constants(HashMap<u32, u32>),
}

impl PipeReplay {
    fn set_view(&mut self, kind: Arg, parameter: u32, value: u64) -> bool {
        if matches!(self.params.get(&parameter), Some(RootParam::View(old_kind, old_value)) if *old_kind == kind && *old_value == value) {
            return false;
        }
        self.params.insert(parameter, RootParam::View(kind, value));
        true
    }

    fn set_word(&mut self, parameter: u32, value: u32, offset: u32) -> bool {
        match self.params.get_mut(&parameter) {
            Some(RootParam::Constants(words)) if words.get(&offset) == Some(&value) => false,
            Some(RootParam::Constants(words)) => {
                words.insert(offset, value);
                true
            }
            _ => {
                self.params.insert(parameter, RootParam::Constants(HashMap::from([(offset, value)])));
                true
            }
        }
    }

    fn set_constants(&mut self, parameter: u32, values: &[u32], offset: u32) -> bool {
        let Ok(count) = u32::try_from(values.len()) else {
            self.params.remove(&parameter);
            return true;
        };
        if count > 0 && offset.checked_add(count - 1).is_none() {
            self.params.remove(&parameter);
            return true;
        }
        let unchanged = match self.params.get(&parameter) {
            Some(RootParam::Constants(words)) => values.iter().enumerate().all(|(i, value)| {
                words.get(&(offset + i as u32)) == Some(value)
            }),
            _ => false,
        };
        if unchanged {
            return false;
        }
        let entry = self.params.entry(parameter).or_insert_with(|| RootParam::Constants(HashMap::new()));
        if !matches!(entry, RootParam::Constants(_)) {
            *entry = RootParam::Constants(HashMap::new());
        }
        let RootParam::Constants(words) = entry else { unreachable!() };
        for (i, value) in values.iter().copied().enumerate() {
            words.insert(offset + i as u32, value);
        }
        true
    }

    fn clear(&mut self) {
        self.signature = None;
        self.params.clear();
    }

    fn clear_tables(&mut self) {
        self.params.retain(|_, value| !matches!(value, RootParam::View(Arg::Table, _)));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlendReplay {
    Null,
    Value([u32; 4]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VertexKey(u64, u32, u32);

#[derive(Clone, Copy, PartialEq, Eq)]
struct IndexKey(u64, u32, i32);

#[derive(Clone, Copy, PartialEq, Eq)]
struct ViewportKey([u32; 6]);

#[derive(Default)]
struct ReplayState {
    heaps: Option<Vec<Option<ID3D12DescriptorHeap>>>,
    graphics: PipeReplay,
    compute: PipeReplay,
    pipeline: Option<ID3D12PipelineState>,
    topology: Option<i32>,
    vertex: HashMap<u32, VertexKey>,
    index: Option<IndexKey>,
    viewports: Option<Vec<ViewportKey>>,
    scissors: Option<Vec<[i32; 4]>>,
    blend: Option<BlendReplay>,
    stencil: Option<u32>,
    depth: Option<(u32, u32)>,
}

impl ReplayState {
    fn pipe_mut(&mut self, pipe: Pipe) -> &mut PipeReplay {
        match pipe {
            Pipe::Graphics => &mut self.graphics,
            Pipe::Compute => &mut self.compute,
        }
    }

    fn heaps(&mut self, heaps: &[Option<ID3D12DescriptorHeap>]) -> bool {
        let same = self.heaps.as_ref().is_some_and(|old| {
            old.len() == heaps.len()
                && old.iter().zip(heaps).all(|(a, b)| {
                    a.as_ref().map(Interface::as_raw) == b.as_ref().map(Interface::as_raw)
                })
        });
        if same {
            return false;
        }
        let cached = self.heaps.get_or_insert_with(Vec::new);
        cached.clear();
        cached.extend_from_slice(heaps);
        // Only descriptor-table root arguments refer to the currently bound
        // heaps. Direct root descriptors and root constants survive a heap
        // change and remain valid cache entries.
        self.graphics.clear_tables();
        self.compute.clear_tables();
        true
    }

    fn root(&mut self, pipe: Pipe, root: &ID3D12RootSignature) -> bool {
        let state = self.pipe_mut(pipe);
        if state.signature.as_ref().is_some_and(|old| old.as_raw() == root.as_raw()) {
            return false;
        }
        state.signature = Some(root.clone());
        state.params.clear();
        true
    }

    fn pipeline(&mut self, pipeline: &ID3D12PipelineState) -> bool {
        if self.pipeline.as_ref().is_some_and(|old| old.as_raw() == pipeline.as_raw()) {
            return false;
        }
        self.pipeline = Some(pipeline.clone());
        true
    }

    fn view(&mut self, pipe: Pipe, kind: Arg, parameter: u32, value: u64) -> bool {
        self.pipe_mut(pipe).set_view(kind, parameter, value)
    }

    fn constants(&mut self, pipe: Pipe, parameter: u32, values: &[u32], offset: u32) -> bool {
        self.pipe_mut(pipe).set_constants(parameter, values, offset)
    }

    fn word(&mut self, pipe: Pipe, parameter: u32, value: u32, offset: u32) -> bool {
        self.pipe_mut(pipe).set_word(parameter, value, offset)
    }

    fn vertex_buffers(&mut self, start: u32, views: &[D3D12_VERTEX_BUFFER_VIEW]) -> bool {
        if views.is_empty() {
            // A zero-view call may alter the command-list binding state. Drop
            // cached slot knowledge so a later bind is never incorrectly elided.
            self.vertex.clear();
            return true;
        }
        let same = views.iter().enumerate().all(|(i, view)| {
            start.checked_add(i as u32)
                .and_then(|slot| self.vertex.get(&slot))
                .is_some_and(|old| *old == VertexKey(view.BufferLocation, view.SizeInBytes, view.StrideInBytes))
        });
        if same {
            return false;
        }
        for (i, view) in views.iter().enumerate() {
            if let Some(slot) = start.checked_add(i as u32) {
                self.vertex.insert(slot, VertexKey(view.BufferLocation, view.SizeInBytes, view.StrideInBytes));
            }
        }
        true
    }

    fn index_buffer(&mut self, view: &D3D12_INDEX_BUFFER_VIEW) -> bool {
        let key = IndexKey(view.BufferLocation, view.SizeInBytes, view.Format.0);
        if self.index == Some(key) {
            return false;
        }
        self.index = Some(key);
        true
    }

    fn viewports(&mut self, views: &[D3D12_VIEWPORT]) -> bool {
        let same = self.viewports.as_ref().is_some_and(|old| {
            old.len() == views.len()
                && old.iter().zip(views).all(|(a, b)| {
                    a.0 == [b.TopLeftX.to_bits(), b.TopLeftY.to_bits(), b.Width.to_bits(), b.Height.to_bits(), b.MinDepth.to_bits(), b.MaxDepth.to_bits()]
                })
        });
        if same {
            return false;
        }
        let cached = self.viewports.get_or_insert_with(Vec::new);
        cached.clear();
        cached.extend(views.iter().map(|view| {
            ViewportKey([view.TopLeftX.to_bits(), view.TopLeftY.to_bits(), view.Width.to_bits(), view.Height.to_bits(), view.MinDepth.to_bits(), view.MaxDepth.to_bits()])
        }));
        true
    }

    fn scissors(&mut self, rects: &[windows::Win32::Foundation::RECT]) -> bool {
        let same = self.scissors.as_ref().is_some_and(|old| {
            old.len() == rects.len()
                && old.iter().zip(rects).all(|(a, b)| *a == [b.left, b.top, b.right, b.bottom])
        });
        if same {
            return false;
        }
        let cached = self.scissors.get_or_insert_with(Vec::new);
        cached.clear();
        cached.extend(rects.iter().map(|rect| [rect.left, rect.top, rect.right, rect.bottom]));
        true
    }

    fn blend(&mut self, factor: Option<[f32; 4]>) -> bool {
        let value = factor.map_or(BlendReplay::Null, |v| BlendReplay::Value(v.map(f32::to_bits)));
        if self.blend == Some(value) {
            return false;
        }
        self.blend = Some(value);
        true
    }

    fn stencil(&mut self, value: u32) -> bool {
        if self.stencil == Some(value) {
            return false;
        }
        self.stencil = Some(value);
        true
    }

    fn depth(&mut self, min: f32, max: f32) -> bool {
        let value = (min.to_bits(), max.to_bits());
        if self.depth == Some(value) {
            return false;
        }
        self.depth = Some(value);
        true
    }

    fn should_issue(&mut self, chunk: &Chunk, command: &Command) -> bool {
        use Command::*;
        match command {
            Heaps(heaps) => self.heaps(heaps),
            InlineHeaps(heaps, n) => self.heaps(&heaps[..*n]),
            Root(pipe, root) => self.root(*pipe, root),
            Pipeline(pipeline) => self.pipeline(pipeline),
            View(pipe, kind, parameter, value) => self.view(*pipe, *kind, *parameter, *value),
            Constants(pipe, parameter, span, offset) => {
                self.constants(*pipe, *parameter, chunk.items::<u32>(*span), *offset)
            }
            Word(pipe, parameter, value, offset) => self.word(*pipe, *parameter, *value, *offset),
            Topology(topology) => {
                if self.topology == Some(*topology) {
                    false
                } else {
                    self.topology = Some(*topology);
                    true
                }
            }
            VertexBuffers(start, span) => self.vertex_buffers(*start, chunk.items::<D3D12_VERTEX_BUFFER_VIEW>(*span)),
            IndexBuffer(view) => self.index_buffer(view),
            Viewports(span) => self.viewports(chunk.items::<D3D12_VIEWPORT>(*span)),
            Scissors(span) => self.scissors(chunk.items::<windows::Win32::Foundation::RECT>(*span)),
            BlendFactor(factor) => self.blend(*factor),
            StencilRef(reference) => self.stencil(*reference),
            DepthBounds(min, max) => self.depth(*min, *max),
            // Calls are opaque: they execute and invalidate all cached assumptions afterwards.
            _ => true,
        }
    }

    fn after_issue(&mut self, command: &Command) {
        if matches!(command, Command::Call(_)) {
            self.invalidate();
        }
    }

    fn invalidate(&mut self) {
        *self = Self::default();
    }
}

#[derive(Default)]
pub(super) struct Chunk {
    commands: Vec<Command>,
    data: Vec<u64>,
}

impl Chunk {
    pub(super) fn stash<T: Copy>(&mut self, items: &[T]) -> Span {
        const { assert!(align_of::<T>() <= 8) };
        let from = self.data.len();
        let bytes = size_of_val(items);
        self.data.resize(from + bytes.div_ceil(8), 0);
        unsafe {
            std::ptr::copy_nonoverlapping(items.as_ptr().cast::<u8>(), self.data.as_mut_ptr().add(from).cast::<u8>(), bytes)
        };
        Span { from: from as u32, count: items.len() as u32 }
    }

    fn items<T: Copy>(&self, span: Span) -> &[T] {
        unsafe { std::slice::from_raw_parts(self.data.as_ptr().add(span.from as usize).cast::<T>(), span.count as usize) }
    }

    fn issue(&self, list: &ID3D12GraphicsCommandList7, replay: &mut ReplayState) {
        #[cfg(not(feature = "disable-replay-state-cache"))]
        for command in &self.commands {
            self.issue_one(command, list, replay);
        }

        #[cfg(feature = "disable-replay-state-cache")]
        {
            let _ = replay;
            for command in &self.commands {
                // A fresh state means every captured setter is emitted.
                self.issue_one(command, list, &mut ReplayState::default());
            }
        }
    }

    fn issue_one(&self, command: &Command, l: &ID3D12GraphicsCommandList7, replay: &mut ReplayState) {
        use Command::*;
        if !replay.should_issue(self, command) {
            return;
        }
        unsafe {
            match command {
                Heaps(heaps) => l.SetDescriptorHeaps(heaps),
                InlineHeaps(heaps, n) => l.SetDescriptorHeaps(&heaps[..*n]),
                Root(pipe, root) => match pipe {
                    Pipe::Compute => l.SetComputeRootSignature(root),
                    Pipe::Graphics => l.SetGraphicsRootSignature(root),
                },
                Pipeline(pso) => l.SetPipelineState(pso),
                View(pipe, kind, parameter, value) => match (pipe, kind) {
                    (Pipe::Compute, Arg::Srv) => l.SetComputeRootShaderResourceView(*parameter, *value),
                    (Pipe::Compute, Arg::Cbv) => l.SetComputeRootConstantBufferView(*parameter, *value),
                    (Pipe::Compute, Arg::Uav) => l.SetComputeRootUnorderedAccessView(*parameter, *value),
                    (Pipe::Compute, Arg::Table) => {
                        l.SetComputeRootDescriptorTable(*parameter, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: *value })
                    }
                    (Pipe::Graphics, Arg::Srv) => l.SetGraphicsRootShaderResourceView(*parameter, *value),
                    (Pipe::Graphics, Arg::Cbv) => l.SetGraphicsRootConstantBufferView(*parameter, *value),
                    (Pipe::Graphics, Arg::Uav) => l.SetGraphicsRootUnorderedAccessView(*parameter, *value),
                    (Pipe::Graphics, Arg::Table) => {
                        l.SetGraphicsRootDescriptorTable(*parameter, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: *value })
                    }
                },
                Constants(pipe, parameter, span, offset) => {
                    let words = self.items::<u32>(*span);
                    match pipe {
                        Pipe::Compute => l.SetComputeRoot32BitConstants(*parameter, words.len() as u32, words.as_ptr().cast(), *offset),
                        Pipe::Graphics => l.SetGraphicsRoot32BitConstants(*parameter, words.len() as u32, words.as_ptr().cast(), *offset),
                    }
                }
                Word(pipe, parameter, value, offset) => match pipe {
                    Pipe::Compute => l.SetComputeRoot32BitConstant(*parameter, *value, *offset),
                    Pipe::Graphics => l.SetGraphicsRoot32BitConstant(*parameter, *value, *offset),
                },
                Dispatch(x, y, z) => l.Dispatch(*x, *y, *z),
                Draw(count, instances, first, first_instance) => l.DrawInstanced(*count, *instances, *first, *first_instance),
                DrawIndexed(count, instances, first, base, first_instance) => {
                    l.DrawIndexedInstanced(*count, *instances, *first, *base, *first_instance)
                }
                Mesh(x, y, z) => l.DispatchMesh(*x, *y, *z),
                Topology(topology) => {
                    l.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(*topology))
                }
                VertexBuffers(start, span) => {
                    l.IASetVertexBuffers(*start, Some(self.items::<D3D12_VERTEX_BUFFER_VIEW>(*span)))
                }
                IndexBuffer(view) => l.IASetIndexBuffer(Some(view)),
                Viewports(span) => l.RSSetViewports(self.items::<D3D12_VIEWPORT>(*span)),
                Scissors(span) => l.RSSetScissorRects(self.items::<windows::Win32::Foundation::RECT>(*span)),
                BlendFactor(factor) => l.OMSetBlendFactor(factor.as_ref()),
                StencilRef(reference) => l.OMSetStencilRef(*reference),
                DepthBounds(min, max) => l.OMSetDepthBounds(*min, *max),
                Global(barrier) => crate::submission::barriers::record_global(l, *barrier),
                Barriers(barriers) => crate::submission::barriers::record_groups(l, &barriers.globals, &barriers.textures),
                LegacyBarriers(barriers) => l.ResourceBarrier(&barriers.barriers),
                Copy(dst, at, src, from, len) => l.CopyBufferRegion(dst, *at, src, *from, *len),
                CopyTexture(copy) => copy.record(l),
                Transition(resource, before, after) => {
                    l.ResourceBarrier(&[crate::host::transition(resource, *before, *after)])
                }
                Marker(text) => l.SetMarker(0, Some(text.as_ptr().cast()), 2 * text.len() as u32),
                Call(call) => call(l),
            }
        }
        replay.after_issue(command);
    }

    fn clear(&mut self) {
        self.commands.clear();
        self.data.clear();
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Direct,
    Capturing,
    Closing,
}

#[derive(Default)]
struct Front {
    mode: Mode,
    open: Chunk,
    captured: u64,
    native: u32,
}

#[derive(Default)]
enum Close {
    #[default]
    None,
    Asked,
    Done(windows::core::Result<()>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Owner {
    busy: bool,
    draining: bool,
}

impl Owner {
    pub(super) fn handed(&mut self) -> bool {
        let start = !self.busy;
        self.busy = true;
        start
    }

    pub(super) fn worker_takes(&mut self) -> bool {
        let take = self.busy && !self.draining;
        self.draining |= take;
        take
    }

    pub(super) fn waiter_takes(&mut self, helps: bool) -> bool {
        let take = helps && self.busy && !self.draining;
        self.draining |= take;
        take
    }

    pub(super) fn drained(&mut self) {
        *self = Self::default();
    }

    pub(super) fn busy(self) -> bool {
        self.busy
    }
}

pub(crate) fn helps() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        helps_of(
            std::env::var(Lever::SubmitHelps.switch()).ok().as_deref(),
            vendor_profile::vendor(),
        )
    })
}

pub(super) fn helps_of(value: Option<&str>, vendor: u32) -> bool {
    vendor_profile::state(Lever::SubmitHelps, value, vendor) == Some(true)
}

pub(crate) fn longest_first(waiting: &[(usize, usize)]) -> Vec<usize> {
    let mut order: Vec<(usize, usize)> = waiting.iter().copied().filter(|&(_, n)| n > 0).collect();
    order.sort_by_key(|&(at, n)| (std::cmp::Reverse(n), at));
    order.into_iter().map(|(at, _)| at).collect()
}

#[derive(Default)]
struct Back {
    queued: VecDeque<Chunk>,
    replay: ReplayState,
    owner: Owner,
    drainer: Option<usize>,
    close: Close,
    closed: Option<Box<dyn FnOnce() + Send>>,
    retained: Vec<Chunk>,
    spare: Vec<Chunk>,
}

impl Back {
    fn restock(&mut self, mut empty: Vec<Chunk>) {
        let room = SPARE_CHUNKS.saturating_sub(self.spare.len());
        self.spare.extend(empty.drain(..).take(room));
        if self.retained.is_empty() && empty.capacity() <= 64 {
            self.retained = empty;
        }
    }
}

const SPARE_CHUNKS: usize = 4;

pub(super) struct Stream {
    list: ID3D12GraphicsCommandList7,
    front: Mutex<Front>,
    back: Mutex<Back>,
    idle: Condvar,
    sensitive: std::sync::atomic::AtomicBool,
    failed: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    fail_next: std::sync::atomic::AtomicBool,
}

unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}

impl Stream {
    pub(super) fn new(list: ID3D12GraphicsCommandList7) -> Arc<Self> {
        Arc::new(Self {
            list,
            front: Mutex::default(),
            back: Mutex::default(),
            idle: Condvar::new(),
            sensitive: std::sync::atomic::AtomicBool::new(false),
            failed: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            fail_next: std::sync::atomic::AtomicBool::new(false),
        })
    }

    fn front(&self) -> MutexGuard<'_, Front> {
        self.front.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn back(&self) -> MutexGuard<'_, Back> {
        self.back.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait_idle<'a>(&'a self, mut back: MutexGuard<'a, Back>) -> MutexGuard<'a, Back> {
        while back.owner.busy() {
            if back.owner.waiter_takes(helps()) {
                record_workers::helped();
                self.drain_taken(back);
                back = self.back();
                continue;
            }
            if let Some(slot) = back.drainer
                && record_workers::demand_priority()
            {
                record_workers::raise_drainer(slot);
            }
            back = self.idle.wait(back).unwrap_or_else(|e| e.into_inner());
        }
        back
    }

    pub(super) fn waiting_commands(&self) -> usize {
        let back = self.back();
        if back.owner.busy && !back.owner.draining {
            back.queued.iter().map(|c| c.commands.len()).sum::<usize>().max(1)
        } else {
            0
        }
    }

    pub(super) fn help(&self) {
        let mut back = self.back();
        if back.owner.waiter_takes(helps()) {
            record_workers::helped();
            self.drain_taken(back);
        }
    }

    pub(super) fn begin(&self) {
        let mut front = self.front();
        self.settle(&mut front);
        front.mode = Mode::Capturing;
        front.captured = 0;
        front.native = 0;
        front.open.clear();
        self.back().replay.invalidate();
        self.sensitive.store(false, std::sync::atomic::Ordering::Relaxed);
        record_workers::begun();
    }

    pub(super) fn capturing(&self) -> bool {
        let front = self.front();
        front.mode == Mode::Capturing && front.native == 0
    }

    pub(super) fn mark_sensitive(&self) {
        if !self.sensitive.swap(true, std::sync::atomic::Ordering::Relaxed) {
            record_workers::kept_on_title();
        }
    }

    #[cfg(test)]
    pub(super) fn sensitive(&self) -> bool {
        self.sensitive.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(super) fn capture(self: &Arc<Self>, make: impl FnOnce(&mut Chunk) -> Command) -> bool {
        let mut front = self.front();
        if front.mode != Mode::Capturing || front.native > 0 {
            return false;
        }
        let command = make(&mut front.open);
        front.open.commands.push(command);
        front.captured += 1;
        if front.open.commands.len() >= record_workers::chunk() {
            self.hand(&mut front, false);
        }
        true
    }

    fn hand(self: &Arc<Self>, front: &mut Front, close: bool) {
        let start = {
            let mut back = self.back();
            let next = back.spare.pop().unwrap_or_default();
            let chunk = std::mem::replace(&mut front.open, next);
            if !chunk.commands.is_empty() {
                back.queued.push_back(chunk);
            } else {
                back.spare.push(chunk);
            }
            if close {
                back.close = Close::Asked;
            }
            (!back.queued.is_empty() || matches!(back.close, Close::Asked)) && back.owner.handed()
        };
        if start {
            let stream = Arc::clone(self);
            record_workers::streams().run(move || stream.drain());
        }
    }

    fn drain(&self) {
        let mut back = self.back();
        if back.owner.worker_takes() {
            self.drain_taken(back);
            record_workers::drain_ended();
        }
    }

    fn drain_taken<'a>(&'a self, mut back: MutexGuard<'a, Back>) {
        let mut replay = std::mem::take(&mut back.replay);
        let on_worker = record_workers::on_stream_worker();
        back.drainer = if on_worker { record_workers::worker_slot() } else { None };
        loop {
            if let Some(chunk) = back.queued.pop_front() {
                drop(back);
                let started = std::time::Instant::now();
                chunk.issue(&self.list, &mut replay);
                if on_worker {
                    record_workers::issued(chunk.commands.len(), started);
                } else {
                    record_workers::inline(chunk.commands.len());
                }
                back = self.back();
                Self::keep(&mut back, chunk);
                continue;
            }
            if matches!(back.close, Close::Asked) {
                drop(back);
                let result = unsafe { self.list.Close() };
                #[cfg(test)]
                let result = if self.fail_next.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    Err(windows::Win32::Foundation::E_OUTOFMEMORY.into())
                } else {
                    result
                };
                back = self.back();
                if result.is_ok()
                    && let Some(closed) = back.closed.take()
                {
                    closed();
                }
                // A closed command list cannot reuse these bindings. Drop
                // the replay cache now rather than retaining COM references
                // until this stream is recycled or destroyed.
                replay.invalidate();
                back.close = Close::Done(result);
                continue;
            }
            back.replay = replay;
            back.owner.drained();
            back.drainer = None;
            drop(back);
            self.idle.notify_all();
            return;
        }
    }

    fn keep(back: &mut Back, mut chunk: Chunk) {
        if record_workers::keep_objects() {
            back.retained.push(chunk);
        } else {
            chunk.clear();
            back.spare.push(chunk);
        }
    }

    fn sync(&self, front: &mut Front) {
        let started = std::time::Instant::now();
        let mut back = self.wait_idle(self.back());
        let next = back.spare.pop().unwrap_or_default();
        let mut replay = std::mem::take(&mut back.replay);
        drop(back);
        let chunk = std::mem::replace(&mut front.open, next);
        if !chunk.commands.is_empty() {
            chunk.issue(&self.list, &mut replay);
            record_workers::inline(chunk.commands.len());
        }
        let mut back = self.back();
        back.replay = replay;
        Self::keep(&mut back, chunk);
        record_workers::synced(started);
    }

    fn settle(&self, front: &mut Front) {
        if front.mode == Mode::Closing {
            drop(self.wait_idle(self.back()));
        }
    }

    pub(super) fn native(&self, site: &'static Location<'static>) {
        let mut front = self.front();
        match front.mode {
            Mode::Capturing if front.native == 0 => {
                self.sync(&mut front);
                self.back().replay.invalidate();
                front.mode = Mode::Direct;
                record_workers::fallback(site, front.captured);
            }
            Mode::Closing => self.settle(&mut front),
            _ => {}
        }
    }

    pub(super) fn enter_native(&self, site: &'static Location<'static>) -> bool {
        let mut front = self.front();
        match front.mode {
            Mode::Capturing => {
                if front.native == 0 {
                    self.sync(&mut front);
                    self.back().replay.invalidate();
                    record_workers::native_section(site);
                }
                front.native += 1;
                true
            }
            Mode::Closing => {
                self.settle(&mut front);
                false
            }
            Mode::Direct => false,
        }
    }

    pub(super) fn leave_native(&self) {
        let mut front = self.front();
        front.native = front.native.saturating_sub(1);
    }

    pub(super) fn close(self: &Arc<Self>, closed: Option<Box<dyn FnOnce() + Send>>) -> bool {
        let mut front = self.front();
        if front.mode != Mode::Capturing || front.native > 0 {
            return false;
        }
        if front.captured == 0 {
            front.mode = Mode::Direct;
            return false;
        }
        self.back().closed = closed;
        self.hand(&mut front, true);
        front.mode = Mode::Closing;
        record_workers::closed_deferred();
        true
    }

    pub(super) fn join(&self) -> bool {
        let mut front = self.front();
        match front.mode {
            Mode::Closing => {
                let closed = std::mem::take(&mut self.wait_idle(self.back()).close);
                front.mode = Mode::Direct;
                if let Close::Done(Err(e)) = closed {
                    if !crate::host::close_refused(&e, "a deferred command list") {
                        crate::host::fail(format_args!("a deferred command list did not close ({e})"));
                    }
                    self.failed.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                true
            }
            Mode::Capturing if front.native == 0 => {
                self.sync(&mut front);
                front.mode = Mode::Direct;
                false
            }
            _ => false,
        }
    }

    #[cfg(test)]
    pub(super) fn fail_next_close(&self) {
        self.fail_next.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub(super) fn failed(&self) -> bool {
        self.failed.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(super) fn clear(&self) {
        self.join();
        self.failed.store(false, std::sync::atomic::Ordering::Relaxed);
        let mut retained = std::mem::take(&mut self.back().retained);
        if crate::submission::recycling::enabled() {
            retained.iter_mut().for_each(Chunk::clear);
            retained.truncate(SPARE_CHUNKS);
            self.back().restock(retained);
            return;
        }
        let mut emptied = Vec::with_capacity(retained.len().min(SPARE_CHUNKS));
        for mut chunk in retained {
            chunk.clear();
            if emptied.len() < SPARE_CHUNKS {
                emptied.push(chunk);
            }
        }
        let mut back = self.back();
        let room = SPARE_CHUNKS.saturating_sub(back.spare.len());
        back.spare.extend(emptied.into_iter().take(room));
    }

    pub(super) fn quiesce(&self) {
        let _front = self.front();
        drop(self.wait_idle(self.back()));
    }
}

pub(crate) struct NativeSection<'a> {
    stream: Option<&'a Arc<Stream>>,
}

impl<'a> NativeSection<'a> {
    pub(super) fn enter(stream: Option<&'a Arc<Stream>>, site: &'static Location<'static>) -> Self {
        Self { stream: stream.filter(|s| s.enter_native(site)) }
    }
}

impl Drop for NativeSection<'_> {
    fn drop(&mut self) {
        if let Some(stream) = self.stream {
            stream.leave_native();
        }
    }
}

#[derive(Default)]
pub(crate) struct TargetSet {
    pub(crate) colours: Vec<(Option<ID3D12Resource>, Option<D3D12_RENDER_TARGET_VIEW_DESC>)>,
    pub(crate) depth: Option<(ID3D12Resource, Option<D3D12_DEPTH_STENCIL_VIEW_DESC>)>,
}

impl TargetSet {
    pub(crate) fn record(&self, l: &ID3D12GraphicsCommandList) {
        let Some(host) = crate::host::host() else { return };
        let mut rtvs = [D3D12_CPU_DESCRIPTOR_HANDLE::default(); D3D12_SIMULTANEOUS_RENDER_TARGET_COUNT as usize];
        let count = self.colours.len().min(rtvs.len());
        for (slot, (resource, desc)) in self.colours.iter().take(count).enumerate() {
            rtvs[slot] = host.rtv(slot as u32, resource.as_ref(), desc.as_ref());
        }
        let dsv = self.depth.as_ref().map(|(resource, desc)| host.dsv(resource, desc.as_ref()));
        unsafe {
            l.OMSetRenderTargets(
                count as u32,
                (count > 0).then_some(rtvs.as_ptr()),
                false,
                dsv.as_ref().map(std::ptr::from_ref),
            )
        };
    }
}

impl Recording<ID3D12GraphicsCommandList> {
    #[track_caller]
    pub(crate) fn set_heaps(&self, heaps: &[Option<ID3D12DescriptorHeap>], inline: bool) {
        self.mirror(false, |_| Command::heaps(heaps, inline), |l| unsafe { l.SetDescriptorHeaps(heaps) });
    }

    #[track_caller]
    pub(crate) fn set_compute_root(&self, root: &ID3D12RootSignature) {
        self.mirror(false, |_| Command::Root(Pipe::Compute, root.clone()), |l| unsafe { l.SetComputeRootSignature(root) });
    }

    #[track_caller]
    pub(crate) fn set_compute_srv(&self, p: u32, v: u64) {
        self.mirror(false, |_| Command::View(Pipe::Compute, Arg::Srv, p, v), |l| unsafe {
            l.SetComputeRootShaderResourceView(p, v)
        });
    }

    #[track_caller]
    pub(crate) fn set_compute_cbv(&self, p: u32, v: u64) {
        self.mirror(false, |_| Command::View(Pipe::Compute, Arg::Cbv, p, v), |l| unsafe {
            l.SetComputeRootConstantBufferView(p, v)
        });
    }

    #[track_caller]
    pub(crate) fn set_compute_uav(&self, p: u32, v: u64) {
        self.mirror(false, |_| Command::View(Pipe::Compute, Arg::Uav, p, v), |l| unsafe {
            l.SetComputeRootUnorderedAccessView(p, v)
        });
    }

    #[track_caller]
    pub(crate) fn set_compute_table(&self, p: u32, v: u64) {
        if !self.capture(|_| Command::View(Pipe::Compute, Arg::Table, p, v)) {
            unsafe {
                self.SetComputeRootDescriptorTable(p, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: v })
            };
        }
    }

    #[track_caller]
    pub(crate) fn set_compute_constants(&self, p: u32, words: &[u32], at: u32) {
        self.mirror(false, |c| Command::Constants(Pipe::Compute, p, c.stash(words), at), |l| unsafe {
            l.SetComputeRoot32BitConstants(p, words.len() as u32, words.as_ptr().cast(), at)
        });
    }

    #[track_caller]
    pub(crate) fn set_compute_word(&self, p: u32, value: u32, at: u32) {
        self.mirror(false, |_| Command::Word(Pipe::Compute, p, value, at), |l| unsafe {
            l.SetComputeRoot32BitConstant(p, value, at)
        });
    }

    #[track_caller]
    pub(crate) fn dispatch_groups(&self, x: u32, y: u32, z: u32) {
        self.park_mesh();
        self.mirror(true, |_| Command::Dispatch(x, y, z), |l| unsafe { l.Dispatch(x, y, z) });
    }

    #[track_caller]
    pub(crate) fn copy_buffer(
        &self,
        dst: &ID3D12Resource,
        at: u64,
        src: &ID3D12Resource,
        from: u64,
        bytes: u64,
    ) {
        self.park_mesh();
        if !self.capture(|_| Command::Copy(dst.clone(), at, src.clone(), from, bytes)) {
            unsafe { self.CopyBufferRegion(dst, at, src, from, bytes) };
        }
    }

    #[track_caller]
    pub(crate) fn transition_buffer(
        &self,
        resource: &ID3D12Resource,
        before: D3D12_RESOURCE_STATES,
        after: D3D12_RESOURCE_STATES,
    ) {
        let _kept = self.keep_contents();
        self.park_mesh();
        if !self.capture(|_| Command::Transition(resource.clone(), before, after)) {
            unsafe { self.ResourceBarrier(&[crate::host::transition(resource, before, after)]) };
        }
    }

    #[track_caller]
    pub(crate) fn set_graphics_root(&self, root: &ID3D12RootSignature) {
        if !self.capture_wide(|_| Command::Root(Pipe::Graphics, root.clone())) {
            unsafe { self.raw_kept(Location::caller()).SetGraphicsRootSignature(root) };
        }
    }

    #[track_caller]
    pub(crate) fn set_graphics_view(&self, kind: Arg, p: u32, v: u64) {
        if !self.capture_wide(|_| Command::View(Pipe::Graphics, kind, p, v)) {
            let l = self.raw_kept(Location::caller());
            unsafe {
                match kind {
                    Arg::Srv => l.SetGraphicsRootShaderResourceView(p, v),
                    Arg::Cbv => l.SetGraphicsRootConstantBufferView(p, v),
                    Arg::Uav => l.SetGraphicsRootUnorderedAccessView(p, v),
                    Arg::Table => l.SetGraphicsRootDescriptorTable(p, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: v }),
                }
            }
        }
    }

    #[track_caller]
    pub(crate) fn set_graphics_constants(&self, p: u32, words: &[u32], at: u32) {
        if !self.capture_wide(|c| Command::Constants(Pipe::Graphics, p, c.stash(words), at)) {
            unsafe { self.raw_kept(Location::caller()).SetGraphicsRoot32BitConstants(p, words.len() as u32, words.as_ptr().cast(), at) };
        }
    }

    #[track_caller]
    pub(crate) fn set_graphics_word(&self, p: u32, value: u32, at: u32) {
        if !self.capture_wide(|_| Command::Word(Pipe::Graphics, p, value, at)) {
            unsafe { self.raw_kept(Location::caller()).SetGraphicsRoot32BitConstant(p, value, at) };
        }
    }

    #[track_caller]
    pub(crate) fn graphics_pipeline(&self, pso: &ID3D12PipelineState) {
        self.park_mesh();
        if !self.capture_wide(|_| Command::Pipeline(pso.clone())) {
            unsafe { self.raw_kept(Location::caller()).SetPipelineState(pso) };
        }
    }

    #[track_caller]
    pub(crate) fn mesh_pipeline(&self, pso: &ID3D12PipelineState) {
        if !self.capture_wide(|_| Command::Pipeline(pso.clone())) {
            unsafe { self.raw_kept(Location::caller()).SetPipelineState(pso) };
        }
        self.mesh_bound(pso);
    }

    #[track_caller]
    pub(crate) fn topology(&self, topology: i32) {
        if !self.capture_wide(|_| Command::Topology(topology)) {
            unsafe {
                self.raw_kept(Location::caller())
                    .IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(topology))
            };
        }
    }

    #[track_caller]
    pub(crate) fn vertex_buffers(&self, start: u32, views: &[D3D12_VERTEX_BUFFER_VIEW]) {
        if !self.capture_wide(|c| Command::VertexBuffers(start, c.stash(views))) {
            unsafe { self.raw_kept(Location::caller()).IASetVertexBuffers(start, Some(views)) };
        }
    }

    #[track_caller]
    pub(crate) fn index_buffer(&self, view: &D3D12_INDEX_BUFFER_VIEW) {
        if !self.capture_wide(|_| Command::IndexBuffer(*view)) {
            unsafe { self.raw_kept(Location::caller()).IASetIndexBuffer(Some(view)) };
        }
    }

    #[track_caller]
    pub(crate) fn viewports(&self, viewports: &[D3D12_VIEWPORT]) {
        if !self.capture_wide(|c| Command::Viewports(c.stash(viewports))) {
            unsafe { self.raw_kept(Location::caller()).RSSetViewports(viewports) };
        }
    }

    #[track_caller]
    pub(crate) fn scissors(&self, rects: &[windows::Win32::Foundation::RECT]) {
        if !self.capture_wide(|c| Command::Scissors(c.stash(rects))) {
            unsafe { self.raw_kept(Location::caller()).RSSetScissorRects(rects) };
        }
    }

    #[track_caller]
    pub(crate) fn blend_factor(&self, factor: Option<&[f32; 4]>) {
        if !self.capture_wide(|_| Command::BlendFactor(factor.copied())) {
            unsafe { self.raw_kept(Location::caller()).OMSetBlendFactor(factor) };
        }
    }

    #[track_caller]
    pub(crate) fn stencil_ref(&self, reference: u32) {
        if !self.capture_wide(|_| Command::StencilRef(reference)) {
            unsafe { self.raw_kept(Location::caller()).OMSetStencilRef(reference) };
        }
    }

    #[track_caller]
    pub(crate) fn depth_bounds(&self, min: f32, max: f32) {
        if !self.capture_wide(|_| Command::DepthBounds(min, max)) {
            unsafe { self.seven(Location::caller()).OMSetDepthBounds(min, max) };
        }
    }

    #[track_caller]
    pub(crate) fn draw(&self, count: u32, instances: u32, first: u32, first_instance: u32) {
        self.park_mesh();
        if !self.capture_wide(|_| Command::Draw(count, instances, first, first_instance)) {
            unsafe { self.DrawInstanced(count, instances, first, first_instance) };
        }
    }

    #[track_caller]
    pub(crate) fn draw_indexed(&self, count: u32, instances: u32, first: u32, base: i32, first_instance: u32) {
        self.park_mesh();
        if !self.capture_wide(|_| Command::DrawIndexed(count, instances, first, base, first_instance)) {
            unsafe { self.DrawIndexedInstanced(count, instances, first, base, first_instance) };
        }
    }

    #[track_caller]
    pub(crate) fn dispatch_mesh(&self, x: u32, y: u32, z: u32) {
        self.mesh_ready();
        if !self.capture_wide(|_| Command::Mesh(x, y, z)) {
            unsafe { self.seven(Location::caller()).DispatchMesh(x, y, z) };
        }
    }

    #[track_caller]
    pub(crate) fn targets(&self, set: TargetSet) -> bool {
        self.guard_sensitive(
            set.colours.iter().filter_map(|(r, _)| r.as_ref()).chain(set.depth.as_ref().map(|(r, _)| r)).map(Interface::as_raw),
        );
        let mut set = Some(set);
        let captured = self.capture_wide(|_| {
            let set = set.take().expect("target set");
            Command::Call(Box::new(move |l| set.record(l)))
        });
        if !captured && let Some(set) = set {
            set.record(self.raw_kept(Location::caller()));
        }
        captured
    }

    #[track_caller]
    pub(crate) fn barriers(&self, globals: &[GlobalBarrier], textures: &[TextureBarrier]) {
        if globals.is_empty() && textures.is_empty() {
            return;
        }
        use crate::submission::barriers::twin_scope;
        if textures
            .iter()
            .any(|t| twin_scope::discards(t.layout, t.flags))
        {
            self.contents_may_change();
        }
        let _kept = self.keep_contents();
        if let Some(trace) = &self.finish
            && let Some(last) = textures.last()
        {
            trace.texture(last.layout, last.sub);
        }
        self.park_mesh();
        self.guard_sensitive(
            textures.iter().filter(|t| crate::submission::sensitive::writes_layout(t.layout[1], t.access[1])).map(|t| t.resource),
        );
        if !self.capture_wide(|_| Command::Barriers(Box::new(Enhanced::new(globals, textures)))) {
            crate::submission::barriers::record_groups(self.seven(Location::caller()), globals, textures);
        }
    }

    #[track_caller]
    pub(crate) fn resource_barriers(&self, barriers: &[D3D12_RESOURCE_BARRIER]) {
        if barriers.is_empty() {
            return;
        }
        self.park_mesh();
        self.guard_sensitive(barriers.iter().map(|b| unsafe {
            match b.Type {
                D3D12_RESOURCE_BARRIER_TYPE_TRANSITION if crate::submission::sensitive::writes_state(b.Anonymous.Transition.StateAfter) => {
                    (*b.Anonymous.Transition.pResource).as_ref()
                }
                D3D12_RESOURCE_BARRIER_TYPE_TRANSITION => None,
                D3D12_RESOURCE_BARRIER_TYPE_ALIASING => (*b.Anonymous.Aliasing.pResourceAfter).as_ref(),
                _ => (*b.Anonymous.UAV.pResource).as_ref(),
            }
            .map_or(std::ptr::null_mut(), Interface::as_raw)
        }));
        let captured = self.capture_wide(|_| {
            let owned = OwnedBarriers::new(barriers);
            Command::LegacyBarriers(owned)
        });
        if !captured {
            unsafe { self.ResourceBarrier(barriers) };
        }
    }

    /// # Safety
    /// Both locations and the box are readable and name live resources.
    #[track_caller]
    pub(crate) unsafe fn copy_texture(
        &self,
        dst: *const D3D12_TEXTURE_COPY_LOCATION,
        [x, y, z]: [u32; 3],
        src: *const D3D12_TEXTURE_COPY_LOCATION,
        area: Option<*const D3D12_BOX>,
    ) {
        self.park_mesh();
        self.guard_sensitive(unsafe { [(*dst).pResource.as_ref().map_or(std::ptr::null_mut(), Interface::as_raw)] });
        let captured = self.capture_wide(|_| {
            let copy = unsafe { OwnedCopy::new(dst, [x, y, z], src, area) };
            Command::CopyTexture(copy)
        });
        if !captured {
            unsafe { self.CopyTextureRegion(dst, x, y, z, src, area) };
        }
    }

    #[track_caller]
    pub(crate) fn call(&self, call: impl Fn(&ID3D12GraphicsCommandList7) + Send + 'static) {
        self.park_mesh();
        self.call_kept(call);
    }

    #[track_caller]
    pub(crate) fn call_mesh(&self, call: impl Fn(&ID3D12GraphicsCommandList7) + Send + 'static) {
        self.mesh_ready();
        self.call_kept(call);
    }

    #[track_caller]
    fn call_kept(&self, call: impl Fn(&ID3D12GraphicsCommandList7) + Send + 'static) {
        let mut call = Some(call);
        let captured = self.capture_wide(|_| Command::Call(Box::new(call.take().expect("call"))));
        if !captured && let Some(call) = call {
            call(self.seven(Location::caller()));
        }
    }

    #[track_caller]
    pub(crate) fn call_lent(&self, direct: impl FnOnce(&ID3D12GraphicsCommandList7), owned: impl FnOnce() -> Call) {
        self.park_mesh();
        self.call_lent_kept(direct, owned);
    }

    #[track_caller]
    pub(crate) fn call_lent_mesh(&self, direct: impl FnOnce(&ID3D12GraphicsCommandList7), owned: impl FnOnce() -> Call) {
        self.mesh_ready();
        self.call_lent_kept(direct, owned);
    }

    #[track_caller]
    fn call_lent_kept(&self, direct: impl FnOnce(&ID3D12GraphicsCommandList7), owned: impl FnOnce() -> Call) {
        let mut owned = Some(owned);
        let captured = self.capture_wide(|_| Command::Call(owned.take().expect("owned call")()));
        if !captured {
            direct(self.seven(Location::caller()));
        }
    }

    #[track_caller]
    pub(crate) fn marker(&self, text: Vec<u16>) {
        const PIX_EVENT_UNICODE_VERSION: u32 = 0;
        let set = |l: &ID3D12GraphicsCommandList, text: &[u16]| unsafe {
            l.SetMarker(PIX_EVENT_UNICODE_VERSION, Some(text.as_ptr().cast()), 2 * text.len() as u32)
        };
        let _kept = self.keep_contents();
        self.mirror_wide(
            false,
            |_| {
                let owned = text.clone();
                Command::Marker(owned)
            },
            |l| set(l, &text),
        );
    }

    #[track_caller]
    pub(crate) fn transition(&self, resource: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES) {
        let _kept = self.keep_contents();
        self.park_mesh();
        if !self.capture_wide(|_| Command::Transition(resource.clone(), before, after)) {
            unsafe { self.ResourceBarrier(&[crate::host::transition(resource, before, after)]) };
        }
    }
}

pub(super) struct OwnedBarriers {
    barriers: Vec<D3D12_RESOURCE_BARRIER>,
    _pins: Vec<ID3D12Resource>,
}

unsafe impl Send for OwnedBarriers {}

impl OwnedBarriers {
    fn new(barriers: &[D3D12_RESOURCE_BARRIER]) -> Self {
        let mut pins = Vec::with_capacity(barriers.len());
        let mut copies = Vec::with_capacity(barriers.len());
        for barrier in barriers {
            unsafe {
                match barrier.Type {
                    D3D12_RESOURCE_BARRIER_TYPE_TRANSITION => {
                        pins.extend((*barrier.Anonymous.Transition.pResource).clone());
                    }
                    D3D12_RESOURCE_BARRIER_TYPE_ALIASING => {
                        let aliasing = &barrier.Anonymous.Aliasing;
                        pins.extend((*aliasing.pResourceBefore).clone());
                        pins.extend((*aliasing.pResourceAfter).clone());
                    }
                    _ => pins.extend((*barrier.Anonymous.UAV.pResource).clone()),
                }
                copies.push(std::ptr::read(barrier));
            }
        }
        Self { barriers: copies, _pins: pins }
    }
}

pub(super) struct OwnedCopy {
    dst: D3D12_TEXTURE_COPY_LOCATION,
    src: D3D12_TEXTURE_COPY_LOCATION,
    at: [u32; 3],
    area: Option<D3D12_BOX>,
    _pins: [Option<ID3D12Resource>; 2],
}

unsafe impl Send for OwnedCopy {}

impl OwnedCopy {
    unsafe fn new(
        dst: *const D3D12_TEXTURE_COPY_LOCATION,
        at: [u32; 3],
        src: *const D3D12_TEXTURE_COPY_LOCATION,
        area: Option<*const D3D12_BOX>,
    ) -> Self {
        unsafe {
            let (dst, src) = (std::ptr::read(dst), std::ptr::read(src));
            let pins = [(*dst.pResource).clone(), (*src.pResource).clone()];
            Self { dst, src, at, area: area.map(|b| *b), _pins: pins }
        }
    }

    fn record(&self, l: &ID3D12GraphicsCommandList7) {
        let [x, y, z] = self.at;
        unsafe { l.CopyTextureRegion(&self.dst, x, y, z, &self.src, self.area.as_ref().map(std::ptr::from_ref)) };
    }
}
#[cfg(test)]
mod recorded_replay_tests {
    use super::{Arg, Chunk, Command, Pipe, ReplayState};
    use windows::Win32::Graphics::Direct3D12::D3D12_VERTEX_BUFFER_VIEW;

    fn decisions(chunks: &[&Chunk], replay: &mut ReplayState) -> Vec<bool> {
        let mut result = Vec::new();
        for chunk in chunks {
            for command in &chunk.commands {
                result.push(replay.should_issue(chunk, command));
                replay.after_issue(command);
            }
        }
        result
    }

    #[test]
    fn recorded_bindings_persist_across_chunks_and_reset_after_opaque_calls() {
        let mut first = Chunk::default();
        first.commands.push(Command::Heaps(Vec::new()));
        first.commands.push(Command::View(Pipe::Graphics, Arg::Srv, 0, 0x1000));
        let constants = first.stash(&[11_u32, 22]);
        first.commands.push(Command::Constants(Pipe::Compute, 2, constants, 0));
        first.commands.push(Command::Word(Pipe::Compute, 3, 7, 1));
        first.commands.push(Command::Topology(3));
        let vertex = D3D12_VERTEX_BUFFER_VIEW {
            BufferLocation: 0x2000,
            SizeInBytes: 256,
            StrideInBytes: 16,
        };
        let vertex_span = first.stash(&[vertex]);
        first.commands.push(Command::VertexBuffers(0, vertex_span));

        let mut second = Chunk::default();
        second.commands.push(Command::Heaps(Vec::new()));
        second.commands.push(Command::View(Pipe::Graphics, Arg::Srv, 0, 0x1000));
        let constants = second.stash(&[11_u32, 22]);
        second.commands.push(Command::Constants(Pipe::Compute, 2, constants, 0));
        second.commands.push(Command::Word(Pipe::Compute, 3, 7, 1));
        second.commands.push(Command::Topology(3));
        let vertex_span = second.stash(&[vertex]);
        second.commands.push(Command::VertexBuffers(0, vertex_span));
        second.commands.push(Command::Dispatch(1, 1, 1));
        second.commands.push(Command::Call(Box::new(|_| {})));
        second.commands.push(Command::View(Pipe::Graphics, Arg::Srv, 0, 0x1000));
        second.commands.push(Command::Topology(3));

        let mut third = Chunk::default();
        third.commands.push(Command::View(Pipe::Graphics, Arg::Srv, 0, 0x1000));
        third.commands.push(Command::Topology(3));

        let mut replay = ReplayState::default();
        assert_eq!(
            decisions(&[&first, &second, &third], &mut replay),
            vec![
                true, true, true, true, true, true,
                false, false, false, false, false, false,
                true, true, true, true,
                false, false,
            ]
        );
    }
}

#[cfg(test)]
mod replay_state_tests {
    use super::{Arg, PipeReplay, RootParam};

    #[test]
    fn repeated_root_views_and_constants_are_elided() {
        let mut state = PipeReplay::default();
        assert!(state.set_view(Arg::Srv, 2, 0x1234));
        assert!(!state.set_view(Arg::Srv, 2, 0x1234));
        assert!(state.set_view(Arg::Uav, 2, 0x1234));

        assert!(state.set_constants(4, &[1, 2, 3, 4], 0));
        assert!(!state.set_constants(4, &[1, 2, 3, 4], 0));
        assert!(!state.set_constants(4, &[3, 4], 2));
        assert!(!state.set_constants(4, &[1, 2, 3, 4], 0));
        assert!(state.set_word(4, 9, 1));
        assert!(!state.set_word(4, 9, 1));
        assert!(!state.set_constants(4, &[1, 9, 3, 4], 0));
        assert!(state.set_constants(4, &[1, 8, 3, 4], 0));
        assert!(!state.set_constants(4, &[1, 8, 3, 4], 0));
    }

    #[test]
    fn switching_root_parameter_kind_discards_incompatible_cached_values() {
        let mut state = PipeReplay::default();
        assert!(state.set_constants(0, &[10, 20], 0));
        assert!(state.set_view(Arg::Table, 0, 0x4000));
        assert!(state.set_constants(0, &[10, 20], 0));
        assert!(matches!(state.params.get(&0), Some(RootParam::Constants(_))));
    }

    #[test]
    fn clearing_root_state_forces_bindings_to_be_reissued() {
        let mut state = PipeReplay::default();
        assert!(state.set_view(Arg::Cbv, 3, 0x8000));
        state.clear();
        assert!(state.set_view(Arg::Cbv, 3, 0x8000));
    }
}

#[cfg(test)]
mod replay_cache_tests {
    use super::{Arg, ReplayState, VertexKey};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D12::{D3D12_VIEWPORT, D3D12_VERTEX_BUFFER_VIEW};

    #[test]
    fn topology_and_fixed_state_setters_skip_identical_values() {
        let mut state = ReplayState::default();
        assert_ne!(state.topology, Some(3));
        state.topology = Some(3);
        assert_eq!(state.topology, Some(3));

        assert!(state.blend(Some([0.0, 0.25, 0.5, 1.0])));
        assert!(!state.blend(Some([0.0, 0.25, 0.5, 1.0])));
        assert!(state.blend(None));
        assert!(!state.blend(None));

        assert!(state.depth(0.0, 1.0));
        assert!(!state.depth(0.0, 1.0));
        assert!(state.depth(0.1, 1.0));
        assert!(state.stencil(7));
        assert!(!state.stencil(7));
    }

    #[test]
    fn descriptor_heap_changes_invalidate_only_root_tables() {
        let mut state = ReplayState::default();
        assert!(state.graphics.set_view(Arg::Srv, 0, 0x1000));
        assert!(state.graphics.set_view(Arg::Table, 1, 0x2000));
        assert!(state.graphics.set_constants(2, &[7, 8], 0));
        assert!(state.compute.set_view(Arg::Table, 3, 0x3000));
        assert!(state.compute.set_view(Arg::Cbv, 4, 0x4000));

        assert!(state.heaps(&[]));
        assert!(matches!(state.graphics.params.get(&0), Some(super::RootParam::View(Arg::Srv, 0x1000))));
        assert!(!state.graphics.params.contains_key(&1));
        assert!(matches!(state.graphics.params.get(&2), Some(super::RootParam::Constants(_))));
        assert!(!state.compute.params.contains_key(&3));
        assert!(matches!(state.compute.params.get(&4), Some(super::RootParam::View(Arg::Cbv, 0x4000))));

        assert!(state.graphics.set_view(Arg::Table, 1, 0x2000));
        assert!(!state.heaps(&[]));
        assert!(matches!(state.graphics.params.get(&1), Some(super::RootParam::View(Arg::Table, 0x2000))));
    }

    #[test]
    fn vertex_buffer_cache_tracks_partial_slot_updates() {
        let mut state = ReplayState::default();
        let views = [
            D3D12_VERTEX_BUFFER_VIEW { BufferLocation: 10, SizeInBytes: 20, StrideInBytes: 4 },
            D3D12_VERTEX_BUFFER_VIEW { BufferLocation: 30, SizeInBytes: 40, StrideInBytes: 8 },
        ];
        assert!(state.vertex_buffers(0, &views));
        assert!(!state.vertex_buffers(0, &views));
        let changed = [D3D12_VERTEX_BUFFER_VIEW { BufferLocation: 99, ..views[1] }];
        assert!(state.vertex_buffers(1, &changed));
        assert!(!state.vertex_buffers(1, &changed));
        assert_eq!(state.vertex.get(&0), Some(&VertexKey(10, 20, 4)));

        // Empty calls are forwarded and invalidate cached slot assumptions.
        assert!(state.vertex_buffers(0, &[]));
        assert!(state.vertex_buffers(0, &views));
    }

    #[test]
    fn viewport_and_scissor_caches_compare_full_values() {
        let mut state = ReplayState::default();
        let viewport = D3D12_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: 1920.0,
            Height: 1080.0,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        assert!(state.viewports(&[viewport]));
        assert!(!state.viewports(&[viewport]));
        let changed = D3D12_VIEWPORT { Width: 1280.0, ..viewport };
        assert!(state.viewports(&[changed]));

        let rect = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert!(state.scissors(&[rect]));
        assert!(!state.scissors(&[rect]));
        let smaller = RECT { right: 1280, ..rect };
        assert!(state.scissors(&[smaller]));
    }

    #[test]
    fn changed_replay_vectors_reuse_existing_allocations() {
        let mut state = ReplayState::default();

        assert!(state.heaps(&[None, None]));
        let heap_ptr = state.heaps.as_ref().unwrap().as_ptr();
        assert!(state.heaps(&[None]));
        assert_eq!(state.heaps.as_ref().unwrap().as_ptr(), heap_ptr);

        let a = D3D12_VIEWPORT {
            TopLeftX: 0.0, TopLeftY: 0.0, Width: 1920.0, Height: 1080.0, MinDepth: 0.0, MaxDepth: 1.0,
        };
        let b = D3D12_VIEWPORT { Width: 1280.0, ..a };
        assert!(state.viewports(&[a, a]));
        let viewport_ptr = state.viewports.as_ref().unwrap().as_ptr();
        assert!(state.viewports(&[b]));
        assert_eq!(state.viewports.as_ref().unwrap().as_ptr(), viewport_ptr);

        let x = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let y = RECT { right: 1280, ..x };
        assert!(state.scissors(&[x, x]));
        let scissor_ptr = state.scissors.as_ref().unwrap().as_ptr();
        assert!(state.scissors(&[y]));
        assert_eq!(state.scissors.as_ref().unwrap().as_ptr(), scissor_ptr);
    }

    #[test]
    fn invalidating_replay_state_forces_previous_bindings_to_be_replayed() {
        let mut state = ReplayState::default();
        let view = D3D12_VERTEX_BUFFER_VIEW { BufferLocation: 1, SizeInBytes: 2, StrideInBytes: 3 };
        assert!(state.vertex_buffers(0, &[view]));
        state.invalidate();
        assert!(state.vertex_buffers(0, &[view]));
        assert_eq!(state.vertex.get(&0), Some(&VertexKey(1, 2, 3)));
    }
}

