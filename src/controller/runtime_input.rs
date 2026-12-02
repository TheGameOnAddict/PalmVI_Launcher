use std::{fs, io::Read, path::Path};
#[path = "vehicle_events.rs"]
mod vehicle_events;
#[path = "gameinput_mouse_trial.rs"]
mod gameinput_mouse_trial;

const READER: &str = include_str!("../../data/palmvi_pad_reader.rs");
const PAD_FN: &str = "fn pad(&mut self, slot: usize) -> Option<PadState> {";
const HOST: &str = "impl Source for Host {";
const NATIVE: &[u8] = b"gameinput: raw mouse input on the title's window";
pub(crate) const CHANNEL: &str = "PALMVI_GAMEINPUT_V1";
pub(crate) const PAD_BUTTONS: &str = "PALMVI_PAD_BUTTONS_V1";
pub(crate) const CAMERA_PROBE: &str = "PALMVI_CAMERA_PROBE_V1";
pub(super) const MOUSE_TRIAL: &str = "PALMVI_GAMEINPUT_MOUSE_TRIAL_V1";
pub(super) const MOUSE_ONLY_STARTUP: &str = "PALMVI_MOUSE_ONLY_STARTUP_V1";
pub(super) fn supports_mouse_only_startup(executable: &Path) -> bool {
    detect_marker(executable, &[(MOUSE_ONLY_STARTUP.as_bytes(), ())]).is_some()
}
pub(super) fn supports_mouse_trial(executable: &Path) -> bool {
    detect_marker(executable, &[(MOUSE_TRIAL.as_bytes(), ())]).is_some()
}

pub(super) fn supports_pad_channel(executable: &Path) -> bool {
    detect_marker(executable, &[(CHANNEL.as_bytes(), ())]).is_some()
}

pub(crate) fn supports_camera_probe(executable: &Path) -> bool {
    // Install this final-output probe only after matching both mouse paths.
    detect_marker(executable, &[(b"PalmVI camera probe: GameInput right stick 0,0", ())]).is_some()
}

pub(crate) fn supports_camera_actions(executable: &Path) -> bool {
    detect_marker(executable, &[(b"PalmVI camera action: gameplay mouse stream ready", ())]).is_some()
}

pub(super) fn is_omega_player(executable: &Path) -> bool {
    detect_marker(executable, &[(b"VICTORY_OMEGA_TRAINER", ())]).is_some()
        && detect_marker(executable, &[(b"VICTORY_GAME_KEYBOARD", ())]).is_some()
}

pub(crate) fn supports_offline_host(executable: &Path) -> bool {
    detect_marker(executable, &[(b"PALMVI_OFFLINE_INPUT_HOST_V1", ())]).is_some()
}

