// SPDX-License-Identifier: GPL-3.0-or-later
#define PALMVI_VIEW_VARIABLE L"PALMVI_DIRECT_VIEW_TEST"
#include "direct_view.cpp"
#include <cassert>
#include <vector>

namespace {
using shvi::sdk::EngineHash;
std::uint64_t query{};
std::vector<std::uint64_t> args;
std::vector<float> control_values;
game::Vec3 camera_rotation{};
int rotation_reads{};
bool aiming{};
bool targeting{};
int player_index = 2, targeting_queries{};
bool family_supported{};
bool angle_supported{}, normal_camera{true}, player_present{true}, player_playing{true}, screen_visible{true}, seated{};
bool cinematic_idle{}, cinematic_scripted{}, script_transition{};
float relative_heading{}, relative_pitch{};
std::vector<std::array<float, 2>> requests;
std::vector<std::string> angle_logs;
int family_value{}, family_reads{};
std::vector<std::string> family_logs;
std::vector<std::string> aim_logs;
std::string world_log;
std::uint64_t* invoke() {
    static std::uint64_t slots[2];
    slots[0] = slots[1] = 0;
    if (query == EngineHash("PLAYER_PED_ID")) slots[0] = player_present ? 5 : 0;
    else if (query == EngineHash("_0x19A22EB794602C16")) {
        assert(args.size() == 2 && angle_supported);
        requests.push_back({shvi_u2f(args[0]), shvi_u2f(args[1])});
    }
    else if (query == EngineHash("IS_USING_KEYBOARD_AND_MOUSE")) {
        assert(args.size() == 1 && args[0] == 0);
        ++family_reads;
        slots[0] = static_cast<std::uint32_t>(family_value);
    }
    else if (query == EngineHash("IS_GAMEPLAY_CAM_RENDERING")) slots[0] = normal_camera;
    else if (query == EngineHash("IS_PLAYER_PLAYING")) slots[0] = player_playing;
    else if (query == EngineHash("IS_SCREEN_FADED_IN")) slots[0] = screen_visible;
    else if (query == EngineHash("IS_PED_SITTING_IN_ANY_VEHICLE")) slots[0] = seated;
    else if (query == EngineHash("IS_AIM_CAM_ACTIVE")) slots[0] = aiming;
    else if (query == EngineHash("GET_PLAYER_INDEX")) slots[0] = static_cast<std::uint32_t>(player_index);
    else if (query == EngineHash("IS_PLAYER_TARGETTING_ANYTHING")) {
        assert(args.size() == 1 && args[0] == 2);
        ++targeting_queries;
        slots[0] = targeting;
    }
    else if (query == EngineHash("GET_GAMEPLAY_CAM_ROT")) {
        assert(args.size() == 1 && args[0] == 2);
        std::memcpy(slots, &camera_rotation, sizeof camera_rotation);
        ++rotation_reads;
    }
    else if (query == EngineHash("GET_GAMEPLAY_CAM_RELATIVE_HEADING")) slots[0] = shvi_f2u(relative_heading);
    else if (query == EngineHash("GET_GAMEPLAY_CAM_RELATIVE_PITCH")) slots[0] = shvi_f2u(relative_pitch);
    else if (query == EngineHash("IS_CINEMATIC_IDLE_CAM_RENDERING")) slots[0] = cinematic_idle;
    else if (query == EngineHash("IS_CINEMATIC_CAM_RENDERING")) slots[0] = cinematic_scripted;
    else if (query == EngineHash("IS_INTERPOLATING_TO_SCRIPT_CAMS")) slots[0] = script_transition;
    else if (query == EngineHash("IS_INTERPOLATING_FROM_SCRIPT_CAMS")
             || query == EngineHash("IS_CINEMATIC_FIRST_PERSON_VEHICLE_INTERIOR_CAM_RENDERING")) {}
    else if (query == EngineHash("SET_CONTROL_VALUE_NEXT_FRAME")) {
        control_values.push_back(shvi_u2f(args.at(2))); slots[0] = 1;
    }
    else assert(false && "Unexpected camera native");
    return slots;
}
}
int main() {
    shvi_api host{};
    host.size = sizeof(host);
    host.abi_major = SHVI_ABI_MAJOR;
    host.log = [](const char* line) {
        if (std::string_view(line).starts_with("PalmVI world camera:")) world_log = line;
        if (std::string_view(line).starts_with("PalmVI aim observation:")) aim_logs.emplace_back(line);
        if (std::string_view(line).starts_with("PalmVI input family:")) family_logs.emplace_back(line);
        if (std::string_view(line).starts_with("PalmVI angle")) angle_logs.emplace_back(line);
    };
    host.native_init = [](std::uint64_t h) { query = h; args.clear(); };
    host.native_push64 = [](std::uint64_t v) { args.push_back(v); };
    host.native_call = invoke;
    host.native_exists = [](std::uint64_t h) -> int {
        if (h == EngineHash("IS_USING_KEYBOARD_AND_MOUSE")) return family_supported;
        if (h == EngineHash("_0x19A22EB794602C16")) return angle_supported;
        if (angle_supported) return 1;
        return h != EngineHash("GET_GAMEPLAY_CAM_ROT") && h != EngineHash("IS_AIM_CAM_ACTIVE")
            && h != EngineHash("IS_PED_SITTING_IN_ANY_VEHICLE") && h != EngineHash("GET_PLAYER_INDEX");
    };
    shvi::api() = &host;
    const auto trial_key = L"PALMVI_MOUSE_ONLY_STARTUP_V1";
    const auto token = L"81726354817263548172635481726354";
    assert(SetEnvironmentVariableW(PALMVI_VIEW_VARIABLE, token));
    channel.name = mapping_name(GetCurrentProcessId(), PALMVI_VIEW_VARIABLE);
    for (const wchar_t* bogus : {L"", L"bad", L"abcdef0123456789abcdef0123456789"}) {
        assert(SetEnvironmentVariableW(trial_key, bogus));
        InputFamily normal;
        normal.bind();
        normal.sample(0);
    }
    assert(family_logs.empty() && family_reads == 0);
    assert(SetEnvironmentVariableW(trial_key, token));
    InputFamily unsupported;
    unsupported.bind();
    unsupported.sample(0);
    assert(family_reads == 0 && family_logs.size() == 1 && family_logs.back().find("unavailable") != std::string::npos);
    family_logs.clear();
    family_supported = true;
    tick(nullptr); // Sample before F9: there is no raw mouse mapping or capture.
    assert(family_reads == 1 && family_logs.size() == 1 && family_logs[0].find("=0 (initial)") != std::string::npos);
    const auto first_read = input_family.last_read;
    family_value = 1;
    input_family.sample(first_read + 249);
    input_family.sample(first_read + 250);
    input_family.sample(first_read + 500);
    assert(family_reads == 3 && family_logs.size() == 2 && family_logs[1].find("=1 (changed)") != std::string::npos);
    assert(SetEnvironmentVariableW(trial_key, nullptr));
    Words w{0, 10, 3, 1, 10, 0, std::bit_cast<std::uint32_t>(1.f), 0x100};
    const auto frame = [&](unsigned delta) {
        w[1] += 16; w[4] += delta; compare(w, w[1], 16.f);
    };
    frame(0); frame(8);
    assert(control_values.empty()); // Retired orbit protocol must produce no calls.
    w[7] = 0x101; frame(80); frame(80);
    assert(control_values.size() == 1 && control_values.back() == 1.f);
    w[7] = 0x102; frame(80); frame(80);
    const auto flick = control_values.back();
    assert(control_values.size() == 2 && flick > 0.35f && flick < 1.f);
    frame(160);
    assert(control_values.back() > flick);
    w[7] = 0x103; frame(0); frame(900);
    assert(control_values.size() == 3); // Mouse device is the only look input.
    w[7] = 0x100; frame(120); frame(120);
    w[3] = 0; frame(0);
    assert(control_values.size() == 3);
    assert(rotation_reads == 0); // Optional native unavailable in the first session.
    world.available = true;
    world.can_read_aim = true;
    w[7] = 0x103; w[3] = 1;
    frame(0); frame(0);
    assert(rotation_reads == 0); // Stationary, no swipe in progress.
    camera_rotation = {-.4f, 0.f, 3.1f, 0.f};
    frame(4);
    camera_rotation = {.9f, 0.f, -3.1f, 0.f};
    for (int i = 0; i < 16; ++i) frame(0);
    assert(world_log.find("units=radians yaw=3.1000->-3.1000 turn=0.0832 pitch=-0.4000->0.9000") != std::string::npos);
    frame(4);
    camera_rotation = {-.4f, 0.f, 3.1f, 0.f};
    for (int i = 0; i < 16; ++i) frame(0);
    assert(world_log.find("yaw=-3.1000->3.1000 turn=-0.0832 pitch=0.9000->-0.4000") != std::string::npos);
    frame(4); aiming = true;
    for (int i = 0; i < 16; ++i) frame(0);
    assert(world_log.find("swipe excluded") != std::string::npos);
    world_log.clear();
    frame(4); w[3] = 0;
    const int before_release = rotation_reads;
    for (int i = 0; i < 16; ++i) frame(0);
    assert(world_log.empty() && rotation_reads == before_release);
    w[7] = 0x104; w[3] = 1;
    frame(0); frame(24);
    assert(control_values.back() == 1.f);
    frame(0);
    assert(control_values.back() == 0.5f); // The excess 8 counts reach the next frame.
    frame(64);
    const auto before_switch = control_values.size();
    w[7] = 0x103; frame(0); frame(0);
    assert(control_values.size() == before_switch); // Never replay old motion in another mode.
    aim_observer.can_aim = aim_observer.can_target = aim_observer.can_rotate = true;
    aiming = false;
    camera_rotation = {-.5f, 0.f, 3.1f, 0.f};
    for (int i = 0; i < 15; ++i) frame(0);
    assert(targeting_queries == 3 && aim_logs.empty());
    targeting = aiming = true;
    camera_rotation.z = -3.1f;
    for (int i = 0; i < 7; ++i) frame(0);
    camera_rotation.z = 3.1f;
    camera_rotation.x = 1.f;
    for (int i = 0; i < 14; ++i) frame(0);
    assert(aim_logs.size() == 1 && control_values.size() == before_switch);
    assert(aim_logs[0].find("aim_cam=0->1 targeting_anything=0->1") != std::string::npos);
    assert(aim_logs[0].find("world_units=radians") != std::string::npos);
    assert(aim_logs[0].find("observed_abs_counts=0 world_yaw_net=0.0832 world_pitch_net=0.0000") != std::string::npos);
    assert(aim_logs[0].find("observed_abs_counts=0 world_yaw_net=-0.0832 world_pitch_net=1.5000") != std::string::npos);
    // Release, new epoch and stale samples each cancel an in-flight observation.
    for (const auto condition : {0, 1, 2, 3}) {
        for (int i = 0; i < 15; ++i) frame(0);
        targeting = !targeting;
        for (int i = 0; i < 7; ++i) frame(0);
        assert(!aim_observer.pending.empty());
        if (condition == 0) { w[3] = 0; frame(0); w[3] = 1; }
        if (condition == 1) { ++w[2]; frame(0); }
        if (condition == 2) { w[7] = 0x101; frame(0); w[7] = 0x103; }
        if (condition == 3) { compare(w, w[1] + 260, 16.f); w[1] += 260; }
        assert(aim_observer.pending.empty() && aim_logs.size() == 1);
    }
    player_index = -1;
    const auto target_calls = targeting_queries;
    for (int i = 0; i < 10; ++i) frame(0);
    assert(targeting_queries == target_calls);
    // Protocol alone cannot enable a camera request without the session token
    // and the corroborating pose readers on this SDK.
    assert(requests.empty());
    w[7] = 0x105;
    player_index = 2;
    frame(0); frame(1000);
    assert(requests.empty());
    const auto angle_key = L"PALMVI_ANGLE_TRIAL_V1";
    assert(SetEnvironmentVariableW(angle_key, token));
    angle_trial.bind();
    assert(!angle_trial.enabled); // The SDK has no such camera action.
    assert(SetEnvironmentVariableW(angle_key, L"abcdef0123456789abcdef0123456789"));
    angle_supported = true;
    angle_trial.bind();
    assert(!angle_trial.enabled);
    assert(SetEnvironmentVariableW(angle_key, token));
    angle_trial.bind();
    assert(angle_trial.enabled);
    relative_heading = 3.13f; relative_pitch = -.10f;
    camera_rotation = {-.25f, 0.f, 3.10f, 0.f};
    w[6] = std::bit_cast<unsigned>(2.f);
    frame(40); // First live sample establishes capture and current camera.
    frame(30); // Do not send near-pi arguments to a command of unknown semantics.
    assert(requests.empty());
    assert(angle_logs.back().find("outside the proof window") != std::string::npos);
    const auto skips = angle_logs.size();
    frame(100);
    assert(angle_logs.size() == skips);
    relative_heading = .13f;
    w[5] += 5;
    frame(-10);
    assert(requests.size() == 1 && std::abs(requests[0][0] - .15f) < 1e-5f);
    assert(std::abs(requests[0][1] - (-.11f)) < 1e-5f);
    frame(0); frame(0);
    assert(requests.size() == 1 && angle_logs.back().find("next tick") != std::string::npos);
    assert(angle_logs.back().find("relative=(0.1300,-0.1000)") != std::string::npos);
    assert(angle_logs.back().find("world_delta=(0.0000,0.0000)") != std::string::npos);
    camera_rotation.z = -3.10f;
    for (int i = 0; i < 5; ++i) frame(80);
    assert(angle_logs.back().find("follow-up elapsed=112ms") != std::string::npos);
    assert(angle_logs.back().find("world_delta=(0.0832,0.0000)") != std::string::npos);
    camera_rotation.x += .05f;
    for (int i = 0; i < 18; ++i) frame(80);
    assert(angle_logs.back().find("follow-up elapsed=400ms") != std::string::npos);
    assert(angle_logs.back().find("world_delta=(0.0832,0.0500)") != std::string::npos);
    frame(0);
    assert(requests.size() == 1 && !angle_trial.pending);
    // Focus, stale heartbeat, capture epoch, view and active-player guards discard motion.
    w[3]=0; frame(400); w[3]=1; frame(800);
    ++w[2]; frame(500);
    compare(w, w[1]+250, 16.f); w[1]+=250; frame(300);
    normal_camera=false; frame(200); normal_camera=true; frame(300);
    player_playing=false; frame(250); player_playing=true; frame(350);
    player_present=false; frame(150); player_present=true; frame(200);
    screen_visible=false; frame(250); screen_visible=true; frame(250);
    aiming=!aiming; frame(250);
    seated=true; frame(250);
    assert(requests.size() == 1);
    frame(20000); // Extremely fast flick is individually bounded.
    assert(requests.size() == 2 && std::abs(requests.back()[0] - (.13f-.075f)) < 1e-5f);
    relative_heading = -.24f;
    for (int i = 0; i < 25; ++i) frame(0);
    frame(30);
    assert(requests.back()[0] == -AngleTrial::max_argument);
    for (int i = 0; i < 25; ++i) frame(0);
    frame(3); frame(3); frame(50);
    assert(requests.size() == AngleTrial::limit && control_values.size() == before_switch);
    w[7]=0x103; frame(50); frame(50);
    assert(requests.size() == AngleTrial::limit);
    w[7]=0x105; frame(0); frame(4);
    assert(requests.size() == AngleTrial::limit + 1 && angle_trial.sent == 1);
    w[7] = 0x106;
    relative_heading = 3.10f;
    relative_pitch = 0.4f;
    frame(100);
    const auto before_live = requests.size();
    frame(-40);
    assert(requests.size() == before_live + 1 && std::abs(requests.back()[0] - (3.18f - 2.f * std::numbers::pi_v<float>)) < 1e-5f);
    frame(-10); // The readback must not suppress this tick's movement.
    for (int i = 0; i < 5; ++i) frame(-10);
    assert(requests.size() == before_live + 7);
    aiming = !aiming;
    frame(900); // A camera context change drops accumulated motion.
    assert(requests.size() == before_live + 7);
    frame(4);
    assert(requests.size() == before_live + 8 && control_values.size() == before_switch);
    relative_heading = 0.f;
    relative_pitch = 0.f;
    auto variant_start = requests.size();
    for (const auto protocol : {0x107u, 0x108u, 0x106u}) {
        w[7] = protocol;
        frame(1000); // Switching modes discards the old motion baseline.
        frame(-20);
    }
    assert(requests.size() == variant_start + 3 && control_values.size() == before_switch);
    assert(std::abs(requests[variant_start][0] - .03f) < 1e-5f);
    assert(std::abs(requests[variant_start + 1][0] - .02f) < 1e-5f);
    assert(std::abs(requests[variant_start + 2][0] - .04f) < 1e-5f);
    angle_trial.smoothing_ms = 32.f;
    frame(-20);
    assert(requests.back()[0] > 0.f && requests.back()[0] < .04f);
    const auto during_smoothing = requests.size();
    frame(0);
    assert(requests.size() == during_smoothing + 1);
    w[3] = 0; frame(-500); w[3] = 1; frame(0); frame(0);
    assert(requests.size() == during_smoothing + 1);
    w[7] = 0x109;
    frame(0); frame(40);
    assert(requests.size() == during_smoothing + 1 && control_values.size() == before_switch);
    w[7] = 0x106;
    cinematic_idle = true;
    normal_camera = false;
    frame(0);
    frame(20);
    assert(control_values.size() == before_switch + 1 && control_values.back() > 0.f);
    assert(requests.size() == during_smoothing + 1);
    cinematic_scripted = true;
    frame(20);
    cinematic_scripted = false;
    script_transition = true;
    frame(20);
    assert(control_values.size() == before_switch + 1);
    script_transition = false;
    cinematic_idle = false;
    normal_camera = true;
    frame(0);
    frame(20);
    assert(requests.size() == during_smoothing + 2);
    // Gameplay can still report as rendering while a scripted camera moves.
    auto before_handoff = requests.size();
    cinematic_scripted = true;
    frame(80);
    cinematic_scripted = false;
    script_transition = true;
    frame(80);
    script_transition = false;
    frame(80);
    assert(requests.size() == before_handoff);
    frame(0);
    assert(requests.size() == before_handoff); // No queued motion on return.
    frame(20);
    assert(requests.size() == ++before_handoff);
    relative_heading = 2.f;
    frame(20);
    frame(0);
    assert(requests.size() == before_handoff); // Engine yaw snap clears the smoothing tail.
    frame(20);
    assert(requests.size() == ++before_handoff);
    relative_pitch = -1.4f;
    frame(20);
    frame(0);
    assert(requests.size() == before_handoff); // Engine pitch snap gets the same reset.
    angle_trial.smoothing_ms = 0.f;
    frame(1200);
    assert(requests.size() == ++before_handoff);
    relative_heading = requests.back()[0];
    frame(10);
    assert(requests.size() == before_handoff + 1); // A large mouse-authored turn stays responsive.
    assert(SetEnvironmentVariableW(angle_key, nullptr));
    std::puts("Gameplay switching and retired orbit protocol checks passed.");
}
