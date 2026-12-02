use std::{io::Write, path::{Path, PathBuf}, process::{Command, Stdio}};
use crate::{controller::{Layout, Mode, Scheme}, Launch, OutputResolution};

pub(super) fn supported(root: &Path) -> bool {
    root.join(".darner-root").is_file() && root.join("apps/darner/src/play.rs").is_file()
}

pub(super) fn home(repo: &str) -> PathBuf {
    crate::workspace().join("data").join(crate::slug(repo)).join("darner")
}

pub(super) fn tool(exe: &Path, root: &Path, repo: &str) -> Command {
    let mut command = Command::new(exe);
    command.current_dir(root).stdin(Stdio::null());
    if supported(root) {
        command.env("DARNER_HOME", home(repo));
    }
    command
}

pub(super) fn data(command: &mut Command, path: &Path) {
    command.env("VICTORY_DATA_DIR", path).env("DARNER_DATA_DIR", path);
}

const BINDINGS: [(&str, usize); 20] = [
    ("A", 0), ("B", 1), ("X", 2), ("Y", 3), ("LB", 4), ("RB", 5),
    ("LT", 6), ("RT", 7), ("View", 8), ("Menu", 9), ("LS", 10), ("RS", 11),
    ("DpadUp", 12), ("DpadDown", 13), ("DpadLeft", 14), ("DpadRight", 15),
    ("MoveUp", 16), ("MoveDown", 17), ("MoveLeft", 18), ("MoveRight", 19),
];

fn write_bindings(layout: &Layout, home: &Path) -> Result<PathBuf, String> {
    let write = || -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(home)?;
        let path = home.join("palmvi-bindings.ini");
        let mut file = tempfile::NamedTempFile::new_in(home)?;
        for (name, control) in BINDINGS {
            let key = layout.key_for(Scheme::Walking, control);
            if (1..255).contains(&key) {
                writeln!(file, "{name} = 0x{key:02X}")?;
            }
        }
        file.persist(&path)?;
        Ok(path)
    };
    write().map_err(|error| format!("Could not prepare PalmVI's Darner key bindings: {error}"))
}

pub(super) fn input(base: Command, layout: &Layout, home: &Path) -> Result<Command, String> {
    if layout.mode != Mode::Universal { return Ok(base); }
    let file = write_bindings(layout, home)?;
    // Darner reads CLI settings after its saved F1 values. Keep game arguments after `--`.
    let args: Vec<_> = base.get_args().collect();
    let end = args.iter().position(|arg| *arg == "--").unwrap_or(args.len());
    let mut setting = std::ffi::OsString::from("DARNER_MNK_BINDINGS=");
    setting.push(file);
    let mut command = crate::child_command(&base);
    command.stdin(Stdio::null()).args(&args[..end])
        .args(["--set", "DARNER_MNK=1", "--set", "DARNER_CONTROLS=keyboard"])
        .arg("--set").arg(setting).args(&args[end..]);
    Ok(command)
}

