#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reading {
    pub base: f64,
    pub displayed: Option<f64>,
    pub draws: u32,
}

pub fn parse(title: &str) -> Option<Reading> {
    let (_, metrics) = title.rsplit_once(" | ")?;
    let (prefix, rest) = metrics.split_once(" fps ")?;
    let number = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.);
    let base = number(prefix.split_whitespace().last()?)?;
    let (displayed, rest) = if let Some(fg) = rest.strip_prefix("(frame gen ") {
        let (displayed, tail) = fg.split_once(" fps) ")?;
        (Some(number(displayed)?), tail)
    } else {
        (None, rest)
    };
    let (ms, draws) = rest.split_once(" ms/frame ")?;
    number(ms)?;
    let draws = draws.trim().strip_suffix(" draws/frame")?.parse().ok()?;
    Some(Reading {
        base,
        displayed,
        draws,
    })
}

#[cfg(windows)]
pub fn process_tree(root: u32) -> Vec<u32> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::*,
    };
    let mut family = vec![crate::nvidia_restart::active_player(root)];
    let mut links = Vec::new();
    // The snapshot is owned by this call; PROCESSENTRY32W requires dwSize before the first read.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return family;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of_val(&entry) as u32;
        let mut ok = Process32FirstW(snap, &mut entry);
        while ok != 0 {
            links.push((entry.th32ParentProcessID, entry.th32ProcessID));
            ok = Process32NextW(snap, &mut entry);
        }
        CloseHandle(snap);
    }
    let mut pos = 0;
    while pos < family.len() {
        for &(parent, child) in &links {
            if parent == family[pos] && !family.contains(&child) {
                family.push(child);
            }
        }
        pos += 1;
    }
    family
}

#[cfg(windows)]
fn read(pids: &[u32]) -> Option<Reading> {
    use windows_sys::Win32::{Foundation::*, UI::WindowsAndMessaging::*};
    struct Search<'a> {
        ids: &'a [u32],
        found: Option<Reading>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, raw: LPARAM) -> BOOL {
        let search = unsafe { &mut *(raw as *mut Search) };
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if search.ids.contains(&pid) && unsafe { IsWindowVisible(hwnd) } != 0 {
            let mut text = [0u16; 1024];
            let len = unsafe { GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) };
            if len > 0 {
                search.found = parse(&String::from_utf16_lossy(&text[..len as usize]));
                if search.found.is_some() {
                    return 0;
                }
            }
        }
        1
    }
    let mut search = Search {
        ids: pids,
        found: None,
    };
    // Only the owner PID is queried for unrelated windows. No caption is stored.
    unsafe {
        EnumWindows(Some(visit), &mut search as *mut Search as LPARAM);
    }
    search.found
}

pub struct Worker {
    stop: std::sync::mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Worker {
    pub fn spawn(run: impl FnOnce(std::sync::mpsc::Receiver<()>) + Send + 'static) -> Self {
        let (stop, rx) = std::sync::mpsc::channel();
        Self {
            stop,
            thread: Some(std::thread::spawn(move || run(rx))),
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(windows)]
pub fn watch(pid: u32, session: std::sync::Arc<crate::play_stats::Session>) -> Worker {
    Worker::spawn(move |stop| {
        let mut previous = None;
        while stop
            .recv_timeout(std::time::Duration::from_secs(1))
            .is_err_and(|e| e == std::sync::mpsc::RecvTimeoutError::Timeout)
        {
            let next = read(&process_tree(pid));
            session.observe_window(next, next != previous);
            previous = next;
        }
    })
}

#[test]
fn caption_separates_generated_frames_and_ignores_unrelated_windows() {
    let r =
        parse("Example | VIctory-NVIDIA 32 fps (frame gen 96 fps) 31.3 ms/frame 101 draws/frame")
            .unwrap();
    assert_eq!((r.base, r.displayed, r.draws), (32., Some(96.), 101));
    assert_eq!(
        parse("Example | VIctory 60 fps 16.7 ms/frame 100 draws/frame")
            .unwrap()
            .displayed,
        None
    );
    assert!(parse("Example | 30 fps (frame gen NaN fps) 33 ms/frame 800 draws/frame").is_none());
}

#[cfg(windows)]
#[test]
#[ignore = "requires a Windows desktop for an off-screen test window"]
fn reads_only_the_owned_test_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let class: Vec<_> = "STATIC\0".encode_utf16().collect();
    let caption: Vec<_> =
        "Test window | VIctory 28 fps (frame gen 84 fps) 35.7 ms/frame 101 draws/frame\0"
            .encode_utf16()
            .collect();
    // A stock window class, off screen, without activation or input capture.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            caption.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            -30000,
            -30000,
            8,
            8,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert!(!hwnd.is_null());
    let measured = read(&process_tree(std::process::id()));
    let unrelated = read(&[]);
    unsafe {
        DestroyWindow(hwnd);
    }
    assert_eq!(
        measured,
        Some(Reading {
            base: 28.,
            displayed: Some(84.),
            draws: 101
        })
    );
    assert_eq!(unrelated, None);
}
