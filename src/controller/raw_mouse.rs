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
            fine_timer: unsafe { timeBeginPeriod(1) } == 0,
        })
    }

    pub(super) fn delta(&self) -> ([i32; 2], i32) {
        let mut total = [0_i32; 2];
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
                }
            }
            unsafe {
                DispatchMessageW(&msg);
            }
        }
        (total, wheel)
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
}

impl CursorLock {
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
    pub(super) fn acquire(hwnd: HWND) -> Option<Self> {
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
            let locked = RECT {
                left: x,
                top: y,
                right: x + 1,
                bottom: y + 1,
            };
            if ClipCursor(&locked) == 0 {
                return None;
            }
            Some(Self {
                hwnd,
                locked,
                previous,
            })
        }
    }
}

impl Drop for CursorLock {
    fn drop(&mut self) {
        unsafe {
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
