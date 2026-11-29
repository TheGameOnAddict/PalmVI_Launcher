#pragma once
// SPDX-License-Identifier: GPL-3.0-or-later
#define NOMINMAX
#include <windows.h>
#include <shvi/natives_full.hpp>
#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <cmath>
#include <cstdio>
#include <numbers>
#include <optional>
#include <string>

namespace {
namespace game = shvi::nativedb;
using Words = std::array<std::uint32_t, 8>;
inline float yaw_delta_radians(float from, float to) {
    return std::remainder(to - from, 2.f * std::numbers::pi_v<float>);
}
void report(const char* line) {
    shvi::api()->log(line);
    std::fprintf(stderr, "%s\n", line);
    std::fflush(stderr);
}
std::wstring mapping_name(DWORD process = GetCurrentProcessId(), const wchar_t* variable = L"PALMVI_CAMERA_ACTION_V1") {
    wchar_t token[33]{};
    if (GetEnvironmentVariableW(variable, token, 33) != 32) return {};
    for (const auto c : std::wstring_view(token))
        if (!((c >= L'0' && c <= L'9') || (c >= L'a' && c <= L'f') || (c >= L'A' && c <= L'F'))) return {};
    return std::wstring(L"Local\\PalmVI-camera-action-") + token + L"-" + std::to_wstring(process);
}

struct Channel {
    std::wstring name;
    const Words* view{};
    DWORD next_open{};
    HANDLE ready{};
    bool advertise() {
        if (!ready) ready = CreateEventW(nullptr, TRUE, FALSE, (name + L"-ready").c_str());
        return ready && SetEvent(ready);
    }
    ~Channel() {
        if (ready) { ResetEvent(ready); CloseHandle(ready); }
        if (view) UnmapViewOfFile(view);
    }
    std::optional<Words> read(DWORD now) {
        if (!view) {
            if (next_open && static_cast<LONG>(now - next_open) < 0) return {};
            next_open = now + 500;
            const auto handle = OpenFileMappingW(FILE_MAP_READ, FALSE, name.c_str());
            if (!handle) return {};
            view = static_cast<const Words*>(MapViewOfFile(handle, FILE_MAP_READ, 0, 0, sizeof(Words)));
            CloseHandle(handle);
            if (!view) return {};
        }
        const auto load = [&](size_t i) { return std::atomic_ref<const std::uint32_t>((*view)[i]).load(); };
        for (int attempt = 0; attempt < 3; ++attempt) {
            Words words{};
            words[0] = load(0);
            if ((words[0] & 1u) != 0) continue;
            for (size_t i = 1; i < words.size(); ++i) words[i] = load(i);
            if (load(0) == words[0]) return words;
        }
        return {};
    }
};

}
