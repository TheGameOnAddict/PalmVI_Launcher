//! PalmVI workspace navigation. Project actions use the same jobs and dialogs as the profile.
use super::*;
use egui::{pos2, Rect};
use serde::{Deserialize, Serialize};

mod appearance;
use appearance::Artwork;
pub(crate) use appearance::{Appearance, MIDNIGHT};

#[derive(Default)]
pub(crate) struct Studio {
    pub(super) settings_tab: SettingsPage,
    pub(super) settings_query: String,
    library_filter: usize,
    discover_az: bool,
    discover_search: String,
    library_sort: LibrarySort,
    artwork: Artwork,
    specs_open: bool,
    pub(super) confirm_remove_repo: Option<RemoveRepo>,
    history: history::History,
}
mod history;
struct DraggedPin(String);

#[derive(Clone)]
pub(super) struct RemoveRepo {
    pub repo: String,
    pub opened_at: f64,
    pub installed: bool,
}

mod quick;
mod settings;
pub(super) use settings::SettingsPage;
#[cfg(test)]
pub(super) mod tests;
pub(super) mod widgets;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
enum LibrarySort {
    #[default]
    Recent,
    Name,
    HighestFps,
    LowestFps,
}

impl LibrarySort {
    fn label(self) -> &'static str {
        match self {
            Self::Recent => "Recent",
            Self::Name => "A–Z",
            Self::HighestFps => "Highest FPS",
            Self::LowestFps => "Lowest FPS",
        }
    }
}

struct LibraryColumns {
    status: Option<(f32, f32)>,
    fps: f32,
}

impl LibraryColumns {
    fn new(width: f32) -> Self {
        let fps = width - 232.0;
        let last_played = fps - 125.0;
        let status = (last_played * 0.71).min(last_played - 96.0);
        Self {
            status: (width >= 800.0).then_some((status, last_played)),
            fps,
        }
    }
}

fn view_name(view: View) -> &'static str {
    match view {
        View::Projects => "Project profile",
        View::Settings => "Global settings",
        View::Library => "Library",
        View::Saves => "Saves",
        View::Presets => "Presets",
        View::Discover => "Discover",
        View::Activity => "Activity",
        View::System => "Your system",
    }
}

