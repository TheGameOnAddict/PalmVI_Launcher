//! A session-owned click-through layered window, positioned in game-client coordinates.
use super::{Layout, PromptStyle, Scheme};
use image::{Pixel, Rgba, RgbaImage};
use std::{
    io,
    ptr::{null, null_mut},
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, POINT, RECT, SIZE,
    },
    Graphics::Gdi::*,
    System::Threading::{CreateEventW, ResetEvent, SetEvent},
    UI::WindowsAndMessaging::*,
};

// Short, non-activating status window for the live camera comparison.
#[derive(Default)]
pub(super) struct CameraToast(Option<(HWND, Instant)>);
impl CameraToast {
    pub(super) fn expire(&mut self, captured: bool, now: Instant) {
        if self.0.is_some_and(|(_, end)| !captured || now >= end) {
            if let Some((window, _)) = self.0.take() { unsafe { DestroyWindow(window); } }
        }
    }
    pub(super) fn show(&mut self, game: HWND, label: &str, now: Instant) {
        self.expire(false, now);
        let text: Vec<u16> = format!("{label}     ·     F10 to switch\0").encode_utf16().collect();
        let mut bounds: RECT = unsafe { std::mem::zeroed() };
        let mut origin = POINT { x: 0, y: 0 };
        unsafe {
            if GetClientRect(game, &mut bounds) == 0 || ClientToScreen(game, &mut origin) == 0 { return; }
            let width = 270.min(bounds.right);
            let window = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                windows_sys::w!("STATIC"), text.as_ptr(), WS_POPUP | 0x201, // SS_CENTERIMAGE | SS_CENTER
                origin.x + (bounds.right-width)/2, origin.y + (bounds.bottom-66).max(0), width, 32,
                null_mut(), null_mut(), null_mut(), null_mut());
            if window.is_null() { return; }
            SendMessageW(window, WM_SETFONT, GetStockObject(DEFAULT_GUI_FONT) as usize, 0);
            SetLayeredWindowAttributes(window, 0, 238, LWA_ALPHA);
            SetWindowPos(window, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            UpdateWindow(window);
            self.0 = Some((window, now + Duration::from_secs(2)));
        }
    }
}
impl Drop for CameraToast {
    fn drop(&mut self) { self.expire(false, Instant::now()); }
}

pub(crate) struct SchemeEvent {
    handle: HANDLE,
    visible: HANDLE,
    native: Option<NativeHud>,
}

struct NativeHud {
    _art: tempfile::NamedTempFile,
    pulse: HANDLE,
    last_draw: Option<Instant>,
}

