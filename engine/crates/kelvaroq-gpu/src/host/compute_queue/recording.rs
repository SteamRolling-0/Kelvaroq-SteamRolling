use super::deferred_record::{Chunk, Command, NativeSection, Stream};
use super::*;
use crate::host::lists::finish::Trace;
use std::ops::Deref;
use std::panic::Location;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, Ordering},
};

pub(crate) mod work {
    pub(crate) const DRAW: u8 = 1;
    pub(crate) const COPY: u8 = 2;
    pub(crate) const BARRIER: u8 = 4;
    pub(crate) const OTHER: u8 = 8;
}

pub(super) fn changes_contents(bits: u8) -> bool {
    bits & !work::BARRIER != 0
}

pub(super) struct KeepContents<'a>(Option<&'a AtomicBool>);

impl Drop for KeepContents<'_> {
    fn drop(&mut self) {
        if let Some(unchanged) = self.0 {
            unchanged.store(true, Ordering::Relaxed);
        }
    }
}

pub(crate) struct Recording<T> {
    native: T,
    seven: ID3D12GraphicsCommandList7,
    shared: Option<Arc<Candidate>>,
    stream: Option<Arc<Stream>>,
    work: Arc<AtomicU8>,
    unchanged: Arc<AtomicBool>,
    pub(in crate::host) finish: Option<Arc<Trace>>,
    mesh: Arc<MeshSlot>,
}

#[derive(Default)]
pub(super) struct MeshSlot {
    bound: AtomicBool,
    last: Mutex<Option<ID3D12PipelineState>>,
}

unsafe impl Send for MeshSlot {}
unsafe impl Sync for MeshSlot {}

struct Candidate {
    device: ID3D12Device,
    valid: AtomicBool,
    begun: AtomicBool,
    commands: Mutex<Option<Commands>>,
}

struct Commands {
    list: ID3D12GraphicsCommandList,
    allocator: ID3D12CommandAllocator,
    dispatched: bool,
    phase: Phase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Recording,
    Closed,
    Reusable,
}

impl<T> Recording<T> {
    #[track_caller]
    pub(crate) fn require_direct(&self) {
        if !crate::submission::record_workers::wide()
            && let Some(stream) = &self.stream
        {
            stream.native(Location::caller());
        }
        if let Some(c) = &self.shared {
            c.valid.store(false, Ordering::Relaxed);
        }
    }

    #[track_caller]
    pub(crate) fn lifecycle(&self) -> &T {
        self.contents_may_change();
        let site = Location::caller();
        if let Some(stream) = &self.stream {
            stream.native(site);
        }
        if let Some(c) = &self.shared {
            c.valid.store(false, Ordering::Relaxed);
        }
        &self.native
    }

    #[inline]
    pub(super) fn note_work(&self, bits: u8) {
        if changes_contents(bits) {
            self.contents_may_change();
        }
        if self.work.load(Ordering::Relaxed) & bits != bits {
            self.work.fetch_or(bits, Ordering::Release);
        }
    }

    #[inline]
    pub(crate) fn work_bits(&self) -> u8 {
        self.work.load(Ordering::Acquire)
    }

    pub(crate) fn mark_contents(&self) {
        self.unchanged.store(true, Ordering::Relaxed);
    }

    pub(crate) fn contents_unchanged(&self) -> bool {
        self.unchanged.load(Ordering::Relaxed)
    }

    #[inline]
    pub(crate) fn contents_may_change(&self) {
        if self.unchanged.load(Ordering::Relaxed) {
            self.unchanged.store(false, Ordering::Relaxed);
        }
    }

