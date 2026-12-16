use super::{Heap, SHADER_HEAPS};

pub(crate) fn shows(owner: usize, serial: u64, slot: u32, buffer: usize) -> Option<bool> {
    let heaps = SHADER_HEAPS.try_read().ok()?;
    let &(_, _, address) = heaps.iter().take(16).find(|&&(_, _, at)| at == owner)?;
    let heap = unsafe { &*(address as *const Heap) };
    let host = heap.host.get()?.as_ref()?;
    if host.serial() != serial {
        return None;
    }
    host.slot_shows_now(slot, buffer)
}

#[cfg(test)]
pub(crate) fn test_heap() -> Box<Heap> {
    use super::{
        FUNCTIONS, HeapDesc, Memory, Object, SHADER_VISIBLE, VIEWS_KIND, shader_heaps_change,
    };

    let memory = Memory::zeroed(16 * 32, 64).expect("descriptor memory");
    let start = memory.address();
    let heap = Box::new(Heap {
        object: Object::new(&FUNCTIONS),
        desc: HeapDesc {
            kind: VIEWS_KIND,
            count: 16,
            flags: SHADER_VISIBLE,
            nodes: 0,
        },
        start,
        memory: Some(memory),
        host: Default::default(),
        pending: Default::default(),
    });
    let at = std::ptr::from_ref(heap.as_ref()) as usize;
    shader_heaps_change(|heaps| heaps.push((start, heap.end(), at)));
    heap
}
