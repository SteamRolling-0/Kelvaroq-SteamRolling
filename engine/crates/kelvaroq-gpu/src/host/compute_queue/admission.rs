pub(super) fn root_resources_only<'a>(mut features: impl Iterator<Item = &'a [u8]>) -> bool {
    const RESOURCE_HEAP_INDEXING: u64 = 0x0200_0000;
    let Some(flags) = features
        .next()
        .and_then(|part| <[u8; 8]>::try_from(part).ok())
    else {
        return false;
    };
    features.next().is_none() && u64::from_le_bytes(flags) & RESOURCE_HEAP_INDEXING == 0
}
