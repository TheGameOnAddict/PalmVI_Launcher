use super::*;
use crate::controller::{CONTROLS, Layout as PadLayout, Mode, Scheme};
use egui::{Align2, Color32, Id, Rect, pos2};

pub(super) fn key_label(v: u8) -> String {
    match v {
        1 => "Mouse 1".into(),
        2 => "Mouse 2".into(),
        4 => "Mouse 3".into(),
        5 => "Mouse 4".into(),
        6 => "Mouse 5".into(),
        0xdb => "[".into(),
        0xdd => "]".into(),
        0x60..=0x69 => format!("Num {}", v - 0x60),
        0x70..=0x87 => format!("F{}", v - 0x6f),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x2e => "Delete".into(),
        0xa4 => "Left Alt".into(),
        0xa5 => "Right Alt".into(),
        _ => super::project_setup::key_name(v),
    }
}

// Coordinates of each interactive control in the controller drawing.
const BUTTONS: [(f32, f32, &str); 24] = [
    (358., 109., "A"),
    (380., 87., "B"),
    (336., 87., "X"),
    (358., 65., "Y"),
    (97., 48., "LB"),
    (355., 48., "RB"),
    (105., 20., "LT"),
    (347., 20., "RT"),
    (195., 96., "View"),
    (257., 96., "Menu"),
    (101., 97., "L3"),
    (291., 156., "R3"),
    (164., 135., "↑"),
    (164., 177., "↓"),
    (143., 156., "←"),
    (185., 156., "→"),
    (101., 74., "↑"),
    (101., 120., "↓"),
    (78., 97., "←"),
    (124., 97., "→"),
    (291., 133., "↑"),
    (291., 179., "↓"),
    (268., 156., "←"),
    (314., 156., "→"),
];

fn controller_image(ui: &Ui, rect: Rect) {
    let id = Id::new("palmvi-pearl-controller");
    let texture = ui
        .data_mut(|data| data.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let rgba = image::load_from_memory(include_bytes!("../../data/controller-pearl.png"))
                .expect("bundled controller illustration")
                .into_rgba8();
            let bitmap = egui::ColorImage::from_rgba_unmultiplied(
                [rgba.width() as usize, rgba.height() as usize],
                rgba.as_raw(),
            );
            let texture =
                ui.ctx()
                    .load_texture("PalmVI controller", bitmap, egui::TextureOptions::LINEAR);
            ui.data_mut(|data| data.insert_temp(id, texture.clone()));
            texture
        });
    egui::Image::new(&texture).paint_at(ui, rect);
}

const LEFT: [usize; 12] = [8, 4, 6, 12, 14, 13, 15, 10, 16, 17, 18, 19];
const RIGHT: [usize; 12] = [9, 5, 7, 3, 2, 1, 0, 11, 20, 21, 22, 23];