impl App {
    pub(super) fn draw_workspace(&mut self, ctx: &egui::Context) {
        self.saved.appearance.apply(ctx);
        self.studio.artwork.prepare(
            ctx,
            &self.saved.appearance,
            self.screenshot_projects.is_some(),
        );
        let screen = ctx.screen_rect();
        let background = ctx.layer_painter(egui::LayerId::background());
        background.rect_filled(screen, 0.0, theme::bg());
        let rect = screen;
        if self.saved.appearance.slideshow()
            && self.screenshot_projects.is_none()
            && self.slides.ready(ctx)
        {
            theme::set_wall_glass(None);
            self.slides
                .paint_in(&background, rect, ctx.input(|i| i.time) as f32, theme::bg());
            if !self.any_job_running() {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        } else {
            self.studio.artwork.wall(&background, rect);
        }

        egui::SidePanel::left("workspace-rail")
            .exact_width(if ctx.screen_rect().width() < 1150.0 {
                208.0
            } else {
                224.0
            })
            .resizable(false)
            .frame(Frame::none().inner_margin(Margin {
                left: 17.0,
                right: 17.0,
                top: 24.0,
                bottom: 3.0,
            }))
            .show(ctx, |ui| {
                let rail = Rect::from_min_max(
                    screen.min,
                    pos2(ui.max_rect().right() + 17.0, screen.bottom()),
                );
                ui.painter()
                    .add(theme::glass_surface(rail, 0.0, theme::deep()));
                self.workspace_rail(ui, ctx);
            });
        egui::TopBottomPanel::top("workspace-header")
            .exact_height(60.0)
            .frame(Frame::none().inner_margin(Margin::symmetric(22.0, 0.0)))
            .show(ctx, |ui| {
                ui.painter().add(theme::glass_surface(
                    ui.max_rect().expand2(vec2(22.0, 0.0)),
                    0.0,
                    theme::deep(),
                ));
                ui.horizontal_centered(|ui| {
                    for (view, icon) in [
                        (View::Library, '\u{E8F1}'),
                        (View::Saves, '\u{E74E}'),
                        (View::Discover, '\u{E707}'),
                        (View::Activity, '\u{E9EC}'),
                    ] {
                        let active =
                            self.view == view || (view == View::Library && self.view == View::Projects)
                                || (view == View::Activity && self.view == View::Presets);
                        let count = if view == View::Library {
                            Some(self.library_projects().len())
                        } else if view == View::Activity {
                            Some(
                                self.project_jobs
                                    .0
                                    .values()
                                    .filter(|j| j.lock().unwrap().running)
                                    .count(),
                            )
                        } else {
                            None
                        };
                        let label = view_name(view);
                        if widgets::nav_item(ui, label, icon, active, count).clicked() {
                            self.view = view;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let private = self.screenshot_projects.is_some();
                        if widgets::sharing_button(ui, private).clicked() {
                            self.screenshot_projects = (!private)
                                .then(|| self.all_projects().into_iter().map(|p| p.repo).collect());
                            self.studio.history.close();
                        }
                        ui.add_space(12.0);
                        if self.hardware.header(ui) {
                            self.studio.specs_open = true;
                        }
                    });
                })
            });
        egui::CentralPanel::default()
            .frame(Frame::none())
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                Frame::none()
                    .inner_margin(Margin::symmetric(
                        if rect.width() < 840.0 {
                            16.0
                        } else if self.view == View::Library || self.view == View::Discover {
                            34.0
                        } else {
                            (rect.width() * 0.048).min(62.0)
                        },
                        26.0,
                    ))
                    .show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        match self.view {
                            View::Projects => self.page(ui, ctx, self.selected_project()),
                            View::Library | View::Discover => self.catalog(ui, ctx),
                            View::Saves => self.save_manager_page(ui, ctx),
                            View::Settings => self.settings_page(ui, ctx),
                            View::Activity | View::Presets => {
                                let index = usize::from(self.view == View::Presets);
                                if let Some(tab) = theme::segmented(ui, "activity-presets-tabs", &["Activity", "Presets"], Some(index), Some(238.0)) {
                                    self.view = if tab == 0 { View::Activity } else { View::Presets };
                                }
                                ui.add_space(12.0);
                                if self.view == View::Activity { self.activity_page(ui); }
                                else { launch_presets::manager::show(ui, &mut self.saved); }
                            }
                            View::System => {
                                egui::ScrollArea::vertical().show(ui, |ui| self.hardware.show(ui));
                            }
                        }
                    });
            });
        if self.studio.specs_open {
            egui::Window::new("Your system")
                .id(egui::Id::new("header-hardware"))
                .open(&mut self.studio.specs_open)
                .collapsible(false)
                .resizable(false)
                .default_width(370.0)
                .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ctx, |ui| self.hardware.show(ui));
        }
    }

    fn save_manager_page(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        theme::title(ui, "Save manager", 34.0, ui.available_width());
        let mut projects = self.library_projects();
        if projects.is_empty() {
            projects = self.all_projects();
        }
        projects.sort_by_cached_key(|project| self.display_name(project).to_lowercase());
        let find_project = |repo: &str| projects.iter().find(|project| project.repo == repo);
        let current = self.save_manager.as_ref()
            .and_then(|picker| find_project(&picker.project.repo))
            .or_else(|| self.saved.selected.as_deref().and_then(find_project))
            .or_else(|| projects.first());
        let Some(mut project) = current.cloned() else {
            note(ui, "Import a project to manage its saves.");
            return;
        };
        let private = self.screenshot_projects.is_some();
        let rescan = ui.horizontal_wrapped(|ui| {
            ui.label("Project");
            let name = self.display_name(&project);
            let picker = ui.add_sized(
                [ui.available_width().clamp(128.0, 280.0), theme::CONTROL_H],
                egui::Button::new(format!("{name}  ▾")).truncate(),
            ).on_hover_text("Choose another project");
            let popup = ui.make_persistent_id("save-manager-build");
            let query_id = popup.with("search");
            if picker.clicked() {
                ui.memory_mut(|memory| memory.toggle_popup(popup));
                ui.data_mut(|data| data.remove::<String>(query_id));
            }
            egui::popup_below_widget(ui, popup, &picker, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                ui.set_width(picker.rect.width());
                let mut query = ui.data(|data| data.get_temp::<String>(query_id)).unwrap_or_default();
                if projects.len() > 5 && !private {
                    let field = theme::field(ui, &mut query, "Find a project…", ui.available_width(), Some(glyph::SEARCH));
                    if picker.clicked() {
                        field.request_focus();
                    }
                    ui.data_mut(|data| data.insert_temp(query_id, query.clone()));
                }
                let query = if private { "" } else { query.trim() }.to_lowercase();
                egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                    let mut matches = false;
                    for candidate in &projects {
                        let name = self.display_name(candidate);
                        if !name.to_lowercase().contains(&query) && !candidate.repo.to_lowercase().contains(&query) {
                            continue;
                        }
                        matches = true;
                        if ui.selectable_label(candidate.repo == project.repo, name).clicked() {
                            project = candidate.clone();
                            ui.memory_mut(|memory| memory.close_popup());
                        }
                    }
                    if !matches {
                        note(ui, "No projects match your search.");
                    }
                });
            });
            theme::button(ui, Look::Secondary, Some(glyph::REFRESH), "Scan for saves").clicked()
        }).inner;
        let changed = self.save_manager.as_ref().is_none_or(|picker| picker.project.repo != project.repo);
        if changed {
            let mut picker = self.project_save_picker(project.clone());
            picker.manage();
            self.save_manager = Some(picker);
        } else if rescan {
            let refreshed = self.project_save_picker(project.clone());
            if let Some(picker) = &mut self.save_manager {
                picker.refreshed(refreshed);
                picker.scan_complete();
            }
        }
        let name = private.then(|| self.display_name(&project));
        ui.add_space(12.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::card(ui, 16.0, |ui| {
                if let Some(picker) = &mut self.save_manager { picker.contents(ui, ctx, false, name.as_deref()); }
            });
        });
    }

    pub(super) fn display_name(&self, p: &Project) -> String {
        self.screenshot_alias(&p.repo)
            .map_or_else(|| p.name.clone(), |a| a.0)
    }
    fn select_profile(&mut self, repo: &str) {
        if self.view != View::Projects {
            self.shown = None;
        }
        self.saved.selected = Some(repo.to_owned());
        self.view = View::Projects;
    }
    fn pin_project(&mut self, repo: &str) {
        if self.saved.pinned.iter().any(|r| r == repo) {
            self.saved.pinned.retain(|r| r != repo);
        } else {
            self.saved.pinned.push(repo.to_owned());
            if let Some(p) = self
                .all_projects()
                .into_iter()
                .find(|p| p.repo == repo && !p.custom)
            {
                if !self.saved.known_projects.iter().any(|q| q.repo == repo) {
                    self.saved.known_projects.push(p);
                }
            }
        }
    }

    fn workspace_rail(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            widgets::palm(ui);
            ui.label(
                RichText::new("Palm")
                    .font(theme::deco(35.0))
                    .color(theme::white()),
            );
            ui.label(
                RichText::new("VI")
                    .font(theme::deco(35.0))
                    .color(theme::pink()),
            );
        });
        ui.add_space(4.0);
        if ui
            .add_enabled_ui(self.screenshot_projects.is_none(), |ui| {
                ui.add_sized(
                    [ui.available_width(), 37.0],
                    egui::Button::new(
                        RichText::new("+   Import Repo / ZIP")
                            .font(theme::strong(14.0))
                            .color(theme::action_text()),
                    )
                    .fill(theme::pink())
                    .rounding(7.0),
                )
            })
            .inner
            .clicked()
        {
            self.open_add_repo();
        }
        ui.add_space(7.0);
        let projects = self.all_projects();
        let mut recent: Vec<_> = projects
            .iter()
            .filter_map(|p| {
                self.state_of(&p.repo)?
                    .activity?
                    .last_run
                    .map(|time| (time, p))
            })
            .collect();
        recent.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
        recent.dedup_by(|a, b| a.1.repo == b.1.repo);
        let last = recent.first().map(|(_, p)| (*p).clone());
        let footer = if last.is_some() { 179.0 } else { 83.0 };
        let height = (ui.available_height() - footer).max(50.0);
        let list_start = ui.painter().add(egui::Shape::Noop);
        let out = egui::ScrollArea::vertical()
            .id_salt("rail-projects")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    theme::caps(ui, "Pinned projects", 10.0, theme::muted());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.link("View all").clicked() {
                            self.view = View::Library;
                            self.studio.library_filter = 1;
                        }
                    });
                });
                let pins: Vec<_> = self
                    .saved
                    .pinned
                    .iter()
                    .filter_map(|r| projects.iter().find(|p| p.repo == *r))
                    .collect();
                if pins.is_empty() {
                    note(ui, "Pin a project in Library.");
                }
                let reorderable = pins.len() > 1;
                for (index, p) in pins.iter().enumerate() {
                    let row = self.rail_project(ui, p, None, reorderable);
                    if !reorderable { continue; }
                    if row.drag_started() {
                        row.dnd_set_drag_payload(DraggedPin(p.repo.clone()));
                    }
                    if let Some(dragged) = row.dnd_hover_payload::<DraggedPin>() {
                        if dragged.0 != p.repo {
                            let after = ui.input(|i| i.pointer.hover_pos().is_some_and(|pos| pos.y >= row.rect.center().y));
                            let y = if after { row.rect.bottom() } else { row.rect.top() };
                            ui.painter().hline(row.rect.x_range(), y, Stroke::new(2.0_f32, theme::pink()));
                            if row.dnd_release_payload::<DraggedPin>().is_some() {
                                self.move_pin(&dragged.0, &p.repo, after);
                            }
                        }
                    }
                    row.context_menu(|ui| {
                        if ui.add_enabled(index > 0, egui::Button::new("Move up")).clicked() {
                            self.move_pin(&p.repo, &pins[index - 1].repo, false);
                            ui.close_menu();
                        }
                        if ui.add_enabled(index + 1 < pins.len(), egui::Button::new("Move down")).clicked() {
                            self.move_pin(&p.repo, &pins[index + 1].repo, true);
                            ui.close_menu();
                        }
                    });
                    row.on_hover_text("Drag to reorder, or right-click for move options.");
                }
                if egui::DragAndDrop::has_payload_of_type::<DraggedPin>(ui.ctx()) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    let clip = ui.clip_rect();
                    if let Some(pos) = ui.input(|i| i.pointer.hover_pos()).filter(|pos| clip.contains(*pos)) {
                        let speed = ((24.0 - (pos.y - clip.top())).max(0.0)
                            - (24.0 - (clip.bottom() - pos.y)).max(0.0)) * 10.0;
                        if speed != 0.0 {
                            ui.scroll_with_delta(vec2(0.0, speed * ui.input(|i| i.stable_dt.min(0.05))));
                            ui.ctx().request_repaint();
                        }
                    }
                }
                ui.add_space(7.0);
                theme::caps(ui, "Recently played", 10.0, theme::muted());
                for (time, p) in &recent {
                    let played = crate::build_activity::local_time(*time);
                    self.rail_project(ui, p, played.as_deref(), false);
                }
            });
        widgets::fade_edges(ui, list_start, out.inner_rect, 23.0, 30.0);
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let icon_size = vec2(24.0, 22.0);
                let icon_gap = 8.0;
                let ok = self.files_ok();
                theme::dot(ui, if ok { theme::good() } else { theme::bad() });
                let folder = if self.screenshot_projects.is_some() {
                    "Hidden in sharing mode"
                } else {
                    &self.saved.game_dir
                };
                let label_width =
                    (ui.available_width() - 2.0 * icon_size.x - icon_gap - 6.0).max(24.0);
                if ui
                    .add_sized(
                        vec2(label_width, icon_size.y),
                        egui::Label::new(if ok {
                            "Game files ready"
                        } else {
                            "Choose game folder"
                        })
                        .truncate()
                        .sense(Sense::click()),
                    )
                    .on_hover_text(folder)
                    .clicked()
                    && self.screenshot_projects.is_none()
                {
                    self.pick_game_folder();
                }
                let info = ui
                    .add(
                        egui::Button::new(RichText::new('\u{E946}').font(theme::glyphs(14.0)))
                            .min_size(icon_size)
                            .frame(false),
                    )
                    .on_hover_ui(|ui| self.status_legend(ui));
                egui::popup_below_widget(
                    ui,
                    info.id,
                    &info,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| self.status_legend(ui),
                );
                if info.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(info.id));
                }
                ui.add_space(icon_gap - ui.spacing().item_spacing.x);
                let available = matches!(self.updater.state, crate::updater::State::Available(_));
                let ready = !matches!(
                    self.updater.state,
                    crate::updater::State::Checking | crate::updater::State::Downloading
                );
                let refresh =
                    RichText::new(glyph::SYNC)
                        .font(theme::glyphs(14.0))
                        .color(if available {
                            theme::warn()
                        } else {
                            theme::muted()
                        });
                if ui
                    .add_enabled(
                        ready,
                        egui::Button::new(refresh).min_size(icon_size).frame(false),
                    )
                    .on_hover_text(if available {
                        "Launcher update available"
                    } else {
                        "Check for launcher updates"
                    })
                    .clicked()
                {
                    if !available {
                        self.updater.check(ctx);
                    }
                    self.open_launcher_updates(ctx);
                }
            });
            let utilities = ui.horizontal(|ui| {
                let w = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                for (view, icon) in [
                    (View::System, '\u{E7F4}'),
                    (View::Settings, glyph::SETTINGS),
                ] {
                    if widgets::utility(ui, w, icon, view_name(view), self.view == view).clicked() {
                        self.view = view;
                    }
                }
            });
            let row = utilities.response.rect;
            ui.painter().hline(
                row.x_range(),
                row.bottom() + ui.spacing().item_spacing.y * 0.5,
                Stroke::new(1.0_f32, theme::line()),
            );
            if let Some(last) = last {
                let (r, button) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 91.0), Sense::click());
                let artwork_start = ui.painter().add(egui::Shape::Noop);
                self.studio.artwork.thumbnail(ui.painter(), r, &last.repo);
                widgets::fade_edges(ui, artwork_start, r, 17.0, 53.0);
                let paint = ui.painter_at(r);
                paint.text(
                    r.min + vec2(8.0, 5.0),
                    egui::Align2::LEFT_TOP,
                    "LAST SESSION",
                    theme::strong(10.0),
                    Color32::WHITE,
                );
                paint.text(
                    r.left_bottom() + vec2(8.0, -24.0),
                    egui::Align2::LEFT_BOTTOM,
                    self.display_name(&last),
                    theme::strong(15.0),
                    Color32::WHITE,
                );
                paint.text(
                    r.left_bottom() + vec2(8.0, -5.0),
                    egui::Align2::LEFT_BOTTOM,
                    if last.runs_standalone() || !self.files_ok() {
                        "Open project  ›"
                    } else {
                        "Choose save  ›"
                    },
                    theme::regular(12.0),
                    Color32::WHITE,
                );
                if button.clicked() {
                    self.select_profile(&last.repo);
                    if self.blocking_job(&last.repo, false).is_none()
                        && !last.runs_standalone()
                        && self.files_ok()
                    {
                        self.request_play(ctx, &last);
                    }
                }
            }
        });
    }

    fn status_legend(&self, ui: &mut Ui) {
        ui.strong("Project status");
        for (label, color) in [
            ("Installed", theme::good()),
            ("Never run", self.saved.appearance.never()),
            ("Updated, untested", self.saved.appearance.untested()),
            ("Update available", theme::warn()),
        ] {
            ui.horizontal(|ui| {
                theme::dot(ui, color);
                ui.label(label);
            });
        }
    }
    pub(super) fn project_status(&self, p: &Project) -> (String, Color32) {
        if let Some((text, c)) = self.row_status(p) {
            if text == "Installed" {
                if let Some(a) = self
                    .state_of(&p.repo)
                    .and_then(|s| s.activity)
                    .filter(|a| a.pending_label().is_some())
                {
                    return if a.new_install {
                        (
                            "Installed · never run".into(),
                            self.saved.appearance.never(),
                        )
                    } else {
                        (
                            "Updated · untested".into(),
                            self.saved.appearance.untested(),
                        )
                    };
                }
            }
            return (text, c);
        }
        ("Available".into(), theme::muted())
    }

    fn move_pin(&mut self, repo: &str, target: &str, after: bool) {
        let pins = &mut self.saved.pinned;
        let Some(from) = pins.iter().position(|p| p == repo) else { return };
        let Some(to) = pins.iter().position(|p| p == target) else { return };
        if from != to {
            let pin = pins.remove(from);
            pins.insert(to - usize::from(from < to) + usize::from(after), pin);
        }
    }

    fn rail_project(&mut self, ui: &mut Ui, p: &Project, played: Option<&str>, reorderable: bool) -> egui::Response {
        let sense = if reorderable { Sense::click_and_drag() } else { Sense::click() };
        let (r, b) = ui.allocate_exact_size(vec2(ui.available_width(), 43.0), sense);
        if b.hovered() {
            ui.painter().rect_filled(r, 6.0, theme::raised());
        }
        self.studio.artwork.thumbnail(
            ui.painter(),
            Rect::from_min_size(r.min + vec2(3.0, 5.0), vec2(33.0, 32.0)),
            &p.repo,
        );
        let x = r.left() + 43.0;
        let (status, color) = self.project_status(p);
        let dot_x = r.right() - ui.spacing().scroll.bar_width.max(6.0) - 10.0;
        let name = theme::one_line(
            ui,
            &self.display_name(p),
            theme::strong(14.0),
            theme::white(),
            (dot_x - x - 9.0).max(20.0),
        );
        ui.painter()
            .galley(pos2(x, r.top() + 4.0), name, theme::white());
        ui.painter().text(
            pos2(x, r.top() + 24.0),
            egui::Align2::LEFT_TOP,
            played.unwrap_or(&status),
            theme::regular(10.5),
            theme::muted(),
        );
        if status != "Installed" && status != "Available" {
            ui.painter()
                .circle_filled(pos2(dot_x, r.center().y), 3.5, color);
        }
        if b.clicked() {
            self.select_profile(&p.repo);
        }
        b
    }

    fn library_projects(&self) -> Vec<Project> {
        let mut seen = std::collections::HashSet::new();
        self.all_projects()
            .into_iter()
            .filter(|p| {
                (p.custom
                    || self.saved.pinned.contains(&p.repo)
                    || self.state_of(&p.repo).is_some_and(|s| s.installed))
                    && seen.insert(p.repo.clone())
            })
            .collect()
    }

    fn catalog(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let discover = self.view == View::Discover;
        theme::title(
            ui,
            if discover {
                "Discover"
            } else {
                "Project library"
            },
            46.0,
            ui.available_width(),
        );
        note(
            ui,
            if discover {
                "Browse community repositories from BuildWatch."
            } else {
                "Select a project to manage it, or press Play to choose a save."
            },
        );
        let catalog = discover.then(|| self.projects.lock().unwrap().clone()).flatten();
        let mut rows = if discover {
            catalog
                .as_ref()
                .and_then(|l| l.as_ref().ok())
                .cloned()
                .unwrap_or_default()
        } else {
            self.library_projects()
        };
        let pins = rows
            .iter()
            .filter(|p| self.saved.pinned.contains(&p.repo))
            .count();
        let updates = rows.iter().filter(|p| self.update_for(p).is_some()).count();
        let total = rows.len();
        let private = self.screenshot_projects.is_some();
        ui.add_space(17.0);
        ui.horizontal_wrapped(|ui| {
            if !private {
                let search = if discover { &mut self.studio.discover_search } else { &mut self.search };
                let hint = if discover { "Search community projects…" } else { "Search projects…" };
                let field = theme::field(ui, search, hint, ui.available_width().min(260.0), Some(glyph::SEARCH));
                field.widget_info(|| {
                    let mut info = egui::WidgetInfo::text_edit(ui.is_enabled(), search.as_str(), search.as_str());
                    info.label = Some(hint.trim_end_matches('…').to_owned());
                    info
                });
                if !search.is_empty() && theme::small(ui, Look::Ghost, None, "Clear search", true).clicked() {
                    search.clear();
                    field.request_focus();
                }
            }
            if discover {
                if theme::icon_button(ui, Look::Ghost, Size::Small, glyph::REFRESH, "Reload BuildWatch").clicked() {
                    self.refresh_projects(ctx);
                }
                if theme::small(ui, Look::Ghost, Some(glyph::OPEN), "Open BuildWatch", true).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(crate::BUILDWATCH_SITE));
                }
            }
        });
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            if discover {
                egui::ComboBox::from_id_salt("catalog-gpu")
                    .width(86.0)
                    .selected_text(["All GPUs", "NVIDIA", "AMD"][self.saved.gpu_filter.min(2)])
                    .show_ui(ui, |ui| {
                        for (i, label) in ["All GPUs", "NVIDIA", "AMD"].iter().enumerate() {
                            ui.selectable_value(&mut self.saved.gpu_filter, i, *label);
                        }
                    });
            } else {
                let filters = [
                    (0, format!("All   {}", rows.len())),
                    (1, format!("Pinned   {pins}")),
                    (2, format!("Updates   {updates}")),
                ];
                if let Some(i) = widgets::tabs(ui, &filters, self.studio.library_filter) {
                    self.studio.library_filter = i;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if discover {
                    egui::ComboBox::from_id_salt("discover-sort")
                        .width(103.0)
                        .selected_text(if self.studio.discover_az { "A–Z" } else { "BuildWatch rank" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.studio.discover_az, false, "BuildWatch rank");
                            ui.selectable_value(&mut self.studio.discover_az, true, "A–Z");
                        }).response.on_hover_text("Sort community projects");
                } else {
                    egui::ComboBox::from_id_salt("library-sort")
                        .width(103.0).selected_text(self.studio.library_sort.label())
                        .show_ui(ui, |ui| {
                            for sort in [LibrarySort::Recent, LibrarySort::Name, LibrarySort::HighestFps, LibrarySort::LowestFps] {
                                ui.selectable_value(&mut self.studio.library_sort, sort, sort.label());
                            }
                        }).response.on_hover_text("Sort projects");
                }
            });
        });
        let query = if discover { &self.studio.discover_search } else { &self.search };
        let query = query.trim().to_lowercase();
        rows.retain(|p| {
            let filter = self.studio.library_filter;
            let gpu = match self.saved.gpu_filter {
                1 => "nvidia",
                2 => "amd",
                _ => "",
            };
            (discover
                || filter == 0
                || (filter == 1 && self.saved.pinned.contains(&p.repo))
                || (filter == 2 && self.update_for(p).is_some()))
                && (!discover
                    || gpu.is_empty()
                    || p.custom
                    || p.gpu.iter().any(|g| g.eq_ignore_ascii_case(gpu)))
                && (private
                    || p.name.to_lowercase().contains(&query)
                    || p.repo.to_lowercase().contains(&query))
        });
        ui.add_space(7.0);
        if discover {
            if self.studio.discover_az {
                rows.sort_by_cached_key(|p| self.display_name(p).to_lowercase());
            }
            match catalog {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        note(ui, "Loading projects from BuildWatch…");
                    });
                    return;
                }
                Some(Err(error)) => {
                    theme::card(ui, 16.0, |ui| {
                        ui.strong("BuildWatch unavailable");
                        note(ui, "The community project list could not be loaded.");
                        if !private {
                            ui.collapsing("Connection details", |ui| wrapped(ui, &error, theme::muted()));
                        }
                        if theme::button(ui, Look::Secondary, Some(glyph::REFRESH), "Try again").clicked() {
                            self.refresh_projects(ctx);
                        }
                    });
                    return;
                }
                Some(Ok(_)) => {}
            }
            if rows.is_empty() {
                theme::card(ui, 16.0, |ui| {
                    ui.strong(if total == 0 { "No community projects yet" } else { "No matching community projects" });
                    if total > 0 && theme::button(ui, Look::Secondary, None, "Reset Discover filters").clicked() {
                        self.studio.discover_search.clear();
                        self.saved.gpu_filter = 0;
                    }
                });
                return;
            }
            self.discover_grid(ui, &rows, &query);
            return;
        }
        if rows.is_empty() {
            theme::card(ui, 16.0, |ui| {
                let (title, detail) = match (total, self.studio.library_filter, query.is_empty() || private) {
                    (0, _, _) => ("Your library is empty", "Import a project or browse community projects to get started."),
                    (_, _, false) => ("No matching projects", "Clear the search or select a different Library filter."),
                    (_, 1, _) => ("No pinned projects", "Use the star beside a project to pin it."),
                    (_, 2, _) => ("No updates available", "Projects with detected updates will appear here."),
                    _ => ("No matching projects", "Select a different Library filter."),
                };
                ui.strong(title);
                note(ui, detail);
                ui.horizontal_wrapped(|ui| {
                    if total == 0 {
                        if theme::button_ex(ui, Look::Secondary, Size::Normal, Some(glyph::ADD), "Import Repo / ZIP", !private, false).clicked() {
                            self.open_add_repo();
                        }
                        if theme::button(ui, Look::Ghost, None, "Browse Discover").clicked() {
                            self.view = View::Discover;
                        }
                    } else if theme::button(ui, Look::Secondary, None, "Show all Library projects").clicked() {
                        self.search.clear();
                        self.studio.library_filter = 0;
                    }
                });
            });
            return;
        }
        let averages = measured_averages(&self.saved);
        match self.studio.library_sort {
            LibrarySort::Recent => rows.sort_by_cached_key(|p| {
                std::cmp::Reverse(self.state_of(&p.repo).and_then(|s| s.activity).and_then(|a| a.last_run))
            }),
            LibrarySort::Name => rows.sort_by_cached_key(|p| self.display_name(p).to_lowercase()),
            direction => rows.sort_by(|a, b| {
                use std::cmp::Ordering;
                match (averages.get(&project_key(&a.repo)), averages.get(&project_key(&b.repo))) {
                    (Some(x), Some(y)) if direction == LibrarySort::HighestFps => y.total_cmp(x),
                    (Some(x), Some(y)) => x.total_cmp(y),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => Ordering::Equal,
                }
            }),
        }
        theme::glass_frame(ui, 13.0, 1.0, theme::surface(), |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            let w = r.width();
            let columns = LibraryColumns::new(w);
            let fps_header = Rect::from_min_size(r.min + vec2(columns.fps, 0.0), vec2(64.0, r.height()));
            let sort = ui.interact(fps_header, ui.id().with("sort-fps"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Sort by your average FPS");
            sort.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Sort by FPS"));
            if sort.has_focus() {
                ui.painter().rect_stroke(fps_header.shrink(3.0), 4.0, Stroke::new(1.0_f32, theme::pink()));
            }
            if sort.clicked() {
                self.studio.library_sort = if self.studio.library_sort == LibrarySort::HighestFps {
                    LibrarySort::LowestFps
                } else {
                    LibrarySort::HighestFps
                };
            }
            let fps_title = match self.studio.library_sort {
                LibrarySort::HighestFps if self.saved.gameplay_samples_only => "GAMEPLAY FPS ↓",
                LibrarySort::LowestFps if self.saved.gameplay_samples_only => "GAMEPLAY FPS ↑",
                LibrarySort::HighestFps => "AVG FPS ↓",
                LibrarySort::LowestFps => "AVG FPS ↑",
                _ if self.saved.gameplay_samples_only => "GAMEPLAY FPS",
                _ => "AVG FPS",
            };
            let details = columns.status.into_iter().flat_map(|(status, last)| [(status, "STATUS"), (last, "LAST PLAYED")]);
            for (x, label) in [(12.0, "PROJECT"), (columns.fps, fps_title), (w - 166.0, "PIN"), (w - 110.0, "ACTIONS")].into_iter().chain(details) {
                ui.painter().text(
                    pos2(r.left() + x, r.center().y),
                    egui::Align2::LEFT_CENTER,
                    label,
                    theme::strong(10.0),
                    theme::muted(),
                );
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical()
                .id_salt((
                    "library",
                    self.studio.library_filter,
                    &query,
                    self.studio.library_sort,
                ))
                .auto_shrink([false, true])
                .show_rows(ui, 65.0, rows.len(), |ui, range| {
                    for i in range {
                        let p = &rows[i];
                        let fps = averages.get(&project_key(&p.repo)).copied();
                        ui.push_id(&p.repo, |ui| self.library_row(ui, ctx, p, fps));
                    }
                });
        });
    }
    fn library_row(&mut self, ui: &mut Ui, ctx: &egui::Context, p: &Project, fps: Option<f64>) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 65.0), Sense::hover());
        let columns = LibraryColumns::new(r.width());
        let x = r.left();
        let y = r.center().y;
        let play = Rect::from_center_size(pos2(r.right() - 32.0, y), vec2(32.0, 32.0));
        let pin = Rect::from_center_size(pos2(r.right() - 156.0, y), vec2(29.0, 30.0));
        let open = Rect::from_min_max(r.min, pos2(pin.left(), r.bottom()));
        let row = ui
            .interact(open, ui.id().with("open"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if row.hovered() || row.has_focus() {
            ui.painter().rect_filled(open, 0.0, theme::raised());
        }
        if row.has_focus() {
            ui.painter().rect_stroke(open.shrink(2.0), 5.0, Stroke::new(1.0_f32, theme::pink()));
        }
        ui.painter()
            .hline(r.x_range(), r.top(), Stroke::new(1.0_f32, theme::line()));
        self.studio.artwork.thumbnail(
            ui.painter(),
            Rect::from_min_size(r.min + vec2(12.0, 10.0), vec2(57.0, 45.0)),
            &p.repo,
        );
        let display_name = self.display_name(p);
        let name = theme::one_line(
            ui,
            &display_name,
            theme::strong(17.0),
            theme::white(),
            (columns.status.map_or(columns.fps, |(status, _)| status) - 92.0).max(25.0),
        );
        ui.painter()
            .galley(pos2(x + 80.0, r.top() + 12.0), name, theme::white());
        let (label, color) = self.project_status(p);
        let state = self.state_of(&p.repo);
        let last = state
            .as_ref()
            .and_then(|s| s.activity.as_ref())
            .and_then(|a| a.last_run)
            .and_then(crate::build_activity::local_time)
            .unwrap_or_else(|| "—".into());
        let (status_x, status_y, status_width) = if let Some((status, last_played)) = columns.status {
            ui.painter().text(
                pos2(x + 80.0, r.top() + 37.0),
                egui::Align2::LEFT_TOP,
                if p.archive_exe.is_some() {
                    "ZIP build"
                } else if p.local_exe.is_some() {
                    "Local program"
                } else {
                    "Git repository"
                },
                theme::regular(12.0),
                theme::muted(),
            );
            ui.painter().text(pos2(x + last_played, y), egui::Align2::LEFT_CENTER, &last, theme::regular(12.0), theme::muted());
            (x + status, y, last_played - status)
        } else {
            (x + 80.0, r.top() + 46.0, columns.fps - 80.0)
        };
        ui.painter().circle_filled(pos2(status_x + 4.0, status_y), 3.5, color);
        let status_text = theme::one_line(ui, &label, theme::regular(12.0), color, (status_width - 22.0).max(16.0));
        ui.painter().galley(pos2(status_x + 14.0, status_y - status_text.size().y * 0.5), status_text, color);
        let row_name = format!("Open {display_name}");
        row.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &row_name));
        let row = row.on_hover_text(format!("{display_name}\n{label}\nLast played {last}"));
        let badge = Rect::from_center_size(pos2(x + columns.fps + 21.0, y), vec2(42.0, 33.0));
        let ink = if fps.is_some() { theme::pink() } else { theme::muted() };
        ui.painter().rect(badge, 10.0, theme::raised(), Stroke::new(1.0_f32, theme::line()));
        ui.painter().text(badge.center(), egui::Align2::CENTER_CENTER,
            fps.map_or_else(|| "—".into(), |v| format!("{v:.1}")), theme::strong(12.0), ink);
        if row.clicked() {
            self.select_profile(&p.repo);
        }
        let pinned = self.saved.pinned.contains(&p.repo);
        let pin_label = if pinned { "Unpin project" } else { "Pin project" };
        let b = ui.interact(pin, ui.id().with("pin"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(pin_label);
        b.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, pinned, pin_label));
        if b.has_focus() || b.hovered() {
            ui.painter().rect(pin, 6.0, theme::raised(),
                Stroke::new(1.0_f32, if b.has_focus() { theme::pink() } else { theme::line() }));
        }
        ui.painter().text(
            pin.center(),
            egui::Align2::CENTER_CENTER,
            if pinned { "★" } else { "☆" },
            theme::regular(21.0),
            if pinned {
                theme::warn()
            } else {
                theme::muted()
            },
        );
        if b.clicked() {
            self.pin_project(&p.repo);
        }
        let installed = installed_for_actions(p, state.as_ref());
        let running = self
            .project_jobs
            .get(&p.repo)
            .is_some_and(|job| job.lock().unwrap().running);
        if p.is_git() && !running && (!installed || self.update_for(p).is_some()) {
            let updating = installed;
            let label = if updating { "Update" } else { "Install" };
            let blocked = self.blocking_job(&p.repo, true).is_some();
            let tools_ready = self.tools.as_ref().is_some_and(|tools| tools.ready());
            let enabled = !blocked && (updating || tools_ready);
            let right = if updating {
                play.left() - 6.0
            } else {
                play.right()
            };
            let rect = Rect::from_center_size(pos2(right - 32.0, y), vec2(64.0, 32.0));
            let button = ui.interact(
                rect,
                ui.id().with("install-update"),
                if enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let color = if !enabled {
                theme::muted()
            } else if updating {
                theme::warn()
            } else {
                theme::lilac()
            };
            ui.painter().rect(
                rect,
                6.0,
                theme::mix(
                    theme::deep(),
                    color,
                    if button.hovered() { 0.23 } else { 0.10 },
                ),
                Stroke::new(1.0_f32, if button.has_focus() { theme::pink() } else { theme::mix(theme::line(), color, 0.4) }),
            );
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                theme::strong(13.0),
                color,
            );
            button.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label)
            });
            let tip = if blocked {
                "Another job must finish first"
            } else if !enabled {
                "Set up build tools in Global settings"
            } else if updating {
                "Update this project"
            } else {
                "Install this project"
            };
            let button = button.on_hover_text(tip);
            if enabled
                && button
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            {
                self.start(ctx, p.clone(), Kind::Install);
            }
        }
        if !installed {
            if self.can_remove_repo(p) {
                let center = pos2(play.left() - 54.0, y);
                let rect = Rect::from_center_size(center, vec2(32.0, 32.0));
                let response = ui.interact(rect, egui::Id::new(("remove-library-row", &p.repo)), Sense::click());
                let label = format!("Remove {} from Library", self.display_name(p));
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
                let paint = ui.painter();
                let active = response.hovered() || response.has_focus();
                let stroke = Stroke::new(1.5_f32, if active { theme::bad() } else { theme::muted() });
                if active {
                    paint.rect(rect, 6.0, theme::raised(), Stroke::new(1.0_f32, theme::line()));
                }
                let point = |x, y| center + vec2(x, y);
                paint.rect_stroke(Rect::from_min_max(point(-4.5, -3.0), point(4.5, 6.0)), 1.5, stroke);
                for x in [-1.5, 1.5] {
                    paint.line_segment([point(x, -1.0), point(x, 3.5)], stroke);
                }
                paint.line_segment([point(-6.5, -4.5), point(6.5, -4.5)], stroke);
                paint.line_segment([point(-2.0, -7.0), point(2.0, -7.0)], stroke);
                if response.on_hover_text(label).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.request_repo_removal(p, false, ctx);
                }
            }
            return;
        }
        let can_play = self.blocking_job(&p.repo, false).is_none()
            && if p.runs_standalone() {
                p.archive_exe.is_some()
                    || crate::rust_install(&p.repo).is_some_and(|r| r.executable.is_some())
            } else {
                self.files_ok()
            };
        let b = ui.interact(
            play,
            ui.id().with("play"),
            if can_play {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, can_play, "Play project"));
        ui.painter().rect(
            play,
            6.0,
            if can_play && b.hovered() {
                theme::mix(theme::deep(), theme::lilac(), 0.27)
            } else if can_play {
                theme::mix(theme::deep(), theme::lilac(), 0.15)
            } else {
                theme::deep()
            },
            if b.has_focus() { Stroke::new(1.0_f32, theme::pink()) } else { Stroke::NONE },
        );
        ui.painter().text(
            play.center(),
            egui::Align2::CENTER_CENTER,
            glyph::PLAY,
            theme::glyphs(15.0),
            if can_play {
                theme::lilac()
            } else {
                theme::muted()
            },
        );
        let b = if can_play { b.on_hover_cursor(egui::CursorIcon::PointingHand) } else { b };
        if b.on_hover_text(if can_play {
            "Play project"
        } else {
            "Open the project to see launch requirements"
        })
        .clicked()
        {
            self.select_profile(&p.repo);
            self.request_play(ctx, p);
        }
    }
    fn discover_grid(&mut self, ui: &mut Ui, rows: &[Project], query: &str) {
        let columns = (ui.available_width() / 240.0).floor().clamp(1.0, 3.0) as usize;
        egui::ScrollArea::vertical()
            .id_salt(("discover-grid", query, self.saved.gpu_filter, self.studio.discover_az))
            .show(ui, |ui| {
                for chunk in rows.chunks(columns) {
                    ui.columns(columns, |cols| {
                        for (col, p) in cols.iter_mut().zip(chunk) {
                            col.push_id(&p.repo, |ui| {
                                theme::card(ui, 12.0, |ui| {
                                    let (r, _) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), 80.0),
                                        Sense::hover(),
                                    );
                                    self.studio.artwork.thumbnail(ui.painter(), r, &p.repo);
                                    let name = self.display_name(p);
                                    let title = theme::one_line(ui, &name, theme::strong(16.0), theme::white(), ui.available_width());
                                    let (rect, _) = ui.allocate_exact_size(title.size(), Sense::hover());
                                    ui.painter().galley(rect.min, title, theme::white());
                                    let mut meta = [gpu_text(&p.gpu), if p.verified { "Verified" } else { "Estimated" }.into()]
                                        .into_iter().filter(|label| !label.is_empty()).collect::<Vec<_>>().join("  ·  ");
                                    if let Some(f) = p.fps {
                                        meta.push_str(&format!("  ·  {f:.0} FPS"));
                                    }
                                    note(ui, &meta);
                                    let open = theme::button(ui, Look::Secondary, None, "View project");
                                    let label = format!("View {name}");
                                    open.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
                                    if open.on_hover_text(name).clicked() {
                                        self.select_profile(&p.repo);
                                    }
                                });
                            });
                        }
                    });
                }
            });
    }
}
