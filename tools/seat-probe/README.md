# PalmVI seat probe

This optional Windows plugin reports the local character's vehicle state to PalmVI. It uses a cooperating player's ScriptHook VI plugin interface. The published SDK and these queries cover game revision 1.0.2.1. A player that loads ordinary ScriptHook VI plugins and supplies its native table can participate.

## Build and use

1. Obtain the [ScriptHook VI SDK](https://github.com/modpapi/scripthook-vi). In an x64 Native Tools Command Prompt for Visual Studio, run `tools\seat-probe\build.cmd C:\path\to\scripthook-vi` from the PalmVI checkout. The command compiles the plugin and exercises its classification using a mock game API.
2. Place `target\seat-probe\PalmVI-Seat-Probe.asi` in the compatible host's documented `shvi\plugins` directory. The host's setup and native table must already work. This plugin also requires the host's optional `native_exists` capability to check available queries.
3. Enable the seat diagnostic for a PalmVI launch. The launcher creates a private session channel. A working plugin reports a heartbeat every 150 ms. A waiting indicator means no cooperating plugin has reported yet.

The probe queries the current player and whether they are seated. When optional queries are present, it compares the current driver with the player and checks which actor occupies the reported seat. It reports an index only after that lookup returns the player. Missing seat queries still allow an occupied-vehicle result. A failed entry or inconsistent transition produces an unknown state until two observations agree. An explicit on-foot query is required to report walking. A lapse of three seconds expires the last reading.

When PalmVI builds a Windows VIctory source project, it checks for the supported title startup code. Compatible players gain an opt-in ScriptHook VI host for offline input trials. The build restores the original source afterward. An installed binary needs a rebuild to gain the host. During a trial, the launcher checks the installed runtime before enabling it. The title's matching native table and the PalmVI plugins belong in the SDK's documented directory. The in-frame walking and seat indicator also needs a compatible renderer.

The launcher handles first-use setup when you enable the input trial. It verifies the pinned SDK download, compiles PalmVI's two plugins with the installed x64 C++ build tools, and stages the runtime in the title's `shvi` directory. Subsequent sessions reuse those files. If the pinned upstream binary is unavailable, PalmVI builds the same SDK revision using CMake. Projects that use the same title directory share the installation.

For a live check, compare a failed entry, a stationary driver, a passenger with another driver, a seat change and an exit. Try a second compatible player. The mock fixture verifies the SDK call shapes and IPC. In-game behavior depends on the host's native table.

SDK and native names are from [ScriptHook VI, revision 57b1946](https://github.com/modpapi/scripthook-vi/tree/57b1946d1a72ef055766ac76f2145151ee53feb6). The project's [NativeDB attribution and scope](https://github.com/modpapi/scripthook-vi/blob/57b1946d1a72ef055766ac76f2145151ee53feb6/nativedb/README.md) identifies the database as [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). PalmVI uses a subset of its named queries and implements the classification and session channel here.