fn binding_chart(
    ui: &mut Ui,
    scope: Id,
    keys: &[Option<u8>; 24],
    scheme: Option<Scheme>,
    capture: &mut Option<Capture>,
    physical: bool,
) {
    let rows = if physical { 8 } else { 12 };
    let count = rows * 2;
    let legend = |v: u8| {
        if physical {
            CONTROLS[usize::from(v)].0.to_owned()
        } else {
            key_label(v)
        }
    };
    let width = ui.available_width();
    let wide = width >= 650.;
    let single = width < 380.;
    let row_h: f32 = 29.;
    let rows_h = row_h * (if single { count } else { rows }) as f32;
    let pad_w = if wide {
        (width * 0.41).min(490.)
    } else {
        (width * 0.78).min(330.)
    };
    let pad_h = pad_w * 242. / 450.;
    let height = if wide {
        rows_h.max(pad_h)
    } else {
        pad_h + 14. + rows_h
    };
    let (board, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let center_y = if wide {
        board.center().y
    } else {
        board.top() + pad_h / 2.
    };
    let pad = Rect::from_center_size(pos2(board.center().x, center_y), vec2(pad_w, pad_h));
    if wide {
        let mut glow = egui::Mesh::default();
        let accent = theme::lilac();
        glow.colored_vertex(
            pad.center(),
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 45),
        );
        for i in 0..48 {
            let angle = std::f32::consts::TAU * i as f32 / 48.;
            glow.colored_vertex(
                pad.center() + vec2(angle.cos() * pad_w * 0.5, angle.sin() * pad_h * 0.70),
                Color32::TRANSPARENT,
            );
        }
        for i in 0..48 {
            glow.add_triangle(0, i + 1, (i + 1) % 48 + 1);
        }
        ui.painter().add(egui::Shape::mesh(glow));
        let name = match scheme {
            Some(Scheme::Walking) => "ON FOOT",
            Some(Scheme::Driving) => "LAND / WATER VEHICLES",
            None => "CONTROLLER",
        };
        let title = pos2(pad.center().x, (pad.top() - 29.).max(board.top() + 10.));
        ui.painter().text(
            title,
            Align2::CENTER_CENTER,
            name,
            theme::display(19.),
            theme::white(),
        );
        ui.painter().line_segment(
            [title + vec2(0., 14.), pos2(title.x, pad.top() + 4.)],
            Stroke::new(1_f32, theme::pink()),
        );
    }
    controller_image(ui, pad);
    let scale = pad.width() / 450.;
    let hotspot = |i: usize| {
        let (x, y, _) = BUTTONS[i];
        Rect::from_center_size(
            pad.min + vec2(x, y) * scale,
            vec2(if matches!(i, 4..=7) { 44. } else { 21. }, 21.) * scale,
        )
    };
    let pointed = ui
        .rect_contains_pointer(pad)
        .then(|| ui.input(|i| i.pointer.hover_pos()))
        .flatten()
        .and_then(|pos| (0..count).find(|&i| hotspot(i).contains(pos)));
    let columns_top = if wide {
        board.top()
    } else {
        pad.bottom() + 14.
    };
    let col_w = if single {
        width
    } else if wide {
        (width - pad_w) / 2. - 8.
    } else {
        (width - 12.) / 2.
    };
    let mut highlighted = capture.as_ref().map(|c| c.index);
    for (side, indices) in [LEFT, RIGHT].iter().enumerate() {
        for (row, &i) in indices.iter().take(rows).enumerate() {
            let x = if side == 0 || single {
                board.left()
            } else {
                board.right() - col_w
            };
            let y = columns_top + (row + if single { side * rows } else { 0 }) as f32 * row_h;
            let rect = Rect::from_min_size(pos2(x, y), vec2(col_w, row_h - 1.));
            let response = ui.interact(
                rect,
                scope.with(("row", i)),
                if keys[i].is_some() {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let selected = capture.as_ref().is_some_and(|c| c.index == i);
            let label = scheme.map_or(CONTROLS[i].0, |s| s.action(i));
            let binding = keys[i].map(legend).unwrap_or_else(|| "—".into());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    keys[i].is_some(),
                    format!("{label} · {binding}"),
                )
            });
            if selected || response.hovered() || pointed == Some(i) {
                ui.painter().rect_filled(rect, 5., theme::raised());
                highlighted = Some(i);
            }
            let tint = if selected {
                theme::pink()
            } else if keys[i].is_some() {
                theme::white()
            } else {
                theme::faint()
            };
            let key = if selected && !physical {
                "Press key…"
            } else {
                &binding
            };
            let key_w = (col_w * 0.36).clamp(34., 85.);
            let badge = Rect::from_min_max(
                pos2(rect.right() - key_w - 3., y + 4.),
                pos2(rect.right() - 3., y + row_h - 5.),
            );
            ui.painter().rect(
                badge,
                5.,
                theme::deep(),
                Stroke::new(
                    1_f32,
                    if selected {
                        theme::pink()
                    } else {
                        theme::line_strong()
                    },
                ),
            );
            let g = theme::one_line(ui, key, theme::strong(12.), tint, badge.width() - 5.);
            ui.painter().galley(badge.center() - g.size() / 2., g, tint);
            let code = match i {
                16..=19 => "LS",
                20..=23 => "RS",
                12..=15 => "D",
                _ => BUTTONS[i].2,
            };
            let with_code = scheme.is_some() && col_w >= 174.;
            let offset = if with_code { 32. } else { 4. };
            if with_code {
                ui.painter().text(
                    pos2(x + 14., rect.center().y),
                    Align2::CENTER_CENTER,
                    code,
                    theme::strong(10.),
                    theme::muted(),
                );
            }
            let g = theme::one_line(
                ui,
                label,
                theme::strong(13.),
                tint,
                (badge.left() - x - offset - 3.).max(10.),
            );
            ui.painter()
                .galley(pos2(x + offset, rect.center().y - g.size().y / 2.), g, tint);
            ui.painter().line_segment(
                [rect.left_bottom(), rect.right_bottom()],
                Stroke::new(0.5_f32, theme::line_strong()),
            );
            if response
                .on_hover_text(format!("{label} · {} · {binding}", CONTROLS[i].0))
                .clicked()
                && keys[i].is_some()
            {
                *capture = Some(Capture {
                    index: i,
                    ready: false,
                });
            }
        }
    }
    for i in 0..count {
        let area = hotspot(i);
        let response = ui.interact(
            area,
            scope.with(("pad", i)),
            if keys[i].is_some() {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if response.hovered() || highlighted == Some(i) {
            ui.painter().circle_stroke(
                area.center(),
                area.height() / 2. + 2.,
                Stroke::new(2_f32, theme::pink()),
            );
        }
        let label = scheme.map_or(CONTROLS[i].0, |s| s.action(i));
        if let Some(key) = keys[i] {
            if response
                .on_hover_text(format!("{label} · {}", legend(key)))
                .clicked()
            {
                *capture = Some(Capture {
                    index: i,
                    ready: false,
                });
            }
        }
    }
}

#[derive(Clone)]
struct Capture {
    index: usize,
    ready: bool,
}

#[cfg(windows)]
fn captured(ready: &mut bool, virtual_mode: bool) -> Option<u8> {
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::GetAsyncKeyState,
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    };
    let mut owner = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut owner);
    }
    if owner != std::process::id() {
        *ready = false;
        return None;
    }
    // Only inspect key presses while this focused binding editor is listening.
    let pressed = (8..=254)
        .filter(|v| !matches!(v, 16..=18 | 0x5b | 0x5c))
        .find(|&v| unsafe { GetAsyncKeyState(i32::from(v)) } < 0);
    if pressed.is_none() {
        *ready = true;
    }
    pressed.filter(|&vk| {
        *ready
            && if virtual_mode {
                vk != 0x77
            } else {
                crate::controller::native_key(vk)
            }
    })
}
#[cfg(not(windows))]
fn captured(_: &mut bool, _: bool) -> Option<u8> {
    None
}

