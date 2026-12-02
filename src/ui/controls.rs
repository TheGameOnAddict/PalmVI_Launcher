use super::{controller_map as map, *};
use crate::pause_preferences::{self as prefs, Slot};
use crate::slug;
use std::path::Path;

#[cfg(windows)]
mod hud_samples;

impl App {
    pub(super) fn global_controls(&mut self, ui: &mut Ui) {
        let layout = &mut self.saved.controller;
        let page = theme::card(ui, 16., |ui| {
            map::input_method(ui, layout);
            map::pages(ui, layout.mode)
        });
        ui.add_space(8.);
        settings_card(ui, layout.mode.pause_slot(), None, true);
        ui.add_space(8.);
        theme::card(ui, 16., |ui| map::panel(ui, layout, page));
    }

    pub(super) fn input_profile(&mut self, ui: &mut Ui, project: &Project) {
        let key = project_key(&project.repo);
        let state = self.state_of(&project.repo);
        let installed = installed_for_actions(project, state.as_ref());
        let idle = self.blocking_job(&project.repo, true).is_none();
        let darner = crate::darner::supported(&crate::project_script_root(project));
        let global = &self.saved.controller;
        let profile = self.saved.project_launch.entry(key.clone()).or_default();
        let mut view = profile.controller.as_ref().unwrap_or(global).clone();
        let page = theme::card(ui, 16., |ui| {
            ui.horizontal_wrapped(|ui| {
                let custom = profile.controller.is_some();
                theme::badge(
                    ui,
                    if custom {
                        "Project layout"
                    } else {
                        "Global layout"
                    },
                    theme::lilac(),
                );
                if custom {
                    if theme::small(ui, Look::Ghost, None, "Use global layout", idle).clicked() {
                        profile.controller = None;
                        view = global.clone();
                    }
                } else if theme::small(ui, Look::Secondary, None, "Customize for project", idle)
                    .clicked()
                {
                    profile.controller = Some(view.clone());
                }
            });
            let previous = view.mode;
            ui.add_enabled_ui(idle, |ui| map::input_method(ui, &mut view));
            if previous != view.mode {
                profile.controller = Some(view.clone());
            }
            if darner && view.uses_mapper() {
                note(ui, "Darner reads your on-foot bindings from PalmVI. Darner handles mouse aim, vehicle detection, and driving controls.");
            }
            map::pages(ui, view.mode)
        });
        let editable = idle && profile.controller.is_some();
        if installed && !project.runs_standalone() {
            #[cfg(windows)]
            if !darner {
                ui.add_space(8.);
                self.input_diagnostics_card(ui, &project.repo, idle, view.mode);
            }
            ui.add_space(8.);
            let data = workspace().join("data").join(slug(&project.repo));
            settings_card(ui, view.mode.pause_slot(), Some(&data), idle);
        }
        ui.add_space(8.);
        theme::card(ui, 16., |ui| {
            if view.mode == crate::controller::Mode::Native
                && page == map::Page::Bindings
                && !project.runs_standalone()
                && self.runner_bindings(
                    ui,
                    project,
                    state.as_ref().and_then(|s| s.built.as_deref()),
                    editable,
                )
            {
                return;
            }
            let profile = self.saved.project_launch.get_mut(&key).unwrap();
            let layout = profile.controller.as_mut().unwrap_or(&mut view);
            ui.push_id(&key, |ui| {
                ui.add_enabled_ui(editable, |ui| map::panel(ui, layout, page))
            });
        });
    }

