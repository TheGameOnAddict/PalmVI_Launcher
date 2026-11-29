// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once
#include "camera_channel.hpp"
#include <deque>

namespace {
struct CameraContext {
    bool gameplay{}, idle{};
    int aiming{-1}, seated{-1};
    bool operator==(const CameraContext&) const = default;
};
struct CameraPose {
    CameraContext context;
    float yaw{}, pitch{};
};
struct WorldRotation {
    bool available{}, can_read_aim{}, can_read_seat{};
    std::optional<CameraPose> first, last;
    float turn{};
    bool interrupted{};

    void bind() {
        available = shvi::native_exists("GET_GAMEPLAY_CAM_ROT");
        can_read_aim = shvi::native_exists("IS_AIM_CAM_ACTIVE");
        can_read_seat = shvi::native_exists("IS_PED_SITTING_IN_ANY_VEHICLE");
    }
    void reset() {
        first.reset();
        last.reset();
        turn = 0.f;
        interrupted = false;
    }
    CameraPose read() const {
        CameraContext ctx{game::CAM::IS_GAMEPLAY_CAM_RENDERING(), game::CAM::IS_CINEMATIC_IDLE_CAM_RENDERING()};
        if (can_read_aim) ctx.aiming = game::CAM::IS_AIM_CAM_ACTIVE();
        if (can_read_seat) {
            const auto player = game::PLAYER::PLAYER_PED_ID();
            if (player.lo || player.hi) ctx.seated = game::PED::IS_PED_SITTING_IN_ANY_VEHICLE(player);
        }
        // On this game build, rotation order 2 returns Euler angles in radians.
        const auto rot = game::CAM::GET_GAMEPLAY_CAM_ROT(2);
        return {ctx, rot.z, rot.x};
    }
    void sample(const CameraPose& pose) {
        if (!std::isfinite(pose.yaw) || !std::isfinite(pose.pitch)) { interrupted = true; return; }
        if (!first) first = pose;
        if (pose.context != first->context) interrupted = true;
        if (last) turn += yaw_delta_radians(last->yaw, pose.yaw);
        last = pose;
    }
    void observe(bool tracking, bool completed) {
        if (!available || (!tracking && !completed)) { reset(); return; }
        const auto pose = read();
        if (completed) {
            sample(pose);
            if (interrupted) {
                report("PalmVI world camera: swipe excluded (camera context changed or invalid rotation).");
            } else if (first && last) {
                char line[216];
                std::snprintf(line, sizeof line,
                    "PalmVI world camera: units=radians yaw=%.4f->%.4f turn=%.4f pitch=%.4f->%.4f gameplay=%d idle=%d aiming=%d seated=%d",
                    first->yaw, last->yaw, turn, first->pitch, last->pitch,
                    first->context.gameplay, first->context.idle, first->context.aiming, first->context.seated);
                report(line);
            }
            reset();
        }
        if (tracking) sample(pose);
    }
};

// Passive observation while the mouse-device trial has exclusive look input.
// Keep two preceding samples and allow overlapping 200 ms follow-up windows.
struct AimSnapshot {
    DWORD at{};
    std::uint32_t x{}, y{};
    std::uint64_t travel{};
    int aim{-1}, targeting{-1};
    std::optional<std::array<float, 2>> angles;
};
struct AimTransition {
    AimSnapshot before, previous, change;
};
struct AimObserver {
    bool can_aim{}, can_target{}, can_rotate{};
    std::deque<AimSnapshot> history;
    std::deque<AimTransition> pending;
    std::array<std::uint32_t, 2> previous_xy{};
    std::uint64_t travel{};
    bool tracking{};
    void bind() {
        can_aim = shvi::native_exists("IS_AIM_CAM_ACTIVE");
        can_target = shvi::native_exists("GET_PLAYER_INDEX") && shvi::native_exists("IS_PLAYER_TARGETTING_ANYTHING");
        can_rotate = shvi::native_exists("GET_GAMEPLAY_CAM_ROT");
    }
    void reset() {
        history.clear();
        pending.clear();
        tracking = false;
        travel = 0;
    }
    static std::int32_t diff(std::uint32_t to, std::uint32_t from) {
        return std::bit_cast<std::int32_t>(to - from);
    }
    static void segment(char* out, size_t space, const AimSnapshot& a, const AimSnapshot& b) {
        char rotation[72] = "world=unavailable";
        if (a.angles && b.angles) {
            std::snprintf(rotation, sizeof rotation, "world_yaw_net=%.4f world_pitch_net=%.4f",
                yaw_delta_radians((*a.angles)[0], (*b.angles)[0]), (*b.angles)[1] - (*a.angles)[1]);
        }
        std::snprintf(out, space, "%lums dx=%d dy=%d observed_abs_counts=%llu %s",
            b.at - a.at, diff(b.x, a.x), diff(b.y, a.y),
            static_cast<unsigned long long>(b.travel - a.travel), rotation);
    }
    static void report_transition(const AimTransition& e, const AimSnapshot& after) {
        char before[160], following[160], line[480];
        segment(before, sizeof before, e.before, e.change);
        segment(following, sizeof following, e.change, after);
        std::snprintf(line, sizeof line,
            "PalmVI aim observation: aim_cam=%d->%d targeting_anything=%d->%d world_units=radians before=[%s] after=[%s]",
            e.previous.aim, e.change.aim, e.previous.targeting, e.change.targeting, before, following);
        report(line);
    }
    void step(const Words& sample, DWORD now, bool continuous) {
        if (!continuous || (!can_aim && !can_target)) { reset(); return; }
        const std::array coords{sample[4], sample[5]};
        if (tracking) {
            for (size_t i = 0; i < 2; ++i) travel += std::abs(static_cast<long long>(diff(coords[i], previous_xy[i])));
        }
        previous_xy = coords;
        tracking = true;
        if (!history.empty() && now - history.back().at < 100) return;
        AimSnapshot current{now, coords[0], coords[1], travel};
        if (can_aim) current.aim = game::CAM::IS_AIM_CAM_ACTIVE();
        if (can_target) {
            const auto index = game::PLAYER::GET_PLAYER_INDEX();
            if (index >= 0 && index < 32) current.targeting = game::PLAYER::IS_PLAYER_TARGETTING_ANYTHING(index);
        }
        if (can_rotate) {
            const auto rot = game::CAM::GET_GAMEPLAY_CAM_ROT(2);
            if (std::isfinite(rot.z) && std::isfinite(rot.x)) current.angles = std::array{rot.z, rot.x};
        }
        while (!pending.empty() && now - pending.front().change.at >= 200) {
            report_transition(pending.front(), current);
            pending.pop_front();
        }
        if (!history.empty()) {
            const auto& old = history.back();
            const bool target_change = old.targeting >= 0 && current.targeting >= 0 && old.targeting != current.targeting;
            if (old.aim != current.aim || target_change) pending.push_back({history.front(), old, current});
        }
        history.push_back(current);
        while (history.size() > 2) history.pop_front();
    }
};
}
