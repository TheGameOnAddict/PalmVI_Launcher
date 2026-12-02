use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
    QueryInformationJobObject, TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
};
use windows_sys::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};

pub(super) enum PlayerProcess {
    Group(OwnedHandle),
    Child(OwnedHandle),
}

impl PlayerProcess {
    pub(super) fn track(child: &Child) -> io::Result<Self> {
        // A Windows job retains the workers even after their original parent exits.
        let group = unsafe { CreateJobObjectW(null(), null()) };
        if !group.is_null() {
            let group = unsafe { OwnedHandle::from_raw_handle(group) };
            if unsafe { AssignProcessToJobObject(group.as_raw_handle(), child.as_raw_handle()) }
                != 0
            {
                return Ok(Self::Group(group));
            }
        }
        // Some hosts restrict nested jobs. Keep the exact child handle as a fallback.
        child.as_handle().try_clone_to_owned().map(Self::Child)
    }

    pub(super) fn is_running(&self) -> bool {
        match self {
            Self::Group(group) => unsafe {
                let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
                let result = QueryInformationJobObject(
                    group.as_raw_handle(),
                    JobObjectBasicAccountingInformation,
                    (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    null_mut(),
                );
                result != 0 && info.ActiveProcesses != 0
            },
            Self::Child(child) => unsafe {
                WaitForSingleObject(child.as_raw_handle(), 0) == WAIT_TIMEOUT
            },
        }
    }

    pub(super) fn stop(&self) -> io::Result<()> {
        let result = unsafe {
            match self {
                Self::Group(group) => TerminateJobObject(group.as_raw_handle(), 1),
                Self::Child(child) => TerminateProcess(child.as_raw_handle(), 1),
            }
        };
        if result == 0 {
            let error = io::Error::last_os_error();
            if self.is_running() {
                return Err(error);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn stop_terminates_a_worker_after_its_launcher_exits() {
    use std::{
        io::Write,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    let mut root = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "player_process::process_group_fixture"])
        .env("PALMVI_PROCESS_GROUP_FIXTURE", "root")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let group = PlayerProcess::track(&root).unwrap();
    root.stdin.take().unwrap().write_all(b"go\n").unwrap();
    assert!(root.wait().unwrap().success());
    assert!(group.is_running(), "the worker should outlive its launcher");
    group.stop().unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while group.is_running() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!group.is_running());
}

#[cfg(test)]
#[test]
fn process_group_fixture() {
    use std::{
        process::{Command, Stdio},
        time::Duration,
    };
    match std::env::var("PALMVI_PROCESS_GROUP_FIXTURE").as_deref() {
        Ok("root") => {
            let mut line = String::new();
            io::stdin().read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "go");
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "player_process::process_group_fixture"])
                .env("PALMVI_PROCESS_GROUP_FIXTURE", "worker")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
        }
        Ok("worker") => std::thread::sleep(Duration::from_secs(10)),
        _ => {}
    }
}
