// SPDX-License-Identifier: GPL-3.0-or-later
// A CPU-painted menu uploaded by the host's existing presenter when its selection changes.
mod palmvi_panel {
    use super::*;
    type Rgb = [u8; 3];
    pub(super) const W: u32 = 466;
    pub(super) const H: u32 = 392;
    const ATLAS: &[u8] = b"PALMVI_ATLAS_BYTES";
    static LAST_HEIGHT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(H);
    pub(super) fn painted_height(scale: u32) -> u32 {
        LAST_HEIGHT.load(std::sync::atomic::Ordering::Relaxed) * scale
    }
    const METRICS: usize = 95 * 9;
    const BG: Rgb = [24, 25, 40];
    const TEXT: Rgb = [241, 243, 250];
    const MUTED: Rgb = [165, 178, 199];
    const MINT: Rgb = [141, 223, 200];
    const PINK: Rgb = [255, 171, 178];

    pub(super) fn enabled() -> bool {
        static VALUE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *VALUE.get_or_init(|| {
            std::env::var_os("PALMVI_F1_STYLE").as_deref() == Some(std::ffi::OsStr::new("palmvi"))
        })
    }

    // The host copies only the small top-left rectangle when F1 is closed.
    pub(super) fn fps_line_pixels(
        lines: &[String],
        scale: u32,
        colours: [&[u8]; 2],
        pitch: usize,
    ) -> Vec<u8> {
        let width =
            (lines.iter().map(String::len).max().unwrap_or(0) as u32 * CELL.0 + 2 * RIM).min(W);
        let height = (lines.len() as u32 * CELL.1 + 2 * RIM).min(H);
        let bytes = colours[0].len();
        let mut out = vec![0; pitch * (height * scale) as usize];
        for y in 0..height {
            let top = (y * scale) as usize * pitch;
            for x in 0..width {
                let colour = colours[usize::from(lit(lines, x, y))];
                let at = top + (x * scale) as usize * bytes;
                for dest in out[at..at + scale as usize * bytes].chunks_exact_mut(bytes) {
                    dest.copy_from_slice(colour);
                }
            }
            for i in 1..scale as usize {
                out.copy_within(top..top + pitch, top + i * pitch);
            }
        }
        out
    }

    fn blend(a: Rgb, b: Rgb, alpha: u8) -> Rgb {
        std::array::from_fn(|i| {
            ((u32::from(a[i]) * (255 - u32::from(alpha))
                + u32::from(b[i]) * u32::from(alpha)
                + 127)
                / 255) as u8
        })
    }

    // Adjacent rows with the same inset share a single texture copy. Skip the
    // corners entirely so the underlying scene is visible on every swap format.
    pub(super) fn rounded_bands(
        w: u32,
        h: u32,
        scale: u32,
        mut band: impl FnMut(u32, u32, u32, u32),
    ) {
        if w == 0 || h == 0 {
            return;
        }
        let radius = (14 * scale).min(w / 2).min(h / 2);
        let inset = |row: u32| {
            let dy = radius as f32 - row as f32 - 0.5;
            (radius as f32 - ((radius as f32).powi(2) - dy * dy).max(0.).sqrt()).round() as u32
        };
        let mut top = 0;
        while top < radius {
            let left = inset(top);
            if left == 0 {
                break;
            }
            let mut end = top + 1;
            while end < radius && inset(end) == left {
                end += 1;
            }
            band(left, top, w - left, end);
            band(left, h - end, w - left, h - top);
            top = end;
        }
        if h - top > top {
            band(0, top, w, h - top);
        }
    }

    pub(super) fn raised_y(center: u32, screen_height: u32) -> u32 {
        center.saturating_sub(screen_height / 24)
    }

    #[derive(Copy, Clone)]
    struct Face {
        offset: usize,
        size: f32,
    }

    fn face(display: bool, pixels: f32) -> Face {
        let sizes = [12u8, 16, 24, 32, 48, 64, 31, 62, 93];
        let mut offset = 0;
        let mut best = Face { offset, size: 12. };
        let mut distance = f32::INFINITY;
        for (i, size) in sizes.into_iter().enumerate() {
            let delta = (f32::from(size) - pixels).abs();
            if (i >= 6) == display && delta < distance {
                best = Face {
                    offset,
                    size: f32::from(size),
                };
                distance = delta;
            }
            let len = u32::from_le_bytes(ATLAS[offset..offset + 4].try_into().unwrap()) as usize;
            offset += 4 + METRICS + len;
        }
        best
    }