    pub(super) fn keep_contents(&self) -> KeepContents<'_> {
        KeepContents(self.contents_unchanged().then_some(&*self.unchanged))
    }

    fn direct_now(&self, site: &'static Location<'static>) {
        if let Some(trace) = &self.finish {
            trace.native(site);
        }
        self.note_work(work::OTHER);
        if let Some(stream) = &self.stream {
            stream.native(site);
        }
        if let Some(c) = &self.shared {
            c.valid.store(false, Ordering::Relaxed);
        }
    }

    pub(super) fn seven(&self, site: &'static Location<'static>) -> &ID3D12GraphicsCommandList7 {
        self.direct_now(site);
        &self.seven
    }

    pub(super) fn raw_kept(&self, site: &'static Location<'static>) -> &T {
        let _kept = self.keep_contents();
        self.direct_now(site);
        &self.native
    }

    #[track_caller]
    fn bind_kept(&self, pso: &ID3D12PipelineState) {
        if !self.capture_wide(|_| Command::Pipeline(pso.clone())) {
            let site = Location::caller();
            self.direct_now(site);
            unsafe { self.seven.SetPipelineState(pso) };
        }
    }

    pub(crate) fn mesh_bound(&self, pso: &ID3D12PipelineState) {
        if crate::host::mesh_park::on() {
            *self.mesh.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(pso.clone());
            self.mesh.bound.store(true, Ordering::Relaxed);
        }
    }

    #[track_caller]
    pub(crate) fn park_mesh(&self) {
        if !self.mesh.bound.load(Ordering::Relaxed) || !self.mesh.bound.swap(false, Ordering::Relaxed) {
            return;
        }
        let Some(park) = crate::host::mesh_park::pipeline(&self.seven) else { return };
        self.bind_kept(&park);
        crate::host::mesh_park::parked();
    }

    #[track_caller]
    pub(crate) fn mesh_ready(&self) {
        if !crate::host::mesh_park::on() || self.mesh.bound.load(Ordering::Relaxed) {
            return;
        }
        let last = self.mesh.last.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(pso) = last {
            self.bind_kept(&pso);
            self.mesh.bound.store(true, Ordering::Relaxed);
            crate::host::mesh_park::bound_again();
        }
    }

    fn mesh_forgotten(&self) {
        self.mesh.bound.store(false, Ordering::Relaxed);
        *self.mesh.last.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    #[track_caller]
    pub(crate) fn native_section(&self) -> NativeSection<'_> {
        self.park_mesh();
        if !crate::submission::record_workers::wide() {
            if let Some(stream) = &self.stream {
                stream.native(Location::caller());
            }
            return NativeSection::enter(None, Location::caller());
        }
        NativeSection::enter(self.stream.as_ref(), Location::caller())
    }

    #[track_caller]
    pub(crate) fn external_section(&self) -> NativeSection<'_> {
        self.park_mesh();
        if let Some(stream) = &self.stream
            && stream.capturing()
        {
            stream.mark_sensitive();
        }
        if crate::submission::record_workers::resume_after_external() {
            return self.native_section();
        }
        self.direct_now(Location::caller());
        NativeSection::enter(None, Location::caller())
    }

    #[track_caller]
    pub(crate) fn guard_sensitive(&self, written: impl IntoIterator<Item = *mut std::ffi::c_void>) {
        let Some(stream) = &self.stream else { return };
        if !crate::submission::sensitive::on() || !crate::submission::record_workers::wide() || !stream.capturing() {
            return;
        }
        if crate::submission::sensitive::any(written) {
            stream.mark_sensitive();
            stream.native(Location::caller());
        }
    }

    #[cfg(test)]
    pub(crate) fn touched_sensitive(&self) -> bool {
        self.stream.as_ref().is_some_and(|s| s.sensitive())
    }

    pub(super) fn capture(&self, make: impl FnOnce(&mut Chunk) -> Command) -> bool {
        let (work, unchanged) = (&self.work, &self.unchanged);
        let captured = self.stream.as_ref().is_some_and(|s| {
            s.capture(|chunk| {
                let command = make(chunk);
                let bits = command.work();
                work.fetch_or(bits, Ordering::Release);
                if changes_contents(bits) {
                    unchanged.store(false, Ordering::Relaxed);
                }
                command
            })
        });
        if captured && let Some(c) = &self.shared {
            c.valid.store(false, Ordering::Relaxed);
        }
        captured
    }

    pub(super) fn capture_wide(&self, make: impl FnOnce(&mut Chunk) -> Command) -> bool {
        self.stream.is_some() && crate::submission::record_workers::wide() && self.capture(make)
    }
}

