use super::{Layout, runtime_input};
use crate::JobHandle;
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    io,
    path::Path,
    process::Command,
    ptr::null,
    sync::atomic::{AtomicU32, Ordering::SeqCst},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
        WAIT_OBJECT_0,
    },
    System::{
        Memory::*,
        SystemInformation::GetTickCount,
        Threading::{OpenEventW, WaitForSingleObject},
    },
};

pub(super) const ANGLE_TRIAL: &str = "PALMVI_ANGLE_TRIAL_V1";
pub(super) const NATIVE_LOOK: &str = "PALMVI_NATIVE_LOOK_V1";
const ANGLE_TITLE_SHA256: &str = "e95020b2fa4a721db3df59fdecf75621730ac559d8835252f6c3b658d5a08993";

fn title_executable(cmd: &Command) -> Result<std::path::PathBuf, String> {
    let title = cmd.get_args()
        .take_while(|arg| *arg != "--")
        .map(Path::new)
        .find(|p| p.file_name().and_then(OsStr::to_str).is_some_and(|s| s.eq_ignore_ascii_case(crate::EXE_NAME)))
        .ok_or("Camera test: the launch command must contain the title executable so PalmVI can locate its plugin directory.")?;
    let title = cmd
        .get_current_dir()
        .unwrap_or_else(|| Path::new("."))
        .join(title);
    title.canonicalize().map_err(|e| format!("Camera test: could not resolve the title executable: {e}"))
}

pub(super) fn host_directory(cmd: &Command) -> Result<std::path::PathBuf, String> {
    Ok(title_executable(cmd)?
        .parent()
        .ok_or("Camera test: missing title folder")?
        .join("shvi"))
}

fn matches_title(path: &Path, expected: &str) -> io::Result<bool> {
    use io::Read;
    use ring::digest::{Context, SHA256};
    let mut file = std::fs::File::open(path)?;
    let mut digest = Context::new(&SHA256);
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 { break; }
        digest.update(&buffer[..count]);
    }
    let hex: String = digest.finish().as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(hex == expected)
}

fn enable_offline_host(cmd: &mut Command, host: &Path, seat: bool) -> Result<(), String> {
    super::offline_runtime::ensure(host)?;
    if seat {
        super::offline_runtime::ensure_seat_v2(host)?;
        cmd.env("PALMVI_SEAT_PLUGIN_V2", "1");
    }
    cmd.env("PALMVI_OFFLINE_INPUT_HOST_V1", "1");
    Ok(())
}

pub(crate) fn configure_seat_host(cmd: &mut Command) -> Result<(), String> {
    if runtime_input::supports_offline_host(Path::new(cmd.get_program())) {
        let host = host_directory(cmd)?;
        enable_offline_host(cmd, &host, true)?;
    }
    Ok(())
}

pub(super) fn supports_default_direct(cmd: &Command, native: bool) -> bool {
    let player = Path::new(cmd.get_program());
    (native || runtime_input::supports_offline_host(player)) && runtime_input::supports_pad_channel(player)
        && title_executable(cmd).is_ok_and(|title| matches_title(&title, ANGLE_TITLE_SHA256).unwrap_or(false))
}

