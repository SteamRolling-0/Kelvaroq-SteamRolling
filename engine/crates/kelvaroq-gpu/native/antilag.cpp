// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#include <windows.h>
#include <d3d12.h>
#include <dxgi1_6.h>
#include "amd/ffx_antilag2_dx12.h"

namespace sdk = AMD::AntiLag2DX12;

static sdk::Context context{};

extern "C" HRESULT kv_antilag_init(ID3D12Device* device) {
    HRESULT hr = sdk::Initialize(&context, device);
    return hr == S_OK && !context.m_pAntiLagAPI ? E_NOINTERFACE : hr;
}

extern "C" void kv_antilag_exit() {
    sdk::DeInitialize(&context);
}

extern "C" HRESULT kv_antilag_input(bool enabled) {
    return sdk::Update(&context, enabled, 0);
}

extern "C" HRESULT kv_antilag_rendered() {
    return sdk::MarkEndOfFrameRendering(&context);
}

extern "C" HRESULT kv_antilag_picture(bool generated) {
    return sdk::SetFrameGenFrameType(&context, generated);
}

extern "C" HRESULT kv_antilag_proxy(IDXGIObject* chain, bool enabled) {
    static constexpr GUID id = {
        0x5083ae5b, 0x8070, 0x4fca, {0x8e, 0xe5, 0x35, 0x82, 0xdd, 0x36, 0x7d, 0x13}
    };
    struct Data {
        sdk::Context* context;
        bool enabled;
    };
    static_assert(sizeof(Data) == 16);
    Data data{};
    data.context = &context;
    data.enabled = enabled;
    HRESULT hr = chain->SetPrivateData(id, sizeof(data), &data);
    if (FAILED(hr)) {
        chain->SetPrivateData(id, 0, nullptr);
    }
    return hr;
}
