//! Compose keycap sprites from PalmVI's standalone shape atlas. All other movie
//! tags (including the scripts) come from the player's verified local resource.
use super::{Layout, PromptStyle, Scheme};
use std::collections::BTreeMap;

const MOUSE: u16 = 256;
fn word(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn symbol(button: u8, layout: &Layout, scheme: Scheme) -> Vec<u16> {
    let key = |i| u16::from(layout.key_for(scheme, i));
    let group = |indices: &[usize], defaults: &[u16], art: u16| {
        let current: Vec<_> = indices.iter().map(|&i| key(i)).collect();
        if current == defaults {
            vec![art]
        } else {
            current
        }
    };
    match button {
        4..=7 => vec![key(12 + usize::from(button - 4))],
        8 | 9 => group(&[12, 13, 14, 15], &[38, 40, 37, 39], 264),
        10 => group(&[12, 13], &[38, 40], 267),
        11 => group(&[14, 15], &[37, 39], 268),
        12..=15 => vec![key(16 + usize::from(button - 12))],
        16 => vec![key(10)],
        17 | 20 | 58 => group(&[16, 17, 18, 19], &[87, 83, 65, 68], 263),
        18 => group(&[16, 17], &[87, 83], 265),
        19 => group(&[18, 19], &[65, 68], 266),
        21..=24 => vec![MOUSE + u16::from(button - 20)],
        25 => vec![key(11)],
        26 | 29 | 59 => vec![MOUSE],
        27 => vec![261],
        28 => vec![262],
        30..=33 => vec![key(usize::from(button - 30))],
        34 => vec![key(4)],
        35 => vec![key(6)],
        36 => vec![key(5)],
        37 => vec![key(7)],
        38 => vec![key(9)],
        39 => vec![key(8)],
        _ => vec![],
    }
}

#[cfg(test)]
#[test]
fn a_custom_space_binding_owns_space_in_input_and_keycaps() {
    let mut layout = Layout {
        mode: super::Mode::Universal,
        ..Layout::default()
    };
    assert_eq!(symbol(32, &layout, Scheme::Walking), vec![32]);
    layout.virtual_bindings.insert("A".into(), 32);
    layout.virtual_bindings.insert("LS".into(), 0xa0);

    let pressed: [bool; super::CONTROLS.len()] =
        std::array::from_fn(|i| layout.key_for(Scheme::Walking, i) == 32);
    assert_eq!(pressed.iter().filter(|&&held| held).count(), 1);
    assert!(pressed[0]);
    assert_eq!(symbol(30, &layout, Scheme::Walking), vec![32]);
    assert_eq!(symbol(16, &layout, Scheme::Walking), vec![0xa0]);
    assert_eq!(symbol(32, &layout, Scheme::Walking), vec![0]);
    assert!(!preview_layers(32, &layout).is_empty());
    assert_eq!(layout.key_for(Scheme::Driving, 5), 32);
}

fn tag(out: &mut Vec<u8>, code: u16, payload: &[u8]) {
    out.extend(((code << 6) | payload.len().min(63) as u16).to_le_bytes());
    if payload.len() >= 63 {
        out.extend((payload.len() as u32).to_le_bytes());
    }
    out.extend(payload);
}
// Translation is in twips; scale is a 16.16 fixed-point value.
fn matrix(sx: i32, sy: i32, shear: i32, x: i32, y: i32) -> Vec<u8> {
    if sx == 65536 && sy == 65536 && shear == 0 && x == 0 && y == 0 {
        return vec![0];
    }
    let mut bits = vec![];
    let mut push = |v: i32, n: u32| {
        for b in (0..n).rev() {
            bits.push((v >> b) & 1)
        }
    };
    let scaled = sx != 65536 || sy != 65536;
    push(i32::from(scaled), 1);
    let signed_bits = |v: i32| 33 - (if v < 0 { !v } else { v }).leading_zeros();
    if scaled {
        let scale_bits = signed_bits(sx).max(signed_bits(sy));
        push(scale_bits as i32, 5);
        push(sx, scale_bits);
        push(sy, scale_bits);
    }
    push(i32::from(shear != 0), 1);
    if shear != 0 {
        let width = signed_bits(shear);
        push(width as i32, 5);
        push(0, width);
        push(shear, width);
    }
    let pos_bits = signed_bits(x).max(signed_bits(y));
    push(pos_bits as i32, 5);
    push(x, pos_bits);
    push(y, pos_bits);
    bits.chunks(8)
        .map(|b| {
            b.iter()
                .enumerate()
                .fold(0, |v, (i, &n)| v | ((n as u8) << (7 - i)))
        })
        .collect()
}

fn cells(icons: &[u16], scale: usize, x: usize, y: usize) -> Vec<(u16, usize, usize, usize)> {
    if icons.len() == 1 {
        return vec![(icons[0], scale, x, y)];
    }
    let step = 640 * scale / 65536;
    icons
        .iter()
        .enumerate()
        .map(|(i, &art)| {
            (
                art,
                scale / 2,
                x + i % 2 * step,
                y + if icons.len() == 2 {
                    step / 2
                } else {
                    i / 2 * step
                },
            )
        })
        .collect()
}
fn atlas(font: super::PromptFont, bold: bool) -> Vec<Vec<&'static [u8]>> {
    use super::PromptFont;
    let mut left: &'static [u8] = match (font, bold) {
        (PromptFont::Josefin, true) => include_bytes!("../../data/palmvi_key_shapes.bin"),
        (PromptFont::Josefin, false) => include_bytes!("../../data/palmvi_key_shapes_josefin.bin"),
        (PromptFont::Condensed, true) => {
            include_bytes!("../../data/palmvi_key_shapes_condensed_bold.bin")
        }
        (PromptFont::Condensed, false) => {
            include_bytes!("../../data/palmvi_key_shapes_condensed.bin")
        }
    };
    let mut out = Vec::new();
    while !left.is_empty() {
        let n = left[0];
        left = &left[1..];
        let mut layers = Vec::new();
        for _ in 0..n {
            let len = usize::from(word(left));
            layers.push(&left[2..2 + len]);
            left = &left[2 + len..];
        }
        out.push(layers);
    }
    out
}

