use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

fn eligible(vendor: u32, desc: &D3D12_RESOURCE_DESC1) -> bool {
    vendor == 0x10de
        && desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.SampleDesc.Count == 1
        && desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET)
        && !desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)
        && matches!(
            desc.Format,
            DXGI_FORMAT_R8G8B8A8_TYPELESS
                | DXGI_FORMAT_R8G8B8A8_UNORM
                | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
                | DXGI_FORMAT_R8G8B8A8_UINT
                | DXGI_FORMAT_R8G8B8A8_SNORM
                | DXGI_FORMAT_R8G8B8A8_SINT
                | DXGI_FORMAT_B8G8R8A8_TYPELESS
                | DXGI_FORMAT_B8G8R8A8_UNORM
                | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
                | DXGI_FORMAT_R10G10B10A2_TYPELESS
                | DXGI_FORMAT_R10G10B10A2_UNORM
                | DXGI_FORMAT_R10G10B10A2_UINT
        )
}

pub(super) fn wanted(desc: &D3D12_RESOURCE_DESC1) -> bool {
    static VENDOR: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| {
        if std::env::var("KELVAROQ_NV_TARGET_HEAPS").is_ok_and(|s| s.trim() == "0") {
            0
        } else {
            crate::host::profile_card().0
        }
    });
    crate::memory::ballast::small_card() && eligible(*VENDOR, desc)
}

pub(super) fn place(
    device: &ID3D12Device10,
    desc: &D3D12_RESOURCE_DESC1,
    layout: D3D12_BARRIER_LAYOUT,
    clear: Option<&[u32; 5]>,
    formats: &[DXGI_FORMAT],
) -> Option<(ID3D12Resource, ID3D12Heap)> {
    let info = if formats.is_empty() {
        unsafe { device.GetResourceAllocationInfo2(0, 1, desc, None) }
    } else {
        let query = device.cast::<ID3D12Device12>().ok()?;
        let count = u32::try_from(formats.len()).ok()?;
        let list = formats.as_ptr();
        unsafe { query.GetResourceAllocationInfo3(0, 1, desc, Some(&count), Some(&list), None) }
    };
    if matches!(info.SizeInBytes, 0 | u64::MAX) || !info.Alignment.is_power_of_two() {
        return None;
    }
    let request = D3D12_HEAP_DESC {
        SizeInBytes: info.SizeInBytes,
        Properties: D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES,
    };
    let mut heap: Option<ID3D12Heap> = None;
    unsafe { device.CreateHeap(&request, &mut heap) }.ok()?;
    let heap = heap?;
    let mut made: Option<ID3D12Resource> = None;
    unsafe {
        device.CreatePlacedResource2(
            &heap,
            0,
            desc,
            layout,
            clear.map(|words| std::ptr::from_ref(words).cast()),
            (!formats.is_empty()).then_some(formats),
            &mut made,
        )
    }
    .ok()?;
    let texture = made?;
    if !crate::memory::alias_pool::hold(&texture, &heap) {
        return None;
    }
    Some((texture, heap))
}