impl<T> Deref for Recording<T> {
    type Target = T;

    #[track_caller]
    fn deref(&self) -> &T {
        self.park_mesh();
        self.direct_now(Location::caller());
        &self.native
    }
}

impl<T> Drop for Recording<T> {
    fn drop(&mut self) {
        if let Some(stream) = &self.stream {
            stream.quiesce();
        }
    }
}

impl Recording<ID3D12GraphicsCommandList7> {
    #[track_caller]
    pub(crate) fn global_barrier(&self, barrier: crate::submission::barriers::GlobalBarrier) {
        let _kept = self.keep_contents();
        self.park_mesh();
        if !self.capture(|_| Command::Global(barrier)) {
            crate::submission::barriers::record_global(self, barrier);
        }
    }
}

impl Recording<ID3D12GraphicsCommandList> {
    pub(in crate::host) fn identity(&self) -> usize {
        self.native.as_raw() as usize
    }

    pub(in crate::host) fn pair(
        native: ID3D12GraphicsCommandList,
        extended: ID3D12GraphicsCommandList7,
        device: Option<&ID3D12Device>,
    ) -> (Self, Recording<ID3D12GraphicsCommandList7>) {
        Self::with_deferred(
            native,
            extended,
            device,
            crate::submission::record_workers::enabled(),
        )
    }

    pub(super) fn with_deferred(
        native: ID3D12GraphicsCommandList,
        extended: ID3D12GraphicsCommandList7,
        device: Option<&ID3D12Device>,
        enabled: bool,
    ) -> (Self, Recording<ID3D12GraphicsCommandList7>) {
        let stream = enabled.then(|| Stream::new(extended.clone()));
        let work = Arc::new(AtomicU8::new(0));
        let unchanged = Arc::new(AtomicBool::new(false));
        let finish = Trace::for_recording();
        let mesh = Arc::new(MeshSlot::default());
        let shared = device.map(|d| {
            Arc::new(Candidate {
                device: d.clone(),
                valid: AtomicBool::new(false),
                begun: AtomicBool::new(false),
                commands: Mutex::default(),
            })
        });
        (
            Self {
                native,
                seven: extended.clone(),
                shared: shared.clone(),
                stream: stream.clone(),
                work: work.clone(),
                unchanged: unchanged.clone(),
                finish: finish.clone(),
                mesh: mesh.clone(),
            },
            Recording {
                native: extended.clone(),
                seven: extended,
                shared,
                stream,
                work,
                unchanged,
                finish,
                mesh,
            },
        )
    }

    pub(crate) fn begin(&self, markers_open: bool) {
        self.begin_direct(markers_open);
        if let Some(c) = &self.shared {
            c.valid.store(!markers_open, Ordering::Relaxed);
            c.begun.store(!markers_open, Ordering::Relaxed);
        }
    }

    pub(crate) fn begin_direct(&self, markers_open: bool) {
        self.mesh_forgotten();
        if !markers_open && let Some(stream) = &self.stream {
            stream.begin();
        }
    }

    pub(in crate::host) fn close_deferred(&self, closed: Option<Box<dyn FnOnce() + Send>>) -> bool {
        self.park_mesh();
        if !self.stream.as_ref().is_some_and(|s| s.close(closed)) {
            return false;
        }
        if let Some(c) = &self.shared {
            c.close();
            if c.begun.load(Ordering::Relaxed) {
                crate::submission::record_workers::candidate_closed(c.ready());
            }
        }
        true
    }