impl Drop for NativeHud {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.pulse);
        }
    }
}
unsafe impl Send for SchemeEvent {}
impl SchemeEvent {
    pub fn create(cmd: &mut std::process::Command, scheme: Scheme) -> Result<Self, String> {
        use ring::rand::{SecureRandom, SystemRandom};
        let mut bytes = [0u8; 16];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| "Could not create scheme session".to_string())?;
        let name = format!(
            "Local\\PalmVI-scheme-{}",
            bytes.iter().map(|x| format!("{x:02x}")).collect::<String>()
        );
        let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
        let handle = unsafe {
            CreateEventW(
                null(),
                1,
                i32::from(scheme == Scheme::Driving),
                wide.as_ptr(),
            )
        };
        if handle.is_null() {
            return Err(io::Error::last_os_error().to_string());
        }
        let event = Self {
            handle,
            visible: null_mut(),
            native: None,
        };
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return Err("Control scheme session already exists".into());
        }
        cmd.env("PALMVI_SCHEME_EVENT_V1", name);
        Ok(event)
    }
    pub fn enable_native(
        &mut self,
        cmd: &mut std::process::Command,
        layout: &Layout,
    ) -> io::Result<()> {
        use std::io::Write;
        let mut art = tempfile::NamedTempFile::new()?;
        for expanded in [false, true] {
            for scheme in [Scheme::Walking, Scheme::Driving] {
                let image = if expanded {
                    expanded_frame(layout, scheme)
                } else {
                    let h = COMPACT_HEIGHT * BACKING;
                    image::imageops::crop_imm(
                        compact_sheet(),
                        0,
                        u32::from(scheme == Scheme::Driving) * h,
                        COMPACT_WIDTH * BACKING,
                        h,
                    )
                    .to_image()
                };
                art.write_all(&image.width().to_le_bytes())?;
                art.write_all(&image.height().to_le_bytes())?;
                art.write_all(image.as_raw())?;
            }
        }
        art.flush()?;
        let event_name = cmd
            .get_envs()
            .find(|(k, _)| *k == "PALMVI_SCHEME_EVENT_V1")
            .and_then(|(_, v)| v)
            .and_then(|v| v.to_str())
            .ok_or(io::ErrorKind::InvalidInput)?;
        let name = format!("{event_name}-drawn");
        let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
        let pulse = unsafe { CreateEventW(null(), 0, 0, wide.as_ptr()) };
        if pulse.is_null() {
            return Err(io::Error::last_os_error());
        }
        cmd.env("PALMVI_HUD_ART_V1", art.path());
        cmd.env("PALMVI_HUD_DRAWN_V1", name);
        self.native = Some(NativeHud {
            _art: art,
            pulse,
            last_draw: None,
        });
        Ok(())
    }

    pub fn drawing_in_player(&mut self, now: Instant) -> bool {
        let Some(native) = self.native.as_mut() else {
            return false;
        };
        if unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(native.pulse, 0) }
            == 0
        {
            native.last_draw = Some(now);
        }
        native
            .last_draw
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(2))
    }
    pub fn enable_seat_indicator(&mut self, cmd: &mut std::process::Command, layout: &Layout) -> io::Result<()> {
        self.enable_native(cmd, layout)?;
        let base = cmd.get_envs().find(|(k, _)| *k == "PALMVI_SCHEME_EVENT_V1")
            .and_then(|(_, v)| v).and_then(|v| v.to_str()).ok_or(io::ErrorKind::InvalidInput)?;
        let name = format!("{base}-visible");
        let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
        self.visible = unsafe { CreateEventW(null(), 1, 0, wide.as_ptr()) };
        if self.visible.is_null() { return Err(io::Error::last_os_error()); }
        cmd.env("PALMVI_HUD_VISIBLE_V1", name);
        Ok(())
    }
    pub fn show_seat(&self, scheme: Option<Scheme>) -> io::Result<()> {
        if let Some(selected) = scheme { self.select(selected)?; }
        // A player with just the prompt reader still consumes the scheme event.
        if self.visible.is_null() { return Ok(()); }
        let ok = unsafe { if scheme.is_some() { SetEvent(self.visible) } else { ResetEvent(self.visible) } };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }
    pub fn select(&self, scheme: Scheme) -> io::Result<()> {
        let ok = unsafe {
            if scheme == Scheme::Driving {
                SetEvent(self.handle)
            } else {
                ResetEvent(self.handle)
            }
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}
impl Drop for SchemeEvent {
    fn drop(&mut self) {
        unsafe {
            if !self.visible.is_null() { CloseHandle(self.visible); }
            CloseHandle(self.handle);
        }
    }
}

#[cfg(test)]
#[test]
fn direct_reader_observes_initial_and_live_scheme() {
    use windows_sys::Win32::System::Threading::{OpenEventW, WaitForSingleObject};
    let mut cmd = std::process::Command::new("unused");
    let event = SchemeEvent::create(&mut cmd, Scheme::Driving).unwrap();
    use std::os::windows::ffi::OsStrExt;
    let name: Vec<_> = cmd
        .get_envs()
        .find(|(k, _)| *k == "PALMVI_SCHEME_EVENT_V1")
        .unwrap()
        .1
        .unwrap()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let reader = unsafe { OpenEventW(0x0010_0000, 0, name.as_ptr()) };
    assert!(!reader.is_null());
    assert_eq!(unsafe { WaitForSingleObject(reader, 0) }, 0);
    event.select(Scheme::Walking).unwrap();
    assert_eq!(unsafe { WaitForSingleObject(reader, 0) }, 258);
    event.select(Scheme::Driving).unwrap();
    assert_eq!(unsafe { WaitForSingleObject(reader, 0) }, 0);
    unsafe {
        CloseHandle(reader);
    }
}

#[cfg(test)]
#[test]
fn desktop_fallback_waits_for_draw_confirmation_and_resumes_if_it_stops() {
    use windows_sys::Win32::System::Threading::OpenEventW;
    let mut cmd = std::process::Command::new("unused");
    let mut event = SchemeEvent::create(&mut cmd, Scheme::Walking).unwrap();
    event.enable_native(&mut cmd, &Layout::default()).unwrap();
    let value = |name: &str| cmd.get_envs().find(|(k, _)| *k == name).unwrap().1.unwrap();
    let mut file = std::fs::File::open(value("PALMVI_HUD_ART_V1")).unwrap();
    use std::io::{Read, Seek, SeekFrom};
    for dims in [[224, 88], [224, 88], [736, 298], [736, 298]] {
        let mut data = [0; 8];
        file.read_exact(&mut data).unwrap();
        let w = u32::from_le_bytes(data[..4].try_into().unwrap());
        let h = u32::from_le_bytes(data[4..].try_into().unwrap());
        assert_eq!([w, h], dims);
        file.seek(SeekFrom::Current(i64::from(w * h * 4))).unwrap();
    }
    assert_eq!(
        file.stream_position().unwrap(),
        file.metadata().unwrap().len()
    );
    let name: Vec<_> = value("PALMVI_HUD_DRAWN_V1")
        .to_str()
        .unwrap()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let draw = unsafe { OpenEventW(2, 0, name.as_ptr()) };
    assert!(!draw.is_null());
    let now = Instant::now();
    assert!(!event.drawing_in_player(now));
    unsafe {
        SetEvent(draw);
    }
    assert!(event.drawing_in_player(now));
    assert!(!event.drawing_in_player(now + Duration::from_secs(3)));
    unsafe {
        CloseHandle(draw);
    }
}

pub(super) struct Hud {
    hwnd: HWND,
    last: Option<Placement>,
    next_front_check: Instant,
    selector: [RgbaImage; 2],
}

#[derive(Clone, Copy, PartialEq)]
struct Placement {
    game: HWND,
    x: i32,
    y: i32,
    width: i32,
    expanded: bool,
    scheme: Scheme,
}

impl Placement {
    fn same_artwork(self, other: Self) -> bool {
        (self.width, self.expanded, self.scheme) == (other.width, other.expanded, other.scheme)
    }
}

// Enumerate in desktop Z order. A game can promote/recreate its presentation
// window while the HUD's pixel content and screen coordinates remain identical.
fn above_game(hud: HWND, game: HWND) -> bool {
    use windows_sys::Win32::Foundation::{BOOL, LPARAM};
    struct Order {
        hud: HWND,
        game: HWND,
        hud_first: bool,
    }
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> BOOL {
        let order = unsafe { &mut *(param as *mut Order) };
        if hwnd == order.hud || hwnd == order.game {
            order.hud_first = hwnd == order.hud;
            return 0;
        }
        1
    }
    let mut order = Order {
        hud,
        game,
        hud_first: false,
    };
    unsafe {
        EnumWindows(Some(visit), &mut order as *mut Order as LPARAM);
    }
    order.hud_first
}

#[derive(Default)]
pub(super) struct SessionHud {
    window: Option<Hud>,
    retry_at: Option<Instant>,
    last_attached: Option<HWND>,
}

impl SessionHud {
    pub fn tick(
        &mut self,
        game: Option<HWND>,
        layout: &Layout,
        scheme: Scheme,
        expanded: bool,
        now: Instant,
        report: impl FnOnce(String),
    ) {
        if let Some(hud) = &self.window {
            hud.pump();
        }
        let Some(game) = game else {
            if let Some(hud) = &mut self.window {
                hud.hide();
            }
            return;
        };
        if self.retry_at.is_some_and(|retry| now < retry) {
            return;
        }
        let result = (|| {
            if self.window.is_none() {
                self.window = Some(Hud::new(layout)?);
            }
            self.window
                .as_mut()
                .unwrap()
                .update(game, scheme, expanded, now)
        })();
        match result {
            Ok(true) => {
                if self.retry_at.take().is_some() || self.last_attached != Some(game) {
                    self.last_attached = Some(game);
                    report("Control scheme HUD attached to the game window.".into());
                }
            }
            Ok(false) => {
                // Window replacement can leave an unusable HWND briefly. Keep
                // probing the focused client without repeatedly recreating it.
            }
            Err(error) => {
                self.window.take();
                if self.retry_at.is_none() {
                    report(format!("Retrying control scheme HUD attachment: {error}"));
                }
                self.retry_at = Some(now + Duration::from_secs(1));
            }
        }
    }
}

const BACKING: u32 = 2;
const PANEL_WIDTH: u32 = 368;
const PANEL_HEIGHT: u32 = 149;
const SELECTOR_HEIGHT: u32 = 90;
const COMPACT_WIDTH: u32 = 112;
const COMPACT_HEIGHT: u32 = 44;

fn compact_sheet() -> &'static RgbaImage {
    static ART: OnceLock<RgbaImage> = OnceLock::new();
    ART.get_or_init(|| {
        image::load_from_memory(include_bytes!("../../data/scheme-hud.png"))
            .expect("bundled scheme icons")
            .into_rgba8()
    })
}

