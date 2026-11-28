//! Follow native NVIDIA Play's own first-run and F1 restarts. The original
//! player starts PowerShell, exits, and that shell starts the same executable
//! three seconds later with the fork's settings. Never start a second copy.
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::ExitStatusExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{Diagnostics::ToolHelp::*, Threading::*},
};

static RESTARTED: LazyLock<Mutex<HashMap<u32, u32>>> = LazyLock::new(Default::default);
pub(super) fn active_player(root: u32) -> u32 {
    RESTARTED
        .lock()
        .unwrap()
        .get(&root)
        .copied()
        .unwrap_or(root)
}
struct Tracking(u32);
impl Drop for Tracking {
    fn drop(&mut self) {
        RESTARTED.lock().unwrap().remove(&self.0);
    }
}
pub(super) enum Event {
    Waiting,
    Started(u32),
    Line(String),
}
const POLL: Duration = Duration::from_millis(100);

fn children(pid: u32) -> io::Result<Vec<(u32, String)>> {
    let mut result = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let snap = OwnedHandle::from_raw_handle(snap);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of_val(&entry) as u32;
        let mut more = Process32FirstW(snap.as_raw_handle(), &mut entry);
        while more != 0 {
            if entry.th32ParentProcessID == pid {
                let n = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                result.push((
                    entry.th32ProcessID,
                    String::from_utf16_lossy(&entry.szExeFile[..n]),
                ));
            }
            more = Process32NextW(snap.as_raw_handle(), &mut entry);
        }
    }
    Ok(result)
}

fn created(handle: HANDLE) -> io::Result<u64> {
    unsafe {
        let (mut start, mut end, mut kernel, mut user): (FILETIME, FILETIME, FILETIME, FILETIME) =
            std::mem::zeroed();
        if GetProcessTimes(handle, &mut start, &mut end, &mut kernel, &mut user) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime))
    }
}
fn image(handle: HANDLE) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut buf = vec![0u16; 32768];
    let mut n = buf.len() as u32;
    if unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut n) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(std::ffi::OsString::from_wide(&buf[..n as usize]).into())
}
struct Process {
    pid: u32,
    handle: OwnedHandle,
    born: u64,
}
impl Process {
    fn open(pid: u32, after: u64) -> Option<Self> {
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if handle.is_null() {
            return None;
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        let born = created(handle.as_raw_handle()).ok()?;
        (born >= after).then_some(Self { pid, handle, born })
    }
    fn status(&self, timeout: u32) -> io::Result<Option<ExitStatus>> {
        unsafe {
            match WaitForSingleObject(self.handle.as_raw_handle(), timeout) {
                WAIT_TIMEOUT => Ok(None),
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    if GetExitCodeProcess(self.handle.as_raw_handle(), &mut code) == 0 {
                        Err(io::Error::last_os_error())
                    } else {
                        Ok(Some(ExitStatus::from_raw(code)))
                    }
                }
                _ => Err(io::Error::last_os_error()),
            }
        }
    }
}
fn candidate(
    pid: u32,
    born: u64,
    path: &Path,
    shell: bool,
) -> io::Result<(Option<Process>, Option<Process>)> {
    let mut relay = None;
    for (id, name) in children(pid)? {
        let player = path
            .file_name()
            .is_some_and(|v| v.eq_ignore_ascii_case(std::ffi::OsStr::new(&name)));
        let powershell = shell
            && (name.eq_ignore_ascii_case("powershell.exe")
                || name.eq_ignore_ascii_case("pwsh.exe"));
        if !(player || powershell) {
            continue;
        }
        let Some(process) = Process::open(id, born) else {
            continue;
        };
        if player
            && image(process.handle.as_raw_handle())
                .is_ok_and(|actual| actual.as_os_str().eq_ignore_ascii_case(path.as_os_str()))
        {
            return Ok((Some(process), None));
        }
        if powershell {
            relay = Some(process);
        }
    }
    Ok((None, relay))
}

