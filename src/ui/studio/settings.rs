use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(in crate::ui) enum SettingsPage {
    #[default]
    Files,
    Graphics,
    Controls,
    Launch,
    Appearance,
    Discord,
    Updates,
}

struct Destination {
    page: SettingsPage,
    label: &'static str,
    topics: &'static str,
    aliases: &'static str,
}

const DESTINATIONS: [Destination; 7] = [
    Destination {
        page: SettingsPage::Files,
        label: "Files & storage",
        topics: "Game files, install location, build tools",
        aliases: "game folder path directory drive disk rust cargo git compiler dependency setup",
    },
    Destination {
        page: SettingsPage::Graphics,
        label: "Graphics",
        topics: "Resolution, frame generation, FPS measurement, F1 menu",
        aliases: "series s series x console quality fullscreen shadow dlss framegen cutoff draws",
    },
    Destination {
        page: SettingsPage::Controls,
        label: "Controls",
        topics: "Controller, keyboard and mouse, keycaps, bindings",
        aliases: "gamepad sensitivity smoothing hotkeys input prompt layout remap",
    },
    Destination {
        page: SettingsPage::Launch,
        label: "Launch defaults",
        topics: "Shader warm-up, pipelines, launch arguments, switches",
        aliases: "prewarm precompile game startup cache args env environment variables",
    },
    Destination {
        page: SettingsPage::Appearance,
        label: "Appearance",
        topics: "Backgrounds, frosted panels, color palette",
        aliases:
            "theme wallpaper pictures picture image slideshow colors skin dark glass transparency",
    },
    Destination {
        page: SettingsPage::Discord,
        label: "Discord",
        topics: "Rich Presence and application IDs",
        aliases: "rpc idle activity status online game",
    },
    Destination {
        page: SettingsPage::Updates,
        label: "Updates & credits",
        topics: "Launcher updates, release notes, licenses and credits",
        aliases: "version changelog acknowledgments authors notices updater verification",
    },
];

fn destinations_for(query: &str) -> Vec<&'static Destination> {
    let query = query.to_ascii_lowercase();
    let words: Vec<_> = query
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    DESTINATIONS
        .iter()
        .filter(|destination| {
            let text = format!(
                "{} {} {}",
                destination.label, destination.topics, destination.aliases
            )
            .to_ascii_lowercase();
            words.iter().all(|word| text.contains(word))
        })
        .collect()
}

fn settings_nav(ui: &mut Ui, selected: &mut SettingsPage) {
    let full_width = ui.available_width();
    let compact = full_width < 270.0;
    for destination in &DESTINATIONS {
        let label = RichText::new(destination.label).font(theme::strong(14.0));
        let button = egui::Button::new(label)
            .selected(destination.page == *selected)
            .min_size(vec2(if compact { full_width } else { 0.0 }, 34.0));
        if ui.add(button).on_hover_text(destination.topics).clicked() {
            *selected = destination.page;
        }
    }
}

impl App {
    pub(in crate::ui) fn settings_workspace(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        theme::title(ui, "Global settings", 44.0, ui.available_width());
        if self.screenshot_projects.is_some() {
            note(ui, "Settings are hidden in sharing mode.");
            return;
        }
        note(
            ui,
            "Defaults for all projects. Individual profiles can override them.",
        );
        ui.add_space(10.0);

        let searching = !self.studio.settings_query.trim().is_empty();
        let search_width =
            (ui.available_width() - if searching { 86.0 } else { 0.0 }).clamp(140.0, 420.0);
        let search = ui
            .horizontal(|ui| {
                let response = theme::field(
                    ui,
                    &mut self.studio.settings_query,
                    "Search settings…",
                    search_width,
                    Some(glyph::SEARCH),
                )
                .on_hover_text("Ctrl+F to search");
                if searching && theme::small(ui, Look::Ghost, None, "Clear search", true).clicked()
                {
                    self.studio.settings_query.clear();
                    response.request_focus();
                }
                response
            })
            .inner;
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            search.request_focus();
        }
        ui.add_space(9.0);

