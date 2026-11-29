// Compiled into compatible players. This observes only the event name already
// read by the local runtime. Service IDs, payloads and user data stay untouched.
pub(crate) mod palmvi_vehicle_events {
    use std::{
        hash::{BuildHasher, RandomState},
        io::Write,
        sync::{Mutex, OnceLock},
        time::Instant,
    };

    struct Event {
        key: u64,
        samples: u8,
    }

    struct Trace {
        started: Instant,
        hash: RandomState,
        named: Vec<Event>,
        anonymous: Vec<Event>,
    }

    fn trace() -> Option<&'static Mutex<Trace>> {
        static TRACE: OnceLock<Option<Mutex<Trace>>> = OnceLock::new();
        TRACE
            .get_or_init(|| {
                if std::env::var("PALMVI_VEHICLE_EVENTS_V1").as_deref() != Ok("1") {
                    return None;
                }
                let _ = writeln!(
                    std::io::stderr().lock(),
                    "PalmVI vehicle events: observer ready (pid {}). Waiting for title events.",
                    std::process::id()
                );
                Some(Mutex::new(Trace {
                    started: Instant::now(),
                    hash: RandomState::new(),
                    named: vec![],
                    anonymous: vec![],
                }))
            })
            .as_ref()
    }

    pub(crate) fn start() {
        let _ = trace();
    }

    // Only publish exact names from this vocabulary. Other event names use
    // a process-local ordinal so observations can be compared within a run.
    // These are candidates for investigation; a name never sets the player's seat.
    fn public_name(name: &str) -> bool {
        let mut normalized = [0u8; 64];
        let mut len = 0;
        for b in name.bytes() {
            if b.is_ascii_alphanumeric() {
                let Some(slot) = normalized.get_mut(len) else {
                    return false;
                };
                *slot = b.to_ascii_lowercase();
                len += 1;
            } else if !matches!(b, b'_' | b'-' | b'.') {
                return false;
            }
        }
        matches!(
            &normalized[..len],
            b"entervehicle"
                | b"enteredvehicle"
                | b"exitvehicle"
                | b"exitedvehicle"
                | b"vehicleenter"
                | b"vehicleentered"
                | b"vehicleexit"
                | b"vehicleexited"
                | b"playerenteredvehicle"
                | b"playerexitedvehicle"
                | b"playerentervehicle"
                | b"playerexitvehicle"
                | b"playervehicleentered"
                | b"playervehicleexited"
                | b"playerinvehicle"
                | b"playeronfoot"
                | b"seatentered"
                | b"seatexited"
                | b"seatchanged"
                | b"vehicleseatchanged"
                | b"vehicleentry"
                | b"vehicleleave"
                | b"vehicleleft"
                | b"playerleftvehicle"
                | b"playerstatechanged"
                | b"vehiclechanged"
                | b"drivingstarted"
                | b"drivingstopped"
        )
    }

    pub(crate) fn observe(name: &str) {
        let Some(trace) = trace() else { return };
        let Ok(mut trace) = trace.lock() else { return };
        // Long or empty identifiers all use one anonymous slot.
        let name = if name.len() > 96 { "" } else { name };
        let known = public_name(name);
        let key = trace.hash.hash_one(name);
        let elapsed = trace.started.elapsed().as_secs_f32();
        let entries = if known {
            &mut trace.named
        } else {
            &mut trace.anonymous
        };
        let index = match entries.iter().position(|entry| entry.key == key) {
            Some(index) => index,
            None if entries.len() < 64 => {
                entries.push(Event { key, samples: 0 });
                entries.len() - 1
            }
            None => return,
        };
        let count = &mut entries[index].samples;
        if *count >= 16 {
            return;
        }
        *count += 1;
        let label = if known {
            name.to_owned()
        } else {
            format!("event #{}", index + 1)
        };
        let limit = if *count == 16 {
            " (sample limit reached)"
        } else {
            ""
        };
        let _ = writeln!(
            std::io::stderr().lock(),
            "PalmVI vehicle events +{elapsed:.2}s (pid {}): {label}, occurrence {count}{limit}",
            std::process::id()
        );
    }
}