    fn glyph_info(font: usize, ch: char) -> &'static [u8] {
        let ch = if (' '..='~').contains(&ch) {
            ch as usize
        } else {
            b'?' as usize
        };
        let start = font + 4 + (ch - 32) * 9;
        &ATLAS[start..start + 9]
    }

    fn measure(text: &str, size: f32, font: Face) -> f32 {
        text.chars()
            .map(|c| f32::from(glyph_info(font.offset, c)[8]) * size / font.size)
            .sum()
    }

    struct Canvas {
        s: usize,
        width: usize,
        pixels: Vec<Rgb>,
    }

    pub(super) fn encode_sprite(pixels: Vec<[u8; 3]>, width: usize, format: DXGI_FORMAT, pitch: usize) -> Vec<u8> {
        Canvas { s: 1, width, pixels }.encode(format, pitch)
    }
    impl Canvas {
        fn backdrop(scale: usize, height: usize) -> Self {
            // The presenter copies an opaque texture. Bake diffuse reflections into
            // the material; the game remains visible around the rounded contour.
            static MATERIAL: std::sync::OnceLock<Vec<Rgb>> = std::sync::OnceLock::new();
            let material = MATERIAL.get_or_init(|| {
                let glow = |x: f32, y: f32| (1.0 - x * x - y * y).max(0.).powi(2);
                let mut surface = Vec::with_capacity((W * H) as usize);
                for y in 0..H {
                    let v = y as f32 / (H - 1) as f32;
                    for x in 0..W {
                        let u = x as f32 / (W - 1) as f32;
                        let dusk = glow((u - 1.06) / 0.89, (v - 0.28) / 0.84);
                        let iris = glow((u + 0.07) / 0.92, (v + 0.20) / 0.90);
                        let reflected = glow((u + 0.40 * v - 0.60) / 0.32, (v + 0.12) / 0.68);
                        let low = glow((u - 0.75) / 0.89, (v - 1.20) / 0.58);
                        let grain = ((x * 13 + y * 7 + (x ^ y) * 3) % 17) as f32 / 17.0;
                        let mut p = blend([27, 27, 41], [76, 49, 84], (dusk * 182.) as u8);
                        p = blend(p, [70, 64, 102], (iris * 173.) as u8);
                        p = blend(p, [87, 81, 119], (reflected * 34.) as u8);
                        p = blend(p, [56, 49, 82], (low * 132.) as u8);
                        surface.push(p.map(|c| (c as f32 + grain * 1.35) as u8));
                    }
                }
                surface
            });
            let width = W as usize * scale;
            let mut pixels = vec![BG; width * H as usize * scale];
            let radius = 14.0;
            for y in 0..height {
                let sy = y * (H as usize - 1) / (height - 1);
                let dy = (y.min(height - 1 - y)) as f32 + 0.5;
                let row = &mut pixels[y * scale * width..(y + 1) * scale * width];
                for x in 0..W as usize {
                    let dx = x.min(W as usize - 1 - x) as f32 + 0.5;
                    let edge = if dx < radius && dy < radius {
                        radius - (radius - dx).hypot(radius - dy)
                    } else {
                        dx.min(dy)
                    };
                    let mut p = material[sy * W as usize + x];
                    if edge < 1.6 {
                        let strength = (1.6 - edge).clamp(0., 1.);
                        let tint = if y < height / 2 {
                            [154, 135, 174]
                        } else {
                            [104, 91, 126]
                        };
                        p = blend(p, tint, (strength * 130.) as u8);
                    }
                    row[x * scale..(x + 1) * scale].fill(p);
                }
                for sub in 1..scale {
                    row.copy_within(..width, sub * width);
                }
            }
            Self {
                s: scale,
                width,
                pixels,
            }
        }

        fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, r: usize, color: Rgb) {
            self.glass(x, y, w, h, r, color, 255);
        }
        fn glass(
            &mut self,
            x: usize,
            y: usize,
            w: usize,
            h: usize,
            r: usize,
            color: Rgb,
            alpha: u8,
        ) {
            let (w, h, r) = (w * self.s, h * self.s, r.min(w / 2).min(h / 2) * self.s);
            for dy in 0..h {
                let cy = (r as f32 - (dy.min(h - dy - 1) as f32 + 0.5)).max(0.);
                let inset = if cy > 0. {
                    (r as f32 - ((r * r) as f32 - cy * cy).max(0.).sqrt()).round() as usize
                } else {
                    0
                };
                let start = (y * self.s + dy) * self.width + x * self.s;
                let row = &mut self.pixels[start + inset..start + w - inset];
                if alpha == 255 {
                    row.fill(color);
                } else {
                    for p in row {
                        *p = blend(*p, color, alpha);
                    }
                }
            }
        }
        fn text(
            &mut self,
            x: f32,
            baseline: f32,
            text: &str,
            size: f32,
            max: f32,
            display: bool,
            color: Rgb,
        ) {
            if text.is_empty() || max <= 0. {
                return;
            }
            let font = face(display, size * self.s as f32);
            let ratio = size * self.s as f32 / font.size
                * (max / measure(text, size, font).max(1.)).min(1.);
            let mut pen = x * self.s as f32;
            for ch in text.chars() {
                let g = glyph_info(font.offset, ch);
                let offset = font.offset
                    + 4
                    + METRICS
                    + u32::from_le_bytes(g[..4].try_into().unwrap()) as usize;
                let (w, h) = (g[6] as usize, g[7] as usize);
                let left = (pen + (g[4] as i8) as f32 * ratio).round();
                let top = (baseline * self.s as f32 + (g[5] as i8) as f32 * ratio).round();
                for y in (top.floor().max(0.) as usize)
                    ..((top + h as f32 * ratio).ceil() as usize).min(H as usize * self.s)
                {
                    let sy = (y as f32 + 0.5 - top) / ratio - 0.5;
                    for x in (left.floor().max(0.) as usize)
                        ..((left + w as f32 * ratio).ceil() as usize).min(self.width)
                    {
                        let sx = (x as f32 + 0.5 - left) / ratio - 0.5;
                        let sample = |i: i32, j: i32| -> f32 {
                            if i < 0 || j < 0 || i as usize >= w || j as usize >= h {
                                0.
                            } else {
                                f32::from(ATLAS[offset + j as usize * w + i as usize])
                            }
                        };
                        let (i, j) = (sx.floor() as i32, sy.floor() as i32);
                        let (fx, fy) = (sx - i as f32, sy - j as f32);
                        let alpha = (sample(i, j) * (1. - fx) + sample(i + 1, j) * fx) * (1. - fy)
                            + (sample(i, j + 1) * (1. - fx) + sample(i + 1, j + 1) * fx) * fy;
                        let p = &mut self.pixels[y * self.width + x];
                        *p = blend(*p, color, alpha as u8);
                    }
                }
                pen += f32::from(g[8]) * ratio;
            }
        }
        fn heading(&mut self, title: &str, command: &str) {
            self.text(18., 34., title, 25., 299., true, TEXT);
            if !command.is_empty() {
                let w = (measure(command, 12., face(false, 12. * self.s as f32)).ceil() as usize
                    + 18)
                    .min(118);
                let x = W as usize - 17 - w;
                self.glass(x, 14, w, 21, 8, [160, 143, 178], 64);
                self.glass(x + 1, 15, w - 2, 19, 7, [33, 31, 48], 196);
                self.text(
                    (x + 9) as f32,
                    28.,
                    command,
                    12.,
                    (w - 18) as f32,
                    false,
                    TEXT,
                );
            }
            self.glass(16, 46, W as usize - 32, 1, 0, [163, 144, 175], 55);
        }
        fn encode(self, format: DXGI_FORMAT, pitch: usize) -> Vec<u8> {
            let float = format == DXGI_FORMAT_R16G16B16A16_FLOAT;
            let bytes = if float { 8 } else { 4 };
            let mut out = vec![0; pitch * (self.pixels.len() / self.width)];
            static HALF: std::sync::OnceLock<[u16; 256]> = std::sync::OnceLock::new();
            let halves = HALF.get_or_init(|| {
                std::array::from_fn(|i| {
                    let v = i as f32 / 255.;
                    let f = if v <= 0.04045 {
                        v / 12.92
                    } else {
                        ((v + 0.055) / 1.055).powf(2.4)
                    };
                    if f == 0. {
                        0
                    } else {
                        ((f.to_bits() - (112 << 23) + 0x1000) >> 13) as u16
                    }
                })
            });
            for (row, dest) in self
                .pixels
                .chunks_exact(self.width)
                .zip(out.chunks_exact_mut(pitch))
            {
                for (&[r, g, b], dst) in row.iter().zip(dest.chunks_exact_mut(bytes)) {
                    match format {
                        DXGI_FORMAT_B8G8R8A8_UNORM => dst.copy_from_slice(&[b, g, r, 255]),
                        DXGI_FORMAT_R10G10B10A2_UNORM => {
                            let t = |v: u8| (u32::from(v) * 1023 + 127) / 255;
                            dst.copy_from_slice(
                                &(t(r) | (t(g) << 10) | (t(b) << 20) | (3 << 30)).to_le_bytes(),
                            );
                        }
                        DXGI_FORMAT_R16G16B16A16_FLOAT => {
                            for (d, v) in dst.chunks_exact_mut(2).zip([r, g, b, 255]) {
                                d.copy_from_slice(&halves[v as usize].to_le_bytes());
                            }
                        }
                        _ => dst.copy_from_slice(&[r, g, b, 255]),
                    }
                }
            }
            out
        }
    }

    // Preserve filenames, mixed-case labels and links supplied by upstream.
    fn label(raw: &str) -> String {
        if raw.chars().any(|c| c.is_ascii_lowercase()) {
            return raw.to_owned();
        }
        let mut words: Vec<String> = raw
            .split_whitespace()
            .map(|w| {
                let core = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
                if matches!(
                    core,
                    "DLSS"
                        | "DLAA"
                        | "FSR"
                        | "FPS"
                        | "GPU"
                        | "CPU"
                        | "MFG"
                        | "HDR"
                        | "RTX"
                        | "DXR"
                        | "DLSS4"
                        | "F1"
                        | "F3"
                        | "VRAM"
                        | "VRS"
                        | "NPC"
                        | "X"
                        | "S"
                ) {
                    w.to_owned()
                } else {
                    w.to_ascii_lowercase()
                }
            })
            .collect();
        if let Some(first) = words.first_mut() {
            if let Some(start) = first.get_mut(..1) {
                start.make_ascii_uppercase();
            }
        }
        words.join(" ")
    }

    fn key_legend(help: &str) -> Option<&'static str> {
        match help {
            "UP/DOWN PICK  LEFT/RIGHT CHANGE  ENTER DOES IT" => {
                Some("Up / Down   Select      Left / Right   Change      Enter   Apply")
            }
            "UP/DOWN PICK  ENTER TWICE IMPORTS IT" => {
                Some("Up / Down   Select      Enter twice   Import")
            }
            "UP/DOWN PICK  ENTER, THEN A KEY OR MOUSE BUTTON" => {
                Some("Up / Down   Select      Enter   Set binding")
            }
            _ => None,
        }
    }

    pub(super) fn render(
        lines: &[String],
        scale: u32,
        format: DXGI_FORMAT,
        pitch: usize,
    ) -> Option<Vec<u8>> {
        if !matches!(
            format,
            DXGI_FORMAT_R8G8B8A8_UNORM
                | DXGI_FORMAT_B8G8R8A8_UNORM
                | DXGI_FORMAT_R10G10B10A2_UNORM
                | DXGI_FORMAT_R16G16B16A16_FLOAT
        ) {
            return None;
        }
        if scale == 0 {
            return None;
        }
        let (heading, command) = lines.first()?.split_once("  ").unwrap_or((&lines[0], ""));
        let title = if heading.trim() == "SETTINGS" {
            "Game settings".into()
        } else {
            label(heading.trim())
        };
        let close = match command.trim() {
            "F1 OR ESC CLOSES" => "F1 / Esc   Close".into(),
            "ESC GOES BACK" => "Esc   Back".into(),
            v => label(v),
        };
        let list_start = lines
            .iter()
            .enumerate()
            .skip(2)
            .find(|(_, l)| !l.trim().is_empty())
            .map_or(lines.len(), |(i, _)| i);
        let rows: Vec<_> = lines[list_start..]
            .iter()
            .take_while(|l| !l.trim().is_empty())
            .collect();
        let selected = rows.iter().position(|l| l.starts_with('>')).unwrap_or(0);
        let mut hints: Vec<_> = lines[list_start + rows.len()..]
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        let help = lines.get(1).map_or("", |s| s.trim());
        let legend = key_legend(help);
        if legend.is_none() && !help.is_empty() {
            hints.insert(0, help);
        }
        const ROW: usize = 22;
        const TOP: usize = 53;
        const RIGHT: usize = W as usize - 13;
        let hint_count = hints.len().min(6);
        let footer = 16 + 14 * hint_count + usize::from(legend.is_some()) * 20;
        let visible = (H as usize - TOP - footer) / ROW;
        let first = selected
            .saturating_sub(visible / 2)
            .min(rows.len().saturating_sub(visible));
        let shown = visible.min(rows.len()).max(1);
        let height = TOP + shown * ROW + footer;
        let mut c = Canvas::backdrop(scale as usize, height);
        LAST_HEIGHT.store(height as u32, std::sync::atomic::Ordering::Relaxed);
        c.heading(&title, &close);
        if rows.len() > visible {
            let track = visible * ROW - 10;
            let thumb = track * visible / rows.len();
            let offset = (track - thumb) * first / (rows.len() - visible);
            c.rect(RIGHT - 4, TOP + 4, 2, track, 1, [49, 48, 65]);
            c.rect(RIGHT - 4, TOP + 4 + offset, 2, thumb.max(1), 1, MUTED);
        }
        for (slot, raw) in rows.iter().skip(first).take(visible).enumerate() {
            let y = TOP + slot * ROW;
            let focus = raw.starts_with('>');
            let clean = raw.strip_prefix('>').unwrap_or(raw).trim();
            let (name, rest) = clean.split_once("< ").unwrap_or((clean, ""));
            let (value, flag) = rest.rsplit_once(" >").unwrap_or((rest, ""));
            if focus {
                c.glass(9, y, RIGHT - 7, ROW, 7, [167, 128, 166], 78);
                c.glass(10, y + 1, RIGHT - 9, ROW - 2, 6, [83, 63, 88], 171);
                c.rect(13, y + 7, 2, ROW - 14, 1, PINK);
            }
            let text = if title == "Import save" && name.trim() != "BACK" {
                name.trim().to_owned()
            } else {
                label(name.trim())
            };
            let mut name_end = RIGHT - 18;
            if !value.is_empty() {
                let value = label(value.trim());
                let value_width = measure(&value, 15., face(false, 15. * c.s as f32));
                let right = RIGHT - 17;
                let tw = value_width.min(142.);
                let chip = tw.ceil() as usize + 34;
                if focus {
                    c.rect(right - chip, y + 2, chip, 18, 7, PINK);
                    for i in 0..4 {
                        c.rect(right - chip + 5 + i, y + 10 - i, 1, 2, 0, [89, 52, 64]);
                        c.rect(right - chip + 5 + i, y + 10 + i, 1, 2, 0, [89, 52, 64]);
                        c.rect(right - 6 - i, y + 10 - i, 1, 2, 0, [89, 52, 64]);
                        c.rect(right - 6 - i, y + 10 + i, 1, 2, 0, [89, 52, 64]);
                    }
                }
                c.text(
                    right as f32 - tw - if focus { 17. } else { 0. },
                    (y + 16) as f32,
                    &value,
                    15.,
                    142.,
                    false,
                    if focus {
                        [39, 28, 38]
                    } else if matches!(value.as_str(), "Off" | "None" | "Not set") {
                        MUTED
                    } else {
                        MINT
                    },
                );
                if !flag.trim().is_empty() {
                    name_end = right - chip - 52;
                    c.text(
                        (right - chip - 47) as f32,
                        (y + 16) as f32,
                        &label(flag.trim()),
                        11.,
                        53.,
                        false,
                        if flag.contains("LIVE") { MINT } else { MUTED },
                    );
                } else {
                    name_end = right - chip - 7;
                }
                if !focus && matches!(value.as_str(), "On" | "Off") && flag.trim().is_empty() {
                    let on = value == "On";
                    let x = right - tw.ceil() as usize - 27;
                    c.rect(x, y + 6, 21, 10, 5, [59, 66, 78]);
                    c.rect(
                        x + if on { 12 } else { 2 },
                        y + 8,
                        7,
                        6,
                        3,
                        if on { MINT } else { MUTED },
                    );
                }
            }
            c.text(
                20.,
                (y + 16) as f32,
                &text,
                15.,
                (name_end - 22) as f32,
                false,
                TEXT,
            );
        }
        let foot_y = TOP + shown * ROW;
        c.glass(16, foot_y + 3, W as usize - 32, 1, 0, [163, 144, 175], 55);
        let mut baseline = foot_y + 17;
        if let Some(keys) = legend {
            c.text(
                19.,
                baseline as f32,
                keys,
                11.5,
                (RIGHT - 18) as f32,
                false,
                TEXT,
            );
            baseline += 20;
        }
        for hint in hints.iter().take(6) {
            let note = match *hint {
                "* = CHANGED: APPLIES AT THE NEXT START UNLESS LIVE" => {
                    "* Applies next launch unless marked live".into()
                }
                "RESTART REQUIRED TO ENABLE FRAME GENERATION: THIS RUN" => {
                    "Frame generation is waiting for a restart.".into()
                }
                "STARTED WITHOUT IT. SAVE AND RESTART NOW TURNS IT ON." => {
                    "Choose Save and restart to enable the selected multiplier.".into()
                }
                "AFTER THAT IT CHANGES, OR TURNS OFF, LIVE." => {
                    "Once ready, you can change the multiplier or turn it off live.".into()
                }
                _ => label(hint),
            };
            c.text(
                19.,
                baseline as f32,
                &note,
                11.5,
                (RIGHT - 16) as f32,
                false,
                MUTED,
            );
            baseline += 14;
        }
        Some(c.encode(format, pitch))
    }
}
