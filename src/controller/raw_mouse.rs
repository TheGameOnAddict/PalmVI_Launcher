use std::{
    io,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    Media::{timeBeginPeriod, timeEndPeriod},
    UI::{Input::*, WindowsAndMessaging::*},
};

const DEVICE_SIZE: u32 = size_of::<RAWINPUTDEVICE>() as u32;

fn registration() -> io::Result<Option<RAWINPUTDEVICE>> {
    let mut count = 0;
    if unsafe { GetRegisteredRawInputDevices(null_mut(), &mut count, DEVICE_SIZE) } == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    if count == 0 {
        return Ok(None);
    }
    let mut devices = vec![unsafe { zeroed() }; count as usize];
    let n = unsafe { GetRegisteredRawInputDevices(devices.as_mut_ptr(), &mut count, DEVICE_SIZE) };
    if n == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    Ok(devices
        .into_iter()
        .take(n as usize)
        .find(|d| d.usUsagePage == 1 && d.usUsage == 2))
}

fn device(flags: u32, hwnd: HWND) -> RAWINPUTDEVICE {
    RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: flags,
        hwndTarget: hwnd,
    }
}

/// Owned by the input thread only while the game is focused. winit may already
/// have registered the mouse in this process, so restore its exact registration.
pub(super) struct RawMouse {
    window: HWND,
    previous: Option<RAWINPUTDEVICE>,
    fine_timer: bool,
    last_absolute: Option<(usize, bool, [i32; 2])>,
    pointer_motion: PointerMotion,
}

#[derive(Default)]
struct PointerMotion {
    position: Option<[i32; 2]>,
    pending: [i32; 2],
    since: Option<std::time::Instant>,
    last_raw: Option<std::time::Instant>,
}
impl PointerMotion {
    fn update(&mut self, pos: Option<[i32; 2]>, raw: [i32; 2], now: std::time::Instant) -> ([i32; 2], bool) {
        let previous = self.position;
        self.position = pos;
        let grace = std::time::Duration::from_millis(40);
        if raw != [0, 0] {
            self.last_raw = Some(now);
            self.pending = [0, 0];
            self.since = None;
            return (raw, false);
        }
        if self.last_raw.is_some_and(|t| now.duration_since(t) < grace) {
            return ([0, 0], false);
        }
        if let (Some(from), Some(to)) = (previous, pos) {
            if from != to {
                self.since.get_or_insert(now);
                for axis in 0..2 { self.pending[axis] += to[axis] - from[axis]; }
            }
        }
        // Raw packets and cursor updates may arrive on adjacent polls. Prefer
        // raw input and count a cursor-only movement once after this short grace period.
        if self.since.is_some_and(|t| now.duration_since(t) >= grace) {
            return (std::mem::take(&mut self.pending), true);
        }
        ([0, 0], false)
    }
}

#[test]
fn remote_cursor_motion_is_relative_and_not_counted_twice() {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let mut pointer = PointerMotion::default();
    let mut poll = |ms, x, raw| pointer.update(Some([x, 50]), [raw, 0], start + Duration::from_millis(ms)).0[0];
    assert_eq!(poll(0, 100, 0), 0);
    assert_eq!(poll(4, 112, 0), 0);
    assert_eq!(poll(44, 118, 0), 18);
    assert_eq!(poll(48, 128, 10), 10);
    assert_eq!(poll(52, 130, 0), 0);
    assert_eq!(poll(100, 138, 0), 0);
    assert_eq!(poll(104, 138, 8), 8);
    assert_eq!(poll(150, 138, 0), 0);
}

