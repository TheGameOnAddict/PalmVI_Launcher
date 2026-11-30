use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Launch, OutputResolution};
use eframe::egui;
use serde::{Deserialize, Serialize};

const SCRIPT: &str = "scripts/play-foxhound.ps1";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Overrides {
    pub resolution: String,
    pub dlss: String,
    pub framegen: String,
    pub display: String,
    pub vram: String,
    pub textures: String,
    pub water: String,
    pub ambient: String,
    pub fps: String,
    pub priority: String,
    pub log: String,
    pub diagnostics: bool,
    pub streamline: PathBuf,
    pub skip_shaders: bool,
    pub skip_pipelines: bool,
}

impl Overrides {
    pub fn series_s(&self, profile: bool) -> bool {
        match self.resolution.as_str() {
            "1080" => true,
            "1440" | "4k" => false,
            _ => profile,
        }
    }

    pub fn changed(&self) -> Vec<&'static str> {
        let mut changed = Vec::new();
        for (value, default, label) in [
            (&self.resolution, "1440", "Resolution"), (&self.dlss, "quality", "DLSS"),
            (&self.framegen, "off", "Frame generation"), (&self.display, "fullscreen", "Display"),
            (&self.vram, "auto", "VRAM limit"), (&self.textures, "auto", "Texture loading"),
            (&self.water, "light", "Water lighting"), (&self.ambient, "0.8", "Dark areas"),
            (&self.fps, "30", "Frame rate"), (&self.priority, "normal", "Process priority"),
            (&self.log, "full", "Log detail"),
        ] {
            if !value.is_empty() && value != default { changed.push(label); }
        }
        if self.diagnostics { changed.push("Diagnostics build"); }
        if !self.streamline.as_os_str().is_empty() { changed.push("Streamline folder"); }
        if self.skip_shaders { changed.push("Shader warm-up off"); }
        if self.skip_pipelines { changed.push("Pipeline warm-up off"); }
        changed
    }
}