pub(super) fn configure_prebuilt(cmd: &mut Command, job: &JobHandle, token: &str, verified_title: bool) -> Result<bool, String> {
    let player = Path::new(cmd.get_program());
    let palmvi_host = runtime_input::supports_offline_host(player);
    if !palmvi_host && !runtime_input::is_omega_player(player) {
        return Err("This player has no supported gameplay camera host. For a source project, choose Mouse & keyboard in Controls, then Reinstall the project with this version of PalmVI. For a prebuilt player, use a build with camera support or turn off Use gameplay look actions.".into());
    }
    let args: Vec<OsString> = cmd.get_args().map(OsStr::to_owned).collect();
    let host = host_directory(cmd)?;
    if palmvi_host {
        let seat = job.lock().unwrap().input_trial.options.seat;
        job.lock().unwrap().log.report("Checking the offline input runtime. First use downloads its pinned SDK and builds the camera and seat plugins.");
        enable_offline_host(cmd, &host, seat)?;
    }
    let options = job.lock().unwrap().input_trial.options;
    let mut angle_trial = false;
    if options.direct_view {
        super::offline_runtime::ensure_direct_view(&host)?;
        if !options.mouse_only_startup {
            match if verified_title { Ok(true) } else { matches_title(&title_executable(cmd)?, ANGLE_TITLE_SHA256) } {
                Ok(true) => {
                    angle_trial = true;
                    cmd.env(ANGLE_TRIAL, token);
                }
                Ok(false) => job.lock().unwrap().log.report("Gameplay angle test unavailable for this title revision."),
                Err(error) => job.lock().unwrap().log.report(format!("Could not verify the title for Gameplay angle test: {error}")),
            }
        }
        let mut state = job.lock().unwrap();
        if options.mouse_only_startup {
            state.log.report("Keyboard and mouse only for this launch. Press F9 to capture the mouse. Check Live logs for the input method selected by the game.");
        } else if angle_trial {
            state.log.report("Direct mouse look is ready. Click inside the game to capture; Esc releases. Hold the middle mouse button during hotwiring to position the right stick.");
        } else {
            state.log.report("This title revision uses Gameplay look. F9 captures and Esc releases.");
        }
    }
    for part in ["shvi_core.dll", "plugins/PalmVI-Camera-Action.asi"] {
        let path = host.join(part);
        if !path.is_file() {
            return Err(format!(
                "Camera test: missing {}. Install the camera plugin and its supported host beside this title, or turn off Use gameplay look actions.",
                path.display()
            ));
        }
    }
    let switches: &[_] = if palmvi_host { &["VICTORY_MOUSE_CAPTURE=0"] } else {
        &["VICTORY_OMEGA_TRAINER=1", "VICTORY_MOUSE_CAPTURE=0", "VICTORY_GAME_KEYBOARD=0"]
    };
    disable_player_capture(cmd, &args, switches);
    if palmvi_host {
        job.lock().unwrap().log.report("Camera test: PalmVI offline input host enabled. PalmVI supplies mouse movement directly to the camera plugin.");
    } else {
        job.lock().unwrap().log.report("Camera test: enabled Omega's installed plugin host and disabled its mouse capture and keyboard stand-in for this launch.");
    }
    Ok(angle_trial)
}

pub(super) fn configure_native(cmd: &mut Command, token: &str) {
    let args: Vec<_> = cmd.get_args().map(OsStr::to_owned).collect();
    disable_player_capture(cmd, &args, &[
        "VICTORY_MOUSE_CAPTURE=0", "VICTORY_NATIVE_MOUSE=0", "VICTORY_MNK=0", "VICTORY_GAME_KEYBOARD=0",
    ]);
    cmd.env(NATIVE_LOOK, token);
}

fn disable_player_capture(cmd: &mut Command, args: &[OsString], switches: &[&str]) {
    if args.first().is_some_and(|s| s == "play") {
        // In Omega's native play command explicit --set options take precedence
        // over the saved F1 menu. Keep literal game arguments after the separator.
        let end = args.iter().position(|s| s == "--").unwrap_or(args.len());
        let mut replacement = crate::child_command(cmd);
        replacement.args(&args[..end]);
        for &switch in switches {
            replacement.args(["--set", switch]);
        }
        replacement.args(&args[end..]);
        *cmd = replacement;
    }
    for (key, value) in switches.iter().filter_map(|switch| switch.split_once('=')) {
        cmd.env(key, value);
    }
}

fn mapping_name(token: &str, pid: u32) -> String {
    format!("Local\\PalmVI-camera-action-{token}-{pid}")
}

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain(Some(0)).collect()
}

fn plugin_ready(name: &str) -> bool {
    let name = wide(&format!("{name}-ready"));
    // Open the plugin-owned event anew; holding a reader would keep a closed
    // plugin's event alive after its owner exits.
    unsafe {
        let handle = OpenEventW(0x0010_0000, 0, name.as_ptr()); // SYNCHRONIZE
        if handle.is_null() {
            return false;
        }
        let ready = WaitForSingleObject(handle, 0) == WAIT_OBJECT_0;
        CloseHandle(handle);
        ready
    }
}

struct Stream {
    map: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    captured: bool,
    protocol: u32,
}
// The owning publisher moves to one worker before it opens any mappings.
unsafe impl Send for Stream {}

