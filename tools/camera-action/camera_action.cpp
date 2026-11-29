// SPDX-License-Identifier: GPL-3.0-or-later
#include "look_actions.hpp"
namespace {
Channel channel;
Trial trial;
bool checked{}, supported{};
void tick(void*) {
    if (!checked) {
        checked = true;
        supported = true;
        const char* required[] = {"SET_CONTROL_VALUE_NEXT_FRAME", "GET_GAMEPLAY_CAM_RELATIVE_HEADING",
            "GET_GAMEPLAY_CAM_RELATIVE_PITCH", "IS_CINEMATIC_IDLE_CAM_RENDERING", "IS_GAMEPLAY_CAM_RENDERING"};
        for (auto name : required) if (!shvi::native_exists(name)) {
            char msg[160];
            std::snprintf(msg, sizeof msg, "PalmVI camera action: required native unavailable: %s", name);
            report(msg);
            supported = false;
        }
        if (supported) {
            trial.can_query_player = shvi::native_exists("PLAYER_PED_ID");
            if (!channel.advertise()) report("PalmVI camera action: external mouse readiness event unavailable");
            report("PalmVI camera action: engine look actions ready; waiting for mouse capture");
        }
    }
    if (supported) {
        const auto now = GetTickCount();
        if (const auto input = channel.read(now)) {
            static bool connected{};
            if (!connected) {
                report("PalmVI camera action: connected to mouse stream");
                connected = true;
            }
            trial.step(*input, now);
        }
    }
}
}
extern "C" SHVI_PLUGIN_EXPORT int shvi_plugin_load(const shvi_api* host) {
    if (!host || host->abi_major != SHVI_ABI_MAJOR || !SHVI_API_HAS(host, native_exists)) return SHVI_E_ABI_MISMATCH;
    channel.name = mapping_name();
    if (channel.name.empty()) return SHVI_OK;
    if (!host->tick_register || !host->log || !host->native_exists ||
        !host->native_call || !host->native_init || !host->native_push64) return SHVI_E_UNSUPPORTED;
    shvi::api() = host;
    return host->tick_register(SHVI_THIS_MODULE, tick, nullptr);
}