    pub(in crate::host) fn settle(&self) {
        if let Some(stream) = &self.stream {
            stream.quiesce();
        }
    }

    pub(in crate::host) fn join(&self) -> bool {
        self.stream.as_ref().is_some_and(|s| s.join())
    }

    pub(in crate::host) fn waiting_commands(&self) -> usize {
        self.stream.as_ref().map_or(0, |s| s.waiting_commands())
    }

    pub(in crate::host) fn help(&self) {
        if let Some(stream) = &self.stream {
            stream.help();
        }
    }

    #[cfg(test)]
    pub(in crate::host) fn fail_next_close(&self) {
        if let Some(stream) = &self.stream {
            stream.fail_next_close();
        }
    }

    pub(in crate::host) fn deferred_close_failed(&self) -> bool {
        self.stream.as_ref().is_some_and(|s| s.failed())
    }

    pub(in crate::host) fn clear(&self) {
        if let Some(trace) = &self.finish {
            trace.clear();
        }
        self.work.store(0, Ordering::Release);
        self.unchanged.store(false, Ordering::Relaxed);
        self.mesh_forgotten();
        if let Some(stream) = &self.stream {
            stream.clear();
        }
        if let Some(c) = &self.shared {
            c.valid.store(false, Ordering::Relaxed);
            c.begun.store(false, Ordering::Relaxed);
            let mut slot = c.commands.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cmd) = slot.as_mut() {
                if cmd.phase != Phase::Recording && reuse_enabled() {
                    cmd.phase = Phase::Reusable;
                    cmd.dispatched = false;
                } else {
                    *slot = None;
                }
            }
        }
    }

    #[cfg(test)]
    #[track_caller]
    pub(crate) fn compute(&self, issue: impl Fn(&ID3D12GraphicsCommandList)) {
        self.record(false, issue);
    }

    #[cfg(test)]
    #[track_caller]
    pub(crate) fn dispatch(&self, issue: impl Fn(&ID3D12GraphicsCommandList)) {
        self.record(true, issue);
    }

    #[track_caller]
    fn record(&self, dispatch: bool, issue: impl Fn(&ID3D12GraphicsCommandList)) {
        if let Some(trace) = &self.finish {
            trace.native(Location::caller());
        }
        if let Some(stream) = &self.stream {
            stream.native(Location::caller());
        }
        if dispatch {
            self.note_work(work::DRAW);
        }
        issue(&self.native);
        self.counterpart(dispatch, &issue);
    }

    #[track_caller]
    pub(super) fn mirror(
        &self,
        dispatch: bool,
        make: impl FnOnce(&mut Chunk) -> Command,
        issue: impl Fn(&ID3D12GraphicsCommandList),
    ) {
        let (work, unchanged) = (&self.work, &self.unchanged);
        let captured = self.stream.as_ref().is_some_and(|s| {
            s.capture(|chunk| {
                let command = make(chunk);
                let bits = command.work();
                work.fetch_or(bits, Ordering::Release);
                if changes_contents(bits) {
                    unchanged.store(false, Ordering::Relaxed);
                }
                command
            })
        });
        if captured {
            self.counterpart(dispatch, &issue);
        } else {
            self.record(dispatch, issue);
        }
    }

    #[track_caller]
    pub(super) fn mirror_wide(
        &self,
        dispatch: bool,
        make: impl FnOnce(&mut Chunk) -> Command,
        issue: impl Fn(&ID3D12GraphicsCommandList),
    ) {
        if self.stream.is_some() && crate::submission::record_workers::wide() {
            self.mirror(dispatch, make, issue);
        } else {
            self.record(dispatch, issue);
        }
    }

    fn counterpart(&self, dispatch: bool, issue: &impl Fn(&ID3D12GraphicsCommandList)) {
        let Some(c) = &self.shared else { return };
        if !c.valid.load(Ordering::Relaxed) {
            return;
        }
        let mut commands = c.commands.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cmd) = commands.as_mut()
            && cmd.phase == Phase::Reusable
            && cmd.reopen().is_err()
        {
            *commands = None;
            c.valid.store(false, Ordering::Relaxed);
            return;
        }
        if commands.is_none() {
            *commands = Commands::new(&c.device).ok();
        }
        if let Some(cmd) = commands.as_mut() {
            issue(&cmd.list);
            cmd.dispatched |= dispatch;
        } else {
            c.valid.store(false, Ordering::Relaxed);
        }
    }

    #[track_caller]
    pub(crate) fn compute_pipeline(&self, pso: &ID3D12PipelineState) {
        self.park_mesh();
        if self
            .shared
            .as_ref()
            .is_some_and(|c| c.valid.load(Ordering::Relaxed))
            && !heap_independent(pso)
        {
            self.require_direct();
        }
        self.mirror(
            false,
            |_| Command::Pipeline(pso.clone()),
            |l| unsafe { l.SetPipelineState(pso) },
        );
    }

    pub(in crate::host) fn native_type(&self) -> D3D12_COMMAND_LIST_TYPE {
        unsafe { self.native.GetType() }
    }

    pub(in crate::host) fn close(&self) -> windows::core::Result<()> {
        self.join();
        unsafe { self.native.Close()? };
        if let Some(c) = &self.shared {
            c.close();
        }
        Ok(())
    }

    pub(in crate::host) fn breadcrumb_id(&self) -> usize {
        self.native.as_raw() as usize
    }

    pub(in crate::host) fn direct_list(&self) -> ID3D12CommandList {
        self.join();
        self.native.cast().expect("direct command list")
    }

    pub(in crate::host) fn compute_list(&self) -> Option<ID3D12CommandList> {
        let c = self.shared.as_ref()?;
        if !c.valid.load(Ordering::Relaxed) {
            return None;
        }
        let commands = c.commands.lock().unwrap_or_else(|e| e.into_inner());
        let cmd = commands.as_ref()?;
        (cmd.dispatched && cmd.phase == Phase::Closed)
            .then(|| cmd.list.cast().expect("compute command list"))
    }
}

