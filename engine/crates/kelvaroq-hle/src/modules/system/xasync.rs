// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use crate::modules::system::xgameruntime::{Guid, HRESULT, Interface, Methods, Object, S_OK, add_ref, missing};

pub const PROVIDER: Guid = Guid {
    data1: 0x073b_7dcb,
    data2: 0x1fcf,
    data3: 0x4030,
    data4: [0x94, 0xbe, 0xe3, 0xc9, 0xeb, 0x62, 0x34, 0x28],
};

pub const E_PENDING: HRESULT = 0x8000_000A_u32 as i32;
pub const E_ABORT: HRESULT = 0x8000_4004_u32 as i32;
pub const E_NOTIMPL: HRESULT = 0x8000_4001_u32 as i32;
pub const E_INVALIDARG: HRESULT = 0x8007_0057_u32 as i32;
pub const E_NOT_SUFFICIENT_BUFFER: HRESULT = 0x8007_007A_u32 as i32;
pub const E_ILLEGAL_METHOD_CALL: HRESULT = 0x8000_000E_u32 as i32;

const WORK_PORT: u32 = 0;
const COMPLETION_PORT: u32 = 1;
const INFINITE: u32 = u32::MAX;

type XTaskQueueCallback = extern "system" fn(*mut c_void, bool);
type XTaskQueueMonitorCallback = extern "system" fn(*mut c_void, *const Queue, u32);
type XTaskQueueTerminatedCallback = extern "system" fn(*mut c_void);
type XAsyncCompletionRoutine = extern "system" fn(*mut AsyncBlock);
type XAsyncProvider = extern "system" fn(u32, *const ProviderData) -> HRESULT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum XTaskQueueDispatchMode {
    Manual,
    ThreadPool,
    Serialized,
    Immediate,
}

impl XTaskQueueDispatchMode {
    fn from_raw(mode: u32) -> Option<XTaskQueueDispatchMode> {
        [
            XTaskQueueDispatchMode::Manual,
            XTaskQueueDispatchMode::ThreadPool,
            XTaskQueueDispatchMode::Serialized,
            XTaskQueueDispatchMode::Immediate,
        ]
        .get(mode as usize)
        .copied()
    }
}

#[derive(Clone, Copy)]
enum TaskCall {
    Callback(XTaskQueueCallback),
    Completion(XAsyncCompletionRoutine),
}

#[derive(Clone, Copy)]
struct QueuedCallback {
    context: usize,
    call: TaskCall,
}

impl QueuedCallback {
    fn new(context: *mut c_void, callback: XTaskQueueCallback) -> QueuedCallback {
        QueuedCallback {
            context: context as usize,
            call: TaskCall::Callback(callback),
        }
    }

    fn completion(block: *mut AsyncBlock, routine: XAsyncCompletionRoutine) -> QueuedCallback {
        QueuedCallback {
            context: block as usize,
            call: TaskCall::Completion(routine),
        }
    }

    fn run(self, canceled: bool) {
        match self.call {
            TaskCall::Callback(callback) => callback(self.context as *mut c_void, canceled),
            TaskCall::Completion(routine) => routine(self.context as *mut AsyncBlock),
        }
    }
}

struct Port {
    mode: XTaskQueueDispatchMode,
    tasks: Mutex<VecDeque<QueuedCallback>>,
    ready: Condvar,
}

impl Port {
    fn new(mode: XTaskQueueDispatchMode) -> Arc<Port> {
        let port = Arc::new(Port {
            mode,
            tasks: Mutex::default(),
            ready: Condvar::new(),
        });
        if mode == XTaskQueueDispatchMode::Serialized {
            let worker = port.clone();
            std::thread::spawn(move || {
                kelvaroq_tracy::thread_name("xasync: serialized port");
                crate::modules::system::placement::title_thread();
                loop {
                    match worker.take(1000, || false) {
                        Some(task) => task.run(false),
                        None if Arc::strong_count(&worker) == 1 => break,
                        None => {}
                    }
                }
            });
        }
        port
    }

    fn submit(&self, task: QueuedCallback) {
        match self.mode {
            XTaskQueueDispatchMode::Immediate => task.run(false),
            XTaskQueueDispatchMode::ThreadPool => CALLBACK_POOL.submit(task),
            XTaskQueueDispatchMode::Manual | XTaskQueueDispatchMode::Serialized => {
                lock_unpoisoned(&self.tasks).push_back(task);
                self.ready.notify_one();
            }
        }
    }

