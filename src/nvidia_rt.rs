//! The Windows source build of the NVIDIA fork has its own `play` entry point.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::{Launch, OutputResolution, EXE_NAME};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum FramegenStartup {
    #[default]
    BuildDefault,
    Prepare,
    OnDemand,
}

impl FramegenStartup {
    pub(super) const ALL: [Self; 3] = [Self::BuildDefault, Self::Prepare, Self::OnDemand];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::BuildDefault => "Build default",
            Self::Prepare => "Prepare at startup",
            Self::OnDemand => "On demand",
        }
    }

    fn flag(self, root: &Path, exe: &Path, args: &[String]) -> Option<&'static str> {
        if self == Self::BuildDefault || args.iter().take_while(|s| s.as_str() != "--").any(|s|
            matches!(s.split('=').next(), Some("--framegen" | "--framegen-ready" | "--no-framegen-ready"))) {
            return None;
        }
        // Earlier native players prepared by default and only declared the negative
        // flag. Both checkout and installed player must advertise an explicit flag.
        let (field, flag, needle): (_, _, &[u8]) = match self {
            Self::Prepare => ("framegen_ready: bool,", "--framegen-ready", b"--framegen-ready"),
            Self::OnDemand => ("no_framegen_ready: bool,", "--no-framegen-ready", b"no-framegen-ready"),
            Self::BuildDefault => return None,
        };
        let source = std::fs::read_to_string(root.join("apps/victory/src/play.rs")).ok()?;
        if !source.lines().any(|line| line.trim() == field) {
            return None;
        }
        use std::io::Read;
        let mut file = std::fs::File::open(exe).ok()?;
        let mut chunk = [0u8; 65536];
        let mut carry = 0;
        loop {
            let read = file.read(&mut chunk[carry..]).ok()?;
            if read == 0 { return None; }
            let len = carry + read;
            if memchr::memmem::find(&chunk[..len], needle).is_some() { return Some(flag); }
            carry = len.min(needle.len() - 1);
            chunk.copy_within(len - carry..len, 0);
        }
    }
}

pub(super) fn supported(root: &Path) -> bool {
    root.join("Get-NVIDIA-DLSS.cmd").is_file()
        && root.join("PLAY.cmd").is_file()
        && root.join("apps/victory/src/play.rs").is_file()
}

/// NVIDIA's original fork ships the F1-aware native command without Kemerd's Fast wrapper.
pub(super) fn has_overlay_player(root: &Path) -> bool {
    root.join("Get-NVIDIA-DLSS.cmd").is_file()
        && root.join("scripts/play-foxhound.ps1").is_file()
        && root.join("apps/victory/src/play.rs").is_file()
}

// Read only the literal --set pairs from the upstream recommended Fast preset.
// No batch commands or substitutions are evaluated.
pub(super) fn fast_switches(script: &str) -> Result<BTreeMap<String, String>, String> {
    let mut lines = script.lines().map(str::trim);
    if !lines.any(|line| line.eq_ignore_ascii_case(":fast")) {
        return Err("The installed PLAY.cmd has no recognized Fast preset.".into());
    }
    let mut settings = BTreeMap::new();
    for line in lines.take_while(|s| !s.starts_with(':') && !s.eq_ignore_ascii_case("exit /b 0")) {
        if line.is_empty() || line.starts_with("rem ") {
            continue;
        }
        let args = line
            .strip_prefix("set \"ARGS=!ARGS! ")
            .and_then(|s| s.strip_suffix('"'))
            .ok_or("Unrecognized command in the installed PLAY.cmd Fast preset.")?;
        let mut words = args.split_whitespace();
        while let Some(flag) = words.next() {
            let pair = words.next().and_then(|s| s.split_once('='));
            let Some((key, value)) = pair.filter(|(k, v)| {
                flag == "--set"
                    && k.starts_with("VICTORY_")
                    && k.bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                    && !v.is_empty()
                    && v.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            }) else {
                return Err("Unrecognized switch in the installed PLAY.cmd Fast preset.".into());
            };
            settings.insert(key.to_owned(), value.to_owned());
        }
    }
    if settings.is_empty() {
        return Err("The installed PLAY.cmd Fast preset is empty.".into());
    }
    Ok(settings)
}