pub(super) fn editor(ui: &mut egui::Ui, settings: &mut Overrides, graphics_override: bool, custom_args: bool, custom_switches: &BTreeMap<&str, &str>) {
    ui.heading("Foxhound launch settings");
    ui.label("Defaults follow the Foxhound launcher. Each selection applies to this project.");
    let combos: [(&str, &mut String, &[(&str, &str)]); 11] = [
        ("Resolution", &mut settings.resolution, &[("1440", "Series X · 1440p"), ("1080", "Series S · 1080p output"), ("4k", "Series X · 4K")]),
        ("DLSS", &mut settings.dlss, &[("quality", "Quality"), ("off", "Off"), ("dlaa", "DLAA"), ("balanced", "Balanced"), ("performance", "Performance")]),
        ("Frame generation", &mut settings.framegen, &[("off", "Off"), ("2", "DLSS 2×"), ("3", "DLSS 3× (RTX 50)"), ("4", "DLSS 4× (RTX 50)"), ("fsr", "AMD FSR 3"), ("lossless", "Lossless Scaling")]),
        ("Display", &mut settings.display, &[("fullscreen", "Fullscreen"), ("borderless", "Borderless window"), ("windowed", "Windowed")]),
        ("VRAM limit", &mut settings.vram, &[("auto", "Auto"), ("6", "6 GB"), ("8", "8 GB"), ("10", "10 GB"), ("12", "12 GB"), ("16", "16 GB"), ("20", "20 GB"), ("24", "24 GB")]),
        ("Texture loading", &mut settings.textures, &[("auto", "Auto"), ("sharp", "All detail"), ("ondemand", "Detail on demand")]),
        ("Water lighting", &mut settings.water, &[("light", "With lighting"), ("nopatches", "Skip tiled lighting")]),
        ("Dark areas", &mut settings.ambient, &[("0.8", "0.8 · As tested"), ("0.6", "0.6 · Darker"), ("1.0", "1.0 · Brighter"), ("1.3", "1.3 · Bright"), ("1.6", "1.6 · Brightest")]),
        ("Frame rate", &mut settings.fps, &[("30", "30 FPS · Title default"), ("40", "40 FPS"), ("60", "60 FPS")]),
        ("Process priority", &mut settings.priority, &[("normal", "Normal"), ("above", "Above normal"), ("high", "High")]),
        ("Log detail", &mut settings.log, &[("full", "Full"), ("warn", "Warnings only")]),
    ];
    egui::Grid::new("foxhound-launch-options").num_columns(2).spacing([18.0, 7.0]).show(ui, |ui| {
        for (label, value, choices) in combos {
            ui.label(label);
            let default = choices[0].1;
            let selection = choices.iter().find(|(key, _)| *key == value.as_str()).map_or_else(
                || format!("Default · {default}"), |(_, name)| (*name).to_owned(),
            );
            egui::ComboBox::from_id_salt(label).selected_text(selection).show_ui(ui, |ui| {
                ui.selectable_value(value, String::new(), format!("Default · {default}"));
                for (key, name) in choices { ui.selectable_value(value, (*key).into(), *name); }
            });
            ui.end_row();
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui.button("Choose Streamline folder…").clicked() {
            if let Some(folder) = rfd::FileDialog::new().set_title("Choose the NVIDIA Streamline SDK folder").pick_folder() {
                settings.streamline = folder;
            }
        }
        if !settings.streamline.as_os_str().is_empty() {
            ui.label(settings.streamline.display().to_string());
            if ui.button("Use automatic folder").clicked() { settings.streamline.clear(); }
        }
    });
    ui.checkbox(&mut settings.diagnostics, "Build with diagnostics on next install or update");
    let mut shaders = !settings.skip_shaders;
    let mut pipelines = !settings.skip_pipelines;
    ui.checkbox(&mut shaders, "Warm shaders before Play");
    ui.checkbox(&mut pipelines, "Warm recorded pipelines before Play");
    settings.skip_shaders = !shaders;
    settings.skip_pipelines = !pipelines;
    let mut changed = settings.changed();
    if graphics_override { changed.push("PalmVI Graphics preset"); }
    if custom_args { changed.push("custom launch arguments"); }
    changed.extend(custom_switches.keys().copied());
    if !changed.is_empty() {
        ui.colored_label(crate::theme::warn(), format!("Differs from Foxhound defaults: {}.", changed.join(", ")));
    }
    if *settings != Overrides::default() && ui.button("Restore Foxhound options").clicked() {
        *settings = Overrides::default();
    }
}

pub(super) fn supported(root: &Path) -> bool {
    root.join(SCRIPT).is_file() && root.join("launcher/Launcher.cs").is_file()
        && root.join("scripts/build-launcher.ps1").is_file()
        && !crate::nvidia_rt::has_overlay_player(root)
}

pub(super) fn native_display(command: &Command) -> Option<&str> {
    command.get_current_dir().filter(|root| supported(root))?;
    command.get_envs().find_map(|(key, value)| {
        (key == "VICTORY_DISPLAY").then(|| value.and_then(|mode| mode.to_str())).flatten()
    }).or(Some("windowed"))
}

fn baseline(root: &Path) -> Result<String, String> {
    let source = std::fs::read_to_string(root.join(SCRIPT))
        .map_err(|error| format!("Could not read Foxhound's launch defaults: {error}"))?;
    Ok(crate::script_preset::parse(&source)?.0)
}

pub(super) fn switch_overrides<'a>(root: &Path, saved: &'a str) -> BTreeMap<&'a str, &'a str> {
    let baseline = baseline(root).unwrap_or_default();
    let defaults: BTreeMap<_, _> = baseline.lines().filter_map(|line| line.split_once('=')).collect();
    let mut switches: BTreeMap<_, _> = saved.lines().filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .filter(|(key, _)| key.starts_with("VICTORY_")).collect();
    switches.retain(|key, value| defaults.get(key) != Some(value));
    switches
}

