use super::*;

mod admission;
mod deferred_record;
mod recording;
pub(crate) use deferred_record::{Arg as RootView, Call, TargetSet, helps, longest_first};
pub(crate) use recording::{Recording, work};

pub(crate) fn asynchronous() -> bool {
    static ASYNC: OnceLock<bool> = OnceLock::new();
    *ASYNC.get_or_init(|| chosen(std::env::var("KELVAROQ_ASYNC_COMPUTE").ok().as_deref()))
}

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        asynchronous() || chosen(std::env::var("KELVAROQ_COMPUTE_QUEUE").ok().as_deref())
    })
}

fn chosen(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

pub(super) struct ComputeQueue {
    queue: ID3D12CommandQueue,
    auxiliary_type: D3D12_COMMAND_LIST_TYPE,
    incoming: ID3D12Fence,
    outgoing: ID3D12Fence,
    serial: Mutex<u64>,
}

impl ComputeQueue {
    pub(super) fn new(device: &ID3D12Device) -> windows::core::Result<Self> {
        unsafe {
            Ok(Self {
                queue: device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
                    ..Default::default()
                })?,
                auxiliary_type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
                incoming: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                outgoing: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                serial: Mutex::new(0),
            })
        }
    }

    pub(super) fn own_timeline(&mut self, owner: &mut ID3D12CommandQueue) {
        std::mem::swap(owner, &mut self.queue);
        self.auxiliary_type = D3D12_COMMAND_LIST_TYPE_DIRECT;
    }

    pub(super) unsafe fn execute(
        &self,
        owner: &ID3D12CommandQueue,
        lists: &[Option<ID3D12CommandList>],
    ) -> windows::core::Result<()> {
        let auxiliary = |l: &Option<ID3D12CommandList>| {
            l.as_ref()
                .is_some_and(|l| unsafe { l.GetType() } == self.auxiliary_type)
        };
        let mut serial = self.serial.lock().unwrap_or_else(|e| e.into_inner());
        for run in lists.chunk_by(|a, b| auxiliary(a) == auxiliary(b)) {
            if auxiliary(&run[0]) {
                *serial = serial.checked_add(1).expect("compute fence exhausted");
                let value = *serial;
                unsafe {
                    owner.Signal(&self.incoming, value)?;
                    self.queue.Wait(&self.incoming, value)?;
                    crate::host::queue_lock::serial(|| self.queue.ExecuteCommandLists(run));
                    self.queue.Signal(&self.outgoing, value)?;
                    owner.Wait(&self.outgoing, value)?;
                }
            } else {
                crate::host::queue_lock::serial(|| unsafe { owner.ExecuteCommandLists(run) });
            }
        }
        Ok(())
    }
}

pub(super) fn select_groups<T: Clone>(
    lists: &mut [Option<T>],
    ends: &[usize],
    mut candidates: &[(usize, T)],
) {
    if candidates.is_empty() {
        return;
    }
    let mut start = 0;
    for end in ends.iter().copied().chain(std::iter::once(lists.len())) {
        let (group, rest) = candidates.split_at(candidates.partition_point(|(at, _)| *at < end));
        if group.len() == end - start {
            for (at, native) in group {
                lists[*at] = Some(native.clone());
            }
        }
        candidates = rest;
        start = end;
    }
}

const ROOT_BUFFERS: windows::core::GUID =
    windows::core::GUID::from_u128(0x0ccbdd6a_40a1_4928_b8dc_32ef55f47668);

fn heap_independent(pso: &ID3D12PipelineState) -> bool {
    let mut tag = 0u32;
    let mut len = std::mem::size_of_val(&tag) as u32;
    unsafe { pso.GetPrivateData(&ROOT_BUFFERS, &mut len, Some((&raw mut tag).cast())) }.is_ok()
        && tag == 1
}

pub(crate) unsafe fn note_shader(pso: &ID3D12PipelineState, cs: &D3D12_SHADER_BYTECODE) {
    if !enabled() || cs.pShaderBytecode.is_null() || cs.BytecodeLength == 0 {
        return;
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(cs.pShaderBytecode.cast::<u8>(), cs.BytecodeLength) };
    let Ok(container) = kelvaroq_shader::dxbc::Container::parse(bytes) else {
        return;
    };
    let features = container
        .parts
        .iter()
        .filter(|part| part.fourcc.0 == *b"SFI0")
        .map(|part| part.data);
    if admission::root_resources_only(features) {
        let tag = 1u32;
        let _ = unsafe {
            pso.SetPrivateData(
                &ROOT_BUFFERS,
                std::mem::size_of_val(&tag) as u32,
                Some((&raw const tag).cast()),
            )
        };
    }
}