    fn take(&self, timeout_ms: u32, ended: impl Fn() -> bool) -> Option<QueuedCallback> {
        let waiting = |t: &mut VecDeque<QueuedCallback>| t.is_empty() && !ended();
        let tasks = lock_unpoisoned(&self.tasks);
        let mut tasks = if timeout_ms == INFINITE {
            self.ready
                .wait_while(tasks, waiting)
                .unwrap_or_else(|e| e.into_inner())
        } else {
            let timeout = Duration::from_millis(timeout_ms.into());
            self.ready
                .wait_timeout_while(tasks, timeout, waiting)
                .unwrap_or_else(|e| e.into_inner())
                .0
        };
        tasks.pop_front()
    }
}

struct CallbackPool {
    state: Mutex<(VecDeque<QueuedCallback>, usize)>,
    ready: Condvar,
}

static CALLBACK_POOL: CallbackPool = CallbackPool {
    state: Mutex::new((VecDeque::new(), 0)),
    ready: Condvar::new(),
};

impl CallbackPool {
    fn submit(&'static self, task: QueuedCallback) {
        let mut state = lock_unpoisoned(&self.state);
        state.0.push_back(task);
        if state.0.len() > state.1 {
            std::thread::spawn(move || {
                kelvaroq_tracy::thread_name("xasync: worker");
                crate::modules::system::placement::title_thread();
                self.work()
            });
        } else {
            self.ready.notify_one();
        }
    }

    fn work(&self) {
        let mut state = lock_unpoisoned(&self.state);
        loop {
            while state.0.is_empty() {
                state.1 += 1;
                state = self.ready.wait(state).unwrap_or_else(|e| e.into_inner());
                state.1 -= 1;
            }
            let task = state.0.pop_front();
            drop(state);
            if let Some(task) = task {
                task.run(false);
            }
            state = lock_unpoisoned(&self.state);
        }
    }
}

pub struct Queue {
    ports: [Arc<Port>; 2],
    monitors: Mutex<Vec<(u64, usize, usize)>>,
    terminated: AtomicBool,
}

impl Queue {
    fn new(ports: [Arc<Port>; 2]) -> Arc<Queue> {
        Arc::new(Queue {
            ports,
            monitors: Mutex::default(),
            terminated: AtomicBool::new(false),
        })
    }

    fn submit(self: &Arc<Self>, port: u32, delay_ms: u32, task: QueuedCallback) -> HRESULT {
        if port > COMPLETION_PORT {
            return E_INVALIDARG;
        }
        if self.terminated.load(Ordering::Acquire) {
            return E_ABORT;
        }
        if delay_ms == 0 {
            self.deliver(port, task);
        } else {
            let queue = self.clone();
            std::thread::spawn(move || {
                crate::modules::system::placement::title_thread();
                std::thread::sleep(Duration::from_millis(delay_ms.into()));
                queue.deliver(port, task);
            });
        }
        S_OK
    }

    fn deliver(self: &Arc<Self>, port: u32, task: QueuedCallback) {
        self.ports[port as usize].submit(task);
        let monitors = lock_unpoisoned(&self.monitors).clone();
        for (_, context, callback) in monitors {
            let callback: XTaskQueueMonitorCallback = unsafe { std::mem::transmute(callback) };
            callback(context as *mut c_void, Arc::as_ptr(self), port);
        }
    }
}

fn lock_unpoisoned<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

static PROCESS_TASK_QUEUE: Mutex<Option<Option<Arc<Queue>>>> = Mutex::new(None);

fn process_task_queue() -> Option<Arc<Queue>> {
    lock_unpoisoned(&PROCESS_TASK_QUEUE)
        .get_or_insert_with(|| {
            Some(Queue::new([
                Port::new(XTaskQueueDispatchMode::ThreadPool),
                Port::new(XTaskQueueDispatchMode::ThreadPool),
            ]))
        })
        .clone()
}

fn queue_from_handle(handle: *const Queue) -> Option<Arc<Queue>> {
    if handle.is_null() {
        return process_task_queue();
    }
    unsafe {
        Arc::increment_strong_count(handle);
        Some(Arc::from_raw(handle))
    }
}

