// SPDX-License-Identifier: GPL-3.0-or-later
// PalmVI's optional GameInput transport. Compiled inside the host pad reader.
mod palmvi_pad {
    // PALMVI_SHARED_MOUSE_CURVE
    use std::{ffi::c_void, sync::{OnceLock, atomic::{AtomicU32, Ordering::SeqCst}}};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
        fn MapViewOfFile(handle: *mut c_void, access: u32, high: u32, low: u32, bytes: usize) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn GetTickCount() -> u32;
    }
    #[derive(Default)]
    struct Camera {
        last: Option<std::time::Instant>, counts: [u32; 2], epoch: u32, speed: [MouseAxis; 2],
    }
    impl Camera {
        fn axes(&mut self, counts: [u32;2], epoch: u32, gain: f32) -> [i16;2] {
            let now = std::time::Instant::now();
            let dt = self.last.map_or(1.0, |t| now.duration_since(t).as_secs_f32());
            if self.epoch != epoch || dt > 0.25 || gain == 0.0 {
                self.speed = [MouseAxis::default();2];
                self.epoch = epoch;
                self.counts = counts;
                self.last = Some(now);
            } else if dt >= 0.002 {
                for i in 0..2 {
                    let delta = counts[i].wrapping_sub(self.counts[i]) as i32;
                    self.speed[i].sample_for_mode(delta,dt,gain,player_classic_mouse());
                }
            }
            if dt >= 0.002 || gain == 0.0 {
                self.last = Some(now);
                self.counts = counts;
            }
            mouse_stick(self.speed, player_slow_look_assist()).map(|v| (v.clamp(-1.,1.)*32767.).round() as i16)
        }
    }
    pub(super) fn read() -> Option<[u32; 3]> {
        // The process owns this read-only view until exit. The writer owns the handle.
        static VIEW: OnceLock<Option<usize>> = OnceLock::new();
        let address = (*VIEW.get_or_init(|| {
            let name = std::env::var("PALMVI_GAMEINPUT_V1").ok()?;
            let suffix = name.strip_prefix("Local\\PalmVI-pad-")?;
            if suffix.len() != 32 || !suffix.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
            let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
            unsafe {
                let handle = OpenFileMappingW(4, 0, name.as_ptr());
                if handle.is_null() { return None; }
                let view = MapViewOfFile(handle, 4, 0, 0, 40);
                CloseHandle(handle);
                (!view.is_null()).then_some(view as usize)
            }
        }))?;
        let words = unsafe { &*(address as *const [AtomicU32; 10]) };
        static CAMERA: OnceLock<std::sync::Mutex<Camera>> = OnceLock::new();
        let mut camera = CAMERA.get_or_init(Default::default).lock().unwrap_or_else(|e|e.into_inner());
        for _ in 0..3 {
            let first = words[0].load(SeqCst);
            if first & 1 != 0 { continue; }
            let tick = words[1].load(SeqCst);
            let mut data = [words[2].load(SeqCst), words[3].load(SeqCst), words[4].load(SeqCst)];
            let counts = [words[5].load(SeqCst), words[6].load(SeqCst)];
            let gain = f32::from_bits(words[7].load(SeqCst));
            let epoch = words[9].load(SeqCst);
            if first == words[0].load(SeqCst) {
                if unsafe {GetTickCount()}.wrapping_sub(tick) >= 250 || gain == 0.0 {
                    *camera = Camera::default();
                    return Some([0;3]);
                }
                let [x,y] = camera.axes(counts, epoch, gain);
                let rx = (data[2] as i16).saturating_add(x);
                let ry = ((data[2] >> 16) as i16).saturating_add(y);
                data[2] = u32::from(rx as u16) | (u32::from(ry as u16)<<16);
                return Some(data);
            }
        }
        Some([0; 3])
    }
}
if slot == 0 {
    if let Some([b, l, r]) = palmvi_pad::read() {
        return Some(convert(&XINPUT_GAMEPAD {
            wButtons: b as u16, bLeftTrigger: (b >> 16) as u8, bRightTrigger: (b >> 24) as u8,
            sThumbLX: l as i16, sThumbLY: (l >> 16) as i16, sThumbRX: r as i16, sThumbRY: (r >> 16) as i16,
        }));
    }
}