pub(super) fn configure(command: &mut Command, root: &Path, launch: &Launch, series_s: bool) -> Result<(), String> {
    let options = &launch.foxhound;
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy().to_ascii_uppercase();
        if name.starts_with("VICTORY_") && !matches!(name.as_str(), "VICTORY_CONFIG" | "VICTORY_STREAMLINE_DIR") {
            command.env_remove(key);
        }
    }
    let defaults = baseline(root)?;
    command.envs(defaults.lines().filter_map(|line| line.split_once('=')));
    if !series_s {
        let output = match options.resolution.as_str() {
            "1440" => OutputResolution::P1440,
            "4k" => OutputResolution::P2160,
            _ if launch.graphics_override => launch.output,
            _ => OutputResolution::Default,
        };
        match output {
            OutputResolution::Default | OutputResolution::P1440 => { command.env("VICTORY_NATIVE_1440P", "1"); }
            OutputResolution::P1080 => { command.env("VICTORY_RENDER_1080P", "1"); }
            OutputResolution::P2160 => {}
            _ => return Err("Foxhound's Series X modes are native 1440p, 1080p rendered to 1440p, and 4K. Use Series S for its lighter profile.".into()),
        }
    }
    let display = match options.display.as_str() {
        "fullscreen" | "borderless" | "windowed" => &options.display,
        _ if launch.graphics_override && !launch.fullscreen => "windowed",
        _ => "fullscreen",
    };
    command.env("VICTORY_DISPLAY", display);
    if let Some(limit) = options.vram.parse::<u32>().ok().filter(|gb| [6, 8, 10, 12, 16, 20, 24].contains(gb)) {
        command.env("VICTORY_VRAM_BUDGET_MB", (limit * 1024).to_string());
    }
    if options.textures == "ondemand" { command.env("VICTORY_LEVELS_ON_DEMAND", "1"); }
    if options.textures == "sharp" { command.env("VICTORY_LEVELS_ON_DEMAND", "0"); }
    if options.water == "nopatches" {
        let existing = command.get_envs().find_map(|(key, value)| {
            (key == "VICTORY_LEAVE_OUT").then(|| value.and_then(|s| s.to_str()).unwrap_or_default().to_owned())
        }).unwrap_or_default();
        let disabled = "5dc3b25986622949,6f225b641c5b0708";
        command.env("VICTORY_LEAVE_OUT", if existing.is_empty() { disabled.to_owned() } else { format!("{existing},{disabled}") });
    }
    if ["0.6", "0.8", "1.0", "1.3", "1.6"].contains(&options.ambient.as_str()) {
        command.env("VICTORY_AMBIENT", &options.ambient);
    }
    match options.fps.as_str() {
        "40" => { command.env("VICTORY_FRAME_INTERVAL_MS", "25"); }
        "60" => { command.env("VICTORY_FRAME_INTERVAL_MS", "16.667"); }
        _ => {}
    }
    if options.log == "warn" { command.env("VICTORY_LOG", "warn"); }
    let configured = launch.extra.lines().filter_map(|line| line.split_once('='))
        .filter(|(key, _)| key.trim() == "VICTORY_STREAMLINE_DIR").last()
        .map(|(_, value)| root.join(value.trim()));
    let installed = std::env::var_os("VICTORY_STREAMLINE_DIR").map(PathBuf::from);
    let beside = Path::new(command.get_program()).parent().map(|dir| dir.join("streamline"));
    let user_sdk = (!options.streamline.as_os_str().is_empty()).then(|| root.join(&options.streamline));
    let candidates = [configured, user_sdk, installed, beside, Some(root.join("streamline"))];
    let sdk = candidates.into_iter().flatten().flat_map(|dir| [dir.join("bin/x64"), dir])
        .find(|dir| dir.join("sl.interposer.dll").is_file());
    let mode = match options.dlss.as_str() {
        "off" | "dlaa" | "quality" | "balanced" | "performance" => options.dlss.as_str(),
        _ if options.framegen == "fsr" || options.framegen == "lossless" => "balanced",
        _ => "quality",
    };
    if let Some(sdk) = sdk.filter(|_| mode != "off") {
        command.env("VICTORY_DLSS", "1").env("VICTORY_DLSS_MODE", mode).env("VICTORY_STREAMLINE_DIR", sdk);
        if matches!(options.framegen.as_str(), "2" | "3" | "4") {
            command.env("VICTORY_FRAMEGEN", "1");
            if options.framegen != "2" && crate::hardware::foxhound_rtx50() {
                command.env("VICTORY_FRAMEGEN_FRAMES", &options.framegen);
            }
        }
    }
    if options.framegen == "fsr" {
        command.env("VICTORY_FSR_FRAMEGEN", "1").env("VICTORY_FG_RECT", "auto").env("VICTORY_FG_BARS_CLEAR", "1");
    }
    if options.framegen == "lossless" {
        command.env("VICTORY_DISPLAY", "windowed").env("VICTORY_TEARING", "0").env("VICTORY_HELPER_PRIORITY", "0");
        if options.vram.is_empty() || options.vram == "auto" {
            if let Some(mb) = crate::hardware::foxhound_vram_mb().filter(|mb| *mb > 4096) {
                command.env("VICTORY_VRAM_BUDGET_MB", (mb - 2560).to_string());
            }
        }
    }
    Ok(())
}

