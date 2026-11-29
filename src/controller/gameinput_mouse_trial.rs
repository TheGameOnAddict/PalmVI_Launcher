use crate::source_edit::SourceEdit;
use std::{fs, path::Path};

const INPUT: &str = "crates/victory-hle/src/modules/gameinput.rs";

pub(super) fn prepare(root: &Path) -> Result<Vec<SourceEdit>, String> {
    let path = root.join(INPUT);
    if !path.is_file() { return Ok(Vec::new()); }
    let source = fs::read_to_string(&path).map_err(|e|e.to_string())?;
    const HOST: &str = "impl Source for Host {";
    const MOUSE: &str = "fn mouse(&mut self) -> Option<MouseState> {";
    const GET: &str = "if let Value::Mouse(state) = &reading(this).value && !out.is_null() {";
    const PAD: &str = "Value::Pad(state) if !out.is_null() => {";
    let Some((_, host)) = source.split_once(HOST) else { return Ok(vec![]); };
    if ![MOUSE, "super::apply_mouse_sample(&mut self.mouse,", "victory_gpu::SETTINGS_MENU_OPEN"].iter().all(|s| host.contains(s))
        || ![GET, PAD, "position_x: i64", "position_y: i64", "right_x: f32", "right_y: f32"].iter().all(|s| source.contains(s)) {
        return Ok(vec![]);
    }
    let mut edits = Vec::new();
    // Feature-detect the hub where both the stand-in and physical pads are published.
    // A player with a different device topology still gets the ordinary comparison.
    const MOUSE_UPDATE: &str = "self.update(devices, MOUSE, mouse.map(Value::Mouse), now, &mut events);";
    const LOOKUP: &str = "match hub(this).devices.iter().find(|d| d.info.id == *id";
    let supports_mouse_only = source.matches(MOUSE_UPDATE).count() == 1
        && source.matches(LOOKUP).count() == 1
        && ["let stand = self.stand.pad(&keys, mouse, !any_pad, now);",
            "self.update(devices, slot, pad.map(Value::Pad), now, &mut events);",
            "self.update(devices, FALLBACK, Some(Value::Pad(pad)), now, &mut events);",
            "self.update(devices, KEYBOARD, Some(Value::Keys(keys)), now, &mut events);",
            "slots: Default::default()", "fn focused() -> bool",
            "unsafe { GetAsyncKeyState(vk) }", "let hub = Hub::new(source, one_pad());",
            "fn find_by_id(this: This, id: *const [u8; 32], out: Out) -> HRESULT {",
            "const KEYBOARD: usize = PADS + 1;", "const MOUSE: usize = PADS + 2;",
            "None => fail(out, DEVICE_NOT_FOUND),"]
            .iter().all(|anchor| source.contains(anchor));
    let mouse_buttons = if supports_mouse_only {
        let marker = "// PalmVI keyboard and mouse only from startup";
        let block = format!("\n{marker}\n{}", r#"
        #[cfg(windows)]
        if palmvi_mouse_trial::mouse_only_startup("PALMVI_MOUSE_ONLY_STARTUP_V1") {
            // All slots begin disconnected. No pad (host or fallback) is published
            // at any point during this session, including the initial enumeration.
            self.update(devices, KEYBOARD, Some(Value::Keys(keys)), now, &mut events);
            return events;
        }
"#);
        let Some(edit) = SourceEdit::insert(root, INPUT, marker, block,
            |s| s.find(MOUSE_UPDATE).map(|at| at + MOUSE_UPDATE.len()))?
        else { return Ok(Vec::new()); };
        edits.push(edit);
        let marker = "// PalmVI hide stored pad identifiers in the mouse-only test";
        let block = format!("\n{marker}\n{}", r#"
    #[cfg(windows)]
    if palmvi_mouse_trial::mouse_only_startup("PALMVI_MOUSE_ONLY_STARTUP_V1") &&
        hub(this).devices[..KEYBOARD].iter().any(|d| d.info.id == *id) {
        return fail(out, DEVICE_NOT_FOUND);
    }
"#);
        let Some(edit) = SourceEdit::insert(root, INPUT, marker, block, |s| s.find(LOOKUP))?
        else { return Ok(Vec::new()); };
        edits.push(edit);
        r#"if super::palmvi_mouse_trial::mouse_only_startup("PALMVI_MOUSE_ONLY_STARTUP_V1") {
                        // Poll the same native buttons as the upstream mouse. Other
                        // comparisons still deliver clicks through the mapped pad.
                        super::palmvi_mouse_trial::pointer_buttons(focused() && !menu, |vk| (unsafe { GetAsyncKeyState(vk) }) < 0)
                    } else { 0 }"#
    } else { "0" };
    let changes = [
        ("// PalmVI startup mouse device", MOUSE, r#"
            #[cfg(windows)] {
                let menu = victory_gpu::SETTINGS_MENU_OPEN.load(std::sync::atomic::Ordering::Relaxed);
                if let Some(delta) = super::palmvi_mouse_trial::delta([self.mouse.position_x, self.mouse.position_y], menu) {
                    let buttons = $MOUSE_BUTTONS;
                    return Some(super::apply_mouse_sample(&mut self.mouse, delta, buttons, menu));
                }
            }
"#),
        ("// PalmVI mouse-device read receipt", GET, r#"
            #[cfg(windows)] palmvi_mouse_trial::consumed([state.position_x, state.position_y]);
"#),
        ("// PalmVI mouse-only look", PAD, r#"
            #[cfg(windows)] if palmvi_mouse_trial::active() {
                let mut centered = *state;
                centered.right_x = 0.0; centered.right_y = 0.0;
                unsafe { out.write(centered); }
                return true;
            }
"#),
    ];
    for (marker, anchor, code) in changes {
        let code = code.replace("$MOUSE_BUTTONS", mouse_buttons);
        let edit = SourceEdit::insert(root, INPUT, marker, format!("\n{marker}\n{code}"), |s| {
            let start = if anchor == MOUSE { s.find(HOST)? } else { 0 };
            let scope = if anchor == MOUSE { s[start..].split("\n    }").next()? } else { &s[start..] };
            let (prefix, rest) = scope.split_once(anchor)?;
            (!rest.contains(anchor)).then_some(start + prefix.len() + anchor.len())
        })?;
        let Some(edit) = edit else { return Ok(vec![]); };
        edits.push(edit);
    }
    // Install optional diagnostics only for host versions with these signatures.
    for (function, mask) in [("current_reading", "kind"), ("next_reading", "kind"),
                             ("register_device", "kind"), ("register_reading", "_kind")] {
        let signature = format!("extern \"system\" fn {function}(");
        let marker = match function {
            "current_reading" => "// PalmVI current mouse request",
            "next_reading" => "// PalmVI next mouse request",
            "register_device" => "// PalmVI mouse device subscription",
            _ => "// PalmVI mouse reading subscription",
        };
        let block = format!("\n{marker}\n#[cfg(windows)] if {mask} & MOUSE_KIND != 0 && palmvi_mouse_trial::enabled() {{ static FIRST: std::sync::Once = std::sync::Once::new(); FIRST.call_once(|| eprintln!(\"PalmVI GameInput mouse: {function} requested mask {{:#x}}\", {mask})); }}\n");
        if let Some(edit) = SourceEdit::insert(root, INPUT, marker, block, |s| {
            let start = s.find(&signature)? + signature.len();
            let (params, _) = s[start..].split_once(") -> HRESULT {")?;
            (!params.contains('}') && params.lines().any(|p|p.trim() == format!("{mask}: u32,")))
                .then_some(start + params.len() + ") -> HRESULT {".len())
        })? { edits.push(edit); }
    }
    let module = SourceEdit::insert(root, INPUT, "// PalmVI's cooperative mouse-device comparison.",
        format!("\n{}\n", include_str!("../../data/palmvi_gameinput_mouse.rs")), |s| Some(s.len()))?;
    if let Some(module) = module { edits.push(module); Ok(edits) } else { Ok(vec![]) }
}

// Run against a disposable, full Azter workspace set with PALMVI_INPUT_TEST_CHECKOUT.
// Each invocation below creates its own device hub in a fresh test process.
#[cfg(all(windows, test))]
#[test]
#[ignore = "requires a staged Azter checkout and its locked build dependencies"]
fn check_cold_start_device_topology() {
    use std::{path::PathBuf, process::Command};
    let root = PathBuf::from(std::env::var_os("PALMVI_INPUT_TEST_CHECKOUT").unwrap());
    let path = root.join(INPUT);
    let original = fs::read(&path).unwrap();
    let edits = prepare(&root).unwrap();
    assert!(fs::read_to_string(&path).unwrap().contains("mouse_only_startup(\"PALMVI_MOUSE_ONLY_STARTUP_V1\")"));
    let fixture = SourceEdit::insert(
        &root, INPUT, "// PalmVI regression fixture for an isolated Azter",
        include_str!("../../tools/camera-action/test_mouse_topology.inc").to_owned() + "\n",
        |source| source.find("    fn fake() ->"),
    ).unwrap().unwrap();
    let target = tempfile::tempdir().unwrap();
    let token = "136db20ce974d86b97a2f1864006e8a5";
    for (case, capture, topology) in [
        ("off", None, None), ("legacy", Some(token), None),
        ("mismatch", Some(token), Some("6ff86bfd5717777cf5959fa67d66e253")),
        ("invalid", Some("invalid"), Some("invalid")), ("only", Some(token), Some(token)),
    ] {
        let mut command = Command::new("cargo");
        command.current_dir(&root)
            .args(["test", "--offline", "--locked", "-p", "victory-hle", "--lib", "palmvi_startup_topology"])
            .env("CARGO_TARGET_DIR", target.path()).env("CARGO_INCREMENTAL", "0")
            .env("CARGO_PROFILE_TEST_DEBUG", "0").env("PALMVI_TEST_TOPOLOGY", case)
            .env_remove("PALMVI_GAMEINPUT_MOUSE_TRIAL_V1").env_remove("PALMVI_MOUSE_ONLY_STARTUP_V1");
        if let Some(value) = capture { command.env("PALMVI_GAMEINPUT_MOUSE_TRIAL_V1", value); }
        if let Some(value) = topology { command.env("PALMVI_MOUSE_ONLY_STARTUP_V1", value); }
        assert!(command.status().unwrap().success(), "{case}");
    }
    drop(fixture);
    drop(edits);
    assert_eq!(fs::read(path).unwrap(), original);
}
