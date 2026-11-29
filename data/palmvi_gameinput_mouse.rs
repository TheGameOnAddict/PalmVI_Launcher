// PalmVI's cooperative mouse-device comparison. The launcher owns the writer.
#[cfg(windows)]
mod palmvi_mouse_trial {
    use std::{ffi::c_void, sync::{Mutex, OnceLock, atomic::{AtomicU32, Ordering::SeqCst}},
              time::{Duration, Instant}};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
        fn MapViewOfFile(handle: *mut c_void, access: u32, high: u32, low: u32, size: usize) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn GetTickCount() -> u32;
    }

    fn name() -> Option<&'static [u16]> {
        static NAME: OnceLock<Option<Vec<u16>>> = OnceLock::new();
        NAME.get_or_init(|| {
            let token = std::env::var("PALMVI_GAMEINPUT_MOUSE_TRIAL_V1").ok()?;
            if token.len() != 32 || !token.bytes().all(|c| c.is_ascii_hexdigit()) { return None; }
            Some(format!("Local\\PalmVI-camera-action-{token}-{}\0", std::process::id()).encode_utf16().collect())
        }).as_deref()
    }

    #[derive(Default)]
    struct Reader {
        view: usize, retry: Option<Instant>, last: Option<[u32; 8]>,
        fraction: [f64; 2], active: bool, origin: [i64; 2],
        updates: u64, reads: u64, changed_read: bool, last_report: Option<Instant>,
        offered: std::collections::VecDeque<[i64; 2]>,
    }
    static STATE: OnceLock<Mutex<Reader>> = OnceLock::new();
    fn state() -> std::sync::MutexGuard<'static, Reader> {
        STATE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
    }
    impl Reader {
        fn snapshot(&mut self, name: &[u16], now: Instant) -> Option<[u32; 8]> {
            if self.view == 0 {
                if self.retry.is_some_and(|next| now < next) { return None; }
                self.retry = Some(now + Duration::from_millis(100));
                unsafe {
                    let file = OpenFileMappingW(4, 0, name.as_ptr());
                    if file.is_null() { return None; }
                    self.view = MapViewOfFile(file, 4, 0, 0, 32) as usize;
                    CloseHandle(file);
                }
                if self.view == 0 { return None; }
            }
            let words = unsafe { &*(self.view as *const [AtomicU32; 8]) };
            for _ in 0..3 {
                let s: [u32; 8] = std::array::from_fn(|i| words[i].load(SeqCst));
                if s[0] & 1 == 0 && s[0] == words[0].load(SeqCst) { return Some(s); }
            }
            None
        }
        fn summary(&self) {
            eprintln!("PalmVI GameInput mouse: moving samples offered={} GetMouseState reads={} changed position read={}",
                      self.updates, self.reads, self.changed_read);
        }
        fn sample(&mut self, s: [u32; 8], tick: u32, now: Instant, position: [i64; 2], menu: bool) -> (i64, i64) {
            let previous = self.last.replace(s);
            let active = s[7] == 0x103 && s[3] != 0 && !menu && tick.wrapping_sub(s[1]) < 250;
            if !active || !self.active || previous.is_none_or(|p| p[2] != s[2] || tick.wrapping_sub(p[1]) >= 250) {
                if self.active { self.summary(); }
                if active {
                    self.origin = position; self.updates = 0; self.reads = 0; self.changed_read = false;
                    self.offered.clear();
                    self.last_report = Some(now);
                    eprintln!("PalmVI GameInput mouse: native trial active; right stick centered.");
                }
                self.active = active;
                self.fraction = [0.; 2];
                return (0, 0);
            }
            let previous = previous.unwrap();
            let gain = f32::from_bits(s[6]);
            if !gain.is_finite() || gain <= 0.0 { return (0, 0); }
            let delta: [i64; 2] = std::array::from_fn(|i| {
                let raw = s[4+i].wrapping_sub(previous[4+i]) as i32;
                let scaled = f64::from(raw) * f64::from(gain) + self.fraction[i];
                self.fraction[i] = scaled.fract();
                scaled.trunc() as i64
            });
            if delta != [0,0] {
                self.updates += 1;
                if !self.changed_read {
                    if self.offered.len() == 64 { self.offered.pop_front(); }
                    self.offered.push_back([position[0] + delta[0], position[1] + delta[1]]);
                }
            }
            if self.updates > 0 && self.last_report.is_some_and(|t| now.duration_since(t).as_secs() >= 5) {
                self.summary(); self.last_report = Some(now);
            }
            (delta[0],delta[1])
        }
    }
    pub(super) fn delta(position: [i64; 2], menu: bool) -> Option<(i64,i64)> {
        let name = name()?;
        static START: std::sync::Once = std::sync::Once::new();
        START.call_once(|| eprintln!("PalmVI GameInput mouse: offering connected mouse from startup."));
        let now = Instant::now();
        let mut reader = state();
        // Keep the device connected during startup and between capture modes.
        Some(match reader.snapshot(name, now) {
            Some(s) => reader.sample(s, unsafe { GetTickCount() }, now, position, menu),
            None => (0,0),
        })
    }
    pub(super) fn consumed(position: [i64;2]) {
        if name().is_none() { return; }
        let mut r = state();
        if r.active {
            r.reads += 1;
            if !r.changed_read && position != r.origin && r.offered.contains(&position) {
                r.changed_read = true;
                eprintln!("PalmVI GameInput mouse: title read a changed mouse position via GetMouseState.");
            }
        }
    }
    pub(super) fn active() -> bool { name().is_some() && state().active }
    pub(super) fn enabled() -> bool { name().is_some() }

    #[allow(dead_code)]
    pub(super) fn pointer_buttons(receives_input: bool, down: impl Fn(i32) -> bool) -> u32 {
        if !receives_input { return 0; }
        [0x01, 0x02, 0x04, 0x05, 0x06].into_iter().enumerate()
            .fold(0, |bits, (i, key)| bits | ((down(key) as u32) << i))
    }

    // The caller supplies its marker only for hosts where all pad paths can
    // be suppressed. Capture this choice before the first enumeration.
    #[allow(dead_code)]
    pub(super) fn mouse_only_startup(marker: &str) -> bool {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        *ENABLED.get_or_init(|| {
            let selected = enabled() && std::env::var(marker).ok().is_some_and(|value|
                Some(value) == std::env::var("PALMVI_GAMEINPUT_MOUSE_TRIAL_V1").ok());
            if selected { eprintln!("PalmVI GameInput mouse: keyboard and mouse only from startup; all gamepad slots disconnected for this session."); }
            selected
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn native_mouse_buttons_match_the_host_mask_while_focused() {
            assert_eq!(pointer_buttons(true, |key| matches!(key, 1 | 2 | 6)), 0b10011);
            assert_eq!(pointer_buttons(false, |_| panic!("unfocused mouse polled")), 0);
        }
        #[test]
        fn cumulative_counts_preserve_fraction_and_reset_after_recapture() {
            let mut r = Reader::default();
            let now = Instant::now();
            let mut s = [0, 10, 2, 1, u32::MAX, 10, 0.5f32.to_bits(), 0x103];
            assert_eq!(r.sample(s, 10, now, [0,0], false), (0,0));
            s[4] = 0; s[5] -= 3;
            assert_eq!(r.sample(s, 10, now, [0,0], false), (0,-1));
            s[4] = 1; s[5] -= 1;
            assert_eq!(r.sample(s, 10, now, [0,-1], false), (1,-1));
            s[7] = 0x102; s[4] += 400;
            assert_eq!(r.sample(s, 10, now, [1,-2], false), (0,0));
            s[7] = 0x103; s[2] += 1;
            assert_eq!(r.sample(s, 10, now, [1,-2], false), (0,0));
            s[4] += 100;
            assert_eq!(r.sample(s, 310, now, [1,-2], false), (0,0));
            assert!(!r.active);
        }
    }
}
