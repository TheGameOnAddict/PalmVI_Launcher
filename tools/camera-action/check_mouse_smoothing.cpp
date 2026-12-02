// SPDX-License-Identifier: GPL-3.0-or-later
#include "mouse_smoothing.hpp"
#include <cassert>

int main() {
    MouseSmoothing fixed, dynamic, immediate;
    const std::array<float, 2> swipe{.20f, -.05f};
    assert(immediate.apply(swipe, 16.f, 0.f, true) == swipe);
    assert(immediate.apply({}, 16.f, 0.f, true)[0] == 0.f);
    const auto fixed_start = fixed.apply(swipe, 16.f, 30.f, false);
    auto total = dynamic.apply(swipe, 16.f, 30.f, true);
    assert(total[0] > 0 && total[0] < fixed_start[0]);
    for (int i = 0; i < 3; ++i) {
        const auto turn = dynamic.apply({}, 16.f, 30.f, true);
        total[0] += turn[0];
        total[1] += turn[1];
        fixed.apply({}, 16.f, 30.f, false);
    }
    assert(dynamic.remaining[0] < fixed.remaining[0]);
    for (int i = 0; i < 12; ++i) {
        const auto turn = dynamic.apply({}, 16.f, 30.f, true);
        total[0] += turn[0];
        total[1] += turn[1];
    }
    assert(std::abs(total[0] - swipe[0]) < 1e-6f);
    assert(std::abs(total[1] - swipe[1]) < 1e-6f);
    assert(dynamic.apply(swipe, 16.f, 30.f, true)[0] < fixed_start[0]);
}
