//! Mandyhub: a community launcher for VIctory-based projects that run an
//! Xbox Series game on PC.
//!
//! - Discover loads the public project list from BuildWatch.
//! - Any other GitHub repo can be added by link.
//! - The game folder is checked for the Xbox files; without them Play stays off.
//! - Play: the selected repo is downloaded (git), built (cargo) and started.
//!
//! No game files are included or downloaded: the player supplies their own.
#![windows_subsystem = "windows"]

mod fullscreen;
mod discord;
mod play_stats;
mod hardware;
mod slides;
mod theme;
mod tools;
mod ui;
mod saves;
mod pause_preferences;
mod save_zip;
mod build_activity;
mod activity_log;
#[cfg(windows)]
mod player_process;
#[cfg(windows)]
mod input_tests;
mod updater;
mod script_preset;
#[cfg(all(test, windows))]
mod launch_parity_tests;

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

const BUILDWATCH_SITE: &str = "https://buildwatch.online/";
const BUILDWATCH_FEED: &str = "https://buildwatch.online/builds.js";
const EXE_NAME: &str = "game_scarlett_master.exe";
/// What a game folder must hold: the executable, its config and the main archives.
const REQUIRED: &[&str] = &[
    EXE_NAME,
    "MicrosoftGame.Config",
    "common.rpf",
    "data.rpf",
    "levels.rpf",
    "script.rpf",
    "shaders.rpf",
    "textures.rpf",
];

/// A project the player can pick.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Project {
    name: String,
    /// `owner/name` on GitHub, or a Git URL for another host.
    repo: String,
    branch: Option<String>,
    gpu: Vec<String>,
    fps: Option<f64>,
    render: Option<f64>,
    verified: bool,
    summary: String,
    custom: bool,
    /// A build already on this PC (not downloaded or built by the launcher).
    #[serde(default)]
    local_exe: Option<String>,
    #[serde(default)]
    archive_exe: Option<PathBuf>,
}

mod build_zip;
mod rust_project;
mod nvidia_rt;
mod vice_tay;
mod hotscarlett;
mod foxhound;
mod darner;
#[cfg(windows)]
mod nvidia_restart;
mod agility;
mod storage;
mod window_metrics;
mod controller;
mod offline_host;
mod shader_history;
mod f1_menu;
mod source_edit;

impl Project {
    fn is_git(&self) -> bool {
        self.local_exe.is_none() && self.archive_exe.is_none()
    }

    fn archive_program(&self) -> Option<PathBuf> {
        self.archive_exe.as_ref().map(|exe| repo_dir(&self.repo).join(exe))
    }

    fn runs_standalone(&self) -> bool {
        self.archive_exe.as_deref().is_some_and(|exe| !build_zip::is_victory(exe))
            || rust_install(&self.repo).is_some()
    }

    fn web_url(&self) -> String {
        if self.repo.contains("://") { self.repo.clone() } else { format!("https://github.com/{}", self.repo) }
    }

    fn clone_url(&self) -> String {
        if self.repo.contains("://") { self.repo.clone() } else { format!("https://github.com/{}.git", self.repo) }
    }
}

/// What is kept between runs.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    framegen_startup: nvidia_rt::FramegenStartup,
    original_f1_menu: bool,
    discord: discord::Settings,
    play_stats: play_stats::History,
    gameplay_samples_only: bool,
    show_unfiltered_draws: bool,
    draw_cutoff: Option<u32>,
    controller: controller::Layout,
    game_dir: String,
    /// "8 GB graphics card fix": smaller textures and a grey stand-in for missing ones.
    fix_8gb: bool,
    /// "Brighter shadows": a constant ambient light where ray tracing does not run.
    bright_shadows: bool,
    /// Whether the defaults above were set once.
    defaults_set: bool,
    /// Play in borderless fullscreen (off: a normal window). Off by default.
    fullscreen: bool,
    /// Where projects are downloaded and built (empty: the default folder).
    install_dir: String,
    /// Updates put off with "Later": (repo, the new version's commit).
    later: Vec<(String, String)>,
    selected: Option<String>,
    pinned: Vec<String>,
    known_projects: Vec<Project>,
    appearance_initialized: bool,
    save_choices: std::collections::BTreeMap<String,(String,saves::LaunchSave)>,
    appearance: ui::Appearance,
    custom: Vec<Project>,
    series_s: bool,
    render_scale: f32,
    extra_env: String,
    gpu_filter: usize,
    output: OutputResolution,
    /// Translate the shaders into the cache (`victory translate --cache`) before each Play.
    warm_before_play: bool,
    /// With the warm-up, also build the GPU pipelines (`--pipelines`; can take hours).
    warm_pipelines: bool,
    /// Extra arguments for `victory run`; the game's own go after `--`.
    launch_args: String,
    project_launch: std::collections::BTreeMap<String, ProjectLaunch>,
    launch_presets: Vec<LaunchPreset>,
}

#[derive(Clone, Serialize, Deserialize)]
struct LaunchPreset {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    method: Option<LaunchMethod>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nvidia: Option<NvidiaPreset>,
    name: String,
    args: String,
    switches: Option<String>,
    #[serde(default)]
    script_options: Option<script_preset::Options>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    projects: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repo_script: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LaunchMethod { Program, Victory, Nvidia }

impl LaunchMethod {
    fn for_project(project: &Project, native: bool) -> Self {
        if project.runs_standalone() { Self::Program } else if native { Self::Nvidia } else { Self::Victory }
    }

    fn accepts(self, preset: &LaunchPreset) -> bool {
        preset.method.is_none_or(|method| method == self)
            && (preset.nvidia.is_none() || self == Self::Nvidia)
            && (preset.switches.is_none() || self != Self::Program)
    }
}

impl LaunchPreset {
    fn matches_profile(&self, profile: &ProjectLaunch, args: &str, switches: &str, graphics: GraphicsSettings) -> bool {
        self.args == profile.args.as_deref().unwrap_or(args)
            && self.switches.as_deref().is_none_or(|value| value == profile.switches.as_deref().unwrap_or(switches)
                && self.script_options == profile.script_options)
            && self.nvidia.as_ref().is_none_or(|native| native.graphics == profile.graphics.unwrap_or(graphics)
                && native.baseline == profile.nvidia_plain)
    }