impl RawMouse {
    pub(super) fn open() -> io::Result<Self> {
        let previous = registration()?;
        let class: Vec<_> = "STATIC\0".encode_utf16().collect();
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                null(),
            )
        };
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        if unsafe { RegisterRawInputDevices(&device(RIDEV_INPUTSINK, window), 1, DEVICE_SIZE) } == 0
        {
            let error = io::Error::last_os_error();
            unsafe {
                DestroyWindow(window);
            }
            return Err(error);
        }
        Ok(Self {
            window,
            previous,
            last_absolute: None,
            pointer_motion: PointerMotion::default(),
            fine_timer: unsafe { timeBeginPeriod(1) } == 0,
        })
    }

    pub(super) fn delta(&mut self, camera: bool) -> ([i32; 2], i32, &'static str) {
        let mut total = [0_i32; 2];
        let mut absolute = [0_i32; 2];
        let mut wheel = 0_i32;
        let mut msg: MSG = unsafe { zeroed() };
        while unsafe { PeekMessageW(&mut msg, self.window, WM_INPUT, WM_INPUT, PM_REMOVE) } != 0 {
            let mut packet: RAWINPUT = unsafe { zeroed() };
            let mut len = size_of::<RAWINPUT>() as u32;
            let bytes = unsafe {
                GetRawInputData(
                    msg.lParam as HRAWINPUT,
                    RID_INPUT,
                    (&mut packet as *mut RAWINPUT).cast(),
                    &mut len,
                    size_of::<RAWINPUTHEADER>() as u32,
                )
            };
            if bytes != u32::MAX
                && bytes as usize >= size_of::<RAWINPUTHEADER>() + size_of::<RAWMOUSE>()
                && packet.header.dwType == RIM_TYPEMOUSE
            {
                let mouse = unsafe { packet.data.mouse };
                let buttons = unsafe { mouse.Anonymous.Anonymous };
                if buttons.usButtonFlags & RI_MOUSE_WHEEL as u16 != 0 {
                    wheel = wheel.saturating_add(i32::from(buttons.usButtonData as i16));
                }
                if mouse.usFlags & MOUSE_MOVE_ABSOLUTE == 0 {
                    total[0] = total[0].saturating_add(mouse.lLastX);
                    total[1] = total[1].saturating_add(mouse.lLastY);
                } else if camera {
                    let desktop = mouse.usFlags & MOUSE_VIRTUAL_DESKTOP != 0;
                    let w = unsafe { GetSystemMetrics(if desktop { SM_CXVIRTUALSCREEN } else { SM_CXSCREEN }) };
                    let h = unsafe { GetSystemMetrics(if desktop { SM_CYVIRTUALSCREEN } else { SM_CYSCREEN }) };
                    let pixel = |coord: i32, span: i32| (i64::from(coord.clamp(0, 65535)) * i64::from((span - 1).max(0)) / 65535) as i32;
                    let pos = [pixel(mouse.lLastX, w), pixel(mouse.lLastY, h)];
                    let device = packet.header.hDevice as usize;
                    if let Some((old_device, old_desktop, from)) = self.last_absolute.replace((device, desktop, pos)) {
                        if old_device == device && old_desktop == desktop {
                            for axis in 0..2 { absolute[axis] += pos[axis] - from[axis]; }
                        }
                    }
                }
            }
            unsafe {
                DispatchMessageW(&msg);
            }
        }
        if !camera { return (total, wheel, "relative raw"); }
        let relative = total != [0, 0];
        let mut point = POINT { x: 0, y: 0 };
        let pos = (unsafe { GetCursorPos(&mut point) } != 0).then_some([point.x, point.y]);
        let (motion, cursor) = self.pointer_motion.update(pos, if relative { total } else { absolute }, std::time::Instant::now());
        (motion, wheel, if cursor { "desktop pointer" } else if relative { "relative raw" } else { "absolute raw" })
    }
}

impl Drop for RawMouse {
    fn drop(&mut self) {
        if registration()
            .ok()
            .flatten()
            .is_some_and(|r| r.hwndTarget == self.window)
        {
            let restore = self
                .previous
                .unwrap_or_else(|| device(RIDEV_REMOVE, null_mut()));
            unsafe {
                RegisterRawInputDevices(&restore, 1, DEVICE_SIZE);
            }
        }
        unsafe {
            DestroyWindow(self.window);
            if self.fine_timer {
                timeEndPeriod(1);
            }
        }
    }
}

/// Keep mouse clicks inside the game without repeatedly warping the pointer.
pub(super) struct CursorLock {
    hwnd: HWND,
    locked: RECT,
    previous: RECT,
    last_cursor_update: Option<std::time::Instant>,
}