/// None as the value means restore the runner/global default.
pub(super) fn diagram(
    ui: &mut Ui,
    scope: Id,
    keys: &[Option<u8>; 24],
    virtual_mode: bool,
    scheme: Option<Scheme>,
) -> Option<(usize, Option<u8>)> {
    let mut capture = ui
        .is_enabled()
        .then(|| ui.data(|d| d.get_temp::<Capture>(scope)))
        .flatten();
    binding_chart(ui, scope, keys, scheme, &mut capture, false);
    let mut change = None;
    if let Some(mut c) = capture.take() {
        ui.label(format!(
            "{} · currently {}. Press the new key.",
            scheme.map_or(CONTROLS[c.index].0, |s| s.action(c.index)),
            key_label(keys[c.index].unwrap_or(0))
        ));
        let mut finished = false;
        if let Some(v) = captured(&mut c.ready, virtual_mode) {
            change = Some((c.index, Some(v)));
            finished = true;
        }
        ui.horizontal_wrapped(|ui| {
            if virtual_mode {
                for v in [1, 2, 4, 5, 6] {
                    if theme::small(ui, Look::Secondary, None, &key_label(v), true).clicked() {
                        change = Some((c.index, Some(v)));
                        finished = true;
                    }
                }
            }
            if theme::small(ui, Look::Secondary, None, "Restore default", true).clicked() {
                change = Some((c.index, None));
                finished = true;
            }
            if theme::small(ui, Look::Ghost, None, "Cancel", true).clicked() {
                finished = true;
            }
        });
        if !finished {
            capture = Some(c);
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
    }
    ui.data_mut(|d| {
        if let Some(c) = capture {
            d.insert_temp(scope, c);
        } else {
            d.remove::<Capture>(scope);
        }
    });
    change
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Bindings,
    Camera,
    Keycaps,
}

pub(super) fn pages(ui: &mut Ui, mode: Mode) -> Page {
    if mode == Mode::Runner {
        return Page::Bindings;
    }
    let id = ui.make_persistent_id("controls-page");
    let mut page = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let sections = [
        (Page::Bindings, "Bindings"),
        (Page::Camera, "Camera"),
        (Page::Keycaps, "Keycaps"),
    ];
    let items: Vec<_> = sections
        .iter()
        .enumerate()
        .map(|(i, (_, name))| (i, (*name).to_owned()))
        .collect();
    let active = sections.iter().position(|(p, _)| *p == page).unwrap_or(0);
    if let Some(next) = super::studio::widgets::tabs(ui, &items, active) {
        page = sections[next].0;
    }
    ui.data_mut(|d| d.insert_temp(id, page));
    page
}

fn choice<T: PartialEq>(ui: &mut Ui, value: &mut T, option: T, label: &str) -> bool {
    let look = if *value == option {
        Look::Primary
    } else {
        Look::Secondary
    };
    let response = theme::small(ui, look, None, label, true);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::RadioButton,
            ui.is_enabled(),
            *value == option,
            label,
        )
    });
    if response.clicked() && *value != option {
        *value = option;
        true
    } else {
        false
    }
}

