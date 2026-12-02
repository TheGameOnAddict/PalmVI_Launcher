use super::*;
use crate::{RepoState, Saved};
use egui::{Event, PointerButton, Pos2, RawInput};
use std::collections::BTreeMap;

// Exercise the production widgets with pointer events. No game process or network job is started.
struct Harness {
    app: App,
    ctx: egui::Context,
    time: f64,
    labels: BTreeMap<String, Vec<Pos2>>,
    size: egui::Vec2,
    copied: String,
    opened: Option<String>,
}
impl Harness {
    fn new() -> Self {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::apply(&ctx);
        let project = Project {
            name: "Ocean Drive".into(),
            repo: "example/ocean".into(),
            custom: true,
            branch: None,
            gpu: vec![],
            fps: None,
            render: None,
            verified: false,
            summary: String::new(),
            local_exe: None,
            archive_exe: None,
        };
        let legacy = serde_json::json!({"custom":[project],"game_dir":"X:/Retail","defaults_set":true,"series_s":true,
            "render_scale":0.75,"warm_before_play":true,"launch_args":"--old","project_launch":{"example/ocean":{"notes":"Existing notes"}}});
        let saved: Saved = serde_json::from_value(legacy).unwrap();
        let mut app = App::from_saved(saved, slides::Slides::default());
        app.files = vec![("fixture", true)];
        app.repos.lock().unwrap().insert(
            "example/ocean".into(),
            RepoState {
                installed: true,
                ..Default::default()
            },
        );
        *app.projects.lock().unwrap() = Some(Ok(vec![]));
        Self {
            app,
            ctx,
            time: 1.0,
            labels: BTreeMap::new(),
            size: vec2(1440.0, 900.0),
            copied: String::new(),
            opened: None,
        }
    }
    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.2;
        let input = RawInput {
            time: Some(self.time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let output = self.ctx.run(input, |ctx| {
            self.app.draw_workspace(ctx);
            self.app.dialogs(ctx);
        });
        self.labels.clear();
        if !output.platform_output.copied_text.is_empty() {
            self.copied = output.platform_output.copied_text;
        }
        if let Some(link) = output.platform_output.open_url {
            self.opened = Some(link.url);
        }
        for item in output.shapes {
            if let egui::Shape::Text(text) = item.shape {
                let center = text.pos + text.galley.size() * 0.5;
                if item.clip_rect.contains(center) {
                    self.labels
                        .entry(text.galley.text().to_string())
                        .or_default()
                        .push(center);
                }
            }
        }
    }
    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }
    fn at(&self, label: &str) -> Pos2 {
        *self
            .labels
            .get(label)
            .unwrap_or_else(|| panic!("Missing {label:?}: {:?}", self.labels.keys()))
            .last()
            .unwrap()
    }
    fn click_at(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }]);
        }
        self.settle();
    }
    fn click(&mut self, label: &str) {
        let pos = self.at(label);
        self.click_at(pos);
    }
    fn click_library_trash(&mut self, repo: &str) {
        let response = self.ctx.read_response(egui::Id::new(("remove-library-row", repo))).unwrap();
        self.click_at(response.rect.center());
    }
}
#[cfg(windows)]
#[test]
fn input_diagnostics_can_be_armed_and_canceled_for_one_project() {
    let mut h = Harness::new();
    let repo = "example/ocean";
    h.settle();
    h.click("Ocean Drive");
    h.click("Project settings");
    h.click("CONTROLS");
    assert!(!h.labels.contains_key("Isolate mouse look"));
    h.click("Input diagnostics");
    assert_eq!(h.app.input_test_options(repo), Default::default());
    h.click("Detect vehicle and seat");
    h.click("Save HUD reference images");
    assert!(h.labels.contains_key("Input diagnostics · Enabled"));
    let selected = h.app.input_test_options(repo);
    assert!(selected.seat && selected.capture_hud);
    let restored: Saved = serde_json::from_value(serde_json::to_value(&h.app.saved).unwrap()).unwrap();
    let options = &mut h.app.saved.project_launch.get_mut(repo).unwrap().input_options;
    assert_eq!(options.for_play(), selected);
    let subsequent = options.for_play();
    assert_eq!(subsequent, crate::input_tests::Options { capture_hud: false, ..selected });
    assert_eq!(restored.project_launch[repo].input_options, subsequent);
    assert_eq!(h.app.input_test_options("example/other"), Default::default());
    assert_eq!(h.app.input_test_active(repo), (false, false));
    assert!(!h.labels.contains_key("Failed entry"));
    h.click("Detect vehicle and seat");
    assert_eq!(h.app.input_test_options(repo), Default::default());
}

