use crate::source_edit::SourceEdit;
use std::path::Path;

const RUNTIME: &str = "crates/victory-hle/src/runtime.rs";
const XGAME: &str = "crates/victory-hle/src/modules/xgame.rs";
const START: &str = "pub fn set_main_image(base: usize) {";
const READ_NAME: &str = "let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();";

pub(super) fn prepare(root: &Path) -> Result<Vec<SourceEdit>, String> {
    let startup = format!(
        "// PalmVI vehicle event diagnostics\n{}\n{START}\n    palmvi_vehicle_events::start();",
        include_str!("../../data/palmvi_vehicle_events.rs")
    );
    let Some(runtime) = SourceEdit::edit(
        root,
        RUNTIME,
        "// PalmVI vehicle event diagnostics",
        startup,
        START,
        |s| s.find(START),
    )?
    else {
        return Ok(vec![]);
    };
    let event = SourceEdit::insert(
        root, XGAME, "// PalmVI vehicle event name",
        "\n        // PalmVI vehicle event name\n        crate::runtime::palmvi_vehicle_events::observe(&name);".into(),
        |s| {
            let start = s.find("extern \"system\" fn write_event(")?;
            let body = &s[start..start + s[start..].find("\n}")?];
            let anchor = body.find(READ_NAME)? + READ_NAME.len();
            body[anchor..].trim_start().starts_with("tracing::debug!(%name, \"game event dropped\");")
                .then_some(start + anchor)
        },
    )?;
    if let Some(event) = event {
        return Ok(vec![runtime, event]);
    }
    // Neither the startup heartbeat nor the event adapter is useful alone.
    let mut runtime = runtime;
    runtime.restore()?;
    Ok(vec![])
}

#[test]
fn source_adapter_is_atomic_and_diagnostics_are_private_and_bounded() {
    use std::{fs, process::Command};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let runtime = root.join(RUNTIME);
    let xgame = root.join(XGAME);
    fs::create_dir_all(xgame.parent().unwrap()).unwrap();
    let original = "pub fn set_main_image(base: usize) { let _ = base; }";
    fs::write(&runtime, original).unwrap();
    fs::write(&xgame, "// incompatible event API").unwrap();
    assert!(prepare(root).unwrap().is_empty());
    assert_eq!(fs::read_to_string(&runtime).unwrap(), original);
    let provider = r#"use std::ffi::{c_char, CStr};
pub fn sample(name: &CStr) { write_event(name.as_ptr()); }
extern "system" fn write_event(name: *const c_char) {
    if !name.is_null() {
        let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();
        tracing::debug!(%name, "game event dropped");
    }
}"#;
    fs::write(&xgame, provider).unwrap();
    let edits = prepare(root).unwrap();
    assert_eq!(edits.len(), 2);
    let main = root.join("main.rs");
    fs::write(
        &main,
        r#"
extern crate self as tracing;
#[macro_export] macro_rules! debug { ($($arg:tt)*) => {} }
#[path="crates/victory-hle/src/runtime.rs"] mod runtime;
#[path="crates/victory-hle/src/modules/xgame.rs"] mod xgame;
fn main() {
    runtime::set_main_image(0);
    runtime::set_main_image(1);
    if std::env::args().any(|a| a == "events") {
        xgame::sample(c"Player_Entered_Vehicle");
        for _ in 0..20 { xgame::sample(c"unrelated_name"); }
        xgame::sample(c"user@example.com");
    }
}
"#,
    )
    .unwrap();
    let player = root.join("test-xgame.exe");
    let out = Command::new("rustc")
        .arg("--edition=2024")
        .arg(&main)
        .arg("-o")
        .arg(&player)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    drop(edits);
    assert_eq!(fs::read_to_string(&runtime).unwrap(), original);
    assert_eq!(fs::read_to_string(&xgame).unwrap(), provider);
    let run = |enabled: bool, events: bool| {
        let mut cmd = Command::new(&player);
        cmd.env_remove("PALMVI_VEHICLE_EVENTS_V1");
        if enabled {
            cmd.env("PALMVI_VEHICLE_EVENTS_V1", "1");
        }
        if events {
            cmd.arg("events");
        }
        let result = cmd.output().unwrap();
        assert!(result.status.success());
        String::from_utf8(result.stderr).unwrap()
    };
    assert!(run(false, true).is_empty());
    let ready = run(true, false);
    assert_eq!(ready.lines().count(), 1);
    assert!(ready.contains("observer ready"));
    let log = run(true, true);
    assert!(log.contains("Player_Entered_Vehicle, occurrence 1"));
    assert_eq!(log.lines().filter(|s| s.contains("event #1,")).count(), 16);
    assert!(log.contains("event #2, occurrence 1"));
    assert!(log.contains("sample limit reached"));
    assert!(!log.contains("unrelated_name") && !log.contains("user@example.com"));
}
