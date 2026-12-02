//! What Mandyhub shows: the sunset strip with its tabs, the project list, a
//! project's page, the settings page, the status bar and the dialogs. The
//! work they start (install, play, update checks, moving folders) lives in
//! main.rs.

use crate::theme::{self, glyph, Look, Size, Stat};
use crate::{default_workspace, parse_git_repo, project_installed, project_key, rust_install, search_drives, slides, tools, workspace};
use crate::{AddRepo, App, GraphicsSettings, Kind, OutputResolution, Project, ProjectCheckFeedback, ProjectLaunch, RepoState, View};
use eframe::egui::{self, vec2, Align, Color32, Frame, Label, Layout, Margin, RichText, Sense, Stroke, Ui};
use std::time::Duration;
mod project_setup;
mod controller_map;
mod controls;

fn draw_cutoff_control(ui: &mut Ui, saved: &mut crate::Saved, project: Option<&str>) {
    let global = saved.global_draw_cutoff();
    let override_value = if let Some(key) = project {
        let setting = &mut saved.project_launch.entry(key.to_owned()).or_default().draw_cutoff;
        let mut custom = setting.is_some();
        if ui.checkbox(&mut custom, "Customize cutoff for this project").changed() {
            *setting = custom.then_some(global);
        }
        if !custom {
            note(ui, &format!("Using global cutoff · above {global} draws/frame"));
            return;
        }
        setting
    } else {
        &mut saved.draw_cutoff
    };
    let mut value = override_value.unwrap_or(global).min(crate::play_stats::MAX_DRAW_CUTOFF);
    ui.horizontal(|ui| {
        ui.label("Count frames above");
        if ui.add(egui::DragValue::new(&mut value).range(0..=crate::play_stats::MAX_DRAW_CUTOFF).suffix(" draws/frame")).changed() {
            *override_value = Some(value);
        }
    });
}

fn measurement_options(ui: &mut Ui, saved: &mut crate::Saved, project: Option<&str>) {
    let mut mode = if saved.gameplay_samples_only {2} else if saved.show_unfiltered_draws {1} else {0};
    for (id,label) in ["Automatic · gameplay and cutscenes","All renderer readings","Timed gameplay samples"].into_iter().enumerate() {
        ui.radio_value(&mut mode,id,label);
    }
    saved.gameplay_samples_only = mode == 2;
    saved.show_unfiltered_draws = mode == 1;
    if mode == 0 {
        draw_cutoff_control(ui, saved, project);
        note(ui,"Estimated from draw count. Requires window metrics or renderer logs with draws.");
    }
}
fn measured_averages(saved: &crate::Saved) -> std::collections::BTreeMap<String,f64> {
    if saved.gameplay_samples_only { saved.play_stats.gameplay_averages() }
    else if saved.show_unfiltered_draws { saved.play_stats.averages() }
    else { saved.play_stats.draw_averages(|key| saved.draw_cutoff_for_key(key)) }
}

fn profile_stat_card(ui: &mut Ui, width: f32, label: &str, value: &str, options: bool, status: Option<(&str, Color32)>) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 45.0), if options { Sense::click() } else { Sense::hover() });
    let painter = ui.painter();
    painter.add(theme::glass_surface(rect, 11.0, theme::raised()));
    painter.rect_stroke(rect, 11.0, Stroke::new(1.0_f32, if options && response.hovered() { theme::pink() } else { theme::line() }));
    let left = rect.left() + 11.0;
    painter.text(egui::pos2(left, rect.top() + 7.0), egui::Align2::LEFT_TOP, label, theme::strong(9.5), theme::muted());
    let value_rect = painter.text(egui::pos2(left, rect.bottom() - 5.0), egui::Align2::LEFT_BOTTOM, value, theme::strong(17.0), theme::white());
    if let Some((label, color)) = status {
        let right = rect.right() - 11.0;
        let status_width = right - value_rect.right() - 10.0;
        if status_width >= 12.0 {
            let status = theme::one_line(ui, label, theme::strong(11.0), color, status_width);
            let pos = egui::pos2(right - status.size().x, rect.bottom() - 7.0 - status.size().y);
            painter.galley(pos, status, color);
        }
    }
    if options {
        let tip = egui::pos2(rect.right() - 14.0, rect.top() + 16.0);
        painter.add(egui::Shape::line(vec![tip - vec2(3.5, 3.5), tip, tip + vec2(3.5, -3.5)], Stroke::new(1.5_f32, theme::muted())));
        response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("FPS filter and reset")
    } else { response }
}

#[cfg(test)]
pub(crate) use studio::tests::click_library_build;
mod studio;
mod log_text;
pub(crate) use studio::{Appearance, Studio, MIDNIGHT};
mod save_picker;
mod launch_presets;

pub(crate) use save_picker::SavePicker;
mod play_preset_picker;
mod native_settings;
mod f1_settings;
pub(crate) use native_settings::NativeSetup;
pub(crate) use play_preset_picker::PlayPresetPicker;

/// The graphics modes: name, Series S profile, render scale, what it does.
const MODES: [(&str, bool, f32, &str); 3] = [
    ("Fast", true, 0.5, "Renders at half resolution and scales up."),
    ("Balanced", true, 0.75, "Renders at three quarters and scales up."),
    ("Best quality", false, 1.0, "Renders at full resolution."),
];

fn profile_tab_key(repo: &str) -> String {
    format!("project-profile-tab:{repo}")
}

fn project_check_button(ctx: &egui::Context, feedback: Option<ProjectCheckFeedback>, available: bool, now: f64) -> (&'static str, Look) {
    let message = match feedback {
        Some(ProjectCheckFeedback::Current(at)) => Some(("No new update found", at)),
        Some(ProjectCheckFeedback::Failed(at)) => Some(("Update check failed", at)),
        _ => None,
    };
    if let Some((label, at)) = message {
        let age = at.elapsed().as_secs_f32();
        if age < 3.0 {
            let pulse = 0.75 + 0.25 * (age * std::f32::consts::TAU).cos();
            let fade = (3.0 - age).min(1.0);
            ctx.request_repaint_after(Duration::from_millis(40));
            return (label, Look::Signal(theme::bad(), pulse * fade));
        }
    }
    let look = if available {
        ctx.request_repaint_after(Duration::from_millis(40));
        Look::Signal(Color32::from_rgb(255, 219, 95), 0.7 + 0.3 * (now as f32 * 3.0).cos())
    } else {
        Look::Ghost
    };
    ("Check for updates", look)
}

#[cfg(test)]
#[test]
fn project_check_button_fades_back_after_a_manual_result() {
    let ctx = egui::Context::default();
    let (label, look) = project_check_button(&ctx, None, true, 0.0);
    assert_eq!(label, "Check for updates");
    assert!(matches!(look, Look::Signal(color, _) if color != theme::bad()));
    let current = std::time::Instant::now();
    let (label, look) = project_check_button(&ctx, Some(ProjectCheckFeedback::Current(current)), false, 0.0);
    assert_eq!(label, "No new update found");
    assert!(matches!(look, Look::Signal(color, _) if color == theme::bad()));
    let past = current - Duration::from_secs(4);
    let (label, look) = project_check_button(&ctx, Some(ProjectCheckFeedback::Current(past)), false, 4.0);
    assert_eq!(label, "Check for updates");
    assert!(look == Look::Ghost);
    assert_eq!(project_check_button(&ctx, Some(ProjectCheckFeedback::Failed(current)), false, 0.0).0, "Update check failed");
}

fn note(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::regular(13.0)).color(theme::faint()));
}

fn wrapped(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(Label::new(RichText::new(text).font(theme::regular(14.0)).color(color)).wrap());
}

fn graphics_mode(graphics: GraphicsSettings) -> Option<usize> {
    MODES.iter().position(|(_, series_s, scale, _)| {
        graphics.series_s == *series_s && (!*series_s || (graphics.render_scale - scale).abs() < 0.01)
    })
}

fn graphics_controls(ui: &mut Ui, graphics: &mut GraphicsSettings, native_nvidia: bool) {
    if !native_nvidia { ui.horizontal_wrapped(|ui| {
        let names = MODES.map(|mode| mode.0);
        if let Some(i) = theme::segmented(ui, "graphics-mode", &names, graphics_mode(*graphics), None) {
            graphics.series_s = MODES[i].1;
            graphics.render_scale = MODES[i].2;
        }
        let description = graphics_mode(*graphics).map_or_else(
            || format!("Render scale: {:.0}%.", graphics.render_scale * 100.0),
            |i| MODES[i].3.to_owned(),
        );
        note(ui, &description);
    }); }
    ui.horizontal_wrapped(|ui|{
        ui.label("Console profile");ui.selectable_value(&mut graphics.series_s,true,"Series S");ui.selectable_value(&mut graphics.series_s,false,"Series X");
    });
    ui.horizontal_wrapped(|ui|{
        ui.label("Output resolution");
        for resolution in OutputResolution::OPTIONS {
            if native_nvidia && (resolution == OutputResolution::P936 || resolution == OutputResolution::P720 && !graphics.series_s) { continue; }
            let label = if native_nvidia && resolution == OutputResolution::P1080 { "1080p → 1440p" } else { resolution.label() };
            ui.selectable_value(&mut graphics.output,resolution,label);
        }
    });
    note(ui, if native_nvidia { "Series X defaults to 1440p. Series S renders at 720p. Saved F1 settings can override the native launcher." }
        else { "Output resolution requires support in the selected build." });
    ui.add_space(12.0);
    graphics_options(ui, graphics);
}

fn graphics_options(ui: &mut Ui, graphics: &mut GraphicsSettings) {
    theme::toggle(ui, &mut graphics.fix_8gb, "8 GB graphics card fix", "Smaller textures, and grey in place of missing ones.");
    ui.add_space(14.0);
    theme::toggle(ui, &mut graphics.bright_shadows, "Brighter shadows", "A steady ambient light where ray tracing does not run.");
    ui.add_space(14.0);
    theme::toggle(ui, &mut graphics.fullscreen, "Borderless fullscreen", "The game's window covers its whole monitor, with no frame.");
}

