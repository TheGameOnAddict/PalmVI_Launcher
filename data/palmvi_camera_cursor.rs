// PalmVI captured camera cursor
let palmvi_cursor_request = message == wm::WM_SETCURSOR && lparam as u16 == wm::HTCLIENT as u16;
let palmvi_cycle_key = wparam == 0x79 && matches!(message, wm::WM_SYSKEYDOWN | wm::WM_SYSKEYUP | wm::WM_KEYDOWN | wm::WM_KEYUP);
if (palmvi_cursor_request || palmvi_cycle_key) && unsafe { wm::GetForegroundWindow() } == hwnd {
    static KEY: std::sync::LazyLock<Vec<u16>> = std::sync::LazyLock::new(||
        "PalmVI.CameraCursor.V1\0".encode_utf16().collect());
    #[link(name = "kernel32")]
    unsafe extern "system" { fn GetTickCount() -> u32; }
    let stamp = unsafe { wm::GetPropW(hwnd, KEY.as_ptr()) } as usize as u32;
    if stamp != 0 && unsafe { GetTickCount() }.wrapping_sub(stamp) < 350 {
        if palmvi_cursor_request {
            unsafe { wm::SetCursor(std::ptr::null_mut()); }
            return 1;
        }
        if std::env::var_os("PALMVI_COMPARE_MOUSE_CAMERAS").is_some() { return 0; }
    }
}