        if !self.studio.settings_query.trim().is_empty() {
            if search.has_focus()
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.studio.settings_query.clear();
            } else {
                let results = destinations_for(&self.studio.settings_query);
                if search.lost_focus()
                    && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    && results.len() == 1
                {
                    self.studio.settings_tab = results[0].page;
                    self.studio.settings_query.clear();
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("settings-search-results")
                        .show(ui, |ui| {
                            theme::card(ui, 16.0, |ui| {
                                if results.is_empty() {
                                    note(ui, "No matching settings.");
                                }
                                for result in results {
                                    ui.horizontal_wrapped(|ui| {
                                        if theme::small(
                                            ui,
                                            Look::Secondary,
                                            None,
                                            result.label,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            self.studio.settings_tab = result.page;
                                            self.studio.settings_query.clear();
                                        }
                                        note(ui, result.topics);
                                    });
                                }
                            });
                        });
                    return;
                }
            }
        }

        if ui.available_width() < 820.0 {
            theme::glass_frame(ui, 10.0, 7.0, theme::deep(), |ui| {
                ui.horizontal_wrapped(|ui| settings_nav(ui, &mut self.studio.settings_tab));
            });
            ui.add_space(8.0);
            self.settings_content(ui, ctx);
        } else {
            ui.horizontal_top(|ui| {
                const SIDE_WIDTH: f32 = 178.0;
                ui.allocate_ui_with_layout(
                    vec2(SIDE_WIDTH, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        theme::glass_frame(ui, 10.0, 7.0, theme::deep(), |ui| {
                            ui.set_width(SIDE_WIDTH - 14.0);
                            settings_nav(ui, &mut self.studio.settings_tab);
                        });
                    },
                );
                let available = ui.available_size();
                ui.allocate_ui_with_layout(available, Layout::top_down(Align::Min), |ui| {
                    self.settings_content(ui, ctx)
                });
            });
        }
    }

    fn settings_content(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        egui::ScrollArea::vertical()
            .id_salt(("settings", self.studio.settings_tab))
            .auto_shrink([false; 2])
            .show(ui, |ui| match self.studio.settings_tab {
                SettingsPage::Files => {
                    self.game_files_card(ui, ctx);
                    self.install_folder_card(ui);
                    theme::card(ui, 16.0, |ui| self.build_tools_status(ui, ctx));
                }
                SettingsPage::Graphics => {
                    self.graphics_card(ui);
                    self.fps_settings_card(ui);
                }
                SettingsPage::Controls => self.global_controls(ui),
                SettingsPage::Launch => {
                    self.launch_card(ui);
                    self.switches_card(ui);
                }
                SettingsPage::Appearance => {
                    self.saved.appearance.controls(ui, &self.studio.artwork);
                    self.pictures_card(ui);
                }
                SettingsPage::Discord => self.discord_settings(ui),
                SettingsPage::Updates => self.about_card(ui, ctx),
            });
    }

    fn discord_settings(&mut self, ui: &mut Ui) {
        theme::card(ui, 16.0, |ui| {
            ui.heading("Discord Rich Presence");
            theme::toggle(
                ui,
                &mut self.saved.discord.enabled,
                "Show gameplay on Discord",
                "Show the game’s registered Discord name and elapsed playtime.",
            );
            if self.saved.discord.enabled {
                note(ui, self.presence.status());
                egui::CollapsingHeader::new("Discord application IDs").show(ui, |ui| {
                    for (label, value) in [
                        ("Game application ID", &mut self.saved.discord.game_id),
                        (
                            "PalmVI Launcher ID (optional idle status)",
                            &mut self.saved.discord.launcher_id,
                        ),
                    ] {
                        ui.label(label);
                        ui.add(
                            egui::TextEdit::singleline(value)
                                .char_limit(20)
                                .hint_text("Public application ID"),
                        );
                        if !value.trim().is_empty() && crate::discord::app_id(value).is_none() {
                            ui.colored_label(
                                theme::warn(),
                                "Enter a numeric Discord application ID.",
                            );
                        }
                    }
                });
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            }
        });
    }
}