/// A list heading, in line with the text of the rows under it.
fn section(ui: &mut Ui, name: &str, badge: Option<&str>, intro: &str, add: impl FnOnce(&mut Ui)) {
    theme::card(ui, 24.0, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).font(theme::strong(20.0)).color(theme::white()));
            if let Some(b) = badge {
                theme::badge(ui, b, theme::warn());
            }
        });
        if !intro.is_empty() {
            ui.add_space(2.0);
            wrapped(ui, intro, theme::faint());
        }
        ui.add_space(14.0);
        add(ui);
    });
}

/// Right-aligned buttons on a row of their own.
fn button_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 46.0), Layout::right_to_left(Align::Center), add);
}

fn gpu_text(gpu: &[String]) -> String {
    gpu.join(", ")
}

/// A running job's stage in a word or two, for its button.
fn short_stage(stage: &str) -> &'static str {
    if stage.starts_with("Downloading") {
        "Downloading"
    } else if stage.starts_with("Building") {
        "Building"
    } else if stage == "Playing" {
        "Playing"
    } else if stage.starts_with("Uninstall") {
        "Uninstalling"
    } else if stage.starts_with("Warming") {
        "Warming up"
    } else {
        "Starting"
    }
}

fn shader_count(ui: &Ui, cache: std::path::PathBuf, busy: bool) -> Option<usize> {
    use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
    let id = ui.make_persistent_id(("shader-count", &cache));
    let now = ui.input(|input| input.time);
    let stored = ui.data(|data| data.get_temp::<(f64, Option<usize>, Arc<AtomicUsize>)>(id));
    let ready = stored.as_ref().and_then(|(_, _, value)| {
        let count = value.load(Ordering::Relaxed);
        (count != usize::MAX).then_some(count)
    });
    let current = ready.or_else(|| stored.as_ref().and_then(|(_, previous, _)| *previous));
    if busy { return current; }
    if stored.as_ref().is_none_or(|(last, _, _)| ready.is_some() && now - *last > 10.0) {
        let result = Arc::new(AtomicUsize::new(usize::MAX));
        ui.data_mut(|data| data.insert_temp(id, (now, current, Arc::clone(&result))));
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            result.store(crate::shader_history::cached_count(&cache), Ordering::Relaxed);
            ctx.request_repaint();
        });
    }
    ui.ctx().request_repaint_after(Duration::from_secs(10));
    current
}

fn installed_for_actions(p: &Project, state: Option<&RepoState>) -> bool {
    state.is_some_and(|s| s.installed)
        || (state.is_none_or(|s| s.checking.is_some())
            && (p.archive_program().is_some_and(|exe| exe.is_file())
                || p.local_exe.as_ref().is_some_and(|exe| std::path::Path::new(exe).is_file())
                || (p.is_git() && project_installed(&p.repo))))
}

impl App {
    // Discover projects can belong to the library via a pin without a custom import.
    fn can_remove_repo(&self, p: &Project) -> bool {
        (self.saved.custom.iter().any(|q| q.repo == p.repo) || self.saved.pinned.contains(&p.repo))
            && self.blocking_job(&p.repo, true).is_none()
            && !self.project_jobs.get(&p.repo).is_some_and(|j| j.lock().unwrap().pending_project_change())
    }

    fn request_repo_removal(&mut self, p: &Project, installed: bool, ctx: &egui::Context) {
        self.studio.confirm_remove_repo = Some(studio::RemoveRepo {
            repo: p.repo.clone(),
            opened_at: ctx.input(|i| i.time),
            installed,
        });
    }

    fn forget_library_entry(&mut self, repo: &str) {
        self.saved.custom.retain(|p| p.repo != repo);
        self.saved.known_projects.retain(|p| p.repo != repo);
        self.saved.pinned.retain(|r| r != repo);
        self.saved.later.retain(|(r, _)| r != repo);
        if let Some(profile) = self.saved.project_launch.get_mut(&project_key(repo)) {
            profile.pending_setup = false;
        }
        self.repos.lock().unwrap().remove(repo);
        if self.saved.selected.as_deref() == Some(repo) {
            self.saved.selected = None;
            if self.view == View::Projects { self.view = View::Library; }
        }
    }
    fn screenshot_alias(&self, repo: &str) -> Option<(String, String)> {
        let projects = self.screenshot_projects.as_ref()?;
        let index = projects.iter().position(|project| project == repo).map_or(projects.len() + 1, |i| i + 1);
        Some((format!("Example Project {index:02}"), format!("example/project-{index:02}")))
    }

    /// The whole window, every frame.
    pub(crate) fn draw(&mut self, ctx: &egui::Context) {
        self.tools = tools::current();
        // A drive search that finished.
        let found = {
            let mut f = self.finding.lock().unwrap();
            if matches!(&*f, Some(Some(_))) { f.take().flatten() } else { None }
        };
        match found {
            Some(Ok(dir)) => {
                self.saved.game_dir = dir;
                self.files.clear();
                self.find_error = None;
            }
            Some(Err(e)) => self.find_error = Some(e),
            None => {}
        }
        self.check_files();

        self.draw_workspace(ctx);
        self.auto_check(ctx);
        self.dialogs(ctx);
    }


    /// Where a project stands, when that is more than "listed".
    fn row_status(&self, p: &Project) -> Option<(String, Color32)> {
        if let Some(job) = self.project_jobs.get(&p.repo) {
            let j = job.lock().unwrap();
            if j.running {
                return Some((short_stage(&j.stage).to_string(), theme::pink()));
            }
        }
        if self.update_for(p).is_some() {
            return Some(("Update ready".into(), theme::warn()));
        }
        if self.state_of(&p.repo).is_some_and(|state| state.installed) {
            return Some(("Installed".into(), theme::good()));
        }
        None
    }

