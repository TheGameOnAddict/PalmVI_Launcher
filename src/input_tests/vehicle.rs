//! Cooperative seat telemetry. The player plugin writes one atomic heartbeat.
use ring::rand::{SecureRandom, SystemRandom};
use std::{
    fmt,
    process::Command,
    ptr::null,
    sync::atomic::{AtomicU64, Ordering},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, INVALID_HANDLE_VALUE},
    System::{Memory::*, SystemInformation::GetTickCount},
};

pub(crate) const ENV: &str = "PALMVI_VEHICLE_STATE_CHANNEL";
const FORMAT: u32 = 0x5056_0000;
const TIMEOUT_MS: u32 = 3_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Reading {
    Waiting,
    Expired,
    Unavailable,
    Unknown,
    OnFoot,
    Seated(Option<i32>),
    Driver(Option<i32>),
    Passenger(Option<i32>),
}

impl fmt::Display for Reading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (label, seat) = match *self {
            Self::Waiting => ("Waiting for player plugin", None),
            Self::Expired => ("Player plugin stopped reporting", None),
            Self::Unavailable => ("Vehicle queries unavailable", None),
            Self::Unknown => ("Vehicle state unknown", None),
            Self::OnFoot => ("On foot", None),
            Self::Seated(index) => ("Seated", index),
            Self::Driver(index) => ("Driver", index),
            Self::Passenger(index) => ("Passenger", index),
        };
        f.write_str(label)?;
        if let Some(index) = seat {
            write!(f, " (seat {index})")?;
        }
        Ok(())
    }
}

impl Reading {
    pub(super) fn indicator(self, previous: Option<crate::controller::Scheme>) -> Option<crate::controller::Scheme> {
        use crate::controller::Scheme;
        match self {
            Self::OnFoot => Some(Scheme::Walking),
            Self::Driver(_) | Self::Passenger(_) | Self::Seated(_) => Some(Scheme::Driving),
            Self::Unknown => previous,
            Self::Waiting | Self::Expired | Self::Unavailable => None,
        }
    }
}

fn decode(record: u64, now: u32) -> Reading {
    if record == 0 {
        return Reading::Waiting;
    }
    let payload = record as u32;
    if payload & 0xffff_0000 != FORMAT {
        return Reading::Unavailable;
    }
    if now.wrapping_sub((record >> 32) as u32) > TIMEOUT_MS {
        return Reading::Expired;
    }
    let index = match (payload & 0xff) as u8 {
        0 => None,
        n @ 1..=33 => Some(i32::from(n) - 2),
        _ => return Reading::Unknown,
    };
    match ((payload >> 8) & 0xff, index) {
        (1, None) => Reading::Unavailable,
        (2, None) => Reading::Unknown,
        (3, None) => Reading::OnFoot,
        (4, index) => Reading::Seated(index),
        (5, index) => Reading::Driver(index),
        (6, index) => Reading::Passenger(index),
        _ => Reading::Unknown,
    }
}

pub(crate) struct Channel {
    name: String,
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

// The OS owns this aligned page until Drop. All participants access its one
// word atomically and sharing the reader never changes the handle or view.
unsafe impl Send for Channel {}
unsafe impl Sync for Channel {}

impl Channel {
    pub(crate) fn create() -> Result<Self, String> {
        let mut random = [0u8; 16];
        SystemRandom::new()
            .fill(&mut random)
            .map_err(|_| "Could not name the seat channel")?;
        let id: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("Local\\PalmVI-seat-{id}");
        let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let handle = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                null(),
                PAGE_READWRITE,
                0,
                8,
                wide.as_ptr(),
            );
            if handle.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                return Err("Seat channel already exists".into());
            }
            let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 8);
            if view.Value.is_null() {
                let error = std::io::Error::last_os_error().to_string();
                CloseHandle(handle);
                return Err(error);
            }
            Ok(Self { name, handle, view })
        }
    }

    pub(crate) fn configure(&self, command: &mut Command) {
        self.configure_as(command, ENV);
    }

    pub(crate) fn configure_as(&self, command: &mut Command, variable: &str) {
        command.env(variable, &self.name);
    }

    pub(crate) fn read(&self) -> Reading {
        unsafe {
            let word = &*self.view.Value.cast::<AtomicU64>();
            decode(word.load(Ordering::Acquire), GetTickCount())
        }
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.view);
            CloseHandle(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seat_indicator_waits_for_confirmation_and_clears_on_disconnect() {
        use crate::controller::Scheme::{Driving, Walking};
        let mut icon = None;
        for (reading, expected) in [
            (Reading::Waiting, None), (Reading::Unknown, None),
            (Reading::OnFoot, Some(Walking)), (Reading::Unknown, Some(Walking)),
            (Reading::OnFoot, Some(Walking)), // interrupted entry
            (Reading::Driver(Some(-1)), Some(Driving)), (Reading::Unknown, Some(Driving)),
            (Reading::Passenger(Some(0)), Some(Driving)), (Reading::Seated(None), Some(Driving)),
            (Reading::OnFoot, Some(Walking)), (Reading::Expired, None),
            (Reading::Unknown, None), (Reading::Unavailable, None),
        ] {
            icon = reading.indicator(icon);
            assert_eq!(icon, expected);
        }
    }

    #[test]
    fn heartbeat_expires_and_preserves_verified_zero_after_clock_wrap() {
        let stamp = u64::from(u32::MAX - 100) << 32;
        let passenger = stamp | u64::from(FORMAT | 0x0602);
        assert_eq!(decode(passenger, 50), Reading::Passenger(Some(0)));
        assert_eq!(decode(passenger, 5_000), Reading::Expired);
        assert_eq!(
            decode(stamp | u64::from(FORMAT | 0x0501), 50),
            Reading::Driver(Some(-1))
        );
        assert_eq!(
            decode(stamp | u64::from(FORMAT | 0x0400), 50),
            Reading::Seated(None)
        );
        assert_eq!(
            decode(stamp | u64::from(FORMAT | 0x03ff), 50),
            Reading::Unknown
        );
    }

    #[test]
    fn fresh_session_is_empty_and_has_a_unique_plugin_endpoint() {
        let first = Channel::create().unwrap();
        let next = Channel::create().unwrap();
        assert_ne!(first.name, next.name);
        assert_eq!(first.read(), Reading::Waiting);
    }

    #[test]
    #[ignore = "requires the separately built C++ mock player"]
    fn cpp_plugin_sample_reaches_the_launcher() {
        let channel = Channel::create().unwrap();
        let mut mock = Command::new(
            std::env::var_os("PALMVI_SEAT_FIXTURE").expect("set the mock executable path"),
        );
        channel.configure(&mut mock);
        assert!(mock.arg("--ipc").status().unwrap().success());
        assert_eq!(channel.read(), Reading::Driver(Some(-1)));
    }
}
