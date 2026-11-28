use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
mod schemes;
pub use schemes::Scheme;
pub(crate) use schemes::valid_shortcut;
#[cfg(windows)]
mod scheme_hud;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Runner,
    Native,
    Virtual,
    Universal,
}

impl Mode {
    pub(crate) fn pause_slot(self) -> crate::pause_preferences::Slot {
        use crate::pause_preferences::Slot;
        match self {
            Self::Runner => Slot::Controller,
            Self::Native | Self::Virtual | Self::Universal => Slot::MouseKeyboard,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub mode: Mode,
    pub last_mouse_mode: Mode,
    pub(crate) pad_buttons: [u8; 16],
    pub bindings: BTreeMap<String, u8>,
    pub virtual_bindings: BTreeMap<String, u8>,
    pub sensitivity: f32,
    pub experimental_mouse: bool,
    pub full_turn_speed: f32,
    pub slow_look_assist: f32,
    pub prefer_mouse_device: bool,
    pub invert_y: bool,
    pub mouse_deadzone: f32,
    pub keyboard_prompts: bool,
    pub dual_prompts: bool,
    pub prompt_colors: PromptColors,
    pub prompt_style: PromptStyle,
    #[serde(default)]
    pub expanded_prompts: bool,
    #[serde(default)] // Older layouts derive their size from expanded_prompts.
    pub prompt_dimensions: Option<[u8; 2]>,
    pub prompt_font: PromptFont,
    pub prompt_bold: bool,
    pub prompt_italic: bool,
    pub prompt_text_percent: u8,
    pub prompt_depth: bool,
    pub schemes_enabled: bool,
    pub start_scheme: Scheme,
    pub driving_bindings: BTreeMap<String, u8>,
    pub scheme_prev_key: u8,
    pub scheme_next_key: u8,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            mode: Mode::Runner,
            last_mouse_mode: Mode::Universal,
            pad_buttons: std::array::from_fn(|i| i as u8),
            bindings: BTreeMap::new(),
            virtual_bindings: BTreeMap::new(),
            sensitivity: 3.0,
            experimental_mouse: true,
            full_turn_speed: 12000.,
            slow_look_assist: 0.20,
            prefer_mouse_device: true,
            invert_y: false,
            mouse_deadzone: 0.18,
            keyboard_prompts: true,
            dual_prompts: true,
            prompt_colors: PromptStyle::Boulevard.palette(),
            prompt_style: PromptStyle::Boulevard,
            expanded_prompts: true,
            prompt_dimensions: Some([45, 40]),
            prompt_font: PromptFont::Josefin,
            prompt_bold: true,
            prompt_italic: true,
            prompt_text_percent: 95,
            prompt_depth: true,
            schemes_enabled: true,
            start_scheme: Scheme::Walking,
            driving_bindings: BTreeMap::new(),
            scheme_prev_key: 0xdb,
            scheme_next_key: 0xdd,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PromptColors {
    pub walking: [u8; 3],
    pub driving: [u8; 3],
    pub background: [u8; 3],
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PromptFont {
    #[default]
    Josefin,
    Condensed,
}

impl Layout {
    // A permutation keeps every physical button usable, even after several swaps.
    fn valid_pad_buttons(&self) -> bool {
        let mask = self.pad_buttons.iter().fold(0u32, |seen, &i| {
            seen | 1u32.checked_shl(u32::from(i)).unwrap_or(0)
        });
        mask == 0xffff
    }

    pub fn pad_output(&self, physical: usize) -> usize {
        if self.valid_pad_buttons() && physical < self.pad_buttons.len() {
            usize::from(self.pad_buttons[physical])
        } else {
            physical
        }
    }

    pub fn swap_pad_buttons(&mut self, first: usize, second: usize) {
        if first >= 16 || second >= 16 { return; }
        if !self.valid_pad_buttons() { self.reset_pad_buttons(); }
        self.pad_buttons.swap(first, second);
    }

    pub fn reset_pad_buttons(&mut self) {
        self.pad_buttons = std::array::from_fn(|i| i as u8);
    }

    fn pad_swap_argument(&self) -> Option<String> {
        if self.mode != Mode::Runner || !self.valid_pad_buttons()
            || self.pad_buttons.iter().enumerate().all(|(i, &out)| i == usize::from(out)) {
            return None;
        }
        Some(self.pad_buttons.iter().map(|&n| char::from_digit(u32::from(n), 16).unwrap()).collect())
    }

    pub fn keycap_pixels(&self) -> [u8; 2] {
        self.prompt_dimensions.unwrap_or(if self.expanded_prompts { [36,45] } else { [27,27] })
            .map(|n| n.clamp(1,64))
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PromptStyle {
    #[default]
    Classic,
    Marina,
    Boulevard,
}

impl PromptStyle {
    pub const ALL: [Self; 3] = [Self::Classic, Self::Marina, Self::Boulevard];
    pub fn name(self) -> &'static str {
        match self { Self::Classic => "Classic", Self::Marina => "Marina", Self::Boulevard => "Boulevard" }
    }
    pub fn palette(self) -> PromptColors {
        match self {
            Self::Classic => PromptColors::default(),
            Self::Marina => PromptColors { walking: [166,248,231], driving: [255,184,208], background: [30,36,52] },
            Self::Boulevard => PromptColors { walking: [65,29,55], driving: [0,162,130], background: [255,218,186] },
        }
    }
}

impl Default for PromptColors {
    fn default() -> Self {
        Self { walking: [0; 3], driving: [0; 3], background: [255; 3] }
    }
}

impl PromptColors {
    pub fn outline(self) -> [u8; 3] {
        let [r,g,b] = self.background.map(u32::from);
        if 299*r + 587*g + 114*b < 128_000 { [255; 3] } else { [0; 3] }
    }
}

// Control, key used by the supported native layout, XInput button mask.
pub const CONTROLS: [(&str, u8, u16); 24] = [
    ("A", 13, 0x1000),
    ("B", 8, 0x2000),
    ("X", b'X', 0x4000),
    ("Y", b'Y', 0x8000),
    ("LB", b'Q', 256),
    ("RB", b'E', 512),
    ("LT", b'Z', 0),
    ("RT", b'C', 0),
    ("VIEW", 9, 32),
    ("MENU", 27, 16),
    ("LS", b'F', 64),
    ("RS", b'H', 128),
    ("DPAD_UP", 38, 1),
    ("DPAD_DOWN", 40, 2),
    ("DPAD_LEFT", 37, 4),
    ("DPAD_RIGHT", 39, 8),
    ("LS_UP", b'W', 0),
    ("LS_DOWN", b'S', 0),
    ("LS_LEFT", b'A', 0),
    ("LS_RIGHT", b'D', 0),
    ("RS_UP", b'I', 0),
    ("RS_DOWN", b'K', 0),
    ("RS_LEFT", b'J', 0),
    ("RS_RIGHT", b'L', 0),
];
impl Layout {
    // The stick filter consumes seconds of full travel per device count.
    fn stick_gain(&self) -> f32 {
        if !self.experimental_mouse { return self.sensitivity.clamp(0.1, 5.0); }
        self.sensitivity.clamp(0.1, 5.0) * (1000.0 / self.full_turn_speed.clamp(1000.0, 64000.0))
    }
    fn stick_assist(&self) -> f32 {
        if self.experimental_mouse { self.slow_look_assist.clamp(0.0,0.35) } else { 0.0 }
    }
    fn alternate(&self, i:usize)->u8 {
        if self.uses_schemes() {return 0;}
        if self.mode!=Mode::Universal || self.virtual_bindings.contains_key(CONTROLS[i].0){return 0;}
        match i {0=>32,3=>b'Y',6=>b'E',7=>b'C',10=>16,11=>17,_=>0}
    }
    #[cfg(test)]
    #[cfg(test)]
    pub fn key(&self, i: usize) -> u8 {
        self.key_for(self.start_scheme,i)
    }
    pub fn key_for(&self, scheme: Scheme, i: usize) -> u8 {
        let (name, default, _) = CONTROLS[i];
        if self.uses_schemes() {
            let map=match scheme { Scheme::Walking=>&self.virtual_bindings,Scheme::Driving=>&self.driving_bindings };
            return map.get(name).copied().unwrap_or(scheme.keys()[i]);
        }
        let bindings = if self.uses_mapper() {
            &self.virtual_bindings
        } else {
            &self.bindings
        };
        bindings
            .get(name)
            .copied()
            .unwrap_or(match (self.mode, name) {
                (Mode::Virtual | Mode::Universal, "LT") => 2,
                (Mode::Virtual | Mode::Universal, "RT") => 1,
                (Mode::Universal, "Y") => 9,
                (Mode::Universal, "VIEW") => b'V',
                (Mode::Universal, "RB") => b'Z',
                _ => default,
            })
    }
    pub fn launch_switches(&self) -> String {
        let mut lines = Vec::new();
        if self.uses_mapper() {
            lines.push("VICTORY_ONE_PAD=0".into());
            lines.push("VICTORY_MOUSE_CAPTURE=0".into());
        }
        if self.mode == Mode::Native {
            lines.push("VICTORY_MOUSE_CAPTURE=1".into());
            lines.push("VICTORY_MOUSE_WARP=1".into());
            for (name, _, _) in CONTROLS {
                if let Some(vk) = self.bindings.get(name).filter(|&&vk| native_key(vk)) {
                    lines.push(format!("VICTORY_KEY_{name}=0x{vk:02X}"));
                }
            }
        }
        lines.join("\n")
    }
    pub fn uses_mapper(&self) -> bool {
        matches!(self.mode, Mode::Virtual | Mode::Universal)
    }
    pub fn uses_schemes(&self) -> bool {self.uses_mapper() && self.schemes_enabled}
}
pub fn native_key(vk: u8) -> bool {
    (8..=254).contains(&vk) && !matches!(vk, 16..=18 | 0x70 | 0x72)
}

#[cfg(windows)]
#[test]
fn maps_mouse_and_keyboard_to_an_xbox_report() {
    let layout = Layout {
        mode: Mode::Virtual,
        ..Default::default()
    };
    assert_eq!((layout.key(6), layout.key(7)), (2, 1));
    let mut held = [false; 24];
    for i in [0, 7, 16, 18] {
        held[i] = true;
    }
    let r = virtual_pad::report(&layout, held, 8, -3);
    assert_eq!(
        (r.buttons.raw, r.right_trigger, r.left_trigger),
        (0x1000, 255, 0)
    );
    assert_eq!(
        (r.thumb_lx, r.thumb_ly, r.thumb_rx, r.thumb_ry),
        (-32767, 32767, 8, 3)
    );
    assert_eq!(
        virtual_pad::report(&layout, [false; 24], 0, 0),
        vigem_client::XGamepad::default()
    );
}

#[cfg(windows)]
mod mouse_look;
#[cfg(windows)]
mod pad_channel;
#[cfg(windows)]
mod raw_mouse;
pub(crate) mod runtime_input;
mod prompt_movie;
pub(crate) mod prompt_preview;
pub(crate) mod prompts;

#[cfg(windows)]
pub mod virtual_pad {
    include!("../data/palmvi_mouse_curve.rs");

    #[cfg(test)]
    #[test]
    fn camera_defaults_to_tuned_response_and_preserves_explicit_classic_settings() {
        let fresh: Layout = serde_json::from_str("{}").unwrap();
        assert!(fresh.experimental_mouse);
        assert_eq!(fresh.sensitivity, 3.0);
        let layout: Layout = serde_json::from_str(r#"{"mode":"Universal","sensitivity":1.0,"experimental_mouse":false,"full_turn_speed":64000.0,"slow_look_assist":0.35}"#).unwrap();
        assert!(!layout.experimental_mouse);
        assert_eq!(layout.stick_gain(), 1.0);
        assert_eq!(layout.stick_assist(), 0.0);
        let mut axis = MouseAxis::default();
        let mut expected = 0.0;
        for (counts, dt) in [(1,0.008_f32),(2,0.016),(80,0.004),(0,0.008),(-3,0.024)] {
            expected = expected * 0.8_f32.powf(dt / 0.008) + counts as f32 * 0.025;
            axis.sample_for_mode(counts, dt, layout.stick_gain(), true);
            assert_eq!(axis.output, expected);
        }
    }
    #[cfg(test)]
    #[test]
    fn slow_look_assist_lifts_fine_diagonals_without_accelerating_fast_turns() {
        let axes = |x, y, idle| [x,y].map(|output| MouseAxis {output, idle, carry:0.0});
        let fine = axes(0.012, 0.016, 0.0);
        let [x,y] = mouse_stick(fine,0.2);
        assert!(x.hypot(y) > 0.16 && (x/y-0.75).abs() < 0.00001);
        assert_eq!(mouse_stick(fine,0.0), [0.012,0.016]);
        assert_eq!(mouse_stick(axes(-0.6,0.2,0.0),0.35), [-0.6,0.2]);
        assert_eq!(mouse_stick(axes(0.012,0.016,0.050),0.2), [0.012,0.016]);
        assert_eq!(mouse_stick(axes(0.,0.,0.),0.2), [0.,0.]);
        let mut previous = 0.0;
        for step in 1..=1000 {
            let radius = step as f32 / 1000.0;
            let [out,_] = mouse_stick(axes(radius,0.,0.),0.35);
            assert!(out >= previous);
            previous = out;
        }
    }

    #[cfg(test)]
    #[test]
    fn fine_motion_has_no_minimum_jump_and_decay_tracks_elapsed_time() {
        let mut axis = MouseAxis::default();
        let first = axis.sample(1,0.008,1.);
        assert!((first-0.025).abs()<1e-6);
        let mut split = axis;
        let two = axis.sample(0,0.016,1.);
        assert!((two-first*0.64).abs()<1e-6);
        split.sample(0,0.008,1.);
        assert!((split.sample(0,0.008,1.)-two).abs()<1e-6);
        assert!(axis.sample(-1,0.008,1.)<0.);
    }
    #[cfg(test)]
    #[test]
    fn quick_and_slow_swipes_deliver_the_same_distance_within_the_reserve() {
        for tick in [0.002, 0.008, 1.0 / 15.0] {
            let travel = |burst| {
                let mut axis = MouseAxis::default();
                (0..600).map(|i| {
                    let counts = if burst { if i == 0 { 100 } else { 0 } } else { i32::from(i < 100) };
                    axis.sample(counts, tick, 1.0) * tick
                }).sum::<f32>()
            };
            assert!((travel(true) - travel(false)).abs() < 0.001, "tick {tick}");
        }
        let mut axis = MouseAxis::default();
        assert_eq!(axis.sample(10000,0.008,1.0), 1.0);
        assert!(axis.sample(-1,0.008,1.0) < 0.0);
        assert_eq!(axis.carry, 0.0);
        axis.sample(-5000,0.008,1.0);
        assert_eq!(axis.sample(0,0.5,1.0), 0.0);
    }

    #[cfg(test)]
    #[test]
    fn an_800_count_swipe_keeps_its_distance_at_realistic_hand_speeds() {
        let layout = Layout { sensitivity: 1.0, ..Default::default() };
        for tick in [0.001_f32, 0.008, 1.0/15.0] {
            let travel = |duration: f32| {
                let mut emitted = 0;
                let mut axis = MouseAxis::default();
                (1..=(1.5/tick) as usize).map(|i| {
                    let next = (800.0 * (tick*i as f32/duration).min(1.0)).round() as i32;
                    let counts = next-emitted;
                    emitted = next;
                    axis.sample(counts,tick,layout.stick_gain()) * tick
                }).sum::<f32>()
            };
            let slow = travel(0.5);
            assert!((slow - 800.0/12000.0).abs() < 0.0001);
            assert!((travel(0.04)-slow).abs() < 0.0001);
        }
    }
    use super::*;
    use super::{
        mouse_look::MouseLook,
        raw_mouse::{CursorLock, RawMouse},
    };
    use crate::window_metrics::{process_tree, Worker};
    use std::time::{Duration, Instant};
    use vigem_client::{Client, TargetId, XGamepad, XTarget};
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::GetAsyncKeyState, WindowsAndMessaging::*,
    };

    pub(crate) enum Output {
        Direct(Option<super::scheme_hud::SchemeEvent>),
        Driver(XTarget, Option<super::scheme_hud::SchemeEvent>),
        Runtime(super::pad_channel::Channel, Option<super::scheme_hud::SchemeEvent>),
    }
    #[derive(Default)]
    struct Wheel {
        units: i32,
        pulse: Option<(usize, Instant)>,
    }
    impl Wheel {
        fn button(&mut self, now: Instant, delta: i32) -> Option<usize> {
            self.units = self.units.saturating_add(delta).clamp(-480, 480);
            if let Some((button, start)) = self.pulse {
                let elapsed = now.duration_since(start).as_millis();
                if elapsed < 65 {
                    return Some(button);
                }
                if elapsed < 110 {
                    return None;
                }
                self.pulse = None;
            }
            if self.units.abs() < 120 {
                return None;
            }
            let button = if self.units > 0 { 12 } else { 13 };
            self.units -= self.units.signum() * 120;
            self.pulse = Some((button, now));
            Some(button)
        }
    }
    impl Output {
        fn update(
            &mut self,
            report: &XGamepad,
            motion: Option<([i32; 2], &Layout)>,
        ) -> Result<(), String> {
            match self {
                Self::Direct(_) => Ok(()),
                Self::Driver(pad, _) => pad.update(report).map_err(|e| e.to_string()),
                Self::Runtime(pad, _) => {
                    pad.update(report, motion);
                    Ok(())
                }
            }
        }
    }

    pub(crate) fn connect(
        layout: &Layout,
        cmd: &mut std::process::Command,
        job: &crate::JobHandle,
    ) -> Result<Option<Output>, String> {
        cmd.env_remove(runtime_input::PAD_BUTTONS);
        if let Some(swaps) = layout.pad_swap_argument() {
            if runtime_input::supports_button_swaps(std::path::Path::new(cmd.get_program())) {
                cmd.env(runtime_input::PAD_BUTTONS, &swaps);
                job.lock().unwrap().log.report("Controller: applying physical button swaps.");
            } else {
                job.lock().unwrap().log.report("Controller: this player uses its original button layout. Reinstall a compatible source build to enable button swaps.");
            }
        }
        if !layout.uses_mapper() {
            return Ok(None);
        }
        let native_hud = layout.uses_schemes() && runtime_input::supports_scheme_hud(std::path::Path::new(cmd.get_program()));
        let scheme_event = |cmd: &mut std::process::Command| -> Result<super::scheme_hud::SchemeEvent, String> {
            let mut event = super::scheme_hud::SchemeEvent::create(cmd, layout.start_scheme)?;
            if native_hud {
                if let Err(e) = event.enable_native(cmd, layout) {
                    job.lock().unwrap().log.report(format!("Using Windows scheme overlay: {e}"));
                }
            }
            Ok(event)
        };
        let prompt_event = |cmd: &mut std::process::Command| {
            if layout.uses_schemes() && (native_hud || (layout.keyboard_prompts && !layout.dual_prompts)) {
                match scheme_event(cmd) {
                    Ok(event) => return Some(event),
                    Err(err) => job.lock().unwrap().log.report(format!("Scheme-specific prompt artwork unavailable: {err}")),
                }
            }
            None
        };
        let mut neptune_fixed_available = false;
        if layout.mode == Mode::Universal {
            use super::runtime_input::{self, Support};
            cmd.env("PALMVI_CLASSIC_MOUSE",if layout.experimental_mouse {"0"} else {"1"});
            cmd.env("PALMVI_SLOW_LOOK_ASSIST",layout.stick_assist().to_string());
            let support=runtime_input::identify(std::path::Path::new(cmd.get_program()));
            neptune_fixed_available=support==Support::Neptune && layout.virtual_bindings.is_empty() && layout.driving_bindings.is_empty() && !layout.invert_y && (!layout.uses_schemes() || layout.start_scheme==Scheme::Walking);
            match support {
                Support::DirectSchemes | Support::Direct if support==Support::DirectSchemes || !layout.uses_schemes() => {
                    let mut settings: Vec<String> = (0..CONTROLS.len()).map(|i| layout.key_for(Scheme::Walking,i).to_string()).collect();
                    settings.extend((0..CONTROLS.len()).map(|i|layout.alternate(i).to_string()));
                    settings.push(layout.stick_gain().to_string());
                    settings.push(u8::from(layout.invert_y).to_string());
                    cmd.env("PALMVI_TITLE_INPUT_V2",settings.join(","));
                    if layout.experimental_mouse && layout.prefer_mouse_device {
                        cmd.env("PALMVI_MOUSE_DEVICE_GAIN", layout.sensitivity.to_string());
                    } else {
                        cmd.env_remove("PALMVI_MOUSE_DEVICE_GAIN");
                    }
                    if layout.experimental_mouse {
                        job.lock().unwrap().log.report(format!("Camera: full stick at {:.0} mouse counts/s; native mouse readings {} when supported.", 1000.0/layout.stick_gain(), if layout.prefer_mouse_device {"enabled"} else {"disabled"}));
                    } else {
                        job.lock().unwrap().log.report("Camera: original mouse response.");
                    }
                    let event=if layout.uses_schemes() {
                        let driving=(0..24).map(|i|layout.key_for(Scheme::Driving,i).to_string()).collect::<Vec<_>>().join(",");
                        cmd.env("PALMVI_DRIVING_KEYS",driving);
                        Some(scheme_event(cmd)?)
                    }else{None};
                    job.lock().unwrap().log.report("Universal input: title-window raw mouse and mapped keyboard, sampled inside the player. Click or F9 captures, Esc releases.");
                    return Ok(Some(Output::Direct(event)));
                }
                Support::Palm => {
                    let channel = super::pad_channel::Channel::create()?;
                    cmd.env(runtime_input::CHANNEL, &channel.name);
                    job.lock().unwrap().log.report("Universal input: PalmVI GameInput adapter (driver-free). Click the game or press F9 for mouse look; Esc releases.");
                    return Ok(Some(Output::Runtime(channel, prompt_event(cmd))));
                }
                Support::Neptune if neptune_fixed_available && !layout.uses_schemes() => {
                    if !cmd.get_envs().any(|(k,_)| k == "VICTORY_KEYBOARD") { cmd.env("VICTORY_KEYBOARD","1"); }
                    if !cmd.get_envs().any(|(k,_)| k == "VICTORY_MOUSE") { cmd.env("VICTORY_MOUSE",layout.sensitivity.to_string()); }
                    job.lock().unwrap().log.report("Universal input: built-in Neptune keyboard and mouse. Disconnect physical pads, then click the game or press F9.");
                    return Ok(None);
                }
                _ => job.lock().unwrap().log.report("Universal input: using the virtual Xbox controller for this executable. Reinstall compatible source builds with Universal selected for driver-free input."),
            }
        }
        let client = match Client::connect() {
            Ok(client)=>client,
            Err(_) if neptune_fixed_available=>{
                if !cmd.get_envs().any(|(k,_)| k=="VICTORY_KEYBOARD"){cmd.env("VICTORY_KEYBOARD","1");}
                if !cmd.get_envs().any(|(k,_)| k=="VICTORY_MOUSE"){cmd.env("VICTORY_MOUSE",layout.sensitivity.to_string());}
                job.lock().unwrap().log.report("Using Neptune's fixed walking controls. Live control schemes require the virtual Xbox driver on this prebuilt player.");
                return Ok(None);
            }
            Err(e)=>{
            let help = if layout.mode == Mode::Universal {
                "For a compatible Git project, select Installation → Reinstall with Universal enabled. Other prebuilt players require ViGEmBus for the virtual controller fallback."
            } else {
                "Enable an installed ViGEmBus driver, or select runner input in Settings → Controller."
            };
            return Err(format!("Virtual Xbox controller unavailable ({e}). {help}"));
            }
        };
        let mut pad = XTarget::new(client, TargetId::XBOX360_WIRED);
        pad.plugin()
            .and_then(|()| pad.wait_ready())
            .map_err(|e| format!("Connecting virtual controller: {e}"))?;
        Ok(Some(Output::Driver(pad, prompt_event(cmd))))
    }

    fn axis(positive: bool, negative: bool) -> i16 {
        (positive as i16 - negative as i16) * 32767
    }

    pub(super) fn report(layout: &Layout, held: [bool; 24], dx: i16, dy: i16) -> XGamepad {
        let mut p = XGamepad::default();
        for (i, (_, _, mask)) in CONTROLS.iter().enumerate() {
            if held[i] {
                p.buttons.raw |= mask;
            }
        }
        p.left_trigger = if held[6] { 255 } else { 0 };
        p.right_trigger = if held[7] { 255 } else { 0 };
        p.thumb_lx = axis(held[19], held[18]);
        p.thumb_ly = axis(held[16], held[17]);
        p.thumb_rx = dx.saturating_add(axis(held[23], held[22]));
        p.thumb_ry = (if layout.invert_y {
            dy
        } else {
            dy.saturating_neg()
        })
        .saturating_add(axis(held[20], held[21]));
        p
    }

    pub(crate) fn run(mut pad: Output, pid: u32, layout: Layout, job: crate::JobHandle) -> Worker {
        Worker::spawn(move |stop| {
            if matches!(pad,Output::Direct(None)) {
                // In fixed mode the player owns input and there is no HUD to update.
                let _=stop.recv();return;
            }
            let mut family = vec![pid];
            let mut refreshed = Instant::now();
            let mut capture: Option<(windows_sys::Win32::Foundation::HWND, RawMouse, CursorLock)> =
                None;
            let mut look = MouseLook::default();
            let mut response = [MouseAxis::default(); 2];
            let mut last_tick = Instant::now();
            let mut wheel = Wheel::default();
            let mut pause_down = false;
            let universal = layout.mode == Mode::Universal;
            let mut paused = universal;
            let mut last_window = std::ptr::null_mut();
            let mut left_down = false;
            let mut ignore_left = false;
            let mut scheme=super::schemes::Carousel::new(layout.start_scheme);
            let mut hud = super::scheme_hud::SessionHud::default();
            let mut player_drawing = false;
            while stop.recv_timeout(Duration::from_millis(if capture.is_some() {
                4
            } else {
                16
            })) == Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            {
                // Poll only while the game or its child owns the foreground window.
                let hwnd = unsafe { GetForegroundWindow() };
                let mut owner = 0;
                unsafe { GetWindowThreadProcessId(hwnd, &mut owner) };
                if !family.contains(&owner) && refreshed.elapsed() >= Duration::from_secs(1) {
                    family = process_tree(pid);
                    refreshed = Instant::now();
                }
                let focused = family.contains(&owner) && !hwnd.is_null();
                let key_down = |key: i32| unsafe { GetAsyncKeyState(key) < 0 };
                if layout.uses_schemes(){
                    let now=Instant::now();
                    let keys=[layout.scheme_prev_key,layout.scheme_next_key].map(|key|focused && key_down(i32::from(key)));
                    let previous=scheme.current;
                    if scheme.poll(focused,keys,now){
                        if let Output::Direct(Some(event)) | Output::Driver(_,Some(event)) | Output::Runtime(_,Some(event)) = &pad {
                            if let Err(e)=event.select(scheme.current){
                                if matches!(pad, Output::Direct(_)) { scheme.current=previous; }
                                job.lock().unwrap().log.report(format!("Could not change control scheme: {e}"));
                            }
                        }
                        if scheme.current != previous {
                            job.lock().unwrap().log.push(format!("PalmVI input: switched to {}.", scheme.current.label()));
                        }
                    }
                    let native = match &mut pad {
                        Output::Direct(Some(event)) | Output::Driver(_,Some(event)) | Output::Runtime(_,Some(event)) => event.drawing_in_player(now),
                        _ => false,
                    };
                    if native != player_drawing {
                        job.lock().unwrap().log.report(if native { "Control scheme HUD rendering inside the player." } else { "Control scheme HUD returned to the Windows overlay." });
                        player_drawing = native;
                    }
                    hud.tick((focused && !native).then_some(hwnd), &layout, scheme.current, scheme.expanded(now),
                        now, |message| job.lock().unwrap().log.report(message));
                }
                if matches!(pad,Output::Direct(_)){continue;}
                let binding=|i|layout.key_for(scheme.current,i);
                let window = if focused { hwnd } else { std::ptr::null_mut() };
                if last_window != window {
                    capture.take();
                    let _ = pad.update(&XGamepad::default(), None);
                    look = MouseLook::default();
                    response = [MouseAxis::default();2];
                    wheel = Wheel::default();
                    if universal {
                        paused = true;
                    }
                    last_window = window;
                    pause_down = focused && (key_down(0x77) || (universal && key_down(0x78)));
                    left_down = focused && key_down(1);
                    ignore_left = false;
                }
                if !focused {
                    continue;
                }

                let left = key_down(1);
                let toggle = key_down(0x77) || (universal && key_down(0x78));
                if toggle && !pause_down {
                    paused = !paused;
                } else if universal {
                    if key_down(0x1b) {
                        paused = true;
                    } else if paused && left && !left_down && CursorLock::over_client(hwnd) {
                        paused = false;
                        ignore_left = true;
                    }
                }
                pause_down = toggle;
                left_down = left;
                ignore_left &= left;
                if paused {
                    if capture.take().is_some() {
                        let _ = pad.update(&XGamepad::default(), None);
                        look = MouseLook::default();
                        response = [MouseAxis::default();2];
                        wheel = Wheel::default();
                    }
                    if universal {
                        let held = std::array::from_fn(|i| {
                            binding(i) >= 8 && key_down(i32::from(binding(i))) || layout.alternate(i)!=0 && key_down(i32::from(layout.alternate(i)))
                        });
                        if let Err(e) =
                            pad.update(&report(&layout, held, 0, 0), Some(([0, 0], &layout)))
                        {
                            job.lock()
                                .unwrap()
                                .log
                                .push(format!("Controller disconnected: {e}"));
                            break;
                        }
                    }
                    continue;
                }
                if capture.is_none() {
                    let Some(cursor) = CursorLock::acquire(hwnd) else {
                        continue;
                    };
                    match RawMouse::open() {
                        Ok(raw) => capture = Some((hwnd, raw, cursor)),
                        Err(error) => {
                            job.lock().unwrap().log.push(format!("Virtual mouse capture failed: {error}. Select runner input to try its mouse support."));
                            break;
                        }
                    }
                    last_tick = Instant::now();
                    continue;
                }
                let now = Instant::now();
                let (delta, wheel_delta) = capture.as_ref().unwrap().1.delta();
                let [dx, dy] = if matches!(pad, Output::Runtime(..)) {
                    [0, 0]
                } else if universal {
                    let dt = now.duration_since(last_tick).as_secs_f32();
                    for (axis, counts) in response.iter_mut().zip(delta) {
                        axis.sample_for_mode(counts, dt, layout.stick_gain(), !layout.experimental_mouse);
                    }
                    mouse_stick(response, layout.stick_assist()).map(|v| (v.clamp(-1.,1.)*32767.).round() as i16)
                } else {
                    look.sample(
                        delta,
                        now.duration_since(last_tick),
                        layout.sensitivity,
                        layout.mouse_deadzone,
                    )
                };
                last_tick = now;
                let mut held = std::array::from_fn(|i| {
                    !(ignore_left && binding(i) == 1) && key_down(i32::from(binding(i))) || layout.alternate(i)!=0 && key_down(i32::from(layout.alternate(i)))
                });
                if layout.mode == Mode::Universal {
                    if let Some(button) = wheel.button(now, wheel_delta) {
                        held[button] = true;
                    }
                }
                if let Err(e) = pad.update(&report(&layout, held, dx, dy), Some((delta, &layout))) {
                    job.lock()
                        .unwrap()
                        .log
                        .push(format!("Virtual controller disconnected: {e}"));
                    break;
                }
            }
            let _ = pad.update(&XGamepad::default(), None);
        })
    }
}