impl Candidate {
    fn close(&self) {
        let mut slot = self.commands.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cmd) = slot.as_mut()
            && cmd.phase == Phase::Recording
        {
            if unsafe { cmd.list.Close() }.is_ok() {
                cmd.phase = Phase::Closed;
            } else {
                *slot = None;
                self.valid.store(false, Ordering::Relaxed);
            }
        }
    }

    fn ready(&self) -> bool {
        self.valid.load(Ordering::Relaxed)
            && self
                .commands
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|cmd| cmd.dispatched && cmd.phase == Phase::Closed)
    }
}

#[cfg(test)]
std::thread_local! {
    pub(super) static CREATIONS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

fn reuse_enabled() -> bool {
    static REUSE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *REUSE.get_or_init(|| std::env::var("KELVAROQ_COMPUTE_REUSE").as_deref() != Ok("0"))
}

impl Commands {
    fn reopen(&mut self) -> windows::core::Result<()> {
        unsafe {
            self.allocator.Reset()?;
            self.list.Reset(&self.allocator, None)?;
        }
        self.phase = Phase::Recording;
        Ok(())
    }

    fn new(device: &ID3D12Device) -> windows::core::Result<Self> {
        unsafe {
            let allocator: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE)?;
            #[cfg(test)]
            CREATIONS.with(|count| {
                let (a, l) = count.get();
                count.set((a + 1, l));
            });
            let list =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COMPUTE, &allocator, None)?;
            #[cfg(test)]
            CREATIONS.with(|count| {
                let (a, l) = count.get();
                count.set((a, l + 1));
            });
            Ok(Self {
                list,
                allocator,
                dispatched: false,
                phase: Phase::Recording,
            })
        }
    }
}