#[test]
fn standalone_recipe_sets_graphics_and_keeps_launch_flags_editable() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("scripts")).unwrap();
    std::fs::write(root.join(SCRIPT), "$settings = @{\nVICTORY_PIPELINE_BOOK = '1'\n}\n").unwrap();
    assert!(switch_overrides(root, "VICTORY_PIPELINE_BOOK=1").is_empty());
    let changes = switch_overrides(root, "VICTORY_PIPELINE_BOOK=1\nVICTORY_PIPELINE_BOOK=0\nVICTORY_OTHER=2");
    assert_eq!(changes, BTreeMap::from([("VICTORY_OTHER", "2"), ("VICTORY_PIPELINE_BOOK", "0")]));
    std::fs::create_dir(root.join("launcher")).unwrap();
    std::fs::write(root.join("launcher/Launcher.cs"), "").unwrap();
    std::fs::write(root.join("scripts/build-launcher.ps1"), "").unwrap();
    std::fs::create_dir(root.join("sdk")).unwrap();
    std::fs::write(root.join("sdk/sl.interposer.dll"), "").unwrap();
    let p = crate::Project {
        name: "Foxhound".into(), repo: "archive://foxhound-fixture".into(), branch: None, gpu: vec![],
        fps: None, render: None, verified: false, summary: String::new(), custom: true,
        local_exe: Some(root.join("victory.exe").to_string_lossy().into()), archive_exe: None
    };
    let mut launch = crate::Saved::default().launch(&p.repo, false);
    launch.extra = "VICTORY_STREAMLINE_DIR=sdk\nVICTORY_DLSS_MODE=balanced".into();
    let command = crate::game_command(&root.join("victory.exe"), &p, &launch, None).unwrap();
    let env = |key| command.get_envs().find(|(name, _)| *name == std::ffi::OsStr::new(key)).and_then(|(_, value)| value);
    assert_eq!(crate::detect_build_profile(root), "release");
    assert_eq!(env("VICTORY_PIPELINE_BOOK").and_then(|s| s.to_str()), Some("1"));
    assert_eq!(env("VICTORY_NATIVE_1440P").and_then(|s| s.to_str()), Some("1"));
    assert_eq!(env("VICTORY_DLSS_MODE").and_then(|s| s.to_str()), Some("balanced"));
    assert!(command.get_args().any(|arg| arg == "series-x"));
    launch.foxhound = Overrides {
        resolution: "1080".into(), vram: "8".into(), textures: "ondemand".into(), fps: "40".into(),
        framegen: "fsr".into(), display: "windowed".into(), ..Overrides::default()
    };
    let command = crate::game_command(&root.join("victory.exe"), &p, &launch, None).unwrap();
    let env = |key| command.get_envs().find(|(name, _)| *name == std::ffi::OsStr::new(key))
        .and_then(|(_, value)| value).and_then(|value| value.to_str());
    assert_eq!(env("VICTORY_NATIVE_1440P"), None);
    assert_eq!(env("VICTORY_VRAM_BUDGET_MB"), Some("8192"));
    assert_eq!(env("VICTORY_LEVELS_ON_DEMAND"), Some("1"));
    assert_eq!(env("VICTORY_FRAME_INTERVAL_MS"), Some("25"));
    assert_eq!(env("VICTORY_FSR_FRAMEGEN"), Some("1"));
    assert_eq!(env("VICTORY_DISPLAY"), Some("windowed"));
    assert_eq!(native_display(&command), Some("windowed"));
    assert!(command.get_args().any(|arg| arg == "series-s"));
}
