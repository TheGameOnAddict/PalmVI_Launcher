# Direct mouse look

PalmVI selects direct mouse look automatically for Mouse & keyboard on compatible players with the verified Xbox title revision. Left-click inside the focused game to capture the mouse and press **Esc** to release it. **F9** also toggles capture. Live logs report when direct look is active.

- **Direct mouse sensitivity** defaults to 1.5. An existing profile without a direct sensitivity uses half its old mouse sensitivity, matching the previous 50% test. Once edited, the direct sensitivity is applied as displayed.
- **Direct mouse smoothing** defaults to 30 ms and can be set before launch. At 0 ms, movement applies immediately on the next gameplay tick. Higher values spread movement across ticks. With PalmVI's keyboard mappings active, hold the middle mouse button during hotwiring to position the right stick with the mouse. The stick stays at that position while the mouse is still. Release the button to recenter it and return to direct mouse look.

While seated, Live logs report changes in the camera flags and mark when the middle mouse button is held. Those observations can help identify a hotwiring signal. Camera flags do not currently activate the fallback automatically.

Rebuild compatible players once for cursor hiding. PalmVI requests a hidden cursor only while it has captured the focused game window.

This Windows diagnostic sends mouse motion to the game's horizontal and vertical look actions on its script tick. The game owns the camera. The probe logs whether each action was accepted, how many values reached the game's normalized limit, the relative heading and pitch on either side of the swipe, and whether the idle camera exited.

The player needs an offline ScriptHook VI host that loads plugins through its supported loader and provides the look and camera queries. PalmVI can capture mouse movement for compatible prebuilt players from the launcher. Source builds can also use PalmVI's in-player mouse reader. Build the plugin and its fixture in an x64 Visual Studio developer shell with `build.cmd PATH_TO_SDK_CHECKOUT`. With Python and Rust on the path, `python check_interop.py` exercises the in-player Rust writer and the C++ reader across processes.

Install `PalmVI-Camera-Action.asi` in the host's documented plugin directory. Select the game look action trial in PalmVI. When its required game functions become available, the plugin signals readiness for this player process and launch session. With launcher's external capture, press **F9** in the focused game to capture the mouse. **Esc**, **F1**, **P**, or switching to another window releases it. Press **F9** again when ready. On Omega, the launcher enables the supported scripting host and disables the player's own mouse/keyboard-to-controller mapping for the trial.

The session channel carries relative counts, sensitivity and capture status. It uses a fresh 32-digit hexadecimal `PALMVI_CAMERA_ACTION_V1` token and the actual player's process ID. Source-side capture also uses `PALMVI_CAMERA_PROBE_V1=1` to hold the right stick centered. The ordinary mouse-device isolation trial uses its own input path. Focus loss, capture changes and expired samples discard pending movement.

Swipe reports express relative heading and world-camera rotation in radians on the tested Xbox build. A quarter turn is about 1.571 radians. Passing from +3.10 to −3.10 is a small positive turn of about 0.083 radians. The plugin accumulates the signed turn between successive samples, including when a swipe crosses this boundary. The relative heading follows the subject, so use the world-camera measurement when comparing a turn against a stationary landmark.

`PalmVI.exe --verify-input-setup` checks a fresh runtime install. To check an upgrade, pass the existing `shvi` folder as a second argument. The checker stages the runtime files in a temporary folder and builds the comparison plugin there without starting the game.

For the live check, keep the character stationary, use an identifiable landmark, and compare slow and fast swipes over the same mousepad distance. Check whether signed headings track opposite swipes and whether a swipe exits the idle camera. An accepted action with a stationary camera is a failed camera-control test. A heading change caused by cinematic movement alone is inconclusive. Normalized input can saturate. Compare the saturated count with the observed turn before treating this route as distance-proportional mouse look.

Native names and control identifiers come from the [ScriptHook VI native database](https://github.com/modpapi/scripthook-vi/tree/57b1946d1a72ef055766ac76f2145151ee53feb6/nativedb) and its [trainer action table](https://github.com/modpapi/scripthook-vi/blob/57b1946d1a72ef055766ac76f2145151ee53feb6/samples/trainer/trainer_data.inc). The native database is attributed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The sample transport, trial logic and verification fixtures are PalmVI code.