    #[cfg(windows)]
    fn input_diagnostics_card(
        &mut self,
        ui: &mut Ui,
        repo: &str,
        idle: bool,
        mode: crate::controller::Mode,
    ) {
        let pending = self.input_test_options(repo);
        let active = self.input_test_active(repo);
        let recording = active.0 || active.1;
        let default_seat = pending.seat_override.unwrap_or(pending.seat || mode == crate::controller::Mode::Universal);
        let mut seats = default_seat;
        let key = project_key(repo);
        let mut capture_hud = pending.capture_hud;
        let mut marker = None;
        theme::card(ui, 12., |ui| {
            let heading = if recording {
                "Input diagnostics · Recording"
            } else if seats {
                "Input diagnostics · Enabled"
            } else {
                "Input diagnostics"
            };
            egui::CollapsingHeader::new(egui::RichText::new(heading).font(theme::strong(15.)))
                .id_salt(("input-diagnostics", repo))
                .show(ui, |ui| {
                    if let Some(folder) = self.input_test_sample_dir(repo) {
                        hud_samples::viewer(ui, repo, &folder);
                        ui.add_space(6.);
                    }
                    if !recording {
                        ui.add_enabled_ui(idle, |ui| {
                            ui.add_space(8.);
                            theme::toggle(ui, &mut seats, "Detect vehicle and seat",
                                "Read the player’s seat from a compatible plugin. On supported source builds, record platform events alongside your manual observations.");
                            if seats {
                                theme::toggle(ui, &mut capture_hud, "Save HUD reference images",
                                    "For the next play only, save the lower corners of the game window when you mark an observation.");
                            }
                        });
                    }
                    if active.0 {
                        ui.add_space(6.);
                        note(ui, "Click inside the focused game to capture the mouse. Esc releases it. Live logs show direct camera movement.");
                        note(ui, "Unplug other controllers and turn off other mouse-to-stick mappings. Start at the same landmark for each swipe. Move the mouse the same distance slowly, then quickly, and compare where the camera stops.");
                        if active.0 {
                            ui.horizontal_wrapped(|ui| {
                                for label in ["Camera moved", "No camera movement"] {
                                    if theme::small(ui, Look::Secondary, None, label, true).clicked() {
                                        marker = Some(label);
                                    }
                                }
                            });
                        }
                    }
                    if active.1 || seats {
                        ui.add_space(6.);
                        if let Some(status) = self.vehicle_test_status(repo).filter(|_| active.1) {
                            ui.label(format!("Vehicle signal · {status}"));
                        }
                        note(ui, "With the game focused, press Ctrl + Alt and a number key from the top row. Use 1 on foot, 2 for driver, 3 for passenger and 4 for a failed entry. Stay in that state briefly.");
                        if active.1 {
                            note(ui, "Manual marks are logged separately so you can compare them with the detected state.");
                            ui.horizontal_wrapped(|ui| {
                                for label in ["On foot", "Driver", "Passenger", "Failed entry"] {
                                    if theme::small(ui, Look::Secondary, None, label, true).clicked() {
                                        marker = Some(label);
                                    }
                                }
                            });
                        }
                    }
                    if recording {
                        note(ui, "Your marks appear in Live logs with the session timing.");
                    }
                });
        });
        let options = crate::input_tests::Options {
            seat: if seats != default_seat { seats } else { pending.seat },
            seat_override: if seats != default_seat {
                (seats != (mode == crate::controller::Mode::Universal)).then_some(seats)
            } else { pending.seat_override },
            capture_hud: seats && capture_hud, ..Default::default()
        };
        if !recording && options != pending {
            self.saved.project_launch.entry(key).or_default().input_options = options;
        }
        if let Some(label) = marker {
            self.mark_input_test(repo, label);
        }
    }
}

fn settings_card(ui: &mut Ui, slot: Slot, project: Option<&Path>, idle: bool) {
    let root = workspace();
    let personal = project.is_some_and(|p| prefs::available(p, slot));
    let global = prefs::global_available(&root, slot);
    theme::card(ui, 16., |ui| {
        ui.horizontal_wrapped(|ui| {
            map::title(ui, &format!("{} settings", slot.label()));
            theme::badge(
                ui,
                if personal {
                    "Saved for this project"
                } else if global {
                    "Global default"
                } else if slot == Slot::MouseKeyboard {
                    "PalmVI tuning"
                } else {
                    "Game default"
                },
                theme::lilac(),
            );
        });
        if project.is_some() {
            note(
                ui,
                "Save changes in the game, then close it. PalmVI remembers them for this input method in this project.",
            );
        } else {
            note(
                ui,
                "Projects inherit this tuning until you save their own settings. Set a new default under Project settings → Controls.",
            );
        }
        if slot == Slot::MouseKeyboard && !global && !personal {
            note(
                ui,
                "PalmVI applies nine tuning values to your own game settings. On a fresh install they take effect after the game creates its first settings file.",
            );
        }
        let id = ui.make_persistent_id(("saved-mode-settings", project, slot.label()));
        let mut result = ui.data(|d| d.get_temp::<Result<String, String>>(id));
        if let Some(p) = project {
            let button = theme::small(
                ui,
                Look::Secondary,
                None,
                "Make global default",
                idle && prefs::can_promote(p, slot),
            );
            if button.on_hover_text("Use this mode’s nine saved tuning values in other projects. Each project keeps its other preferences.").clicked() {
                result = Some(prefs::promote(&root, p, slot).map(|_| "Global tuning updated.".into()).map_err(|e| e.to_string()));
            }
        }
        let reset = if project.is_some() { personal } else { global };
        if reset {
            let confirm = id.with("reset");
            if theme::small(
                ui,
                Look::Ghost,
                None,
                if project.is_some() {
                    "Use global default"
                } else {
                    "Restore default"
                },
                idle,
            )
            .clicked()
            {
                ui.data_mut(|d| d.insert_temp(confirm, true));
            }
            if ui.data(|d| d.get_temp::<bool>(confirm)).unwrap_or(false) {
                ui.label("Remove the saved override for this input method?");
                ui.horizontal(|ui| {
                    if theme::small(ui, Look::Secondary, None, "Remove override", idle).clicked() {
                        let changed = match project {
                            Some(p) => prefs::reset(p, slot),
                            None => prefs::global_reset(&root, slot),
                        };
                        result = Some(
                            changed
                                .map(|_| "Default restored.".into())
                                .map_err(|e| e.to_string()),
                        );
                        ui.data_mut(|d| d.remove::<bool>(confirm));
                    }
                    if theme::small(ui, Look::Ghost, None, "Cancel", true).clicked() {
                        ui.data_mut(|d| d.remove::<bool>(confirm));
                    }
                });
            }
        }
        if let Some(value) = result {
            match &value {
                Ok(s) => ui.colored_label(theme::good(), s),
                Err(s) => ui.colored_label(theme::bad(), s),
            };
            ui.data_mut(|d| d.insert_temp(id, value));
        }
    });
}
