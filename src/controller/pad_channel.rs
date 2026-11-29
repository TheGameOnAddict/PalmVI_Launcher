use ring::rand::{SecureRandom, SystemRandom};
use std::{
    ptr::null,
    sync::atomic::{AtomicU32, Ordering::SeqCst},
};
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct PadReport {
    pub(super) buttons: u16,
    pub(super) left_trigger: u8,
    pub(super) right_trigger: u8,
    pub(super) thumb_lx: i16,
    pub(super) thumb_ly: i16,
    pub(super) thumb_rx: i16,
    pub(super) thumb_ry: i16,
}

use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, INVALID_HANDLE_VALUE},
    System::{Memory::*, SystemInformation::GetTickCount},
};

pub(crate) struct Channel {
    pub(super) name: String,
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}
// Ownership moves to one input worker; the player has a read-only view.
unsafe impl Send for Channel {}

impl Channel {
    pub(super) fn create() -> Result<Self, String> {
        let mut random = [0; 16];
        SystemRandom::new()
            .fill(&mut random)
            .map_err(|_| "Could not create a private input channel".to_string())?;
        let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("Local\\PalmVI-pad-{token}");
        let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let handle = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                null(),
                PAGE_READWRITE,
                0,
                40,
                wide.as_ptr(),
            );
            if handle.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                return Err("Input channel already exists.".into());
            }
            let view = MapViewOfFile(handle, FILE_MAP_WRITE, 0, 0, 40);
            if view.Value.is_null() {
                let error = std::io::Error::last_os_error();
                CloseHandle(handle);
                return Err(error.to_string());
            }
            Ok(Self { name, handle, view })
        }
    }
    pub(super) fn update(&self, pad: &PadReport, motion: Option<([i32; 2], &super::Layout)>) {
        let words = unsafe { &*self.view.Value.cast::<[AtomicU32; 10]>() };
        let axes = |x: i16, y: i16| u32::from(x as u16) | (u32::from(y as u16) << 16);
        words[0].fetch_add(1, SeqCst);
        words[1].store(unsafe { GetTickCount() }, SeqCst);
        words[2].store(
            u32::from(pad.buttons)
                | (u32::from(pad.left_trigger) << 16)
                | (u32::from(pad.right_trigger) << 24),
            SeqCst,
        );
        words[3].store(axes(pad.thumb_lx, pad.thumb_ly), SeqCst);
        words[4].store(axes(pad.thumb_rx, pad.thumb_ry), SeqCst);
        if let Some(([x, y], layout)) = motion {
            words[5].fetch_add(x as u32, SeqCst);
            words[6].fetch_add(
                if layout.invert_y {
                    y
                } else {
                    y.saturating_neg()
                } as u32,
                SeqCst,
            );
            words[7].store(layout.stick_gain().to_bits(), SeqCst);
            // The V1 player reads this field as a stick floor. Keep fine motion proportional.
            words[8].store(0, SeqCst);
        } else {
            words[7].store(0, SeqCst);
            words[9].fetch_add(1, SeqCst);
        }
        words[0].fetch_add(1, SeqCst);
    }
}
impl Drop for Channel {
    fn drop(&mut self) {
        self.update(&PadReport::default(), None);
        unsafe {
            UnmapViewOfFile(self.view);
            CloseHandle(self.handle);
        }
    }
}