pub(super) fn command(exe: &Path, root: &Path, repo: &str, launch: &Launch) -> Result<Command, String> {
    let mut command = tool(exe, root, repo);
    command.env("PALMVI_DARNER_SESSION", "1").arg("play").arg(launch.game_dir.join(crate::EXE_NAME));
    let box_dir = crate::workspace();
    let slug = crate::slug(repo);
    let cache = launch.shader_cache.as_ref().cloned().unwrap_or_else(|| box_dir.join("cache").join(&slug));
    data(&mut command, &box_dir.join("data").join(slug));
    command.env("DARNER_GAME_DIR", &launch.game_dir).env("DARNER_CACHE_DIR", &cache)
        .env("VICTORY_CACHE_DIR", cache);
    let mut series_s = launch.graphics_override && launch.series_s;
    let mut args = launch.program_args.iter();
    let mut native_args = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--console" || arg.starts_with("--console=") {
            let value = arg.strip_prefix("--console=").or_else(|| args.next().map(String::as_str));
            match value {
                Some("series-s") => series_s = true,
                Some("series-x") => series_s = false,
                _ => return Err("Expected --console series-s or series-x.".into()),
            }
        } else {
            native_args.push(arg.as_str());
        }
    }
    let has = |flag| native_args.iter().any(|arg| arg.split('=').next() == Some(flag));
    if series_s && !has("--series-s") { command.arg("--series-s"); }
    if launch.graphics_override && !has("--res") {
        match launch.output {
            OutputResolution::P1080 => { command.args(["--res", "1080to1440"]); }
            OutputResolution::P2160 => { command.args(["--res", "4k"]); }
            _ => {}
        }
    }
    if launch.warm_first && !has("--preload") { command.arg("--preload"); }
    command.args(native_args);
    for (key, value) in launch.extra.lines().filter_map(|line| line.split_once('=')) {
        let key = key.trim();
        if key.starts_with("DARNER_") && !matches!(key, "DARNER_HOME" | "DARNER_GAME_DIR" | "DARNER_CACHE_DIR" | "DARNER_DATA_DIR" | "DARNER_MENU_FILE") {
            command.arg("--set").arg(format!("{key}={}", value.trim()));
        }
    }
    Ok(command)
}

pub(super) fn warm_command(base: &Command, game: &Path) -> Command {
    let mut command = crate::child_command(base);
    command.arg("preload").arg(game.join(crate::EXE_NAME));
    command
}

#[test]
fn native_launch_uses_darner_paths() {
    let mut saved = crate::Saved::default();
    let dir = tempfile::tempdir().unwrap();
    saved.game_dir = dir.path().display().to_string();
    let repo = "https://codeberg.org/TrustNo1-Coder/Darner.git";
    let mut launch = saved.launch(repo, false);
    launch.shader_cache = Some(PathBuf::from("cache test"));
    launch.program_args = vec!["--console=series-s".into()];
    let command = command(Path::new("darner.exe"), dir.path(), repo, &launch).unwrap();
    assert_eq!(command.get_args().next().unwrap(), "play");
    assert!(command.get_args().any(|arg| arg == "--series-s"));
    assert_eq!(crate::launch_folder(&command, "DARNER_CACHE_DIR"), Some(dir.path().join("cache test")));
    assert_eq!(crate::launch_folder(&command, "DARNER_DATA_DIR"), crate::launch_folder(&command, "VICTORY_DATA_DIR"));
}

#[test]
fn automatic_input_passes_profile_keys_after_f1_overrides_without_touching_darner_keys() {
    let root = tempfile::tempdir().unwrap();
    let native_file = root.path().join("bindings.ini");
    std::fs::write(&native_file, "Y = F\n").unwrap();
    let mut layout = Layout { mode: Mode::Universal, ..Default::default() };
    layout.virtual_bindings.insert("Y".into(), b'G');
    layout.driving_bindings.insert("Y".into(), b'H');
    let mut base = Command::new("darner.exe");
    base.args(["play", "game.exe", "--set", "DARNER_MNK=0", "--", "--game-flag"]);
    let command = input(base, &layout, root.path()).unwrap();
    let args: Vec<_> = command.get_args().map(|arg| arg.to_string_lossy()).collect();
    assert!(args[5..].iter().any(|arg| arg == "DARNER_MNK=1"));
    assert_eq!(&args[args.len() - 2..], ["--", "--game-flag"]);
    let path = args.iter().find_map(|arg| arg.strip_prefix("DARNER_MNK_BINDINGS=")).unwrap();
    let bindings = std::fs::read_to_string(path).unwrap();
    assert!(bindings.lines().any(|line| line == "Y = 0x47"));
    assert!(bindings.lines().any(|line| line == "RT = 0x01"));
    assert_eq!(std::fs::read_to_string(native_file).unwrap(), "Y = F\n");
    layout.mode = Mode::Native;
    let native = input(Command::new("darner.exe"), &layout, root.path()).unwrap();
    assert_eq!(native.get_args().count(), 0);
}
