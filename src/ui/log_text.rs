use super::*;

// An egui TextEdit builds geometry for the whole string, including offscreen text.
const PAGE_BYTES: usize = 8192;
fn pages(mut left: &str) -> Vec<&str> {
    let mut pages = Vec::new();
    while left.len() > PAGE_BYTES {
        let mut end = PAGE_BYTES;
        while !left.is_char_boundary(end) {
            end -= 1;
        }
        if let Some(line) = left[..end].rfind('\n').filter(|n| *n >= PAGE_BYTES / 2) {
            end = line + 1;
        }
        pages.push(&left[..end]);
        left = &left[end..];
    }
    pages.push(left);
    pages
}

pub(super) fn show(ui: &mut Ui, text: &str, height: f32, follow: bool) {
    let pages = pages(text);
    let last = pages.len() - 1;
    let anchor = ui.id().with("log-page");
    let mut picked = ui
        .data(|d| d.get_temp::<usize>(anchor))
        .unwrap_or(if follow { usize::MAX } else { 0 });
    let mut page = picked.min(last);
    if last > 0 {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(page > 0, egui::Button::new("Previous"))
                .clicked()
            {
                page -= 1;
                picked = page;
            }
            ui.label(format!("{} / {}", page + 1, pages.len()));
            if ui
                .add_enabled(page < last, egui::Button::new("Next"))
                .clicked()
            {
                page += 1;
                picked = if follow && page == last {
                    usize::MAX
                } else {
                    page
                };
            }
            if follow && picked != usize::MAX && ui.button("Follow latest").clicked() {
                page = last;
                picked = usize::MAX;
            }
        });
    }
    ui.data_mut(|d| d.insert_temp(anchor, picked));
    let id = anchor.with(("text", page));
    let all = anchor.with("select-all");
    let focus = ui.memory(|m| m.has_focus(id));
    if focus && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::A)) {
        ui.data_mut(|d| d.insert_temp(all, true));
    } else if !focus || ui.input(|i| i.pointer.any_pressed() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, modifiers, .. } if !modifiers.command))) {
        ui.data_mut(|d| d.remove::<bool>(all));
    }
    let copy_all = focus
        && ui.data(|d| d.get_temp::<bool>(all).unwrap_or(false))
        && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)));
    egui::ScrollArea::vertical()
        .id_salt(("log-scroll", page))
        .max_height(height)
        .stick_to_bottom(follow && picked == usize::MAX)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_min_height(height);
            let mut slice = pages[page];
            ui.add(
                egui::TextEdit::multiline(&mut slice)
                    .id(id)
                    .font(theme::mono(12.0))
                    .desired_width(f32::INFINITY)
                    .desired_rows(1)
                    .frame(false),
            );
        });
    if copy_all {
        ui.ctx().copy_text(text.to_owned());
    }
}

#[cfg(test)]
#[test]
fn pages_bound_geometry_without_losing_unicode_or_long_lines() {
    let log = format!("{}\n{}end", "input\n".repeat(3000), "🎮".repeat(9000));
    let parts = pages(&log);
    assert!(parts.iter().all(|p| p.len() <= PAGE_BYTES));
    assert_eq!(parts.concat(), log);
}