fn legacy_foxhound_menu(
    root: &Path,
    settings: &BTreeMap<String, String>,
    overrides: &BTreeMap<String, String>,
) -> Option<String> {
    let source = std::fs::read_to_string(root.join("apps/victory/src/play.rs")).ok();
    let home = if source.as_ref().is_none_or(|text| text.contains("victory_core::config::home_override()")) {
        overrides
            .get("VICTORY_HOME")
            .or_else(|| settings.get("VICTORY_HOME"))
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("VICTORY_HOME").map(PathBuf::from))
            .filter(|p| !p.as_os_str().is_empty())
    } else {
        None
    }
    .or_else(|| std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("victory")))?;
    std::fs::read_to_string(root.join(home).join("victory-settings.txt")).ok()
}

pub(super) fn command(
    exe: &Path,
    root: &Path,
    repo: &str,
    launch: &Launch,
) -> Result<Command, String> {
    let mut settings = BTreeMap::new();
    if supported(root) {
        if !launch.nvidia_plain {
            let script = std::fs::read_to_string(root.join("PLAY.cmd"))
                .map_err(|e| format!("Reading PLAY.cmd: {e}"))?;
            settings = fast_switches(&script)?;
        }
        for (key, value) in [("VICTORY_PIPELINE_SAMPLER_TABLE", "1"), ("VICTORY_HDR", "0"), ("VICTORY_REFLEX", "boost")] {
            settings.insert(key.into(), value.into());
        }
    }
    settings.insert("VICTORY_FULLSCREEN".into(), if launch.fullscreen { "1" } else { "0" }.into());
    // The native player accepts zero to skip its first-run frame-generation workaround.
    // Keep explicit project switches and command-line overrides authoritative.
    settings.entry("VICTORY_WARMUP_RESTART".into()).or_insert_with(|| "0".into());
    let mut cmd = Command::new(exe);
    cmd.current_dir(root)
        .stdin(Stdio::null())
        .arg("play")
        .arg(launch.game_dir.join(EXE_NAME));
    let ws = crate::workspace();
    cmd.env("VICTORY_GAME_DIR", &launch.game_dir)
        .env(
            "VICTORY_CACHE_DIR",
            ws.join("cache").join(crate::slug(repo)),
        )
        .env("VICTORY_DATA_DIR", ws.join("data").join(crate::slug(repo)));
    let split = launch.args.iter().position(|arg| arg == "--").unwrap_or(launch.args.len());
    let (runner_args, game_args) = launch.args.split_at(split);
    let has = |flag: &str| runner_args.iter().any(|arg| arg.split('=').next() == Some(flag));
    if launch.series_s && !has("--series-s") && !has("--console") {
        cmd.arg("--series-s");
    }
    if !has("--res") {
        match launch.output {
            OutputResolution::P1080 => { cmd.args(["--res", "1080to1440"]); }
            OutputResolution::P2160 => { cmd.args(["--res", "4k"]); }
            OutputResolution::P720 if !launch.series_s => return Err("For 720p select the Series S profile in Graphics. This build has no Series X 720p mode.".into()),
            OutputResolution::P936 => return Err("This build has no 936p mode. Choose Game default, 1080p, 1440p or 4K in Graphics.".into()),
            _ => {}
        }
    }
    let sdk = root.join("nvidia-sdk/Streamline/bin/x64");
    if std::env::var_os("VICTORY_STREAMLINE_DIR").is_none()
        && sdk.join("sl.interposer.dll").is_file()
    {
        cmd.env("VICTORY_STREAMLINE_DIR", sdk);
    }
    // A fork's native player may use a different baseline than its PowerShell preset.
    let foxhound = launch.foxhound_defaults && has_overlay_player(root);
    let script_defaults = if foxhound {
        let source = std::fs::read_to_string(root.join("scripts/play-foxhound.ps1")).map_err(|e| e.to_string())?;
        crate::script_preset::parse(&source)?.0
    } else {
        String::new()
    };
    let defaults: BTreeMap<_, _> = script_defaults.lines().filter_map(|line| line.split_once('=')).collect();
    for line in launch.extra.lines() {
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if key.starts_with("VICTORY_") {
                settings.insert(key.into(), value.trim().into());
            }
        }
    }
    // Normalize native --set overrides too, so warm-up sees exactly the same switches
    // and a selected save can still override VICTORY_DATA_DIR at the final launch step.
    let mut native_args = Vec::new();
    let mut overrides = BTreeMap::new();
    let mut args = runner_args.iter();
    while let Some(arg) = args.next() {
        if arg == "--console" || arg.starts_with("--console=") {
            let console = arg.strip_prefix("--console=").or_else(|| args.next().map(String::as_str));
            match console {
                Some("series-s") if !has("--series-s") => native_args.push("--series-s"),
                Some("series-x" | "series-s") => {}
                _ => return Err("Expected --console series-s or series-x.".into()),
            }
            continue;
        }
        let value = if arg == "--set" {
            Some(
                args.next()
                    .ok_or("--set needs a VICTORY_NAME=value pair.")?
                    .as_str(),
            )
        } else {
            arg.strip_prefix("--set=")
        };
        if let Some(value) = value {
            let (key, value) = value
                .split_once('=')
                .ok_or("--set needs a VICTORY_NAME=value pair.")?;
            if !key.starts_with("VICTORY_")
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            {
                return Err(format!("Invalid VIctory switch name: {key}"));
            }
            overrides.insert(key.into(), value.into());
        } else {
            native_args.push(arg.as_str());
        }
    }
    let catalog = crate::f1_menu::settings::installed(exe);
    let menu = if let Some(catalog) = &catalog {
        let path = crate::f1_menu::settings::profile(repo);
        let old = crate::f1_menu::settings::legacy(catalog);
        crate::f1_menu::settings::initialize(&path, old.as_deref())
            .map_err(|e| format!("Preparing this project's F1 settings: {e}"))?;
        cmd.env(crate::f1_menu::settings::PROFILE_ENV, &path);
        Some(std::fs::read_to_string(path).map_err(|e| format!("Reading this project's F1 settings: {e}"))?)
    } else {
        legacy_foxhound_menu(root, &settings, &overrides)
    };
    if let Some(text) = menu {
        let saved = crate::f1_menu::settings::values(text.trim_start_matches('\u{feff}'));
        settings.retain(|key, value| {
            let defaults_to_menu = defaults.get(key.as_str()).copied() == Some(value.as_str())
                || catalog.as_ref().map_or(true, |catalog| catalog.settings.iter().any(|row| row.key == *key));
            !defaults_to_menu || !saved.contains_key(key.as_str())
        });
    }
    // Explicit command-line --set remains the last word.
    settings.extend(overrides);
    for (key, value) in settings {
        cmd.env(&key, &value); // Also applied to the separate warm-up commands.
        if !matches!(
            key.as_str(),
            "VICTORY_CONFIG"
                | "VICTORY_GAME_DIR"
                | "VICTORY_CACHE_DIR"
                | "VICTORY_DATA_DIR"
                | "VICTORY_FIDELITYFX_DIR"
                | "VICTORY_STREAMLINE_DIR"
                | "VICTORY_LOG"
        ) {
            cmd.arg("--set").arg(format!("{key}={value}"));
        }
    }
    if let Some(flag) = launch.framegen_startup.flag(root, exe, runner_args) {
        cmd.arg(flag);
    }
    cmd.args(native_args).args(game_args);
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_policy_follows_project_overrides_and_the_players_supported_flags() {
        use FramegenStartup::{BuildDefault, OnDemand, Prepare};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = root.join("apps/victory/src");
        std::fs::create_dir_all(&source).unwrap();
        let source = source.join("play.rs");
        let exe = root.join("victory.exe");
        std::fs::write(&source, "framegen_ready: bool,\nno_framegen_ready: bool,").unwrap();
        let mut bytes = vec![0; 65531];
        bytes.extend_from_slice(b"--framegen-ready\x00no-framegen-ready");
        std::fs::write(&exe, bytes).unwrap();
        let saved: crate::Saved = serde_json::from_str("{}").unwrap();
        assert_eq!(saved.launch("test/one", false).framegen_startup, BuildDefault);
        let mut saved = crate::Saved { framegen_startup: Prepare, ..saved };
        assert_eq!(saved.launch("test/one", false).framegen_startup, Prepare);
        saved.project_launch.entry("test/one".into()).or_default().framegen_startup = Some(OnDemand);
        assert_eq!(saved.launch("test/one", false).framegen_startup, OnDemand);
        assert_eq!(saved.launch("test/two", false).framegen_startup, Prepare);
        assert_eq!(Prepare.flag(root, &exe, &[]), Some("--framegen-ready"));
        assert_eq!(OnDemand.flag(root, &exe, &[]), Some("--no-framegen-ready"));
        assert_eq!(BuildDefault.flag(root, &exe, &[]), None);
        for explicit in ["--framegen=2", "--no-framegen-ready", "--framegen-ready"] {
            assert_eq!(Prepare.flag(root, &exe, &[explicit.into()]), None);
        }
        // An older executable remains installed while the checkout has been updated.
        std::fs::write(&exe, "--no-framegen-ready").unwrap();
        assert_eq!(Prepare.flag(root, &exe, &[]), None);
        assert_eq!(OnDemand.flag(root, &exe, &[]), Some("--no-framegen-ready"));
        // A source declaration for only the negative flag must not match the positive one.
        std::fs::write(&source, "no_framegen_ready: bool,").unwrap();
        std::fs::write(&exe, "--framegen-ready --no-framegen-ready").unwrap();
        assert_eq!(Prepare.flag(root, &exe, &[]), None);
    }

    #[test]
    fn original_nvidia_source_uses_native_play_without_the_fast_wrapper() {
        let root = std::env::temp_dir().join(format!("palmvi-overlay-source-{}", std::process::id()));
        for folder in ["scripts", "apps/victory/src"] { std::fs::create_dir_all(root.join(folder)).unwrap(); }
        for marker in ["Get-NVIDIA-DLSS.cmd", "apps/victory/src/play.rs", "scripts/play-foxhound.ps1"] {
            std::fs::write(root.join(marker), []).unwrap();
        }
        let p = crate::Project { name: "Overlay fixture".into(), repo: "local/overlay-test".into(), branch: None,
            gpu: vec![], fps: None, render: None, verified: false, summary: String::new(), custom: true,
            local_exe: Some(root.join("victory.exe").display().to_string()), archive_exe: None };
        let mut l = crate::Saved::default().launch(&p.repo, false);
        l.args = vec!["--console".into(), "series-s".into(), "--dlss".into(), "balanced".into()];
        let command = crate::game_command(&root.join("victory.exe"), &p, &l, None).unwrap();
        let args: Vec<_> = command.get_args().map(|s| s.to_string_lossy()).collect();
        assert_eq!(args[0], "play");
        assert!(args.iter().any(|s| s == "--series-s"));
        assert!(args.iter().any(|s| s == "balanced"));
        assert!(args.windows(2).any(|pair| pair == ["--set", "VICTORY_WARMUP_RESTART=0"]));
        assert!(!args.iter().any(|s| s.contains("VICTORY_REFLEX") || s == "--console"));
        assert_eq!(crate::detect_build_profile(&root), "release");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn explicit_restart_timer_is_passed_once_and_arguments_take_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exe = root.join("victory.exe");
        let mut launch = crate::Saved::default().launch("local/overlay-test", false);
        launch.extra = "VICTORY_WARMUP_RESTART=30".into();
        for (args, expected) in [
            (vec![], "30"),
            (vec!["--set=VICTORY_WARMUP_RESTART=10".into()], "10"),
        ] {
            launch.args = args;
            let cmd = command(&exe, root, "local/overlay-test", &launch).unwrap();
            let args: Vec<_> = cmd.get_args().filter_map(|s| s.to_str()).collect();
            let timers: Vec<_> = args.windows(2)
                .filter(|p| p[0] == "--set")
                .filter_map(|p| p[1].strip_prefix("VICTORY_WARMUP_RESTART="))
                .collect();
            assert_eq!(timers, [expected]);
        }
    }

    #[test]
    fn imported_foxhound_baseline_fills_gaps_and_leaves_saved_f1_choices_in_charge() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let home = root.join("custom-home");
        for folder in [root.join("scripts"), root.join("apps/victory/src"), home.clone()] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(root.join("Get-NVIDIA-DLSS.cmd"), []).unwrap();
        std::fs::write(
            root.join("scripts/play-foxhound.ps1"),
            "$settings = @{\nVICTORY_TEXTURE_STAGE_MS = '32'\nVICTORY_AMBIENT = '0.8'\n}",
        ).unwrap();
        std::fs::write(
            root.join("apps/victory/src/play.rs"),
            "victory_core::config::home_override();",
        ).unwrap();
        let exe = root.join("victory.exe");
        let mut launch = crate::Saved::default().launch("local/foxhound-parity-test", false);
        launch.foxhound_defaults = true;
        launch.extra = "VICTORY_HOME=custom-home\nVICTORY_TEXTURE_STAGE_MS=32\nVICTORY_AMBIENT=0.8".into();
        let value = |cmd: &Command, key: &str| {
            cmd.get_envs()
                .find(|(name, _)| *name == key)
                .and_then(|(_, value)| value)
                .map(|value| value.to_string_lossy().into_owned())
        };

        let cmd = command(&exe, root, "local/foxhound-parity-test", &launch).unwrap();
        assert_eq!(value(&cmd, "VICTORY_TEXTURE_STAGE_MS").as_deref(), Some("32"));
        assert!(cmd.get_args().any(|arg| arg == "VICTORY_TEXTURE_STAGE_MS=32"));
        assert_eq!(value(&cmd, "VICTORY_AMBIENT").as_deref(), Some("0.8"));

        std::fs::write(home.join("victory-settings.txt"), "VICTORY_AMBIENT=0.5\n").unwrap();
        let cmd = command(&exe, root, "local/foxhound-parity-test", &launch).unwrap();
        assert_eq!(value(&cmd, "VICTORY_AMBIENT"), None);
        assert!(!cmd.get_args().any(|arg| arg == "VICTORY_AMBIENT=0.8"));

        launch.foxhound_defaults = false;
        let cmd = command(&exe, root, "local/foxhound-parity-test", &launch).unwrap();
        assert_eq!(value(&cmd, "VICTORY_AMBIENT"), None);

        launch.args = vec!["--set=VICTORY_AMBIENT=0.4".into()];
        let cmd = command(&exe, root, "local/foxhound-parity-test", &launch).unwrap();
        assert_eq!(value(&cmd, "VICTORY_AMBIENT").as_deref(), Some("0.4"));
        assert!(cmd.get_args().any(|arg| arg == "VICTORY_AMBIENT=0.4"));
    }

    #[test]
    fn native_play_never_interprets_arguments_after_the_separator() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exe = root.join("victory.exe");
        let mut launch = crate::Saved::default().launch("local/overlay-test", false);
        launch.series_s = true;
        launch.output = OutputResolution::P2160;
        launch.args = [
            "--set=VICTORY_TEXTURE_STAGE_MS=24",
            "--",
            "--console",
            "series-x",
            "--res",
            "forwarded resolution",
            "--set",
            "UNRECOGNIZED=1",
        ].map(String::from).to_vec();

        let cmd = command(&exe, root, "local/overlay-test", &launch).unwrap();
        let args: Vec<_> = cmd.get_args().map(|arg| arg.to_str().unwrap()).collect();
        let split = args.iter().position(|arg| *arg == "--").unwrap();
        assert_eq!(args[split..], launch.args[1..]);
        assert!(args[..split].contains(&"--series-s"));
        assert!(args[..split].windows(2).any(|pair| pair == ["--res", "4k"]));
        assert!(args[..split].windows(2).any(|pair| pair == ["--set", "VICTORY_TEXTURE_STAGE_MS=24"]));
        assert!(!cmd.get_envs().any(|(key, _)| key == "UNRECOGNIZED"));
    }

    #[test]
    #[ignore = "set PALMVI_TEST_OVERLAY_EXE to the reviewed NVIDIA executable"]
    fn native_overlay_reads_saved_dlss_on_the_next_start() {
        let exe = std::path::absolute(std::env::var_os("PALMVI_TEST_OVERLAY_EXE").unwrap()).unwrap();
        let scratch = std::env::temp_dir().join(format!("palmvi overlay reload {}", std::process::id()));
        let game = scratch.join("game");
        let sdk = scratch.join("sdk");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&sdk).unwrap();
        std::fs::write(game.join(EXE_NAME), []).unwrap();
        // Native settings resolution checks SDK presence before attempting to load the empty title.
        std::fs::write(sdk.join("sl.interposer.dll"), []).unwrap();
        let p = crate::Project { name: "NVIDIA packaged fixture".into(), repo: "local/nvidia-f1-reload".into(), branch: None,
            gpu: vec![], fps: None, render: None, verified: false, summary: String::new(), custom: true,
            local_exe: Some(exe.display().to_string()), archive_exe: None };
        let mut launch = crate::Saved::default().launch(&p.repo, false);
        launch.game_dir = game;
        launch.args = vec!["--dlss".into(), "quality".into()];
        assert_eq!(crate::game_command(&exe, &p, &launch, None).unwrap().get_args().next().unwrap(), "play");
        let root = exe.parent().unwrap().parent().unwrap().parent().unwrap();
        let source = std::fs::read_to_string(root.join("scripts/play-foxhound.ps1")).unwrap();
        let (defaults, options) = crate::script_preset::parse(&source).unwrap();
        assert!(options.foxhound);
        let mut saved = crate::Saved::default();
        saved.game_dir = launch.game_dir.display().to_string();
        saved.project_launch.insert(p.repo.clone(), crate::ProjectLaunch {
            switches: Some(format!("{defaults}\nVICTORY_WC_NO_BACK_MIN_KB=1536")), script_options: Some(options),
            args: Some("--dlss quality".into()), ..Default::default() });
        launch = saved.launch(&p.repo, false);
        let p = crate::Project { local_exe: Some(root.join("victory.exe").display().to_string()), ..p };
        let menu = scratch.join("victory").join("victory-settings.txt");
        for expected in ["quality", "balanced"] {
            let mut cmd = crate::game_command(&exe, &p, &launch, None).unwrap();
            assert_eq!(cmd.get_args().next().unwrap(), "play");
            let result = cmd.env("LOCALAPPDATA", &scratch).env("VICTORY_STREAMLINE_DIR", &sdk)
                .env("VICTORY_DATA_DIR", scratch.join("save")).env("VICTORY_CACHE_DIR", scratch.join("cache")).output().unwrap();
            assert!(!result.status.success(), "empty test title should fail to load");
            let log = std::fs::read_dir(scratch.join("victory/logs")).unwrap().flatten()
                .find(|f| f.path().extension().is_some_and(|ext| ext == "log")).unwrap().path();
            let text = std::fs::read_to_string(&log).unwrap();
            assert!(text.contains(&format!("VICTORY_MENU_FILE={}", menu.display())), "{text}");
            assert!(text.contains(&format!("VICTORY_DLSS_MODE={expected}")), "{text}");
            assert!(text.contains("VICTORY_WC_NO_BACK_MIN_KB=1536"));
            if expected == "balanced" { assert!(text.contains("VICTORY_AMBIENT=0.5")); }
            std::fs::remove_file(log).unwrap();
            std::fs::write(&menu, "VICTORY_MENU_DLSS=balanced\r\nVICTORY_AMBIENT=0.5\r\n").unwrap();
        }
        std::fs::remove_dir_all(scratch).unwrap();
    }

    #[test]
    fn reads_only_fast_literal_pairs() {
        let script = "set \"ARGS=!ARGS! --set VICTORY_OTHER=1\"\n:fast\nset \"ARGS=!ARGS! --set VICTORY_A=1 --set VICTORY_B=graphics\"\nexit /b 0";
        let result = fast_switches(script).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result["VICTORY_B"], "graphics");
        assert!(fast_switches(&script.replace("graphics", "%PATH%")).is_err());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "set PALMVI_TEST_NVIDIA_ROOT to a built checkout of the NVIDIA RT fork"]
    fn native_play_accepts_generated_command_and_keeps_profile_paths() {
        let root = std::path::PathBuf::from(std::env::var_os("PALMVI_TEST_NVIDIA_ROOT").unwrap());
        let exe = root.join("target/release/victory.exe");
        assert!(supported(&root));
        assert_eq!(crate::detect_build_profile(&root), "release");
        let scratch =
            std::env::temp_dir().join(format!("palmvi nvidia smoke {}", std::process::id()));
        std::fs::create_dir_all(&scratch).unwrap();
        let mut launch = crate::Saved::default().launch("test/rt", false);
        launch.game_dir = scratch.join("missing game");
        launch.fullscreen = true;
        launch.extra = "VICTORY_REFLEX=on".into();
        launch.args = vec!["--dlss".into(), "off".into()];
        let mut cmd = command(&exe, &root, "test/rt", &launch).unwrap();
        let args: Vec<_> = cmd
            .get_args()
            .map(|v| v.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args[0], "play");
        assert_eq!(Path::new(&args[1]), launch.game_dir.join(EXE_NAME));
        assert!(args.iter().any(|v| v == "VICTORY_SEND_THREAD=1"));
        assert!(args.iter().any(|v| v == "VICTORY_REFLEX=on"));
        assert!(crate::launch_folder(&cmd, "VICTORY_DATA_DIR")
            .unwrap()
            .ends_with("data/test_rt"));
        // The real CLI only reaches its missing-game check after accepting every argument.
        let out = cmd.env("LOCALAPPDATA", &scratch).output().unwrap();
        let message = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !out.status.success()
                && message.contains("missing game")
                && !message.contains("unexpected argument"),
            "{message}"
        );
        // An empty title reaches native settings resolution, then fails the upstream PE loader.
        std::fs::create_dir_all(&launch.game_dir).unwrap();
        std::fs::write(launch.game_dir.join(EXE_NAME), []).unwrap();
        let out = cmd
            .env("VICTORY_CACHE_DIR", scratch.join("cache"))
            .env("VICTORY_DATA_DIR", scratch.join("save"))
            .output()
            .unwrap();
        assert!(!out.status.success());
        let log = std::fs::read_dir(scratch.join("victory/logs"))
            .unwrap()
            .flatten()
            .find(|f| f.file_name().to_string_lossy().starts_with("play-"))
            .unwrap();
        let text = std::fs::read_to_string(log.path()).unwrap();
        for setting in [
            "console=series-x",
            "VICTORY_SEND_THREAD=1",
            "VICTORY_MENU_DLSS=off",
            "VICTORY_REFLEX=on",
        ] {
            assert!(text.contains(setting), "{setting} missing from native log");
        }
        std::fs::remove_dir_all(&scratch).unwrap();
    }
}
