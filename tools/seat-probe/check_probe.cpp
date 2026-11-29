// Offline fixture exercises the same SDK calls and return slots as the plugin.
#include "seat_probe.cpp"
#include <cassert>
#include <string_view>
#include <vector>

namespace {
Ref player{21, 42}, vehicle{11, 12}, driver{}, occupant{};
bool foot = true, sitting = false;
int index = -1;
std::uint64_t current_query;
std::vector<std::uint64_t> args;
std::uint64_t* answer() {
    using shvi::sdk::EngineHash;
    static std::uint64_t result[2];
    Ref value{};
    if (current_query == EngineHash("PLAYER_PED_ID")) {
        assert(args.empty());
        value = player;
    } else if (current_query == EngineHash("GET_PED_IN_VEHICLE_SEAT")) {
        assert(args.size() == 3 && args[0] == vehicle.lo && args[1] == vehicle.hi);
        assert(static_cast<int>(args[2]) == index);
        value = occupant;
    } else if (current_query == EngineHash("GET_DRIVER_OF_VEHICLE")) {
        assert(args.size() == 2 && args[0] == vehicle.lo && args[1] == vehicle.hi);
        value = driver;
    } else {
        assert(args.size() >= 2 && args[0] == player.lo && args[1] == player.hi);
        if (current_query == EngineHash("IS_PED_ON_FOOT")) value.lo = foot;
        else if (current_query == EngineHash("IS_PED_SITTING_IN_ANY_VEHICLE")) value.lo = sitting;
        else if (current_query == EngineHash("GET_SEAT_PED_IS_USING")) value.lo = static_cast<unsigned>(index);
        else if (current_query == EngineHash("GET_VEHICLE_PED_IS_USING")) {
            assert(args.size() == 3 && args[2] == 0);
            value = vehicle;
        } else assert(false);
    }
    result[0] = value.lo;
    result[1] = value.hi;
    return result;
}
}

int main(int argc, char** argv) {
    shvi_api host{};
    shvi::api() = &host;
    host.native_init = [](std::uint64_t hash) { current_query = hash; args.clear(); };
    host.native_push64 = [](std::uint64_t slot) { args.push_back(slot); };
    host.native_call = answer;
    host.size = sizeof(host);
    host.native_exists = [](std::uint64_t) { return 1; };
    const Queries all = Queries::available();
    assert(observe(all).role == Role::foot);
    foot = false;
    assert(observe(all).role == Role::unknown);
    sitting = true;
    driver = occupant = player;
    assert((observe(all) == Observation{Role::driver, -1}));
    sitting = false; // A straddled seat can fail the ordinary sitting query.
    assert((observe(all) == Observation{Role::driver, -1}));
    driver = {};
    assert((observe(all) == Observation{Role::driver, -1}));
    driver = player;
    sitting = true;
    if (argc == 2 && std::string_view(argv[1]) == "--ipc") {
        Channel session;
        assert(session);
        session.publish(observe(all));
    }
    auto noSitting = all;
    noSitting.sitting = false;
    assert((observe(noSitting) == Observation{Role::driver, -1}));
    foot = true;
    assert(observe(noSitting).role == Role::unknown);
    foot = false;
    driver = {player.lo, player.hi + 1};
    index = 0;
    assert((observe(all) == Observation{Role::passenger, 0}));
    assert((observe(noSitting) == Observation{Role::passenger, 0}));
    occupant = driver;
    assert((observe(all) == Observation{Role::seated, {}}));
    assert(observe(noSitting).role == Role::unknown); // A vehicle reference alone is insufficient.
    foot = true;
    assert(observe(noSitting).role == Role::foot);
    foot = false;
    driver = {};
    occupant = player;
    assert((observe(all) == Observation{Role::seated, 0}));
    Queries minimal{true, true};
    assert((observe(minimal) == Observation{Role::seated, {}}));
    auto missingDriver = all;
    missingDriver.driver = false;
    assert((observe(missingDriver) == Observation{Role::seated, 0}));
    auto missingSeat = all;
    missingSeat.seat = false;
    driver = player;
    assert((observe(missingSeat) == Observation{Role::driver, {}}));
    index = 1024;
    assert((observe(all) == Observation{Role::driver, {}}));
    foot = true;
    assert(observe(all).role == Role::unknown);
    sitting = false;
    assert(observe(all).role == Role::foot);
    assert(observe(minimal).role == Role::unknown);
    player = {};
    assert(observe(all).role == Role::unknown);
    host.native_exists = [](std::uint64_t) { return 0; };
    assert(observe(Queries::available()).role == Role::unavailable);
    host.native_exists = nullptr;
    assert(observe(Queries::available()).role == Role::unavailable);
    std::puts("Seat classification and optional-query checks passed.");
}
