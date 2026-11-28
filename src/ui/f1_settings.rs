use super::{controller_map::key_label, note};
use crate::{f1_menu::settings, theme, Project};
use eframe::egui::{self, RichText, Ui};
use std::time::{Duration, Instant};

const GROUPS: [&str; 4] = ["Display", "Rendering", "Performance", "Controls"];

fn group(key: &str) -> usize {
    match key {
        "VICTORY_FULLSCREEN"
        | "VICTORY_HDR"
        | "VICTORY_HDR_WHITE"
        | "VICTORY_UI_LETTERBOX"
        | "VICTORY_PANEL"
        | "VICTORY_FPS_LINE"
        | "VICTORY_MENU_CONSOLE"
        | "VICTORY_MENU_RES"
        | "VICTORY_MENU_S_RES"
        | "VICTORY_MENU_FPS"
        | "VICTORY_MENU_DLSS"
        | "VICTORY_MENU_FRAMEGEN"
        | "VICTORY_MENU_FG_TYPE" => 0,
        "VICTORY_MNK" | "VICTORY_MOUSE_CAPTURE" | "VICTORY_IME_ENGLISH" => 3,
        k if k.starts_with("VICTORY_KEY_") => 3,
        k if [
            "CARD_",
            "BATCH",
            "RELAY",
            "REFLEX",
            "ASYNC",
            "TEXTURE_NO_WAIT",
            "WC_NO_BACK",
            "CONSTANTS",
            "THIN",
            "JOIN_PARTS",
            "SOFT_VIEWS",
            "MFG",
        ]
        .iter()
        .any(|s| k.contains(s)) =>
        {
            2
        }
        _ => 1,
    }
}