pub(super) fn input_method(ui: &mut Ui, layout: &mut PadLayout) {
    title(ui, "Input method");
    ui.horizontal_wrapped(|ui| {
        let mut mouse = layout.mode != Mode::Runner;
        if choice(ui, &mut mouse, false, "Controller") {
            layout.last_mouse_mode = layout.mode;
            layout.mode = Mode::Runner;
        }
        if choice(ui, &mut mouse, true, "Mouse & keyboard") {
            layout.mode = if layout.last_mouse_mode == Mode::Runner {
                Mode::Universal
            } else {
                layout.last_mouse_mode
            };
        }
    });
    if layout.mode != Mode::Runner {
        ui.collapsing("Input compatibility", |ui| {
            ui.horizontal_wrapped(|ui| {
                for (mode, label) in [(Mode::Universal, "Automatic"), (Mode::Native, "Project native"), (Mode::Virtual, "Virtual controller")] {
                    if choice(ui, &mut layout.mode, mode, label) { layout.last_mouse_mode = mode; }
                }
            });
            note(ui, "Automatic uses the input support available in the player. Virtual controller requires ViGEmBus.");
        });
    }
}

pub(super) fn title(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::strong(19.))
            .color(theme::white()),
    );
    ui.add_space(4.);
}

pub(super) fn panel(ui: &mut Ui, layout: &mut PadLayout, page: Page) {
    if layout.mode == Mode::Runner {
        title(ui, "Controller buttons");
        physical_buttons(ui, layout);
        return;
    }
    match page {
        Page::Bindings => {
            title(ui, "Button mapping");
            bindings(ui, layout);
            if layout.uses_mapper() {
                ui.add_space(12.);
                ui.separator();
                title(ui, "Scheme switching");
                theme::toggle(
                    ui,
                    &mut layout.schemes_enabled,
                    "On foot and driving",
                    "Switch between the two layouts while playing.",
                );
                if layout.uses_schemes() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Starting scheme");
                        choice(ui, &mut layout.start_scheme, Scheme::Walking, "Walking");
                        choice(ui, &mut layout.start_scheme, Scheme::Driving, "Driving");
                    });
                    let scope = ui.id().with("scheme-shortcuts");
                    scheme_shortcuts(ui, layout, scope);
                    note(
                        ui,
                        "The active scheme appears at the top center. Compatible players draw it directly into the game.",
                    );
                }
                if layout.mode == Mode::Universal {
                    note(
                        ui,
                        "Neptune’s built-in bindings work without a driver. Custom live schemes on its prebuilt player require ViGEmBus.",
                    );
                }
            }
        }
        Page::Camera => camera(ui, layout),
        Page::Keycaps => {
            title(ui, "In-game keycaps");
            if layout.uses_mapper() {
                theme::toggle(
                    ui,
                    &mut layout.keyboard_prompts,
                    "Show keycaps in game",
                    "Show your assigned keys and mouse buttons in supported prompts.",
                );
                if layout.keyboard_prompts {
                    if layout.uses_schemes() {
                        theme::toggle(
                            ui,
                            &mut layout.dual_prompts,
                            "Pair scheme bindings",
                            "Show walking above driving when an action uses different keys.",
                        );
                    }
                    ui.separator();
                    prompt_colors(ui, layout);
                }
            } else {
                note(
                    ui,
                    "Choose Mouse & keyboard or Virtual pad as the input method to customize in-game keycaps.",
                );
            }
        }
    }
}