pub(crate) fn supports_native_look(executable: &Path) -> bool {
    detect_marker(executable, &[(b"PalmVI native camera ready (Darner camera-update and seat method).", ())]).is_some()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Support {
    DirectSchemes,
    Direct,
    Palm,
    Neptune,
    External,
}

pub(crate) fn identify(executable: &Path) -> Support {
    let markers: &[(&[u8], Support)] = &[
        (b"PALMVI_SCHEME_EVENT_V1", Support::DirectSchemes),
        (b"PALMVI_TITLE_INPUT_V2", Support::Direct),
        (CHANNEL.as_bytes(), Support::Palm),
        (NATIVE, Support::Neptune),
    ];
    detect_marker(executable, markers).unwrap_or(Support::External)
}

pub(crate) fn supports_button_swaps(executable: &Path) -> bool {
    detect_marker(executable, &[(PAD_BUTTONS.as_bytes(), ())]).is_some()
}

pub(crate) fn supports_scheme_hud(executable: &Path) -> bool {
    detect_marker(executable, &[(b"PALMVI_HUD_ART_V1", ())]).is_some()
}

pub(crate) fn supports_seat_hud(executable: &Path) -> bool {
    detect_marker(executable, &[(b"PALMVI_HUD_VISIBLE_V1", ())]).is_some()
}

pub(super) fn supports_stock_prompt_switch(executable: &Path) -> bool {
    detect_marker(executable, &[(b"VICTORY_PROMPTS", ())]).is_some()
}

// Markers are listed by priority and can span two chunks in a compiled executable.
fn detect_marker<T: Copy>(executable: &Path, markers: &[(&[u8], T)]) -> Option<T> {
    let mut file = fs::File::open(executable).ok()?;
    let mut buf = [0u8; 65536];
    let mut carry = 0;
    let overlap = markers.iter().map(|(name, _)| name.len() - 1).max()?;
    let mut best = markers.len();
    loop {
        let Ok(n) = file.read(&mut buf[carry..]) else {
            break;
        };
        if n == 0 {
            break;
        }
        let data = &buf[..carry + n];
        for (i, &(marker, kind)) in markers[..best].iter().enumerate() {
            if memchr::memmem::find(data, marker).is_some() {
                if i == 0 { return Some(kind); }
                best = i;
                break;
            }
        }
        let end = data.len();
        carry = end.min(overlap);
        buf.copy_within(end - carry..end, 0);
    }
    markers.get(best).map(|&(_, kind)| kind)
}

fn insert_at(source: &str) -> Option<usize> {
    if source.contains("gameinput: raw mouse input on the title's window")
        || !source.contains("fn convert(pad: &XINPUT_GAMEPAD) -> PadState")
    {
        return None;
    }
    let (_, host) = source.split_once(HOST)?;
    let implementation = host.split("\n    }").next()?;
    let offset = implementation.find(PAD_FN)?;
    Some(source.len() - host.len() + offset + PAD_FN.len())
}

fn block() -> String {
    format!(
        "\n// BEGIN PalmVI GameInput v1\n{}\n// END PalmVI GameInput v1\n",
        with_mouse_curve(READER)
    )
}

fn with_mouse_curve(code: &str) -> String {
    code.replace(
        "// PALMVI_SHARED_MOUSE_CURVE",
        concat!(include_str!("../../data/palmvi_mouse_curve.rs"), r#"
fn player_classic_mouse() -> bool {
    static CLASSIC: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CLASSIC.get_or_init(|| std::env::var("PALMVI_CLASSIC_MOUSE").as_deref() == Ok("1"))
}
fn player_slow_look_assist() -> f32 {
    static AMOUNT: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *AMOUNT.get_or_init(|| std::env::var("PALMVI_SLOW_LOOK_ASSIST").ok()
        .and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0))
}
"#),
    )
}

pub(crate) struct Edits {
    shared: Vec<crate::source_edit::SourceEdit>,
    direct: Vec<crate::source_edit::SourceEdit>,
}
impl Edits {
    pub(crate) fn remove_direct(&mut self) -> Result<bool, String> {
        let installed = !self.direct.is_empty();
        for edit in self.direct.iter_mut().rev() {
            edit.restore()?;
        }
        self.direct.clear();
        Ok(installed)
    }
    pub(crate) fn restore(&mut self) -> Result<(), String> {
        self.remove_direct()?;
        for edit in self.shared.iter_mut().rev() {
            edit.restore()?;
        }
        Ok(())
    }
}
pub(crate) fn prepare(root: &Path) -> Result<Option<Edits>, String> {
    let mut edits = prepare_existing(root)?.unwrap_or(Edits { shared: vec![], direct: vec![] });
    edits.shared.extend(gameinput_mouse_trial::prepare(root)?);
    Ok((!edits.shared.is_empty() || !edits.direct.is_empty()).then_some(edits))
}

fn prepare_existing(root: &Path) -> Result<Option<Edits>, String> {
    use crate::source_edit::SourceEdit;
    let input = "crates/victory-hle/src/modules/gameinput.rs";
    let lifecycle = "crates/victory-hle/src/modules/lifecycle.rs";
    let mut edits = Edits {
        shared: vec![],
        direct: vec![],
    };
    edits.shared.extend(vehicle_events::prepare(root)?);
    let poll = "std::array::from_fn(|slot| source.pad(slot)";
    if let Some(buttons) = SourceEdit::insert(root, input, "// PalmVI physical pad buttons",
        format!("\n// PalmVI physical pad buttons\n{}\n", include_str!("../../data/palmvi_pad_buttons.rs")),
        |s| {
            let start = s.find(poll)?;
            let constants = ["A", "B", "X", "Y", "LEFT_SHOULDER", "RIGHT_SHOULDER", "VIEW", "MENU",
                "LEFT_STICK", "RIGHT_STICK", "UP", "DOWN", "LEFT", "RIGHT"];
            (s.contains("buttons: u32") && s.contains("left_trigger: f32") && s.contains("right_trigger: f32")
                && constants.iter().all(|c| s.contains(&format!("const {c}: u32"))))
                .then_some(start + poll.len())
        })? {
        edits.shared.push(buttons);
    }
    let proc = "extern \"system\" fn window_proc(";
    let locate = |s: &str| {
        let start = s.find(proc)?;
        let end = s[start..].find(") -> LRESULT {")? + start + ") -> LRESULT {".len();
        ["hwnd:", "message:", "wparam:", "lparam:"]
            .iter()
            .all(|a| s[start..end].contains(a))
            .then_some(end)
    };
    if let Some(cursor) = SourceEdit::insert(root, lifecycle, "// PalmVI captured camera cursor",
        format!("\n{}\n", include_str!("../../data/palmvi_camera_cursor.rs")),
        locate)? {
        edits.shared.push(cursor);
    }
    let Some(reader) = SourceEdit::insert(root, input, "// BEGIN PalmVI GameInput", block(), insert_at)? else {
        return Ok((!edits.shared.is_empty()).then_some(edits));
    };
    edits.shared.push(reader);
    let inflate = "fn inflate(source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {";
    if let Some(icons) = SourceEdit::insert(
        root,
        "crates/victory-hle/src/modules/dstorage.rs",
        "// PalmVI keyboard prompt resource",
        format!(
            "\n// PalmVI keyboard prompt resource\n{}\n",
            include_str!("../../data/palmvi_prompt_reader.rs")
        ),
        |s| s.find(inflate).map(|p| p + inflate.len()),
    )? {
        edits.shared.push(icons);
    }
    let Some(window) = SourceEdit::insert(root,lifecycle,"// PalmVI title window input",
        "\n// PalmVI title window input\nif super::gameinput::palmvi_native::message(hwnd,message,wparam,lparam) { return 1; }\n".into(),locate)?
        else { return Ok(Some(edits)); };
    let module = SourceEdit::insert(
        root,
        input,
        "// PalmVI title input module",
        format!(
            "\n// PalmVI title input module\n{}\n",
            with_mouse_curve(include_str!("../../data/palmvi_title_input.rs"))
        ),
        |s| Some(s.len()),
    )?;
    let direct=SourceEdit::insert(root,input,"// PalmVI direct pad",
        "\n// PalmVI direct pad\nif slot == 0 { if let Some((b,lt,rt,lx,ly,rx,ry))=super::palmvi_native::read() { return Some(convert(&XINPUT_GAMEPAD {wButtons:b,bLeftTrigger:lt,bRightTrigger:rt,sThumbLX:lx,sThumbLY:ly,sThumbRX:rx,sThumbRY:ry})); } }\n".into(),insert_at)?;
    if let (Some(module), Some(direct)) = (module, direct) {
        edits.direct.extend([window, module, direct]);
        let host_mouse = "fn mouse(&mut self) -> Option<MouseState> {";
        let getter = "extern \"system\" fn mouse_state(this: *const Reading, out: *mut MouseState) -> bool {";
        let consumed = "if let Value::Mouse(state) = &reading(this).value && !out.is_null() {";
        let current = fs::read_to_string(root.join(input)).map_err(|e| e.to_string())?;
        if current.split_once(getter).is_some_and(|(_, rest)| rest.trim_start().starts_with(consumed))
            && current.contains("victory_gpu::SETTINGS_MENU_OPEN")
            && current.contains("fn apply_mouse_sample(")
        {
            let producer = SourceEdit::insert(root, input, "// PalmVI mouse device reading",
                "\n// PalmVI mouse device reading\nif let Some(delta) = super::palmvi_native::device_delta() { let menu = victory_gpu::SETTINGS_MENU_OPEN.load(std::sync::atomic::Ordering::Relaxed); return Some(super::apply_mouse_sample(&mut self.mouse, delta, 0, menu)); }\n".into(),
                |s| { let host=s.find(HOST)?; let rest=&s[host..]; let start=rest.find(host_mouse)?+host_mouse.len();
                    rest[start..].trim_start().starts_with("let delta = crate::modules::lifecycle::captured_mouse_delta()?;").then_some(host+start) })?;
            if let Some(producer) = producer {
                let consumer = SourceEdit::insert(root,input,"// PalmVI mouse device consumed",
                    "\n// PalmVI mouse device consumed\n#[cfg(windows)] { palmvi_native::device_read(); if palmvi_native::probe_active() { static FIRST: std::sync::Once = std::sync::Once::new(); FIRST.call_once(|| eprintln!(\"PalmVI camera probe: GetMouseState returned a sample\")); } }\n".into(),
                    |s| { let begin=s.find(getter)?; Some(begin+s[begin..].find(consumed)?+consumed.len()) })?;
                if let Some(consumer) = consumer {
                    edits.direct.extend([producer,consumer]);
                    let guard = SourceEdit::insert(root, input, "// PalmVI isolated look probe",
                        r#"
            // PalmVI isolated look probe
            #[cfg(windows)]
            if palmvi_native::probe_active() {
                let mut sample = *state;
                sample.right_x = 0.0;
                sample.right_y = 0.0;
                unsafe { out.write(sample) };
                static FIRST: std::sync::Once = std::sync::Once::new();
                FIRST.call_once(|| eprintln!("PalmVI camera probe: GameInput right stick 0,0"));
                return true;
            }
"#.into(), |source| {
                        let signature = "extern \"system\" fn gamepad_state(this: *const Reading, out: *mut PadState) -> bool {";
                        let arm = "Value::Pad(state) if !out.is_null() => {";
                        let body = source.find(signature)? + signature.len();
                        let getter = source[body..].split_once("\n}")?.0;
                        if !getter.contains("unsafe { out.write(*state) }") || !source.contains("right_x: f32") || !source.contains("right_y: f32") { return None; }
                        Some(body + getter.find(arm)? + arm.len())
                    })?;
                    if let Some(guard) = guard { edits.direct.push(guard); }
                    let details = SourceEdit::insert(root, input, "// PalmVI mouse descriptor observation",
                        r#"
    // PalmVI mouse descriptor observation
    #[cfg(windows)]
    if palmvi_native::probe_active() && !this.is_null() && unsafe { (*this).index == MOUSE } {
        static FIRST: std::sync::Once = std::sync::Once::new();
        FIRST.call_once(|| eprintln!("PalmVI camera probe: game requested mouse device details"));
    }
"#.into(), |source| {
                        let signature = "extern \"system\" fn device_info(this: *const Device) -> *const DeviceInfo {";
                        let start = source.find(signature)? + signature.len();
                        (source[start..].split_once("\n}")?.0.contains("unsafe { &(*this).info }")
                            && source.contains("const MOUSE: usize") && source.contains("index: usize")).then_some(start)
                    })?;
                    if let Some(details) = details { edits.direct.push(details); }
                }
            }
        }
    }
    Ok(Some(edits))
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;
    use crate::controller::{virtual_pad, Layout, Mode};
    use std::{
        io::BufRead,
        process::{Command, Stdio},
    };
    use std::{io::Write, path::PathBuf};

    #[test]
    fn unsupported_player_explains_input_choices_and_can_launch_in_controller_mode() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("fixture.exe");
        fs::write(&exe, b"older player").unwrap();
        let layout = Layout { mode: Mode::Universal, ..Default::default() };
        let mut cmd = Command::new(&exe);
        let error = virtual_pad::connect(&layout, &mut cmd, &Default::default()).err().unwrap();
        assert!(error.contains("Reinstall") && error.contains("Project native"));
        assert!(virtual_pad::connect(&Layout::default(), &mut cmd, &Default::default()).unwrap().is_none());
    }

    #[test]
    fn camera_trial_distinguishes_the_instrumented_path_from_an_ordinary_zip() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("fixture.exe");
        let layout = Layout { mode: Mode::Universal, schemes_enabled: false, experimental_mouse: false,
            prefer_mouse_device: false, ..Default::default() };
        let job = crate::JobHandle::default();
        job.lock().unwrap().input_trial.options.camera = true;
        fs::write(&exe, b"PALMVI_TITLE_INPUT_V2").unwrap();
        let mut cmd = Command::new(&exe);
        assert!(virtual_pad::connect(&layout, &mut cmd, &job).unwrap().is_none());
        assert!(job.lock().unwrap().log.preview().contains("baseline"));
        fs::write(&exe, b"PALMVI_TITLE_INPUT_V2\0PalmVI camera probe: GameInput right stick 0,0").unwrap();
        let mut cmd = Command::new(&exe);
        assert!(matches!(virtual_pad::connect(&layout, &mut cmd, &job).unwrap(),
            Some(virtual_pad::Output::Direct(_))));
        assert!(cmd.get_envs().any(|(k,v)| k == CAMERA_PROBE && v == Some("1".as_ref())));
        assert!(cmd.get_envs().any(|(k,v)| k == "PALMVI_MOUSE_DEVICE_GAIN" && v.is_some()));
        assert!(cmd.get_envs().any(|(k,v)| k == "PALMVI_CAMERA_ACTION_V1" && v.is_none()));
        job.lock().unwrap().input_trial.options.camera_actions = true;
        let mut stale = Command::new(&exe);
        let error = virtual_pad::connect(&layout, &mut stale, &job).err().unwrap();
        assert!(error.contains("Reinstall") && error.contains("camera host"));
        fs::write(&exe, b"VICTORY_OMEGA_TRAINER\0VICTORY_GAME_KEYBOARD").unwrap();
        let mut omega = Command::new(&exe);
        fs::write(dir.path().join(crate::EXE_NAME), []).unwrap();
        omega.current_dir(dir.path()).args(["play", crate::EXE_NAME, "--set", "VICTORY_MOUSE_CAPTURE=1", "--", "game argument"]);
        assert!(virtual_pad::connect(&layout, &mut omega, &job).is_err());
        let shvi = dir.path().join("shvi");
        fs::create_dir_all(shvi.join("plugins")).unwrap();
        fs::write(shvi.join("shvi_core.dll"), []).unwrap();
        fs::write(shvi.join("plugins/PalmVI-Camera-Action.asi"), []).unwrap();
        assert!(matches!(virtual_pad::connect(&layout, &mut omega, &job).unwrap(), Some(virtual_pad::Output::Camera(_))));
        let args: Vec<_> = omega.get_args().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(args, ["play", crate::EXE_NAME, "--set", "VICTORY_MOUSE_CAPTURE=1",
            "--set", "VICTORY_OMEGA_TRAINER=1", "--set", "VICTORY_MOUSE_CAPTURE=0", "--set",
            "VICTORY_GAME_KEYBOARD=0", "--", "game argument"]);
        fs::write(&exe, b"PALMVI_TITLE_INPUT_V2\0PalmVI camera probe: GameInput right stick 0,0\0PalmVI camera action: gameplay mouse stream ready").unwrap();
        let mut actions = Command::new(&exe);
        assert!(matches!(virtual_pad::connect(&layout, &mut actions, &job).unwrap(), Some(virtual_pad::Output::Direct(_))));
        assert!(actions.get_envs().any(|(k, v)| k == "PALMVI_CAMERA_ACTION_V1" && v.and_then(|s| s.to_str())
            .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))));
        let scheme_layout = Layout { schemes_enabled: true, ..layout.clone() };
        assert!(virtual_pad::connect(&scheme_layout, &mut Command::new(&exe), &job)
            .err().unwrap().contains("camera host"));
        job.lock().unwrap().input_trial.options.camera = false;
        let mut cmd = Command::new(&exe);
        virtual_pad::connect(&layout, &mut cmd, &job).unwrap();
        assert!(cmd.get_envs().any(|(k,v)| k == CAMERA_PROBE && v.is_none()));
    }

    #[test]
    fn physical_swaps_reach_the_players_report_with_native_stick_motion() {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("crates/victory-hle/src/modules/gameinput.rs");
        fs::create_dir_all(src.parent().unwrap()).unwrap();
        let mut fixture = String::new();
        for (i, name) in ["A","B","X","Y","LEFT_SHOULDER","RIGHT_SHOULDER","VIEW","MENU",
            "LEFT_STICK","RIGHT_STICK","UP","DOWN","LEFT","RIGHT"].iter().enumerate() {
            fixture.push_str(&format!("const {name}: u32 = 1 << {i};\n"));
        }
        fixture.push_str(r#"
struct Pad { buttons: u32, left_trigger: f32, right_trigger: f32, stick: i16 }
struct Source;
impl Source {
    fn pad(&self, slot: usize) -> Option<Pad> {
        Some(Pad {buttons: A | (1 << 30), left_trigger: slot as f32 * 0.75, right_trigger: 0.375, stick: -718})
    }
}
fn main() {
    let source = Source;
    let pads: [Option<Pad>;2] = std::array::from_fn(|slot| source.pad(slot));
    let swapped = std::env::args().nth(1).as_deref() == Some("swapped");
    for (i,pad) in pads.into_iter().enumerate() {
        let pad = pad.unwrap();
        let expected = if swapped { B | if i == 1 { X } else { 0 } } else { A };
        assert_eq!(pad.buttons, expected | (1 << 30));
        assert_eq!(pad.left_trigger, if swapped { 0.0 } else { i as f32 * 0.75 });
        assert_eq!(pad.right_trigger, 0.375);
        assert_eq!(pad.stick, -718);
    }
}"#);
        fs::write(&src, &fixture).unwrap();
        let mut edit = prepare(temp.path()).unwrap().expect("physical pad reader");
        let binary = temp.path().join("pad-report.exe");
        let built = Command::new("rustc").args(["--edition=2024"]).arg(&src).arg("-o").arg(&binary).output().unwrap();
        edit.restore().unwrap();
        assert_eq!(fs::read_to_string(src).unwrap(), fixture);
        assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
        assert!(supports_button_swaps(&binary));
        let mut layout = Layout::default();
        layout.swap_pad_buttons(0, 1);
        layout.swap_pad_buttons(2, 6);
        assert!(Command::new(&binary).arg("swapped").env(PAD_BUTTONS, layout.pad_swap_argument().unwrap()).status().unwrap().success());
        assert!(Command::new(&binary).env(PAD_BUTTONS, "0000000000000000").status().unwrap().success());
        assert!(Command::new(&binary).env_remove(PAD_BUTTONS).status().unwrap().success());
    }

    // A separate Windows process calls the exact adapter compiled into a player.
    #[test]
    fn game_poll_reads_buttons_and_accumulated_mouse_across_processes() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir
            .path()
            .join("crates/victory-hle/src/modules/gameinput.rs");
        fs::create_dir_all(src.parent().unwrap()).unwrap();
        let original = r#"
#![allow(non_snake_case, non_camel_case_types)]
#[derive(Default)] struct XINPUT_GAMEPAD { wButtons:u16,bLeftTrigger:u8,bRightTrigger:u8,sThumbLX:i16,sThumbLY:i16,sThumbRX:i16,sThumbRY:i16 }
type PadState = (u16,u8,i16,i16);
fn convert(pad: &XINPUT_GAMEPAD) -> PadState { (pad.wButtons,pad.bRightTrigger,pad.sThumbLX,pad.sThumbRX) }
trait Source {fn pad(&mut self,slot:usize)->Option<PadState>;}
struct Host;
impl Source for Host {
    fn pad(&mut self, slot: usize) -> Option<PadState> { None }
}
fn main() {
    use std::io::{self,Write};
    let mut host = Host;
    println!("{:?}",host.pad(0)); io::stdout().flush().unwrap();
    if std::env::var_os("PALMVI_GAMEINPUT_V1").is_some() {
        for _ in 0..4 {
            let mut line=String::new(); io::stdin().read_line(&mut line).unwrap();
            let (b,t,x,r)=host.pad(0).unwrap();
            println!("{b} {t} {x} {r}"); io::stdout().flush().unwrap();
        }
    }
}"#;
        fs::write(&src, original).unwrap();
        let mut installed = prepare(dir.path()).unwrap().unwrap();
        let exe = dir.path().join("player.exe");
        let out = Command::new("rustc")
            .arg("--edition=2021")
            .arg(&src)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        installed.restore().unwrap();
        assert_eq!(fs::read_to_string(src).unwrap(), original);
        assert_eq!(identify(&exe), Support::Palm);
        assert_eq!(
            String::from_utf8(
                Command::new(&exe)
                    .env_remove(CHANNEL)
                    .output()
                    .unwrap()
                    .stdout
            )
            .unwrap()
            .trim(),
            "None"
        );
        let layout = Layout {
            mode: Mode::Universal,
            ..Default::default()
        };
        let mut command = Command::new(&exe);
        let Some(virtual_pad::Output::Runtime(channel, _scheme)) =
            virtual_pad::connect(&layout, &mut command, &Default::default()).unwrap()
        else {
            panic!("expected driver-free input")
        };
        let pad = super::super::pad_channel::PadReport {
            buttons: 0x1000,
            right_trigger: 255,
            thumb_lx: -23000,
            ..Default::default()
        };
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let reader = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut lines = reader.lines();
        assert_eq!(lines.next().unwrap().unwrap(), "Some((0, 0, 0, 0))");
        let mut send = child.stdin.take().unwrap();
        channel.update(&pad, Some(([0, 0], &layout)));
        writeln!(send).unwrap();
        assert_eq!(lines.next().unwrap().unwrap(), "4096 255 -23000 0");
        std::thread::sleep(std::time::Duration::from_millis(8));
        for _ in 0..3 {
            channel.update(&pad, Some(([10, 0], &layout)));
        }
        channel.update(&pad, Some(([0, 0], &layout)));
        writeln!(send).unwrap();
        let result = lines.next().unwrap().unwrap();
        assert!(
            result.starts_with("4096 255 -23000 ")
                && result
                    .split_whitespace()
                    .last()
                    .unwrap()
                    .parse::<i32>()
                    .unwrap()
                    > 0,
            "{result}"
        );
        std::thread::sleep(std::time::Duration::from_millis(24));
        channel.update(&pad, Some(([0, 0], &layout)));
        writeln!(send).unwrap();
        let released = lines.next().unwrap().unwrap();
        let axis = |line: &str| {
            line.split_whitespace()
                .last()
                .unwrap()
                .parse::<i32>()
                .unwrap()
        };
        assert!((0..axis(&result)).contains(&axis(&released)));
        channel.update(&Default::default(), None);
        writeln!(send).unwrap();
        assert_eq!(lines.next().unwrap().unwrap(), "0 0 0 0");
        assert!(child.wait().unwrap().success());
    }

    #[test]
    #[ignore = "requires a local Neptune 1.0.2 ZIP in PALMVI_INPUT_TEST_ZIP"]
    fn recognizes_packaged_player_without_running_it() {
        let zip = fs::File::open(std::env::var_os("PALMVI_INPUT_TEST_ZIP").unwrap()).unwrap();
        let mut zip = zip::ZipArchive::new(zip).unwrap();
        let mut exe = tempfile::NamedTempFile::new().unwrap();
        let mut entry = zip.by_name("victory.exe").unwrap();
        std::io::copy(&mut entry, &mut exe).unwrap();
        assert_eq!(identify(exe.path()), Support::Neptune);
        let mut cmd = Command::new(exe.path());
        let layout = Layout {
            mode: Mode::Universal,
            sensitivity: 1.25,
            schemes_enabled: false,
            ..Default::default()
        };
        assert!(virtual_pad::connect(&layout, &mut cmd, &Default::default())
            .unwrap()
            .is_none());
        assert!(cmd
            .get_envs()
            .any(|(k, v)| k == "VICTORY_MOUSE" && v == Some("1.25".as_ref())));
    }

    #[test]
    fn cursor_adapter_supports_windows_procedures_without_a_foreground_check() {
        let fixture = tempfile::tempdir().unwrap();
        let lifecycle = fixture.path().join("crates/victory-hle/src/modules/lifecycle.rs");
        fs::create_dir_all(lifecycle.parent().unwrap()).unwrap();
        let source = r#"extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    0
}
"#;
        fs::write(&lifecycle, source).unwrap();
        let mut edits = prepare_existing(fixture.path()).unwrap().unwrap();
        let patched = fs::read_to_string(&lifecycle).unwrap();
        assert!(patched.contains("PalmVI.CameraCursor.V1"));
        assert!(patched.contains("palmvi_wm::GetForegroundWindow()"));
        edits.restore().unwrap();
        assert_eq!(fs::read_to_string(lifecycle).unwrap(), source);
    }

    #[test]
    #[ignore = "requires a disposable VIctory source checkout specified by PALMVI_INPUT_TEST_CHECKOUT"]
    fn check_real_gameinput_crate() {
        let root = PathBuf::from(std::env::var_os("PALMVI_INPUT_TEST_CHECKOUT").unwrap());
        let mut adapter = prepare(&root).unwrap().expect("compatible source");
        if std::env::var_os("PALMVI_TEST_SHARED_MOUSE").is_some() {
            adapter.remove_direct().unwrap();
            let input = fs::read_to_string(root.join("crates/victory-hle/src/modules/gameinput.rs")).unwrap();
            for marker in [MOUSE_TRIAL, "super::palmvi_mouse_trial::delta(", "palmvi_mouse_trial::consumed(",
                           "if palmvi_mouse_trial::active()"] { assert!(input.contains(marker), "{marker}"); }
        }
        let mut command = if let Some(deps) = std::env::var_os("PALMVI_INPUT_TEST_DEPENDENCIES") {
            let deps = PathBuf::from(deps);
            let mut rustc = Command::new("rustc");
            rustc
                .current_dir(root.join("crates/victory-hle"))
                .args([
                    "--edition=2024",
                    "--crate-name",
                    "victory_hle",
                    "--crate-type=lib",
                    "--emit=metadata",
                    "src/lib.rs",
                    "-o",
                ])
                .arg(root.join("palmvi-check.rmeta"))
                .arg("-L")
                .arg(format!("dependency={}", deps.display()));
            for name in [
                "victory_pe",
                "windows_sys",
                "zlib_rs",
                "victory_loader",
                "victory_gpu",
                "tracing",
                "opus_pure",
                "victory_formats",
            ] {
                let files: Vec<_> = fs::read_dir(&deps)
                    .unwrap()
                    .flatten()
                    .map(|f| f.path())
                    .filter(|p| {
                        p.file_name()
                            .unwrap()
                            .to_string_lossy()
                            .starts_with(&format!("lib{name}-"))
                            && p.extension().is_some_and(|e| e == "rmeta")
                    })
                    .collect();
                assert_eq!(
                    files.len(),
                    1,
                    "Expected one matching dependency for {name}"
                );
                rustc
                    .arg("--extern")
                    .arg(format!("{name}={}", files[0].display()));
            }
            rustc
        } else {
            let mut cargo = Command::new("cargo");
            cargo
                .current_dir(&root)
                .args(["check", "--locked", "--offline", "-p", "victory-hle"]);
            cargo
        };
        let out = command.output().unwrap();
        adapter.restore().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