impl Stream {
    fn create(name: &str) -> Result<Self, String> {
        let name = wide(name);
        unsafe {
            let map = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                null(),
                PAGE_READWRITE,
                0,
                32,
                name.as_ptr(),
            );
            if map.is_null() {
                return Err(io::Error::last_os_error().to_string());
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(map);
                return Err("Another producer already owns the gameplay camera stream.".into());
            }
            let view = MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, 32);
            if view.Value.is_null() {
                let error = io::Error::last_os_error();
                CloseHandle(map);
                return Err(error.to_string());
            }
            Ok(Self {
                map,
                view,
                captured: false,
                protocol: 1,
            })
        }
    }

    // Same eight-word seqlock as the in-player publisher in palmvi_title_input.rs.
    fn write(&mut self, [dx, dy]: [i32; 2], captured: bool, gain: f32) {
        let words = unsafe { &*self.view.Value.cast::<[AtomicU32; 8]>() };
        words[0].fetch_add(1, SeqCst);
        words[1].store(unsafe { GetTickCount() }, SeqCst);
        if self.captured && !captured {
            words[2].fetch_add(1, SeqCst);
        }
        self.captured = captured;
        words[3].store(u32::from(captured), SeqCst);
        words[4].fetch_add(dx as u32, SeqCst);
        words[5].fetch_add(dy as u32, SeqCst);
        words[6].store(gain.to_bits(), SeqCst);
        words[7].store(self.protocol, SeqCst);
        words[0].fetch_add(1, SeqCst);
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.write([0, 0], false, 0.0);
        unsafe {
            UnmapViewOfFile(self.view);
            CloseHandle(self.map);
        }
    }
}

pub(crate) struct Publisher {
    pub(super) native: bool,
    pub(super) comparison: Option<LookMethod>,
    pub(super) angle_trial: bool,
    pub(super) hotwire: bool,
    hotwire_position: [i32; 2],
    pub(super) seat_hud: Option<super::scheme_hud::SchemeEvent>,
    pub(super) keyboard: Option<super::pad_channel::Channel>,
    token: String,
    streams: HashMap<u32, Stream>,
    active: Option<u32>,
    last_check: Option<(u32, Instant)>,
    started: Instant,
    waiting_logged: bool,
}

#[derive(Clone, Copy)]
pub(super) enum LookMethod { Gameplay, Continuous, Device }
impl LookMethod {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Gameplay => "Gameplay look",
            Self::Continuous => "Direct mouse",
            Self::Device => "GameInput mouse",
        }
    }
    fn protocol(self) -> u32 {
        match self {
            Self::Gameplay => 0x101,
            Self::Device => 0x103,
            Self::Continuous => 0x106,
        }
    }
}