// Detached consoles own their stdout. Follow the upstream log named for this
// exact replacement PID and discard preexisting stale matches from PID reuse.
struct PlayerLog {
    dir: Option<PathBuf>,
    pid: u32,
    born: u64,
    file: Option<File>,
    pending: Vec<u8>,
    next: Instant,
}
impl PlayerLog {
    fn new(c: &Command, pid: u32, born: u64) -> Self {
        let env = |key: &str| match c
            .get_envs()
            .find(|(k, _)| k.eq_ignore_ascii_case(std::ffi::OsStr::new(key)))
        {
            Some((_, value)) => value.map(ToOwned::to_owned),
            None => std::env::var_os(key),
        };
        let dir = env("VICTORY_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| env("LOCALAPPDATA").map(|p| PathBuf::from(p).join("victory")))
            .map(|p| {
                c.get_current_dir()
                    .unwrap_or(Path::new("."))
                    .join(p)
                    .join("logs")
            });
        Self {
            dir,
            pid,
            born,
            file: None,
            pending: Vec::new(),
            next: Instant::now(),
        }
    }
    fn open_log(&self) -> Option<File> {
        use std::os::windows::fs::MetadataExt;
        let suffix = format!("-{}.log", self.pid);
        self.dir
            .as_ref()
            .and_then(|dir| fs::read_dir(dir).ok())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name();
                let name = n.to_string_lossy();
                ((name.starts_with("victory-nvidia-play-") || name.starts_with("play-"))
                    && name.ends_with(&suffix))
                .then(|| e.path())
            })
            .filter(|p| {
                p.symlink_metadata()
                    .is_ok_and(|m| m.is_file() && m.creation_time() >= self.born)
            })
            .max()
            .and_then(|p| File::open(p).ok())
    }
    fn recorded_restart(&self) -> bool {
        let Some(mut log) = self.open_log() else {
            return false;
        };
        let mut tail = Vec::new();
        if let Ok(metadata) = log.metadata() {
            if log
                .seek(SeekFrom::Start(metadata.len().saturating_sub(65536)))
                .is_ok()
                && log.take(65536).read_to_end(&mut tail).is_ok()
            {
                let text = String::from_utf8_lossy(&tail);
                return text.contains("settings menu: restarting")
                    || text.contains("warmed up; the game starts again");
            }
        }
        false
    }
    fn read(&mut self, end: bool, notify: &mut impl FnMut(Event)) -> io::Result<()> {
        if self.file.is_none() && (end || Instant::now() >= self.next) {
            self.next = Instant::now() + Duration::from_secs(1);
            self.file = self.open_log();
        }
        if let Some(file) = &mut self.file {
            let mut buf = [0u8; 8192];
            let mut read = 0;
            while end || read < 512 * 1024 {
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                read += n;
                for &byte in &buf[..n] {
                    if byte == b'\n' {
                        Self::pending_line(&mut self.pending, notify);
                    } else {
                        self.pending.push(byte);
                    }
                }
            }
        }
        if end && !self.pending.is_empty() {
            Self::pending_line(&mut self.pending, notify);
        }
        Ok(())
    }
    fn pending_line(pending: &mut Vec<u8>, notify: &mut impl FnMut(Event)) {
        if pending.last() == Some(&b'\r') {
            pending.pop();
        }
        notify(Event::Line(String::from_utf8_lossy(pending).into_owned()));
        pending.clear();
    }
}