// DefineShape3 starts with a signed bit-packed bounding rectangle in twips.
fn shape_bounds(shape: &[u8]) -> [i32; 4] {
    let width = usize::from(shape[0] >> 3);
    let mut bit = 5;
    std::array::from_fn(|_| {
        let mut value = 0i32;
        for _ in 0..width {
            value = (value << 1) | i32::from((shape[bit / 8] >> (7 - bit % 8)) & 1);
            bit += 1;
        }
        (value << (32 - width)) >> (32 - width)
    })
}
// A label's vertical centre lets the expanded shell grow without stretching
// the font or turning a round mouse glyph into an oval.
#[derive(Clone, Copy)]
enum Part {
    Cap,
    Divider,
    Legend { center: [f32; 2], italic: bool },
}

type Layer = (&'static [u8], i32, i32, i32, [u8; 3], Part);

fn lettered(icon: u16) -> bool {
    !matches!(icon, 1 | 2 | 4 | 37..=40 | 256..=262 | 264 | 267..=270)
}

fn legend_bounds(layers: &[&[u8]]) -> [i32; 4] {
    layers
        .iter()
        .map(|s| shape_bounds(s))
        .reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].max(b[1]),
                a[2].min(b[2]),
                a[3].max(b[3]),
            ]
        })
        .unwrap_or([0, 1280, 0, 1280])
}

// A placement color transform keeps every glyph shared even when the two
// schemes give it different colors. Black maps to ink and white to paper.
fn color_transform(ink: [u8; 3], paper: [u8; 3]) -> Vec<u8> {
    if ink == [0; 3] && paper == [255; 3] {
        return Vec::new();
    }
    // Alpha stays at 1.0; its fixed-point multiplier needs ten signed bits.
    let add = ink != [0; 3];
    let mut bits = vec![u8::from(add), 1, 1, 0, 1, 0];
    let multiplier =
        (0..3).map(|i| ((f32::from(paper[i]) - f32::from(ink[i])) * 256.0 / 255.0).round() as i32);
    let offsets = ink.map(i32::from).into_iter().chain([0]).filter(|_| add);
    for n in multiplier.chain([256]).chain(offsets) {
        bits.extend((0..10).rev().map(|shift| ((n >> shift) & 1) as u8));
    }
    bits.chunks(8)
        .map(|byte| {
            byte.iter()
                .enumerate()
                .fold(0, |v, (i, b)| v | (b << (7 - i)))
        })
        .collect()
}