fn expanded_frame(layout: &Layout, scheme: Scheme) -> RgbaImage {
    static BASE: OnceLock<RgbaImage> = OnceLock::new();
    static KEYS: OnceLock<image::GrayImage> = OnceLock::new();
    let panel = BASE.get_or_init(|| {
        image::load_from_memory(include_bytes!("../../data/scheme-hints.png"))
            .expect("bundled scheme panel")
            .into_rgba8()
    });
    let masks = KEYS.get_or_init(|| {
        image::load_from_memory(include_bytes!("../../data/scheme-key-masks.png"))
            .expect("bundled scheme key masks")
            .into_luma8()
    });
    let row = u32::from(scheme == Scheme::Driving);
    let hints = layout.keyboard_prompts;
    let height = if hints { PANEL_HEIGHT } else { SELECTOR_HEIGHT };
    let mut frame = image::imageops::crop_imm(
        panel,
        u32::from(hints) * PANEL_WIDTH * BACKING,
        row * PANEL_HEIGHT * BACKING,
        PANEL_WIDTH * BACKING,
        height * BACKING,
    )
    .to_image();

    // Shell outlines and surfaces are shared. Only the ink varies per binding.
    let mut key = |vk: u8, style: u32, left: u32, top: u32, palette: [[u8; 3]; 3]| {
        let vk = u32::from(vk);
        let (cw, ch) = (60 * BACKING, 24 * BACKING);
        let (x, y) = ((vk % 16) * cw, (u32::from(style == 3) * 16 + vk / 16) * ch);
        let shell_x = style * 2 * cw;
        for dy in 0..ch {
            for dx in 0..cw {
                let alpha = masks.get_pixel(shell_x + dx, 32 * ch + dy)[0];
                if alpha == 0 {
                    continue;
                }
                let fill = masks.get_pixel(shell_x + cw + dx, 32 * ch + dy)[0].min(alpha);
                let glyph = masks.get_pixel(x + dx, y + dy)[0].min(fill);
                let weights = [alpha - fill, fill - glyph, glyph];
                let rgb: [u8; 3] = std::array::from_fn(|ch| {
                    let sum: u32 = weights
                        .iter()
                        .zip(palette)
                        .map(|(w, col)| u32::from(*w) * u32::from(col[ch]))
                        .sum();
                    ((sum + u32::from(alpha) / 2) / u32::from(alpha)) as u8
                });
                frame
                    .get_pixel_mut(left * BACKING + dx, top * BACKING + dy)
                    .blend(&Rgba([rgb[0], rgb[1], rgb[2], alpha]));
            }
        }
    };
    let nav = [[78, 79, 102], [40, 43, 60], [232, 234, 244]];
    key(layout.scheme_prev_key, 3, 230, 10, nav);
    key(layout.scheme_next_key, 3, 307, 10, nav);
    if hints {
        let colors = layout.prompt_colors;
        let ink = if scheme == Scheme::Walking {
            colors.walking
        } else {
            colors.driving
        };
        let style = match layout.prompt_style {
            PromptStyle::Classic => 0,
            PromptStyle::Marina => 1,
            PromptStyle::Boulevard => 2,
        };
        let palette = [colors.outline(), colors.background, ink];
        for (i, control) in [6, 7, 3].into_iter().enumerate() {
            key(
                layout.key_for(scheme, control),
                style,
                38 + 116 * i as u32,
                94,
                palette,
            );
        }
    }
    frame
}

