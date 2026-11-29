#pragma once
// SPDX-License-Identifier: GPL-3.0-or-later
#include "camera_channel.hpp"

namespace {
constexpr auto horizontal = 0xa987235fu; // INPUT_LOOK_LR
constexpr auto vertical = 0xd2047988u;   // INPUT_LOOK_UD
struct Reading { float heading, pitch; bool idle; };
Reading camera(bool idle) {
    return {game::CAM::GET_GAMEPLAY_CAM_RELATIVE_HEADING(), game::CAM::GET_GAMEPLAY_CAM_RELATIVE_PITCH(),
            idle};
}
struct Swipe {
    Reading start;
    DWORD last;
    long long dx{}, dy{};
    DWORD first_raw{}, last_raw{};
    unsigned raw_ticks{};
    double peak_counts_ms{};
    unsigned submitted{}, accepted{}, limited{};
    unsigned carry_ticks{};
    double discarded_travel{};
    float last_heading = start.heading;
    float turn{};
    void sample_input(std::int32_t x, std::int32_t y, DWORD now, float frame_ms) {
        if (!x && !y) return;
        if (!raw_ticks) first_raw = now;
        ++raw_ticks;
        last_raw = now;
        dx += x;
        dy += y;
        if (frame_ms > 0.f)
            peak_counts_ms = std::max(peak_counts_ms, std::hypot(static_cast<double>(x), static_cast<double>(y)) / frame_ms);
    }
    void sample_heading(float heading) {
        // Headings wrap at the seam. Accumulate signed changes so a long swipe
        // crossing the seam or making a full turn still has a useful reading.
        turn += yaw_delta_radians(last_heading, heading);
        last_heading = heading;
    }
};
// One unit is the travel requested by a full-scale look action for one ms.
// Send the current frame immediately and retain at most a short flick tail.
struct FlickCarry {
    static constexpr double max_tail_ms = 80.;
    std::array<double, 2> pending{};
    std::array<DWORD, 2> last_input{};
    bool has_motion() const { return pending[0] != 0. || pending[1] != 0.; }

