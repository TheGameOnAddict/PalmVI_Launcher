// SPDX-License-Identifier: GPL-3.0-or-later
#include "look_actions.hpp"
#include "mouse_smoothing.hpp"
#include "world_rotation.hpp"
#include <chrono>
#include <cwchar>

namespace {
Channel channel;
Trial gameplay;
WorldRotation world;
AimObserver aim_observer;
struct InputFamily {
    bool available{};
    std::optional<std::int32_t> previous;
    DWORD last_read{};
    void bind() {
        const auto trial_name = mapping_name(GetCurrentProcessId(), L"PALMVI_MOUSE_ONLY_STARTUP_V1");
        if (trial_name.empty() || trial_name != channel.name) return;
        available = shvi::native_exists("IS_USING_KEYBOARD_AND_MOUSE");
        if (!available) report("PalmVI input family: keyboard and mouse state unavailable on this build.");
    }
    void sample(DWORD now) {
        if (!available || (previous && now - last_read < 250)) return;
        last_read = now;
        const auto current = game::PAD::IS_USING_KEYBOARD_AND_MOUSE(0);
        if (previous == current) return;
        char line[128];
        std::snprintf(line, sizeof line, "PalmVI input family: IS_USING_KEYBOARD_AND_MOUSE(0)=%d (%s).",
                      current, previous ? "changed" : "initial");
        report(line);
        previous = current;
    }
};
InputFamily input_family;
struct AnglePose {
    shvi_entity_ref player;
    bool aiming, seated;
    float heading, pitch, world_yaw, world_pitch;
    bool same_context(const AnglePose& other) const {
        return player.lo == other.player.lo && player.hi == other.player.hi
            && aiming == other.aiming && seated == other.seated;
    }
};
struct AngleRequest {
    AnglePose start;
    float heading, pitch;
    DWORD issued;
    unsigned readbacks{};
};
struct AngleTrial {
    static constexpr unsigned limit = 4;
    static constexpr float radians_per_count = .001f;
    static constexpr float max_step = .075f;
    static constexpr float max_argument = .25f;
    bool enabled{};
    const char* missing{};
    enum class Skip { capture, stale, baseline, context, camera, idle, fade, player, pose, neutral, gain, scripted, snap };
    unsigned skip_mask{};
    unsigned sent{};
    std::optional<Words> last;
    DWORD last_tick{};
    DWORD last_live_report{};
    float smoothing_ms{};
    bool dynamic_smoothing{};
    bool scripted_camera_supported{}, entering_script_supported{}, leaving_script_supported{}, vehicle_interior_supported{};
    bool idle_look_supported{};
    bool idle_look_reported{};
    MouseSmoothing smoothing;
    std::optional<AnglePose> previous_pose;
    std::optional<std::array<float, 2>> previous_target;
    std::optional<AngleRequest> pending;
    void bind() {
        const auto token = mapping_name(GetCurrentProcessId(), L"PALMVI_ANGLE_TRIAL_V1");
        if (token.empty() || token != channel.name) return;
        for (const auto name : {"_0x19A22EB794602C16", "GET_GAMEPLAY_CAM_RELATIVE_HEADING",
             "GET_GAMEPLAY_CAM_RELATIVE_PITCH", "GET_GAMEPLAY_CAM_ROT", "IS_GAMEPLAY_CAM_RENDERING",
             "IS_CINEMATIC_IDLE_CAM_RENDERING", "IS_SCREEN_FADED_IN", "GET_PLAYER_INDEX", "IS_PLAYER_PLAYING",
             "PLAYER_PED_ID", "IS_AIM_CAM_ACTIVE", "IS_PED_SITTING_IN_ANY_VEHICLE"})
            if (!shvi::native_exists(name)) { missing = name; return; }
        enabled = true;
        wchar_t base[8]{};
        const auto length = GetEnvironmentVariableW(L"PALMVI_DIRECT_MOUSE_SMOOTHING_MS", base, 8);
        if (length > 0 && length < 8) smoothing_ms = std::clamp(static_cast<float>(std::wcstol(base, nullptr, 10)), 0.f, 120.f);
        wchar_t dynamic[2]{};
        dynamic_smoothing = GetEnvironmentVariableW(L"PALMVI_DYNAMIC_MOUSE_SMOOTHING", dynamic, 2) == 1
            && dynamic[0] == L'1';
        scripted_camera_supported = shvi::native_exists("IS_CINEMATIC_CAM_RENDERING");
        entering_script_supported = shvi::native_exists("IS_INTERPOLATING_TO_SCRIPT_CAMS");
        leaving_script_supported = shvi::native_exists("IS_INTERPOLATING_FROM_SCRIPT_CAMS");
        vehicle_interior_supported = shvi::native_exists("IS_CINEMATIC_FIRST_PERSON_VEHICLE_INTERIOR_CAM_RENDERING");
        idle_look_supported = scripted_camera_supported && entering_script_supported && leaving_script_supported
            && vehicle_interior_supported && shvi::native_exists("SET_CONTROL_VALUE_NEXT_FRAME");
    }
    void skip(Skip reason, const char* why) {
        const auto bit = 1u << static_cast<unsigned>(reason);
        if (skip_mask & bit) return;
        skip_mask |= bit;
        char line[180];
        std::snprintf(line, sizeof line, "PalmVI angle trial skipped: %s", why);
        report(line);
    }
    void clear_samples() {
        last.reset();
        previous_pose.reset();
        previous_target.reset();
        pending.reset();
        smoothing = {};
        idle_look_reported = false;
    }
    void enter(float live_gain = 0.f) {
        clear_samples();
        sent = 0;
        skip_mask = 0;
        if (enabled && live_gain > 0.f) {
            char line[150];
            std::snprintf(line, sizeof line, "PalmVI direct mouse: active with %.0f ms %s smoothing.",
                          smoothing_ms, dynamic_smoothing && smoothing_ms > 0.f ? "dynamic" : "fixed");
            report(line);
        } else if (enabled) report("PalmVI angle trial: center the view behind the character and level it. Four requests per entry, 0.001 radians/count at sensitivity 1. Requested change from the observed pose is capped at 0.075 radians per axis, with absolute arguments capped at 0.25 radians. Actual camera response is unknown.");
        else if (missing) {
            char line[160];
            std::snprintf(line, sizeof line, "PalmVI angle trial unavailable: SDK lacks %s.", missing);
            report(line);
        } else report("PalmVI angle trial unavailable: launcher did not authorize this session for the tested game build.");
    }
    bool scripted_camera() const {
        return (scripted_camera_supported && game::CAM::IS_CINEMATIC_CAM_RENDERING())
            || (entering_script_supported && game::CAM::IS_INTERPOLATING_TO_SCRIPT_CAMS())
            || (leaving_script_supported && game::CAM::IS_INTERPOLATING_FROM_SCRIPT_CAMS())
            || (vehicle_interior_supported && game::CAM::IS_CINEMATIC_FIRST_PERSON_VEHICLE_INTERIOR_CAM_RENDERING());
    }
    std::optional<AnglePose> read_pose() {
        if (scripted_camera()) { skip(Skip::scripted, "the game is controlling a cinematic camera or transition"); return {}; }
        if (!game::CAM::IS_GAMEPLAY_CAM_RENDERING()) { skip(Skip::camera, "ordinary gameplay camera inactive"); return {}; }
        if (game::CAM::IS_CINEMATIC_IDLE_CAM_RENDERING()) { skip(Skip::idle, "cinematic idle camera active"); return {}; }
        if (!game::CAM::IS_SCREEN_FADED_IN()) { skip(Skip::fade, "screen fading or hidden"); return {}; }
        const auto index = game::PLAYER::GET_PLAYER_INDEX();
        if (index < 0 || index >= 32 || !game::PLAYER::IS_PLAYER_PLAYING(index)) { skip(Skip::player, "local player not active"); return {}; }
        const auto player = game::PLAYER::PLAYER_PED_ID();
        if (!player.lo && !player.hi) { skip(Skip::player, "local character absent"); return {}; }
        const auto rotation = game::CAM::GET_GAMEPLAY_CAM_ROT(2);
        const float heading = game::CAM::GET_GAMEPLAY_CAM_RELATIVE_HEADING();
        const float pitch = game::CAM::GET_GAMEPLAY_CAM_RELATIVE_PITCH();
        if (!std::isfinite(heading) || !std::isfinite(pitch) || !std::isfinite(rotation.z) || !std::isfinite(rotation.x)
            || std::abs(heading) > std::numbers::pi_v<float> + .01f || std::abs(pitch) > std::numbers::pi_v<float> * .5f) {
            skip(Skip::pose, "non-finite or out-of-range camera pose");
            return {};
        }
        return AnglePose{player, game::CAM::IS_AIM_CAM_ACTIVE(), game::PED::IS_PED_SITTING_IN_ANY_VEHICLE(player),
                         heading, pitch, rotation.z, rotation.x};
    }
    void wake_idle(const Words& sample, const Words& before) {
        if (!idle_look_supported) return;
        const auto dx = std::bit_cast<std::int32_t>(sample[4] - before[4]);
        const auto dy = std::bit_cast<std::int32_t>(sample[5] - before[5]);
        if ((!dx && !dy) || !game::CAM::IS_CINEMATIC_IDLE_CAM_RENDERING()
            || !game::CAM::IS_SCREEN_FADED_IN()
            || scripted_camera()) return;
        const auto index = game::PLAYER::GET_PLAYER_INDEX();
        if (index < 0 || index >= 32 || !game::PLAYER::IS_PLAYER_PLAYING(index)) return;
        const auto player = game::PLAYER::PLAYER_PED_ID();
        if (!player.lo && !player.hi) return;
        // The ordinary input path can wake the idle camera. Leave the camera
        // angles alone until the game returns control to its gameplay camera.
        const auto stick = [](std::int32_t counts) {
            return std::clamp(counts / 28.f, -.65f, .65f);
        };
        const bool x = dx && game::PAD::SET_CONTROL_VALUE_NEXT_FRAME(0, horizontal, stick(dx));
        const bool y = dy && game::PAD::SET_CONTROL_VALUE_NEXT_FRAME(0, vertical, stick(dy));
        if ((x || y) && !idle_look_reported) {
            report("PalmVI direct mouse: sent look input while the cinematic idle camera is active.");
            idle_look_reported = true;
        }
    }
    void step(const Words& sample, DWORD now, float live_gain = 0.f, float frame_ms = 0.f) {
        const bool live = live_gain > 0.f;
        if (!enabled || (!live && sent == limit && !pending)) return;
        if (!sample[3]) { skip(Skip::capture, "mouse capture off"); clear_samples(); return; }
        if (now - sample[1] >= 250) { skip(Skip::stale, "stale mouse heartbeat"); clear_samples(); return; }
        const auto before = last;
        const bool continuous = before && sample[2] == (*before)[2] && now - last_tick < 250;
        last_tick = now;
        last = sample;
        const auto pose = read_pose();
        if (pose) idle_look_reported = false;
        const bool prior_pose = previous_pose.has_value();
        const bool steady = continuous && prior_pose && pose && previous_pose->same_context(*pose);
        if (live && pose && (!prior_pose || !previous_pose->same_context(*pose))) {
            char line[128];
            std::snprintf(line, sizeof line, "PalmVI continuous camera: gameplay context aiming=%d seated=%d", pose->aiming, pose->seated);
            report(line);
        }
        if (live && steady) {
            const auto target = previous_target.value_or(std::array{previous_pose->heading, previous_pose->pitch});
            // A fast flick can legitimately jump to the last requested pose.
            // Rebase only when the new relative pose is far from both baselines.
            const bool yaw_snap = std::abs(yaw_delta_radians(previous_pose->heading, pose->heading)) > .78f
                && std::abs(yaw_delta_radians(target[0], pose->heading)) > .78f;
            const bool pitch_snap = std::abs(pose->pitch - previous_pose->pitch) > .52f
                && std::abs(pose->pitch - target[1]) > .52f;
            if (yaw_snap || pitch_snap) {
                skip(Skip::snap, "camera jumped independently of mouse input; resetting look baseline");
                previous_pose.reset();
                previous_target.reset();
                pending.reset();
                smoothing = {};
                return;
            }
        }
        previous_pose = pose;
        previous_target.reset();
        if (!steady) {
            if (live && continuous && !pose) wake_idle(sample, *before);
            if (pose) {
                if (!continuous || !prior_pose) skip(Skip::baseline, "recording fresh capture and camera baseline");
                else skip(Skip::context, "player, aim or seat state changed");
            }
            pending.reset();
            smoothing = {};
            return;
        }
        if (pending) {
            const DWORD elapsed = now - pending->issued;
            constexpr DWORD thresholds[]{0, 100, 400};
            if (elapsed >= thresholds[pending->readbacks]) {
                char line[360];
                std::snprintf(line, sizeof line, "PalmVI angle #%u %s elapsed=%lums (radians): requested=(%.4f,%.4f) relative=(%.4f,%.4f) world=(%.4f,%.4f) world_delta=(%.4f,%.4f)",
                    sent, pending->readbacks == 0 ? "next tick" : "follow-up", elapsed, pending->heading, pending->pitch,
                    pose->heading, pose->pitch, pose->world_yaw, pose->world_pitch,
                    yaw_delta_radians(pending->start.world_yaw, pose->world_yaw), pose->world_pitch - pending->start.world_pitch);
                report(line);
                if (live || ++pending->readbacks == 3) pending.reset();
            }
            // The cumulative mouse baseline above advances even on the final observation tick.
            if (!live) return;
        }
        if (!live && sent >= limit) return;
        const auto dx = std::bit_cast<std::int32_t>(sample[4] - (*before)[4]);
        const auto dy = std::bit_cast<std::int32_t>(sample[5] - (*before)[5]);
        const float gain = std::bit_cast<float>(sample[6]);
        if (!dx && !dy && !live) return;
        if (!std::isfinite(gain) || gain <= 0.f) { skip(Skip::gain, "invalid sensitivity"); return; }
        if (live) {
            constexpr float pi = std::numbers::pi_v<float>;
            const float scale = std::min(gain, 5.f) * radians_per_count * live_gain;
            const auto turn = smoothing.apply({dx * -scale, dy * -scale}, frame_ms, smoothing_ms, dynamic_smoothing);
            const float heading = yaw_delta_radians(0.f, pose->heading + turn[0]);
            const float pitch = std::clamp(pose->pitch + turn[1], -pi * .5f, pi * .5f);
            if (pitch != pose->pitch + turn[1]) smoothing.remaining[1] = 0.f;
            if (heading == pose->heading && pitch == pose->pitch) return;
            if (sent == 0 || now - last_live_report >= 1000) {
                last_live_report = now;
                pending = AngleRequest{*pose, heading, pitch, now};
                char line[228];
                std::snprintf(line, sizeof line, "PalmVI continuous camera: counts=(%d,%d) relative=(%.4f,%.4f) requested=(%.4f,%.4f) aiming=%d seated=%d",
                              dx, dy, pose->heading, pose->pitch, heading, pitch, pose->aiming, pose->seated);
                report(line);
            }
            ++sent;
            previous_target = std::array{heading, pitch};
            game::CAM::_0x19A22EB794602C16(heading, pitch);
            return;
        }
        if (std::abs(pose->heading) > max_argument || std::abs(pose->pitch) > max_argument) {
            skip(Skip::neutral, "outside the proof window: return to normal look, center behind the character and level the view, then cycle back (within 0.25 radians of neutral).");
            return;
        }
        const auto angular_delta = [gain](std::int32_t counts) {
            return static_cast<float>(std::clamp(-static_cast<double>(counts) * gain * radians_per_count,
                                      -static_cast<double>(max_step), static_cast<double>(max_step)));
        };
        const float heading = std::clamp(pose->heading + angular_delta(dx), -max_argument, max_argument);
        const float pitch = std::clamp(pose->pitch + angular_delta(dy), -max_argument, max_argument);
        if (heading == pose->heading && pitch == pose->pitch) return;
        pending = AngleRequest{*pose, heading, pitch, now};
        char line[320];
        std::snprintf(line, sizeof line, "PalmVI angle #%u request (radians): dx=%d dy=%d gain=%.3f relative=(%.4f,%.4f) world=(%.4f,%.4f) requested=(%.4f,%.4f) aiming=%d seated=%d",
            ++sent, dx, dy, gain, pose->heading, pose->pitch, pose->world_yaw, pose->world_pitch, heading, pitch, pose->aiming, pose->seated);
        report(line);
        game::CAM::_0x19A22EB794602C16(heading, pitch);
        if (sent == limit) report("PalmVI angle trial: request limit reached. Cycle F10 away and back to rearm.");
    }
};
AngleTrial angle_trial;
float live_gain_for(std::uint32_t protocol) {
    switch (protocol) {
    case 0x106: return 1.f;
    case 0x107: return .75f;
    case 0x108: return .5f;
    default: return 0.f;
    }
}
std::uint32_t method{};
void observe_minigame_context(const Words& sample, DWORD now) {
    if (!angle_trial.enabled || !sample[3] || now - sample[1] >= 250) return;
    const auto selected = sample[7];
    if (!live_gain_for(selected) && selected != 0x109) return;
    static const bool available = shvi::native_exists("IS_CINEMATIC_CAM_RENDERING")
        && shvi::native_exists("IS_CINEMATIC_FIRST_PERSON_VEHICLE_INTERIOR_CAM_RENDERING")
        && shvi::native_exists("IS_INTERPOLATING_TO_SCRIPT_CAMS");
    if (!available) return;
    static std::optional<std::array<bool, 5>> previous;
    static DWORD last{};
    const bool held = selected == 0x109;
    if (previous && (*previous)[0] == held && now - last < 150) return;
    last = now;
    const auto player = game::PLAYER::PLAYER_PED_ID();
    if ((!player.lo && !player.hi) || (!held && !game::PED::IS_PED_SITTING_IN_ANY_VEHICLE(player))) {
        previous.reset();
        return;
    }
    const std::array state{held, game::CAM::IS_GAMEPLAY_CAM_RENDERING(), game::CAM::IS_CINEMATIC_CAM_RENDERING(),
        game::CAM::IS_CINEMATIC_FIRST_PERSON_VEHICLE_INTERIOR_CAM_RENDERING(), game::CAM::IS_INTERPOLATING_TO_SCRIPT_CAMS()};
    if (state == previous) return;
    previous = state;
    char line[192];
    std::snprintf(line, sizeof line, "PalmVI vehicle camera: hotwire=%d gameplay=%d cinematic=%d vehicle_interior=%d script_transition=%d",
                  state[0], state[1], state[2], state[3], state[4]);
    report(line);
}
void compare(Words sample, DWORD now, float frame_ms) {
    const auto selected = sample[7];
    const float live_gain = live_gain_for(selected);
    if (method != selected) {
        gameplay = {};
        world.reset();
        gameplay.can_query_player = true;
        if (selected == 0x101) report("Camera plugin applied Gameplay look.");
        if (selected == 0x102) report("Camera plugin applied Gameplay flick range.");
        if (selected == 0x103) report("GameInput mouse comparison. Gameplay look actions are off. For the aim test, hold the mouse still and aim near a character, then repeat facing an empty area.");
        if (selected == 0x104) report("Camera plugin applied Gameplay flick carry.");
        if (selected == 0x109) report("PalmVI hotwiring: direct camera paused while the middle mouse button is held.");
        if (selected == 0x105 || live_gain > 0.f) angle_trial.enter(live_gain);
        else if (method == 0x105 || live_gain_for(method) > 0.f) angle_trial.clear_samples();
        method = selected;
    }
    sample[7] = 1;
    const bool continuous = sample[3] && now - sample[1] < 250 && gameplay.previous
        && (*gameplay.previous)[2] == sample[2] && now - gameplay.last_tick <= 250;
    const bool completed = continuous && gameplay.swipe && now - gameplay.swipe->last >= 220;
    if (selected == 0x101 || selected == 0x102) {
        gameplay.step(sample, now, selected == 0x102 ? std::clamp(frame_ms, 0.1f, 250.f) : 0.f);
    }
    else if (selected == 0x103) gameplay.step(sample, now, 0.f, true);
    else if (selected == 0x104) gameplay.step(sample, now, std::clamp(frame_ms, 0.1f, 250.f), false, true);
    else if (selected == 0x105 || live_gain > 0.f) angle_trial.step(sample, now, live_gain, frame_ms);
    world.observe(continuous && gameplay.swipe.has_value(), completed);
    aim_observer.step(sample, now, selected == 0x103 && continuous);
}
void tick(void*) {
    static bool ready = false;
    if (!ready) {
        for (const auto name : {"PLAYER_PED_ID", "IS_GAMEPLAY_CAM_RENDERING", "SET_CONTROL_VALUE_NEXT_FRAME", "GET_GAMEPLAY_CAM_RELATIVE_HEADING", "GET_GAMEPLAY_CAM_RELATIVE_PITCH",
             "IS_CINEMATIC_IDLE_CAM_RENDERING"})
            if (!shvi::native_exists(name)) return;
        world.bind();
        aim_observer.bind();
        ready = channel.advertise();
        if (ready) {
            input_family.bind();
            angle_trial.bind();
        }
    }
    const auto now = GetTickCount();
    input_family.sample(now);
    using Clock = std::chrono::steady_clock;
    static auto last = Clock::now();
    const auto current = Clock::now();
    const float frame_ms = std::chrono::duration<float, std::milli>(current-last).count();
    last = current;
    if (auto input = channel.read(now)) {
        compare(*input, now, frame_ms);
        observe_minigame_context(*input, now);
    }
    else if (method == 0x105 || live_gain_for(method) > 0.f) angle_trial.clear_samples();
}
}
extern "C" SHVI_PLUGIN_EXPORT int shvi_plugin_load(const shvi_api* host) {
    if (!host || host->abi_major != SHVI_ABI_MAJOR || !SHVI_API_HAS(host, native_exists)) return SHVI_E_ABI_MISMATCH;
    channel.name = mapping_name(GetCurrentProcessId(), PALMVI_VIEW_VARIABLE);
    if (channel.name.empty()) return SHVI_OK;
    if (!host->tick_register || !host->log || !host->native_exists || !host->native_call ||
        !host->native_init || !host->native_push64) return SHVI_E_UNSUPPORTED;
    shvi::api() = host;
    return host->tick_register(SHVI_THIS_MODULE, tick, nullptr);
}