fn title(s: &str) -> String {
    if s.chars().any(|c| c.is_ascii_lowercase()) {
        return s.into();
    }
    let mut result = s
        .split_whitespace()
        .map(|word| {
            let core = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            if matches!(
                core,
                "FPS"
                    | "DLSS"
                    | "DLAA"
                    | "MFG"
                    | "GPU"
                    | "CPU"
                    | "HDR"
                    | "HDR10"
                    | "FSR"
                    | "RTX"
                    | "F1"
                    | "F3"
                    | "X"
                    | "S"
                    | "KB"
                    | "RT"
                    | "DXR"
            ) || core.len() == 1
            {
                word.into()
            } else {
                word.to_ascii_lowercase()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(start) = result.get_mut(..1) {
        start.make_ascii_uppercase();
    }
    result
}

#[derive(Clone, Default)]
struct Editor {
    group: usize,
    search: String,
    read: Option<(Instant, Result<String, String>)>,
    error: Option<String>,
}

/// Keep inherited, explicitly empty, and explicitly nonempty values distinct.
fn switch_row(
    ui: &mut Ui,
    setting: &settings::Setting,
    saved: Option<&str>,
    change: &mut Option<(String, Option<String>)>,
) -> bool {
    if setting.keybind || ui.available_width() < 180.
        || setting.choices.len() != 2
        || !setting.choices.iter().all(|(_, s)| matches!(s.as_str(), "ON" | "OFF"))
    {
        return false;
    }
    let selected = match saved {
        None => 0,
        Some(value) => match setting.choices.iter().position(|(v, _)| v == value) {
            Some(i) => i + 1,
            None => return false,
        },
    };
    let labels = ["Default".into(), title(&setting.choices[0].1), title(&setting.choices[1].1)];
    if let Some(i) = theme::segmented(
        ui, &setting.key, &labels.each_ref().map(String::as_str),
        Some(selected), Some(ui.available_width().min(280.)),
    ) {
        let value = i.checked_sub(1).map(|i| setting.choices[i].0.clone());
        *change = Some((setting.key.clone(), value));
    }
    if let Some(default) = ui.ctx().read_response(egui::Id::new(&setting.key).with(0_usize)) {
        default.on_hover_text("Use launch default");
    }
    true
}

pub(super) fn show(ui: &mut Ui, p: &Project, idle: bool) {
    let Ok(exe) = crate::project_exe(p) else {
        return;
    };
    let Some(catalog) = settings::installed(&exe) else {
        let root = crate::project_script_root(p);
        if root.join("crates/victory-gpu/src/host/menu.rs").is_file()
            && (crate::nvidia_rt::supported(&root) || crate::nvidia_rt::has_overlay_player(&root))
        {
            theme::card(ui, 14., |ui| {
                ui.strong("In-game F1 settings");
                note(
                    ui,
                    "Reinstall this project to enable its F1 settings editor.",
                );
            });
            ui.add_space(8.);
        }
        return;
    };
    let path = settings::profile(&p.repo);
    let old = settings::legacy(&catalog);
    let id = ui.make_persistent_id(("f1-options", &p.repo));
    let mut editor = ui
        .data_mut(|data| data.get_temp::<Editor>(id))
        .unwrap_or_default();
    if editor
        .read
        .as_ref()
        .is_none_or(|(at, _)| at.elapsed() >= Duration::from_secs(1))
    {
        editor.read = Some((
            Instant::now(),
            settings::effective(&path, old.as_deref()).map_err(|e| e.to_string()),
        ));
    }
    let mut change = None;
    theme::card(ui, 16., |ui| {
        ui.horizontal(|ui| {
            theme::icon(ui, theme::glyph::SETTINGS, 20., theme::pink());
            ui.label(
                RichText::new("In-game settings")
                    .font(theme::strong(20.))
                    .color(theme::white()),
            );
            theme::badge(ui, "F1", theme::lilac());
        });
        note(
            ui,
            if idle {
                "Changes save to this project and appear in F1 on your next launch."
            } else {
                "Close the running project to edit its F1 settings here."
            },
        );
        ui.add_space(8.);
        theme::field(
            ui,
            &mut editor.search,
            "Find an F1 setting",
            ui.available_width().min(420.),
            None,
        );
        ui.add_space(6.);
        let filter = editor.search.trim().to_ascii_lowercase();
        if filter.is_empty() {
            if let Some(g) = theme::segmented(
                ui,
                "f1-groups",
                &GROUPS,
                Some(editor.group),
                Some(ui.available_width().min(500.)),
            ) {
                editor.group = g;
            }
        }
        ui.add_space(6.);
        let Some((_, Ok(text))) = &editor.read else {
            if let Some((_, Err(e))) = &editor.read {
                ui.colored_label(theme::bad(), format!("Could not read F1 settings. {e}"));
            }
            return;
        };
        let saved = settings::values(text);
        let items: Vec<_> = catalog
            .settings
            .iter()
            .filter(|s| {
                if matches!(
                    (saved.get("VICTORY_MENU_CONSOLE").copied(), s.key.as_str()),
                    (Some("series-s"), "VICTORY_MENU_RES")
                        | (Some("series-x"), "VICTORY_MENU_S_RES")
                ) {
                    return false;
                }
                if filter.is_empty() {
                    group(&s.key) == editor.group
                } else {
                    s.label.to_ascii_lowercase().contains(&filter)
                        || s.key.to_ascii_lowercase().contains(&filter)
                }
            })
            .collect();
        if items.is_empty() {
            note(ui, "No matching settings.");
        }
        ui.add_enabled_ui(idle, |ui| {
            let columns = if ui.available_width() >= 490. { 2 } else { 1 };
            for chunk in items.chunks(columns) {
                ui.columns(columns, |cols| {
                    for (s, col) in chunk.iter().zip(cols) {
                        let value = saved.get(s.key.as_str()).copied();
                        let label = title(s.label.trim_start_matches("KEY: "));
                        col.label(RichText::new(&label).font(theme::strong(13.)));
                        if switch_row(col, s, value, &mut change) {
                            col.add_space(5.);
                            continue;
                        }
                        let current = value
                            .map(|v| {
                                if let Some((_, l)) = s.choices.iter().find(|(k, _)| k == v) {
                                    return title(l);
                                }
                                if s.keybind {
                                    if let Some(n) = v
                                        .strip_prefix("0x")
                                        .and_then(|x| u8::from_str_radix(x, 16).ok())
                                    {
                                        return key_label(n);
                                    }
                                }
                                v.to_owned()
                            })
                            .unwrap_or_else(|| "Use launch default".into());
                        egui::ComboBox::from_id_salt(("f1-choice", &s.key))
                            .width(col.available_width().max(50.))
                            .selected_text(current)
                            .show_ui(col, |ui| {
                                if ui
                                    .selectable_label(value.is_none(), "Use launch default")
                                    .clicked()
                                {
                                    change = Some((s.key.clone(), None));
                                }
                                if s.keybind {
                                    for key in
                                        (8u8..=254).filter(|k| crate::controller::native_key(*k))
                                    {
                                        let vk = format!("0x{key:02X}");
                                        if ui
                                            .selectable_label(
                                                value.is_some_and(|v| v.eq_ignore_ascii_case(&vk)),
                                                key_label(key),
                                            )
                                            .clicked()
                                        {
                                            change = Some((s.key.clone(), Some(vk)));
                                        }
                                    }
                                } else {
                                    for (v, label) in &s.choices {
                                        if ui
                                            .selectable_label(value == Some(v), title(label))
                                            .clicked()
                                        {
                                            change = Some((s.key.clone(), Some(v.clone())));
                                        }
                                    }
                                }
                            });
                        if s.key == "VICTORY_MENU_FRAMEGEN" {
                            note(col, "F1 shows Live once frame generation is ready. Choose a multiplier before Play to prepare it at startup. Starting with it off can require a restart to enable it.");
                        }
                        col.add_space(5.);
                    }
                });
            }
        });
        if let Some(error) = &editor.error {
            ui.colored_label(theme::bad(), error);
        }
    });
    if let Some((key, value)) = change {
        editor.error = settings::update(&path, old.as_deref(), &key, value.as_deref())
            .err()
            .map(|e| format!("Could not save F1 settings. {e}"));
        editor.read = None;
    }
    ui.data_mut(|data| data.insert_temp(id, editor));
    ui.add_space(8.);
}

#[test]
fn binary_f1_controls_can_save_an_empty_off_value_and_restore_the_launch_default() {
    use egui::{Event, PointerButton, RawInput};
    let setting = settings::Setting {
        key: "VICTORY_MOUSE_CAPTURE".into(),
        label: "MOUSE CAPTURE".into(),
        choices: vec![("1".into(), "ON".into()), ("".into(), "OFF".into())],
        keybind: false,
    };
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("f1-settings");
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let frame = |width: f32, events| {
        let text = settings::effective(&path, None).unwrap();
        let values = settings::values(&text);
        let mut change = None;
        let mut drew_switch = false;
        let _ = ctx.run(RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 320.))),
            events, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                drew_switch = switch_row(ui, &setting, values.get(setting.key.as_str()).copied(), &mut change);
            });
        });
        if let Some((key, value)) = change {
            settings::update(&path, None, &key, value.as_deref()).unwrap();
        }
        drew_switch
    };
    assert!(!frame(150., vec![]));
    assert!(frame(260., vec![]));
    for (index, expected) in [(2_usize, Some("")), (1, Some("1")), (0, None)] {
        let pos = ctx.read_response(egui::Id::new(&setting.key).with(index)).unwrap().rect.center();
        frame(260., vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(260., vec![Event::PointerButton {
                pos, button: PointerButton::Primary, pressed, modifiers: Default::default(),
            }]);
        }
        let written = settings::effective(&path, None).unwrap();
        assert_eq!(settings::values(&written).get(setting.key.as_str()).copied(), expected);
    }
}