    fn empty_page(&self, ui: &mut Ui) {
        theme::ground(ui.painter(), ui.max_rect());
        let h = ui.available_height();
        ui.vertical_centered(|ui| {
            ui.add_space((h * 0.3).max(40.0));
            let (mark, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
            theme::mark(ui.painter(), mark.center(), 22.0);
            ui.add_space(14.0);
            let w = ui.available_width();
            theme::title(ui, "Pick a project", 40.0, w);
            note(ui, "Choose one from the list to see how it runs, then install it.");
        });
    }

    /// The selected project's page.
    fn page(&mut self, ui: &mut Ui, ctx: &egui::Context, selected: Option<Project>) {
        let Some(p) = selected else {
            self.shown = None;
            return self.empty_page(ui);
        };
        let now = ctx.input(|i| i.time);
        let just_selected = self.shown.as_deref() != Some(p.repo.as_str());
        let found_on_request = self.repos.lock().unwrap().get_mut(&p.repo).is_some_and(|state| {
            if state.feedback != Some(ProjectCheckFeedback::Available) { return false; }
            state.feedback = None;
            true
        });
        if found_on_request {
            // An explicit check makes a previously deferred update actionable again.
            self.saved.later.retain(|(repo, _)| repo != &p.repo);
        }
        if (just_selected || found_on_request) && self.update_for(&p).is_some() {
            ctx.data_mut(|data| data.insert_temp(egui::Id::new(profile_tab_key(&p.repo)), 0_usize));
        }
        if just_selected {
            self.saved.initialize_nvidia_profile(&p);
            if let Some(profile) = self.saved.project_launch.get_mut(&project_key(&p.repo)) {
                if profile.nvidia_defaults_initialized && crate::nvidia_rt::supported(&crate::project_script_root(&p)) {
                    if let Some(rev) = crate::installed_revision(&p.repo) {
                        if profile.nvidia_reviewed_revision.as_ref() != Some(&rev) { profile.pending_setup = true; }
                    }
                }
            }
            self.log_export_status = None;
            self.shown = Some(p.repo.clone());
            self.shown_at = now;
        }
        // The page comes in once when picked: it fades up 10 px into place.
        let enter = theme::ease_out(((now - self.shown_at) / 0.26) as f32);
        if enter < 1.0 {
            ctx.request_repaint();
        }
        egui::ScrollArea::vertical().id_salt(("profile", &p.repo)).auto_shrink([false; 2]).show(ui, |ui| {
            ui.set_opacity(enter);
            let background = ui.painter().add(egui::Shape::Noop);
            let header = Frame::none().inner_margin(Margin::symmetric(18.0, 14.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.page_header(ui, ctx, &p);
                self.update_offer(ui, ctx, &p);
            });
            // The tabs share the header's surface, so omit the normal gap between widgets.
            ui.add_space(-ui.spacing().item_spacing.y);
            let nav = Frame::none().inner_margin(Margin::symmetric(9.0, 4.0))
                .show(ui, |ui| self.profile_tabs(ui, ctx, &p));
            ui.painter().set(background, theme::profile_glass(header.response.rect, nav.response.rect));
            ui.add_space(10.0);
            self.profile_tab_content(ui, ctx, &p, nav.inner);
        });
    }

    /// Where it comes from, its name, the main action and the repo link buttons.
    fn page_header(&mut self, ui: &mut Ui, ctx: &egui::Context, p: &Project) {
        let private = self.screenshot_projects.is_some();
        let name=self.display_name(p);
        let source=if p.archive_exe.is_some(){"ZIP build"}else if p.local_exe.is_some(){"Local program"}else{"Git repository"};

        let st = match self.state_of(&p.repo) {
            Some(st) => st,
            None => {
                self.check_repo(ctx, p, false);
                self.state_of(&p.repo).unwrap_or_default()
            }
        };
        // While the first look runs, what is on disk already says installed or not.
        let installed = installed_for_actions(p, Some(&st));
        let blocker = self.blocking_job(&p.repo, !installed);
        let running = blocker.is_some();
        let stage=blocker.map(|job|job.lock().unwrap().stage.clone()).unwrap_or_default();
        let this_job = self.project_jobs.get(&p.repo).is_some_and(|j| j.lock().unwrap().running);
        let rust = installed.then(|| rust_install(&p.repo)).flatten();
        let victory = !p.runs_standalone();
        let runnable = !victory && (p.archive_exe.is_some() || rust.is_some_and(|install| install.executable.is_some()));
        let can_warm = installed && victory && p.local_exe.as_ref().is_none_or(|exe| crate::build_zip::is_victory(std::path::Path::new(exe)));
        let tools = self.tools.clone();
        let tools_ok = tools.as_ref().is_some_and(|t| t.ready());
        let url = p.web_url();
        let browser_link = url.starts_with("https://") || url.starts_with("http://");
        let now = ctx.input(|i| i.time);

        let width = ui.available_width();
        let heading = if width < 695.0 { 30.0 } else { 39.0 };
        let controls_width = 294.0_f32.min(width * 0.49);
        let title_gap = 18.0;
        let title_width = (width - controls_width - title_gap).max(0.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = title_gap;
            ui.allocate_ui_with_layout(vec2(controls_width, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.set_width(controls_width);
                let label=if this_job{short_stage(&stage)}else if installed{if victory||runnable{"Play project"}else{"Built"}}else{"Install project"};
                let enabled=!running && if installed{runnable||(victory&&self.files_ok())}else{p.is_git()&&tools_ok};
                if theme::button_ex(ui,Look::Primary,Size::Hero,Some(if installed{glyph::PLAY}else{glyph::DOWNLOAD}),label,enabled,this_job).clicked(){
                    if installed{self.request_play(ctx,p);}else{self.start(ctx,p.clone(),Kind::Install);}
                }
                if (p.is_git() && installed) || can_warm {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if p.is_git() && installed {
                            let (label, look) = project_check_button(ctx, st.feedback, self.update_for(p).is_some(), now);
                            let look = if look == Look::Ghost { Look::Secondary } else { look };
                            if theme::small(ui, look, Some(glyph::SYNC), label, st.checking.is_none() && !this_job).clicked() {
                                self.check_repo(ctx, p, true);
                            }
                        }
                        if can_warm && theme::small(ui, Look::Secondary, Some(glyph::WARM), "Warm shaders", !running && self.files_ok()).clicked() {
                            self.start(ctx, p.clone(), Kind::Warm);
                        }
                    });
                }
            });
            ui.allocate_ui_with_layout(vec2(title_width, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.set_width(title_width);
                let title = theme::one_line(ui, &name, theme::deco(heading), theme::white(), title_width);
                let (title_rect, title_response) = ui.allocate_exact_size(title.size(), Sense::hover());
                if title.elided { title_response.on_hover_text(&name); }
                ui.painter().galley(title_rect.min, title, theme::white());
                ui.horizontal_wrapped(|ui|{
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (label,color)=self.project_status(p);
                    theme::dot(ui,color);note(ui,if installed&&label=="Available"{"Installed"}else{&label});
                    note(ui,"·");
                    note(ui,source);
                    if let Some(a)=&st.activity{
                        let update=if a.new_install{a.updated_ago().replacen("Updated","Installed",1)}else{a.updated_ago()};
                        ui.label(RichText::new(update).small().color(theme::muted()));
                        if let Some(when)=a.last_run.and_then(crate::build_activity::local_time){ui.label(RichText::new(format!("Last run {when}")).small().color(theme::muted()));}
                    }
                });
                if !installed && self.can_remove_repo(p)
                    && theme::small(ui, Look::Danger, Some(glyph::DELETE), "Remove repo", true).clicked() {
                    self.request_repo_removal(p, false, ctx);
                }
                if !private {
                    ui.allocate_ui_with_layout(vec2(title_width.min(320.0), 28.0), Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let folder = p.local_exe.as_deref().and_then(|e| std::path::Path::new(e).parent())
                            .map_or_else(|| crate::repo_dir(&p.repo), std::path::Path::to_path_buf);
                        let folder_button = theme::button_ex(ui, Look::Ghost, Size::Small, Some(glyph::FOLDER),
                            if theme::has_icons() { "" } else { "Folder" }, folder.is_dir(), false);
                        if folder_button.on_hover_text(format!("Open project folder\n{}", folder.display())).clicked() {
                            if let Err(e) = std::process::Command::new("explorer").arg(&folder).spawn() {
                                self.log_export_status = Some((e.to_string(), true));
                            }
                        }
                        if p.is_git() {
                            if browser_link && theme::icon_button(ui, Look::Ghost, Size::Small, glyph::OPEN, "Open repository").clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(&url));
                            }
                            let copy_id = ui.make_persistent_id(("copied-repo", &p.repo));
                            let copied = ctx.data(|d| d.get_temp::<f64>(copy_id)).is_some_and(|at| now-at < 1.6);
                            let icon = if copied { glyph::CHECK } else { glyph::COPY };
                            if theme::icon_button(ui, Look::Ghost, Size::Small, icon, if copied { "Copied" } else { "Copy repo link" }).clicked() {
                                ctx.copy_text(url.clone());
                                ctx.data_mut(|d| d.insert_temp(copy_id, now));
                                ctx.request_repaint_after(Duration::from_secs(2));
                            }
                            if studio::widgets::repo_link(ui, &url, browser_link).clicked() && browser_link {
                                ctx.open_url(egui::OpenUrl::new_tab(&url));
                            }
                        }
                    });
                }
            });
        });
        if installed {
            ui.add_space(3.0);
            self.profile_stat_cards(ui, p, &st, can_warm, running);
        }
        if installed&&victory&&!self.files_ok(){if ui.button("Choose game files to play").clicked(){self.pick_game_folder();}}
        else if !installed&&!tools_ok{self.build_tools_status(ui,ctx);}
        else if running&&!this_job{note(ui,"Waiting for the current job to finish.");}
        else if installed&&!victory&&!runnable{note(ui,"This Rust workspace has no runnable binary.");}
    }

    fn shader_pass_status(&self, p: &Project, state: &RepoState) -> (&'static str, Color32, String) {
        use crate::shader_history::Outcome;
        let job = self.project_jobs.get(&p.repo).map(|j| j.lock().unwrap());
        let active = job.as_ref().filter(|j| j.running && j.stage.starts_with("Warming up"));
        let custom = self.saved.project_launch.get(&project_key(&p.repo)).and_then(|settings| settings.shader_cache.as_ref());
        let managed = workspace().join("cache").join(crate::slug(&p.repo));
        let cache = custom.unwrap_or(&managed);
        let last = job.as_ref().filter(|j| j.running).and_then(|j| j.last_warm.as_ref()).map(|pass| (pass, false))
            .or_else(|| state.last_warm.as_ref().map(|(pass, previous)| (pass, *previous)))
            .filter(|(pass, _)| pass.cache_root.as_ref().map_or(custom.is_none(), |root| root == cache));
        if let Some(j) = active {
            ("In progress", theme::pink(), j.stage.clone())
        } else if let Some((pass, previous)) = last {
            let (label, color) = if previous {
                ("Previous build", theme::warn())
            } else {
                match pass.outcome {
                    Outcome::Complete => ("Completed", theme::good()),
                    Outcome::Partial => ("Completed with skips", theme::warn()),
                    Outcome::Failed => ("Failed", theme::bad()),
                    Outcome::Stopped => ("Stopped", theme::muted()),
                }
            };
            let when = crate::build_activity::local_time(pass.time).unwrap_or_default();
            let mut tip = format!("Last pass {when}\n{}", pass.summary);
            if previous { tip.push_str("\nRun Warm shaders to check this build."); }
            (label, color, tip)
        } else if custom.is_none() && state.shader_cache_seen {
            ("Cache present", theme::lilac(), "Shader cache entries are present on disk. PalmVI has no recorded warm-up result for this project.".into())
        } else {
            ("No pass recorded", theme::muted(), "Use Warm shaders to record a result for this project.".into())
        }
    }

    fn profile_stat_cards(&mut self, ui: &mut Ui, p: &Project, state: &RepoState, show_shaders: bool, busy: bool) {
        let key = project_key(&p.repo);
        let stats = self.saved.play_stats.profile(&key);
        let avg = measured_averages(&self.saved).get(&key).copied();
        let fps = avg.map_or_else(|| "—".into(), |v| format!("{v:.1} FPS"));
        let playtime = stats.as_ref().map_or("0m", |s| s.playtime.as_str());
        ui.horizontal(|ui| {
            let gap = ui.spacing().item_spacing.x;
            let cards = if show_shaders { 3.0 } else { 2.0 };
            let card_width = (ui.available_width() - gap * (cards - 1.0)) / cards;
            let card = profile_stat_card(ui, card_width, if self.saved.gameplay_samples_only {"GAMEPLAY FPS"} else {"AVERAGE FPS"}, &fps, true, None);
            let popup = ui.make_persistent_id(("fps-options", &key));
            if card.clicked() { ui.memory_mut(|m| m.toggle_popup(popup)); }
            egui::popup_below_widget(ui, popup, &card, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                measurement_options(ui,&mut self.saved,Some(&key));
                if stats.as_ref().is_some_and(|s| s.playing) {
                    if let Some(label) = self.saved.play_stats.capture_label(&key) {
                        ui.label(label);
                        if ui.button("Stop sampling").clicked() { self.saved.play_stats.set_capture(&key, false); }
                    } else if ui.button("Sample 30s of gameplay").on_hover_text("Return to the game within 8 seconds and stay in gameplay for 30 seconds.").clicked() {
                        self.saved.gameplay_samples_only = true;
                        self.saved.play_stats.set_capture(&key, true);
                    }
                } else { note(ui, "Start a project to record a gameplay sample."); }
                ui.separator();
                if ui.button("Reset FPS average").clicked() {
                    self.saved.play_stats.reset_fps(&key);
                    ui.memory_mut(|m| m.close_popup());
                }
            });
            profile_stat_card(ui, card_width, "PLAYTIME", playtime, false, None);
            if show_shaders {
                let cache = self.saved.project_launch.get(&key).and_then(|settings| settings.shader_cache.clone())
                    .unwrap_or_else(|| workspace().join("cache").join(crate::slug(&p.repo)));
                let count = shader_count(ui, cache, busy).map_or_else(|| "—".to_owned(), |count| count.to_string());
                let (label, color, tip) = self.shader_pass_status(p, state);
                profile_stat_card(ui, card_width, "SHADERS CACHED", &count, false, Some((label, color)))
                    .on_hover_text(format!("{label}\n{tip}"));
            }
        });
        if let Some(stats) = stats.as_ref().filter(|s| s.playing) {
            let live = if let Some(w) = stats.window {
                let fg = w.displayed.map_or_else(|| "No FG rate reported".into(), |f|format!("FG on · {f:.0} displayed FPS"));
                format!("{:.0} base FPS · {fg} · {} draws/frame",w.base,w.draws)
            } else { stats.latest_fps.map_or_else(|| "Waiting for FPS".into(), |f| format!("Live {f:.1} base FPS")) };
            note(ui, &live);
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
    }

    fn request_play(&mut self,ctx:&egui::Context,p:&Project){
        self.play_preset_picker=self.screenshot_projects.is_none().then(||{
            let launch=self.saved.project_launch.get(&project_key(&p.repo));
            PlayPresetPicker::for_project(p,&self.saved.launch_presets,launch)
        }).flatten();
        if self.play_preset_picker.is_none(){self.continue_play(ctx,p.clone());}
    }

    fn build_tools_status(&mut self,ui:&mut Ui,ctx:&egui::Context){
        ui.horizontal_wrapped(|ui|match self.tools.clone(){
            None=>{ui.spinner();note(ui,"Checking build tools");}
            Some(t) if t.ready()=>{theme::dot(ui,theme::good());note(ui,"Build tools ready");}
            Some(t)=>{note(ui,&format!("Missing {}",t.missing().join(", ")));if theme::small(ui,Look::Secondary,Some(glyph::DOWNLOAD),"Install tools",!self.any_job_running()).clicked(){self.start_tools(ctx);}}
        });
    }

    /// Update, the figures from BuildWatch, and what the project is.
    fn update_offer(&mut self, ui: &mut Ui, ctx: &egui::Context, p: &Project) {
        let running = self.blocking_job(&p.repo, true).is_some();
        if let Some(remote) = self.update_for(p) {
            ui.add_space(8.0);
            theme::callout(ui, theme::warn(), glyph::SYNC, |ui| {
                let short = &remote[..remote.len().min(7)];
                let label = if self.screenshot_projects.is_some() { "Update available.".into() } else { format!("A new version is out: {short}.") };
                wrapped(ui, &label, theme::white());
                ui.horizontal(|ui| {
                    if theme::small(ui, Look::Secondary, Some(glyph::DOWNLOAD), "Update now", !running).clicked() {
                        self.start(ctx, p.clone(), Kind::Install);
                    }
                    if theme::small(ui, Look::Ghost, None, "Later", true).clicked() {
                        self.saved.later.retain(|(r, _)| r != &p.repo);
                        self.saved.later.push((p.repo.clone(), remote.clone()));
                    }
                });
            });
        }

    }

    fn installation(&mut self,ui:&mut Ui,ctx:&egui::Context,p:&Project){
        let installed=self.state_of(&p.repo).is_some_and(|s|s.installed);
        let running=self.blocking_job(&p.repo,false).is_some();
        let install_blocked=self.blocking_job(&p.repo,true).is_some();
        if self.screenshot_projects.is_none() {
            theme::card(ui, 16.0, |ui| {
                self.project_checklist(ui,ctx,p,installed,running);
            });
            ui.add_space(8.0);
            theme::card(ui, 16.0, |ui| self.project_storage(ui,ctx,p,running));
            ui.add_space(8.0);
        }
        let uses_shaders = installed && !p.runs_standalone();
        if !p.runs_standalone() && self.screenshot_projects.is_none() {
            let key = project_key(&p.repo);
            let override_path = self.saved.project_launch.get(&key).and_then(|profile| profile.shader_cache.clone());
            theme::card(ui, 14.0, |ui| {
                ui.strong("Shader cache folder");
                note(ui, "Play and warm-up use the same cache folder.");
                if let Some(path) = &override_path { note(ui, &path.display().to_string()); }
                else { note(ui, "Using PalmVI’s project cache"); }
                ui.horizontal_wrapped(|ui| {
                    if theme::small(ui, Look::Secondary, Some(glyph::FOLDER), "Choose shader cache folder", !running)
                        .on_hover_text("Select the cache root or the shaders folder inside it.").clicked() {
                        if let Some(mut path) = rfd::FileDialog::new().pick_folder() {
                            if path.file_name().is_some_and(|name| name.eq_ignore_ascii_case("shaders")) {
                                if let Some(parent) = path.parent() { path = parent.to_owned(); }
                            }
                            self.saved.project_launch.entry(key.clone()).or_default().shader_cache = Some(path);
                        }
                    }
                    if override_path.is_some() && theme::small(ui, Look::Ghost, None, "Use project cache", !running).clicked() {
                        self.saved.project_launch.entry(key).or_default().shader_cache = None;
                    }
                });
            });
            ui.add_space(8.0);
        }
        let root = workspace();
        let has_old_shaders = !installed && root.join("cache").join(crate::slug(&p.repo)).join("shaders").is_dir();
        let clear = ui.make_persistent_id(("clear-project-shaders", root, &p.repo));
        let managed_install = installed && p.local_exe.is_none();
        if managed_install || uses_shaders || has_old_shaders {
            theme::card(ui, 16.0, |ui| {
                ui.strong("Maintenance");
                ui.horizontal_wrapped(|ui| {
                    if uses_shaders && managed_install && theme::small(ui, Look::Ghost, Some(glyph::WARM), "Warm up shaders", !running && self.files_ok()).clicked() {
                        self.start(ctx, p.clone(), Kind::Warm);
                    }
                    if (uses_shaders || has_old_shaders) && theme::small(ui, Look::Secondary, Some(glyph::DELETE), "Clear shader cache", !running).clicked() {
                        ui.data_mut(|d| d.insert_temp(clear, true));
                    }
                    if managed_install {
                        if p.is_git() && theme::small(ui, Look::Secondary, Some(glyph::REPAIR), "Reinstall", !install_blocked).clicked() {
                            self.start(ctx, p.clone(), Kind::Install);
                        }
                        if theme::small(ui, Look::Danger, Some(glyph::DELETE), "Uninstall", !running).clicked() {
                            self.confirm_uninstall = Some(p.repo.clone());
                        }
                    }
                });
                if ui.data(|d| d.get_temp::<bool>(clear).unwrap_or_default()) {
                    note(ui, "Clear this project’s PalmVI shader cache? Its shaders will rebuild during play or warm-up.");
                    ui.horizontal_wrapped(|ui| {
                        if theme::small(ui, Look::Danger, None, "Clear shaders", !running).clicked() {
                            ui.data_mut(|d| d.remove::<bool>(clear));
                            self.start(ctx, p.clone(), Kind::ClearShaders);
                        }
                        if ui.button("Cancel").clicked() { ui.data_mut(|d| d.remove::<bool>(clear)); }
                    });
                }
            });
        }
        if p.archive_exe.is_some(){return;}
        if p.custom {
            ui.add_space(18.0);
            theme::callout(ui, theme::warn(), glyph::WARNING, |ui| {
                wrapped(
                    ui,
                    "You added this repo by link. PalmVI downloads, builds and runs its code on your PC, so keep only repos from people you trust.",
                    theme::blush(),
                );
                if installed && self.can_remove_repo(p) && theme::small(ui, Look::Danger, Some(glyph::DELETE), "Remove from list", true).clicked() {
                    self.request_repo_removal(p, true, ctx);
                }
            });
        }

        let tracker = self.projects.lock().unwrap();
        let Some(p) = tracker.as_ref().and_then(|result| result.as_ref().ok())
            .and_then(|list| list.iter().find(|q| project_key(&q.repo) == project_key(&p.repo)
                && (p.branch.is_none() || q.branch == p.branch))) else { return; };
        ui.add_space(30.0);
        let gpu = gpu_text(&p.gpu);
        theme::stats(
            ui,
            &[
                Stat {
                    label: "Frame rate",
                    value: p.fps.map_or("Not reported".into(), |f| format!("{f:.0} fps")),
                    color: theme::white(),
                    tip: Some("Frame rate reported by BuildWatch."),
                },
                Stat {
                    label: "Graphics score",
                    value: p.render.map_or("Not reported".into(), |r| format!("{:.0}%", r * 100.0)),
                    color: theme::white(),
                    tip: None,
                },
                Stat {
                    label: "Made for",
                    value: if gpu.is_empty() { "Not stated".into() } else { gpu },
                    color: theme::white(),
                    tip: None,
                },
                Stat {
                    label: "BuildWatch",
                    value: if p.verified { "Verified" } else { "Estimated" }.into(),
                    color: if p.verified { theme::good() } else { theme::muted() },
                    tip: None,
                },
            ],
        );
        if !p.gpu.is_empty() && p.gpu.iter().all(|g| !g.eq_ignore_ascii_case("nvidia")) {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                theme::icon(ui, glyph::WARNING, 13.0, theme::warn());
                ui.label(RichText::new("Made for AMD cards: it may not start on NVIDIA.").font(theme::regular(13.0)).color(theme::muted()));
            });
        }
        if !p.summary.trim().is_empty() {
            ui.add_space(32.0);
            theme::caps(ui, "About", 11.5, theme::lilac());
            ui.add_space(2.0);
            // Lines of a readable length, whatever the window's width.
            ui.scope(|ui| {
                ui.set_max_width(680.0);
                let summary = if self.screenshot_projects.is_some() { "Project description hidden." } else { &p.summary };
                ui.add(Label::new(RichText::new(summary).font(theme::regular(15.0)).color(theme::blush())).wrap());
            });
        }
    }

    fn profile_tabs(&mut self, ui: &mut Ui, ctx: &egui::Context, project: &Project) -> usize {
        let id=egui::Id::new(profile_tab_key(&project.repo));
        let mut tab=ctx.data(|d|d.get_temp::<usize>(id)).unwrap_or(0);
        let settings = ctx.data(|d| d.get_temp::<usize>(id.with("settings"))).unwrap_or(2);
        let settings = if settings == 1 && project.runs_standalone() { 2 } else { settings };
        let group = if matches!(tab, 1|2|6) { settings } else { tab };
        let tabs = [(0,"Overview"), (settings,"Project settings"), (3,"Live logs"), (5,"Installation")]
            .map(|(i,s)| (i,s.to_owned()));
        if let Some(next)=studio::widgets::tab_row(ui,&tabs,group){tab=next;self.switch_tab(ctx,&project.repo,tab);}
        tab
    }

    fn profile_tab_content(&mut self, ui: &mut Ui, ctx: &egui::Context, project: &Project, tab: usize) {
        let mut tab = tab;
        if matches!(tab, 1|2|6) && self.screenshot_projects.is_none() {
            let sections = [(2,"Launch settings"), (1,"Graphics"), (6,"Controls")];
            let visible: Vec<_> = sections.into_iter().filter(|(i,_)| *i != 1 || !project.runs_standalone()).collect();
            let labels: Vec<_> = visible.iter().map(|&(_, label)| label).collect();
            let selected = visible.iter().position(|&(id,_)| id == tab);
            if let Some(index) = theme::segmented(ui, "project-settings-sections", &labels, selected, None) {
                tab = visible[index].0;
                self.switch_tab(ctx, &project.repo, tab);
            }
            ui.add_space(7.0);
        }
        match tab {
            1|2|3|6 if self.screenshot_projects.is_some()=>note(ui,"Hidden in sharing mode."),
            6=>self.input_profile(ui,project),
            1=>theme::card(ui,18.0,|ui|self.project_graphics_menu(ui,project)),
            2=>self.project_launch_card(ui,project),
            3=>theme::card(ui,18.0,|ui|self.activity(ui,&project.repo)),
            5=>{ self.installation(ui,ctx,project); }
            _=>{
                self.quick_cards(ui,project);
                if self.screenshot_projects.is_none(){
                    ui.add_space(8.0);
                    theme::card(ui, 14.0, |ui| self.session_summary(ui, project));
                    ui.add_space(8.0);
                    theme::card(ui, 12.0, |ui| {
                        egui::CollapsingHeader::new("Profile notes").id_salt(("notes", &project.repo))
                            .show(ui, |ui| self.project_notes(ui, project));
                    });
                }
            }
        }
        let key = project_key(&project.repo);
        if self.saved.project_launch.get(&key).is_some_and(|launch| *launch == ProjectLaunch::default()) {
            self.saved.project_launch.remove(&key);
        }
    }

    fn project_graphics_menu(&mut self, ui: &mut Ui, project: &Project) {
        let default_graphics = self.saved.graphics_base(&project.repo);
        let key = project_key(&project.repo);
        let launch = self.saved.project_launch.entry(key).or_default();
        ui.heading("Graphics preset");
        note(ui,if launch.graphics.is_some(){"Project override"}else if launch.uses_scarlet_fps(){"Using script defaults"}else{"Using global settings"});
        let mut graphics=launch.graphics.unwrap_or(default_graphics);
        let before=graphics;
        graphics_controls(ui,&mut graphics,crate::nvidia_rt::supported(&crate::project_script_root(project)));
        if before!=graphics{launch.graphics=Some(graphics);}
        if launch.graphics.is_some() && ui.button(if launch.uses_scarlet_fps(){"Use script defaults"}else{"Use global settings"}).clicked(){launch.graphics=None;}
        let root = crate::project_script_root(project);
        if crate::nvidia_rt::supported(&root) || crate::nvidia_rt::has_overlay_player(&root) {
            ui.separator();
            let global = self.saved.framegen_startup;
            let current = launch.framegen_startup.unwrap_or(global);
            if let Some(mode) = native_settings::framegen_startup(ui, current) {
                launch.framegen_startup = Some(mode);
            }
            if launch.framegen_startup.is_some() {
                if theme::small(ui, Look::Ghost, None, "Use global frame generation setting", true).clicked() {
                    launch.framegen_startup = None;
                }
            } else {
                note(ui, "Using global setting");
            }
        }
        ui.separator();
        ui.heading("Automatic FPS cutoff");
        draw_cutoff_control(ui, &mut self.saved, Some(&project_key(&project.repo)));
    }

    fn project_launch_card(&mut self, ui: &mut Ui, project: &Project) {
        let root = crate::project_script_root(project);
        if crate::foxhound::supported(&root) {
            let launch = self.saved.project_launch.entry(project_key(&project.repo)).or_default();
            let switches = crate::foxhound::switch_overrides(&root, launch.switches.as_deref().unwrap_or_default());
            theme::card(ui, 18.0, |ui| crate::foxhound::editor(ui, &mut launch.foxhound,
                launch.graphics.is_some(), launch.args.as_ref().is_some_and(|v| !v.is_empty()),
                &switches));
            ui.add_space(8.0);
        }
        let native_nvidia = crate::nvidia_rt::supported(&crate::project_script_root(project));
        let inherited_graphics = self.saved.default_graphics();
        let revision = self.state_of(&project.repo).and_then(|s| s.built);
        self.project_controls(ui,project,revision.as_deref());
        let idle = self.blocking_job(&project.repo, true).is_none();
        let can_rescan = !native_nvidia && idle && crate::project_script_root(project).is_dir();
        let global_args = &self.saved.launch_args;
        let global_switches = &self.saved.extra_env;
        let key = project_key(&project.repo);
        let launch = self.saved.project_launch.entry(key.clone()).or_default();
        let open_manager = ui.push_id(key, |ui| {
            launch_presets::show(ui, &mut self.saved.launch_presets, launch, global_args, global_switches, project,
                revision.as_deref(), can_rescan, idle, native_nvidia.then_some(inherited_graphics), inherited_graphics)
        }).inner;
        if open_manager { self.view = View::Presets; }
    }

    fn project_notes(&mut self, ui: &mut Ui, project: &Project) {
        let launch = self.saved.project_launch.entry(project_key(&project.repo)).or_default();
        ui.add(egui::TextEdit::multiline(&mut launch.notes)
                .hint_text("Record performance, glitches, or settings to try…")
                .desired_rows(7)
                .desired_width((ui.available_width() - 28.0).max(0.0))
                .margin(Margin::symmetric(14.0, 10.0)));
    }

    fn session_summary(&mut self, ui: &mut Ui, project: &Project) {
        let job = self.project_jobs.get(&project.repo).cloned();
        let (stage, running, failed) = job.as_ref().map_or_else(
            || (String::new(), false, false),
            |job| {
                let state = job.lock().unwrap();
                (state.stage.clone(), state.running, state.failed)
            },
        );
        let status = if stage.is_empty() { "No activity in this session" } else { &stage };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Session activity").font(theme::strong(16.0)).color(theme::white()));
            theme::dot(ui, if failed { theme::bad() } else if running { theme::good() } else { theme::faint() });
            note(ui, status);
            let look = if failed { Look::Primary } else { Look::Secondary };
            if theme::small(ui, look, None, "Open live logs", true).clicked() {
                self.switch_tab(ui.ctx(), &project.repo, 3);
            }
            if let Some(job) = job.as_ref().filter(|job| job.lock().unwrap().can_stop_player()) {
                Self::stop_button(ui, job);
            }
        });
    }

    /// What the launcher is doing, and its log.
    fn activity(&mut self, ui: &mut Ui, repo: &str) {
        let job = self.project_jobs.get(repo).unwrap_or(&self.job).clone();
        let (running, failed, stage, has_log, lingering, warm_status) = {
            let j = job.lock().unwrap();
            (j.running, j.failed, j.stage.clone(), !j.log.is_empty(), !j.running && j.can_stop_player(), j.warm_status.clone())
        };
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 28.0), Layout::left_to_right(Align::Center), |ui| {
            let (r,_)=ui.allocate_exact_size(vec2(18.0,18.0),Sense::hover());studio::widgets::pulse(ui.painter(),r.center(),theme::lilac());
            ui.label(RichText::new("Live logs").font(theme::strong(18.0)).color(theme::white()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if has_log {
                    let label = if self.show_log { "Hide log" } else { "Show log" };
                    if theme::small(ui, Look::Ghost, None, label, true).clicked() {
                        self.show_log = !self.show_log;
                    }
                }
                Self::stop_button(ui, &job);
            });
        });
        if lingering { note(ui, "A player process is still running. Use Stop to close it."); }
        ui.horizontal(|ui| {
            if running && stage != "Playing" {
                ui.add(egui::Spinner::new().size(12.0).color(theme::pink()));
            } else {
                theme::dot(ui, if failed { theme::bad() } else if stage.is_empty() { theme::line_strong() } else { theme::good() });
            }
            let (text, color) = if stage.is_empty() {
                ("Nothing running".to_string(), theme::faint())
            } else if failed {
                (stage, theme::bad())
            } else if running {
                (stage, theme::white())
            } else {
                (stage, theme::muted())
            };
            ui.label(RichText::new(text).font(theme::regular(13.5)).color(color));
            if let Some(status) = warm_status {
                note(ui, &status);
            }
        });
        if !has_log || !self.show_log {
            theme::glass_frame(ui, 7.0, 14.0, theme::bg(), |ui|{
                ui.set_min_size(vec2(ui.available_width(),118.0));
                ui.label(RichText::new(if has_log{"Log hidden"}else{"Output will appear here when the project runs."}).font(theme::mono(12.0)).color(theme::muted()));
            });
        }
        if has_log && self.show_log {
            ui.add_space(6.0);
            let dedicated_tab = ui.ctx().data(|d| d.get_temp::<usize>(egui::Id::new(profile_tab_key(repo)))) == Some(3);
            let height = if dedicated_tab { (ui.available_height() - 80.0).max(240.0).min(ui.ctx().screen_rect().height()) } else { 240.0 };
            self.log_viewer(ui, &job, height, false);
        }
        if self.view!=View::Activity && ui.button("Previous session logs").clicked(){self.view=View::Activity;}
    }

    fn log_viewer(&mut self, ui: &mut Ui, job: &crate::JobHandle, height: f32, expanded: bool) {
        let log = job.lock().unwrap().log.preview();
        ui.horizontal_wrapped(|ui| {
                if expanded {
                    if theme::small(ui, Look::Secondary, None, "Collapse", true).clicked() {
                        self.expanded_log = None;
                    }
                    Self::stop_button(ui, job);
                } else if theme::small(ui, Look::Secondary, None, "Expand", true).clicked() {
                    self.expanded_log = Some((job.clone(), ui.input(|i| i.time)));
                }
                if theme::small(ui, Look::Ghost, Some(glyph::COPY), "Copy log", true).clicked() {
                    ui.ctx().copy_text(log.clone());
                    self.log_export_status = Some(("Visible log copied.".into(), false));
                }
                if theme::small(ui, Look::Ghost, None, "Export log…", true).clicked() {
                    if let Some(path) = rfd::FileDialog::new().set_title("Export Activity log")
                        .set_file_name("palmvi.log").save_file()
                    {
                        self.log_export_status = Some(match job.lock().unwrap().log.export(&path) {
                            Ok(()) => ("Log exported.".into(), false),
                            Err(error) => (format!("Could not export the log: {error}"), true),
                        });
                    }
                }
            });
            if let Some((message, error)) = &self.log_export_status {
                wrapped(ui, message, if *error { theme::bad() } else { theme::muted() });
            }
            theme::glass_frame(ui, theme::R, 14.0, theme::deep(), |ui| {
                    ui.set_width(ui.available_width());
                    log_text::show(ui, &log, height, true);
                });
    }

    fn settings_page(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        self.settings_workspace(ui,ctx);
    }

    fn game_files_card(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let searching = matches!(&*self.finding.lock().unwrap(), Some(None));
        section(
            ui,
            "Game files",
            None,
            "The folder with game_scarlett_master.exe from your own copy of the game. PalmVI never downloads game files.",
            |ui| {
                if theme::field(ui, &mut self.saved.game_dir, "Paste the folder’s path", ui.available_width(), None).changed() {
                    self.files.clear();
                }
                ui.horizontal_wrapped(|ui| {
                    if theme::button(ui, Look::Secondary, Some(glyph::FOLDER), "Choose folder").clicked() {
                        self.pick_game_folder();
                    }
                    let label = if searching { "Searching drives" } else { "Find game files" };
                    if theme::button_ex(ui, Look::Ghost, Size::Normal, Some(glyph::SEARCH), label, !searching, searching).clicked() {
                        self.find_error = None;
                        *self.finding.lock().unwrap() = Some(None);
                        let (slot, ctx) = (self.finding.clone(), ctx.clone());
                        std::thread::spawn(move || {
                            let r = search_drives();
                            *slot.lock().unwrap() = Some(Some(r));
                            ctx.request_repaint();
                        });
                    }
                });
                ui.add_space(10.0);
                self.files_status(ui);
                if let Some(e) = &self.find_error {
                    ui.add_space(4.0);
                    wrapped(ui, e, theme::bad());
                }
            },
        );
    }

    fn files_status(&self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if self.saved.game_dir.trim().is_empty() {
                note(ui, "No folder chosen yet.");
            } else if self.files_ok() {
                theme::icon(ui, glyph::CHECK, 13.0, theme::good());
                ui.label(RichText::new("All game files are here.").font(theme::regular(13.0)).color(theme::good()));
            } else if self.empty {
                theme::icon(ui, glyph::WARNING, 13.0, theme::bad());
                ui.label(RichText::new("This folder is empty.").font(theme::regular(13.0)).color(theme::bad()));
            } else {
                theme::icon(ui, glyph::WARNING, 13.0, theme::bad());
                ui.label(RichText::new("Missing").font(theme::regular(13.0)).color(theme::bad()));
                for (f, ok) in &self.files {
                    if !ok {
                        ui.label(RichText::new(*f).font(theme::mono(12.0)).color(theme::blush()));
                    }
                }
            }
        });
    }

    fn graphics_card(&mut self, ui: &mut Ui) {
        section(
            ui,
            "Graphics",
            Some("Beta"),
            "These options may not work with every project or on older PCs. If a game will not start or looks wrong, choose Best quality and turn the fixes off.",
            |ui| {
                let mut graphics = self.saved.default_graphics();
                graphics_controls(ui, &mut graphics, false);
                self.saved.series_s = graphics.series_s;
                self.saved.render_scale = graphics.render_scale;
                self.saved.fix_8gb = graphics.fix_8gb;
                self.saved.bright_shadows = graphics.bright_shadows;
                self.saved.fullscreen = graphics.fullscreen;
                self.saved.output=graphics.output;
                ui.separator();
                if let Some(mode) = native_settings::framegen_startup(ui, self.saved.framegen_startup) {
                    self.saved.framegen_startup = mode;
                }
                ui.separator();
                ui.label(RichText::new("In-game F1 menu").font(theme::strong(14.0)));
                let mut palmvi = !self.saved.original_f1_menu;
                theme::toggle(ui, &mut palmvi, "Use PalmVI appearance", "Reinstall an existing compatible project to pick up a new menu design. Switch appearance on the next launch.");
                self.saved.original_f1_menu = !palmvi;
            },
        );
    }

    fn fps_settings_card(&mut self, ui: &mut Ui) {
        section(ui, "Automatic FPS cutoff", None, "Sets the minimum draw count for the automatic FPS average. Projects can override this in Graphics.", |ui| {
            draw_cutoff_control(ui, &mut self.saved, None);
        });
    }

    fn launch_card(&mut self, ui: &mut Ui) {
        section(
            ui,
            "Shaders and launch",
            None,
            "VIctory can translate the game's shaders into its cache before you play, so the game does not stop to translate them on the way. Each project keeps its own cache.",
            |ui| {
                theme::toggle(
                    ui,
                    &mut self.saved.warm_before_play,
                    "Warm up shaders before playing",
                    "Checks the shader cache before Play. Scarlett reuses a completed pass for the same build and settings. Activity shows the result, including any shaders that could not translate.",
                );
                ui.add_space(14.0);
                theme::toggle(
                    ui,
                    &mut self.saved.warm_pipelines,
                    "Also build the GPU pipelines",
                    "Slow: about 20 minutes on 16 threads, hours after a translator update. They belong to this graphics card and driver.",
                );
                ui.add_space(20.0);
                ui.label(RichText::new("Default launch arguments").font(theme::strong(14.0)).color(theme::white()));
                note(ui, "Added to victory run, for example --strict. Arguments for the game itself go after --.");
                ui.add_space(6.0);
                let w = ui.available_width();
                theme::field(ui, &mut self.saved.launch_args, "--strict -- -title-argument", w, None);
            },
        );
    }

    fn install_folder_card(&mut self, ui: &mut Ui) {
        let running = self.any_job_running();
        section(
            ui,
            "Install folder",
            None,
            "Projects are downloaded and built here. Each one takes several GB, so a big drive is best.",
            |ui| {
                ui.add(Label::new(RichText::new(workspace().display().to_string()).font(theme::mono(12.5)).color(theme::blush())).truncate());
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if theme::button_ex(ui, Look::Secondary, Size::Normal, Some(glyph::FOLDER), "Change folder", !running, false).clicked() {
                        if let Some(d) = rfd::FileDialog::new().set_title("Where projects are downloaded and built").pick_folder() {
                            self.choose_install_dir(d.join("Mandyhub"));
                        }
                    }
                    if !self.saved.install_dir.is_empty()
                        && theme::button_ex(ui, Look::Ghost, Size::Normal, None, "Use the default folder", !running, false).clicked()
                    {
                        self.choose_install_dir(default_workspace());
                    }
                });
            },
        );
    }

    fn pictures_card(&mut self, ui: &mut Ui) {
        section(
            ui,
            "Background pictures",
            None,
            "Select My slideshow to cycle through JPG and PNG files from this folder. Restart after adding pictures.",
            |ui| {
                let dir = slides::folder();
                ui.add(Label::new(RichText::new(dir.display().to_string()).font(theme::mono(12.5)).color(theme::blush())).truncate());
                ui.add_space(10.0);
                if theme::button(ui, Look::Secondary, Some(glyph::FOLDER), "Open the folder").clicked() {
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                }
            },
        );
    }

    fn switches_card(&mut self, ui: &mut Ui) {
        section(ui, "Default launch switches", None, "Used by projects that inherit these switches. Enter one VICTORY_NAME=value per line.", |ui| {
            let w = ui.available_width();
            ui.add(
                egui::TextEdit::multiline(&mut self.saved.extra_env)
                    .font(theme::mono(12.5))
                    .text_color(theme::white())
                    .hint_text(RichText::new("VICTORY_NAME=value").color(theme::faint()))
                    .desired_rows(3)
                    .desired_width(w - 28.0)
                    .margin(Margin::symmetric(14.0, 10.0)),
            );
        });
    }

    fn about_card(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        use crate::updater::{State, RELEASES};
        let busy = self.any_job_running();
        let card_start = ui.next_widget_position();
        section(ui, "Launcher updates", None, concat!("PalmVI ", env!("CARGO_PKG_VERSION")), |ui| {
            match &self.updater.state {
                State::Idle => {}
                State::Checking => note(ui, "Checking GitHub for updates…"),
                State::Current => note(ui, "You’re on the latest release."),
                State::Available(release) => note(ui, &format!("{} is available.", release.tag_name)),
                State::Downloading => note(ui, "Downloading and verifying the update…"),
                State::Downloaded(update) => {
                    if let Some(error) = &self.updater.restart_error {
                        wrapped(ui, error, theme::bad());
                    } else {
                        wrapped(ui, "Verified update ready.", theme::blush());
                    }
                    ui.horizontal_wrapped(|ui| {
                        if theme::button_ex(ui, Look::Primary, Size::Normal, Some(glyph::SYNC), "Restart to apply", !busy, false).clicked() {
                            self.updater.restart_requested = true;
                        }
                        if theme::button(ui, Look::Secondary, Some(glyph::FOLDER), "Open download folder").clicked() {
                            if let Some(folder) = update.path.parent() {
                                let _ = std::process::Command::new("explorer").arg(folder).spawn();
                            }
                        }
                    });
                }
                State::Failed(error) => wrapped(ui, error, theme::bad()),
            }
            ui.horizontal_wrapped(|ui| {
                match self.updater.state {
                    State::Available(_) => {
                        if theme::button_ex(ui, Look::Primary, Size::Normal, Some(glyph::DOWNLOAD), "Update and restart", !busy, false).clicked() {
                            self.updater.download(ctx);
                        }
                    }
                    _ => {}
                }
                let ready = !matches!(self.updater.state, State::Checking | State::Downloading);
                if theme::button_ex(ui, Look::Secondary, Size::Normal, Some(glyph::SYNC), "Check for update", ready, false).clicked() {
                    self.updater.check(ctx);
                }
                if theme::button(ui, Look::Ghost, Some(glyph::OPEN), "Release notes").clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(RELEASES));
                }
            });
        });
        let scroll = ctx.data_mut(|data| data.remove_temp::<bool>(egui::Id::new("scroll-to-launcher-updates")));
        if scroll.unwrap_or(false) {
            ui.scroll_to_rect(egui::Rect::from_min_size(card_start, egui::Vec2::ZERO), Some(Align::TOP));
        }
        ui.add_space(8.0);
        self.credits_card(ui);
    }

    fn open_launcher_updates(&mut self, ctx: &egui::Context) {
        self.studio.settings_tab = studio::SettingsPage::Updates;
        self.studio.settings_query.clear();
        self.view = View::Settings;
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("scroll-to-launcher-updates"), true));
    }

    fn credits_card(&self, ui: &mut Ui) {
        section(ui, "PalmVI credits", None, "", |ui| {
            wrapped(
                ui,
                "PalmVI grew out of Mandyhub by Zettrox. Discover uses project data from BuildWatch. The projects are their authors' work, built on VIctory by Marvisak and its contributors.",
                theme::blush(),
            );
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to("ellion369", "https://github.com/ellion369");
                note(ui, "Launcher redesign");
            });
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to("TheGameOnAddict", "https://github.com/TheGameOnAddict");
                note(ui, "Save picker, checkpoints, project settings, notes, build tracking, and compatibility improvements");
            });
            ui.hyperlink_to("Check out PentatonicPiarucu’s launcher", "https://www.viportlive.com/");
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to("dazacode", "https://github.com/dazacode/vilauncher/pull/13");
                note(ui, "Git submodules and WinGet setup");
            });
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to("Louisreed", "https://github.com/dazacode/vilauncher/pull/11");
                note(ui, "Agility SDK checksum handling in VILauncher");
            });
            ui.collapsing("Notices and licenses", |ui| {
                ui.label(include_str!("../NOTICE"));
                for (label, text) in [
                    ("GNU General Public License", include_str!("../LICENSE")),
                    ("Big Shoulders Display font license", include_str!("../fonts/OFL-BigShouldersDisplay.txt")),
                    ("Josefin Sans font license", include_str!("../fonts/OFL-JosefinSans.txt")),
                ] {
                    ui.collapsing(label, |ui| { ui.label(text); });
                }
            });
            wrapped(ui, "No game files are included or downloaded: you need your own copy of the game.", theme::faint());
            wrapped(ui, "Display type: Josefin Sans and Big Shoulders Display, under the SIL Open Font License.", theme::faint());
            ui.add_space(10.0);
            if theme::button(ui, Look::Secondary, Some(glyph::OPEN), "Open BuildWatch").clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(crate::BUILDWATCH_SITE));
            }
        });
    }

    fn continue_play(&mut self, ctx: &egui::Context, project: Project) {
        if project.runs_standalone() {
            self.start(ctx, project, Kind::Play(crate::saves::LaunchSave::Continue));
        } else {
            self.prepare_save_picker(project,false);
        }
    }

    fn prepare_save_picker(&mut self,project:Project,settings_only:bool){
        let mut picker=self.project_save_picker(project);
        if let Some((_,choice))=self.saved.save_choices.get(&project_key(&picker.project.repo)){picker.select(choice);}
        picker.settings_only=settings_only;self.save_picker=Some(picker);
    }
    fn open_save_settings(&mut self,project:Project){self.prepare_save_picker(project,true);}

    fn project_save_picker(&self, project: Project) -> SavePicker {
        let (args, switches) = self.saved.launch_overrides(&project.repo);
        let from_args = args.iter().take_while(|arg| arg.as_str() != "--");
        let overrides = switches.lines().chain(from_args.map(|arg| arg.strip_prefix("--set=").unwrap_or(arg)));
        let roots = overrides.filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            let value = value.trim().trim_matches('"');
            (key.trim().eq_ignore_ascii_case("VICTORY_DATA_DIR") && !value.is_empty())
                .then(|| crate::project_script_root(&project).join(value))
        }).collect();
        let names = self.all_projects().into_iter().map(|source| {
            (crate::slug(&source.repo).to_ascii_lowercase(), source.name)
        }).collect();
        SavePicker::with_roots(project, roots, names)
    }

    /// The open dialog, if any: add a repo, uninstall, or move the install folder.
    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(studio::RemoveRepo { repo, opened_at, installed }) = self.studio.confirm_remove_repo.clone() {
            let project = self.all_projects().into_iter().find(|p| p.repo == repo);
            if let Some(p) = project.filter(|p| self.can_remove_repo(p)
                && installed_for_actions(p, self.state_of(&repo).as_ref()) == installed) {
                let ((remove, cancel), dismissed) = theme::modal(ctx, "remove-library-entry", opened_at, 440.0, |ui| {
                    theme::title(ui, "Remove repo?", 34.0, 440.0);
                    let name = self.display_name(&p);
                    let message = if installed {
                        format!("Remove {name} from your library? Its installed files, saved profile, and checkpoints will stay on this PC.")
                    } else {
                        format!("Remove {name} from your library? Saved profiles and checkpoints stay available if you add it again.")
                    };
                    wrapped(ui, &message, theme::blush());
                    ui.horizontal(|ui| (
                        theme::button(ui, Look::DangerSolid, Some(glyph::DELETE), "Remove repo").clicked(),
                        theme::button(ui, Look::Ghost, None, "Cancel").clicked(),
                    )).inner
                });
                if remove {
                    if !installed && installed_for_actions(&p, None) {
                        self.check_repo(ctx, &p, false);
                    } else {
                        self.forget_library_entry(&repo);
                    }
                }
                if remove || cancel || dismissed { self.studio.confirm_remove_repo = None; }
            } else {
                self.studio.confirm_remove_repo = None;
            }
            return;
        }
        if let Some((job, opened_at)) = self.expanded_log.clone() {
            if self.screenshot_projects.is_none() {
                let screen = ctx.screen_rect();
                let (_, dismissed) = theme::modal(ctx, "expanded-live-log", opened_at, screen.width() - 100.0, |ui| {
                    ui.heading("Expanded live log");
                    self.log_viewer(ui, &job, (screen.height() - 240.0).max(200.0), true);
                });
                if dismissed { self.expanded_log = None; }
                return;
            }
            self.expanded_log = None;
        }
        let now = ctx.input(|i| i.time);
        let (running, import_error) = {
            let job = self.job.lock().unwrap();
            (job.running, job.import_error.clone())
        };
        let other_open = self.add_repo.is_some() || self.confirm_uninstall.is_some() || self.pending_move.is_some()
            || self.save_picker.is_some() || self.play_preset_picker.is_some() || import_error.is_some();
        if !other_open && self.native_setup.is_none() && self.screenshot_projects.is_none()
            && self.saved.project_launch.values().any(|p| p.pending_setup) {
            let projects = self.all_projects();
            if let Some(key) = self.saved.project_launch.iter().find(|(_,p)| p.pending_setup).map(|(k,_)|k.clone()) {
                let profile = self.saved.project_launch.get_mut(&key).unwrap();
                profile.pending_setup = false;
                if let Some(project) = projects.into_iter().find(|p| project_key(&p.repo)==key) {
                    if crate::nvidia_rt::supported(&crate::project_script_root(&project)) {
                        let revision = crate::installed_revision(&project.repo);
                        self.native_setup = Some(NativeSetup {project, revision, draft: profile.clone()});
                        profile.pending_setup = true;
                    } else if !project.runs_standalone() {
                        let review = PlayPresetPicker::after_project_update(&project,&self.saved.launch_presets,Some(profile));
                        self.play_preset_picker = review.or_else(|| {
                            let picker=PlayPresetPicker::rescan(&project,&self.saved.launch_presets,profile);
                            picker.has_scripts().then_some(picker)
                        });
                    }
                }
                ctx.request_repaint();
            }
        }
        let open = other_open || self.native_setup.is_some() || self.play_preset_picker.is_some();
        if open && !self.modal_was_open {
            self.modal_at = now;
        }
        self.modal_was_open = open;
        let t0 = self.modal_at;
        if !other_open && self.screenshot_projects.is_none() {
            if let Some(mut setup)=self.native_setup.take() {
                match setup.show(ctx,t0,self.saved.default_graphics(),&self.saved.launch_args,&self.saved.extra_env) {
                    Some(save)=>{
                        let profile=self.saved.project_launch.entry(project_key(&setup.project.repo)).or_default();
                        if save {
                            profile.graphics=setup.draft.graphics;
                            profile.args=setup.draft.args;
                            profile.switches=setup.draft.switches;
                            profile.nvidia_plain=setup.draft.nvidia_plain;
                            profile.selected_preset=setup.draft.selected_preset;
                        }
                        profile.pending_setup=crate::installed_revision(&setup.project.repo)!=setup.revision;
                        profile.nvidia_reviewed_revision=setup.revision;
                    }
                    None=>self.native_setup=Some(setup),
                }
            }
        }

        if let Some(mut picker) = self.save_picker.take() {
            let alias = self.screenshot_alias(&picker.project.repo).map(|(name, _)| name);
            let ready = self.blocking_job(&picker.project.repo, false).is_none() && self.files_ok();
            let (action, dismissed) = picker.show(ctx, t0, ready, alias.as_deref());
            match action {
                save_picker::Action::Launch(choice) if !dismissed => {
                    if self.screenshot_projects.is_none(){self.saved.save_choices.insert(project_key(&picker.project.repo),(picker.selection_name(),choice.clone()));}
                    if !picker.settings_only{self.start(ctx, picker.project, Kind::Play(choice));}
                }
                save_picker::Action::Keep if !dismissed => self.save_picker = Some(picker),
                _ => {}
            }
        }

        if let Some(mut picker) = self.play_preset_picker.take() {
            let (accepted, dismissed) = picker.show(ctx, t0);
            if !dismissed {
                if accepted && self.blocking_job(&picker.project.repo, picker.settings_only).is_none() {
                    let settings_only = picker.settings_only;
                    let revision = picker.revision.clone();
                    let (project, preset) = picker.into_choice();
                    let key = project_key(&project.repo);
                    let launch = self.saved.project_launch.entry(key.clone()).or_default();
                    if let Some(preset) = preset {
                        if let Err(error) = launch_presets::apply_to_profile(&mut self.saved.launch_presets, launch, &key, preset) {
                            self.project_jobs.get(&project.repo).unwrap_or(&self.job).lock().unwrap().log.push(format!("Could not apply launch preset: {error}"));
                            self.show_log = true;
                            return;
                        }
                    } else {
                        // Keep the exact switches already in the profile, even if the old script changed or disappeared.
                        if self.saved.launch_presets.iter().any(|p| p.repo_script.is_some() && Some(&p.name) == launch.selected_preset.as_ref()) {
                            launch.selected_preset = None;
                        }
                        launch.confirmed_repo_script = None;
                    }
                    launch.preset_choice_confirmed = true;
                    launch.reviewed_script_revision = revision;
                    if !settings_only { self.continue_play(ctx, project); }
                    ctx.request_repaint();
                } else {
                    self.play_preset_picker = Some(picker);
                }
            }
        }

        if let Some(mut add) = self.add_repo.take() {
            let mut keep = true;
            let (_, dismissed) = theme::modal(ctx, "add-repo", t0, 460.0, |ui| {
                theme::caps(ui, "Project library", 11.5, theme::lilac());
                theme::title(ui, "Import project", 36.0, 460.0);
                note(ui, "Add a Rust project by Git URL or import a prebuilt ZIP.");
                ui.add_space(14.0);
                let w = ui.available_width();
                if let Some(tab)=studio::widgets::tabs(ui,&[(0,"Git repository".into()),(1,"Build ZIP".into())],usize::from(add.zip)){add.zip=tab==1;add.focus=!add.zip;add.error=None;}
                if add.zip{
                    note(ui,"Choose a ZIP containing the compiled program and its supporting files.");
                    button_row(ui,|ui|{
                        if theme::button_ex(ui,Look::Primary,Size::Normal,Some(glyph::FOLDER),"Choose build ZIP…",!running,false).clicked(){
                            if let Some(path)=rfd::FileDialog::new().add_filter("Build ZIP",&["zip"]).pick_file(){self.import_build_zip(ctx,path);keep=false;}
                        }
                        if ui.button("Cancel").clicked(){keep=false;}
                    });
                    return;
                }
                let field = theme::field(ui, &mut add.link, "https://git.example.com/owner/project.git", w, Some(glyph::LINK));
                note(ui, "Paste a clone URL from GitHub, Codeberg, or another Git host.");
                if add.focus {
                    field.request_focus();
                    add.focus = false;
                }
                if field.changed() {
                    add.error = None;
                }
                let mut submit = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if let Some(e) = &add.error {
                    ui.add_space(2.0);
                    wrapped(ui, e, theme::bad());
                }
                ui.add_space(14.0);
                theme::callout(ui, theme::warn(), glyph::WARNING, |ui| {
                    wrapped(
                        ui,
                        "PalmVI downloads, builds and runs this repo's code on your PC. Add only repos from people you trust: fake repos with malware exist.",
                        theme::blush(),
                    );
                });
                ui.add_space(20.0);
                button_row(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if theme::button(ui, Look::Primary, Some(glyph::ADD), "Import repo link").clicked() {
                        submit = true;
                    }
                    if theme::button(ui, Look::Ghost, None, "Cancel").clicked() {
                        keep = false;
                    }
                });
                if submit {
                    match parse_git_repo(&add.link) {
                        Some(repo) => {
                            self.add_custom(repo);
                            keep = false;
                        }
                        None => add.error = Some("Enter an HTTPS, HTTP, SSH, or Git clone URL without embedded credentials.".into()),
                    }
                }
            });
            if keep && !dismissed {
                self.add_repo = Some(add);
            }
        }

        if let Some(error) = import_error {
            let (close, dismissed) = theme::modal(ctx, "zip-import-error", t0, 440.0, |ui| {
                theme::title(ui, "Build import failed", 34.0, 440.0);
                wrapped(ui, &error, theme::bad());
                theme::button(ui, Look::Primary, None, "Close").clicked()
            });
            if close || dismissed {
                self.job.lock().unwrap().import_error = None;
            }
        }

        if let Some(repo) = self.confirm_uninstall.clone() {
            let project = self.all_projects().into_iter().find(|p| p.repo == repo);
            let name = self.screenshot_alias(&repo).map(|(name, _)| name)
                .unwrap_or_else(|| project.as_ref().map_or_else(|| repo.clone(), |p| p.name.clone()));
            let mut close = false;
            let (_, dismissed) = theme::modal(ctx, "uninstall", t0, 440.0, |ui| {
                theme::caps(ui, "Uninstall", 11.5, theme::bad());
                theme::title(ui, &name, 40.0, 440.0);
                wrapped(ui, "PalmVI will remove this project’s installed files and managed cache, including shaders and pipelines. Your saves and checkpoints stay.", theme::blush());
                ui.add_space(20.0);
                button_row(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if theme::button(ui, Look::DangerSolid, Some(glyph::DELETE), "Uninstall").clicked() {
                        if let Some(p) = project.clone() {
                            self.start(ctx, p, Kind::Uninstall);
                        }
                        close = true;
                    }
                    if theme::button(ui, Look::Ghost, None, "Cancel").clicked() {
                        close = true;
                    }
                });
            });
            if close || dismissed {
                self.confirm_uninstall = None;
            }
        }

        if let Some((old, new)) = self.pending_move.clone() {
            let ready = !self.any_job_running();
            let mut close = false;
            let (_, dismissed) = theme::modal(ctx, "move", t0, 520.0, |ui| {
                theme::caps(ui, "Install folder", 11.5, theme::lilac());
                theme::title(ui, "Move installed projects?", 40.0, 520.0);
                wrapped(ui, "Your installed projects and their saves are in the old folder. Moving them to another drive can take a while.", theme::blush());
                ui.add_space(10.0);
                ui.add(Label::new(RichText::new(format!("From  {}", old.display())).font(theme::mono(12.0)).color(theme::faint())).truncate());
                ui.add(Label::new(RichText::new(format!("To    {}", new.display())).font(theme::mono(12.0)).color(theme::white())).truncate());
                ui.add_space(20.0);
                button_row(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if theme::small(ui, Look::Primary, None, "Move them", ready).clicked() {
                        self.apply_install_dir(&new);
                        self.start_move(ctx, old.clone(), new.clone());
                        close = true;
                    }
                    if theme::small(ui, Look::Secondary, None, "Don't move them", ready).clicked() {
                        self.apply_install_dir(&new);
                        close = true;
                    }
                    if theme::button(ui, Look::Ghost, None, "Cancel").clicked() {
                        close = true;
                    }
                });
            });
            if close || dismissed {
                self.pending_move = None;
            }
        }
    }

    fn stop_button(ui: &mut Ui, job: &crate::JobHandle) {
        let enabled = job.lock().unwrap().can_stop_player();
        if enabled { ui.ctx().request_repaint_after(std::time::Duration::from_millis(500)); }
        let stop = theme::small(ui, Look::Danger, Some(glyph::STOP), "Stop", enabled);
        #[cfg(windows)]
        if stop.on_hover_text("Force close this project's player or shader warm-up").clicked() {
            let mut state = job.lock().unwrap();
            let mut requested = false;
            let mut errors = Vec::new();
            for process in state.player_processes.iter().filter(|process| process.is_running()) {
                match process.stop() {
                    Ok(()) => requested = true,
                    Err(error) => errors.push(error),
                }
            }
            if requested {
                state.stopped = state.running;
                state.log.push("Stop requested for this project's player processes.".into());
            }
            for error in errors {
                state.log.push(format!("Could not stop the player process: {error}"));
            }
            ui.ctx().request_repaint();
        }
        #[cfg(not(windows))]
        let _ = stop;
    }

    fn open_add_repo(&mut self) {
        self.add_repo = Some(AddRepo { zip:false, link: String::new(), error: None, focus: true });
    }

    /// Puts a repo added by link at the top of the list and opens its page.
    fn add_custom(&mut self, repo: String) {
        let name = repo.split('/').next_back().unwrap_or(&repo).trim_end_matches(".git").to_string();
        self.saved.custom.retain(|p| p.repo != repo);
        self.saved.custom.insert(
            0,
            Project {
                name,
                repo: repo.clone(),
                branch: None,
                gpu: Vec::new(),
                fps: None,
                render: None,
                verified: false,
                summary: String::new(),
                custom: true,
                local_exe: None,
                archive_exe: None,
            },
        );
        self.saved.selected = Some(repo);
        self.view = View::Projects;
    }

    fn pick_game_folder(&mut self) {
        if let Some(d) = rfd::FileDialog::new().set_title("The folder with your game files").pick_folder() {
            self.saved.game_dir = d.display().to_string();
            self.files.clear();
        }
    }

}
