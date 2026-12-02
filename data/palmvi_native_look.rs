// SPDX-License-Identifier: GPL-3.0-or-later
// Camera and vehicle layout adapted from TrustNo1-Coder/Darner, revision
// a7d321b149a42af233d7487b9656e1b61d27857b, crates/darner-hle/src/mousehook.rs.
// PalmVI supplies its own capture, keybindings, and seat-status channels.
use self::callhook::Regs;
use std::cell::RefCell;
use std::ffi::c_void;
use std::io;
use std::sync::{
    atomic::{AtomicU32, AtomicU64, Ordering::SeqCst},
    Mutex, OnceLock,
};
use std::time::{Duration, Instant};

const LOOK: usize = 0x00e4_e3d0;
const PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
const ENGINE_TIME: usize = 0x0abb_ef40;
const LOCAL_PED: usize = 0x0ab5_6e38;
const INVALID_INDEX: u32 = 0x1ffff;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(
        process: isize,
        from: *const c_void,
        out: *mut c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
    fn GetTickCount() -> u32;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> isize;
    fn MapViewOfFile(map: isize, access: u32, high: u32, low: u32, size: usize) -> *mut c_void;
    fn CreateEventW(attrs: *const c_void, manual: i32, initial: i32, name: *const u16) -> isize;
    fn CloseHandle(handle: isize) -> i32;
    fn UnmapViewOfFile(view: *const c_void) -> i32;
}

