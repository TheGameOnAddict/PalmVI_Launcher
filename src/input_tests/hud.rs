use image::RgbImage;
use std::{mem, ptr, slice};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{GetClientRect, GetForegroundWindow, IsIconic},
};

const WIDTH: i32 = 640;
const HEIGHT: i32 = 180;

/// Sample only the lower corners of the focused player's client area. Some
/// GPU presentation modes provide a black surface to GDI.
pub(super) fn corners(hwnd: HWND) -> Result<RgbImage, String> {
    unsafe {
        let mut rc: RECT = mem::zeroed();
        if GetForegroundWindow() != hwnd
            || IsIconic(hwnd) != 0
            || GetClientRect(hwnd, &mut rc) == 0
            || rc.right < 32
            || rc.bottom < 32
        {
            return Err("the player window is no longer visible or focused".into());
        }
        let window = GetDC(hwnd);
        if window.is_null() {
            return Err("could not open the game surface".into());
        }
        let result = copy_corners(window, rc.right, rc.bottom);
        ReleaseDC(hwnd, window);
        if GetForegroundWindow() != hwnd {
            return Err("the focused window changed during capture".into());
        }
        result
    }
}

unsafe fn copy_corners(window: HDC, width: i32, height: i32) -> Result<RgbImage, String> {
    unsafe {
        let dest = CreateCompatibleDC(window);
        if dest.is_null() {
            return Err("could not prepare the HUD sample".into());
        }
        let mut info: BITMAPINFO = mem::zeroed();
        info.bmiHeader.biSize = mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = WIDTH;
        info.bmiHeader.biHeight = -HEIGHT;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits = ptr::null_mut();
        let bitmap = CreateDIBSection(dest, &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        let mut image = None;
        if !bitmap.is_null() && !bits.is_null() {
            let previous = SelectObject(dest, bitmap);
            if !previous.is_null() && previous as isize != -1 {
                SetStretchBltMode(dest, COLORONCOLOR);
                let (w, h) = (width / 3, height / 3);
                let filled = [0, width - w].into_iter().enumerate().all(|(index, x)| {
                    StretchBlt(
                        dest,
                        index as i32 * WIDTH / 2,
                        0,
                        WIDTH / 2,
                        HEIGHT,
                        window,
                        x,
                        height - h,
                        w,
                        h,
                        SRCCOPY,
                    ) != 0
                });
                if filled && GdiFlush() != 0 {
                    let pixels =
                        slice::from_raw_parts(bits.cast::<u8>(), (WIDTH * HEIGHT * 4) as usize);
                    let rgb: Vec<_> = pixels
                        .chunks_exact(4)
                        .flat_map(|px| [px[2], px[1], px[0]])
                        .collect();
                    if rgb.iter().any(|&level| level > 4) {
                        image = RgbImage::from_raw(WIDTH as u32, HEIGHT as u32, rgb);
                    }
                }
                SelectObject(dest, previous);
            }
        }
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        DeleteDC(dest);
        image.ok_or_else(|| "could not read the HUD corners. Try windowed mode; the observation was still recorded.".into())
    }
}

#[test]
fn output_contains_only_lower_left_and_lower_right_pixels() {
    // Use an offscreen memory bitmap to verify the same Windows blit as the
    // game-window path without reading the user's desktop.
    unsafe {
        let source = CreateCompatibleDC(ptr::null_mut());
        assert!(!source.is_null());
        let mut info: BITMAPINFO = mem::zeroed();
        info.bmiHeader.biSize = mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = 30;
        info.bmiHeader.biHeight = -30;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = ptr::null_mut();
        let bitmap = CreateDIBSection(source, &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        assert!(!bitmap.is_null());
        let previous = SelectObject(source, bitmap);
        let pixels = slice::from_raw_parts_mut(bits.cast::<u32>(), 900);
        for (i, color) in pixels.iter_mut().enumerate() {
            *color = match (i % 30, i / 30) {
                (0..=9, 20..=29) => 0xff0000,
                (20..=29, 20..=29) => 0x0000ff,
                _ => 0x00ff00,
            };
        }
        let image = copy_corners(source, 30, 30);
        SelectObject(source, previous);
        DeleteObject(bitmap);
        DeleteDC(source);
        let image = image.unwrap();
        assert_eq!(image.dimensions(), (640, 180));
        assert!(image
            .enumerate_pixels()
            .all(|(x, _, p)| p.0 == if x < 320 { [255, 0, 0] } else { [0, 0, 255] }));
    }
}