    float take(size_t axis, std::int32_t counts, float gain, float frame_ms, DWORD now, double& discarded) {
        auto& remaining = pending[axis];
        // Fresh input takes priority if the user changes direction. Do not play
        // a stale tail across a long frame, including after the mouse stops.
        if (now - last_input[axis] > max_tail_ms || (counts && (remaining * counts < 0.))) {
            discarded += std::abs(remaining);
            remaining = 0.;
        }
        if (counts) last_input[axis] = now;
        const double requested = remaining + static_cast<double>(counts) * gain;
        const double frame = std::clamp<double>(frame_ms, 0.1, 250.);
        const double sent = std::clamp(requested, -frame, frame);
        const double overflow = requested - sent;
        remaining = std::clamp(overflow, -max_tail_ms, max_tail_ms);
        discarded += std::abs(overflow - remaining);
        return static_cast<float>(sent / frame);
    }
};
struct Trial {
    std::optional<Words> previous;
    std::optional<Swipe> swipe;
    FlickCarry flick;
    DWORD last_tick{};
    bool can_query_player{}, saw_capture{}, saw_motion{}, saw_other_camera{}, saw_stall{};
    static float flick_value(float value) {
        constexpr float knee = 0.35f;
        const float extra = std::abs(value) - knee;
        if (extra <= 0.f) return value;
        return std::copysign(knee + (1.f-knee) * (extra / (extra + 1.f-knee)), value);
    }
    void step(const Words& input, DWORD now, float flick_ms = 0.f, bool observe_only = false, bool carry_flick = false) {
        const auto before = previous;
        previous = input;
        const auto elapsed = now - last_tick;
        last_tick = now;
        if (input[7] != 1 || !input[3] || now - input[1] >= 250) {
            previous.reset();
            swipe.reset();
            flick = {};
            return;
        }
        if (!saw_capture) {
            report("PalmVI camera action: received fresh captured mouse stream");
            saw_capture = true;
        }
        if (!before || input[2] != (*before)[2] || elapsed > 250) {
            if (before && elapsed > 250 && !saw_stall) {
                report("PalmVI camera action: resuming after a script tick gap above 250 ms; discarded pending movement");
                saw_stall = true;
            }
            swipe.reset();
            flick = {};
            return;
        }
        if (swipe) swipe->sample_heading(game::CAM::GET_GAMEPLAY_CAM_RELATIVE_HEADING());
        if (swipe && now - swipe->last >= 220) {
            const Reading after{swipe->last_heading, game::CAM::GET_GAMEPLAY_CAM_RELATIVE_PITCH(),
                                game::CAM::IS_CINEMATIC_IDLE_CAM_RENDERING()};
            char line[400];
            std::snprintf(line, sizeof line,
                "PalmVI camera action: dx=%lld dy=%lld accepted=%u/%u saturated=%u heading=%.2f->%.2f pitch=%.2f->%.2f idle=%d->%d turn=%.2f mode=%s raw_ms=%lu raw_ticks=%u peak_counts_per_ms=%.2f heading_units=rad",
                swipe->dx, swipe->dy, swipe->accepted, swipe->submitted, swipe->limited,
                swipe->start.heading, after.heading, swipe->start.pitch, after.pitch, swipe->start.idle, after.idle,
                swipe->turn, observe_only ? "GameInput mouse" : carry_flick ? "Gameplay flick carry" : flick_ms > 0.f ? "Gameplay flick range" : "Gameplay look",
                swipe->last_raw - swipe->first_raw, swipe->raw_ticks, swipe->peak_counts_ms);
            if (carry_flick) {
                const auto used = std::char_traits<char>::length(line);
                std::snprintf(line + used, sizeof(line) - used, " carry_ticks=%u discarded_action_ms=%.1f",
                              swipe->carry_ticks, swipe->discarded_travel);
            }
            report(line);
            swipe.reset();
        }
        const auto dx = std::bit_cast<std::int32_t>(input[4] - (*before)[4]);
        const auto dy = std::bit_cast<std::int32_t>(input[5] - (*before)[5]);
        const float gain = std::bit_cast<float>(input[6]);
        if (!std::isfinite(gain) || gain <= 0 || (carry_flick && (!std::isfinite(flick_ms) || flick_ms <= 0))) {
            flick = {};
            return;
        }
        if (!dx && !dy && !(carry_flick && flick.has_motion())) return;
        if (!saw_motion) {
            report("PalmVI camera action: received nonzero mouse movement");
            saw_motion = true;
        }
        const bool idle = game::CAM::IS_CINEMATIC_IDLE_CAM_RENDERING();
        if (!idle && !game::CAM::IS_GAMEPLAY_CAM_RENDERING()) {
            if (!can_query_player) { flick = {}; return; }
            const auto player = game::PLAYER::PLAYER_PED_ID();
            if (!player.lo && !player.hi) { flick = {}; return; }
            if (!saw_other_camera) {
                report("PalmVI camera action: player present with another camera rendering; forwarding captured look actions");
                saw_other_camera = true;
            }
        }
        if (!swipe) swipe.emplace(Swipe{camera(idle), now});
        swipe->last = now;
        swipe->sample_input(dx, dy, now, flick_ms > 0.f ? flick_ms : static_cast<float>(elapsed));
        if (observe_only) return;
        if (carry_flick) {
            const std::array counts{dx, dy};
            bool used_tail_only = false;
            for (size_t i = 0; i < counts.size(); ++i) {
                const bool has_tail = flick.pending[i] != 0.;
                const auto value = flick.take(i, counts[i], gain, flick_ms, now, swipe->discarded_travel);
                if (!value) continue;
                if (!counts[i] && has_tail) used_tail_only = true;
                ++swipe->submitted;
                if (flick.pending[i] != 0.) ++swipe->limited;
                if (game::PAD::SET_CONTROL_VALUE_NEXT_FRAME(0, i == 0 ? horizontal : vertical, value)) {
                    ++swipe->accepted;
                } else {
                    swipe->discarded_travel += std::abs(value * std::clamp(flick_ms, 0.1f, 250.f)) + std::abs(flick.pending[i]);
                    flick.pending[i] = 0.;
                }
            }
            if (used_tail_only) ++swipe->carry_ticks;
            return;
        }
        // The engine action takes a normalized value for one frame. Scale by
        // the script interval, with 1000 counts/sec at gain 1 as full travel.
        const auto submit = [&](std::uint32_t action, int counts) {
            if (!counts) return;
            const float value = flick_ms > 0.f ? flick_value(counts * gain / flick_ms)
                : counts * gain / static_cast<float>(std::max<DWORD>(1, elapsed));
            ++swipe->submitted;
            if (std::abs(value) > 1.0f) ++swipe->limited;
            if (game::PAD::SET_CONTROL_VALUE_NEXT_FRAME(0, action, std::clamp(value, -1.0f, 1.0f))) ++swipe->accepted;
        };
        submit(horizontal, dx);
        submit(vertical, dy);
    }
};
}