pub fn XTaskQueueCreate(work: u32, completion: u32, out: *mut *const Queue) -> HRESULT {
    let (Some(work), Some(completion)) = (XTaskQueueDispatchMode::from_raw(work), XTaskQueueDispatchMode::from_raw(completion)) else {
        return E_INVALIDARG;
    };
    if out.is_null() {
        return E_INVALIDARG;
    }
    let queue = Queue::new([Port::new(work), Port::new(completion)]);
    unsafe { out.write(Arc::into_raw(queue)) };
    S_OK
}

pub fn XTaskQueueGetPort(handle: *const Queue, port: u32, out: *mut *const c_void) -> HRESULT {
    let Some(queue) = queue_from_handle(handle) else {
        return E_INVALIDARG;
    };
    if port > COMPLETION_PORT || out.is_null() {
        return E_INVALIDARG;
    }
    unsafe { out.write(Arc::as_ptr(&queue.ports[port as usize]).cast()) };
    S_OK
}

pub fn XTaskQueueCreateComposite(
    work: *const c_void,
    completion: *const c_void,
    out: *mut *const Queue,
) -> HRESULT {
    if work.is_null() || completion.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let port = |p: *const c_void| {
        unsafe {
            Arc::increment_strong_count(p.cast::<Port>());
            Arc::from_raw(p.cast::<Port>())
        }
    };
    let queue = Queue::new([port(work), port(completion)]);
    unsafe { out.write(Arc::into_raw(queue)) };
    S_OK
}

