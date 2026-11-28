use super::{controller_map as map, *};
use crate::pause_preferences::{self as prefs, Slot};
use crate::slug;
use std::path::Path;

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
            map::pages(ui, view.mode)
        });
        let editable = idle && profile.controller.is_some();
        if installed && !project.runs_standalone() {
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
                "Projects inherit this tuning until you save their own settings. Set a new default from a project’s Controls tab.",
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