/// Runs inside the isolated local-Git integration fixture.
pub(crate) fn click_library_build(project: &Project, action: &str) {
    let mut h = Harness::new();
    h.app.saved.custom = vec![project.clone()];
    h.app.tools = Some(tools::detect());
    let state = crate::repo_state(project);
    h.app
        .repos
        .lock()
        .unwrap()
        .insert(project.repo.clone(), state);
    h.settle();
    if action == "Update" {
        h.click(&project.name);
        h.click("Installation");
        assert!(h.at("Update now").y < h.at("Installation").y);
        h.click("Library");
    }
    h.click(action);
    assert!(h.app.view == View::Library);
    let job = h.app.project_jobs.get(&project.repo).unwrap().clone();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
    while job.lock().unwrap().running {
        assert!(
            std::time::Instant::now() < deadline,
            "Timed out building the fixture"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        !job.lock().unwrap().failed,
        "{}",
        job.lock().unwrap().log.preview()
    );
    h.settle();
    assert!(!h.labels.contains_key(action));
}

#[test]
fn queued_setup_keeps_choices_separate_and_cancel_preserves_profile() {
    let mut h = Harness::new();
    let root = std::env::temp_dir().join(format!("palmvi-setup-ui-{}",std::process::id()));
    std::fs::create_dir_all(root.join("apps/victory/src")).unwrap();
    for f in ["Get-NVIDIA-DLSS.cmd","PLAY.cmd","apps/victory/src/play.rs"] {
        std::fs::write(root.join(f), []).unwrap();
    }
    let mut p=h.app.saved.custom[0].clone();
    p.local_exe=Some(root.join("victory.exe").display().to_string());
    let second=Project {repo:"example/second".into(),name:"Second fixture".into(),..p.clone()};
    h.app.saved.custom=vec![p.clone(),second.clone()];
    for project in [&p,&second] {h.app.saved.queue_project_setup(project);}
    h.settle();
    let first=h.app.native_setup.as_ref().unwrap().project.repo.clone();
    h.click("Recommended optimizations");
    h.click("Baseline");
    assert!(h.app.native_setup.as_ref().unwrap().draft.nvidia_plain);
    h.click("Save choices");
    assert!(h.app.saved.project_launch[&first].nvidia_plain);
    let next=h.app.native_setup.as_ref().unwrap().project.repo.clone();
    assert_ne!(first,next);
    h.app.native_setup.as_mut().unwrap().draft.nvidia_plain=true;
    h.click("Decide later");
    assert!(!h.app.saved.project_launch[&next].nvidia_plain);
    assert!(h.app.native_setup.is_none());
    assert!(h.app.saved.project_launch.values().all(|l|!l.pending_setup));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn uninstalled_repo_can_be_removed_from_library_or_profile_without_losing_settings() {
    for from_profile in [false, true] {
        let mut h = Harness::new();
        let repo = "example/ocean";
        let mut project = h.app.saved.custom[0].clone();
        h.app.repos.lock().unwrap().get_mut(repo).unwrap().installed = false;
        if from_profile {
            project.custom = false;
            *h.app.projects.lock().unwrap() = Some(Ok(vec![project.clone()]));
            h.app.saved.custom.clear();
        }
        h.app.saved.pinned = vec![repo.into()];
        h.app.saved.known_projects = vec![project];
        h.settle();
        if from_profile {
            h.click("Ocean Drive");
        }
        let request = |h: &mut Harness| {
            if from_profile {
                h.click("Remove repo");
            } else {
                h.click_library_trash(repo);
            }
        };
        request(&mut h);
        assert!(h.labels.keys().any(|label| label.contains("Remove Ocean Drive from your library?")));
        h.click("Cancel");
        assert_eq!(h.app.library_projects().len(), 1);
        request(&mut h);
        h.click("Remove repo");
        assert!(h.app.library_projects().is_empty());
        assert!(h.app.saved.known_projects.is_empty());
        assert!(h.app.saved.pinned.is_empty());
        assert!(h.app.view == View::Library);
        assert_eq!(h.app.saved.project_launch[repo].notes, "Existing notes");
        if from_profile { assert!(h.app.all_projects().iter().any(|p| p.repo == repo)); }
    }
}

#[test]
fn installed_runtime_header_offers_shader_warmup_without_repo_removal() {
    let mut h = Harness::new();
    h.settle();
    assert!(h.ctx.read_response(egui::Id::new(("remove-library-row", "example/ocean"))).is_none());
    h.click("Ocean Drive");
    assert!(h.labels.contains_key("Warm shaders"));
    assert!(!h.labels.contains_key("Remove repo"));
    h.app.saved.custom[0].archive_exe = Some("utility.exe".into());
    h.settle();
    assert!(!h.labels.contains_key("Warm shaders"));
}

#[test]
fn removing_an_installed_project_from_the_list_requires_confirmation() {
    let mut h = Harness::new();
    h.size.y = 1600.0;
    h.settle();
    h.click("Ocean Drive");
    h.click("Installation");
    h.click("Remove from list");
    assert!(h.labels.keys().any(|label| label.contains("Remove Ocean Drive from your library?")));
    assert_eq!(h.app.saved.custom.len(), 1);
    h.click("Cancel");
    assert_eq!(h.app.saved.custom.len(), 1);
    h.click("Remove from list");
    h.click("Remove repo");
    assert!(h.app.saved.custom.is_empty());
    assert!(h.app.saved.project_launch.contains_key("example/ocean"));
}

#[test]
fn installing_a_repo_closes_its_open_library_removal_dialog() {
    let mut h = Harness::new();
    h.app.repos.lock().unwrap().get_mut("example/ocean").unwrap().installed = false;
    h.settle();
    h.click_library_trash("example/ocean");
    assert!(h.app.studio.confirm_remove_repo.is_some());
    let _job = h.app.project_jobs.start("example/ocean", true, "Installing").unwrap();
    h.settle();
    assert!(h.app.studio.confirm_remove_repo.is_none());
    assert_eq!(h.app.library_projects().len(), 1);
}

#[test]
fn missing_zip_and_local_entries_can_be_removed_from_the_library() {
    let root = tempfile::tempdir().unwrap();
    for is_zip in [true, false] {
        let mut h = Harness::new();
        let project = &mut h.app.saved.custom[0];
        if is_zip {
            project.archive_exe = Some("missing-test/player.exe".into());
        } else {
            project.local_exe = Some(root.path().join("missing-player.exe").display().to_string());
        }
        h.app.repos.lock().unwrap().get_mut("example/ocean").unwrap().installed = false;
        h.settle();
        assert!(!h.labels.contains_key("Install"));
        h.click_library_trash("example/ocean");
        h.click("Remove repo");
        assert!(h.app.saved.custom.is_empty());
    }
}

#[test]
fn library_profile_quick_choices_and_legacy_settings_round_trip() {
    let mut h = Harness::new();
    h.settle();
    h.click("☆");
    assert_eq!(h.app.saved.pinned, ["example/ocean"]);
    h.click("Ocean Drive");
    assert!(h.app.view == View::Projects);
    let repo = "example/ocean";
    let url = h.app.selected_project().unwrap().web_url();
    let copy = if theme::has_icons() {
        h.at(&glyph::COPY.to_string())
    } else {
        h.at("Copy repo link")
    };
    let link = pos2(
        copy.x - if theme::has_icons() { 38.0 } else { 83.0 },
        copy.y,
    );
    assert!(!h.labels.contains_key(&url));
    h.frame(vec![Event::PointerMoved(link)]);
    h.settle();
    assert!(h.labels.contains_key(&url));
    let fps_label = h.at("AVERAGE FPS");
    assert!(fps_label.x < h.at(&url).x && h.at(&url).x < copy.x);
    assert!(h.at("Ocean Drive").y < copy.y);
    h.click_at(link);
    assert_eq!(h.opened.as_deref(), Some(url.as_str()));
    h.click_at(copy);
    assert_eq!(h.copied, url);
    assert!(!h.labels.contains_key(&url));
    // The arrow edits in place. The body goes to the dedicated pane.
    let graphics = h.at("Graphics  ›");
    let preset = h.at("Next launch  ›");
    let arrow = pos2(preset.x - 89.0, graphics.y);
    h.click_at(arrow);
    h.click("Fast");
    assert_eq!(h.app.saved.graphics_for(repo).render_scale, 0.5);
    assert!(h.labels.contains_key("Open save picker"));
    h.click("Graphics  ›");
    assert!(h.labels.contains_key("Output resolution"));
    h.click("Use global settings");
    assert_eq!(h.app.saved.graphics_for(repo).render_scale, 0.75);
    h.click("Overview");
    h.click("Profile notes");
    assert_eq!(h.app.saved.project_launch[repo].notes, "Existing notes");
    h.click("Overview");
    h.click("Open save picker");
    assert!(h.app.save_picker.as_ref().unwrap().settings_only);
    h.click("Use this save");
    assert!(h.app.save_picker.is_none() && !h.app.project_jobs.running());
    h.click("Play project");
    assert!(h.app.save_picker.as_ref().is_some_and(|p| !p.settings_only));
    h.click("Cancel");
    let saved: Saved = serde_json::from_value(serde_json::to_value(&h.app.saved).unwrap()).unwrap();
    assert_eq!(saved.game_dir, "X:/Retail");
    assert_eq!(saved.launch_args, "--old");
    assert!(saved.warm_before_play && saved.save_choices.contains_key(repo));
    assert_eq!(saved.pinned, ["example/ocean"]);
}

#[test]
fn save_edit_and_restore_a_named_setup_from_the_launch_page() {
    let mut h = Harness::new();
    let key = "example/ocean";
    h.settle();
    h.click("Ocean Drive");
    h.click("Project settings");
    h.click("LAUNCH SETTINGS");
    h.click("Name your preset");
    h.frame(vec![Event::Text("Weekend setup".into())]);
    h.settle();
    h.click("Save profile as preset");
    assert_eq!(h.app.saved.project_launch[key].selected_preset, None);
    h.click("Weekend setup");
    assert!(h.labels.contains_key("--old"));
    assert_eq!(h.app.saved.project_launch[key].selected_preset, None);
    h.click("Use for this project");
    assert_eq!(h.app.saved.project_launch[key].selected_preset.as_deref(), Some("Weekend setup"));
    h.app.saved.project_launch.get_mut(key).unwrap().args = Some("--edited".into());
    h.settle();
    assert!(h.labels.contains_key("Weekend setup · edited"));
    h.click("Use for this project");
    assert_eq!(h.app.saved.project_launch[key].args.as_deref(), Some("--old"));
    assert_eq!(h.app.saved.launch_presets.len(), 1);
    assert!(!h.labels.contains_key("Weekend setup · edited"));
}

#[test]
fn profile_launch_cards_stack_when_narrow_and_manage_opens_the_presets_tab() {
    let mut h = Harness::new();
    h.settle();
    h.click("Ocean Drive");
    h.click("Project settings");
    h.click("LAUNCH SETTINGS");
    assert!((h.at("Project sources").y - h.at("My presets").y).abs() < 5.0);
    h.size = vec2(960.0, 820.0);
    h.settle();
    assert!(h.at("My presets").y > h.at("Project sources").y + 35.0);
    h.click("Manage");
    assert!(h.app.view == View::Presets);
    h.click("ACTIVITY");
    assert!(h.app.view == View::Activity);
    h.click("PRESETS");
    assert!(h.labels.contains_key("New preset"));
}

#[test]
fn detected_script_can_be_copied_without_applying_or_losing_its_project_link() {
    let mut h = Harness::new();
    let dir = std::env::temp_dir().join(format!("palmvi-profile-scripts-{}",std::process::id()));
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(dir.join("scripts/play-ocean.ps1"), "$set = @{\nVICTORY_LOG = 'trace'\n}").unwrap();
    h.app.saved.custom[0].local_exe = Some(dir.join("victory.exe").display().to_string());
    h.settle();
    h.click("Ocean Drive");
    h.click("Project settings");
    h.click("LAUNCH SETTINGS");
    h.click("Save a copy");
    let key = "example/ocean";
    assert!(h.app.saved.project_launch[key].switches.is_none());
    assert!(h.app.saved.launch_presets[0].repo_script.is_none());
    h.click("Use script settings");
    assert_eq!(h.app.saved.project_launch[key].switches.as_deref(), Some("VICTORY_LOG=trace"));
    let active = h.app.saved.project_launch[key].selected_preset.clone();
    h.click("Name your preset");
    h.frame(vec![Event::Text("My script setup".into())]);
    h.settle();
    h.click("Save profile as preset");
    assert_eq!(active, h.app.saved.project_launch[key].selected_preset);
    assert_eq!(h.app.saved.launch_presets.iter().filter(|p|p.repo_script.is_none()).count(),2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn manager_creates_multiple_presets_without_a_project_and_edits_independently() {
    let mut h = Harness::new();
    h.settle();
    h.click("Activity");
    h.click("PRESETS");
    for name in ["Morning", "Evening"] {
        h.click("New preset");
        h.click("Name your preset");
        h.frame(vec![Event::Text(name.into())]);
        h.settle();
        h.click("Save preset");
    }
    assert_eq!(h.app.saved.launch_presets.len(), 2);
    assert!(h.app.saved.project_launch.values().all(|p|p.selected_preset.is_none()));
    h.click("Evening");
    assert!(h.labels.contains_key("Edit"));
    h.click("Evening");
    assert!(!h.labels.contains_key("Edit"));
    h.click("Evening");
    h.click("Edit");
    h.click("Enter launch arguments");
    h.frame(vec![Event::Text("--example".into())]);
    h.settle();
    h.click("Save preset");
    assert_eq!(h.app.saved.launch_presets[1].args, "--example");
    assert_eq!(h.app.saved.launch_presets[0].args, "");
    h.click("Library");
    h.click("Ocean Drive");
    h.click("Project settings");
    h.click("LAUNCH SETTINGS");
    h.click("Evening");
    // The expanded preset's actions can sit below the profile viewport.
    if !h.labels.contains_key("Use for this project") {
        h.frame(vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -220.0),
            modifiers: Default::default(),
        }]);
        h.settle();
    }
    h.click("Use for this project");
    assert_eq!(h.app.saved.project_launch["example/ocean"].args.as_deref(), Some("--example"));
}

#[test]
fn project_cutoff_follows_global_until_overridden_and_reuses_saved_samples() {
    let mut saved: crate::Saved = serde_json::from_str("{}").unwrap();
    assert_eq!(saved.global_draw_cutoff(), 180);
    for key in ["example/a", "example/b"] {
        let run = saved.play_stats.start_with_cutoff(key.into(), saved.draw_cutoff_for_key(key));
        for (draws, fps) in [(100, 90), (180, 70), (181, 30)] {
            run.observe(&format!("victory_gpu::host: {fps} fps, 20 ms/frame, {draws} draws/frame"));
        }
        assert!(run.summary().contains("30.0 base FPS above 180 draws/frame"));
    }
    saved.project_launch.entry("example/b".into()).or_default().draw_cutoff = Some(100);
    saved.draw_cutoff = Some(200);
    let mut restored: crate::Saved = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
    let averages = measured_averages(&restored);
    assert!(!averages.contains_key("example/a"));
    assert_eq!(averages["example/b"], 50.0);
    restored.project_launch.get_mut("example/b").unwrap().draw_cutoff = None;
    assert!(measured_averages(&restored).is_empty());
    restored.draw_cutoff = None;
    assert_eq!(measured_averages(&restored)["example/b"], 30.0);
}

#[test]
fn dragging_sidebar_pins_reorders_and_persists_without_opening_the_profile() {
    let mut h = Harness::new();
    let mut second = h.app.saved.custom[0].clone();
    second.repo = "example/second".into();
    second.name = "Second project".into();
    h.app.saved.custom.push(second);
    h.app.saved.pinned = vec!["example/ocean".into(), "example/second".into()];
    h.settle();
    let rail_pos = |h: &Harness, name: &str| {
        *h.labels[name].iter().min_by(|a, b| a.x.total_cmp(&b.x)).unwrap()
    };
    let drag = |h: &mut Harness, from: Pos2, to: Pos2| {
        h.frame(vec![Event::PointerMoved(from)]);
        h.frame(vec![Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
        h.frame(vec![Event::PointerMoved(from + vec2(0.0, 9.0))]);
        h.frame(vec![Event::PointerMoved(to)]);
        h.frame(vec![Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
        h.settle();
    };
    let ocean = rail_pos(&h, "Ocean Drive");
    let second = rail_pos(&h, "Second project");
    drag(&mut h, ocean, second + vec2(0.0, 18.0));
    assert!(h.app.view == View::Library);
    let restored: Saved = serde_json::from_str(&serde_json::to_string(&h.app.saved).unwrap()).unwrap();
    assert_eq!(restored.pinned, ["example/second", "example/ocean"]);
    let ocean = rail_pos(&h, "Ocean Drive");
    let second = rail_pos(&h, "Second project");
    assert!(second.y < ocean.y);
    drag(&mut h, ocean, second);
    assert_eq!(h.app.saved.pinned, ["example/ocean", "example/second"]);
    let ocean = rail_pos(&h, "Ocean Drive");
    h.click_at(ocean);
    assert!(h.labels.contains_key("Play project"));
}

#[test]
fn expanded_log_displays_new_output_and_returns_to_the_same_tab() {
    let mut h = Harness::new();
    h.size = vec2(960.0, 620.0);
    h.app.job.lock().unwrap().log.push("First line".into());
    h.settle();
    h.click("Ocean Drive");
    h.click_at(h.labels["Live logs"][0]);
    h.click("Expand");
    assert!(h.labels.contains_key("Expanded live log"));
    h.app.job.lock().unwrap().log.push("New line while expanded".into());
    h.settle();
    h.click("Copy log");
    assert!(h.copied.contains("New line while expanded"));
    h.click("Collapse");
    assert!(h.app.expanded_log.is_none() && h.labels.contains_key("Expand"));
}

#[test]
fn controls_navigation_fits_narrow_profile_and_hides_title_presets_for_standalone_apps() {
    let mut h = Harness::new();
    h.size = vec2(960.0, 740.0);
    h.app.saved.custom[0].archive_exe = Some("companion.exe".into());
    h.settle();
    h.click("Ocean Drive");
    h.click("Project settings");
    h.click("CONTROLS");
    h.click("Mouse & keyboard");
    for label in ["Bindings", "Camera", "Keycaps", "Mouse & keyboard"] {
        let pos = h.at(label);
        assert!(pos.x > 0.0 && pos.x < h.size.x, "{label} is outside the viewport");
    }
    assert!(!h.labels.contains_key("Game presets"));
}

#[test]
fn project_control_layout_stays_local_and_input_selects_game_presets() {
    let mut h = Harness::new();
    h.size = vec2(1440.0, 1080.0);
    h.settle();
    h.click("Ocean Drive");
    h.click("Project settings");
    h.click("CONTROLS");
    h.click("Customize for project");
    h.click("Mouse & keyboard");
    assert_eq!(h.app.saved.controller.mode, crate::controller::Mode::Runner);
    let profile = &h.app.saved.project_launch["example/ocean"];
    assert_eq!(profile.controller.as_ref().unwrap().mode, crate::controller::Mode::Universal);
    h.click("Camera");
    h.at("Direct mouse sensitivity");
    h.click("Keycaps");
    assert!(h.labels.contains_key("In-game keycaps"));
    assert!(!h.labels.contains_key("Game presets"));
    assert!(h.labels.contains_key("Mouse & keyboard settings"));
    h.click("Use global layout");
    assert!(h.app.saved.project_launch["example/ocean"].controller.is_none());
    h.click("Project settings");
    h.click("LAUNCH SETTINGS");
    assert!(!h.labels.contains_key("Game settings presets"));
}

#[test]
fn graphics_cutoff_controls_and_controller_buttons_are_reachable() {
    let mut h = Harness::new();
    h.size = vec2(1440.0, 1000.0);
    h.app.view = View::Settings;
    h.app.studio.settings_tab = SettingsPage::Graphics;
    h.settle();
    assert!(h.labels.contains_key("Automatic FPS cutoff"));
    h.app.studio.settings_tab = SettingsPage::Controls;
    h.settle();
    h.click("A");
    assert!(h.labels.contains_key("Select the button to swap with A."));
    h.click("B");
    assert_eq!(h.app.saved.controller.pad_output(0), 1);
    assert_eq!(h.app.saved.controller.pad_output(1), 0);
    h.click("Library");
    h.click("Ocean Drive");
    h.click("Graphics  ›");
    h.click("Customize cutoff for this project");
    assert_eq!(h.app.saved.project_launch["example/ocean"].draw_cutoff, Some(180));
    h.click("Customize cutoff for this project");
    assert_eq!(h.app.saved.project_launch["example/ocean"].draw_cutoff, None);
}

#[test]
fn settings_search_navigates_by_existing_terms_and_exits_for_updater() {
    let mut h = Harness::new();
    h.app.view = View::Settings;
    h.settle();
    h.click("Search settings…");
    h.frame(vec![Event::Text("shader warm up".into())]);
    h.settle();
    assert!(h.labels.contains_key("Launch defaults"));
    assert!(!h.labels.contains_key("Game files"));
    h.click("Launch defaults");
    assert_eq!(h.app.studio.settings_tab, SettingsPage::Launch);
    assert!(h.labels.contains_key("Warm up shaders before playing"));
    assert!(h.app.studio.settings_query.is_empty());

    h.app.studio.settings_query = "something unknown".into();
    h.settle();
    assert!(h.labels.contains_key("No matching settings."));
    h.app.open_launcher_updates(&h.ctx);
    h.settle();
    assert!(h.app.studio.settings_query.is_empty());
    assert!(h.at("Launcher updates").y < h.at("PalmVI credits").y);
}

#[test]
fn settings_controls_fit_at_the_minimum_window_size() {
    let mut h = Harness::new();
    h.size = vec2(960.0, 620.0);
    h.app.view = View::Settings;
    h.settle();
    assert!(h.at("Choose folder").x < h.at("Find game files").x);
    assert!(h.at("X:/Retail").y < h.at("Choose folder").y);
    h.click("Discord");
    assert_eq!(h.app.studio.settings_tab, SettingsPage::Discord);
    assert!(h.labels.contains_key("Show gameplay on Discord"));
    assert!(!h.labels.contains_key("Workspace background"));
}

#[test]
fn library_and_discover_keep_independent_searches() {
    let mut h = Harness::new();
    let mut community = h.app.saved.custom[0].clone();
    community.name = "Bay Project".into();
    community.repo = "example/bay".into();
    community.custom = false;
    *h.app.projects.lock().unwrap() = Some(Ok(vec![community]));

    h.app.search = "Ocean".into();
    h.settle();
    assert!(h.labels.contains_key("Ocean Drive"));
    h.click("Discover");
    assert!(h.labels.contains_key("Bay Project"));

    h.app.studio.discover_search = "Unavailable match".into();
    h.settle();
    assert!(h.labels.contains_key("No matching community projects"));
    h.click("Library");
    assert!(h.labels.contains_key("Ocean Drive"));
    assert_eq!(h.app.search, "Ocean");
    h.click("Discover");
    h.click("Reset Discover filters");
    assert!(h.labels.contains_key("Bay Project"));
    assert_eq!(h.app.search, "Ocean");
}

#[test]
fn library_empty_state_clears_filters_and_compact_row_keeps_actions() {
    let mut h = Harness::new();
    h.size = vec2(960.0, 620.0);
    h.app.studio.library_filter = 1;
    h.settle();
    assert!(h.labels.contains_key("No pinned projects"));
    h.click("Show all Library projects");
    assert!(h.labels.contains_key("AVG FPS"));
    assert!(!h.labels.contains_key("LAST PLAYED"));
    assert!(h.at("Installed").y > h.at("Ocean Drive").y);
    h.click("Ocean Drive");
    assert!(h.app.view == View::Projects);
}

#[test]
fn fps_column_sorts_measured_projects_and_profile_resets_one_average() {
    let mut h = Harness::new();
    h.size = vec2(960.0, 740.0);
    for (name, repo) in [("High", "example/high"), ("Missing", "example/missing")] {
        let mut project = h.app.saved.custom[0].clone();
        project.name = name.into();
        project.repo = repo.into();
        h.app.saved.custom.push(project);
    }
    for (repo, value) in [("example/ocean", 25), ("example/high", 50)] {
        let session = h.app.saved.play_stats.start(repo.into());
        session.observe(&format!("victory_gpu::host: {value} fps, 20 ms/frame, 181 draws/frame"));
    }
    h.settle();
    h.click("AVG FPS");
    assert!(h.at("50.0").y < h.at("25.0").y && h.at("25.0").y < h.at("Missing").y);
    h.click("AVG FPS ↓");
    assert!(h.at("25.0").y < h.at("50.0").y && h.at("50.0").y < h.at("Missing").y);
    h.click("25.0");
    assert!(h.at("AVERAGE FPS").x < h.at(&glyph::COPY.to_string()).x);
    assert!(h.at("PLAYTIME").x > h.at("AVERAGE FPS").x);
    h.click("25.0 FPS");
    h.click("All renderer readings");
    assert!(h.app.saved.show_unfiltered_draws);
    h.click("Reset FPS average");
    assert!(h.labels.contains_key("AVERAGE FPS") && !h.labels.contains_key("25.0 FPS"));
    h.click("Library");
    assert!(h.labels.contains_key("50.0") && !h.labels.contains_key("25.0"));
}

#[test]
fn compact_profile_header_groups_actions_and_stats_at_both_window_sizes() {
    let mut h = Harness::new();
    h.settle();
    h.click("Ocean Drive");
    for size in [vec2(960.0, 620.0), vec2(1440.0, 900.0)] {
        h.size = size;
        h.settle();
        let update = h.at("Check for updates");
        let play = h.at("Play project");
        let fps = h.at("AVERAGE FPS");
        let time = h.at("PLAYTIME");
        let folder = h.at(&glyph::FOLDER.to_string());
        let warm = h.at("Warm shaders");
        assert!(play.y < update.y && update.y < fps.y);
        assert!((warm.y - update.y).abs() < 1.0 && warm.x > update.x);
        let title = h.at("Ocean Drive");
        assert!(play.x < title.x && update.x < title.x);
        let shaders = h.at("SHADERS CACHED");
        let status = h.at("No pass recorded");
        assert!(shaders.x > time.x && status.x > shaders.x);
        assert!(fps.y < status.y && status.y - fps.y < 30.0);
        assert!(h.at("Overview").y - play.y < 195.0);
        assert!((fps.y - time.y).abs() < 1.0 && fps.x < time.x);
        assert!(folder.x > update.x);
    }
}

#[test]
fn save_manager_opens_from_the_top_navigation() {
    let mut h = Harness::new();
    h.settle();
    h.click("Saves");
    assert!(h.app.view == View::Saves);
    h.at("Save manager");
    h.at("Scan for saves");
    h.at("Import save ZIP");
}

#[test]
fn overview_links_to_the_full_log_and_preserves_an_installation_override() {
    let mut h = Harness::new();
    let key = "example/ocean";
    let cache = std::path::PathBuf::from("X:/Project cache");
    h.app.saved.project_launch.insert(key.into(), crate::ProjectLaunch {
        shader_cache: Some(cache.clone()),
        ..Default::default()
    });
    let job = h.app.project_jobs.start(key, false, "Playing").unwrap();
    job.lock().unwrap().log.push("Runtime fixture".into());
    h.settle();
    h.click("Ocean Drive");
    assert!(h.labels.contains_key("Session activity"));
    assert!(!h.labels.contains_key("Expand"));
    assert_eq!(h.app.saved.project_launch[key].shader_cache.as_ref(), Some(&cache));
    h.click("Open live logs");
    assert!(h.labels.contains_key("Expand"));
    assert!(!h.labels.contains_key("Session activity"));
}

#[test]
fn shader_indicator_distinguishes_live_previous_build_and_cleared_results() {
    use crate::shader_history::{Outcome, Pass};
    let mut h = Harness::new();
    let repo = "example/ocean";
    let pass = Pass::new(std::path::Path::new("example.exe"), None, Outcome::Partial, "1 shader failed".into());
    h.settle();
    h.click("Ocean Drive");
    let job = h.app.project_jobs.start(repo, false, "Warming up shaders").unwrap();
    h.settle();
    assert!(h.labels.contains_key("In progress"));
    {
        let mut job = job.lock().unwrap();
        job.last_warm = Some(pass.clone());
        job.stage = "Playing".into();
    }
    h.settle();
    assert!(h.labels.contains_key("Completed with skips"));
    job.lock().unwrap().running = false;
    h.app.repos.lock().unwrap().get_mut(repo).unwrap().last_warm = Some((pass, true));
    h.settle();
    assert!(h.labels.contains_key("Previous build"));
    {
        let mut repos = h.app.repos.lock().unwrap();
        let state = repos.get_mut(repo).unwrap();
        state.last_warm = None;
        state.shader_cache_seen = true;
    }
    h.settle();
    assert!(h.labels.contains_key("Cache present"));
    h.app.repos.lock().unwrap().get_mut(repo).unwrap().shader_cache_seen = false;
    h.settle();
    assert!(h.labels.contains_key("No pass recorded"));
}

#[test]
fn navigation_sharing_and_import_fit_the_minimum_window() {
    let mut h = Harness::new();
    h.size = vec2(960.0, 620.0);
    h.app.saved.gpu_filter = 2;
    let mut community = h.app.saved.custom[0].clone();
    community.repo = "example/nvidia".into();
    community.name = "NVIDIA fixture".into();
    community.custom = false;
    community.gpu = vec!["NVIDIA".into()];
    h.app.saved.pinned.push(community.repo.clone());
    *h.app.projects.lock().unwrap() = Some(Ok(vec![community]));
    h.settle();
    for label in ["Library", "Discover", "Activity", "CPU", "GPU", "vs PS5", "Sharing mode"] {
        assert!(h.at(label).y < 60.0);
    }
    assert!(h.at("Activity").x < h.at("CPU").x);
    assert!(h.at("Game files ready").y > h.size.y - 26.0);
    let info = h.at(&'\u{E946}'.to_string());
    let update = h.at(&glyph::SYNC.to_string());
    assert!(update.x - info.x >= 31.0 && update.x < 208.0);
    assert!((update.y - info.y).abs() < 3.0);
    let comparison = h.at("vs PS5");
    assert!(h.at("Sharing mode").x - comparison.x > 80.0);
    h.click_at(comparison);
    assert!(h.app.studio.specs_open);
    h.app.studio.specs_open = false;
    h.settle();
    assert!(!h.labels.contains_key("AMD"));
    // The pinned entry appears once in the rail and once in the unfiltered table.
    assert_eq!(h.labels["NVIDIA fixture"].len(), 2);
    h.click("Discover");
    assert!(h.app.view == View::Discover);
    assert!(h.labels.contains_key("AMD") && h.labels.contains_key("vs PS5"));
    h.click("Activity");
    assert!(h.app.view == View::Activity);
    h.click("Library");
    h.click("Ocean Drive");
    let logs_tab = h.labels["Live logs"][0];
    h.click_at(logs_tab);
    assert!(!h.labels.contains_key("Next launch  ›"));
    h.click("Project settings");
    h.click("GRAPHICS");
    h.click("Live logs");
    h.click("Project settings");
    assert!(h.labels.contains_key("Graphics preset"));
    h.click("Sharing mode");
    assert!(h.app.screenshot_projects.is_some());
    assert!(!h.labels.contains_key("Ocean Drive") && !h.labels.contains_key("Copy repo link"));
    h.click("Sharing mode");
    h.click("+   Import Repo / ZIP");
    h.click("Build ZIP");
    assert!(h.labels.contains_key("Choose build ZIP…"));
    h.click("Git repository");
    assert!(
        h.app.add_repo.as_ref().is_some_and(|add| !add.zip),
        "Git tab state"
    );
    assert!(h.labels.contains_key("Import repo link"));
    h.click("Cancel");
    assert!(h.app.add_repo.is_none());
}