fn physical_buttons(ui: &mut Ui, layout: &mut PadLayout) {
    let scope = ui.make_persistent_id("physical-button-swap");
    let first = ui.data(|d| d.get_temp::<usize>(scope));
    let mut selected = first.map(|index| Capture {
        index,
        ready: false,
    });
    let keys = std::array::from_fn(|i| (i < 16).then(|| layout.pad_output(i) as u8));
    if let Some(i) = first {
        ui.label(format!("Select the button to swap with {}.", CONTROLS[i].0));
    } else {
        note(
            ui,
            "Select two buttons to swap what they send to the game. The sticks keep their normal movement.",
        );
    }
    binding_chart(ui, scope, &keys, None, &mut selected, true);
    if let Some(second) = selected.map(|c| c.index).filter(|v| Some(*v) != first) {
        if let Some(first) = first {
            layout.swap_pad_buttons(first, second);
            ui.data_mut(|d| d.remove::<usize>(scope));
        } else {
            ui.data_mut(|d| d.insert_temp(scope, second));
        }
    }
    ui.horizontal_wrapped(|ui| {
        if first.is_some() && theme::small(ui, Look::Ghost, None, "Cancel", true).clicked() {
            ui.data_mut(|d| d.remove::<usize>(scope));
        }
        if (0..16).any(|i| layout.pad_output(i) != i)
            && theme::small(ui, Look::Ghost, None, "Restore button layout", true).clicked()
        {
            layout.reset_pad_buttons();
            ui.data_mut(|d| d.remove::<usize>(scope));
        }
    });
    note(
        ui,
        "Button swaps require a compatible player. Reinstall an existing source build once to enable them.",
    );
}

fn camera(ui: &mut Ui, layout: &mut PadLayout) {
    title(ui, "Mouse camera");
    if !layout.uses_mapper() {
        note(
            ui,
            "PalmVI camera tuning is available with Mouse & keyboard or Virtual pad input.",
        );
        return;
    }
    note(
        ui,
        if layout.mode == Mode::Universal {
            "Click the game or press F9 to capture the mouse. Esc releases it for menus."
        } else {
            "F8 toggles mouse look. Switching windows releases input."
        },
    );
    ui.add_space(8.);
    ui.add(egui::Slider::new(&mut layout.sensitivity, 0.1..=5.).text("Mouse sensitivity"));
    if layout.mode == Mode::Universal {
        ui.add_space(8.);
        theme::toggle(
            ui,
            &mut layout.experimental_mouse,
            "Calibrated mouse response",
            "Tune slow swipes and the speed needed for a full turn.",
        );
        if layout.experimental_mouse {
            ui.add(egui::Slider::new(&mut layout.full_turn_speed, 1000.0..=64000.0).logarithmic(true).integer().text("Full stick speed (counts/s)"))
                .on_hover_text("Raise this if slow swipes turn farther than fast swipes. Lower it if you cannot reach full turning speed.");
            let mut assist = layout.slow_look_assist * 100.;
            if ui
                .add(
                    egui::Slider::new(&mut assist, 0.0..=35.)
                        .integer()
                        .suffix("%")
                        .text("Slow mouse assist"),
                )
                .changed()
            {
                layout.slow_look_assist = assist / 100.;
            }
            theme::toggle(
                ui,
                &mut layout.prefer_mouse_device,
                "Prefer native mouse motion",
                "Deliver mouse motion directly when the game reads a mouse device.",
            );
        }
    } else {
        let mut deadzone = layout.mouse_deadzone * 100.;
        if ui
            .add(
                egui::Slider::new(&mut deadzone, 0.0..=35.)
                    .integer()
                    .suffix("%")
                    .text("Stick deadzone compensation"),
            )
            .changed()
        {
            layout.mouse_deadzone = deadzone / 100.;
        }
    }
    theme::toggle(
        ui,
        &mut layout.invert_y,
        "Invert vertical look",
        "Moving the mouse up tilts the camera down.",
    );
    ui.separator();
    let id = ui.id().with("driver-status");
    #[cfg(windows)]
    if theme::small(
        ui,
        Look::Secondary,
        None,
        "Check virtual controller driver",
        true,
    )
    .clicked()
    {
        let ready = vigem_client::Client::connect().is_ok();
        ui.data_mut(|d| d.insert_temp(id, ready));
    }
    if let Some(ready) = ui.data(|d| d.get_temp::<bool>(id)) {
        note(
            ui,
            if ready {
                "ViGEmBus is ready."
            } else {
                "ViGEmBus is unavailable."
            },
        );
    }
}

