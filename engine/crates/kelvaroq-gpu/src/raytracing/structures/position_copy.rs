use super::{COPY, COPY_LAYOUT, ID3D12Device, Kernel, compile_kernel, kernel_from_bytes};

const WHAT: &str = "copies of positions";
const BYTECODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/position_copy.dxil"));

fn precompiled(compat: bool, bytes: &[u8]) -> Option<&[u8]> {
    (compat && !bytes.is_empty()).then_some(bytes)
}

pub(super) fn make(device: &ID3D12Device, compat: bool) -> Option<Kernel> {
    if let Some(bytes) = precompiled(compat, BYTECODE)
        && let Some(kernel) = kernel_from_bytes(device, WHAT, bytes, &COPY_LAYOUT)
    {
        tracing::info!("Host compatibility: precompiled ray tracing position copy");
        return Some(kernel);
    }
    if !compat {
        return compile_kernel(device, WHAT, COPY, &COPY_LAYOUT);
    }
    tracing::warn!(
        "Host compatibility: precompiled position copy unavailable, trying scalar loads"
    );
    scalar(device)
}

fn scalar(device: &ID3D12Device) -> Option<Kernel> {
    compile_kernel(
        device,
        WHAT,
        &format!("#define SCALAR_LOADS\n{COPY}"),
        &COPY_LAYOUT,
    )
}