// Read only this process. A stale entity pointer can disappear during streaming.
fn read<const N: usize>(address: usize) -> Option<[u8; N]> {
    if !(0x10000..0x8000_0000_0000).contains(&address) {
        return None;
    }
    let mut bytes = [0; N];
    let mut count = 0;
    let ok =
        unsafe { ReadProcessMemory(-1, address as _, bytes.as_mut_ptr().cast(), N, &mut count) };
    (ok != 0 && count == N).then_some(bytes)
}
fn word(address: usize) -> Option<u32> {
    read(address).map(u32::from_le_bytes)
}
fn pointer(address: usize) -> Option<usize> {
    let value = usize::from_le_bytes(read(address)?);
    (value >= 0x10000 && value < 0x8000_0000_0000).then_some(value)
}
fn byte(address: usize) -> Option<u8> {
    Some(read::<1>(address)?[0])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seat {
    Unknown = 2,
    Foot = 3,
    Seated = 4,
    Driver = 5,
    Passenger = 6,
}

fn component(index: usize, stride: usize, map: usize, pools: usize, id: usize) -> Option<usize> {
    if !(1..=512).contains(&stride) || id >= stride {
        return None;
    }
    let slot = u16::from_le_bytes(read(map + (index * stride + id) * 2)?);
    if slot == u16::MAX {
        return None;
    }
    let storage = pointer(pools + id * 16)?;
    let size = usize::from_le_bytes(read(pools + id * 16 + 8)?);
    (1..=0x40000)
        .contains(&size)
        .then(|| storage + usize::from(slot) * size)
}

fn ped_from_pool(base: usize, reference: u32) -> Option<usize> {
    let index = reference & INVALID_INDEX;
    if index == INVALID_INDEX {
        return None;
    }
    let pool = pointer(base + 0x0abb_6918).or_else(|| pointer(base + 0x0abb_e7d8))?;
    let storage = pointer(pool)?;
    let size = word(pool + 8)? as usize;
    let flags = pointer(pool + 0x28)?;
    let mask = word(pool + 0x30)?;
    let flag = word(flags + index as usize * 4)?;
    if !(1..=0x40000).contains(&size)
        || mask == 0
        || flag & mask != mask
        || flag & 0x07fe_0000 != reference & 0xfffe_0000
    {
        return None;
    }
    let ped = storage + index as usize * size;
    (byte(ped + 0x30)? == 3).then_some(ped)
}

fn vehicle_role(base: usize, vehicle: usize, ped: usize) -> Option<Seat> {
    let handle = word(vehicle + 0x9c)?;
    let index = handle & INVALID_INDEX;
    if handle & 0x003e_0000 != 0x0004_0000 || index == INVALID_INDEX {
        return None;
    }
    let registry = base + 0x0abb_f3b0 + 2 * 0x238;
    let seat = component(
        index as usize,
        word(registry + 0x14)? as usize,
        pointer(registry + 0x20)?,
        pointer(registry + 0x30)?,
        byte(registry + 0x77)? as usize,
    )?;
    let manager = seat + 0x40;
    let driver = byte(manager)? as usize;
    if driver > 15 {
        return None;
    }
    let reference = word(manager + 0x44 + driver * 4)?;
    Some(if ped_from_pool(base, reference) == Some(ped) {
        Seat::Driver
    } else {
        Seat::Passenger
    })
}

fn seat(base: usize) -> Option<Seat> {
    let ped = pointer(base + LOCAL_PED)?;
    if byte(ped + 0x30)? != 3 {
        return None;
    }
    let handle = word(ped + 0x9c)?;
    let index = handle & INVALID_INDEX;
    if handle & 0x003e_0000 != 0x0006_0000 || index == INVALID_INDEX {
        return None;
    }
    let stride = word(base + 0x0abb_eecc)? as usize;
    let map = pointer(base + 0x0abb_eed8)?;
    let pools = pointer(base + 0x0abb_eee8)?;
    let query = |id, flag, bit, field| {
        let part = component(index as usize, stride, map, pools, id)?;
        if byte(part + flag)? & bit == 0 {
            return None;
        }
        let vehicle = pointer(part + field)?;
        (byte(vehicle + 0x30)? == 2).then_some(vehicle)
    };
    match query(0x47, 0x10, 0x20, 0x898).or_else(|| query(0x46, 0xdb2, 1, 0xda0)) {
        Some(vehicle) => Some(vehicle_role(base, vehicle, ped).unwrap_or(Seat::Seated)),
        None => Some(Seat::Foot),
    }
}

struct View(usize);
impl View {
    fn open(name: &str, access: u32, size: usize) -> Option<Self> {
        let name: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
        let map = unsafe { OpenFileMappingW(access, 0, name.as_ptr()) };
        if map == 0 {
            return None;
        }
        let view = unsafe { MapViewOfFile(map, access, 0, 0, size) };
        unsafe { CloseHandle(map) };
        (!view.is_null()).then_some(Self(view as usize))
    }
}
impl Drop for View {
    fn drop(&mut self) {
        unsafe { UnmapViewOfFile(self.0 as _) };
    }
}

#[derive(Clone, Copy)]
struct Motion {
    counts: [i32; 2],
    gain: f32,
}

struct Input {
    name: String,
    mouse: Option<View>,
    seats: Option<View>,
    last_open: Option<Instant>,
    // Blend passes updating another camera block can consume the same displacement.
    blend: Option<(usize, Instant, Motion)>,
    last: Option<(u32, [u32; 2])>,
    last_seat: Option<(u32, Seat)>,
}
impl Input {
    fn sample(&mut self, block: usize, paused: bool, tick: u32) -> Option<Motion> {
        let now = Instant::now();
        if self.mouse.is_none()
            && self
                .last_open
                .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(250))
        {
            self.last_open = Some(now);
            self.mouse = View::open(&self.name, 4, 32);
        }
        let words = unsafe { &*(self.mouse.as_ref()?.0 as *const [AtomicU32; 8]) };
        let before = words[0].load(SeqCst);
        if before & 1 != 0 {
            return None;
        }
        let [time, generation, captured, x, y, gain, protocol] =
            std::array::from_fn(|i| words[i + 1].load(SeqCst));
        if words[0].load(SeqCst) != before {
            return None;
        }
        let coordinates = [x, y];
        let previous = self.last.replace((generation, coordinates));
        if paused || captured != 1 || protocol != 1 || tick.wrapping_sub(time) > 250 {
            self.blend = None;
            return None;
        }
        let (previous_generation, previous_coordinates) = previous?;
        if generation != previous_generation {
            self.blend = None;
            return None;
        }
        let gain = f32::from_bits(gain);
        if !(0.05..=5.0).contains(&gain) {
            return None;
        }
        let counts =
            std::array::from_fn(|i| coordinates[i].wrapping_sub(previous_coordinates[i]) as i32);
        if counts == [0, 0] {
            if self.blend.is_some_and(|(other, at, _)| {
                other != block && now.duration_since(at) < Duration::from_micros(1500)
            }) {
                return self.blend.take().map(|(_, _, movement)| movement);
            }
            return None;
        }
        let movement = Motion { counts, gain };
        self.blend = Some((block, now, movement));
        Some(movement)
    }

    fn publish_seat(&mut self, base: usize, paused: bool, tick: u32) {
        let Some(view) = &self.seats else { return };
        if self
            .last_seat
            .is_some_and(|(last, _)| tick.wrapping_sub(last) < 100)
        {
            return;
        }
        let observation = if paused {
            Seat::Unknown
        } else {
            seat(base).unwrap_or(Seat::Unknown)
        };
        let stable = if self
            .last_seat
            .is_some_and(|(_, prior)| prior == observation)
        {
            observation
        } else {
            Seat::Unknown
        };
        self.last_seat = Some((tick, observation));
        let code = if stable == Seat::Driver { 1 } else { 0 };
        let payload = 0x5056_0000 | (stable as u32) << 8 | code;
        unsafe { &*(view.0 as *const AtomicU64) }
            .store((u64::from(tick) << 32) | u64::from(payload), SeqCst);
    }
}

