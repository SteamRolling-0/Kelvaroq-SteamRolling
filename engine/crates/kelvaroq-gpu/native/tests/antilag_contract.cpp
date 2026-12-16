// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#include <windows.h>
#include <d3d12.h>
#include <cstring>
#include "../amd/ffx_antilag2_dx12.h"

namespace sdk = AMD::AntiLag2DX12;

namespace {
struct Recorder final : sdk::IAmdExtAntiLagApi {
    unsigned modes = 0;
    unsigned delays = 0;
    unsigned flags = 0;
    unsigned releases = 0;
    HRESULT modeResult = E_FAIL;

    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID, void**) override { return E_NOINTERFACE; }
    ULONG STDMETHODCALLTYPE AddRef() override { return 1; }
    ULONG STDMETHODCALLTYPE Release() override { ++releases; return 0; }

    HRESULT UpdateAntiLagState(void* data) override {
        if (!data) {
            ++delays;
            return S_FALSE;
        }
        unsigned size;
        std::memcpy(&size, data, sizeof(size));
        if (size == sizeof(sdk::APIData_v1)) {
            const auto& mode = *static_cast<sdk::APIData_v1*>(data);
            if (mode.uiVersion != 1 || mode.maxFPS || mode.sControlStr) return E_INVALIDARG;
            modes = modes * 10 + mode.eMode;
            return modeResult;
        }
        if (size != sizeof(sdk::APIData_v2)) return E_INVALIDARG;
        const auto& marker = *static_cast<sdk::APIData_v2*>(data);
        if (marker.uiVersion != 2 || marker.iiFrameIdx) return E_INVALIDARG;
        std::memcpy(&flags, &marker.flags, sizeof(flags));
        return S_OK;
    }
};
}

extern "C" int kv_antilag_contract() {
    Recorder driver;
    sdk::Context local{};
    local.m_pAntiLagAPI = &driver;
    if (sdk::Update(&local, true, 0) != E_FAIL || local.m_enabled || driver.delays) return 1;
    driver.modeResult = S_OK;
    if (sdk::Update(&local, true, 0) != S_OK || sdk::Update(&local, true, 0) != S_OK) return 2;
    if (driver.modes != 11 || driver.delays != 2) return 3;
    if (sdk::MarkEndOfFrameRendering(&local) != S_OK || driver.flags != 32) return 4;
    if (sdk::SetFrameGenFrameType(&local, true) != S_OK || driver.flags != 12) return 5;
    if (sdk::SetFrameGenFrameType(&local, false) != S_OK || driver.flags != 4) return 6;
    if (sdk::Update(&local, false, 0) != S_OK || driver.modes != 112) return 7;
    sdk::DeInitialize(&local);
    return driver.releases == 1 && !local.m_pAntiLagAPI ? 0 : 8;
}