impl Hud {
    pub fn new(layout: &Layout) -> io::Result<Self> {
        let class: Vec<_> = "STATIC\0".encode_utf16().collect();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        if hwnd.is_null() {
            Err(io::Error::last_os_error())
        } else {
            let selector =
                [Scheme::Walking, Scheme::Driving].map(|scheme| expanded_frame(layout, scheme));
            Ok(Self {
                hwnd,
                last: None,
                next_front_check: Instant::now(),
                selector,
            })
        }
    }
    pub fn hide(&mut self) {
        if self.last.take().is_some() {
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
    fn update(
        &mut self,
        game: HWND,
        scheme: Scheme,
        expanded: bool,
        now: Instant,
    ) -> io::Result<bool> {
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        let mut origin = POINT { x: 0, y: 0 };
        if unsafe {
            GetClientRect(game, &mut rc) == 0
                || ClientToScreen(game, &mut origin) == 0
                || IsIconic(game) != 0
        } {
            self.hide();
            return Ok(false);
        }
        let h = rc.bottom - rc.top;
        let w = rc.right - rc.left;
        if h < 100 || w < 160 {
            self.hide();
            return Ok(false);
        }
        let pixels = (h as f32 / 960.).clamp(0.75, 2.75);
        let selector = expanded.then(|| &self.selector[usize::from(scheme == Scheme::Driving)]);
        let image = if let Some(frame) = selector {
            (frame.width() / BACKING, frame.height() / BACKING)
        } else {
            (COMPACT_WIDTH, COMPACT_HEIGHT)
        };
        let ow = ((image.0 as f32 * pixels).round() as i32).min(w);
        let oh = (image.1 as f32 * ow as f32 / image.0 as f32).round() as i32;
        let x = origin.x + (w - ow) / 2;
        let y = origin.y + (h / 65).max(6);
        let state = Placement {
            game,
            x,
            y,
            width: ow,
            expanded,
            scheme,
        };
        if self.last == Some(state) {
            if now < self.next_front_check {
                return Ok(true);
            }
            self.next_front_check = now + Duration::from_millis(500);
            if unsafe { IsWindowVisible(self.hwnd) } != 0 && above_game(self.hwnd, game) {
                return Ok(true);
            }
        }
        if !self.last.is_some_and(|old| old.same_artwork(state)) {
            let filter = image::imageops::FilterType::Lanczos3;
            let resized = if let Some(frame) = selector {
                image::imageops::resize(frame, ow as u32, oh as u32, filter)
            } else {
                let frame = image::imageops::crop_imm(
                    compact_sheet(),
                    0,
                    u32::from(scheme == Scheme::Driving) * COMPACT_HEIGHT * BACKING,
                    COMPACT_WIDTH * BACKING,
                    COMPACT_HEIGHT * BACKING,
                );
                image::imageops::resize(&*frame, ow as u32, oh as u32, filter)
            };
            self.paint(x, y, ow, oh, &resized)?;
        }
        if unsafe {
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                ow,
                oh,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        self.last = Some(state);
        self.next_front_check = now + Duration::from_millis(500);
        Ok(true)
    }
    fn paint(&self, x: i32, y: i32, w: i32, h: i32, rgba: &[u8]) -> io::Result<()> {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                let e = io::Error::last_os_error();
                DeleteDC(dc);
                return Err(e);
            }
            let dest = std::slice::from_raw_parts_mut(bits.cast::<u8>(), rgba.len());
            for (d, p) in dest.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
                for (i, j) in [(0, 2), (1, 1), (2, 0)] {
                    d[i] = ((u16::from(p[j]) * u16::from(p[3]) + 127) / 255) as u8;
                }
                d[3] = p[3];
            }
            let old = SelectObject(dc, bitmap);
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as _,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as _,
            };
            let ok = UpdateLayeredWindow(
                self.hwnd,
                null_mut(),
                &POINT { x, y },
                &SIZE { cx: w, cy: h },
                dc,
                &POINT { x: 0, y: 0 },
                0,
                &blend,
                ULW_ALPHA,
            );
            let e = io::Error::last_os_error();
            SelectObject(dc, old);
            DeleteObject(bitmap);
            DeleteDC(dc);
            if ok == 0 {
                return Err(e);
            }
        }
        Ok(())
    }
    pub fn pump(&self) {
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, self.hwnd, 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
        }
    }
}
impl Drop for Hud {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a Windows desktop for off-screen layered windows"]
fn reattaches_after_window_replacement_z_order_changes_and_transient_failure() {
    struct Host(HWND);
    impl Host {
        fn new() -> Self {
            let class: Vec<_> = "STATIC\0".encode_utf16().collect();
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    class.as_ptr(),
                    null(),
                    WS_POPUP | WS_VISIBLE,
                    -30000,
                    -30000,
                    640,
                    480,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null(),
                )
            };
            assert!(!hwnd.is_null());
            Self(hwnd)
        }
    }
    impl Drop for Host {
        fn drop(&mut self) {
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }
    let first = Host::new();
    let replacement = Host::new();
    let settings = Layout::default();
    let mut session = SessionHud::default();
    let mut reports = Vec::new();
    let now = Instant::now();
    let tick = |s: &mut SessionHud, game, expanded, t, reports: &mut Vec<String>| {
        s.tick(
            game,
            &settings,
            Scheme::Walking,
            expanded,
            now + Duration::from_millis(t),
            |message| reports.push(message),
        );
    };
    tick(&mut session, Some(first.0), false, 0, &mut reports);
    assert_eq!(session.last_attached, Some(first.0), "{reports:?}");
    let hud = session.window.as_ref().unwrap().hwnd;
    tick(&mut session, Some(replacement.0), false, 10, &mut reports);
    assert_eq!(session.last_attached, Some(replacement.0));
    unsafe {
        SetWindowPos(
            replacement.0,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
        );
        assert!(!above_game(hud, replacement.0));
    }
    tick(&mut session, Some(replacement.0), false, 600, &mut reports);
    assert!(above_game(hud, replacement.0));
    tick(&mut session, None, false, 700, &mut reports);
    assert_eq!(unsafe { IsWindowVisible(hud) }, 0);
    tick(&mut session, Some(replacement.0), false, 800, &mut reports);
    assert_ne!(unsafe { IsWindowVisible(hud) }, 0);
    // Setting a uniform layered alpha makes the existing UpdateLayeredWindow
    // surface unusable, forcing the real Windows repaint failure path.
    assert_ne!(
        unsafe { SetLayeredWindowAttributes(hud, 0, 255, LWA_ALPHA) },
        0
    );
    tick(&mut session, Some(replacement.0), true, 900, &mut reports);
    assert!(session.window.is_none());
    tick(&mut session, Some(replacement.0), true, 1000, &mut reports);
    assert!(session.window.is_none());
    tick(&mut session, Some(replacement.0), true, 2000, &mut reports);
    assert!(
        session.window.is_some() && session.retry_at.is_none(),
        "{reports:?}"
    );
    assert_eq!(reports.len(), 4, "{reports:?}");
}