pub fn XTaskQueueDuplicateHandle(handle: *const Queue, out: *mut *const Queue) -> HRESULT {
    match queue_from_handle(handle) {
        Some(queue) if !out.is_null() => {
            unsafe { out.write(Arc::into_raw(queue)) };
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

pub fn XTaskQueueCloseHandle(handle: *const Queue) {
    if !handle.is_null() {
        unsafe { Arc::decrement_strong_count(handle) };
    }
}

pub fn XTaskQueueDispatch(handle: *const Queue, port: u32, timeout_ms: u32) -> bool {
    let Some(queue) = queue_from_handle(handle) else {
        return false;
    };
    let Some(port) = queue.ports.get(port as usize) else {
        return false;
    };
    if port.mode != XTaskQueueDispatchMode::Manual {
        return false;
    }
    match port.take(timeout_ms, || queue.terminated.load(Ordering::Acquire)) {
        Some(task) => {
            task.run(false);
            true
        }
        None => false,
    }
}

pub fn XTaskQueueSubmitDelayedCallback(
    handle: *const Queue,
    port: u32,
    delay_ms: u32,
    context: *mut c_void,
    callback: Option<XTaskQueueCallback>,
) -> HRESULT {
    match (queue_from_handle(handle), callback) {
        (Some(queue), Some(callback)) => queue.submit(port, delay_ms, QueuedCallback::new(context, callback)),
        _ => E_INVALIDARG,
    }
}

pub(crate) fn hold_queue(handle: *const c_void) -> Option<Arc<Queue>> {
    queue_from_handle(handle.cast())
}

pub(crate) fn on_completion(queue: &Arc<Queue>, run: Box<dyn FnOnce() + Send>) -> HRESULT {
    type Run = Box<dyn FnOnce() + Send>;
    extern "system" fn run_boxed(context: *mut c_void, canceled: bool) {
        let run = unsafe { Box::from_raw(context.cast::<Run>()) };
        if !canceled {
            run();
        }
    }
    let context = Box::into_raw(Box::new(run)).cast::<c_void>();
    let hr = queue.submit(COMPLETION_PORT, 0, QueuedCallback::new(context, run_boxed));
    if hr != S_OK {
        drop(unsafe { Box::from_raw(context.cast::<Run>()) });
    }
    hr
}

pub fn XTaskQueueTerminate(
    handle: *const Queue,
    _wait: bool,
    context: *mut c_void,
    callback: Option<XTaskQueueTerminatedCallback>,
) -> HRESULT {
    let Some(queue) = queue_from_handle(handle) else {
        return E_INVALIDARG;
    };
    queue.terminated.store(true, Ordering::Release);
    for port in &queue.ports {
        let pending: Vec<QueuedCallback> = lock_unpoisoned(&port.tasks).drain(..).collect();
        port.ready.notify_all();
        for task in pending {
            task.run(true);
        }
    }
    if let Some(callback) = callback {
        callback(context);
    }
    S_OK
}

static MONITOR_TOKEN_COUNTER: AtomicU64 = AtomicU64::new(1);

pub fn XTaskQueueRegisterMonitor(
    handle: *const Queue,
    context: *mut c_void,
    callback: Option<XTaskQueueMonitorCallback>,
    token: *mut u64,
) -> HRESULT {
    let (Some(queue), Some(callback)) = (queue_from_handle(handle), callback) else {
        return E_INVALIDARG;
    };
    if token.is_null() {
        return E_INVALIDARG;
    }
    let id = MONITOR_TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed);
    lock_unpoisoned(&queue.monitors).push((id, context as usize, callback as usize));
    unsafe { token.write(id) };
    S_OK
}

pub fn XTaskQueueUnregisterMonitor(handle: *const Queue, token: u64) {
    if let Some(queue) = queue_from_handle(handle) {
        lock_unpoisoned(&queue.monitors).retain(|m| m.0 != token);
    }
}

pub fn XTaskQueueGetCurrentProcessTaskQueue(out: *mut *const Queue) -> bool {
    let found = process_task_queue();
    if !out.is_null() {
        unsafe { out.write(found.clone().map_or(std::ptr::null(), Arc::into_raw)) };
    }
    found.is_some()
}

pub fn XTaskQueueSetCurrentProcessTaskQueue(handle: *const Queue) {
    let new = if handle.is_null() {
        None
    } else {
        queue_from_handle(handle)
    };
    *lock_unpoisoned(&PROCESS_TASK_QUEUE) = Some(new);
}

#[repr(C)]
pub struct AsyncBlock {
    pub queue: *const Queue,
    pub context: *mut c_void,
    pub callback: Option<XAsyncCompletionRoutine>,
    pub internal: [usize; 4],
}

#[repr(C)]
pub struct ProviderData {
    pub block: *mut AsyncBlock,
    pub buffer_size: usize,
    pub buffer: *mut c_void,
    pub context: *mut c_void,
}

const OP_BEGIN: u32 = 0;
const OP_DO_WORK: u32 = 1;
const OP_GET_RESULT: u32 = 2;
const OP_CANCEL: u32 = 3;
const OP_CLEANUP: u32 = 4;

#[derive(Default)]
struct CallState {
    completing: bool,
    done: bool,
}

struct AsyncCall {
    provider: XAsyncProvider,
    context: usize,
    identity: usize,
    queue: Option<Arc<Queue>>,
    state: Mutex<CallState>,
    finished: Condvar,
}

fn holds_call_state() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_XASYNC_HOLD").ok().is_none_or(|v| v.trim() != "0"))
}

fn call_queue(call: &AsyncCall, block: *mut AsyncBlock) -> Option<Arc<Queue>> {
    if holds_call_state() {
        return call.queue.clone();
    }
    queue_from_handle(unsafe { (*block).queue })
}

impl AsyncCall {
    fn provider(
        &self,
        op: u32,
        block: *mut AsyncBlock,
        size: usize,
        buffer: *mut c_void,
    ) -> HRESULT {
        let data = ProviderData {
            block,
            buffer_size: size,
            buffer,
            context: self.context as *mut c_void,
        };
        (self.provider)(op, &data)
    }
}

static LIVE_CALLS: LazyLock<Mutex<HashMap<usize, Arc<AsyncCall>>>> = LazyLock::new(Default::default);

fn live_call(block: *mut AsyncBlock) -> Option<Arc<AsyncCall>> {
    lock_unpoisoned(&LIVE_CALLS).get(&(block as usize)).cloned()
}

fn system_area_words(block: *mut AsyncBlock) -> (&'static AtomicUsize, &'static AtomicUsize) {
    unsafe {
        let internal = std::ptr::addr_of_mut!((*block).internal).cast::<AtomicUsize>();
        (&*internal.add(1), &*internal.add(2))
    }
}

fn block_status(block: *mut AsyncBlock) -> HRESULT {
    system_area_words(block).0.load(Ordering::Acquire) as u32 as i32
}

pub fn XAsyncBegin(
    block: *mut AsyncBlock,
    context: *mut c_void,
    identity: *const c_void,
    _identity_name: *const u8,
    provider: Option<XAsyncProvider>,
) -> HRESULT {
    let Some(provider) = provider else {
        return E_INVALIDARG;
    };
    let call = match register_call(block, context, identity, provider) {
        Ok(call) => call,
        Err(hr) => return hr,
    };
    let hr = call.provider(OP_BEGIN, block, 0, std::ptr::null_mut());
    if hr < 0 {
        XAsyncComplete(block, hr, 0);
    }
    S_OK
}

fn register_call(
    block: *mut AsyncBlock,
    context: *mut c_void,
    identity: *const c_void,
    provider: XAsyncProvider,
) -> Result<Arc<AsyncCall>, HRESULT> {
    if block.is_null() || live_call(block).is_some() {
        return Err(E_INVALIDARG);
    }
    let (status, size) = system_area_words(block);
    status.store(E_PENDING as u32 as usize, Ordering::Release);
    size.store(0, Ordering::Release);
    let queue = holds_call_state().then(|| queue_from_handle(unsafe { (*block).queue })).flatten();
    let call = Arc::new(AsyncCall {
        provider,
        context: context as usize,
        identity: identity as usize,
        queue,
        state: Mutex::default(),
        finished: Condvar::new(),
    });
    lock_unpoisoned(&LIVE_CALLS).insert(block as usize, call.clone());
    Ok(call)
}

mod deferred;
pub(crate) use deferred::Deferred;

pub fn XAsyncSchedule(block: *mut AsyncBlock, delay_ms: u32) -> HRESULT {
    extern "system" fn run_do_work(block: *mut c_void, canceled: bool) {
        let block = block.cast::<AsyncBlock>();
        let Some(call) = live_call(block) else { return };
        let hr = if canceled {
            E_ABORT
        } else {
            call.provider(OP_DO_WORK, block, 0, std::ptr::null_mut())
        };
        if hr != E_PENDING {
            XAsyncComplete(block, hr, 0);
        }
    }
    if block.is_null() {
        return E_INVALIDARG;
    }
    let Some(call) = live_call(block) else {
        return E_INVALIDARG;
    };
    match call_queue(&call, block) {
        Some(queue) => queue.submit(WORK_PORT, delay_ms, QueuedCallback::new(block.cast(), run_do_work)),
        None => E_INVALIDARG,
    }
}

pub fn XAsyncComplete(block: *mut AsyncBlock, result: HRESULT, required_size: usize) {
    let Some(call) = live_call(block) else { return };
    complete_call(block, call, result, required_size);
}

fn complete_call(block: *mut AsyncBlock, call: Arc<AsyncCall>, result: HRESULT, required_size: usize) {
    extern "system" fn run_completion_routine(block: *mut c_void, _canceled: bool) {
        let block = block.cast::<AsyncBlock>();
        if let Some(routine) = unsafe { (*block).callback } {
            routine(block);
        }
    }
    if result == E_PENDING {
        return;
    }
    {
        let mut state = lock_unpoisoned(&call.state);
        if state.completing {
            return;
        }
        state.completing = true;
    }
    let routine = unsafe { (*block).callback };
    let queue = routine.and_then(|_| call_queue(&call, block));
    let (status, size) = system_area_words(block);
    let ends = result < 0 || required_size == 0;
    if ends {
        call.provider(OP_CLEANUP, block, 0, std::ptr::null_mut());
    }
    {
        let mut calls = lock_unpoisoned(&LIVE_CALLS);
        let mut state = lock_unpoisoned(&call.state);
        if ends && calls.get(&(block as usize)).is_some_and(|listed| Arc::ptr_eq(listed, &call)) {
            calls.remove(&(block as usize));
        }
        size.store(required_size, Ordering::Release);
        status.store(result as u32 as usize, Ordering::Release);
        state.done = true;
        call.finished.notify_all();
    }
    if let Some(routine) = routine {
        let task = if holds_call_state() {
            QueuedCallback::completion(block, routine)
        } else {
            QueuedCallback::new(block.cast(), run_completion_routine)
        };
        match queue {
            Some(queue) if queue.submit(COMPLETION_PORT, 0, task) == S_OK => {}
            _ => task.run(true),
        }
    }
}

pub fn XAsyncGetStatus(block: *mut AsyncBlock, wait: bool) -> HRESULT {
    if block.is_null() {
        return E_INVALIDARG;
    }
    if wait && let Some(call) = live_call(block) {
        let state = lock_unpoisoned(&call.state);
        drop(call.finished.wait_while(state, |s| !s.done));
    }
    block_status(block)
}

pub fn XAsyncGetResultSize(block: *mut AsyncBlock, out: *mut usize) -> HRESULT {
    if block.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let hr = block_status(block);
    if hr >= 0 {
        unsafe { out.write(system_area_words(block).1.load(Ordering::Acquire)) };
    }
    hr
}

pub fn XAsyncCancel(block: *mut AsyncBlock) {
    if let Some(call) = live_call(block) {
        if lock_unpoisoned(&call.state).completing {
            return;
        }
        call.provider(OP_CANCEL, block, 0, std::ptr::null_mut());
        if Deferred::saves_enabled() {
            complete_call(block, call, E_ABORT, 0);
        } else {
            XAsyncComplete(block, E_ABORT, 0);
        }
    }
}

pub fn XAsyncGetResult(
    block: *mut AsyncBlock,
    identity: *const c_void,
    buffer_size: usize,
    buffer: *mut c_void,
    used: *mut usize,
) -> HRESULT {
    if block.is_null() {
        return E_INVALIDARG;
    }
    let hr = block_status(block);
    let size = system_area_words(block).1.load(Ordering::Acquire);
    if hr < 0 || size == 0 {
        if hr >= 0 && !used.is_null() {
            unsafe { used.write(0) };
        }
        return hr;
    }
    let call = {
        let mut calls = lock_unpoisoned(&LIVE_CALLS);
        let Some(call) = calls.get(&(block as usize)) else {
            return E_ILLEGAL_METHOD_CALL;
        };
        if call.identity != identity as usize {
            return E_INVALIDARG;
        }
        if buffer_size < size || buffer.is_null() {
            return E_NOT_SUFFICIENT_BUFFER;
        }
        calls.remove(&(block as usize)).expect("listed: checked above")
    };
    let hr = call.provider(OP_GET_RESULT, block, buffer_size, buffer);
    if !used.is_null() {
        unsafe { used.write(size) };
    }
    call.provider(OP_CLEANUP, block, 0, std::ptr::null_mut());
    hr
}

pub fn finished(block: *mut AsyncBlock, identity: *const c_void, hr: HRESULT) -> HRESULT {
    finished_with(
        block,
        identity,
        if hr < 0 { Err(hr) } else { Ok(Vec::new()) },
    )
}

pub fn finished_with(
    block: *mut AsyncBlock,
    identity: *const c_void,
    result: Result<Vec<u8>, HRESULT>,
) -> HRESULT {
    type Data = Result<Vec<u8>, HRESULT>;
    extern "system" fn provider(op: u32, data: *const ProviderData) -> HRESULT {
        let data = unsafe { &*data };
        let result = data.context.cast::<Data>();
        match op {
            OP_CLEANUP => drop(unsafe { Box::from_raw(result) }),
            OP_BEGIN => {
                let (hr, len) = match unsafe { &*result } {
                    Ok(bytes) => (S_OK, bytes.len()),
                    Err(hr) => (*hr, 0),
                };
                XAsyncComplete(data.block, hr, len);
            }
            OP_GET_RESULT => unsafe {
                if let Ok(bytes) = &*result {
                    data.buffer
                        .cast::<u8>()
                        .copy_from(bytes.as_ptr(), bytes.len());
                }
            },
            _ => {}
        }
        S_OK
    }
    let context = Box::into_raw(Box::new(result));
    let hr = XAsyncBegin(
        block,
        context.cast(),
        identity,
        std::ptr::null(),
        Some(provider),
    );
    if hr < 0 {
        drop(unsafe { Box::from_raw(context) });
    }
    hr
}

pub fn finish_after_work(
    block: *mut AsyncBlock,
    identity: *const c_void,
    work: impl FnOnce() -> Result<Vec<u8>, HRESULT> + Send + 'static,
) -> HRESULT {
    type Data = Mutex<(Option<Box<dyn FnOnce() -> Result<Vec<u8>, HRESULT> + Send>>, Vec<u8>)>;
    extern "system" fn provider(op: u32, data: *const ProviderData) -> HRESULT {
        let data = unsafe { &*data };
        let state = data.context.cast::<Data>();
        match op {
            OP_CLEANUP => drop(unsafe { Box::from_raw(state) }),
            OP_BEGIN => {
                let work = unsafe { &*state }.lock().unwrap_or_else(|e| e.into_inner()).0.take();
                let (block, state) = (data.block as usize, state as usize);
                std::thread::spawn(move || {
                    kelvaroq_tracy::thread_name("xasync: asynchronous work");
                    crate::modules::system::placement::title_thread();
                    let result = work.map_or(Err(E_ABORT), |work| work());
                    let (hr, len) = match &result {
                        Ok(bytes) => (S_OK, bytes.len()),
                        Err(hr) => (*hr, 0),
                    };
                    if let Ok(bytes) = result {
                        let state = unsafe { &*(state as *const Data) };
                        state.lock().unwrap_or_else(|e| e.into_inner()).1 = bytes;
                    }
                    XAsyncComplete(block as *mut AsyncBlock, hr, len);
                });
            }
            OP_GET_RESULT => unsafe {
                let state = (*state).lock().unwrap_or_else(|e| e.into_inner());
                data.buffer
                    .cast::<u8>()
                    .copy_from(state.1.as_ptr(), state.1.len());
            },
            _ => {}
        }
        S_OK
    }
    let state: Box<Data> = Box::new(Mutex::new((Some(Box::new(work)), Vec::new())));
    let context = Box::into_raw(state);
    let hr = XAsyncBegin(block, context.cast(), identity, std::ptr::null(), Some(provider));
    if hr < 0 {
        drop(unsafe { Box::from_raw(context) });
    }
    hr
}

pub fn result<T>(block: *mut AsyncBlock, identity: *const c_void, out: *mut T) -> HRESULT {
    XAsyncGetResult(
        block,
        identity,
        size_of::<T>(),
        out.cast(),
        std::ptr::null_mut(),
    )
}

pub fn bytes<T: Copy>(value: T) -> Vec<u8> {
    unsafe { std::slice::from_raw_parts((&raw const value).cast::<u8>(), size_of::<T>()) }.to_vec()
}

type XAsyncWork = extern "system" fn(*mut AsyncBlock) -> HRESULT;

pub fn XAsyncRun(block: *mut AsyncBlock, work: Option<XAsyncWork>) -> HRESULT {
    extern "system" fn provider(op: u32, data: *const ProviderData) -> HRESULT {
        let data = unsafe { &*data };
        match op {
            OP_BEGIN => XAsyncSchedule(data.block, 0),
            OP_DO_WORK => {
                let work = unsafe { std::mem::transmute::<*mut c_void, XAsyncWork>(data.context) };
                work(data.block)
            }
            _ => S_OK,
        }
    }
    let Some(work) = work else {
        return E_INVALIDARG;
    };
    let identity = XAsyncRun as *const c_void;
    XAsyncBegin(
        block,
        work as *mut c_void,
        identity,
        std::ptr::null(),
        Some(provider),
    )
}

pub static OBJECT: Object = Object::new("task queue", &TASK_QUEUE_METHODS);

pub const INTERFACES: &[Interface] = &[(PROVIDER, PROVIDER, &OBJECT)];

type This = *const Object;
extern "system" fn x_async_get_status(_: This, b: *mut AsyncBlock, wait: u8) -> HRESULT {
    XAsyncGetStatus(b, wait != 0)
}
extern "system" fn x_async_get_result_size(_: This, b: *mut AsyncBlock, out: *mut usize) -> HRESULT {
    XAsyncGetResultSize(b, out)
}
extern "system" fn x_async_cancel(_: This, b: *mut AsyncBlock) {
    XAsyncCancel(b)
}
extern "system" fn x_async_run(_: This, b: *mut AsyncBlock, work: Option<XAsyncWork>) -> HRESULT {
    XAsyncRun(b, work)
}
extern "system" fn x_async_begin(
    _: This,
    b: *mut AsyncBlock,
    context: *mut c_void,
    identity: *const c_void,
    name: *const u8,
    provider: Option<XAsyncProvider>,
) -> HRESULT {
    XAsyncBegin(b, context, identity, name, provider)
}
extern "system" fn x_async_schedule(_: This, b: *mut AsyncBlock, delay: u32) -> HRESULT {
    XAsyncSchedule(b, delay)
}
extern "system" fn x_async_complete(_: This, b: *mut AsyncBlock, hr: HRESULT, size: usize) {
    XAsyncComplete(b, hr, size)
}
extern "system" fn x_async_get_result(
    _: This,
    b: *mut AsyncBlock,
    identity: *const c_void,
    size: usize,
    buffer: *mut c_void,
    used: *mut usize,
) -> HRESULT {
    XAsyncGetResult(b, identity, size, buffer, used)
}
extern "system" fn x_task_queue_create(
    _: This,
    work: u32,
    completion: u32,
    out: *mut *const Queue,
) -> HRESULT {
    XTaskQueueCreate(work, completion, out)
}
extern "system" fn x_task_queue_create_composite(
    _: This,
    work: *const c_void,
    completion: *const c_void,
    out: *mut *const Queue,
) -> HRESULT {
    XTaskQueueCreateComposite(work, completion, out)
}
extern "system" fn x_task_queue_get_port(
    _: This,
    q: *const Queue,
    port: u32,
    out: *mut *const c_void,
) -> HRESULT {
    XTaskQueueGetPort(q, port, out)
}
extern "system" fn x_task_queue_duplicate_handle(_: This, q: *const Queue, out: *mut *const Queue) -> HRESULT {
    XTaskQueueDuplicateHandle(q, out)
}
extern "system" fn x_task_queue_dispatch(_: This, q: *const Queue, port: u32, timeout: u32) -> bool {
    XTaskQueueDispatch(q, port, timeout)
}
extern "system" fn x_task_queue_close_handle(_: This, q: *const Queue) {
    XTaskQueueCloseHandle(q)
}
extern "system" fn x_task_queue_submit_callback(
    _: This,
    q: *const Queue,
    port: u32,
    context: *mut c_void,
    callback: Option<XTaskQueueCallback>,
) -> HRESULT {
    XTaskQueueSubmitDelayedCallback(q, port, 0, context, callback)
}
extern "system" fn x_task_queue_submit_delayed_callback(
    _: This,
    q: *const Queue,
    port: u32,
    delay: u32,
    context: *mut c_void,
    callback: Option<XTaskQueueCallback>,
) -> HRESULT {
    XTaskQueueSubmitDelayedCallback(q, port, delay, context, callback)
}
extern "system" fn x_task_queue_terminate(
    _: This,
    q: *const Queue,
    wait: u8,
    context: *mut c_void,
    callback: Option<XTaskQueueTerminatedCallback>,
) -> HRESULT {
    XTaskQueueTerminate(q, wait != 0, context, callback)
}
extern "system" fn x_task_queue_register_monitor(
    _: This,
    q: *const Queue,
    context: *mut c_void,
    callback: Option<XTaskQueueMonitorCallback>,
    token: *mut u64,
) -> HRESULT {
    XTaskQueueRegisterMonitor(q, context, callback, token)
}
extern "system" fn x_task_queue_unregister_monitor(_: This, q: *const Queue, token: u64) {
    XTaskQueueUnregisterMonitor(q, token)
}
extern "system" fn x_task_queue_get_current_process_task_queue(_: This, out: *mut *const Queue) -> bool {
    XTaskQueueGetCurrentProcessTaskQueue(out)
}
extern "system" fn x_task_queue_set_current_process_task_queue(_: This, q: *const Queue) {
    XTaskQueueSetCurrentProcessTaskQueue(q)
}
extern "system" fn check_thread_not_time_critical(_: This) {}

static TASK_QUEUE_METHODS: Methods<31> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    x_async_get_status as *const (),
    x_async_get_result_size as *const (),
    x_async_cancel as *const (),
    x_async_run as *const (),
    x_async_begin as *const (),
    missing::<8> as *const (),
    x_async_schedule as *const (),
    x_async_complete as *const (),
    x_async_get_result as *const (),
    x_task_queue_create as *const (),
    x_task_queue_create_composite as *const (),
    x_task_queue_get_port as *const (),
    x_task_queue_duplicate_handle as *const (),
    x_task_queue_dispatch as *const (),
    x_task_queue_close_handle as *const (),
    x_task_queue_submit_callback as *const (),
    x_task_queue_submit_delayed_callback as *const (),
    missing::<20> as *const (),
    missing::<21> as *const (),
    x_task_queue_terminate as *const (),
    x_task_queue_register_monitor as *const (),
    x_task_queue_unregister_monitor as *const (),
    x_task_queue_get_current_process_task_queue as *const (),
    x_task_queue_set_current_process_task_queue as *const (),
    missing::<27> as *const (),
    missing::<28> as *const (),
    check_thread_not_time_critical as *const (),
    missing::<30> as *const (),
]);