    fn apply(&self, launch: &mut ProjectLaunch) {
        if let Some(native) = &self.nvidia {
            launch.graphics = Some(native.graphics);
            launch.nvidia_plain = native.baseline;
        }
        launch.args = Some(self.args.clone());
        if let Some(switches) = &self.switches {
            launch.switches = Some(switches.clone());
            launch.script_options = self.script_options;
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct NvidiaPreset { graphics: GraphicsSettings, baseline: bool }

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct ProjectLaunch {
    #[cfg(windows)]
    input_options: input_tests::Options,
    framegen_startup: Option<nvidia_rt::FramegenStartup>,
    foxhound: foxhound::Overrides,
    controller: Option<controller::Layout>,
    draw_cutoff: Option<u32>,
    args: Option<String>,
    switches: Option<String>,
    shader_cache: Option<PathBuf>,
    script_options: Option<script_preset::Options>,
    selected_preset: Option<String>,
    preset_choice_confirmed: bool,
    reviewed_script_revision: Option<String>,
    /// Records a custom script accepted by an earlier build.
    confirmed_repo_script: Option<String>,
    graphics: Option<GraphicsSettings>,
    nvidia_defaults_initialized: bool,
    nvidia_plain: bool,
    pending_setup: bool,
    nvidia_reviewed_revision: Option<String>,
    notes: String,
}

impl ProjectLaunch {
    fn uses_scarlet_fps(&self) -> bool { self.switches.is_some() && self.script_options.is_some_and(|o| o.scarlet_fps) }

    fn scripts_need_review(&self, installed: Option<&str>) -> bool {
        matches!((self.reviewed_script_revision.as_deref(), installed), (Some(old), Some(new)) if old != new)
    }

    fn has_confirmed_preset(&self) -> bool {
        self.preset_choice_confirmed || self.selected_preset.is_some() || self.confirmed_repo_script.is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
struct GraphicsSettings {
    series_s: bool,
    render_scale: f32,
    fix_8gb: bool,
    bright_shadows: bool,
    fullscreen: bool,
    #[serde(default)]
    output: OutputResolution,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
enum OutputResolution {
    #[default]
    Default,
    P720,
    P936,
    P1080,
    P1440,
    P2160,
}

impl OutputResolution {
    const OPTIONS: [Self; 6] = [Self::Default, Self::P720, Self::P936, Self::P1080, Self::P1440, Self::P2160];

    fn label(self) -> &'static str {
        match self {
            Self::Default => "Game default",
            Self::P720 => "720p",
            Self::P936 => "936p",
            Self::P1080 => "1080p",
            Self::P1440 => "1440p",
            Self::P2160 => "2160p (4K)",
        }
    }

    fn dimensions(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::P720 => Some("1280x720"),
            Self::P936 => Some("1664x936"),
            Self::P1080 => Some("1920x1080"),
            Self::P1440 => Some("2560x1440"),
            Self::P2160 => Some("3840x2160"),
        }
    }
}

impl Saved {
    fn global_draw_cutoff(&self) -> u32 {
        self.draw_cutoff.unwrap_or(play_stats::DEFAULT_DRAW_CUTOFF).min(play_stats::MAX_DRAW_CUTOFF)
    }

    fn draw_cutoff_for_key(&self, key: &str) -> u32 {
        self.project_launch.get(key).and_then(|profile| profile.draw_cutoff)
            .map_or_else(|| self.global_draw_cutoff(), |value| value.min(play_stats::MAX_DRAW_CUTOFF))
    }

    fn queue_project_setup(&mut self, project: &Project) {
        self.initialize_nvidia_profile(project);
        self.project_launch.entry(project_key(&project.repo)).or_default().pending_setup = true;
    }

    fn initialize_nvidia_profile(&mut self, project: &Project) {
        let key = project_key(&project.repo);
        if self.project_launch.get(&key).is_some_and(|p| p.nvidia_defaults_initialized)
            || !nvidia_rt::supported(&project_script_root(project)) { return; }
        let profile = self.project_launch.entry(key).or_default();
        profile.graphics.get_or_insert(GraphicsSettings {
            series_s: false, render_scale: 1.0, fix_8gb: false, bright_shadows: false,
            fullscreen: true, output: OutputResolution::Default,
        });
        // The native play subcommand takes different arguments from the global run subcommand.
        profile.args.get_or_insert_with(String::new);
        profile.nvidia_defaults_initialized = true;
    }

    fn launch(&self, repo: &str, scarlett_shader_pass: bool) -> Launch {
        let settings = self.project_launch.get(&project_key(repo));
        let (args, extra) = self.launch_overrides(repo);
        let graphics = self.graphics_for(repo);
        Launch {
            controller: self.controller_for(settings).clone(),
            foxhound: settings.map(|profile| profile.foxhound.clone()).unwrap_or_default(),
            original_f1_menu: self.original_f1_menu,
            framegen_startup: settings.and_then(|s| s.framegen_startup).unwrap_or(self.framegen_startup),
            game_dir: std::path::absolute(&self.game_dir).unwrap_or_else(|_| PathBuf::from(&self.game_dir)),
            shader_cache: settings.and_then(|s| s.shader_cache.clone()),
            series_s: graphics.series_s,
            scale: graphics.render_scale,
            output: graphics.output,
            extra,
            scarlet_fps: settings.is_some_and(ProjectLaunch::uses_scarlet_fps),
            foxhound_defaults: settings.is_some_and(|s| s.switches.is_some() && s.script_options.is_some_and(|o| o.foxhound)),
            graphics_override: settings.is_some_and(|p| p.graphics.is_some()),
            use_script_defaults: settings.is_some_and(|s| s.switches.is_some() && s.script_options.is_some()),
            scarlett_shader_pass: scarlett_shader_pass || settings.and_then(|s| s.script_options).is_some_and(|options| options.shader_pass),
            fullscreen: graphics.fullscreen,
            warm_first: self.warm_before_play,
            pipelines: self.warm_pipelines,
            args,
            program_args: settings.and_then(|s| s.args.as_deref()).map(split_args).unwrap_or_default(),
            nvidia_plain: settings.is_some_and(|s| s.nvidia_plain),
        }
    }

    /// Follow the installed script when a profile uses a repository preset.
    /// The stored preset is the baseline against which the player's edits were made.
    fn refresh_repo_preset(&mut self, project: &Project) -> Result<Option<(String, bool)>, String> {
        let key = project_key(&project.repo);
        let Some(launch) = self.project_launch.get_mut(&key) else { return Ok(None) };
        let Some(preset) = self.launch_presets.iter_mut().find(|p|
            launch.selected_preset.as_ref() == Some(&p.name) && p.projects.contains(&key) && p.repo_script.is_some()
        ) else { return Ok(None) };
        let (Some(name), Some(profile), Some(previous)) =
            (&mut preset.repo_script, &mut launch.switches, &mut preset.switches) else { return Ok(None) };
        if !name.eq_ignore_ascii_case("play") && !name.eq_ignore_ascii_case("scarlet-fps") && !name.to_ascii_lowercase().starts_with("play-")
            || name.contains(['/', '\\', ':']) {
            return Err("Invalid repository script name".into());
        }
        let root = project_script_root(project);
        if name == "play-3070" && !root.join("scripts/play-3070.ps1").is_file()
            && documented_scarlet_script(&root) == Some("scarlet-fps") {
            *name = "scarlet-fps".into();
        }
        let path = root.join("scripts").join(format!("{name}.ps1"));
        let source = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (current, options) = script_preset::parse(&source)?;
        if *previous != current {
            *profile = script_preset::refresh_defaults(previous, &current, profile);
            *previous = current;
        }
        launch.script_options = Some(options);
        preset.script_options = Some(options);
        Ok(Some((format!("{name}.ps1"), options.shader_pass)))
    }

    fn default_graphics(&self) -> GraphicsSettings {
        GraphicsSettings {
            series_s: self.series_s,
            render_scale: self.render_scale,
            fix_8gb: self.fix_8gb,
            bright_shadows: self.bright_shadows,
            fullscreen: self.fullscreen,
            output: self.output,
        }
    }

    fn graphics_base(&self, repo: &str) -> GraphicsSettings {
        let mut base = self.default_graphics();
        if self.project_launch.get(&project_key(repo)).is_some_and(ProjectLaunch::uses_scarlet_fps) {
            base.series_s = true;
            base.render_scale = 1.0;
            base.output = OutputResolution::Default;
            base.fix_8gb = false;
            base.bright_shadows = false;
        }
        base
    }

    fn graphics_for(&self, repo: &str) -> GraphicsSettings {
        self.project_launch.get(&project_key(repo))
            .and_then(|project| project.graphics)
            .unwrap_or_else(|| self.graphics_base(repo))
    }

    fn controller_for<'a>(&'a self, project: Option<&'a ProjectLaunch>) -> &'a controller::Layout {
        project.and_then(|p| p.controller.as_ref()).unwrap_or(&self.controller)
    }

    fn launch_overrides(&self, repo: &str) -> (Vec<String>, String) {
        let graphics = self.graphics_for(repo);
        let project = self.project_launch.get(&project_key(repo));
        let args = project.and_then(|p| p.args.as_deref()).unwrap_or(&self.launch_args);
        let switches = project.and_then(|p| p.switches.as_deref());
        let mut extra = switches.map_or_else(|| self.extra_env.clone(), |_| String::new());
        if graphics.fix_8gb {
            extra.push_str("\nVICTORY_TEXTURE_DROP_MIPS=2\nVICTORY_NULL_COLOR=grey");
        }
        if graphics.bright_shadows {
            extra.push_str("\nVICTORY_AMBIENT=0.6");
        }
        if let Some(switches) = switches {
            extra.push('\n');
            extra.push_str(switches);
        }
        let input = self.controller_for(project).launch_switches();
        if !input.is_empty() { extra = format!("{input}\n{extra}"); }
        (split_args(args), extra)
    }
}

#[cfg(test)]
#[test]
fn project_input_controls_drive_both_runtime_switches_and_device_preferences() {
    use controller::Mode;
    use pause_preferences::Slot;
    let mut saved = Saved::default();
    saved.controller.mode = Mode::Universal;
    let customized = controller::Layout {
        mode: Mode::Native,
        sensitivity: 1.5,
        ..saved.controller.clone()
    };
    saved.project_launch.entry("example/one".into()).or_default().controller = Some(customized);
    let mut saved: Saved = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
    let one = saved.launch("example/one", false);
    assert_eq!(one.controller.sensitivity, 1.5);
    assert_eq!(one.controller.mode.pause_slot(), Slot::MouseKeyboard);
    assert!(one.extra.contains("VICTORY_MOUSE_CAPTURE=1"));
    let inherited = saved.launch("example/two", false);
    assert_eq!(inherited.controller.sensitivity, 3.0);
    assert!(inherited.extra.contains("VICTORY_MOUSE_CAPTURE=0"));
    saved.controller.mode = Mode::Runner;
    assert_eq!(saved.launch("example/two", false).controller.mode.pause_slot(), Slot::Controller);
    assert_eq!(saved.launch("example/one", false).controller.mode, Mode::Native);
    saved.project_launch.get_mut("example/one").unwrap().controller = None;
    assert_eq!(saved.launch("example/one", false).controller.mode.pause_slot(), Slot::Controller);
}

#[cfg(test)]
#[test]
fn project_launch_overrides_are_independent_and_can_be_empty() {
    let mut saved = Saved {
        launch_args: "--strict".into(),
        extra_env: "VICTORY_GLOBAL=1".into(),
        ..Saved::default()
    };
    saved.project_launch.insert("owner/test".into(), ProjectLaunch {
        args: Some(String::new()),
        switches: None,
        ..ProjectLaunch::default()
    });
    assert_eq!(saved.launch_overrides("Owner/Test"), (Vec::new(), "VICTORY_GLOBAL=1".into()));
    saved.project_launch.get_mut("owner/test").unwrap().switches = Some("VICTORY_LOCAL=1".into());
    assert_eq!(saved.launch_overrides("owner/test"), (Vec::new(), "\nVICTORY_LOCAL=1".into()));
    assert_eq!(saved.launch_overrides("owner/other"), (vec!["--strict".into()], "VICTORY_GLOBAL=1".into()));
    let mut graphics = saved.default_graphics();
    graphics.series_s = true;
    graphics.render_scale = 0.5;
    graphics.fix_8gb = true;
    graphics.fullscreen = true;
    saved.project_launch.get_mut("owner/test").unwrap().graphics = Some(graphics);
    assert!(saved.graphics_for("Owner/Test").fullscreen);
    assert!(!saved.graphics_for("owner/other").fullscreen);
    assert!(saved.launch_overrides("owner/test").1.contains("VICTORY_TEXTURE_DROP_MIPS=2"));
    assert!(!saved.launch_overrides("owner/other").1.contains("VICTORY_TEXTURE_DROP_MIPS"));
}

/// Shared state of the background job (download, build, play).
#[derive(Default)]
struct Job {
    foxhound_priority: Option<String>,
    #[cfg(windows)]
    input_trial: input_tests::Session,
    presence: Option<discord::Presence>,
    play_stats: Option<play_stats::History>,
    draw_cutoff: u32,
    running: bool,
    installing: bool,
    /// The project the job works on.
    repo: Option<String>,
    stage: String,
    warm_status: Option<String>,
    last_warm: Option<shader_history::Pass>,
    log: activity_log::ActivityLog,
    imported_project: Option<Project>,
    removed_archive: Option<String>,
    updated_project: Option<Project>,
    import_error: Option<String>,
    failed: bool,
    #[cfg(windows)]
    player_processes: Vec<player_process::PlayerProcess>,
    /// The player pressed Stop.
    stopped: bool,
}

impl Job {
    fn can_stop_player(&self) -> bool {
        #[cfg(windows)]
        { self.player_processes.iter().any(player_process::PlayerProcess::is_running) }
        #[cfg(not(windows))]
        { false }
    }

    fn pending_project_change(&self) -> bool {
        self.imported_project.is_some() || self.updated_project.is_some() || self.removed_archive.is_some()
    }
}

type JobHandle = Arc<Mutex<Job>>;

/// Only the UI thread admits jobs. Each worker owns its project's progress and output.
#[derive(Default)]
struct ProjectJobs(std::collections::BTreeMap<String, JobHandle>);

#[cfg(test)]
mod project_jobs_tests;

impl ProjectJobs {
    fn key(repo: &str) -> String {
        // The directory name is the resource being written, including on case-insensitive Windows.
        slug(repo).to_lowercase()
    }

    fn get(&self, repo: &str) -> Option<&JobHandle> {
        self.0.get(&Self::key(repo))
    }

    fn blocker(&self, repo: &str, installing: bool) -> Option<JobHandle> {
        if let Some(job) = self.get(repo).filter(|j| {
            let job = j.lock().unwrap();
            job.running || job.can_stop_player()
        }) { return Some(job.clone()); }
        if installing { return None; }
        self.0.values().find(|handle| {
            let job = handle.lock().unwrap();
            !job.installing && (job.running || job.can_stop_player())
        }).cloned()
    }

    fn start(&mut self, repo: &str, installing: bool, stage: &str) -> Option<JobHandle> {
        if self.blocker(repo, installing).is_some() { return None; }
        if self.get(repo).is_some_and(|handle| handle.lock().unwrap().pending_project_change()) { return None; }
        let job = Arc::new(Mutex::new(Job { running: true, installing, repo: Some(repo.into()), stage: stage.into(), ..Job::default() }));
        self.0.insert(Self::key(repo), job.clone());
        Some(job)
    }

    fn running(&self) -> bool {
        self.0.values().any(|handle| {
            let j = handle.lock().unwrap();
            j.running || j.pending_project_change()
        })
    }
}

/// How a project is started, read from the settings when its job starts.
/// The warm-up and Play share it, so the warm-up fills the cache Play reads.
#[derive(Clone)]
struct Launch {
    framegen_startup: nvidia_rt::FramegenStartup,
    foxhound: foxhound::Overrides,
    original_f1_menu: bool,
    controller: controller::Layout,
    game_dir: PathBuf,
    shader_cache: Option<PathBuf>,
    series_s: bool,
    scale: f32,
    output: OutputResolution,
    /// `VICTORY_*` lines: the player's switches and the graphics fixes.
    extra: String,
    use_script_defaults: bool,
    scarlet_fps: bool,
    foxhound_defaults: bool,
    graphics_override: bool,
    scarlett_shader_pass: bool,
    fullscreen: bool,
    warm_first: bool,
    pipelines: bool,
    args: Vec<String>,
    program_args: Vec<String>,
    nvidia_plain: bool,
}

/// The game files `victory translate --cache` reads shaders from (those that exist are passed).
const WARM_FILES: &[&str] = &["shaders.rpf", EXE_NAME, "XboxBvhBuilder.dll", "amd_fidelityfx_upscaler_xbox.dll"];

/// Launch arguments as the player typed them: split at spaces, "double quotes" keeping one together.
fn split_args(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for ch in s.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::split_args;

    #[test]
    fn launch_arguments_split_at_spaces_and_keep_quotes_together() {
        assert_eq!(split_args(""), Vec::<String>::new());
        assert_eq!(split_args("  --strict   "), ["--strict"]);
        assert_eq!(split_args("--strict -- -windowed"), ["--strict", "--", "-windowed"]);
        assert_eq!(split_args(r#"-- -name "two words" """#), ["--", "-name", "two words", ""]);
    }
}

struct App {
    presence: discord::Presence,
    studio: ui::Studio,
    hardware: hardware::Panel,
    saved: Saved,
    screenshot_projects: Option<Vec<String>>,
    updater: updater::Updater,
    projects: Arc<Mutex<Option<Result<Vec<Project>, String>>>>,
    job: Arc<Mutex<Job>>,
    project_jobs: ProjectJobs,
    // Only the newest ZIP request may select its project when extraction finishes.
    import_focus: Option<(String, Option<String>, View)>,
    files: Vec<(&'static str, bool)>,
    files_for: String,
    tools: Option<tools::Tools>,
    /// The project an uninstall is being confirmed for.
    confirm_uninstall: Option<String>,
    save_picker: Option<ui::SavePicker>,
    save_manager: Option<ui::SavePicker>,
    play_preset_picker: Option<ui::PlayPresetPicker>,
    native_setup: Option<ui::NativeSetup>,
    /// A new install folder waiting for "move the projects there?" (from, to).
    pending_move: Option<(PathBuf, PathBuf)>,
    /// The folder the files were checked in was empty.
    empty: bool,
    /// The drive search: `None` idle, `Some(None)` searching, `Some(Some(r))` done.
    finding: Arc<Mutex<Option<Option<Result<String, String>>>>>,
    /// What is known about each project's install, by repo.
    repos: Arc<Mutex<std::collections::HashMap<String, RepoState>>>,
    show_log: bool,
    expanded_log: Option<(JobHandle, f64)>,
    log_export_status: Option<(String, bool)>,
    /// The player's own pictures, across the top of a project's page.
    slides: slides::Slides,
    /// When every installed project was last checked for updates (seconds).
    last_auto_check: f64,
    /// Which page shows: the projects or the settings.
    view: View,
    /// What the project list is narrowed to.
    search: String,
    /// The "Add a repo by link" dialog, while it is open.
    add_repo: Option<AddRepo>,
    /// Why the last drive search found no game.
    find_error: Option<String>,
    /// The project whose page shows, and when it came in (for its entrance).
    shown: Option<String>,
    shown_at: f64,
    /// When the repo link was last copied: its button shows a tick for a moment.
    /// When the open dialog opened (for its entrance), and whether one was open last frame.
    modal_at: f64,
    modal_was_open: bool,
    /// Whether the window's title bar was made dark.
    title_bar_done: bool,
    /// Whether the window's remembered size was checked at start.
    size_checked: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Presets,
    Projects,
    Settings,
    Library,
    Saves,
    Discover,
    Activity,
    System,
}

/// The "Add a repo by link" dialog.
struct AddRepo {
    zip: bool,
    link: String,
    error: Option<String>,
    /// Put the cursor in the field on the first frame.
    focus: bool,
}

/// How often installed projects are checked for updates: every 15 minutes.
const AUTO_CHECK_SECS: f64 = 15.0 * 60.0;

/// A project's install on this PC and the newest version online.
#[derive(Clone, Default)]
struct RepoState {
    // Most recent shader pass, and whether it belongs to a previous build.
    last_warm: Option<(shader_history::Pass, bool)>,
    shader_cache_seen: bool,
    checking: Option<Arc<()>>,
    feedback: Option<ProjectCheckFeedback>,
    /// Built and ready to play.
    installed: bool,
    /// The commit the installed build was made from.
    built: Option<String>,
    /// The newest commit online (`None` while unknown or unreachable).
    remote: Option<String>,
    activity: Option<build_activity::BuildActivity>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ProjectCheckFeedback {
    Available,
    Current(std::time::Instant),
    Failed(std::time::Instant),
}

impl RepoState {
    fn finish_check(&mut self, ticket: &Arc<()>, mut next: Self, manual: bool) {
        if !self.checking.as_ref().is_some_and(|active| Arc::ptr_eq(active, ticket)) {
            return;
        }
        next.feedback = if manual {
            let now = std::time::Instant::now();
            match (&next.remote, &next.built) {
                (None, _) => Some(ProjectCheckFeedback::Failed(now)),
                (Some(remote), Some(built)) if remote == built => Some(ProjectCheckFeedback::Current(now)),
                (Some(_), _) if next.installed => Some(ProjectCheckFeedback::Available),
                _ => None,
            }
        } else if next.remote.is_some() && next.remote != self.remote {
            None
        } else {
            self.feedback
        };
        if next.remote.is_none() {
            next.remote = self.remote.take();
        }
        *self = next;
    }
}

#[cfg(test)]
#[test]
fn project_checks_distinguish_manual_results_and_ignore_replaced_requests() {
    let result = |remote: Option<&str>| RepoState {
        installed: true,
        built: Some("built".into()),
        remote: remote.map(str::to_owned),
        ..RepoState::default()
    };
    let mut state = result(Some("built"));
    let ticket = Arc::new(());
    state.checking = Some(ticket.clone());
    state.finish_check(&Arc::new(()), result(Some("obsolete")), true);
    assert_eq!(state.remote.as_deref(), Some("built"));
    assert!(state.checking.is_some());
    state.finish_check(&ticket, result(Some("new")), false);
    assert!(state.checking.is_none());
    assert!(state.feedback.is_none());
    let manual = |state: &mut RepoState, remote| {
        let ticket = Arc::new(());
        state.checking = Some(ticket.clone());
        state.finish_check(&ticket, result(remote), true);
    };
    manual(&mut state, Some("new"));
    assert_eq!(state.feedback, Some(ProjectCheckFeedback::Available));
    manual(&mut state, None);
    assert!(matches!(state.feedback, Some(ProjectCheckFeedback::Failed(_))));
    assert_eq!(state.remote.as_deref(), Some("new"));
    manual(&mut state, Some("built"));
    assert!(matches!(state.feedback, Some(ProjectCheckFeedback::Current(_))));
}

/// What the background job does.
#[derive(Clone, PartialEq)]
enum Kind {
    Install,
    InstallDlss,
    InstallFsr,
    ClearRenderCache,
    ClearShaders,
    Play(saves::LaunchSave),
    Uninstall,
    /// Shaders into the cache ahead of time, without playing.
    Warm,
}

fn project_key(repo: &str) -> String {
    if repo.contains("://") { repo.to_owned() } else { repo.to_ascii_lowercase() }
}

fn slug(repo: &str) -> String {
    if repo.contains("://") {
        let hash = ring::digest::digest(&ring::digest::SHA256, repo.as_bytes());
        let hex: String = hash.as_ref()[..16].iter().map(|byte| format!("{byte:02x}")).collect();
        return format!("git-{hex}");
    }
    repo.replace('/', "_")
}

#[derive(Serialize, Deserialize)]
struct RustInstall {
    executable: Option<PathBuf>,
}

fn rust_install_file(repo: &str) -> PathBuf {
    target_dir(repo).join("mandyhub-rust.json")
}

fn rust_install(repo: &str) -> Option<RustInstall> {
    serde_json::from_slice(&std::fs::read(rust_install_file(repo)).ok()?).ok()
}

fn project_installed(repo: &str) -> bool {
    match rust_install(repo) {
        Some(install) => install.executable.is_none_or(|exe| target_dir(repo).join(exe).is_file()),
        None => built_exe(repo).is_file(),
    }
}
fn repo_dir(repo: &str) -> PathBuf {
    workspace().join("repos").join(slug(repo))
}
fn project_script_root(p: &Project) -> PathBuf {
    let dir = repo_dir(&p.repo);
    if dir.join("scripts").is_dir() { return dir; }
    if let Some(exe) = p.archive_program().or_else(|| p.local_exe.as_ref().map(PathBuf::from)) {
        if let Some(parent) = exe.parent() { return parent.to_owned(); }
    }
    cargo_workspace(&dir).unwrap_or(dir)
}
fn target_dir(repo: &str) -> PathBuf {
    workspace().join("target").join(slug(repo))
}
fn built_exe(repo: &str) -> PathBuf {
    let target = target_dir(repo);
    if let Ok(record) = std::fs::read_to_string(target.join("victory-binary.txt")) {
        let relative = Path::new(&record);
        if relative.extension().is_some_and(|n| n.eq_ignore_ascii_case("exe"))
            && relative.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            return target.join(relative);
        }
    }
    let dir = repo_dir(repo);
    let workspace = cargo_workspace(&dir).unwrap_or_else(|_| dir.clone());
    let executable = target.join(detect_build_profile(&workspace)).join("victory.exe");
    let previous = target.join("release").join("victory.exe");
    if !executable.is_file() && (documented_scarlet_script(&workspace).is_some() || nvidia_rt::has_overlay_player(&workspace)) {
        let legacy = target.join("diag/victory.exe");
        if legacy.is_file() { return legacy; }
    }
    if workspace != dir && !executable.is_file() && previous.is_file() {
        return previous;
    }
    executable
}

/// Most projects build at the root. Some wrap a Cargo workspace one level down.
fn cargo_workspace(repo: &Path) -> Result<PathBuf, String> {
    if repo.join("Cargo.toml").is_file() {
        return Ok(repo.to_owned());
    }
    let entries = std::fs::read_dir(repo).map_err(|error| format!("Could not inspect {}: {error}", repo.display()))?;
    let mut nested = Vec::new();
    let mut victory = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("Could not inspect {}: {error}", repo.display()))?;
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) && path.join("Cargo.toml").is_file() {
            if path.join("apps/victory/Cargo.toml").is_file() {
                victory.push(path.clone());
            }
            nested.push(path);
        }
    }
    let candidates = if victory.is_empty() { &nested } else { &victory };
    match candidates.as_slice() {
        [workspace] => Ok(workspace.clone()),
        [] => Err(format!("No Cargo.toml found at {} or one folder down.", repo.display())),
        _ => Err(format!("Multiple nested Cargo projects found in {}. Put a workspace manifest at the repository root.", repo.display())),
    }
}

#[cfg(test)]
#[test]
fn finds_a_unique_nested_victory_workspace_and_prefers_the_root() {
    let root = std::env::temp_dir().join(format!("mandyhub-workspace-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let nested = root.join("cool_fox");
    std::fs::create_dir_all(nested.join("apps/victory")).unwrap();
    std::fs::write(nested.join("Cargo.toml"), "[profile.diag]").unwrap();
    std::fs::write(nested.join("apps/victory/Cargo.toml"), "").unwrap();
    assert_eq!(cargo_workspace(&root).unwrap(), nested);
    assert_eq!(detect_build_profile(&nested), "diag");
    let other = root.join("other");
    std::fs::create_dir_all(other.join("apps/victory")).unwrap();
    std::fs::write(other.join("Cargo.toml"), "").unwrap();
    std::fs::write(other.join("apps/victory/Cargo.toml"), "").unwrap();
    assert!(cargo_workspace(&root).is_err());
    std::fs::write(root.join("Cargo.toml"), "").unwrap();
    assert_eq!(cargo_workspace(&root).unwrap(), root);
    std::fs::remove_dir_all(root).unwrap();
}

/// These forks document their release launcher in the README. Older checkouts
/// also contain a CMD inherited from a different configuration.
fn documented_scarlet_script(root: &Path) -> Option<&'static str> {
    let scripts = root.join("scripts");
    let candidates = ["scarlet-fps", "play-3070"];
    if !candidates.iter().any(|stem| scripts.join(format!("{stem}.ps1")).is_file()) { return None; }
    let readme = std::fs::read_to_string(root.join("README.md")).ok()?.to_ascii_lowercase().replace('/', "\\");
    if !readme.lines().any(|l| l.trim() == "cargo build --release --bin victory") { return None; }
    candidates.into_iter().find(|stem| scripts.join(format!("{stem}.ps1")).is_file() && readme.lines().any(|line| {
        let line = line.trim();
        line.starts_with("powershell ") && line.split_whitespace().any(|arg| arg == format!(".\\scripts\\{stem}.ps1"))
    }))
}

/// Checks a cloned repo's Cargo.toml for a custom build profile (e.g. `diag`).
fn detect_build_profile(repo_dir: &Path) -> &'static str {
    if darner::supported(repo_dir) { return "release"; }
    if nvidia_rt::supported(repo_dir) || nvidia_rt::has_overlay_player(repo_dir) || foxhound::supported(repo_dir) || documented_scarlet_script(repo_dir).is_some() { return "release"; }
    let cargo_toml = repo_dir.join("Cargo.toml");
    if let Ok(text) = std::fs::read_to_string(&cargo_toml) {
        if hotscarlett::supported(repo_dir) && text.contains("[profile.diagfast]") {
            return hotscarlett::BUILD_PROFILE;
        }
        if text.contains("[profile.diag]") {
            return "diag";
        }
    }
    "release"
}

/// Reads VICTORY_* environment variables from a project's scripts/play.ps1.
fn detect_launch_env(repo_dir: &Path) -> Vec<(String, String)> {
    let script = repo_dir.join("scripts").join("play.ps1");
    let Ok(text) = std::fs::read_to_string(&script) else { return Vec::new() };
    script_preset::parse(&text).map(|(switches, _)| switches.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_owned(), value.to_owned())).collect()).unwrap_or_default()
}
/// The commit an installed build was made from, written after a build.
fn built_file(repo: &str) -> PathBuf {
    target_dir(repo).join("built-from.txt")
}

fn installed_revision(repo: &str) -> Option<String> {
    std::fs::read_to_string(built_file(repo)).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

/// The newest commit of `p`'s branch online (`git ls-remote`, no download).
fn remote_head(p: &Project) -> Option<String> {
    let url = p.clone_url();
    let mut c = tools::git();
    c.args(["ls-remote", "--"]).arg(&url);
    match &p.branch {
        Some(b) => c.arg(format!("refs/heads/{b}")),
        None => c.arg("HEAD"),
    };
    hide_window(&mut c);
    let out = c.output().ok()?;
    if !out.status.success() { return None; }
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace().next()
        .filter(|hash| matches!(hash.len(), 40 | 64) && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(str::to_string)
}

fn repo_state(p: &Project) -> RepoState {
    let mut state = if let Some(exe) = p.archive_program() {
        RepoState {
            installed: exe.is_file(),
            activity: build_activity::BuildActivity::read(&target_dir(&p.repo)),
            ..RepoState::default()
        }
    } else if let Some(exe) = &p.local_exe {
        RepoState { installed: Path::new(exe).is_file(), built: Some("local".into()), ..RepoState::default() }
    } else {
        RepoState {
            installed: project_installed(&p.repo),
            built: std::fs::read_to_string(built_file(&p.repo)).ok().map(|s| s.trim().to_string()),
            remote: remote_head(p),
            activity: build_activity::BuildActivity::read(&target_dir(&p.repo)),
            ..RepoState::default()
        }
    };
    if state.installed { state.refresh_warm_history(p); }
    state
}

impl RepoState {
    fn refresh_warm_history(&mut self, p: &Project) {
        let root = workspace();
        let key = slug(&p.repo);
        self.last_warm = project_exe(p).ok().and_then(|exe| {
            shader_history::Pass::read(&root, &key, &exe, installed_revision(&p.repo))
        });
        self.shader_cache_seen = shader_history::cache_present(&root, &key);
    }
}

/// A folder from what the player typed or picked: quotes and spaces off, and
/// the folder of a file if a file was given (the game's exe, say).
fn normalize_dir(s: &str) -> PathBuf {
    let t = s.trim().trim_matches('"').trim();
    let p = PathBuf::from(t);
    if p.is_file() {
        p.parent().map(Path::to_path_buf).unwrap_or(p)
    } else {
        p
    }
}

/// The folder holding the game's exe: `dir` itself or a folder under it, at
/// most `depth` levels down.
fn find_game_in(dir: &Path, depth: u32) -> Option<PathBuf> {
    if dir.join(EXE_NAME).is_file() {
        return Some(dir.to_path_buf());
    }
    if depth == 0 {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        // Not worth walking into.
        let skip = ["windows", "program files", "program files (x86)", "programdata", "appdata"];
        if name.starts_with('$') || name.starts_with('.') || skip.contains(&name.as_str()) {
            continue;
        }
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            if let Some(found) = find_game_in(&e.path(), depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

/// Every drive's folders, three levels down, for the game's exe.
fn search_drives() -> Result<String, String> {
    for letter in b'C'..=b'Z' {
        let root = PathBuf::from(format!("{}:\\", letter as char));
        if !root.is_dir() {
            continue;
        }
        if let Some(found) = find_game_in(&root, 3) {
            return Ok(found.display().to_string());
        }
    }
    Err("The game was not found on any drive. Choose its folder with Browse.".into())
}

fn main() -> eframe::Result<()> {
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--verify-input-setup") {
        let existing_host = std::env::args_os().nth(2).map(PathBuf::from);
        if let Err(error) = controller::offline_runtime::verify_setup(existing_host.as_deref()) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PalmVI")
            // eframe uses this ID to find existing users' saved settings.
            .with_app_id("Mandyhub")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([960.0, 620.0])
            .with_icon(theme::app_icon()),
        ..Default::default()
    };
    migrate_old_folders();
    eframe::run_native("PalmVI", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

/// Where the launcher keeps repos it downloads: `%LOCALAPPDATA%\Mandyhub`.
fn workspace() -> PathBuf {
    INSTALL_DIR.lock().unwrap().clone().unwrap_or_else(default_workspace)
}

/// `%LOCALAPPDATA%\Mandyhub`: where projects go unless the player chose
/// another folder (Settings: Install folder).
fn default_workspace() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Mandyhub")
}

/// The install folder the player chose, if any.
static INSTALL_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

fn set_install_dir(dir: &str) {
    let d = dir.trim();
    *INSTALL_DIR.lock().unwrap() = (!d.is_empty()).then(|| std::path::absolute(d).unwrap_or_else(|_| PathBuf::from(d)));
}

/// The parts of an install folder that belong to projects.
const PROJECT_PARTS: &[&str] = &["repos", "target", "cache", "data", "checkpoints", "deleted-saves", "pause-menu-presets"];

/// Whether `dir` holds any installed project.
fn has_projects(dir: &Path) -> bool {
    std::fs::read_dir(dir.join("repos")).map(|mut d| d.next().is_some()).unwrap_or(false)
}

/// Moves a folder: a rename on the same drive, else a copy and a delete.
fn move_dir(from: &Path, to: &Path, log: &dyn Fn(String)) -> std::io::Result<()> {
    if !from.exists() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if !to.exists() && std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    copy_dir(from, to, log)?;
    std::fs::remove_dir_all(from)
}

fn copy_dir(from: &Path, to: &Path, log: &dyn Fn(String)) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let target = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &target, log)?;
        } else {
            std::fs::copy(e.path(), &target)?;
        }
    }
    log(format!("copied {}", from.display()));
    Ok(())
}

/// The launcher's folders had another name before: they are moved once, so
/// installed projects, settings and pictures stay.
fn migrate_old_folders() {
    for var in ["LOCALAPPDATA", "APPDATA"] {
        let Some(base) = std::env::var_os(var).map(PathBuf::from) else { continue };
        let (old, new) = (base.join("VI Launcher"), base.join("Mandyhub"));
        if old.is_dir() && !new.exists() {
            let _ = std::fs::rename(&old, &new);
        }
    }
}

/// Words kept out of the source as text: the game's name in the ways other
/// sites write it, to replace or skip (`clean_text`, `names_the_game`).
/// Each byte is XORed with 0x5A.
const NAMES: &[&[u8]] = &[&[29, 40, 59, 52, 62, 122, 14, 50, 63, 60, 46, 122, 27, 47, 46, 53, 122, 12, 19], &[29, 40, 59, 52, 62, 122, 14, 50, 63, 60, 46, 122, 27, 47, 46, 53, 122, 108], &[29, 14, 27, 122, 12, 19], &[29, 14, 27, 122, 108], &[29, 14, 27, 108], &[29, 14, 27, 12, 19], &[61, 46, 59, 108], &[61, 46, 59, 122, 108]];
const KEYS: &[&[u8]] = &[&[61, 46, 59, 108], &[61, 46, 59, 44, 51], &[61, 40, 59, 52, 62, 46, 50, 63, 60, 46, 59, 47, 46, 53]];

fn hidden(words: &[&[u8]]) -> Vec<String> {
    words.iter().map(|w| w.iter().map(|b| (b ^ 0x5A) as char).collect()).collect()
}

/// Text from other sites without the game's name: "the game" in its place.
fn clean_text(s: &str) -> String {
    let mut out = s.to_string();
    for pat in hidden(NAMES) {
        let pat = pat.as_str();
        for (from, to) in [(format!("{pat}'s"), "the game's".to_string()), (pat.to_string(), "the game".to_string())] {
            out = out.replace(&from, &to);
        }
    }
    out.replace(" PC port of the game", " PC port").replace("the game PC", "the game on PC")
}

/// Whether a repo's own name carries the game's name (not shown).
fn names_the_game(s: &str) -> bool {
    let l = s.to_lowercase().replace(['-', '_', ' ', '.'], "");
    hidden(KEYS).iter().any(|k| l.contains(k.as_str()))
}

/// `owner/name` from a GitHub link or `owner/name` itself.
fn parse_git_repo(link: &str) -> Option<String> {
    let link = link.trim();
    let normalized;
    let link = if !link.contains("://") && link.split('/').next()?.contains('.') && !link.starts_with("github.com/") {
        normalized = format!("https://{link}");
        &normalized
    } else {
        link
    };
    if !link.contains("://") {
        return parse_repo(link);
    }
    let mut url = url::Url::parse(link).ok()?;
    if !matches!(url.scheme(), "https" | "http" | "ssh" | "git")
        || url.host_str().is_none()
        || (url.scheme() != "ssh" && !url.username().is_empty())
        || url.password().is_some() || url.query().is_some() || url.fragment().is_some()
    {
        return None;
    }
    let path = url.path().trim_end_matches('/').to_owned();
    if path.is_empty() {
        return None;
    }
    if url.host_str() == Some("github.com") && matches!(url.scheme(), "https" | "http") && url.port().is_none() {
        return parse_repo(url.as_str());
    }
    url.set_path(&path);
    Some(url.into())
}

#[cfg(test)]
#[test]
fn custom_git_links_preserve_non_github_paths_and_old_github_ids() {
    assert_eq!(
        parse_git_repo("https://codeberg.org/TrustNo1-Coder/Darner.git").as_deref(),
        Some("https://codeberg.org/TrustNo1-Coder/Darner.git")
    );
    assert_eq!(parse_git_repo("https://github.com/Owner/Project.git").as_deref(), Some("Owner/Project"));
    assert_eq!(parse_git_repo("Owner/Project").as_deref(), Some("Owner/Project"));
    assert_eq!(
        parse_git_repo("gitlab.example.org/group/SubGroup/Project.git").as_deref(),
        Some("https://gitlab.example.org/group/SubGroup/Project.git")
    );
    assert_eq!(
        parse_git_repo("ssh://git@192.0.2.1:2222/group/project.git").as_deref(),
        Some("ssh://git@192.0.2.1:2222/group/project.git")
    );
    for invalid in ["file:///C:/", "ext::cmd/path", "https://user:password@git.example/repo", "https://git.example/"] {
        assert!(parse_git_repo(invalid).is_none(), "{invalid}");
    }
}

fn parse_repo(link: &str) -> Option<String> {
    let s = link.trim().trim_end_matches('/').trim_end_matches(".git");
    let s = s
        .strip_prefix("https://github.com/")
        .or_else(|| s.strip_prefix("http://github.com/"))
        .or_else(|| s.strip_prefix("github.com/"))
        .unwrap_or(s);
    let mut parts = s.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    let ok = |p: &str| p.chars().any(|c| c.is_ascii_alphanumeric()) && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    (ok(owner) && ok(name)).then(|| format!("{owner}/{name}"))
}

fn fetch_buildwatch() -> Result<Vec<Project>, String> {
    let script = ureq::get(BUILDWATCH_FEED)
        .set("User-Agent", "PalmVI")
        .timeout(std::time::Duration::from_secs(15))
        .call()
        .map_err(|e| format!("BuildWatch could not be reached: {e}"))?
        .into_string()
        .map_err(|e| format!("BuildWatch sent something unreadable: {e}"))?;
    parse_buildwatch(&script)
}

fn parse_buildwatch(script: &str) -> Result<Vec<Project>, String> {
    // The site publishes a JSON object assigned to a JavaScript variable.
    let (_, json) = script.split_once("window.BUILDWATCH_DATA")
        .ok_or("BuildWatch's project data is missing")?;
    let json = json.trim_start().strip_prefix('=')
        .ok_or("BuildWatch's project data is missing")?;
    let body: serde_json::Value = serde_json::from_str(json.trim().trim_end_matches(';'))
        .map_err(|e| format!("BuildWatch sent something unreadable: {e}"))?;
    let projects = body["projects"].as_array().ok_or("BuildWatch's list has no projects")?;
    let number = |value: &serde_json::Value| {
        value.as_f64().or_else(|| value.as_str()?.trim().trim_end_matches('%').trim().parse().ok())
            .filter(|n| n.is_finite() && *n >= 0.0)
    };
    let mut rows: Vec<_> = projects
        .iter()
        .filter_map(|e| {
            let link = e["url"].as_str()?;
            let url = url::Url::parse(link).ok()?;
            // Anonymous review pages provide snapshots and have no Git clone endpoint.
            if url.scheme() != "https" || url.host_str() == Some("anonymous.4open.science") {
                return None;
            }
            if url.host_str() == Some("github.com") && url.path().trim_matches('/').split('/').count() != 2 {
                return None;
            }
            let repo = parse_git_repo(link)?;
            let name = e["name"].as_str().unwrap_or(&repo);
            if names_the_game(&repo) || names_the_game(name) {
                return None;
            }
            let gpu = e["vendor"].as_str().into_iter().filter(|vendor| !vendor.is_empty())
                .map(str::to_ascii_uppercase).collect();
            Some((number(&e["score"]).unwrap_or(0.0), Project {
                name: clean_text(name),
                branch: None,
                gpu,
                fps: number(&e["metrics"]["fps"]),
                render: number(&e["metrics"]["graphics"]).filter(|n| *n <= 100.0).map(|n| n / 100.0),
                verified: e["verified"].as_bool().unwrap_or(false),
                summary: clean_text(e["desc"].as_str().unwrap_or("")),
                custom: false,
                local_exe: None,
                archive_exe: None,
                repo,
            }))
        })
        .collect();
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut seen = std::collections::HashSet::new();
    Ok(rows.into_iter().map(|(_, project)| project)
        .filter(|project| seen.insert(project_key(&project.repo))).collect())
}

#[test]
fn buildwatch_catalog_ranks_and_normalizes_importable_projects() {
    let script = r##"
// Public feed
window.BUILDWATCH_DATA = {"projects":[
  {"name":"Preview","url":"#","score":100},
  {"name":"Snapshot","url":"https://anonymous.4open.science/r/sample/","score":99},
  {"name":"Repository tab","url":"https://github.com/Owner/Example/releases","score":98},
  {"name":"Darner","url":"https://codeberg.org/Owner/Darner.git","score":70,"vendor":"nvidia","verified":false,"metrics":{"fps":"N/A"}},
  {"name":"Example","url":"https://github.com/Owner/Example","score":80,"vendor":"amd","verified":true,"metrics":{"fps":"25","graphics":"86%"},"desc":"A community project"},
  {"name":"Duplicate","url":"https://github.com/owner/example.git","score":60}
]};
"##;
    let projects = parse_buildwatch(script).unwrap();
    assert_eq!(projects.len(), 2);
    assert_eq!(projects[0].repo, "Owner/Example");
    assert_eq!(projects[0].gpu, ["AMD"]);
    assert_eq!(projects[0].fps, Some(25.0));
    assert_eq!(projects[0].render, Some(0.86));
    assert_eq!(projects[0].summary, "A community project");
    assert!(projects[0].verified);
    assert_eq!(projects[1].repo, "https://codeberg.org/Owner/Darner.git");
    assert_eq!(projects[1].fps, None);
    assert!(!projects[1].verified);
    assert!(parse_buildwatch("window.BUILDWATCH_DATA = fetch('/');").is_err());
}

#[cfg(windows)]
pub(crate) fn hide_window(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    c.creation_flags(CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
pub(crate) fn hide_window(_: &mut Command) {}

impl App {
    fn any_job_running(&self) -> bool {
        self.job.lock().unwrap().running || self.project_jobs.running()
    }

    fn blocking_job(&self, repo: &str, installing: bool) -> Option<JobHandle> {
        if self.job.lock().unwrap().running { Some(self.job.clone()) }
        else { self.project_jobs.blocker(repo, installing) }
    }

    fn import_build_zip(&mut self, ctx: &egui::Context, input: PathBuf) {
        if self.job.lock().unwrap().running { return; }
        let name = input.file_stem().and_then(|name| name.to_str()).unwrap_or("Imported build").to_owned();
        use ring::rand::{SecureRandom, SystemRandom};
        let mut id = [0; 16];
        if SystemRandom::new().fill(&mut id).is_err() {
            self.job.lock().unwrap().import_error = Some("Could not create a build ID.".into());
            return;
        }
        let hex: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
        let repo = format!("archive://{hex}");
        let Some(job) = self.project_jobs.start(&repo, true, "Extracting build ZIP") else { return; };
        job.lock().unwrap().log.push(format!("Importing {name} from {}", input.display()));
        self.import_focus = Some((repo.clone(), self.saved.selected.clone(), self.view));
        let ctx = ctx.clone();
        self.log_export_status = None;
        std::thread::spawn(move || {
            let result = (|| -> Result<Project, String> {
                std::fs::create_dir_all(workspace().join("repos")).map_err(|error| error.to_string())?;
                let folder = repo_dir(&repo);
                let executable = build_zip::extract(&input, &folder)?;
                let target = target_dir(&repo);
                if let Err(error) = std::fs::create_dir_all(&target)
                    .and_then(|_| std::fs::write(built_file(&repo), "zip"))
                    .and_then(|_| build_activity::BuildActivity::record_build(&target, false))
                {
                    job.lock().unwrap().log.push(format!("Could not record the import date: {error}"));
                }
                Ok(Project {
                    name: name.clone(), repo, archive_exe: Some(executable), custom: true,
                    branch: None, gpu: Vec::new(), fps: None, render: None, verified: false,
                    summary: String::new(), local_exe: None,
                })
            })();
            let mut state = job.lock().unwrap();
            state.running = false;
            match result {
                Ok(project) => {
                    state.stage = "Build imported".into();
                    state.imported_project = Some(project);
                }
                Err(error) => {
                    state.stage = "Build import failed".into();
                    state.failed = true;
                    state.log.push(format!("ERROR: {error}"));
                    state.import_error = Some(format!("{name}: {error}"));
                }
            }
            state.log.save_session(&name,"ZIP import");
            ctx.request_repaint();
        });
    }

    fn new(cc: &eframe::CreationContext<'_>) -> App {
        theme::install(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx);
        let mut saved: Saved = cc.storage.and_then(|s| eframe::get_value(s, eframe::APP_KEY)).unwrap_or_default();
        if !saved.appearance_initialized{
            if slides::folder().read_dir().into_iter().flatten().flatten().any(|e|e.path().extension().and_then(|x|x.to_str()).is_some_and(|x|["jpg","jpeg","png"].iter().any(|a|x.eq_ignore_ascii_case(a)))){saved.appearance.adopt_slideshow();}
            saved.appearance_initialized=true;
        }
        let mut app=Self::from_saved(saved,slides::Slides::new());
        set_install_dir(&app.saved.install_dir);
        app.updater.check(&cc.egui_ctx);
        app.refresh_projects(&cc.egui_ctx);
        let ctx=cc.egui_ctx.clone();
        let job=app.job.clone();
        std::thread::spawn(move ||{let _=tools::detect();job.lock().unwrap().stage.clear();ctx.request_repaint();});
        app
    }

    fn from_saved(mut saved: Saved,slides:slides::Slides)->Self{
        if saved.render_scale <= 0.0 {
            saved.render_scale = 0.5;
        }
        let mut app = App {
            presence: discord::Presence::new(),
            hardware: hardware::Panel::default(),
            saved,
            screenshot_projects: None,
            updater: updater::Updater::default(),
            projects: Arc::new(Mutex::new(None)),
            job: Arc::new(Mutex::new(Job::default())),
            project_jobs: ProjectJobs::default(),
            import_focus: None,
            files: Vec::new(),
            files_for: String::new(),
            tools: None,
            confirm_uninstall: None,
            save_picker: None,
            save_manager: None,
            play_preset_picker: None,
            native_setup: None,
            pending_move: None,
            empty: false,
            finding: Arc::new(Mutex::new(None)),
            repos: Arc::new(Mutex::new(std::collections::HashMap::new())),
            show_log: true,
            expanded_log: None,
            log_export_status: None,
            slides,
            last_auto_check: -1.0,
            studio: ui::Studio::default(),
            view: View::Library,
            search: String::new(),
            add_repo: None,
            find_error: None,
            shown: None,
            shown_at: 0.0,
            modal_at: 0.0,
            modal_was_open: false,
            title_bar_done: false,
            size_checked: false,
        };
        if !app.saved.defaults_set {
            app.saved.defaults_set = true;
            app.saved.fix_8gb = true;
            app.saved.bright_shadows = true;
            app.saved.series_s = true;
            app.saved.render_scale = 0.5;
        }
        app
    }

    fn refresh_projects(&mut self, ctx: &egui::Context) {
        *self.projects.lock().unwrap() = None;
        let saved_ids: std::collections::HashMap<_, _> = self.saved.known_projects.iter()
            .chain(&self.saved.custom)
            .map(|p| (project_key(&p.repo), p.repo.clone()))
            .collect();
        let (slot, ctx) = (self.projects.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = fetch_buildwatch().map(|mut projects| {
                for project in &mut projects {
                    if let Some(saved_id) = saved_ids.get(&project_key(&project.repo)) {
                        project.repo.clone_from(saved_id);
                    }
                }
                projects
            });
            *slot.lock().unwrap() = Some(r);
            ctx.request_repaint();
        });
    }

    fn check_files(&mut self) {
        if self.files_for == self.saved.game_dir && !self.files.is_empty() {
            return;
        }
        let mut dir = normalize_dir(&self.saved.game_dir);
        // The exe in a folder under the one given: that folder is the game's.
        if !self.saved.game_dir.trim().is_empty() && !dir.join(EXE_NAME).is_file() {
            if let Some(found) = find_game_in(&dir, 2) {
                dir = found;
            }
        }
        let text = dir.display().to_string();
        if !self.saved.game_dir.trim().is_empty() && text != self.saved.game_dir {
            self.saved.game_dir = text;
        }
        self.empty = !self.saved.game_dir.is_empty()
            && std::fs::read_dir(&dir).map(|mut d| d.next().is_none()).unwrap_or(true);
        self.files = REQUIRED.iter().map(|f| (*f, !self.saved.game_dir.is_empty() && dir.join(f).is_file())).collect();
        self.files_for = self.saved.game_dir.clone();
    }

    fn files_ok(&self) -> bool {
        !self.files.is_empty() && self.files.iter().all(|f| f.1)
    }

    fn all_projects(&self) -> Vec<Project> {
        let mut v: Vec<Project> = self.saved.custom.clone();
        if let Some(Ok(list)) = &*self.projects.lock().unwrap() {
            v.extend(list.iter().cloned().map(|mut project| {
                if let Some(saved) = self.saved.known_projects.iter().find(|p| p.repo == project.repo) {
                    project.branch.clone_from(&saved.branch);
                }
                project
            }));
        }
        for p in &self.saved.known_projects{if !v.iter().any(|q|q.repo==p.repo){v.push(p.clone());}}
        v
    }

    fn selected_project(&self) -> Option<Project> {
        let sel = self.saved.selected.as_ref()?;
        self.all_projects().into_iter().find(|p| &p.repo == sel)
    }

    /// Looks again at `p`'s install and the newest version online.
    fn check_repo(&self, ctx: &egui::Context, p: &Project, manual: bool) {
        let ticket = Arc::new(());
        {
            let mut m = self.repos.lock().unwrap();
            let e = m.entry(p.repo.clone()).or_default();
            if e.checking.is_some() {
                return;
            }
            e.checking = Some(ticket.clone());
            if manual { e.feedback = None; }
        }
        let (repos, ctx, p) = (self.repos.clone(), ctx.clone(), p.clone());
        std::thread::spawn(move || {
            let st = repo_state(&p);
            if let Some(state) = repos.lock().unwrap().get_mut(&p.repo) {
                state.finish_check(&ticket, st, manual);
            }
            ctx.request_repaint();
        });
    }

    fn state_of(&self, repo: &str) -> Option<RepoState> {
        self.repos.lock().unwrap().get(repo).cloned()
    }

    /// A newer version online than the one installed, and not put off.
    fn update_for(&self, p: &Project) -> Option<String> {
        if !p.is_git() {
            return None;
        }
        // Not while this project is being installed or updated.
        {
            if self.project_jobs.get(&p.repo).is_some_and(|j| j.lock().unwrap().running) {
                return None;
            }
        }
        let remote = self.state_of(&p.repo)?.remote?;
        // What is installed now, from disk: a check that started before the
        // last update finished must not bring the old version back.
        if !project_installed(&p.repo) {
            return None;
        }
        let built = std::fs::read_to_string(built_file(&p.repo)).ok().map(|s| s.trim().to_string());
        let newer = built.as_deref() != Some(remote.as_str());
        let later = self.saved.later.iter().any(|(r, c)| r == &p.repo && c == &remote);
        (newer && !later).then_some(remote)
    }

    fn start(&mut self, ctx: &egui::Context, p: Project, kind: Kind) {
        if self.job.lock().unwrap().running { return; }
        let Some(job) = self.project_jobs.start(&p.repo, kind == Kind::Install, "Starting") else { return; };
        if matches!(kind, Kind::Play(_)) {
            let mut play_job = job.lock().unwrap();
            play_job.presence = Some(self.presence.clone());
            #[cfg(windows)]
            {
                if let Some(profile) = self.saved.project_launch.get_mut(&project_key(&p.repo)) {
                    play_job.input_trial.options = profile.input_options.for_play();
                    play_job.input_trial.options.camera = false;
                    play_job.input_trial.options.camera_actions = false;
                    play_job.input_trial.options.direct_view = false;
                    play_job.input_trial.options.mouse_only_startup = false;
                }
            }
            play_job.play_stats = Some(self.saved.play_stats.clone());
            play_job.draw_cutoff = self.saved.draw_cutoff_for_key(&project_key(&p.repo));
        }
        // An install over an installed project is an update.
        let updating = kind == Kind::Install && project_installed(&p.repo);
        if kind == Kind::Install {
            let action = if updating { "Updating" } else { "Installing" };
            job.lock().unwrap().log.push(format!("{action} {} ({})", p.name, p.repo));
        }
        // Anchor legacy choices to the currently installed commit before a build can replace it.
        if updating && !p.runs_standalone() {
            if let Some(revision) = installed_revision(&p.repo) {
                self.saved.project_launch.entry(project_key(&p.repo)).or_default()
                    .reviewed_script_revision.get_or_insert(revision);
            }
        }
        if matches!(kind, Kind::Install | Kind::InstallDlss | Kind::Warm) {
            self.show_log = true;
        }
        self.log_export_status = None;
        if matches!(kind, Kind::Play(_) | Kind::Warm) {
            self.saved.initialize_nvidia_profile(&p);
        }
        let script = if matches!(kind, Kind::Play(_) | Kind::Warm) {
            self.saved.refresh_repo_preset(&p)
        } else { Ok(None) };
        let settings = self.saved.project_launch.get(&project_key(&p.repo));
        let launch = self.saved.launch(&p.repo, matches!(&script, Ok(Some((_, true)))));
        let mut launch = launch;
        let launch_root = project_script_root(&p);
        if foxhound::supported(&launch_root) {
            launch.warm_first = !launch.foxhound.skip_shaders || !launch.foxhound.skip_pipelines;
            launch.pipelines = !launch.foxhound.skip_pipelines;
            launch.args = launch.program_args.clone();
            let mut extra = launch.controller.launch_switches();
            if let Some(switches) = settings.and_then(|profile| profile.switches.as_deref()) {
                for (key, value) in foxhound::switch_overrides(&launch_root, switches) {
                    extra.push_str(&format!("\n{key}={value}"));
                }
            }
            if let Some(graphics) = settings.and_then(|profile| profile.graphics) {
                if graphics.fix_8gb { extra.push_str("\nVICTORY_TEXTURE_DROP_MIPS=2\nVICTORY_NULL_COLOR=grey"); }
                if graphics.bright_shadows { extra.push_str("\nVICTORY_AMBIENT=0.6"); }
            } else {
                launch.series_s = false;
                launch.fullscreen = true;
                launch.output = OutputResolution::Default;
            }
            launch.series_s = launch.foxhound.series_s(launch.series_s);
            launch.extra = extra;
        }
        if matches!(kind, Kind::Play(_) | Kind::Warm) {
            let mut job = job.lock().unwrap();
            job.log.report(concat!("PalmVI version: ", env!("CARGO_PKG_VERSION")));
            job.log.report(format!("Project: {} ({})", p.name, p.repo));
            match script {
                Ok(Some((name, _))) => job.log.report(format!("Loaded current repository preset: {name} (profile edits retained).")),
                Err(error) => job.log.report(format!("Using saved launch switches. Could not refresh repository preset: {error}")),
                Ok(None) => {}
            }
            if let Ok(revision) = std::fs::read_to_string(built_file(&p.repo)) {
                job.log.report(format!("Installed revision: {}", revision.trim()));
            }
            if let Some(preset) = settings.and_then(|settings| settings.selected_preset.as_deref()) {
                job.log.report(format!("Selected launch preset: {preset}"));
            }
        }
        let (ctx, repos) = (ctx.clone(), self.repos.clone());
        std::thread::spawn(move || {
            let r = match &kind {
                Kind::Install => install(&job, &ctx, &p, updating, launch.foxhound.diagnostics),
                Kind::ClearRenderCache => storage::clear_render_cache(&workspace(), &slug(&p.repo)).map_err(|e| e.to_string()),
                Kind::ClearShaders => {
                    stage(&job, &ctx, "Clearing shader cache");
                    storage::clear_shaders(&workspace(), &slug(&p.repo)).map_err(|e| e.to_string())
                }
                Kind::InstallFsr => project_exe(&p).and_then(|exe| {
                    stage(&job, &ctx, "Installing AMD FSR files");
                    run(&job, &ctx, darner::tool(&exe, &project_script_root(&p), &p.repo).arg("get-fsr"))
                }),
                Kind::InstallDlss => project_exe(&p).and_then(|exe| {
                    stage(&job, &ctx, "Downloading NVIDIA Streamline for DLSS and frame generation");
                    run(&job, &ctx, darner::tool(&exe, &project_script_root(&p), &p.repo).arg("get-dlss"))
                }),
                Kind::Play(choice) => play(&job, &ctx, &p, &launch, choice),
                Kind::Uninstall => uninstall(&job, &ctx, &p),
                Kind::Warm => project_exe(&p).and_then(|exe| {
                    let command = game_command(&exe, &p, &launch, Some(&job))?;
                    warm(&job, &ctx, &command, &launch)
                }),
            };
            // Publish the final repository state before releasing the project for another operation.
            if matches!(kind, Kind::Install | Kind::Uninstall) {
                let st = repo_state(&p);
                repos.lock().unwrap().insert(p.repo.clone(), st);
            } else if matches!(kind, Kind::Play(_)) && p.local_exe.is_none() {
                if let Some(state) = repos.lock().unwrap().get_mut(&p.repo) {
                    state.activity = build_activity::BuildActivity::read(&target_dir(&p.repo));
                }
            }
            if matches!(kind, Kind::Play(_) | Kind::Warm | Kind::ClearShaders | Kind::ClearRenderCache) {
                repos.lock().unwrap().entry(p.repo.clone()).or_default().refresh_warm_history(&p);
            }
            {
                let mut j = job.lock().unwrap();
                j.running = false;
                if matches!(kind, Kind::Play(_) | Kind::Warm) {
                    let result = match &r {
                        _ if j.stopped => "Stopped by user".to_owned(),
                        Ok(()) => "Completed successfully".to_owned(),
                        Err(error) => format!("Failed: {error}"),
                    };
                    j.log.report(format!("\nJob result: {result}"));
                }
                match r {
                    _ if j.stopped => j.stage = "Stopped".into(),
                    Ok(()) => {
                        if kind == Kind::Install {
                            j.updated_project = Some(p.clone());
                        }
                        if kind == Kind::Uninstall && p.archive_exe.is_some() {
                            j.removed_archive = Some(p.repo.clone());
                        }
                        j.stage = match kind {
                            Kind::Install if updating => "Updated: ready to play".into(),
                            Kind::Install => "Installed: ready to play".into(),
                            Kind::InstallDlss => "NVIDIA DLSS files ready".into(),
                            Kind::InstallFsr => "AMD FSR setup finished".into(),
                            Kind::ClearRenderCache => "Shader and pipeline cache cleared".into(),
                            Kind::ClearShaders => "Shader cache cleared".into(),
                            Kind::Play(_) => if p.runs_standalone() { "Program closed".into() } else { "Game closed".into() },
                            Kind::Uninstall => "Uninstalled".into(),
                            Kind::Warm => "Shaders warmed up: ready to play".into(),
                        }
                    }
                    Err(e) => {
                        j.failed = true;
                        j.stage = match kind {
                            Kind::Install if updating => "Update failed: the old version is still installed (see the log)".into(),
                            Kind::Install => "Install failed (see the log)".into(),
                            Kind::Warm => "Warm-up failed (see the log)".into(),
                            _ => "Failed".into(),
                        };
                        j.log.push(format!("ERROR: {e}"));
                    }
                }
                let action=match kind{Kind::Play(_)=>"Play",Kind::Install if updating=>"Update",Kind::Install=>"Install",Kind::InstallDlss=>"NVIDIA DLSS setup",Kind::InstallFsr=>"AMD FSR setup",Kind::ClearRenderCache=>"Clear renderer cache",Kind::ClearShaders=>"Clear shader cache",Kind::Warm=>"Shader warm-up",Kind::Uninstall=>"Uninstall"};
                j.log.save_session(&p.name,action);
            }
            ctx.request_repaint();
        });
    }
}


fn stage(job: &Arc<Mutex<Job>>, ctx: &egui::Context, s: &str) {
    let mut j = job.lock().unwrap();
    j.stage = s.to_string();
    j.log.push(format!("== {s}"));
    ctx.request_repaint();
}

/// Downloads `p` (or its newest version) and builds it, once; it stays
/// installed until the player updates it.
fn install(job: &Arc<Mutex<Job>>, ctx: &egui::Context, p: &Project, updating: bool, diagnostics: bool) -> Result<(), String> {
    let target = target_dir(&p.repo);
    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    let install_lock = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(target.join("palmvi-build.lock")).map_err(|e| e.to_string())?;
    install_lock.try_lock().map_err(|e| format!("Could not lock the project for installation: {e}"))?;
    let ws = workspace();
    std::fs::create_dir_all(ws.join("repos")).map_err(|e| format!("cannot make {}: {e}", ws.display()))?;
    let dir = repo_dir(&p.repo);
    let url = p.clone_url();
    if dir.join(".git").is_dir() {
        stage(job, ctx, "Downloading the new version");
        let refspec = p.branch.clone().unwrap_or_else(|| "HEAD".into());
        run(job, ctx, tools::git().args(["fetch", "--depth", "1", "origin", &refspec]).current_dir(&dir))?;
        run(job, ctx, tools::git().args(["reset", "--hard", "FETCH_HEAD"]).current_dir(&dir))?;
    } else {
        stage(job, ctx, "Downloading the project");
        let mut c = tools::git();
        c.args(["clone", "--depth", "1"]);
        if let Some(b) = &p.branch {
            c.args(["--branch", b]);
        }
        c.arg("--").arg(&url).arg(&dir);
        run(job, ctx, &mut c)?;
    }
    if dir.join(".gitmodules").is_file() {
        stage(job, ctx, "Downloading project submodules");
        run(job, ctx, tools::git().args(["submodule", "sync", "--recursive"]).current_dir(&dir))?;
        run(job, ctx, tools::git()
            .args(["submodule", "update", "--init", "--recursive", "--depth", "1"])
            .current_dir(&dir))?;
    }
    stage(job, ctx, "Building (the first time takes several minutes)");
    build_project(job, ctx, p, &dir, &target, diagnostics)?;
    let mut c = tools::git();
    c.args(["rev-parse", "HEAD"]).current_dir(&dir);
    hide_window(&mut c);
    if let Ok(out) = c.output() {
        if out.status.success() {
            let record = std::fs::write(built_file(&p.repo), String::from_utf8_lossy(&out.stdout).trim())
                .and_then(|_| build_activity::BuildActivity::record_build(&target, updating));
            if let Err(error) = record {
                job.lock().unwrap().log.push(format!("Could not record the update: {error}"));
            }
        }
    }
    Ok(())
}

fn cargo_artifacts(job: &Arc<Mutex<Job>>, ctx: &egui::Context, cargo: &mut Command) -> Result<Vec<serde_json::Value>, String> {
    if !cargo.get_args().any(|arg| arg == "--message-format=json-render-diagnostics") {
        cargo.arg("--message-format=json-render-diagnostics");
    }
    let artifacts = Arc::new(Mutex::new(Vec::new()));
    let captured = artifacts.clone();
    run_with_output(job, ctx, cargo, None, false, |_| {}, move |line| {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else { return Some(line) };
        if message["reason"] == "compiler-artifact" && message["executable"].is_string() {
            captured.lock().unwrap().push(message);
            return None;
        }
        message["message"]["rendered"].as_str().map(str::to_owned)
    })?;
    let result = std::mem::take(&mut *artifacts.lock().unwrap());
    Ok(result)
}

fn build_project(job: &Arc<Mutex<Job>>, ctx: &egui::Context, p: &Project, dir: &Path, target: &Path, diagnostics: bool) -> Result<(), String> {
    let workspace = cargo_workspace(dir)?;
    let metadata = rust_project::metadata(&workspace)?;
    let player_binary = rust_project::victory_binary(&workspace, &metadata, !p.custom);
    let foxhound_diag = diagnostics && foxhound::supported(&workspace) && player_binary.is_some();
    let profile = if foxhound_diag { "diag" } else if player_binary.is_some() { detect_build_profile(&workspace) } else { "release" };
    let has_lockfile = workspace.join("Cargo.lock").is_file();
    let mut cargo = tools::cargo();
    cargo.args(["build", "--profile", profile, "--target-dir"]);
    cargo.arg(target);
    if has_lockfile {
        cargo.arg("--locked");
    }
    cargo.current_dir(&workspace);
    if let Some(bin) = player_binary {
        let is_darner = darner::supported(&workspace);
        cargo.args(["-p", if is_darner { "darner" } else { "victory" }]);
        let _darner_menu = if is_darner { f1_menu::prepare_darner_autosave(&workspace)? } else { None };
        if foxhound_diag { cargo.args(["--features", "diagnostics"]); }
        let configure_agility = agility::compatible(&metadata) && agility::windows_10()?;
        let native_agility = configure_agility && agility::native_feature(&metadata);
        if bin != "victory" || native_agility || documented_scarlet_script(&workspace).is_some() {
            cargo.args(["--bin", bin]);
        }
        if native_agility {
            cargo.args(["--features", "agility"]);
        }
        if profile == hotscarlett::BUILD_PROFILE && hotscarlett::supported(&workspace) {
            cargo.args(["--features", hotscarlett::BUILD_FEATURES]);
            job.lock().unwrap().log.push("Building with HotScarlett’s diagfast profile and diagnostics,mimalloc features.".into());
        }
        // Scarlett's diag profile and Cargo's diagnostics feature are separate switches.
        if profile == "diag"
            && metadata["packages"].as_array().is_some_and(|packages| packages.iter().any(|pkg|
                pkg["name"] == "victory" && pkg["features"].get("diagnostics").is_some()))
            && std::fs::read_to_string(workspace.join("scripts/play-scarlett.ps1")).is_ok_and(|script|
                script.contains("cargo build --profile diag -p victory --features diagnostics"))
        {
            cargo.args(["--features", "diagnostics"]);
            job.lock().unwrap().log.push("Building with the Scarlett launcher's diagnostics feature.".into());
        }
        let mut input = match controller::runtime_input::prepare(&workspace) {
                Ok(adapter) => adapter,
                Err(error) => {
                    job.lock().unwrap().log.push(format!("Building the original project. Optional GameInput adapter unavailable: {error}"));
                    None
                }
        };
        if input.is_some() { job.lock().unwrap().log.push("Building the PalmVI GameInput adapter for driver-free keyboard and mouse.".into()); }
        let mut menu = match f1_menu::prepare(&workspace) {
            Ok(edit) => edit,
            Err(e) => {
                job.lock().unwrap().log.push(format!("Using the project's F1 appearance: {e}"));
                None
            }
        };
        if menu.is_some() { job.lock().unwrap().log.push("Detected a compatible F1 menu. Building PalmVI appearance support.".into()); }
        let mut input_host = match offline_host::prepare(&workspace) {
            Ok(edit) => edit,
            Err(e) => {
                job.lock().unwrap().log.push(format!("Optional offline input host unavailable: {e}"));
                None
            }
        };
        if input_host.is_some() {
            job.lock().unwrap().log.push("Building camera and vehicle detection support.".into());
        }
        let mut result = cargo_artifacts(job, ctx, &mut cargo);
        if result.is_err() && !job.lock().unwrap().stopped {
            if let Some(edit) = &mut input {
                if edit.remove_direct()? {
                    job.lock().unwrap().log.push("Retrying with the shared GameInput adapter.".into());
                    result = cargo_artifacts(job, ctx, &mut cargo);
                }
            }
        }
        if result.is_err() && !job.lock().unwrap().stopped {
            if let Some(mut edit) = input_host.take() {
                edit.restore()?;
                job.lock().unwrap().log.push("Retrying without the optional offline input host.".into());
                result = cargo_artifacts(job, ctx, &mut cargo);
            }
        }
        if result.is_err() && !job.lock().unwrap().stopped {
            if let Some(mut edit) = menu.take() {
                edit.restore()?;
                job.lock().unwrap().log.push("Retrying the build with the project's original F1 menu.".into());
                result = cargo_artifacts(job, ctx, &mut cargo);
            }
        }
        let artifacts = match result {
            Err(error) if input.is_some() && !job.lock().unwrap().stopped => {
                input.as_mut().unwrap().restore()?;
                job.lock().unwrap().log.push(format!("GameInput adapter build failed ({error}). Retrying the original project."));
                cargo_artifacts(job, ctx, &mut cargo)?
            }
            other => other?,
        };
        let player = artifacts.iter().find(|a| a["target"]["name"] == bin
            && a["target"]["kind"].as_array().is_some_and(|k| k.iter().any(|v| v == "bin")))
            .and_then(|a| a["executable"].as_str()).ok_or_else(|| format!("Cargo did not report the {bin} executable"))?;
        let executable = Path::new(player);
        let relative = executable.strip_prefix(target).map_err(|_| "Cargo reported a player outside the install folder")?;
        if !executable.is_file() { return Err(format!("the build made no {}", executable.display())); }
        if is_darner && agility::windows_10()? && !executable.parent().is_some_and(|parent| parent.join("D3D12/D3D12Core.dll").is_file()) {
            stage(job, ctx, "Installing Microsoft's Direct3D runtime for Darner");
            run(job, ctx, darner::tool(executable, &workspace, &p.repo).arg("get-d3d12"))?;
        }
        if configure_agility {
            agility::configure(job, ctx, &cargo, executable, target, dir)?;
        }
        #[cfg(windows)]
        if controller::runtime_input::supports_offline_host(executable) {
            job.lock().unwrap().log.push("Verified camera and seat host in the built player.".into());
        }
        #[cfg(windows)]
        if controller::runtime_input::supports_native_look(executable) {
            job.lock().unwrap().log.push("Verified native camera and vehicle reader in the built player.".into());
        }
        if let Some(mut input) = input { input.restore()?; }
        if let Some(mut menu) = menu { menu.restore()?; }
        if let Some(mut edit) = input_host { edit.restore()?; }
        let record = target.join("victory-binary.txt");
        let temp = record.with_extension("tmp");
        std::fs::write(&temp, relative.to_str().ok_or("Invalid Cargo executable path")?)
            .and_then(|_| std::fs::rename(temp, record)).map_err(|e| format!("Could not record the player path: {e}"))?;
        let marker = rust_install_file(&p.repo);
        if marker.exists() {
            std::fs::remove_file(marker).map_err(|error| error.to_string())?;
        }
    } else {
        cargo.arg("--workspace");
        let artifacts = cargo_artifacts(job, ctx, &mut cargo)?;
        let executable = rust_project::select_executable(&metadata, &artifacts)
            .map(|exe| Path::new(exe).strip_prefix(target).map(Path::to_owned))
            .transpose().map_err(|_| "Cargo reported an executable outside the install folder")?;
        let marker = rust_install_file(&p.repo);
        let temporary = marker.with_extension("tmp");
        let record = serde_json::to_vec(&RustInstall { executable }).map_err(|error| error.to_string())?;
        std::fs::write(&temporary, record).and_then(|_| std::fs::rename(&temporary, &marker))
            .map_err(|error| format!("Could not record the installed Rust project: {error}"))?;
    }
    Ok(())
}

/// Deletes `p`'s download and build (and its shader cache); its saves stay.
fn uninstall(job: &Arc<Mutex<Job>>, ctx: &egui::Context, p: &Project) -> Result<(), String> {
    if p.local_exe.is_some() {
        return Err("this build was not installed by PalmVI".into());
    }
    stage(job, ctx, "Uninstalling");
    storage::uninstall_project(&workspace(), &slug(&p.repo), |dir| {
        job.lock().unwrap().log.push(format!("removing {}", dir.display()));
        ctx.request_repaint();
    }).map_err(|e| e.to_string())
}

/// The victory.exe `p` runs with: its build, or a build already on this PC.
fn project_exe(p: &Project) -> Result<PathBuf, String> {
    let exe = p.archive_program().or_else(|| p.local_exe.as_ref().map(PathBuf::from))
        .unwrap_or_else(|| built_exe(&p.repo));
    if exe.is_file() {
        Ok(exe)
    } else {
        Err("this project is not installed yet: press Install".into())
    }
}

/// The environment victory.exe runs with, the same for the warm-up and for
/// Play: the project's own env vars (from its scripts/play.ps1) first, then
/// the mode, its data and cache folders, and the player's switches.
fn victory_env(c: &mut Command, p: &Project, l: &Launch, hot: Option<&hotscarlett::LaunchDefaults>) {
    let root = project_script_root(p);
    let vice_tay = vice_tay::supported(&root);
    let foxhound = foxhound::supported(&root);
    if let Some(program) = p.archive_program() {
        if let Some(directory) = program.parent() {
            c.current_dir(directory);
            if !l.use_script_defaults {
                for (key, value) in build_zip::launch_defaults(directory) {
                    c.env(key, value);
                }
            }
        }
    } else if p.is_git() && root.is_dir() {
        c.current_dir(&root);
    } else if let Some(parent) = p.local_exe.as_deref().and_then(|exe| Path::new(exe).parent()).filter(|p| p.is_dir()) {
        c.current_dir(parent);
    }
    if l.scarlett_shader_pass || l.scarlet_fps || vice_tay || hot.is_some() {
        for (key, _) in std::env::vars_os() {
            let upper = key.to_string_lossy().to_ascii_uppercase();
            if upper.starts_with("VICTORY_")
                && !(l.scarlet_fps && upper == "VICTORY_CONFIG")
                && !(vice_tay && vice_tay::PRESERVED_ENV.contains(&upper.as_str())) {
                c.env_remove(key);
            }
        }
    }
    c.env("VICTORY_GAME_DIR", &l.game_dir);
    if !l.use_script_defaults && !foxhound {
        for (k, v) in detect_launch_env(&root) {
            c.env(&k, &v);
        }
    }
    if vice_tay {
        let adapter_override = l.extra.lines().any(|line| line.split_once('=')
            .is_some_and(|(key, _)| key.trim() == "VICTORY_D3D12_ADAPTER"));
        let mut settings = vice_tay::defaults(hardware::vice_tay(), adapter_override);
        if l.graphics_override {
            settings.insert("VICTORY_FULLSCREEN", if l.fullscreen { "1" } else { "0" }.into());
        }
        c.envs(settings);
    }
    if let Some(defaults) = hot {
        c.envs(&defaults.env);
    }
    if !foxhound && l.series_s && ((!l.scarlet_fps && hot.is_none()) || l.graphics_override) {
        c.env("VICTORY_OWN_UPSCALER", "1");
        c.env("VICTORY_RENDER_SCALE", format!("{:.2}", l.scale));
    }
    if let Some(size) = l.output.dimensions().filter(|_| !foxhound) {
        c.env("VICTORY_OUTPUT", size);
    }
    let ws = workspace();
    let data = ws.join("data").join(slug(&p.repo));
    c.env("VICTORY_DATA_DIR", &data);
    c.env("VICTORY_CACHE_DIR", ws.join("cache").join(slug(&p.repo)));
    for line in l.extra.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            if k.starts_with("VICTORY_") {
                if foxhound && k == "VICTORY_STREAMLINE_DIR" && !v.trim().is_empty() {
                    c.env(k, root.join(v.trim()));
                } else {
                    c.env(k, v.trim());
                }
            }
        }
    }
    if l.scarlet_fps {
        let rays = script_preset::enabled(&l.extra, script_preset::RAY_TRACING);
        let probes = !rays && script_preset::enabled(&l.extra, &["VICTORY_PROBE_RAYS"]);
        // The script sets only the active branch. Some runtime flags use key presence.
        for (keys, on) in [
            (script_preset::RAY_TRACING, rays),
            (&["VICTORY_PROBE_RAYS", "VICTORY_PLANE_NOW"][..], probes),
            (&["VICTORY_AMBIENT", "VICTORY_AMBIENT_AIR", "VICTORY_AMBIENT_SPECULAR"][..], !rays && !probes),
        ] {
            for key in keys {
                if !on { c.env_remove(key); }
                else if probes && *key == "VICTORY_PLANE_NOW" { c.env(key, "1"); }
            }
        }
        for key in script_preset::HOOKS {
            if l.extra.lines().rev().filter_map(|line| line.split_once('=')).find(|(k,_)| k.trim()==*key).is_some_and(|(_,v)| v.trim()=="0") {
                c.env_remove(key);
            }
        }
    }
}

fn child_command(base: &Command) -> Command {
    let mut command = Command::new(base.get_program());
    if let Some(dir) = base.get_current_dir() { command.current_dir(dir); }
    for (key, value) in base.get_envs() {
        if let Some(value) = value { command.env(key, value); } else { command.env_remove(key); }
    }
    command
}

fn supports_flag(help: &str, flag: &str) -> bool { help.split_whitespace().any(|word| word == flag) }

fn victory_help(base: &Command, subcommand: &str) -> Option<String> {
    let mut command = child_command(base);
    command.args([subcommand, "--help"]);
    hide_window(&mut command);
    let output = command.output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Some forks open their pipeline bookkeeping files even before the first game run.
fn prepare_pipeline_cache(command: &Command) -> Result<(), String> {
    let Some(cache) = launch_folder(command, "VICTORY_CACHE_DIR") else {
        return Ok(());
    };
    let folder = cache.join("pipelines");
    std::fs::create_dir_all(&folder)
        .map_err(|error| format!("Could not create the pipeline cache folder {}: {error}", folder.display()))
}

fn launch_folder(command: &Command, key: &str) -> Option<PathBuf> {
    let value = command.get_envs().find(|(name, _)| *name == key)?.1?;
    if value.is_empty() { return None; }
    Some(command.get_current_dir().unwrap_or(Path::new(".")).join(value))
}

fn prepare_launch_folders(command: &Command) -> Result<(), String> {
    for key in ["VICTORY_DATA_DIR", "VICTORY_CACHE_DIR"] {
        if let Some(folder) = launch_folder(command, key) {
            std::fs::create_dir_all(&folder).map_err(|e| format!("Could not create {key} at {}: {e}", folder.display()))?;
        }
    }
    Ok(())
}

/// Reuse Scarlett's pretranslation only when the executable, archive and effective
/// translation settings still match and the shader cache still contains files.
fn shader_stamp(base: &Command, archive: &Path) -> Option<(PathBuf, String)> {
    let cache = launch_folder(base, "VICTORY_CACHE_DIR")?;
    let mut inputs = Vec::new();
    for path in [Path::new(base.get_program()), archive] {
        let info = path.metadata().ok()?;
        inputs.push(format!("{path:?} {:?} {}", info.modified().ok()?, info.len()));
    }
    for (key, value) in base.get_envs() {
        if key != "VICTORY_DATA_DIR" {
            inputs.push(format!("{key:?}={value:?}"));
        }
    }
    Some((cache.join("mandyhub-shaders-ahead.txt"), inputs.join("\n")))
}

#[cfg(test)]
#[test]
fn pipeline_warm_up_creates_the_configured_cache_on_first_use() {
    let root = std::env::temp_dir().join(format!("mandyhub-pipeline-cache-{}", std::process::id()));
    let mut command = Command::new("victory.exe");
    command.current_dir(&root).env("VICTORY_CACHE_DIR", "custom cache");
    prepare_pipeline_cache(&command).unwrap();
    prepare_pipeline_cache(&command).unwrap();
    assert!(root.join("custom cache").join("pipelines").is_dir());
    std::fs::remove_dir(root.join("custom cache").join("pipelines")).unwrap();
    std::fs::remove_dir(root.join("custom cache")).unwrap();
    std::fs::remove_dir(root).unwrap();
}

/// Fills the same shader cache as Play, using the commands the installed fork exposes.
fn warm(job: &Arc<Mutex<Job>>, ctx: &egui::Context, base: &Command, l: &Launch) -> Result<(), String> {
    let result = run_warm_pass(job, ctx, base, l);
    let (key, stopped) = { let j = job.lock().unwrap(); (j.repo.clone(), j.stopped) };
    if let Some(repo) = key {
        use shader_history::{Outcome, Pass};
        let (outcome, summary) = match &result {
            Ok((summary, warnings)) => (if *warnings { Outcome::Partial } else { Outcome::Complete }, summary.clone()),
            Err(_) if stopped => (Outcome::Stopped, "Warm-up stopped before completion.".into()),
            Err(_) => (Outcome::Failed, "See the warm-up error in the session log.".into()),
        };
        let mut pass = Pass::new(Path::new(base.get_program()), installed_revision(&repo), outcome, summary);
        pass.cache_root = launch_folder(base, "VICTORY_CACHE_DIR");
        if let Err(error) = pass.write(&workspace(), &slug(&repo)) {
            job.lock().unwrap().log.report(format!("Could not save the last shader warm-up result: {error}"));
        }
        job.lock().unwrap().last_warm = Some(pass);
    }
    result.map(|_| ())
}

fn run_warm_pass(job: &Arc<Mutex<Job>>, ctx: &egui::Context, base: &Command, l: &Launch) -> Result<(String, bool), String> {
    stage(job, ctx, "Warming up shaders (checking build support)");
    prepare_launch_folders(base)?;
    if base.get_current_dir().is_some_and(darner::supported) {
        stage(job, ctx, "Preloading with Darner");
        let mut command = darner::warm_command(base, &l.game_dir);
        job.lock().unwrap().log.command("Darner preload", &command, false);
        run_with_output(job, ctx, &mut command, None, true, |_| {}, Some)?;
        return Ok(("Darner preload completed".into(), true));
    }
    let files: Vec<PathBuf> = WARM_FILES.iter().map(|f| l.game_dir.join(f)).filter(|f| f.is_file()).collect();
    if files.is_empty() && !l.scarlet_fps {
        return Err("the game files were not found: choose their folder in Settings".into());
    }
    let vice_tay = base.get_current_dir().is_some_and(vice_tay::supported);
    let foxhound = base.get_current_dir().is_some_and(foxhound::supported);
    let hot = base.get_current_dir().filter(|root| hotscarlett::supported(root))
        .and_then(|root| hotscarlett::launch_defaults(root, None, None, false).ok());
    let translate = if l.scarlett_shader_pass || l.scarlet_fps || vice_tay || foxhound || hot.is_some() { None } else { victory_help(base, "translate") };
    let translate_cache = translate.as_deref().filter(|help| supports_flag(help, "--cache"));
    let mut commands = Vec::new();
    let mut shaders = child_command(base);
    let mut stamp = None;
    let foxhound_wave32 = foxhound && !base.get_envs().any(|(key, _)| key == "VICTORY_HOST_WAVE")
        && hardware::foxhound_wave32();
    if vice_tay {
        let source = launch_folder(base, "VICTORY_GAME_DIR").unwrap_or_else(|| l.game_dir.clone());
        shaders.args(["shaders", "--if-needed"]).arg(source);
    } else if foxhound {
        if foxhound_wave32 {
            shaders.env("VICTORY_HOST_WAVE", "32");
        }
        let archive = l.game_dir.join("shaders.rpf");
        stamp = shader_stamp(&shaders, &archive);
        shaders.arg("shaders").arg(&l.game_dir);
    } else if l.scarlet_fps {
        shaders.arg("shaders").arg(&l.game_dir);
    } else if l.scarlett_shader_pass || hot.is_some() {
        let rpf = l.game_dir.join("shaders.rpf");
        if !rpf.is_file() { return Err(format!("Shader archive missing: {}", rpf.display())); }
        stamp = shader_stamp(base, &rpf);
        shaders.arg("shaders").arg(rpf);
    } else if let Some(help) = translate_cache {
        shaders.args(["translate", "--cache"]);
        if l.pipelines && supports_flag(help, "--pipelines") {
            shaders.arg("--pipelines");
        }
        shaders.args(&files);
    } else if victory_help(base, "shaders").is_some() {
        shaders.arg("shaders").args(&files);
    } else {
        return Err("This build offers neither translate --cache nor shaders for shader warm-up.".into());
    }
    let combined_pipelines = shaders.get_args().any(|arg| arg == "--pipelines");
    let cached = stamp.as_ref().and_then(|(path, expected)| {
        let old = std::fs::read_to_string(path).ok()?;
        let (inputs, summary) = old.rsplit_once("\n\n")?;
        (inputs == expected && path.with_file_name("shaders").read_dir().is_ok_and(|mut entries| entries.next().is_some_and(|entry| entry.is_ok())))
            .then(|| summary.to_owned())
    });
    let mut status = if foxhound && l.foxhound.skip_shaders {
        "Shader translation disabled for this project".to_owned()
    } else if let Some(summary) = cached {
        job.lock().unwrap().log.report(format!("Shader warm-up: cache current for this build and settings. Previous pass: {summary}"));
        format!("Shader cache current · {summary}")
    } else {
        commands.push(shaders);
        "Shader warm-up completed".to_owned()
    };
    if l.pipelines && !combined_pipelines {
        if l.scarlet_fps || foxhound {
            let mut pipelines = child_command(base);
            if foxhound_wave32 { pipelines.env("VICTORY_HOST_WAVE", "32"); }
            pipelines.arg("warm");
            commands.push(pipelines);
        } else if let Some(help) = victory_help(base, "warm") {
            let mut pipelines = child_command(base);
            pipelines.arg("warm");
            if supports_flag(&help, "--used") && !hot.as_ref().is_some_and(|settings| settings.prepare == Some(true)) {
                pipelines.arg("--used");
            }
            commands.push(pipelines);
        } else {
            status.push_str(" · pipeline warm-up unavailable");
            job.lock().unwrap().log.report("Pipeline warm-up skipped: the build has no supported pipeline command.");
        }
    }
    if !l.pipelines {
        job.lock().unwrap().log.report("Pipeline warm-up skipped: disabled in Settings.");
    }
    let warming_pipelines = combined_pipelines || commands.iter().any(|cmd| cmd.get_args().next().is_some_and(|arg| arg == "warm"));
    let mut pipeline_status = "pipeline warm-up completed".to_owned();
    for mut command in commands {
        let separate_pipelines = command.get_args().next().is_some_and(|arg| arg == "warm");
        let label = if separate_pipelines {
            "Pipeline warm-up"
        } else if command.get_args().any(|arg| arg == "--pipelines") {
            "Shader and pipeline warm-up"
        } else {
            "Shader warm-up"
        };
        stage(job, ctx, match label {
            "Pipeline warm-up" => "Warming up pipelines",
            "Shader and pipeline warm-up" => "Warming up shaders and pipelines",
            _ => "Warming up shaders",
        });
        job.lock().unwrap().log.command(label, &command, true);
        prepare_pipeline_cache(&command)?;
        let shader_totals = Arc::new(Mutex::new(None));
        let captured = shader_totals.clone();
        let pipeline_summary = Arc::new(Mutex::new(None));
        let pipeline_output = pipeline_summary.clone();
        let result = run_with_output(job, ctx, &mut command, None, true, |_| {}, move |line| {
            if separate_pipelines && line.contains(" pipelines known, ") && line.contains(" to make, ") {
                *pipeline_output.lock().unwrap() = Some(line.clone());
            }
            if let Some((count, rest)) = line.split_once(" shaders in the cache, ") {
                if let Some((failed, _)) = rest.split_once(" do not translate,") {
                    if let (Ok(count), Ok(failed)) = (count.trim().parse::<usize>(), failed.parse::<usize>()) {
                        *captured.lock().unwrap() = Some((count, failed));
                    }
                }
            }
            Some(line)
        });
        let stopped = job.lock().unwrap().stopped;
        if stopped {
            job.lock().unwrap().log.report(format!("{label} result: stopped by user."));
            return Err("stopped".into());
        }
        job.lock().unwrap().log.report(match &result {
            Ok(()) => format!("{label} result: completed successfully."),
            Err(error) => format!("{label} result: failed ({error})."),
        });
        result?;
        if let Some(summary) = pipeline_summary.lock().unwrap().as_deref() {
            job.lock().unwrap().log.report(format!("Pipeline inventory: {summary}"));
            if summary.starts_with("0 pipelines known,") {
                pipeline_status = "no recorded pipelines to warm".into();
            } else if summary.contains("; 0 to make,") {
                pipeline_status = "no pending pipelines".into();
            }
        }
        if let Some((count, failed)) = *shader_totals.lock().unwrap() {
            job.lock().unwrap().log.report(format!("Shader totals: {count} cached, {failed} could not translate."));
            if count == 0 { return Err("The shader command completed with zero shaders cached".into()); }
            status = if failed > 0 { format!("{count} shaders cached · {failed} could not translate") }
                else { format!("{count} shaders cached") };
        }
        if !separate_pipelines {
            if let Some((path, value)) = &stamp {
                if let Err(e) = std::fs::write(path, format!("{value}\n\n{status}")) {
                    job.lock().unwrap().log.report(format!("Could not remember shader warm-up: {e}"));
                }
            }
        }
    }
    if warming_pipelines { status.push_str(&format!(" · {pipeline_status}")); }
    let warnings = status.contains("could not translate");
    job.lock().unwrap().warm_status = Some(status.clone());
    Ok((status, warnings))
}

/// Starts the installed build of `p`, warming its shaders first when the player asked for that.
fn game_command(exe: &Path, p: &Project, l: &Launch, job: Option<&JobHandle>) -> Result<Command, String> {
    let root = project_script_root(p);
    if darner::supported(&root) { return darner::command(exe, &root, &p.repo, l); }
    let packaged_overlay = (p.archive_exe.is_some() || p.local_exe.is_some()) && victory_help(&Command::new(exe), "play")
        .is_some_and(|help| ["--series-s", "--dlss", "--set", "--no-framegen-ready", "--res"].iter().all(|flag| supports_flag(&help, flag)));
    if nvidia_rt::supported(&root) || nvidia_rt::has_overlay_player(&root) || packaged_overlay {
        let mut command = nvidia_rt::command(exe, &root, &p.repo, l)?;
        if let Some(cache) = &l.shader_cache {
            let args: Vec<_> = command.get_args().map(ToOwned::to_owned).collect();
            let end = args.iter().position(|arg| arg == "--").unwrap_or(args.len());
            let mut launch = child_command(&command);
            let mut value = std::ffi::OsString::from("VICTORY_CACHE_DIR=");
            value.push(cache);
            launch.stdin(std::process::Stdio::null()).args(&args[..end]).arg("--set").arg(value).args(&args[end..]);
            launch.env("VICTORY_CACHE_DIR", cache);
            command = launch;
        }
        return Ok(command);
    }
    let mut c = Command::new(exe);
    c.arg("run").arg(l.game_dir.join(EXE_NAME)).arg("--execute");
    let runner_args: Vec<_> = l.args.iter().take_while(|arg| arg.as_str() != "--").collect();
    let explicit_console = runner_args.iter().enumerate().find_map(|(index, arg)| {
        arg.strip_prefix("--console=").or_else(|| (*arg == "--console")
            .then(|| runner_args.get(index + 1).map_or("", |option| option.as_str())))
    });
    let foxhound = foxhound::supported(&root);
    if foxhound {
        foxhound::configure(&mut c, &root, l, explicit_console.map_or(l.foxhound.series_s(l.series_s), |mode| mode == "series-s"))?;
        if let Some(job) = job {
            let mut job = job.lock().unwrap();
            job.log.report("Author defaults: standalone Foxhound launch settings applied.");
            let changed = l.foxhound.changed();
            if !changed.is_empty() { job.log.report(format!("Foxhound overrides: {}.", changed.join(", "))); }
            if l.graphics_override { job.log.report("Foxhound: project Graphics overrides are active."); }
            if !l.program_args.is_empty() { job.log.report("Foxhound: custom launch arguments are active."); }
            if l.foxhound.diagnostics && exe.parent().and_then(Path::file_name) != Some(std::ffi::OsStr::new("diag")) {
                job.log.report("Foxhound: reinstall this project to build the selected diagnostics player.");
            }
            if matches!(l.foxhound.framegen.as_str(), "2" | "3" | "4") && !c.get_envs().any(|(key, value)| key == "VICTORY_FRAMEGEN" && value.is_some()) {
                job.log.report("Foxhound: DLSS frame generation requires DLSS and a valid NVIDIA Streamline folder.");
            }
            job.foxhound_priority = Some(l.foxhound.priority.clone());
        }
    }
    let hot = if hotscarlett::supported(&root) {
        let series_s = explicit_console.and_then(|arg| match arg {
            "series-s" => Some(true), "series-x" => Some(false), _ => None,
        }).or_else(|| l.graphics_override.then_some(l.series_s));
        let revision = installed_revision(&p.repo);
        let defaults = hotscarlett::launch_defaults(&root, revision.as_deref(), series_s, l.controller.mode == controller::Mode::Native)?;
        if let Some(job) = job {
            let mut job = job.lock().unwrap();
            job.log.report("Author defaults: HotScarlett launch settings applied.");
            if exe.parent().and_then(Path::file_name) != Some(std::ffi::OsStr::new(hotscarlett::BUILD_PROFILE)) && p.is_git() {
                job.log.report("Reinstall to build HotScarlett with the author’s diagfast and mimalloc options.");
            }
            if defaults.prepare == Some(true) {
                job.log.report("HotScarlett requested graphics preparation. PalmVI uses its configured warm-up without a separate game boot.");
            }
            for warning in &defaults.warnings { job.log.report(warning.clone()); }
        }
        Some(defaults)
    } else { None };
    if explicit_console.is_none() && (foxhound || l.scarlet_fps || l.series_s || l.output != OutputResolution::Default || vice_tay::supported(&root) || hot.is_some()) {
        let series_s = if foxhound { l.foxhound.series_s(l.series_s) } else { hot.as_ref().map_or(l.series_s, |defaults| defaults.series_s) };
        c.args(["--console", if series_s { "series-s" } else { "series-x" }]);
    }
    c.args(&l.args);
    victory_env(&mut c, p, l, hot.as_ref());
    if let Some(cache) = &l.shader_cache { c.env("VICTORY_CACHE_DIR", cache); }
    Ok(c)
}

fn play(job: &Arc<Mutex<Job>>, ctx: &egui::Context, p: &Project, l: &Launch, choice: &saves::LaunchSave) -> Result<(), String> {
    if p.runs_standalone() {
        let (exe, dir) = if let Some(exe) = p.archive_program() {
            let dir = exe.parent().ok_or("The archive executable has no parent folder.")?.to_owned();
            (exe, dir)
        } else {
            let exe = rust_install(&p.repo).and_then(|install| install.executable)
                .ok_or("This Rust workspace has no runnable binary.")?;
            (target_dir(&p.repo).join(exe), cargo_workspace(&repo_dir(&p.repo))?)
        };
        let mut command = Command::new(exe);
        command.current_dir(dir).args(&l.program_args);
        #[cfg(windows)]
        let pad = controller::virtual_pad::connect(&l.controller, &mut command, job)?;
        #[cfg(windows)]
        let _prompt_folder = if command.get_args().any(|arg| Path::new(arg)==l.game_dir.join(EXE_NAME)) {
            controller::prompts::for_session(&mut command, &l.game_dir, &l.controller, pad.as_ref(), job)
        } else { None };
        let mut j = job.lock().unwrap();
        j.log.report("VIctory shader warm-up skipped: this profile launches a standalone program.");
        j.log.command("Program launch", &command, false);
        drop(j);
        stage(job, ctx, "Playing");
        return run_game(job, ctx, &mut command, p, |pid| {
            if let Err(error) = build_activity::BuildActivity::record_run(&target_dir(&p.repo)) {
                job.lock().unwrap().log.push(format!("Could not record the launch: {error}"));
            }
            #[cfg(windows)]
            return pad.map(|pad|controller::virtual_pad::run(pad,pid,l.controller.clone(),job.clone()));
        });
    }
    let exe = project_exe(p)?;
    #[cfg(windows)]
    let baseline;
    #[cfg(windows)]
    let trial = job.lock().unwrap().input_trial.options;
    #[cfg(windows)]
    let l = if trial.camera && !trial.camera_actions && l.controller.uses_mapper()
        && (l.controller.mode != controller::Mode::Universal || !controller::runtime_input::supports_camera_probe(&exe)) {
        // For the native baseline, leave capture and pad visibility to the player.
        // Preserve switches the user or repository explicitly supplied.
        baseline = {
            let mut launch = l.clone();
            let generated = format!("{}\n", launch.controller.launch_switches());
            if let Some(extra) = launch.extra.strip_prefix(&generated) {
                launch.extra = extra.to_owned();
            }
            launch
        };
        &baseline
    } else { l };
    job.lock().unwrap().log.report(format!(
        "Warm-up before Play: {}. Pipeline warm-up requested: {}.",
        if l.warm_first { "on" } else { "off" },
        if l.warm_first && l.pipelines { "yes" } else { "no" },
    ));
    let mut c = game_command(&exe, p, l, Some(job))?;
    let is_darner = c.get_current_dir().is_some_and(darner::supported);
    if is_darner {
        c = darner::input(c, &l.controller, &darner::home(&p.repo))?;
        job.lock().unwrap().log.report(if l.controller.uses_mapper() {
            "Input: PalmVI on-foot bindings supplied to Darner. Darner handles native mouse and vehicle detection."
        } else {
            "Input: managed by Darner. Configure input in the game's F1 menu."
        });
    }
    c.env("PALMVI_F1_STYLE", if l.original_f1_menu { "original" } else { "palmvi" });
    let mut warm_base = (l.warm_first && !is_darner).then(|| child_command(&c));
    #[cfg(windows)]
    let pad = if is_darner { None } else { controller::virtual_pad::connect(&l.controller, &mut c, job)? };
    let root = workspace();
    let data_root = root.join("data");
    let project_data = data_root.join(slug(&p.repo));
    let settings_source = saves::settings_source(&data_root, &project_data, choice);
    let slot = l.controller.mode.pause_slot();
    let mut pause_session = None;
    let data = saves::prepare_with(&project_data, choice, |data| {
        if let Some(source) = &settings_source {
            if let saves::LaunchSave::Copy(path) = choice {
                let selected = path.parent().and_then(Path::parent)
                    .ok_or_else(|| std::io::Error::other("The selected save has no settings folder."))?;
                pause_preferences::copy_presets(selected, source, data)?;
                saves::remember_settings_source(data, source)?;
            }
            match pause_preferences::Session::prepare_copy(data, slot) {
                Ok(session) => pause_session = Some(session),
                Err(e) => job.lock().unwrap().log.report(format!("Could not load {} pause-menu settings for this save copy: {e}", slot.label())),
            }
            return Ok(());
        }
        if data == project_data && launch_folder(&c, "VICTORY_DATA_DIR").as_deref() != Some(data) {
            job.lock().unwrap().log.report("Game preferences use the project's external save storage.");
        } else {
            match pause_preferences::Session::prepare(&root, &project_data, data, slot) {
                Ok(session) => pause_session = Some(session),
                Err(e) => {
                    job.lock().unwrap().log.report(format!("Automatic {} pause-menu settings unavailable: {e}", slot.label()));
                }
            }
        }
        Ok(())
    }).map_err(|error| format!("Could not prepare saves: {error}"))?;
    if data != project_data {
        c.env("VICTORY_DATA_DIR", &data);
        if is_darner { darner::data(&mut c, &data); }
        if let Some(base) = &mut warm_base { base.env("VICTORY_DATA_DIR", &data); }
    }
    prepare_launch_folders(&c)?;
    if pause_session.is_some() {
        job.lock().unwrap().log.report(format!("Game pause-menu profile: {}", slot.label()));
    }
    if settings_source.is_some() {
        job.lock().unwrap().log.report("Using in-game preferences associated with the copied save.");
    }
    if let Some(base) = warm_base {
        if let Err(e) = warm(job, ctx, &base, l) {
            let mut job = job.lock().unwrap();
            if job.stopped { return Err("stopped".into()); }
            job.warm_status = Some("Warm-up failed · see log".into());
            job.log.report(format!("Warm-up failed: {e}. Continued to game launch."));
            job.log.push(format!("Warm-up failed: {e}. Starting the game anyway."));
        }
    } else if is_darner {
        job.lock().unwrap().log.report("Shader preparation: managed by Darner's native Play command.");
    } else {
        job.lock().unwrap().warm_status = Some("Warm-up off in Settings".into());
    }
    stage(job, ctx, "Playing");
    #[cfg(windows)]
    let _prompt_folder = if is_darner { None } else {
        controller::prompts::for_session(&mut c, &l.game_dir, &l.controller, pad.as_ref(), job)
    };
    let foxhound_display = foxhound::native_display(&c);
    let native_play = c.get_args().next().is_some_and(|arg| arg == "play");
    let fullscreen = !native_play && l.fullscreen && foxhound_display.is_none();
    {
        let mut job = job.lock().unwrap();
        job.log.command("Game launch", &c, true);
        if c.get_current_dir().is_some_and(vice_tay::supported) {
            job.log.report("Author defaults: Vice-Tay automatic hardware tuning applied.");
        }
        let args: Vec<_> = c.get_args().take_while(|arg| *arg != "--").collect();
        let console = args.iter().enumerate().find_map(|(index, arg)| {
            let arg = arg.to_str()?;
            arg.strip_prefix("--console=").or_else(|| {
                (arg == "--console").then(|| args.get(index + 1).and_then(|mode| mode.to_str()).unwrap_or("(missing value)"))
            })
        });
        job.log.report(format!("Configured graphics profile: {}", if l.series_s { "Series S" } else { "Series X" }));
        if is_darner {
            job.log.report("Native Darner play mode. Saved F1 settings apply at startup.");
        } else if args.first().is_some_and(|arg| *arg == "play") {
            job.log.report(format!("Native NVIDIA play mode ({}). Saved F1 choices can override console, resolution, DLSS and frame cap.",
                if !nvidia_rt::supported(&project_script_root(p)) { "upstream defaults" } else if l.nvidia_plain { "Plain" } else { "installed PLAY.cmd Fast settings" }));
            if let Some(path) = launch_folder(&c, f1_menu::settings::PROFILE_ENV) {
                job.log.report(format!("F1 settings file: {}", path.display()));
            }
        } else {
            job.log.report(format!("Console passed to VIctory: {}", console.unwrap_or("build default (no --console argument)")));
            job.log.report(format!("Configured render scale: {:.0}%", l.scale * 100.0));
        }
        job.log.report(format!("Configured output resolution: {}", l.output.label()));
        if let Some(display) = foxhound_display {
            job.log.report(format!("Foxhound display mode: {display}. Window mode is managed by Foxhound."));
        } else if native_play {
            job.log.report("Window mode is managed by the player's native Play command and saved F1 settings.");
        } else {
            job.log.report(format!("Borderless fullscreen: {}", if fullscreen { "on" } else { "off" }));
        }
        let save_choice = match choice {
            saves::LaunchSave::Continue => "Continue",
            saves::LaunchSave::Fresh => "Start fresh",
            saves::LaunchSave::Copy(_) => "Copy existing save or checkpoint",
        };
        job.log.report(format!("Save choice: {save_choice}"));
        if let saves::LaunchSave::Copy(source) = choice {
            job.log.report(format!("Save source: {source:?}"));
        }
    }
    let mut started = false;
    let result = run_game(job, ctx, &mut c, p, |pid| {
        started = true;
        let session = job.lock().unwrap().presence.take().map(|rpc| rpc.game_started(pid));
        if p.local_exe.is_none() {
            if let Err(error) = build_activity::BuildActivity::record_run(&target_dir(&p.repo)) {
                job.lock().unwrap().log.push(format!("Could not record the launch: {error}"));
            }
        }
        if fullscreen {
            fullscreen::keep_borderless(pid);
        }
        #[cfg(windows)]
        let input = pad.map(|pad| controller::virtual_pad::run(pad,pid,l.controller.clone(),job.clone()));
        #[cfg(not(windows))]
        let input = ();
        (session,input)
    });
    if let Some(session) = pause_session.filter(|_| started) {
        match session.finish() {
            Ok(true) => job.lock().unwrap().log.report(format!("Saved {} pause-menu settings for {}.", slot.label(),
                if settings_source.is_some() { "this save copy" } else { "this project" })),
            Ok(false) => {}
            Err(e) => job.lock().unwrap().log.report(format!("Could not save this project's {} pause-menu settings: {e}", slot.label())),
        }
    }
    result
}

/// Runs `c`, its output lines into the job's log.
fn run(job: &Arc<Mutex<Job>>, ctx: &egui::Context, c: &mut Command) -> Result<(), String> {
    run_with_output(job, ctx, c, None, false, |_| {}, Some)
}

fn run_game<T>(job: &JobHandle, ctx: &egui::Context, c: &mut Command, p: &Project, spawned: impl FnOnce(u32) -> T) -> Result<(), String> {
    run_with_output(job, ctx, c, Some(&p.repo), true, spawned, Some)
}

fn run_with_output<T>(
    job: &Arc<Mutex<Job>>,
    ctx: &egui::Context,
    c: &mut Command,
    playing_repo: Option<&str>,
    track_player: bool,
    spawned: impl FnOnce(u32) -> T,
    filter: impl Fn(String) -> Option<String> + Send + Sync + 'static,
) -> Result<(), String> {
    let status = run_process(job, ctx, c, playing_repo, track_player, spawned, filter)?;
    status.success().then_some(()).ok_or_else(|| format!("{:?} ended with {status}", c.get_program()))
}

fn run_process<T>(
    job: &JobHandle,
    ctx: &egui::Context,
    c: &mut Command,
    playing_repo: Option<&str>,
    _track_player: bool,
    spawned: impl FnOnce(u32) -> T,
    filter: impl Fn(String) -> Option<String> + Send + Sync + 'static,
) -> Result<std::process::ExitStatus, String> {
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    hide_window(c);
    #[cfg(windows)]
    let vehicle_trial = playing_repo.and_then(|_| input_tests::prepare_vehicle(job, c));
    let mut child = c.spawn().map_err(|e| format!("could not start {:?}: {e}", c.get_program()))?;
    #[cfg(windows)]
    if _track_player {
        let mut state = job.lock().unwrap();
        match player_process::PlayerProcess::track(&child) {
            Ok(process) => {
                state.player_processes.retain(player_process::PlayerProcess::is_running);
                state.player_processes.push(process);
            }
            Err(error) => state.log.report(format!("Could not track the player process for Stop: {error}")),
        }
        ctx.request_repaint();
    }
    #[cfg(windows)]
    if playing_repo.is_some() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Threading::{SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS};
        let priority = job.lock().unwrap().foxhound_priority.as_deref().and_then(|value| match value {
            "above" => Some(ABOVE_NORMAL_PRIORITY_CLASS),
            "high" => Some(HIGH_PRIORITY_CLASS),
            _ => None,
        });
        if let Some(priority) = priority {
            if unsafe { SetPriorityClass(child.as_raw_handle(), priority) } == 0 {
                job.lock().unwrap().log.report(format!("Could not set Foxhound process priority: {}.", std::io::Error::last_os_error()));
            }
        }
    }
    let session = playing_repo.and_then(|repo| {
        let job = job.lock().unwrap();
        job.play_stats.as_ref().map(|history| Arc::new(history.start_with_cutoff(project_key(repo), job.draw_cutoff)))
    });
    let process_lifetime = spawned(child.id());
    #[cfg(windows)]
    let input_trial = playing_repo.and_then(|_| input_tests::begin(job, child.id(), vehicle_trial));
    #[cfg(windows)]
    let caption = session.as_ref().map(|s| window_metrics::watch(child.id(), s.clone()));
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let filter = Arc::new(filter);
    let repaint = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let started = std::time::Instant::now();
    let repaint_for_output = move |ctx: &egui::Context| {
        use std::sync::atomic::Ordering::Relaxed;
        let interval = started.elapsed().as_millis() as u64 / 100 + 1;
        if repaint.fetch_max(interval, Relaxed) < interval {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    };
    let pipe = |r: Box<dyn std::io::Read + Send>, filter_stdout: bool| {
        let (job, ctx) = (job.clone(), ctx.clone());
        let filter = filter.clone();
        let session = session.clone();
        let repaint_for_output = repaint_for_output.clone();
        std::thread::spawn(move || {
            for mut bytes in BufReader::new(r).split(b'\n').map_while(Result::ok) {
                if bytes.last() == Some(&b'\r') { bytes.pop(); }
                let line = String::from_utf8(bytes)
                    .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned());
                let Some(line) = (if filter_stdout { filter(line) } else { Some(line) }) else { continue };
                if let Some(session) = &session {
                    session.observe(&line);
                }
                let mut j = job.lock().unwrap();
                #[cfg(windows)]
                let line = input_tests::timestamp_vehicle_event(&mut j.input_trial, &line).unwrap_or(line);
                j.log.push(line);
                drop(j);
                repaint_for_output(&ctx);
            }
        })
    };
    let a = out.map(|o| pipe(Box::new(o), true));
    let b = err.map(|e| pipe(Box::new(e), false));
    let status = child.wait().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let result = if playing_repo.is_some() && c.get_args().next() == Some(std::ffi::OsStr::new("play"))
        && c.get_envs().any(|(name, _)| name == "PALMVI_F1_STYLE") && status.success()
    {
        nvidia_restart::follow(&child, c, status, |event| {
            match event {
                nvidia_restart::Event::Waiting => {
                    job.lock().unwrap().log.report("Waiting for the NVIDIA player's restart.");
                    ctx.request_repaint();
                }
                nvidia_restart::Event::Started(pid) => {
                    job.lock().unwrap().log.report(format!("NVIDIA player restarted (PID {pid}). Continuing the same play session."));
                    ctx.request_repaint();
                }
                nvidia_restart::Event::Line(line) => {
                    if let Some(session) = &session { session.observe(&line); }
                    let mut state = job.lock().unwrap();
                    let line = input_tests::timestamp_vehicle_event(&mut state.input_trial, &line).unwrap_or(line);
                    state.log.push(line);
                    drop(state);
                    repaint_for_output(ctx);
                }
            }
        }).map_err(|error| format!("Following the NVIDIA player restart: {error}"))
    } else { Ok(status) };
    #[cfg(not(windows))]
    let result = Ok(status);
    #[cfg(windows)]
    drop(caption);
    drop(process_lifetime);
    for t in [a, b].into_iter().flatten() {
        let _ = t.join();
    }
    #[cfg(windows)]
    drop(input_trial);
    if let Some(session) = session {
        session.stop_clock();
        job.lock().unwrap().log.report(session.summary());
    }
    result
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.saved);
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.updater.poll();
        let mut discarded_archives = Vec::new();
        for (key, handle) in &self.project_jobs.0 {
            let (imported, removed, updated) = {
                let mut job = handle.lock().unwrap();
                if job.import_error.is_some() {
                    let mut workspace_job = self.job.lock().unwrap();
                    if workspace_job.import_error.is_none() {
                        workspace_job.import_error = job.import_error.take();
                        discarded_archives.push(key.clone());
                    }
                }
                (job.imported_project.take(), job.removed_archive.take(), job.updated_project.take())
            };
            if let Some(project) = updated {
                self.saved.queue_project_setup(&project);
            }
            if let Some(project) = imported {
                if self.import_focus.as_ref().is_some_and(|(repo, _, _)| repo == &project.repo) {
                    if self.import_focus.take().is_some_and(|(_, selected, view)| selected == self.saved.selected && view == self.view) {
                        self.saved.selected = Some(project.repo.clone());
                        self.view = View::Projects;
                    }
                }
                self.saved.custom.insert(0, project);
            }
            if let Some(repo) = removed {
                discarded_archives.push(key.clone());
                self.saved.custom.retain(|project| project.repo != repo);
                self.saved.pinned.retain(|r|r!=&repo);
                if self.saved.selected.as_deref() == Some(&repo) { self.saved.selected = None;if self.view==View::Projects{self.view=View::Library;} }
            }
        }
        for key in discarded_archives { self.project_jobs.0.remove(&key); }
        if !self.title_bar_done {
            self.title_bar_done = fullscreen::dark_title_bar(std::process::id(), theme::bg(), theme::white());
        }
        // A size remembered from a minimized window can come back tiny: then the normal size.
        if !self.size_checked {
            let (rect, minimized) = ctx.input(|i| (i.viewport().inner_rect, i.viewport().minimized));
            if let Some(r) = rect {
                if minimized != Some(true) && (r.width() < 960.0 || r.height() < 620.0) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1280.0, 800.0)));
                }
                self.size_checked = true;
            }
        }
        self.draw(ctx);
        self.presence.configure(&self.saved.discord);
        if self.updater.restart_requested && !self.any_job_running() {
            if let updater::State::Downloaded(update) = &self.updater.state {
                self.updater.restart_requested = false;
                if let Some(storage) = frame.storage_mut() {
                    eframe::set_value(storage, eframe::APP_KEY, &self.saved);
                    storage.flush();
                }
                match updater::restart_with(update) {
                    Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(error) => self.updater.restart_error = Some(error),
                }
            }
        } else if matches!(self.updater.state, updater::State::Downloaded(_)) {
            self.updater.restart_requested = false;
        }
    }
}