#[cfg(test)]
#[test]
fn live_scheme_panel_uses_the_session_bindings_and_palette() {
    use super::Mode;
    let mut layout = Layout {
        mode: Mode::Universal,
        ..Default::default()
    };
    let before = expanded_frame(&layout, Scheme::Driving);
    let walk = expanded_frame(&layout, Scheme::Walking);
    layout.driving_bindings.insert("RT".into(), b'G');
    let after = expanded_frame(&layout, Scheme::Driving);
    assert_eq!(expanded_frame(&layout, Scheme::Walking), walk);
    let mut changed = 0;
    for (x, y, color) in before.enumerate_pixels() {
        if after.get_pixel(x, y) != color {
            assert!(
                (154 * BACKING..214 * BACKING).contains(&x)
                    && (94 * BACKING..118 * BACKING).contains(&y)
            );
            changed += 1;
        }
    }
    assert!(
        changed > 10,
        "the remapped accelerator should draw a different key"
    );
    layout.prompt_style = PromptStyle::Marina;
    layout.prompt_colors = layout.prompt_style.palette();
    let drive = expanded_frame(&layout, Scheme::Driving);
    assert_ne!(after, drive);
    assert!(drive
        .pixels()
        .any(|p| p.0[..3] == layout.prompt_colors.driving));
    let mut original = Layout {
        mode: Mode::Universal,
        ..Default::default()
    };
    if let Some(path) = std::env::var_os("PALMVI_SCHEME_HUD_PREVIEW") {
        // Raw sprites from the production compositor, arranged for the review sheet.
        let mut preview = RgbaImage::new(
            2 * PANEL_WIDTH * BACKING,
            (COMPACT_HEIGHT + PANEL_HEIGHT) * BACKING,
        );
        for (i, scheme) in [Scheme::Walking, Scheme::Driving].into_iter().enumerate() {
            let row = i as u32 * COMPACT_HEIGHT * BACKING;
            let compact = image::imageops::crop_imm(
                compact_sheet(),
                0,
                row,
                COMPACT_WIDTH * BACKING,
                COMPACT_HEIGHT * BACKING,
            );
            let x = i as u32 * PANEL_WIDTH * BACKING;
            image::imageops::overlay(
                &mut preview,
                &*compact,
                (x + (PANEL_WIDTH - COMPACT_WIDTH) * BACKING / 2).into(),
                0,
            );
            image::imageops::overlay(
                &mut preview,
                &expanded_frame(&original, scheme),
                x.into(),
                (COMPACT_HEIGHT * BACKING).into(),
            );
        }
        preview.save(path).unwrap();
    }
    original.keyboard_prompts = false;
    let selector = expanded_frame(&original, Scheme::Walking);
    assert_eq!(
        selector.dimensions(),
        (PANEL_WIDTH * BACKING, SELECTOR_HEIGHT * BACKING)
    );
    original.scheme_prev_key = b'G';
    original.scheme_next_key = b'H';
    let rebound = expanded_frame(&original, Scheme::Walking);
    for (anchor, width) in [(230, 60), (307, 60)] {
        let area = |im: &RgbaImage| {
            image::imageops::crop_imm(
                im,
                anchor * BACKING,
                10 * BACKING,
                width * BACKING,
                24 * BACKING,
            )
            .to_image()
        };
        assert_ne!(area(&selector), area(&rebound));
    }
    assert_eq!(
        compact_sheet().dimensions(),
        (COMPACT_WIDTH * BACKING, 2 * COMPACT_HEIGHT * BACKING)
    );
}