fn paired_row(
    out: &mut Vec<Layer>,
    icons: &[u16],
    shapes: &[Vec<&'static [u8]>],
    center_y: i32,
    ink: [u8; 3],
    layout: &Layout,
) {
    let gap = 48.;
    let mut glyphs = Vec::new();
    let mut width = 0.;
    let mut height: f32 = 1.;
    let mut normal_width = 0.;
    for &icon in icons {
        let layers = &shapes[usize::from(icon)][1..];
        let [l, r, t, b] = legend_bounds(layers).map(|n| n as f32);
        let italic = layout.prompt_italic && lettered(icon);
        let w = r - l + if italic { 0.2 * (b - t) } else { 0. };
        width += w;
        normal_width += r - l;
        height = height.max(b - t);
        glyphs.push((layers, l, r, t, b, w, italic));
    }
    let gaps = glyphs.len().saturating_sub(1) as f32 * gap;
    let normal = ((1100. - gaps) / normal_width.max(1.)).min(450. / height);
    let ratio = if icons.iter().copied().any(lettered) {
        f32::from(layout.prompt_text_percent.clamp(25, 175)) / 100.
    } else {
        1.
    };
    let scale = (normal * ratio)
        .min((1150. - gaps) / width.max(1.))
        .min(540. / height);
    let fixed = (scale * 65536.).round() as i32;
    let mut left = (1280. - width * scale - gaps) / 2.;
    for (layers, l, r, t, b, w, italic) in glyphs {
        let cx = left + w * scale / 2.;
        let x = (cx - (l + r) * scale / 2.).round() as i32;
        let y = (center_y as f32 - (t + b) * scale / 2.).round() as i32;
        let part = Part::Legend {
            center: [cx, center_y as f32],
            italic,
        };
        out.extend(layers.iter().map(|&s| (s, fixed, x, y, ink, part)));
        left += w * scale + gap;
    }
}

fn button_layers(button: u8, layout: &Layout, shapes: &[Vec<&'static [u8]>]) -> Vec<Layer> {
    let mut layers = Vec::new();
    let colors = layout.prompt_colors;
    let paired = layout.dual_prompts && layout.uses_schemes();
    if paired {
        let walk = symbol(button, layout, Scheme::Walking);
        let drive = symbol(button, layout, Scheme::Driving);
        if walk != drive {
            layers.push((shapes[271][0], 65536, 0, 0, colors.outline(), Part::Cap));
            layers.push((shapes[271][1], 65536, 0, 0, colors.outline(), Part::Divider));
            paired_row(&mut layers, &walk, shapes, 350, colors.walking, layout);
            paired_row(&mut layers, &drive, shapes, 930, colors.driving, layout);
            return layers;
        }
    }
    let icons = symbol(button, layout, layout.start_scheme);
    let ink = if !paired && layout.uses_schemes() && layout.start_scheme == Scheme::Driving {
        colors.driving
    } else {
        colors.walking
    };
    for (icon, scale, x, y) in cells(&icons, 65536, 0, 0) {
        let art = &shapes[usize::from(icon)];
        let unit = scale as f32 / 65536.;
        layers.push((
            art[0],
            scale as i32,
            x as i32,
            y as i32,
            colors.outline(),
            Part::Cap,
        ));
        let [l, r, t, b] = legend_bounds(&art[1..]).map(|v| v as f32);
        let [cl, cr, ct, cb] = shape_bounds(art[0]).map(|v| v as f32);
        let italic = layout.prompt_italic && lettered(icon);
        let text_ratio = if lettered(icon) {
            f32::from(layout.prompt_text_percent.clamp(25, 175)) / 100.
        } else {
            1.
        };
        let w = r - l + if italic { 0.2 * (b - t) } else { 0. };
        let ratio = text_ratio
            .min((cr - cl) * 0.91 / w.max(1.))
            .min((cb - ct) * 0.88 / (b - t).max(1.));
        let center = [
            x as f32 + unit * (l + r) / 2.,
            y as f32 + unit * (t + b) / 2.,
        ];
        let dx = (center[0] - unit * ratio * (l + r) / 2.).round() as i32;
        let dy = (center[1] - unit * ratio * (t + b) / 2.).round() as i32;
        for &s in &art[1..] {
            layers.push((
                s,
                (scale as f32 * ratio).round() as i32,
                dx,
                dy,
                ink,
                Part::Legend { center, italic },
            ));
        }
    }
    layers
}

// The export and the 1:1 preview consume these same quantized placements.
pub(super) struct Placed {
    pub shape: &'static [u8],
    pub sx: i32,
    pub sy: i32,
    pub shear: i32,
    pub x: i32,
    pub y: i32,
    pub ink: [u8; 3],
    pub paper: [u8; 3],
}

fn place_layers(button: u8, layout: &Layout, shapes: &[Vec<&'static [u8]>]) -> Vec<Placed> {
    let layers = button_layers(button, layout, shapes);
    let [w, h] = layout.keycap_pixels().map(f32::from);
    let mut bounds = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
    for &(s, scale, x, y, _, part) in &layers {
        if matches!(part, Part::Cap) {
            let cap = styled_cap(s, layout.prompt_style, shapes);
            let [l, r, t, b] = shape_bounds(cap).map(|v| v as f32 * scale as f32 / 65536.);
            bounds = [
                bounds[0].min(x as f32 + l),
                bounds[1].max(x as f32 + r),
                bounds[2].min(y as f32 + t),
                bounds[3].max(y as f32 + b),
            ];
        }
    }
    let [l, r, t, b] = bounds;
    let gx = w * 1280. / (27. * (r - l));
    let full_y = h * 1280. / (27. * (b - t));
    let depth = if layout.prompt_depth {
        h * 0.10 * 1280. / 27.
    } else {
        0.
    };
    let gy = full_y - depth / (b - t);
    let origin_x = 640. - gx * (l + r) / 2.;
    let origin_y = 640. - h * 640. / 27. - gy * t;
    let mut out = Vec::new();
    for (mut shape, scale, x, y, ink, part) in layers {
        if matches!(part, Part::Cap) {
            shape = styled_cap(shape, layout.prompt_style, shapes);
        }
        let scale = scale as f32 / 65536.;
        let (sx, sy, k, px, py) = match part {
            Part::Cap | Part::Divider => (gx * scale, gy * scale, 0., gx * x as f32, gy * y as f32),
            Part::Legend {
                center: [cx, cy],
                italic,
            } => {
                let unit = gx.min(gy);
                let k = if italic { -0.2 * unit } else { 0. };
                (
                    unit * scale,
                    unit * scale,
                    k * scale,
                    cx * gx + (x as f32 - cx) * unit + k * (y as f32 - cy),
                    cy * gy + (y as f32 - cy) * unit,
                )
            }
        };
        let make = |offset: f32, ink, paper| Placed {
            shape,
            sx: (sx * 65536.).round() as i32,
            sy: (sy * 65536.).round() as i32,
            shear: (k * 65536.).round() as i32,
            x: (origin_x + px).round() as i32,
            y: (origin_y + py + offset).round() as i32,
            ink,
            paper,
        };
        if depth > 0. && matches!(part, Part::Cap) {
            let side = layout
                .prompt_colors
                .background
                .map(|v| ((u16::from(v) * 45 + 16 * 55) / 100) as u8);
            out.push(make(depth, side.map(|v| v / 2), side));
        }
        out.push(make(0., ink, layout.prompt_colors.background));
    }
    out
}

fn styled_cap(
    shape: &'static [u8],
    style: PromptStyle,
    shapes: &[Vec<&'static [u8]>],
) -> &'static [u8] {
    if style == PromptStyle::Classic {
        return shape;
    }
    shapes[272..]
        .iter()
        .find(|variants| variants[0] == shape)
        .map_or(shape, |variants| {
            variants[if style == PromptStyle::Marina { 1 } else { 2 }]
        })
}

pub(super) fn preview_layers(button: u8, layout: &Layout) -> Vec<Placed> {
    place_layers(
        button,
        layout,
        &atlas(layout.prompt_font, layout.prompt_bold),
    )
}
pub(super) fn build(original: &[u8], layout: &Layout) -> Result<Vec<u8>, String> {
    let start = 12 + (5 + usize::from(original[8] >> 3) * 4).div_ceil(8);
    let mut tags = vec![];
    let mut at = start;
    let mut export = BTreeMap::new();
    let mut frames = BTreeMap::new();
    while at + 2 <= original.len() {
        let begin = at;
        let header = word(&original[at..]);
        at += 2;
        let mut len = usize::from(header & 63);
        if len == 63 {
            let bytes = original.get(at..at + 4).ok_or("Short icon tag")?;
            len = u32::from_le_bytes(bytes.try_into().unwrap()) as usize;
            at += 4;
        }
        let body = original.get(at..at + len).ok_or("Invalid icon tag")?;
        at += len;
        let code = header >> 6;
        if code == 56 {
            let mut e = &body[2..];
            for _ in 0..word(body) {
                let id = word(e);
                let end = e[2..]
                    .iter()
                    .position(|&b| b == 0)
                    .ok_or("Invalid icon name")?
                    + 2;
                let button = std::str::from_utf8(&e[2..end])
                    .ok()
                    .and_then(|s| s.strip_prefix("platform_xbsx.input_icons.Main_Button_"))
                    .and_then(|s| s.parse::<u8>().ok())
                    .ok_or("Unknown prompt export")?;
                export.insert(id, button);
                e = &e[end + 1..];
            }
        }
        if code == 39 {
            frames.insert(word(body), word(&body[2..]));
        }
        tags.push((code, &original[begin..at]));
        if code == 0 {
            break;
        }
    }
    if export.len() != 38 || export.len() != frames.len() {
        return Err("Unknown prompt layout".into());
    }
    let shapes = atlas(layout.prompt_font, layout.prompt_bold);
    let mut numbered = BTreeMap::<Vec<u8>, u16>::new();
    let mut defs = vec![];
    let mut sprites = vec![];
    for (id, b) in export {
        let layers = place_layers(b, layout, &shapes);
        if layers.is_empty() {
            return Err("Unsupported controller symbol".into());
        }
        let mut sprite = id.to_le_bytes().to_vec();
        sprite.extend(frames[&id].to_le_bytes());
        let mut depth = 0u16;
        for Placed {
            shape,
            sx,
            sy,
            shear,
            x,
            y,
            ink,
            paper,
        } in layers
        {
            let sid = if let Some(id) = numbered.get(shape) {
                *id
            } else {
                let next = 1024 + numbered.len() as u16;
                numbered.insert(shape.to_vec(), next);
                let mut data = next.to_le_bytes().to_vec();
                data.extend(shape);
                tag(&mut defs, 32, &data);
                next
            };
            depth += 1;
            let tint = color_transform(ink, paper);
            let mut place = vec![if tint.is_empty() { 6 } else { 14 }];
            place.extend(depth.to_le_bytes());
            place.extend(sid.to_le_bytes());
            place.extend(matrix(sx, sy, shear, x, y));
            place.extend(tint);
            tag(&mut sprite, 26, &place);
        }
        tag(&mut sprite, 1, &[]);
        tag(&mut sprite, 0, &[]);
        tag(&mut sprites, 39, &sprite);
    }
    let mut out = original[..start].to_vec();
    let mut inserted = false;
    for (code, raw) in tags {
        if matches!(code, 32 | 39) {
            if !inserted {
                out.extend(&defs);
                out.extend(&sprites);
                inserted = true;
            }
        } else {
            out.extend(raw);
        }
    }
    if out.len() > original.len() {
        return Err("Key artwork exceeds the supported icon resource size".into());
    }
    out.resize(original.len(), 0);
    Ok(out)
}