impl App {
    /// Installs what is missing with winget, then looks again.
    fn start_tools(&mut self, ctx: &egui::Context) {
        if self.project_jobs.running() { return; }
        let job = self.job.clone();
        {
            let mut j = job.lock().unwrap();
            if j.running {
                return;
            }
            *j = Job { running: true, stage: "Installing tools (Windows will ask for permission)".into(), ..Default::default() };
        }
        self.show_log = true;
        self.log_export_status = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let have = tools::detect();
            let result = (|| -> Result<(), String> {
                if have.ready() {
                    return Ok(());
                }
                if !tools::has_winget() {
                    return Err("winget (the Windows package manager) is not on this PC. Install them by hand: git-scm.com, rustup.rs and the Visual Studio Build Tools (Desktop development with C++).".into());
                }
                for (what, args) in tools::install_steps(&have) {
                    stage(&job, &ctx, &format!("Installing {what} (this can take a while)"));
                    let mut c = Command::new("winget");
                    c.args(&args);
                    let status = run_process(&job, &ctx, &mut c, None, false, |_| {}, Some)
                        .map_err(|error| format!("{what}: {error}"))?;
                    if tools::winget_already_installed(status.code()) {
                        job.lock().unwrap().log.push(format!("{what} is already installed according to winget. Checking whether it is usable."));
                    } else if !status.success() {
                        return Err(format!("{what}: winget ended with {status}"));
                    }
                }
                if have.cargo.is_none() && tools::detect().cargo.is_none() {
                    if let Some(rustup) = tools::rustup() {
                        stage(&job, &ctx, "Setting up the stable Rust toolchain");
                        run(&job, &ctx, Command::new(rustup).args(["default", "stable"]))
                            .map_err(|error| format!("Rust: {error}"))?;
                    }
                }
                Ok(())
            })();
            let now = tools::detect();
            let mut j = job.lock().unwrap();
            j.running = false;
            match result {
                Ok(()) if now.ready() => j.stage = "Tools installed: ready to install projects".into(),
                Ok(()) => {
                    j.failed = true;
                    j.stage = format!("Still missing: {}. A restart of Windows can help.", now.missing().join(", "));
                }
                Err(e) => {
                    j.failed = true;
                    j.stage = "Tools not installed (see the log)".into();
                    j.log.push(format!("ERROR: {e}"));
                }
            }
            j.log.save_session("Workspace","Build tools");
            ctx.request_repaint();
        });
    }

    /// A new install folder: asks first if projects are installed in the old one.
    fn choose_install_dir(&mut self, new: PathBuf) {
        if self.any_job_running() { return; }
        let old = workspace();
        if new == old {
            return;
        }
        if has_projects(&old) {
            self.pending_move = Some((old, new));
        } else {
            self.apply_install_dir(&new);
        }
    }

    fn apply_install_dir(&mut self, new: &Path) {
        if self.any_job_running() { return; }
        self.saved.install_dir = if new == default_workspace() { String::new() } else { new.display().to_string() };
        set_install_dir(&self.saved.install_dir);
        // What is installed where is looked at again.
        self.repos.lock().unwrap().clear();
        self.project_jobs.0.clear();
        self.last_auto_check = -1.0;
    }

    /// Moves every installed project from `old` to `new`, then uses `new`.
    fn start_move(&mut self, ctx: &egui::Context, old: PathBuf, new: PathBuf) {
        if self.project_jobs.running() { return; }
        let job = self.job.clone();
        {
            let mut j = job.lock().unwrap();
            if j.running {
                return;
            }
            *j = Job { running: true, stage: "Moving installed projects".into(), ..Default::default() };
        }
        let (ctx, repos) = (ctx.clone(), self.repos.clone());
        std::thread::spawn(move || {
            let log = |line: String| {
                job.lock().unwrap().log.push(line);
                ctx.request_repaint();
            };
            let mut result = Ok(());
            for part in PROJECT_PARTS {
                log(format!("moving {}", old.join(part).display()));
                if let Err(e) = move_dir(&old.join(part), &new.join(part), &log) {
                    result = Err(format!("could not move {}: {e}", old.join(part).display()));
                    break;
                }
            }
            let mut j = job.lock().unwrap();
            j.running = false;
            match result {
                Ok(()) => j.stage = "Moved: projects are in the new folder".into(),
                Err(e) => {
                    j.failed = true;
                    j.stage = "Failed".into();
                    j.log.push(format!("ERROR: {e}"));
                }
            }
            j.log.save_session("Workspace","Move projects");
            repos.lock().unwrap().clear();
            ctx.request_repaint();
        });
    }

    /// At start and every 15 minutes: every installed project is checked for
    /// a newer version online (no download; `git ls-remote`).
    fn auto_check(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let listed = self.projects.lock().unwrap().is_some();
        let due = if self.last_auto_check < 0.0 { listed || now > 10.0 } else { now - self.last_auto_check > AUTO_CHECK_SECS };
        if !due {
            ctx.request_repaint_after(std::time::Duration::from_secs(30));
            return;
        }
        if self.project_jobs.0.values().any(|job| {
            let job = job.lock().unwrap();
            job.running && job.play_stats.is_some()
        }) {
            ctx.request_repaint_after(std::time::Duration::from_secs(30));
            return;
        }
        self.last_auto_check = now;
        for p in self.all_projects() {
            if !p.is_git() || project_installed(&p.repo) {
                if !p.custom&&!self.saved.known_projects.iter().any(|q|q.repo==p.repo){self.saved.known_projects.push(p.clone());}
                if p.is_git(){self.repos.lock().unwrap().entry(p.repo.clone()).or_insert_with(||RepoState{installed:true,activity:build_activity::BuildActivity::read(&target_dir(&p.repo)),..Default::default()});}
                self.check_repo(ctx, &p, false);
            }
        }
    }
}
