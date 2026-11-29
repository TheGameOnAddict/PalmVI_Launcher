// PalmVI's cooperative Windows player plugin. All game calls are read-only.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <shvi/natives_full.hpp>
#include <cstdio>
#include <optional>
#include <string_view>

#ifndef PALMVI_SEAT_ENV
#define PALMVI_SEAT_ENV L"PALMVI_VEHICLE_STATE_CHANNEL"
#endif

namespace {
namespace game = shvi::nativedb;
using Ref = shvi_entity_ref;
bool valid(Ref r) { return r.lo || r.hi; }
bool same(Ref a, Ref b) { return a.lo == b.lo && a.hi == b.hi; }

enum class Role : unsigned { unavailable = 1, unknown, foot, seated, driver, passenger };
struct Observation {
    Role role = Role::unknown;
    std::optional<int> seat;
    bool operator==(const Observation&) const = default;
};

class Channel {
    HANDLE mapping = nullptr;
    volatile LONG64* word = nullptr;
public:
    Channel() {
        wchar_t name[96]{};
        DWORD length = GetEnvironmentVariableW(PALMVI_SEAT_ENV, name, 96);
        if (!length || length >= 96) return;
        const std::wstring_view id(name, length);
        constexpr std::wstring_view prefix = L"Local\\PalmVI-seat-";
        if (!id.starts_with(prefix) || id.size() != prefix.size() + 32 ||
            id.substr(prefix.size()).find_first_not_of(L"0123456789abcdef") != id.npos) return;
        mapping = OpenFileMappingW(FILE_MAP_WRITE, FALSE, name);
        if (mapping) word = static_cast<volatile LONG64*>(MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, 8));
    }
    Channel(const Channel&) = delete;
    Channel& operator=(const Channel&) = delete;
    ~Channel() {
        if (word) UnmapViewOfFile(const_cast<const LONG64*>(word));
        if (mapping) CloseHandle(mapping);
    }
    explicit operator bool() const { return word != nullptr; }
    void publish(Observation current) {
        // One atomic word. Zero index means unverified. Seat -1 encodes as 1.
        const unsigned seat = current.seat ? static_cast<unsigned>(*current.seat + 2) : 0;
        const auto payload = 0x50560000u | (static_cast<unsigned>(current.role) << 8) | seat;
        const auto heartbeat = (static_cast<unsigned long long>(GetTickCount()) << 32) | payload;
        InterlockedExchange64(word, static_cast<LONG64>(heartbeat));
    }
};

struct Queries {
    bool player, sitting, onFoot, vehicle, driver, seat, occupant;
    static Queries available() {
        const auto* host = shvi::api();
        if (!SHVI_API_HAS(host, native_exists) || !host->native_exists) return {};
        return {shvi::native_exists("PLAYER_PED_ID"), shvi::native_exists("IS_PED_SITTING_IN_ANY_VEHICLE"),
                shvi::native_exists("IS_PED_ON_FOOT"), shvi::native_exists("GET_VEHICLE_PED_IS_USING"),
                shvi::native_exists("GET_DRIVER_OF_VEHICLE"), shvi::native_exists("GET_SEAT_PED_IS_USING"),
                shvi::native_exists("GET_PED_IN_VEHICLE_SEAT")};
    }
};

Observation observe(const Queries& q) {
    const bool canVerifyOccupant = q.vehicle && (q.driver || (q.seat && q.occupant));
    if (!q.player || (!q.sitting && !canVerifyOccupant && !q.onFoot))
        return {Role::unavailable, {}};
    const Ref player = game::PLAYER::PLAYER_PED_ID();
    if (!valid(player)) return {};
    const bool onFoot = q.onFoot && game::PED::IS_PED_ON_FOOT(player);
    const bool seated = q.sitting && game::PED::IS_PED_SITTING_IN_ANY_VEHICLE(player);
    if (q.sitting && !seated && onFoot) return {Role::foot, {}};
    if (seated && onFoot) return {};
    const Observation baseline{seated ? Role::seated : onFoot ? Role::foot : Role::unknown, {}};
    if (!q.vehicle) return baseline;
    const Ref vehicle = game::PED::GET_VEHICLE_PED_IS_USING(player, false);
    if (!valid(vehicle)) return baseline;
    std::optional<int> confirmed;
    if (q.seat && q.occupant) {
        const int index = game::PED::GET_SEAT_PED_IS_USING(player);
        if (index >= -1 && index <= 31 && same(game::VEHICLE::GET_PED_IN_VEHICLE_SEAT(vehicle, index), player))
            confirmed = index;
    }
    if (q.driver) {
        const Ref driver = game::VEHICLE::GET_DRIVER_OF_VEHICLE(vehicle);
        if (same(driver, player)) return onFoot ? Observation{} : Observation{Role::driver, confirmed};
        if (valid(driver) && confirmed) return onFoot ? Observation{} : Observation{Role::passenger, confirmed};
    }
    if (confirmed == -1) return onFoot ? Observation{} : Observation{Role::driver, confirmed};
    if (confirmed) return onFoot ? Observation{} : Observation{Role::seated, confirmed};
    return baseline;
}

void probe(void*) {
    Channel channel;
    if (!channel) return; // Opt in for this launch from PalmVI.
    const Queries bindings = Queries::available();
    std::optional<Observation> previous;
    for (;;) {
        const auto current = observe(bindings);
        // Immediately withdraw a previous classification on a conflicting read.
        channel.publish(current == previous ? current : Observation{});
        previous = current;
        shvi::wait(150);
    }
}
}

extern "C" SHVI_PLUGIN_EXPORT int shvi_plugin_load(const shvi_api* host) {
    if (!shvi_api_compatible(host)) return SHVI_E_ABI_MISMATCH;
    shvi::api() = host;
    return host->script_register(SHVI_THIS_MODULE, probe, nullptr);
}
