// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once
#include <algorithm>
#include <array>
#include <cmath>

struct MouseSmoothing {
    std::array<float, 2> remaining{};
    float motion_ms{};
    float idle_ms{60.f};

    std::array<float, 2> apply(std::array<float, 2> turn, float frame_ms, float base_ms, bool dynamic) {
        if (base_ms <= 0.f) return turn;
        const float elapsed = std::clamp(frame_ms, .1f, 250.f);
        const bool moving = turn[0] != 0.f || turn[1] != 0.f;
        float smoothing_ms = base_ms;
        if (dynamic) {
            if (moving) {
                if (idle_ms >= 60.f) motion_ms = 0.f;
                idle_ms = 0.f;
                smoothing_ms *= moving_multiplier();
                motion_ms = std::min(motion_ms + elapsed, 100.f);
            } else {
                idle_ms = std::min(idle_ms + elapsed, 60.f);
                // Drain the remaining turn faster as the mouse settles.
                smoothing_ms *= std::lerp(moving_multiplier(), .40f, std::min(idle_ms / 45.f, 1.f));
            }
        }
        if (!moving && remaining == std::array<float, 2>{}) return turn;
        const float fraction = -std::expm1(-elapsed / smoothing_ms);
        for (std::size_t axis = 0; axis < turn.size(); ++axis) {
            remaining[axis] += turn[axis];
            turn[axis] = std::abs(remaining[axis]) < .0001f ? remaining[axis] : remaining[axis] * fraction;
            remaining[axis] -= turn[axis];
        }
        return turn;
    }

private:
    float moving_multiplier() const {
        const float remaining_onset = 1.f - motion_ms / 100.f;
        return .85f + .80f * remaining_onset * remaining_onset;
    }
};