impl Publisher {
    pub(super) fn new(token: String) -> Self {
        Self {
            native: false,
            comparison: None,
            angle_trial: false,
            hotwire: false,
            hotwire_position: [0, 0],
            seat_hud: None,
            keyboard: None,
            token,
            streams: HashMap::new(),
            active: None,
            last_check: None,
            started: Instant::now(),
            waiting_logged: false,
        }
    }
    pub(super) fn ready(&mut self, pid: u32, job: &JobHandle) -> Result<bool, String> {
        let now = Instant::now();
        if self
            .last_check
            .is_some_and(|(p, t)| p == pid && now.duration_since(t) < Duration::from_millis(250))
        {
            return Ok(self.active == Some(pid));
        }
        self.last_check = Some((pid, now));
        let name = mapping_name(&self.token, pid);
        if !plugin_ready(&name) {
            self.release();
            self.active = None;
            if !self.waiting_logged && self.started.elapsed() >= Duration::from_secs(30) {
                self.waiting_logged = true;
                job.lock().unwrap().log.report("Camera test: still waiting for the plugin's ready signal. If gameplay has started, check that this host loaded the current PalmVI camera plugin. Mouse capture is available once the plugin responds.");
            }
            return Ok(false);
        }
        if self.active != Some(pid) {
            self.release();
            if let std::collections::hash_map::Entry::Vacant(entry) = self.streams.entry(pid) {
                entry.insert(Stream::create(&name)?);
                let method = if self.native { "Native camera" } else { "Gameplay camera plugin" };
                job.lock().unwrap().log.report(format!("{method} ready in player {pid}. Click inside the game to capture and press Esc to release."));
            }
            self.active = Some(pid);
        }
        Ok(true)
    }
    pub(super) fn release(&mut self) {
        self.hotwire = false;
        self.hotwire_position = [0, 0];
        if let Some(stream) = self.active.and_then(|p| self.streams.get_mut(&p)) {
            if stream.captured {
                stream.write([0, 0], false, 0.0);
            }
        }
    }
    pub(super) fn minigame_stick(&mut self, motion: Option<([i32; 2], &Layout)>) -> [i16; 2] {
        let Some(([dx, dy], layout)) = motion.filter(|_| self.hotwire) else {
            self.hotwire_position = [0, 0];
            return [0, 0];
        };
        const STICK_TRAVEL: i32 = 512;
        let y = if layout.invert_y { dy } else { dy.saturating_neg() };
        for (position, delta) in self.hotwire_position.iter_mut().zip([dx, y]) {
            *position = position.saturating_add(delta).clamp(-STICK_TRAVEL, STICK_TRAVEL);
        }
        self.hotwire_position.map(|value| (value * i32::from(i16::MAX) / STICK_TRAVEL) as i16)
    }
    pub(super) fn publish(&mut self, [x, y]: [i32; 2], layout: &Layout) {
        if let Some(stream) = self.active.and_then(|p| self.streams.get_mut(&p)) {
            let protocol = if self.hotwire { 0x109 } else { self.comparison.map_or(1, LookMethod::protocol) };
            if stream.protocol != protocol && stream.captured {
                stream.write([0, 0], false, 0.);
            }
            stream.protocol = protocol;
            let dy = if layout.invert_y {
                y.saturating_neg()
            } else {
                y
            };
            let gain = if self.native || matches!(self.comparison, Some(LookMethod::Continuous)) {
                layout.direct_mouse_sensitivity()
            } else { layout.sensitivity.clamp(0.1, 5.0) };
            stream.write([x, dy], true, gain);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    include!("../../data/palmvi_gameinput_mouse.rs");
    use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent};

    #[test]
    fn hotwire_stick_holds_position_until_mouse_moves_or_capture_releases() {
        let mut camera = Publisher::new(String::new());
        let layout = Layout::default();
        camera.hotwire = true;
        let held = camera.minigame_stick(Some(([-128, 256], &layout)));
        assert_eq!(held, [-8191, -16383]);
        assert_eq!(camera.minigame_stick(Some(([0, 0], &layout))), held);
        assert_eq!(camera.minigame_stick(Some(([128, -256], &layout))), [0, 0]);
        camera.minigame_stick(Some(([i32::MAX, i32::MIN], &layout)));
        camera.release();
        assert_eq!(camera.minigame_stick(Some(([0, 0], &layout))), [0, 0]);
    }

    #[test]
    fn direct_sensitivity_preserves_the_previous_half_scale_without_a_runtime_multiplier() {
        let mut layout = Layout::default();
        assert_eq!(layout.direct_mouse_sensitivity(), 1.5);
        layout.sensitivity = 2.0;
        assert_eq!(layout.direct_mouse_sensitivity(), 1.0);
        layout.direct_mouse_gain = Some(1.5);
        assert_eq!(layout.direct_mouse_sensitivity(), 1.5);
    }

    #[test]
    fn angle_trial_checks_contents_even_when_size_matches() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"abc").unwrap();
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(matches_title(file.path(), expected).unwrap());
        std::fs::write(file.path(), b"abd").unwrap();
        assert!(!matches_title(file.path(), expected).unwrap());
    }

    #[test]
    fn mouse_device_reader_fixture() {
        if std::env::var_os("PALMVI_TEST_MOUSE_READER").is_none() { return; }
        assert!(palmvi_mouse_trial::enabled());
        use std::io::{BufRead, Write};
        let mut position = [0, 0];
        for line in std::io::stdin().lock().lines() {
            let line = line.unwrap();
            let (x,y) = palmvi_mouse_trial::delta(position, false).unwrap();
            position[0] += x; position[1] += y;
            palmvi_mouse_trial::consumed(position);
            assert_eq!(format!("{x} {y} {}", palmvi_mouse_trial::active()), line);
            println!("sample received");
            std::io::stdout().flush().unwrap();
        }
    }

    #[test]
    fn mapped_mouse_device_switches_without_stick_motion_or_stale_counts() {
        use std::io::{BufRead, BufReader, Write};
        use std::process::Stdio;
        let token = "5dd17beed331159baf1911943ab3cdfb";
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "controller::camera_actions::tests::mouse_device_reader_fixture", "--nocapture"])
            .env("PALMVI_TEST_MOUSE_READER","1").env(runtime_input::MOUSE_TRIAL,token)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut stream = Stream::create(&mapping_name(token, child.id())).unwrap();
        let mut request = child.stdin.take().unwrap();
        let mut responses = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut check = |expected: &str| {
            writeln!(request, "{expected}").unwrap();
            assert!(responses.by_ref().map(Result::unwrap).any(|line|line.contains("sample received")));
        };
        stream.protocol = 0x102;
        stream.write([300,500], true, 2.0);
        check("0 0 false");
        stream.protocol = 0x103;
        stream.write([0,0], true, 2.0);
        check("0 0 true");
        stream.write([33,-17], true, 2.0);
        check("66 -34 true");
        check("0 0 true");
        stream.write([0,0], false, 0.);
        check("0 0 false");
        drop(request);
        assert!(child.wait().unwrap().success());
    }

    #[test]
    fn capture_requires_a_ready_plugin_in_the_target_process() {
        let token = "af020000000000000000000000000012".to_owned();
        let pid = std::process::id();
        let name = mapping_name(&token, pid);
        let job = JobHandle::default();
        let mut publisher = Publisher::new(token);
        assert!(!publisher.ready(pid, &job).unwrap());
        let event = unsafe { CreateEventW(null(), 1, 0, wide(&format!("{name}-ready")).as_ptr()) };
        assert!(!event.is_null());
        assert!(!plugin_ready(&name));
        unsafe {
            SetEvent(event);
        }
        publisher.last_check = None;
        assert!(!publisher.ready(pid.wrapping_add(1), &job).unwrap());
        assert!(publisher.ready(pid, &job).unwrap());
        let layout = Layout {
            sensitivity: 1.5,
            invert_y: true,
            ..Default::default()
        };
        publisher.publish([-312, -58], &layout);
        publisher.release();
        publisher.publish([-12, 13], &layout);
        let stream = &publisher.streams[&pid];
        let words = unsafe { &*stream.view.Value.cast::<[AtomicU32; 8]>() };
        assert_eq!(words[0].load(SeqCst) % 2, 0);
        assert_eq!(words[2].load(SeqCst), 1);
        assert_eq!(words[3].load(SeqCst), 1);
        assert_eq!(words[4].load(SeqCst) as i32, -324);
        assert_eq!(words[5].load(SeqCst) as i32, 45);
        assert_eq!(words[6].load(SeqCst), 1.5f32.to_bits());
        assert_eq!(words[7].load(SeqCst), 1);
        if let Some(reader) = std::env::var_os("PALMVI_CAMERA_CPP_FIXTURE") {
            assert!(
                Command::new(reader)
                    .args(["--read-writer", &pid.to_string()])
                    .env(
                        "PALMVI_CAMERA_ACTION_V1",
                        "af020000000000000000000000000012"
                    )
                    .status()
                    .unwrap()
                    .success()
            );
        }
        publisher.comparison = Some(LookMethod::Continuous);
        publisher.publish([7, 3], &layout);
        assert_eq!(words[7].load(SeqCst), 0x106);
        assert_eq!(words[6].load(SeqCst), 0.75f32.to_bits());
        assert_eq!(words[2].load(SeqCst), 2);
        assert_eq!(words[4].load(SeqCst) as i32, -317);
        assert_eq!(words[5].load(SeqCst) as i32, 42);
        unsafe {
            ResetEvent(event);
            CloseHandle(event);
        }
        publisher.last_check = None;
        assert!(!publisher.ready(pid, &job).unwrap());
        assert!(!publisher.streams[&pid].captured);
        assert!(!plugin_ready(&name));
    }
}