impl CursorLock {
    // A short lease lets the player's window thread hide its own cursor. If the
    // launcher exits unexpectedly the next ordinary cursor update shows it again.
    const CAMERA_CURSOR: windows_sys::core::PCWSTR = windows_sys::w!("PalmVI.CameraCursor.V1");
    pub(super) fn refresh_camera_cursor(&mut self, now: std::time::Instant) {
        if self.last_cursor_update.is_some_and(|last| now.duration_since(last).as_millis() < 100) { return; }
        unsafe {
            let stamp = windows_sys::Win32::System::SystemInformation::GetTickCount().max(1);
            if SetPropW(self.hwnd, Self::CAMERA_CURSOR, stamp as usize as _) != 0 {
                if self.last_cursor_update.is_none() {
                    PostMessageW(self.hwnd, WM_SETCURSOR, self.hwnd as usize, HTCLIENT as isize);
                }
                self.last_cursor_update = Some(now);
            }
        }
    }
    pub(super) fn over_client(hwnd: HWND) -> bool {
        unsafe {
            let mut point: POINT = zeroed();
            let mut rect: RECT = zeroed();
            GetCursorPos(&mut point) != 0
                && windows_sys::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut point) != 0
                && GetClientRect(hwnd, &mut rect) != 0
                && point.x >= rect.left
                && point.x < rect.right
                && point.y >= rect.top
                && point.y < rect.bottom
        }
    }
    pub(super) fn acquire(hwnd: HWND, camera: bool) -> Option<Self> {
        unsafe {
            let mut client: RECT = zeroed();
            let mut previous: RECT = zeroed();
            if GetClientRect(hwnd, &mut client) == 0
                || GetClipCursor(&mut previous) == 0
                || previous.right <= previous.left
                || previous.bottom <= previous.top
            {
                return None;
            }
            let mut point = POINT {
                x: client.right / 2,
                y: client.bottom / 2,
            };
            if ClientToScreen(hwnd, &mut point) == 0 || GetForegroundWindow() != hwnd {
                return None;
            }
            let x = point.x.clamp(previous.left, previous.right - 1);
            let y = point.y.clamp(previous.top, previous.bottom - 1);
            let locked = if camera {
                let mut origin = POINT { x: 0, y: 0 };
                if ClientToScreen(hwnd, &mut origin) == 0 { return None; }
                let rect = RECT { left: origin.x.max(previous.left), top: origin.y.max(previous.top),
                    right: (origin.x + client.right).min(previous.right), bottom: (origin.y + client.bottom).min(previous.bottom) };
                if rect.right <= rect.left || rect.bottom <= rect.top { return None; }
                rect
            } else { RECT {
                left: x,
                top: y,
                right: x + 1,
                bottom: y + 1,
            } };
            if ClipCursor(&locked) == 0 {
                return None;
            }
            Some(Self {
                hwnd,
                locked,
                previous,
                last_cursor_update: None,
            })
        }
    }
}

impl Drop for CursorLock {
    fn drop(&mut self) {
        unsafe {
            if self.last_cursor_update.is_some() {
                RemovePropW(self.hwnd, Self::CAMERA_CURSOR);
                if GetForegroundWindow() == self.hwnd {
                    PostMessageW(self.hwnd, WM_SETCURSOR, self.hwnd as usize, HTCLIENT as isize);
                }
            }
            let mut now: RECT = zeroed();
            if GetClipCursor(&mut now) != 0
                && (now.left, now.top, now.right, now.bottom)
                    == (
                        self.locked.left,
                        self.locked.top,
                        self.locked.right,
                        self.locked.bottom,
                    )
            {
                if GetForegroundWindow() == self.hwnd {
                    ClipCursor(&self.previous);
                } else {
                    ClipCursor(null());
                }
            }
        }
    }
}

#[test]
#[ignore = "requires a Windows desktop for a message-only raw mouse input window"]
fn raw_mouse_registration_is_scoped() {
    let snapshot = || registration().unwrap().map(|r| (r.hwndTarget, r.dwFlags));
    let before = snapshot();
    {
        let mouse = RawMouse::open().unwrap();
        assert_eq!(snapshot(), Some((mouse.window, RIDEV_INPUTSINK)));
    }
    assert_eq!(snapshot(), before);
}