fn bindings(ui: &mut Ui, layout: &mut PadLayout) {
    let mut editing = Scheme::Walking;
    let binding_scope = ui.id().with(("controller-edit", layout.mode as u8));
    if layout.uses_schemes() {
        let scope = ui.id().with("scheme-editor");
        editing = ui
            .data(|d| d.get_temp::<Scheme>(scope))
            .unwrap_or(layout.start_scheme);
        ui.horizontal(|ui| {
            for (s, label) in [
                (Scheme::Walking, "On foot"),
                (Scheme::Driving, "Land / water vehicles"),
            ] {
                let look = if editing == s {
                    theme::Look::Primary
                } else {
                    theme::Look::Secondary
                };
                if theme::small(ui, look, None, label, true).clicked() && editing != s {
                    ui.data_mut(|d| d.remove::<Capture>(binding_scope.with(editing as u8)));
                    editing = s;
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(scope, editing));
    }
    note(
        ui,
        "Select an action or a controller button, then press the key to bind.",
    );
    let keys = std::array::from_fn(|i| Some(layout.key_for(editing, i)));

    if let Some((i, new)) = diagram(
        ui,
        binding_scope.with(editing as u8),
        &keys,
        layout.uses_mapper(),
        layout.uses_schemes().then_some(editing),
    ) {
        let name = CONTROLS[i].0;
        if layout.mode == Mode::Runner && new.is_some() {
            layout.mode = Mode::Native;
        }
        if layout.uses_schemes()
            && new.is_some_and(|key| {
                [layout.scheme_prev_key, layout.scheme_next_key, 0x78].contains(&key)
            })
        {
            ui.label("That key is used for scheme switching or mouse capture.");
            return;
        }
        let bindings = if layout.uses_schemes() && editing == Scheme::Driving {
            &mut layout.driving_bindings
        } else if layout.uses_mapper() {
            &mut layout.virtual_bindings
        } else {
            &mut layout.bindings
        };
        if let Some(v) = new {
            bindings.insert(name.into(), v);
        } else {
            bindings.remove(name);
        }
    }
}

fn prompt_colors(ui: &mut Ui, layout: &mut PadLayout) {
    let schemes = layout.uses_schemes();
    let paired = schemes && layout.dual_prompts;
    let sample = if paired {
        [2, 0, 1, 3, 4, 5, 6, 7]
            .into_iter()
            .find(|&i| layout.key_for(Scheme::Walking, i) != layout.key_for(Scheme::Driving, i))
            .unwrap_or(2)
    } else {
        2
    };
    ui.horizontal(|ui| {
        keycap_sample(ui, layout, sample);
        ui.vertical(|ui| {
            let [width, height] = layout.keycap_pixels();
            ui.label(RichText::new("Live preview").font(theme::strong(16.)));
            note(ui, &format!("{width} × {height} px · Actual size"));
        });
    });
    ui.add_space(8.);
    theme::caps(ui, "Shape and finish", 11., theme::lilac());
    ui.horizontal_wrapped(|ui| {
        for style in crate::controller::PromptStyle::ALL {
            choice(ui, &mut layout.prompt_style, style, style.name());
        }
    });
    theme::toggle(
        ui,
        &mut layout.prompt_depth,
        "Raised edge",
        "Add depth within the selected keycap dimensions.",
    );
    ui.separator();
    theme::caps(ui, "Typography", 11., theme::lilac());
    ui.horizontal_wrapped(|ui| {
        choice(
            ui,
            &mut layout.prompt_font,
            crate::controller::PromptFont::Josefin,
            "Josefin Sans",
        );
        choice(
            ui,
            &mut layout.prompt_font,
            crate::controller::PromptFont::Condensed,
            "Big Shoulders",
        );
        ui.separator();
        for (selected, label) in [
            (&mut layout.prompt_bold, "Bold"),
            (&mut layout.prompt_italic, "Italic"),
        ] {
            let look = if *selected {
                Look::Primary
            } else {
                Look::Secondary
            };
            if theme::small(ui, look, None, label, true).clicked() {
                *selected = !*selected;
            }
        }
    });
    ui.add(
        egui::Slider::new(&mut layout.prompt_text_percent, 25..=175)
            .suffix("%")
            .text("Font size"),
    )
    .on_hover_text("Long labels shrink to fit the keycap.");
    ui.separator();
    theme::caps(ui, "Dimensions", 11., theme::lilac());
    let mut dims = layout.keycap_pixels();
    ui.horizontal_wrapped(|ui| {
        for (size, name) in [([27, 27], "Standard"), ([36, 45], "Expanded")] {
            if choice(ui, &mut dims, size, name) {
                layout.prompt_dimensions = Some(size);
            }
        }
    });
    for (index, label) in ["Width", "Height"].into_iter().enumerate() {
        if ui
            .add(
                egui::Slider::new(&mut dims[index], 1..=64)
                    .suffix(" px")
                    .text(label),
            )
            .changed()
        {
            layout.prompt_dimensions = Some(dims);
        }
    }
    note(ui, "Click a number to enter an exact size.");
    ui.separator();
    theme::caps(ui, "Palette", 11., theme::lilac());
    ui.horizontal_wrapped(|ui| {
        for (label, color) in [
            (
                if schemes { "Walking" } else { "Lettering" },
                &mut layout.prompt_colors.walking,
            ),
            ("Driving", &mut layout.prompt_colors.driving),
            ("Background", &mut layout.prompt_colors.background),
        ] {
            if label == "Driving" && !schemes {
                continue;
            }
            ui.color_edit_button_srgb(color);
            ui.label(label);
            ui.add_space(4.);
        }
    });
    ui.horizontal_wrapped(|ui| {
        if theme::small(ui, Look::Secondary, None, "Use style colors", true).clicked() {
            layout.prompt_colors = layout.prompt_style.palette();
        }
        if theme::small(ui, Look::Ghost, None, "Reset colors", true).clicked() {
            layout.prompt_colors = Default::default();
        }
    });
    note(
        ui,
        if paired {
            "Shared keys use the walking color. Colors apply on the next launch."
        } else {
            "Colors apply on the next launch."
        },
    );
}

fn keycap_sample(ui: &mut Ui, layout: &PadLayout, index: usize) {
    let dims = layout.keycap_pixels();
    let colors = layout.prompt_colors;
    let button = [30, 31, 32, 33, 34, 36, 35, 37][index];
    let key = Id::new((
        (
            button,
            layout.key_for(Scheme::Walking, index),
            layout.key_for(Scheme::Driving, index),
            layout.uses_schemes(),
            layout.dual_prompts,
            layout.start_scheme as u8,
        ),
        (
            layout.prompt_style as u8,
            layout.prompt_font as u8,
            layout.prompt_bold,
            layout.prompt_italic,
            layout.prompt_depth,
            layout.prompt_text_percent,
            dims,
        ),
        (colors.walking, colors.driving, colors.background),
    ));
    let cache = ui.id().with("prompt-preview-texture");
    let old = ui.data(|d| d.get_temp::<(Id, egui::TextureHandle)>(cache));
    let texture = match old {
        Some((previous, tex)) if previous == key => tex,
        _ => {
            let image = crate::controller::prompt_preview::render(layout, button);
            let tex = ui
                .ctx()
                .load_texture("HUD keycap", image, egui::TextureOptions::NEAREST);
            ui.data_mut(|d| d.insert_temp(cache, (key, tex.clone())));
            tex
        }
    };
    let ppp = ui.ctx().pixels_per_point();
    let size = vec2(f32::from(dims[0]), f32::from(dims[1])) / ppp;
    let (stage, _) = ui.allocate_exact_size(
        vec2(94.0_f32.max(size.x + 12.), 76.0_f32.max(size.y + 12.)),
        Sense::hover(),
    );
    ui.painter().rect_filled(stage, 6., theme::deep());
    let top_left = stage.center() - size / 2.;
    let origin = pos2(
        (top_left.x * ppp).round() / ppp,
        (top_left.y * ppp).round() / ppp,
    );
    ui.painter().image(
        texture.id(),
        Rect::from_min_size(origin, size),
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        Color32::WHITE,
    );
}

fn scheme_shortcuts(ui: &mut Ui, layout: &mut PadLayout, scope: Id) {
    let id = scope.with("shortcut");
    let mut edit = ui
        .is_enabled()
        .then(|| ui.data(|d| d.get_temp::<(bool, bool)>(id)))
        .flatten();
    ui.horizontal_wrapped(|ui| {
        for (next, key, title) in [
            (false, layout.scheme_prev_key, "Previous"),
            (true, layout.scheme_next_key, "Next"),
        ] {
            if ui.button(format!("{title}   {}", key_label(key))).clicked() {
                edit = Some((next, false));
            }
        }
    });
    if let Some((next, mut ready)) = edit {
        ui.label(if next {
            "Press the new next-scheme key"
        } else {
            "Press the new previous-scheme key"
        });
        edit = Some((next, ready));
        if let Some(key) = captured(&mut ready, true) {
            if crate::controller::valid_shortcut(layout, key)
                && key
                    != if next {
                        layout.scheme_prev_key
                    } else {
                        layout.scheme_next_key
                    }
            {
                if next {
                    layout.scheme_next_key = key
                } else {
                    layout.scheme_prev_key = key
                }
                edit = None;
            } else {
                ui.label("That key already controls the game or another shortcut.");
            }
        }
        if edit.is_some() {
            edit = Some((next, ready));
        }
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                edit = None;
            }
            let default = if next { 0xdd } else { 0xdb };
            if ui
                .add_enabled(
                    crate::controller::valid_shortcut(layout, default)
                        && default
                            != if next {
                                layout.scheme_prev_key
                            } else {
                                layout.scheme_next_key
                            },
                    egui::Button::new("Restore default"),
                )
                .clicked()
            {
                if next {
                    layout.scheme_next_key = default
                } else {
                    layout.scheme_prev_key = default
                };
                edit = None;
            }
        });
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
    ui.data_mut(|d| {
        if let Some(value) = edit {
            d.insert_temp(id, value)
        } else {
            d.remove::<(bool, bool)>(id)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_size_preview_draws_the_same_number_of_physical_pixels_at_each_dpi() {
        let layout = PadLayout {
            mode: Mode::Universal,
            prompt_dimensions: Some([41, 57]),
            ..Default::default()
        };
        for dpi in [1., 1.25, 1.5, 2.] {
            let ctx = egui::Context::default();
            let mut input = egui::RawInput::default();
            let viewport = input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
            viewport.native_pixels_per_point = Some(dpi);
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| keycap_sample(ui, &layout, 2));
            });
            assert_eq!(output.pixels_per_point, dpi);
            let rect = ctx
                .tessellate(output.shapes, dpi)
                .into_iter()
                .find_map(|p| match p.primitive {
                    egui::epaint::Primitive::Mesh(m)
                        if m.texture_id != egui::TextureId::default() =>
                    {
                        Some(m.calc_bounds())
                    }
                    _ => None,
                })
                .expect("keycap texture");
            assert!(
                (rect.width() * dpi - 41.).abs() < 0.01,
                "width at {dpi}x: {rect:?}"
            );
            assert!(
                (rect.height() * dpi - 57.).abs() < 0.01,
                "height at {dpi}x: {rect:?}"
            );
        }
    }

    #[test]
    fn chart_rows_and_controller_hotspots_start_the_same_rebind_after_resize() {
        use egui::{Event, PointerButton, RawInput};
        for width in [360., 560., 960.] {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let scope = Id::new("binding-chart-test");
            let keys = std::array::from_fn(|_| Some(b'K'));
            let mut capture = None;
            let mut frame = |events: Vec<Event>| {
                let _ = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(width, 1200.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            binding_chart(
                                ui,
                                scope,
                                &keys,
                                Some(Scheme::Driving),
                                &mut capture,
                                false,
                            )
                        });
                    },
                );
                capture.as_ref().map(|c| c.index)
            };
            frame(vec![]);
            for (part, i) in [("row", 7usize), ("pad", 2usize)] {
                let p = ctx
                    .read_response(scope.with((part, i)))
                    .unwrap()
                    .rect
                    .center();
                for pressed in [true, false] {
                    let selected = frame(vec![
                        Event::PointerMoved(p),
                        Event::PointerButton {
                            pos: p,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ]);
                    if !pressed {
                        assert_eq!(selected, Some(i), "{part} at {width}");
                    }
                }
            }
        }
    }
}
