// SPDX-License-Identifier: GPL-3.0-or-later
#[cfg(windows)]
pub(crate) mod palmvi_native {
    // PALMVI_SHARED_MOUSE_CURVE
    use std::sync::{
        atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::Relaxed},
        Mutex, OnceLock,
    };
    use std::time::{Duration, Instant};
    use windows_sys::Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        UI::{
            Input::{
                GetRawInputData, KeyboardAndMouse::GetAsyncKeyState, RegisterRawInputDevices,
                RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE,
            },
            WindowsAndMessaging::*,
        },
    };
    const MASK: [u16; 16] = [
        4096, 8192, 16384, 32768, 256, 512, 0, 0, 32, 16, 64, 128, 1, 2, 4, 8,
    ];
    struct Config {
        keys: [u8; 24],
        alt: [u8; 24],
        gain: f32,
        invert: bool,
    }
    fn config() -> Option<&'static Config> {
        static CONFIG: OnceLock<Option<Config>> = OnceLock::new();
        CONFIG
            .get_or_init(|| {
                let cfg = std::env::var("PALMVI_TITLE_INPUT_V2").ok()?;
                let mut parts = cfg.split(',');
                let mut keys = [0; 24];
                for key in &mut keys {
                    *key = parts.next()?.parse().ok()?;
                }
                let mut alt = [0; 24];
                for key in &mut alt {
                    *key = parts.next()?.parse().ok()?;
                }
                let gain: f32 = parts.next()?.parse().ok()?;
                let invert = parts.next()? == "1";
                (gain.is_finite() && parts.next().is_none()).then_some(Config {
                    keys,
                    alt,
                    gain: gain.clamp(0.001, 5.),
                    invert,
                })
            })
            .as_ref()
    }
    static WINDOW: AtomicUsize = AtomicUsize::new(0);
    // The launcher's carousel owns one manual-reset event per game session.
    // A signaled event selects the driving layout, including across player restarts.
    fn active_keys(cfg: &Config) -> &[u8; 24] {
        use windows_sys::Win32::System::Threading::{OpenEventW, WaitForSingleObject};
        static DRIVING: OnceLock<Option<(usize, [u8; 24])>> = OnceLock::new();
        let driving = DRIVING.get_or_init(|| {
            let name = std::env::var("PALMVI_SCHEME_EVENT_V1").ok()?;
            let suffix = name.strip_prefix("Local\\PalmVI-scheme-")?;
            if suffix.len() != 32 || !suffix.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let keys: Vec<u8> = std::env::var("PALMVI_DRIVING_KEYS")
                .ok()?
                .split(',')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?;
            let keys: [u8; 24] = keys.try_into().ok()?;
            let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
            // SYNCHRONIZE only. The handle lives as long as this player's input reader.
            let event = unsafe { OpenEventW(0x0010_0000, 0, wide.as_ptr()) };
            (!event.is_null()).then_some((event as usize, keys))
        });
        if let Some((handle, keys)) = driving {
            if unsafe { WaitForSingleObject(*handle as _, 0) } == 0 {
                return keys;
            }
        }
        &cfg.keys
    }
    static DX: AtomicI32 = AtomicI32::new(0);
    static DY: AtomicI32 = AtomicI32::new(0);
    static WHEEL: AtomicI32 = AtomicI32::new(0);
    static CAPTURED: AtomicBool = AtomicBool::new(false);
    static RAW: AtomicBool = AtomicBool::new(false);
    #[derive(Default)]
    struct DeviceMotion {
        position: [f64; 2],
        emitted: [i64; 2],
        read: Option<Instant>,
        using_device: bool,
    }
    static MOUSE_DEVICE: Mutex<DeviceMotion> = Mutex::new(DeviceMotion {
        position: [0.0; 2], emitted: [0; 2], read: None, using_device: false,
    });
    fn device_gain() -> Option<f32> {
        static GAIN: OnceLock<Option<f32>> = OnceLock::new();
        *GAIN.get_or_init(|| std::env::var("PALMVI_MOUSE_DEVICE_GAIN").ok()?.parse::<f32>().ok()
            .filter(|v| v.is_finite()).map(|v| v.clamp(0.1, 5.0)))
    }
    pub(crate) fn probe_active() -> bool {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        *ENABLED.get_or_init(|| std::env::var("PALMVI_CAMERA_PROBE_V1").as_deref() == Ok("1"))
    }
    // Optional game-action experiment. The SDK plugin consumes count totals on
    // the game's script tick. It never takes ownership of the window's raw mouse.
    mod camera_action {
        use std::{ffi::c_void, ptr::null, sync::{OnceLock, atomic::{AtomicU32, Ordering::SeqCst}}};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CreateFileMappingW(file: *mut c_void, attributes: *const c_void, protect: u32,
                high: u32, bytes: u32, name: *const u16) -> *mut c_void;
            fn MapViewOfFile(handle: *mut c_void, access: u32, high: u32, low: u32, bytes: usize) -> *mut c_void;
            fn GetLastError() -> u32;
            fn CloseHandle(handle: *mut c_void) -> i32;
            fn GetTickCount() -> u32;
        }
        // One writer under the input reader's State mutex. Focus transitions
        // can originate on the window thread, so they have a separate epoch.
        static EPOCH: AtomicU32 = AtomicU32::new(0);
        pub(super) fn reset() { EPOCH.fetch_add(1, SeqCst); }
        pub(super) fn publish(x: i32, y: i32, captured: bool, gain: f32) -> bool {
            static VIEW: OnceLock<Option<usize>> = OnceLock::new();
            let Some(address) = *VIEW.get_or_init(|| {
                if !super::probe_active() { return None; }
                let token = std::env::var("PALMVI_CAMERA_ACTION_V1").ok()?;
                if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
                let name: Vec<_> = format!("Local\\PalmVI-camera-action-{token}-{}", std::process::id())
                    .encode_utf16().chain(Some(0)).collect();
                unsafe {
                    let map = CreateFileMappingW((-1isize) as _, null(), 4, 0, 32, name.as_ptr());
                    if map.is_null() {
                        eprintln!("PalmVI camera action: could not create mouse stream: {}", std::io::Error::last_os_error());
                        return None;
                    }
                    if GetLastError() == 183 {
                        CloseHandle(map);
                        eprintln!("PalmVI camera action: duplicate session stream");
                        return None;
                    }
                    let view = MapViewOfFile(map, 2, 0, 0, 32);
                    // Keep the handle open for discovery by the script plugin
                    // for the remainder of this player's lifetime.
                    if view.is_null() {
                        let error = std::io::Error::last_os_error();
                        CloseHandle(map);
                        eprintln!("PalmVI camera action: could not map mouse stream: {error}");
                        return None;
                    }
                    eprintln!("PalmVI camera action: gameplay mouse stream ready");
                    Some(view as usize)
                }
            }) else { return false };
            let words = unsafe { &*(address as *const [AtomicU32; 8]) };
            words[0].fetch_add(1, SeqCst);
            words[1].store(unsafe { GetTickCount() }, SeqCst);
            words[2].store(EPOCH.load(SeqCst), SeqCst);
            words[3].store(u32::from(captured), SeqCst);
            words[4].fetch_add(x as u32, SeqCst);
            words[5].fetch_add(y as u32, SeqCst);
            words[6].store(gain.to_bits(), SeqCst);
            words[7].store(1, SeqCst);
            words[0].fetch_add(1, SeqCst);
            true
        }
    }
    pub(crate) fn device_delta() -> Option<(i64,i64)> {
        device_gain()?;
        if !CAPTURED.load(Relaxed) { return None; }
        let mut state = MOUSE_DEVICE.lock().unwrap_or_else(|e| e.into_inner());
        let next = state.position.map(|v| v.round() as i64);
        let last = std::mem::replace(&mut state.emitted, next);
        Some((next[0]-last[0], next[1]-last[1]))
    }
    pub(crate) fn device_read() {
        if CAPTURED.load(Relaxed) && device_gain().is_some() {
            MOUSE_DEVICE.lock().unwrap_or_else(|e| e.into_inner()).read = Some(Instant::now());
        }
    }
    // Some titles only enumerate keyboards and pads. Keep right-stick fallback
    // until a guest actually reads the mouse, and resume it if those reads stop.
    fn deliver_mouse(x: i32, y: i32, invert: bool, now: Instant) -> bool {
        let Some(gain) = device_gain() else { return false };
        let mut device = MOUSE_DEVICE.lock().unwrap_or_else(|e| e.into_inner());
        device.position[0] += f64::from(x) * f64::from(gain);
        device.position[1] += f64::from(y) * f64::from(gain) * if invert { -1.0 } else { 1.0 };
        let reading = device.read.is_some_and(|t| now.saturating_duration_since(t) <= Duration::from_millis(350));
        if (x != 0 || y != 0) && device.using_device != reading {
            device.using_device = reading;
            eprintln!("PalmVI camera: {}", if reading {"game is reading native mouse motion"} else if probe_active() {"mouse reads stopped; test keeps the right stick centered"} else {"game stopped reading mouse motion; using the calibrated right stick"});
        }
        reading
    }
    fn release() {
        if CAPTURED.swap(false, Relaxed) {
            camera_action::reset();
            let mut device = MOUSE_DEVICE.lock().unwrap_or_else(|e| e.into_inner());
            *device = DeviceMotion::default();
            unsafe {
                ClipCursor(std::ptr::null());
            }
        }
        DX.store(0, Relaxed);
        DY.store(0, Relaxed);
        WHEEL.store(0, Relaxed);
    }
    pub(crate) fn message(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> bool {
        if config().is_none() {
            return false;
        }
        if msg == WM_SETFOCUS
            || msg == WM_ACTIVATE && wp & 0xffff != 0
            || msg == WM_MOUSEMOVE && WINDOW.load(Relaxed) == 0
        {
            if unsafe { GetForegroundWindow() } == hwnd
                && WINDOW.swap(hwnd as usize, Relaxed) != hwnd as usize
            {
                let device = RAWINPUTDEVICE {
                    usUsagePage: 1,
                    usUsage: 2,
                    dwFlags: 0,
                    hwndTarget: hwnd,
                };
                RAW.store(
                    unsafe {
                        RegisterRawInputDevices(
                            &device,
                            1,
                            std::mem::size_of::<RAWINPUTDEVICE>() as u32,
                        )
                    } != 0,
                    Relaxed,
                );
            }
        }
        if WINDOW.load(Relaxed) != hwnd as usize {
            return false;
        }
        if msg == WM_KILLFOCUS || msg == WM_NCDESTROY {
            release();
            WINDOW.store(0, Relaxed);
            return false;
        }
        if !CAPTURED.load(Relaxed) {
            return false;
        }
        if msg == WM_SETCURSOR && lp as usize & 0xffff == 1 {
            unsafe {
                SetCursor(std::ptr::null_mut());
            }
            return true;
        }
        if msg == WM_MOUSEWHEEL {
            WHEEL.fetch_add((wp >> 16) as i16 as i32, Relaxed);
        }
        if msg != WM_INPUT {
            return false;
        }
        let mut raw: RAWINPUT = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of::<RAWINPUT>() as u32;
        let got = unsafe {
            GetRawInputData(
                lp as _,
                RID_INPUT,
                (&mut raw as *mut RAWINPUT).cast(),
                &mut len,
                std::mem::size_of::<RAWINPUTHEADER>() as u32,
            )
        };
        if got != u32::MAX
            && got
                >= (std::mem::size_of::<RAWINPUTHEADER>()
                    + std::mem::size_of::<windows_sys::Win32::UI::Input::RAWMOUSE>())
                    as u32
            && raw.header.dwType == RIM_TYPEMOUSE
        {
            let m = unsafe { raw.data.mouse };
            if m.usFlags & 1 == 0 {
                DX.fetch_add(m.lLastX, Relaxed);
                DY.fetch_add(m.lLastY, Relaxed);
            }
        }
        false
    }
    #[derive(Default)]
    struct State {
        xy: [MouseAxis; 2],
        toggle: bool,
        left: bool,
        focus: usize,
        ignore_left: bool,
        last: Option<Instant>,
        pending: i32,
        pulse: Option<(u16, Instant)>,
        probe_swipe: Option<(Instant, [i64; 2])>,
    }
    pub(crate) fn read() -> Option<(u16, u8, u8, i16, i16, i16, i16)> {
        let cfg = config()?;
        static STATE: OnceLock<Mutex<State>> = OnceLock::new();
        let mut st = STATE
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let hwnd = WINDOW.load(Relaxed) as HWND;
        if hwnd.is_null() || unsafe { GetForegroundWindow() } != hwnd {
            release();
            camera_action::publish(0, 0, false, 0.0);
            *st = State::default();
            return Some((0, 0, 0, 0, 0, 0, 0));
        }
        let down = |k: u8| unsafe { GetAsyncKeyState(i32::from(k)) < 0 };
        let toggle = down(0x78);
        let left = down(1);
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        let mut origin = POINT { x: 0, y: 0 };
        let mut pos = POINT { x: 0, y: 0 };
        let rect_ok = unsafe {
            GetClientRect(hwnd, &mut rc) != 0
                && ClientToScreen(hwnd, &mut origin) != 0
                && GetCursorPos(&mut pos) != 0
        };
        let inside = rect_ok
            && pos.x >= origin.x
            && pos.y >= origin.y
            && pos.x < origin.x + rc.right
            && pos.y < origin.y + rc.bottom;
        if st.focus != hwnd as usize {
            st.focus = hwnd as usize;
            st.left = left;
            st.toggle = toggle;
        }
        let captured = CAPTURED.load(Relaxed);
        if captured && (down(27) || toggle && !st.toggle) {
            release();
        } else if !captured
            && !down(27)
            && rect_ok
            && (toggle && !st.toggle || left && !st.left && inside)
        {
            let bounds = RECT {
                left: origin.x,
                top: origin.y,
                right: origin.x + rc.right,
                bottom: origin.y + rc.bottom,
            };
            unsafe {
                ClipCursor(&bounds);
                SetCursorPos(origin.x + rc.right / 2, origin.y + rc.bottom / 2);
            }
            DX.store(0, Relaxed);
            DY.store(0, Relaxed);
            CAPTURED.store(true, Relaxed);
            let source = if RAW.load(Relaxed) { "raw mouse counts" } else { "cursor-position fallback" };
            if probe_active() {
                eprintln!("PalmVI camera probe: captured {source}; right stick held at zero.");
            } else if player_classic_mouse() {
                eprintln!("PalmVI camera capture: {source}; original right-stick response.");
            } else {
                eprintln!("PalmVI camera capture: {source}; calibrated right-stick full speed {:.0} counts/s.", 1000.0/cfg.gain);
            }
            st.ignore_left = left;
        }
        st.toggle = toggle;
        st.left = left;
        st.ignore_left &= left;
        let active = CAPTURED.load(Relaxed);
        let mapping = active_keys(cfg);
        let keys: [bool; 24] = std::array::from_fn(|i| {
            let k = mapping[i];
            down(k) && (k > 6 || active) && !(k == 1 && st.ignore_left)
                || cfg.alt[i] != 0 && down(cfg.alt[i])
        });
        let now = Instant::now();
        let dt = st
            .last
            .replace(now)
            .map_or(0.008, |t| now.duration_since(t).as_secs_f32());
        let mut buttons = 0;
        for (i, mask) in MASK.iter().enumerate() {
            if keys[i] {
                buttons |= *mask;
            }
        }
        if active {
            let (mut x, mut y) = (DX.swap(0, Relaxed), DY.swap(0, Relaxed));
            if !RAW.load(Relaxed) && captured && rect_ok {
                x = pos.x - origin.x - rc.right / 2;
                y = pos.y - origin.y - rc.bottom / 2;
                unsafe {
                    SetCursorPos(origin.x + rc.right / 2, origin.y + rc.bottom / 2);
                }
            }
            let action = camera_action::publish(x, if cfg.invert { y.saturating_neg() } else { y },
                true, device_gain().unwrap_or(1.0));
            let mouse_read = !action && deliver_mouse(x, y, cfg.invert, now);
            if probe_active() {
                if st.probe_swipe.is_some_and(|(last, _)| now.duration_since(last) >= Duration::from_millis(200)) {
                    let (_, [dx, dy]) = st.probe_swipe.take().unwrap();
                    eprintln!("PalmVI camera probe: swipe dx={dx} dy={dy} input counts; right stick 0,0");
                }
                if x != 0 || y != 0 {
                    let (last, counts) = st.probe_swipe.get_or_insert((now, [0; 2]));
                    *last = now;
                    counts[0] += i64::from(x);
                    counts[1] += i64::from(y);
                }
            }
            if mouse_read || probe_active() {
                st.xy = [MouseAxis::default(); 2];
            } else {
                for (i, d) in [x, y].into_iter().enumerate() {
                    st.xy[i].sample_for_mode(d, dt, cfg.gain, player_classic_mouse());
                }
            }
            st.pending = (st.pending.saturating_add(WHEEL.swap(0, Relaxed))).clamp(-720, 720);
            if st
                .pulse
                .is_some_and(|(_, t)| now.duration_since(t) >= Duration::from_millis(110))
            {
                st.pulse = None;
            }
            if st.pulse.is_none() && st.pending.abs() >= 120 {
                let sign = st.pending.signum();
                st.pending -= 120 * sign;
                st.pulse = Some((if sign > 0 { 1 } else { 2 }, now));
            }
            if let Some((b, t)) = st.pulse {
                if now.duration_since(t) < Duration::from_millis(65) {
                    buttons |= b;
                }
            }
        } else {
            camera_action::publish(0, 0, false, 0.0);
            st.xy = [MouseAxis::default(); 2];
            st.probe_swipe = None;
            st.pending = 0;
            st.pulse = None;
        }
        let axis = |p: usize, n: usize| i32::from(keys[p]) - i32::from(keys[n]);
        let stick = |v: f32| (v.clamp(-1., 1.) * 32767.).round() as i16;
        let [look_x, look_y] = mouse_stick(st.xy, player_slow_look_assist());
        Some((
            buttons,
            255 * u8::from(keys[6]),
            255 * u8::from(keys[7]),
            stick(axis(19, 18) as f32),
            stick(axis(16, 17) as f32),
            if probe_active() { 0 } else { stick(axis(23, 22) as f32 + look_x) },
            if probe_active() { 0 } else { stick(axis(20, 21) as f32 + if cfg.invert { look_y } else { -look_y }) },
        ))
    }
}
