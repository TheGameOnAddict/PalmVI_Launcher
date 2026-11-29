// SPDX-License-Identifier: GPL-3.0-or-later
// Exercise the real mapped input reader and SDK wrapper argument/return layout.
#include "camera_action.cpp"
#include <cassert>
#include <vector>

namespace {
using shvi::sdk::EngineHash;
std::uint64_t query{};
std::vector<std::uint64_t> args;
std::vector<std::pair<std::uint32_t, float>> submitted;
std::string last_log;
bool idle = true, gameplay = false;
bool player_present = false;
std::uint64_t* result() {
    static std::uint64_t slots[2];
    slots[0] = 0;
    if (query == EngineHash("SET_CONTROL_VALUE_NEXT_FRAME")) {
        assert(args.size() == 3 && args[0] == 0);
        submitted.emplace_back(static_cast<std::uint32_t>(args[1]), shvi_u2f(args[2]));
        slots[0] = args[1] == horizontal;
    } else {
        assert(args.empty());
        if (query == EngineHash("PLAYER_PED_ID")) slots[0] = player_present ? 1 : 0;
        else if (query == EngineHash("IS_CINEMATIC_IDLE_CAM_RENDERING")) slots[0] = idle;
        else if (query == EngineHash("IS_GAMEPLAY_CAM_RENDERING")) slots[0] = gameplay;
        else if (query == EngineHash("GET_GAMEPLAY_CAM_RELATIVE_HEADING")) slots[0] = shvi_f2u(idle ? 3.f : -3.f);
        else assert(query == EngineHash("GET_GAMEPLAY_CAM_RELATIVE_PITCH"));
    }
    return slots;
}

void check_flick_distance() {
    // Integrate submitted look actions in action-ms, the game's bounded input
    // units. Actual camera angles must be measured separately in the player.
    for (const int frame_ms : {5, 8, 16, 33, 50, 67}) {
        for (const int direction : {-1, 1}) {
            FlickCarry fast{}, slow{};
            double fast_total{}, slow_total{}, discarded{};
            for (int i = 0; i < 8; ++i) {
                const DWORD now = (i + 1) * frame_ms;
                const auto flick = fast.take(0, i == 0 ? 40 * direction : 0, 1.f, float(frame_ms), now, discarded);
                const auto paced = slow.take(0, 5 * direction, 1.f, float(frame_ms), now, discarded);
                assert(std::abs(flick) <= 1.f && std::abs(paced) <= 1.f);
                fast_total += flick * frame_ms;
                slow_total += paced * frame_ms;
            }
            assert(std::abs(fast_total - slow_total) < 0.0001 && std::abs(fast_total - 40 * direction) < 0.0001);
            assert(!fast.has_motion() && !slow.has_motion() && discarded == 0.);
        }
    }

    FlickCarry limited{};
    double discarded{};
    assert(limited.take(0, 500, 1.f, 16.f, 100, discarded) == 1.f);
    assert(limited.pending[0] == 80. && discarded == 404.);
    assert(limited.take(0, -4, 1.f, 16.f, 116, discarded) == -0.25f);
    assert(!limited.has_motion() && discarded == 484.);
    limited.take(1, -120, 1.f, 16.f, 132, discarded);
    assert(limited.take(1, 0, 1.f, 100.f, 232, discarded) == 0.f && !limited.has_motion());
}

void check_flick_capture() {
    Trial trial;
    gameplay = true;
    Words sample{0, 100, 1, 1, 0, 0, std::bit_cast<std::uint32_t>(1.f), 1};
    const auto frame = [&](int dx) {
        sample[1] += 16;
        sample[4] += dx;
        trial.step(sample, sample[1], 16.f, false, true);
    };
    submitted.clear();
    frame(0);
    frame(32);
    assert(submitted.size() == 1 && submitted.back().second == 1.f);
    frame(0);
    assert(submitted.size() == 2 && submitted.back().second == 1.f && !trial.flick.has_motion());
    assert(trial.swipe->raw_ticks == 1 && trial.swipe->first_raw == trial.swipe->last_raw);
    assert(trial.swipe->carry_ticks == 1 && trial.swipe->peak_counts_ms == 2.);
    frame(64);
    assert(trial.swipe->raw_ticks == 2 && trial.swipe->last_raw - trial.swipe->first_raw == 32);
    assert(trial.swipe->peak_counts_ms == 4.);
    sample[3] = 0;
    frame(0);
    sample[3] = 1;
    frame(100); frame(0);
    assert(submitted.size() == 3 && !trial.flick.has_motion());
    frame(64); ++sample[2]; frame(0); frame(0);
    assert(submitted.size() == 4 && !trial.flick.has_motion());
    frame(64); trial.step(sample, sample[1] + 300, 300.f, false, true);
    assert(submitted.size() == 5 && !trial.flick.has_motion());
}
}
int main(int argc, char** argv) {
    if (argc == 3 && std::string_view(argv[1]) == "--read-writer") {
        Channel live;
        live.name = mapping_name(std::stoul(argv[2]));
        const auto snapshot = live.read(GetTickCount());
        assert(snapshot && (*snapshot)[2] == 1 && (*snapshot)[3] == 1 && (*snapshot)[7] == 1);
        assert(std::bit_cast<std::int32_t>((*snapshot)[4]) == -324);
        assert(std::bit_cast<std::int32_t>((*snapshot)[5]) == 45);
        assert(std::bit_cast<float>((*snapshot)[6]) == 1.5f);
        std::puts("Rust mouse counts received unchanged through the SDK plugin's mapping reader.");
        return 0;
    }
    shvi_api host{};
    host.abi_major = SHVI_ABI_MAJOR;
    host.size = sizeof(host);
    host.log = [](const char* msg) { last_log = msg; };
    host.native_init = [](std::uint64_t h) { query = h; args.clear(); };
    host.native_push64 = [](std::uint64_t value) { args.push_back(value); };
    host.native_call = result;
    shvi::api() = &host;
    host.tick_register = [](void*, shvi_tick_fn, void*) { return 37; };
    host.native_exists = [](std::uint64_t) { return 1; };
    assert(SetEnvironmentVariableW(L"PALMVI_CAMERA_ACTION_V1", L"malformed"));
    assert(shvi_plugin_load(&host) == SHVI_OK && channel.name.empty());
    assert(SetEnvironmentVariableW(L"PALMVI_CAMERA_ACTION_V1", L"1234567890abcdef1234567890abcdef"));
    assert(shvi_plugin_load(&host) == 37 && !channel.name.empty());
    const auto readyName = channel.name + L"-ready";
    assert(!OpenEventW(SYNCHRONIZE, FALSE, readyName.c_str()));
    tick(nullptr);
    auto ready = OpenEventW(SYNCHRONIZE, FALSE, readyName.c_str());
    assert(ready && WaitForSingleObject(ready, 0) == WAIT_OBJECT_0);
    CloseHandle(ready);
    Channel transport;
    transport.name = mapping_name();
    assert(!transport.name.empty());
    auto map = CreateFileMappingW(INVALID_HANDLE_VALUE, nullptr, PAGE_READWRITE, 0, sizeof(Words), transport.name.c_str());
    assert(map && GetLastError() != ERROR_ALREADY_EXISTS);
    auto writer = static_cast<Words*>(MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, sizeof(Words)));
    assert(writer);
    *writer = {2, 100, 1, 1, UINT32_MAX-3, 100, std::bit_cast<std::uint32_t>(1.f), 1};
    Trial t;
    t.step(transport.read(100).value(), 100);
    (*writer)[0] = 3;
    assert(!transport.read(120).has_value());
    (*writer)[4] += 10;
    (*writer)[5] -= 30;
    (*writer)[1] = 120;
    (*writer)[0] = 4;
    t.step(transport.read(120).value(), 120);
    assert(submitted.size() == 2);
    assert(submitted[0].first == horizontal && submitted[0].second == 0.5f);
    assert(submitted[1].first == vertical && submitted[1].second == -1.f);
    idle = false;
    gameplay = true;
    (*writer)[1] = 355;
    t.step(transport.read(355).value(), 355);
    assert(last_log.find("accepted=1/2 saturated=1 heading=3.00->-3.00") != std::string::npos);
    assert(last_log.find("idle=1->0") != std::string::npos);
    assert(last_log.find("turn=0.28") != std::string::npos && last_log.find("heading_units=rad") != std::string::npos);
    assert(last_log.find("raw_ms=0 raw_ticks=1 peak_counts_per_ms=1.58") != std::string::npos);
    constexpr float pi = std::numbers::pi_v<float>;
    assert(std::abs(yaw_delta_radians(pi, -pi)) < 0.00001f);
    assert(std::abs(yaw_delta_radians(-pi + 0.125f, pi - 0.125f) + 0.25f) < 0.00001f);
    Swipe crossing{{0.f, 0.f, false}, 0};
    for (float heading : {pi / 2, pi, -pi / 2, 0.f}) crossing.sample_heading(heading);
    assert(std::abs(crossing.turn - 2 * pi) < 0.00001f);
    for (float heading : {-pi / 2, -pi, pi / 2, 0.f}) crossing.sample_heading(heading);
    assert(std::abs(crossing.turn) < 0.00001f);
    (*writer)[2]++;
    (*writer)[4] += 88;
    t.step(*writer, 365);
    (*writer)[4] += 88;
    t.step(*writer, 1000); // stale heartbeat
    (*writer)[1] = 1001;
    t.step(*writer, 1001); // fresh baseline after disconnection
    gameplay = false;
    (*writer)[4] += 10;
    t.step(*writer, 1010);
    assert(submitted.size() == 2);
    t.can_query_player = true;
    (*writer)[4] += 10;
    t.step(*writer, 1020);
    assert(submitted.size() == 2); // No active character yet.
    player_present = true;
    (*writer)[4] += 10;
    t.step(*writer, 1030);
    assert(submitted.size() == 3 && submitted.back().first == horizontal);
    UnmapViewOfFile(writer);
    CloseHandle(map);
    check_flick_distance();
    check_flick_capture();
    std::puts("Camera action channel, SDK dispatch, idle-camera readback and stale input checks passed.");
}
