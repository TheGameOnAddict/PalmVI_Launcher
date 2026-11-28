// SPDX-License-Identifier: GPL-3.0-or-later
// Included in the host's report conversion, after XInput / HID device selection.
.map(|mut pad| {
    static OUTPUTS: std::sync::OnceLock<Option<[usize; 16]>> = std::sync::OnceLock::new();
    let outputs = OUTPUTS.get_or_init(|| {
        let value = std::env::var("PALMVI_PAD_BUTTONS_V1").ok()?;
        if value.len() != 16 { return None; }
        let mut slots = [0; 16];
        let mut seen = 0u16;
        for (i, byte) in value.bytes().enumerate() {
            let index = char::from(byte).to_digit(16)? as usize;
            if seen & (1 << index) != 0 { return None; }
            seen |= 1 << index;
            slots[i] = index;
        }
        Some(slots)
    });
    if let Some(outputs) = outputs {
        const MASKS: [u32; 16] = [A, B, X, Y, LEFT_SHOULDER, RIGHT_SHOULDER, 0, 0,
            VIEW, MENU, LEFT_STICK, RIGHT_STICK, UP, DOWN, LEFT, RIGHT];
        let pressed = pad.buttons;
        let triggers = [pad.left_trigger, pad.right_trigger];
        pad.buttons &= !MASKS.iter().fold(0, |bits, &mask| bits | mask);
        for (source, &dest) in outputs.iter().enumerate() {
            let amount = match source {
                6 | 7 => triggers[source - 6],
                _ => if pressed & MASKS[source] != 0 { 1.0 } else { 0.0 },
            };
            match dest {
                6 => pad.left_trigger = amount,
                7 => pad.right_trigger = amount,
                _ if amount >= 0.5 => pad.buttons |= MASKS[dest],
                _ => {}
            }
        }
    }
    pad
})