pub(super) fn follow(
    child: &Child,
    c: &Command,
    mut status: ExitStatus,
    mut notify: impl FnMut(Event),
) -> io::Result<ExitStatus> {
    let root = child.id();
    let _mapping = Tracking(root);
    let path = image(child.as_raw_handle()).or_else(|_| std::path::absolute(c.get_program()))?;
    let mut after = created(child.as_raw_handle())?;
    let mut pid = root;
    let mut current: Option<Process> = None;
    'session: while status.success() {
        let (mut next, relay) = candidate(pid, after, &path, true)?;
        if next.is_none() {
            let Some(relay) = relay else { break };
            let confirmed = PlayerLog::new(c, pid, after).recorded_restart();
            notify(Event::Waiting);
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                next = candidate(relay.pid, relay.born, &path, false)?.0;
                if next.is_some() {
                    break;
                }
                if relay.status(POLL.as_millis() as u32)?.is_some() {
                    // The final snapshot covers a relay that spawned and exited
                    // between enumeration and our wait.
                    next = candidate(relay.pid, relay.born, &path, false)?.0;
                    if next.is_none() && confirmed {
                        return Err(io::Error::other("the restart helper exited before a replacement player could be observed"));
                    }
                    if next.is_none() {
                        break 'session;
                    }
                    break;
                }
                if Instant::now() >= deadline {
                    if !confirmed {
                        break 'session;
                    }
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "the restart helper did not start the replacement player",
                    ));
                }
            }
        }
        let player = next.unwrap();
        pid = player.pid;
        after = player.born;
        RESTARTED.lock().unwrap().insert(root, pid);
        notify(Event::Started(pid));
        let mut log = PlayerLog::new(c, pid, after);
        loop {
            let ended = player.status(200)?;
            if let Err(e) = log.read(ended.is_some(), &mut notify) {
                notify(Event::Line(format!(
                    "Could not read the restarted player's log: {e}"
                )));
                log.file = None;
                log.dir = None;
            }
            if let Some(exit) = ended {
                status = exit;
                break;
            }
        }
        current = Some(player);
    }
    drop(current); // Retain the last PID throughout descendant discovery.
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsStr, process::Stdio};
    const MODE: &str = "PALMVI_RESTART_FIXTURE";
    fn fixture(exe: &OsStr, mode: &str) -> Command {
        let mut c = Command::new(exe);
        c.args([
            "--exact",
            "nvidia_restart::tests::player_fixture",
            "--nocapture",
        ])
        .env(MODE, mode)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        crate::hide_window(&mut c);
        c
    }
    #[test]
    fn player_fixture() {
        let Ok(mode) = std::env::var(MODE) else {
            return;
        };
        let home = PathBuf::from(std::env::var_os("VICTORY_HOME").unwrap());
        let player = std::env::var_os("PALMVI_RESTART_TEST_PLAYER").unwrap();
        if mode == "relay" {
            std::thread::sleep(Duration::from_millis(350));
            let result = fixture(&player, "game").status().unwrap();
            std::process::exit(result.code().unwrap_or(1));
        }
        let log = home.join("logs").join(format!(
            "victory-nvidia-play-test-{}.log",
            std::process::id()
        ));
        fs::write(log, b"renderer running\r\n").unwrap();
        let step = fs::read_to_string(home.join("count"))
            .unwrap_or_default()
            .parse::<u8>()
            .unwrap_or(0);
        if step == 2 {
            std::thread::sleep(Duration::from_millis(650));
            std::process::exit(7);
        }
        fs::write(home.join("count"), (step + 1).to_string()).unwrap();
        if step > 0 {
            std::thread::sleep(Duration::from_millis(500));
        }
        fixture(home.join("powershell.exe").as_os_str(), "relay")
            .spawn()
            .unwrap();
    }

    #[test]
    fn detached_restarts_keep_one_session_and_use_the_last_status() {
        let temp = tempfile::tempdir().unwrap();
        let this = std::env::current_exe().unwrap();
        fs::create_dir(temp.path().join("logs")).unwrap();
        // A second copy of this test executable acts as the short-lived
        // relay. No game or PowerShell commands run.
        fs::copy(&this, temp.path().join("powershell.exe")).unwrap();
        let mut c = fixture(this.as_os_str(), "game");
        c.env("VICTORY_HOME", temp.path())
            .env("PALMVI_RESTART_TEST_PLAYER", &this);
        let mut child = c.spawn().unwrap();
        let first = child.wait().unwrap();
        assert!(first.success());
        assert_eq!(fs::read_to_string(temp.path().join("count")).unwrap(), "1");
        let mut pids = vec![];
        let mut lines = vec![];
        let status = follow(&child, &c, first, |event| match event {
            Event::Started(pid) => {
                assert_eq!(active_player(child.id()), pid);
                pids.push(pid);
            }
            Event::Line(s) => lines.push(s),
            Event::Waiting => {}
        })
        .unwrap();
        assert_eq!(pids.len(), 2);
        assert_ne!(pids[0], pids[1]);
        assert_eq!(
            lines
                .iter()
                .filter(|s| s.as_str() == "renderer running")
                .count(),
            2
        );
        assert_eq!(status.code(), Some(7));
        assert_eq!(active_player(child.id()), child.id());
    }
}