struct Hook {
    base: usize,
    after: usize,
    input: Mutex<Input>,
}
static HOOK: OnceLock<Hook> = OnceLock::new();
thread_local! { static CALLS: RefCell<Vec<(u64, usize)>> = const { RefCell::new(Vec::new()) }; }

unsafe extern "C" fn begin(regs: *mut Regs) {
    let Some(hook) = HOOK.get() else { return };
    let regs = unsafe { &mut *regs };
    if !(0x10000..0x8000_0000_0000).contains(&regs.rcx) {
        return;
    }
    CALLS.with(|calls| calls.borrow_mut().push((regs.ret, regs.rcx as usize)));
    regs.ret = hook.after as u64;
}

unsafe extern "C" fn finish(_: u64, ret: *mut u64) {
    let Some((original, block)) = CALLS.with(|calls| calls.borrow_mut().pop()) else {
        std::process::abort()
    };
    unsafe { *ret = original };
    let Some(hook) = HOOK.get() else { return };
    // The verified title exposes these byte flags in its mapped image.
    let paused = [0x0984_8c01, 0x0abb_e2e0, 0x0abb_e2e1, 0x0744_6278]
        .into_iter()
        .any(|rva| unsafe { ((hook.base + rva) as *const u8).read_volatile() } != 0);
    let tick = unsafe { GetTickCount() };
    let motion = {
        let Ok(mut input) = hook.input.lock() else {
            return;
        };
        input.publish_seat(hook.base, paused, tick);
        input.sample(block, paused, tick)
    };
    let Some(motion) = motion else { return };
    // This is the live LookInputBlock from the verified eight-byte function entry.
    unsafe {
        let block = block as *mut u8;
        for (i, count) in motion.counts.into_iter().enumerate() {
            let angle = block.add(i * 4).cast::<f32>();
            let zoom = block.add(0x30 + i * 4).cast::<f32>().read_unaligned();
            let zoom = if (0.02..=2.0).contains(&zoom) {
                zoom
            } else {
                1.0
            };
            let previous = angle.read_unaligned();
            if previous.is_finite() {
                angle.write_unaligned(previous - count as f32 * motion.gain * 0.001 * zoom);
            }
        }
        block.add(0x8c).cast::<f32>().write_unaligned(1.0);
        let engine_tick = ((hook.base + ENGINE_TIME) as *const u32).read_unaligned();
        block.add(0x90).cast::<u32>().write_unaligned(engine_tick);
        block.add(0x94).write(1);
    }
}

pub(super) fn start(base: usize, size: usize) {
    let Ok(token) = std::env::var("PALMVI_NATIVE_LOOK_V1") else {
        return;
    };
    if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return;
    }
    if size < 0x0abc_0000 || read::<8>(base + LOOK) != Some(PROLOGUE) {
        eprintln!("PalmVI native camera: mapped title layout did not match; hook skipped.");
        return;
    }
    let name = format!("Local\\PalmVI-camera-action-{token}-{}", std::process::id());
    let seats = std::env::var("PALMVI_VEHICLE_STATE_CHANNEL")
        .ok()
        .filter(|name| {
            name.strip_prefix("Local\\PalmVI-seat-")
                .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        })
        .and_then(|name| View::open(&name, 2, 8));
    let after = match callhook::after_stub(finish) {
        Ok(after) => after,
        Err(error) => {
            eprintln!("PalmVI native camera: {error}");
            return;
        }
    };
    let ready: Vec<_> = format!("{name}-ready")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let input = Input {
        name,
        mouse: None,
        seats,
        last_open: None,
        blend: None,
        last: None,
        last_seat: None,
    };
    if HOOK
        .set(Hook {
            base,
            after,
            input: Mutex::new(input),
        })
        .is_err()
    {
        return;
    }
    if let Err(error) = unsafe { callhook::hook_entry(base + LOOK, &PROLOGUE, begin) } {
        eprintln!("PalmVI native camera: {error}");
        return;
    }
    // Keep the ready event open for the life of the player.
    if unsafe { CreateEventW(std::ptr::null(), 1, 1, ready.as_ptr()) } == 0 {
        eprintln!("PalmVI native camera: {}", io::Error::last_os_error());
    } else {
        eprintln!("PalmVI native camera ready (Darner camera-update and seat method).");
    }
}
