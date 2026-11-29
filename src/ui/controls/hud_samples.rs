use super::{note, theme, Look, Ui};
use eframe::egui;
use std::path::{Path, PathBuf};

const STATES: [(&str, &str); 4] = [
    ("On foot", "on-foot"),
    ("Driver", "driver"),
    ("Passenger", "passenger"),
    ("Failed entry", "failed-entry"),
];

#[derive(Clone, Default)]
struct Samples {
    paths: Vec<(u8, PathBuf)>,
    selected: usize,
    texture: Option<Result<egui::TextureHandle, String>>,
}

#[derive(Clone, Default)]
struct Gallery {
    groups: [Samples; 4],
    error: Option<String>,
    opened_at: f64,
}

impl Gallery {
    fn open(folder: &Path, opened_at: f64) -> Self {
        let mut gallery = Self {
            opened_at,
            ..Default::default()
        };
        let files = match folder.read_dir() {
            Ok(files) => files,
            Err(error) => {
                gallery.error = Some(format!("Could not open the HUD sample folder. {error}"));
                return gallery;
            }
        };
        for entry in files.flatten() {
            let filename = entry.file_name();
            let Some((number, state)) = filename
                .to_str()
                .and_then(|n| n.strip_suffix(".png"))
                .and_then(|stem| stem.split_once('-'))
            else {
                continue;
            };
            let Some(number) = number.parse::<u8>().ok().filter(|n| (1..=24).contains(n)) else {
                continue;
            };
            if let Some(index) = STATES.iter().position(|&(_, tag)| tag == state) {
                gallery.groups[index].paths.push((number, entry.path()));
            }
        }
        for group in &mut gallery.groups {
            group.paths.sort_by_key(|(n, _)| *n);
            group.selected = group.paths.len().saturating_sub(1);
        }
        gallery
    }
}

impl Samples {
    fn show(&mut self, ui: &mut Ui, label: &str) {
        theme::card(ui, 10., |ui| {
            ui.horizontal(|ui| {
                ui.strong(label);
                if self.paths.len() > 1 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::small(
                            ui,
                            Look::Ghost,
                            None,
                            "›",
                            self.selected + 1 < self.paths.len(),
                        )
                        .on_hover_text("Later sample")
                        .clicked()
                        {
                            self.selected += 1;
                            self.texture = None;
                        }
                        ui.weak(format!("{} / {}", self.selected + 1, self.paths.len()));
                        if theme::small(ui, Look::Ghost, None, "‹", self.selected > 0)
                            .on_hover_text("Earlier sample")
                            .clicked()
                        {
                            self.selected -= 1;
                            self.texture = None;
                        }
                    });
                }
            });
            let Some((_, path)) = self.paths.get(self.selected) else {
                note(ui, "No sample");
                return;
            };
            let texture = self
                .texture
                .get_or_insert_with(|| load_image(ui.ctx(), path));
            match texture {
                Ok(texture) => {
                    let width = ui.available_width();
                    let [w, h] = texture.size();
                    ui.image((texture.id(), egui::vec2(width, width * h as f32 / w as f32)));
                }
                Err(message) => {
                    note(ui, message);
                }
            }
        });
    }
}

fn load_image(ctx: &egui::Context, path: &Path) -> Result<egui::TextureHandle, String> {
    let mut reader =
        image::ImageReader::open(path).map_err(|e| format!("Could not open sample. {e}"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1280);
    limits.max_image_height = Some(720);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let pixels = reader
        .decode()
        .map_err(|e| format!("Could not read sample. {e}"))?
        .into_rgba8();
    let size = [pixels.width() as usize, pixels.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, pixels.as_raw());
    Ok(ctx.load_texture("HUD sample", image, egui::TextureOptions::LINEAR))
}

pub(super) fn viewer(ui: &mut Ui, repo: &str, folder: &Path) {
    let id = egui::Id::new(("seat-hud-gallery", repo, folder));
    let mut gallery = ui.data_mut(|d| d.remove_temp::<Gallery>(id));
    if theme::small(ui, Look::Secondary, None, "Compare HUD samples", true).clicked() {
        gallery = Some(Gallery::open(folder, ui.input(|i| i.time)));
    }
    let Some(mut gallery) = gallery else { return };
    let (close, dismissed) = theme::modal(
        ui.ctx(),
        "input-hud-samples",
        gallery.opened_at,
        860.,
        |ui| {
            ui.heading("Compare HUD samples");
            note(ui, "Each label is the seat you marked. Compare the two lower corners for a prompt, instrument, or other detail that appears consistently while driving.");
            ui.horizontal_wrapped(|ui| {
                if theme::small(ui, Look::Secondary, None, "Refresh samples", true).clicked() {
                    gallery = Gallery::open(folder, gallery.opened_at);
                }
            });
            ui.add_space(8.);
            if let Some(message) = &gallery.error {
                note(ui, message);
            } else {
                for (row, pair) in gallery.groups.chunks_mut(2).enumerate() {
                    ui.columns(2, |cols| {
                        for (column, (group, ui)) in pair.iter_mut().zip(cols).enumerate() {
                            ui.push_id((row, column), |ui| {
                                group.show(ui, STATES[row * 2 + column].0)
                            });
                        }
                    });
                    ui.add_space(6.);
                }
            }
            theme::small(ui, Look::Secondary, None, "Close", true).clicked()
        },
    );
    if !close && !dismissed {
        ui.data_mut(|d| d.insert_temp(id, gallery));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_groups_player_labels_and_loads_only_selected_images() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        for name in [
            "02-driver.png",
            "10-driver.png",
            "01-on-foot.png",
            "11-unrelated.png",
            "25-driver.png",
        ] {
            image::RgbImage::new(640, 180)
                .save(folder.join(name))
                .unwrap();
        }
        let mut gallery = Gallery::open(folder, 0.);
        assert!(gallery.error.is_none());
        assert_eq!(
            gallery.groups.each_ref().map(|g| g.paths.len()),
            [1, 2, 0, 0]
        );
        let drivers = &mut gallery.groups[1];
        assert_eq!(drivers.paths[drivers.selected].0, 10);
        assert!(drivers.texture.is_none());
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| drivers.show(ui, "Driver"));
        });
        assert_eq!(
            drivers.texture.as_ref().unwrap().as_ref().unwrap().size(),
            [640, 180]
        );
        assert!(gallery.groups[0].texture.is_none());
        assert!(Gallery::open(&folder.join("deleted-session"), 0.)
            .error
            .is_some());
    }
}
