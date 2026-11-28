//! Rasterize the same vector layers placed in the exported Scaleform movie.
use super::{
    prompt_movie::{self, Placed},
    Layout,
};
use eframe::egui;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}
impl Bits<'_> {
    fn read(&mut self, count: usize) -> u32 {
        let mut value = 0;
        for _ in 0..count {
            value = (value << 1) | u32::from((self.data[self.pos / 8] >> (7 - self.pos % 8)) & 1);
            self.pos += 1;
        }
        value
    }
    fn signed(&mut self, n: usize) -> i32 {
        if n == 0 {
            return 0;
        }
        ((self.read(n) << (32 - n)) as i32) >> (32 - n)
    }
}

fn paint_layer(canvas: &mut Pixmap, layer: &Placed) {
    let raw = layer.shape;
    let mut at = (5 + usize::from(raw[0] >> 3) * 4).div_ceil(8);
    let color = |c: &[u8]| {
        let channels = std::array::from_fn::<_, 3, _>(|i| {
            let mul = ((f32::from(layer.paper[i]) - f32::from(layer.ink[i])) * 256. / 255.).round()
                as i32;
            (i32::from(c[i]) * mul / 256 + i32::from(layer.ink[i])).clamp(0, 255) as u8
        });
        Color::from_rgba8(channels[0], channels[1], channels[2], c[3])
    };
    let has_fill = raw[at] != 0;
    at += 1;
    let fill = has_fill.then(|| {
        debug_assert_eq!(raw[at], 0);
        at += 5;
        color(&raw[at - 4..at])
    });
    let has_line = raw[at] != 0;
    at += 1;
    let line = has_line.then(|| {
        let width = u16::from_le_bytes([raw[at], raw[at + 1]]);
        at += 6;
        (width, color(&raw[at - 4..at]))
    });
    let mut bits = Bits {
        data: &raw[at..],
        pos: 0,
    };
    let nf = bits.read(4) as usize;
    let nl = bits.read(4) as usize;
    let mut path = PathBuilder::new();
    let (mut x, mut y) = (0, 0);
    let mut start = None;
    loop {
        if bits.read(1) == 0 {
            let flags = bits.read(5);
            if flags == 0 {
                break;
            }
            debug_assert_eq!(flags & 16, 0);
            if flags & 1 != 0 {
                if start == Some((x, y)) {
                    path.close();
                }
                let n = bits.read(5) as usize;
                x = bits.signed(n);
                y = bits.signed(n);
                path.move_to(x as f32, y as f32);
                start = Some((x, y));
            }
            if flags & 2 != 0 {
                bits.read(nf);
            }
            if flags & 4 != 0 {
                bits.read(nf);
            }
            if flags & 8 != 0 {
                bits.read(nl);
            }
        } else {
            let straight = bits.read(1) != 0;
            let n = bits.read(4) as usize + 2;
            if straight {
                if bits.read(1) != 0 {
                    x += bits.signed(n);
                    y += bits.signed(n);
                } else if bits.read(1) != 0 {
                    y += bits.signed(n);
                } else {
                    x += bits.signed(n);
                }
                path.line_to(x as f32, y as f32);
            } else {
                let cx = x + bits.signed(n);
                let cy = y + bits.signed(n);
                x = cx + bits.signed(n);
                y = cy + bits.signed(n);
                path.quad_to(cx as f32, cy as f32, x as f32, y as f32);
            }
        }
    }
    if start == Some((x, y)) {
        path.close();
    }
    let Some(path) = path.finish() else { return };
    let pixel = 27. / 1280.;
    let transform = Transform::from_row(
        layer.sx as f32 * pixel / 65536.,
        0.,
        layer.shear as f32 * pixel / 65536.,
        layer.sy as f32 * pixel / 65536.,
        canvas.width() as f32 / 2. + (layer.x - 640) as f32 * pixel,
        canvas.height() as f32 / 2. + (layer.y - 640) as f32 * pixel,
    );
    let mut paint = Paint::default();
    if let Some(c) = fill {
        paint.set_color(c);
        canvas.fill_path(&path, &paint, FillRule::EvenOdd, transform, None);
    }
    if let Some((width, c)) = line {
        paint.set_color(c);
        let stroke = Stroke {
            width: f32::from(width),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        canvas.stroke_path(&path, &paint, &stroke, transform, None);
    }
}

pub(crate) fn render(layout: &Layout, button: u8) -> egui::ColorImage {
    let [w, h] = layout.keycap_pixels();
    let mut canvas = Pixmap::new(u32::from(w), u32::from(h)).unwrap();
    for layer in prompt_movie::preview_layers(button, layout) {
        paint_layer(&mut canvas, &layer);
    }
    egui::ColorImage::from_rgba_premultiplied([w.into(), h.into()], canvas.data())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{Mode, PromptFont};

    #[test]
    fn preview_tracks_saved_dimensions_and_faces_at_the_reference_hud_scale() {
        let legacy: Layout = serde_json::from_str(r#"{"expanded_prompts":true}"#).unwrap();
        assert_eq!(legacy.keycap_pixels(), [36, 45]);
        let mut layout = Layout {
            mode: Mode::Universal,
            ..Default::default()
        };
        for size in [[1, 1], [27, 27], [57, 13], [31, 64], [64, 64]] {
            layout.prompt_dimensions = Some(size);
            let preview = render(&layout, 32);
            assert_eq!(preview.size, size.map(usize::from));
            assert!(preview.pixels.iter().any(|c| c.a() > 0));
            let corners = preview.size;
            for side in 0..4 {
                // The face must reach every edge of the requested physical pixel box.
                let touches = preview.pixels.iter().enumerate().any(|(i, c)| {
                    let (x, y) = (i % corners[0], i / corners[0]);
                    c.a() > 0
                        && match side {
                            0 => x == 0,
                            1 => y == 0,
                            2 => x + 1 == corners[0],
                            _ => y + 1 == corners[1],
                        }
                });
                assert!(touches, "{size:?}, edge {side}");
            }
        }
        let base = render(&layout, 32);
        let mut variants = vec![];
        for i in 0..5 {
            let mut changed = layout.clone();
            match i {
                0 => changed.prompt_font = PromptFont::Condensed,
                1 => changed.prompt_bold = false,
                2 => changed.prompt_italic = !layout.prompt_italic,
                3 => changed.prompt_depth = !layout.prompt_depth,
                _ => changed.prompt_text_percent = 60,
            }
            let image = render(&changed, 32);
            assert_ne!(image.pixels, base.pixels, "appearance control {i}");
            variants.push(image);
        }
        if let Some(dir) = std::env::var_os("PALMVI_KEYCAP_PIXEL_PROOFS") {
            let dir = std::path::Path::new(&dir);
            std::fs::create_dir_all(dir).unwrap();
            for (i, im) in std::iter::once(base).chain(variants).enumerate() {
                let rgba: Vec<_> = im
                    .pixels
                    .iter()
                    .flat_map(|c| c.to_srgba_unmultiplied())
                    .collect();
                image::save_buffer(
                    dir.join(format!("appearance-{i}.png")),
                    &rgba,
                    im.size[0] as u32,
                    im.size[1] as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
    }
}
