use super::Layout;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scheme {
    #[default]
    Walking,
    Driving,
}
impl Scheme {
    pub fn label(self) -> &'static str {
        match self {
            Self::Walking => "Walking",
            Self::Driving => "Driving",
        }
    }
    fn cycle(self, direction: isize) -> Self {
        let choices = [Self::Walking, Self::Driving];
        let index = choices.iter().position(|s| *s == self).unwrap();
        choices[(index as isize + direction).rem_euclid(choices.len() as isize) as usize]
    }
    pub(super) fn keys(self) -> [u8; 24] {
        match self {
            Self::Walking => [
                0xa0, b'R', 32, b'F', 9, b'Q', 2, 1, b'V', 27, 0xa2, b'C', 38, 40, 37, 39, b'W',
                b'S', b'A', b'D', b'I', b'K', b'J', b'L',
            ],
            Self::Driving => [
                b'X', b'R', b'Q', b'F', 1, 32, b'S', b'W', b'V', 27, b'E', b'C', 38, 40, 37, 39,
                0x68, 0x62, b'A', b'D', b'I', b'K', b'J', b'L',
            ],
        }
    }
    pub fn action(self, i: usize) -> &'static str {
        const COMMON: [&str; 24] = [
            "Jump / climb",
            "Crouch",
            "Melee",
            "Interact",
            "Holster",
            "Cover",
            "Aim / interact",
            "Shoot",
            "Map",
            "Pause",
            "Run",
            "Look behind",
            "Cellphone",
            "Objective / minimap",
            "D-pad left",
            "D-pad right",
            "Forward",
            "Backward",
            "Left",
            "Right",
            "Look up",
            "Look down",
            "Look left",
            "Look right",
        ];
        if self == Self::Driving {
            match i {
                0 => "Handbrake",
                1 => "Headlights",
                2 => "Melee",
                3 => "Exit vehicle",
                5 => "Shoot",
                6 => "Brake / reverse",
                7 => "Accelerate",
                10 => "Horn / nitrous",
                14 => "Indicate left",
                15 => "Indicate right",
                16 => "Lean forward",
                17 => "Lean back",
                18 => "Steer left",
                19 => "Steer right",
                _ => COMMON[i],
            }
        } else {
            COMMON[i]
        }
    }
}

pub fn valid_shortcut(layout: &Layout, key: u8) -> bool {
    (8..=254).contains(&key)
        && !matches!(key, 16..=18 | 27 | 0x5b | 0x5c | 0x70 | 0x72 | 0x77 | 0x78)
        && ![Scheme::Walking, Scheme::Driving]
            .into_iter()
            .any(|s| (0..24).any(|i| layout.key_for(s, i) == key))
}

pub(super) struct Carousel {
    pub current: Scheme,
    down: Option<[bool; 2]>,
    until: Option<Instant>,
    last_seat: Option<Scheme>,
}
impl Carousel {
    pub fn new(current: Scheme) -> Self {
        Self {
            current,
            down: None,
            until: None,
            last_seat: None,
        }
    }
    pub fn poll(&mut self, focused: bool, down: [bool; 2], now: Instant) -> bool {
        if !focused {
            self.down = None;
            self.until = None;
            return false;
        }
        let Some(was) = self.down.replace(down) else {
            return false;
        };
        let direction = isize::from(down[1] && !was[1]) - isize::from(down[0] && !was[0]);
        if direction == 0 {
            return false;
        }
        self.select(self.current.cycle(direction), now);
        true
    }
    pub fn select(&mut self, selected: Scheme, now: Instant) {
        if self.current != selected {
            self.current = selected;
            self.until = Some(now + Duration::from_secs(3));
        }
    }
    pub fn observe_seat(&mut self, observed: Option<Scheme>, now: Instant) {
        if let Some(selected) = observed {
            if self.last_seat != Some(selected) {
                self.last_seat = Some(selected);
                self.select(selected, now);
            }
        }
    }
    pub fn expanded(&self, now: Instant) -> bool {
        self.until.is_some_and(|t| now < t)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::Mode;
    #[test]
    fn a_manual_scheme_survives_repeated_or_missing_seat_readings() {
        let now = Instant::now();
        let mut carousel = Carousel::new(Scheme::Walking);
        carousel.observe_seat(Some(Scheme::Walking), now);
        carousel.select(Scheme::Driving, now);
        carousel.observe_seat(None, now);
        carousel.observe_seat(Some(Scheme::Walking), now);
        assert_eq!(carousel.current, Scheme::Driving);
        carousel.observe_seat(Some(Scheme::Driving), now);
        carousel.observe_seat(Some(Scheme::Walking), now);
        assert_eq!(carousel.current, Scheme::Walking);
    }
    #[test]
    fn drive_keys_move_triggers_and_preserve_walk_edits() {
        let mut l = Layout {
            mode: Mode::Universal,
            ..Default::default()
        };
        assert_eq!(
            [
                l.key_for(Scheme::Driving, 7),
                l.key_for(Scheme::Driving, 6),
                l.key_for(Scheme::Driving, 5)
            ],
            [b'W', b'S', 32]
        );
        assert_ne!(l.key_for(Scheme::Driving, 16), b'W');
        l.virtual_bindings.insert("RT".into(), b'O');
        l.driving_bindings.insert("RT".into(), b'G');
        assert_eq!(l.key(7), b'O');
        l.start_scheme = Scheme::Driving;
        assert_eq!(l.key(7), b'G');
        assert!(!valid_shortcut(&l, b'G'));
        let saved: Layout = serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
        assert_eq!(saved.key(7), b'G');
    }
    #[test]
    fn tap_cycles_focus_loss_and_holding_do_not() {
        let mut s = Carousel::new(Scheme::Walking);
        let t = Instant::now();
        for key in [[true, false], [false, true]] {
            assert!(!s.poll(true, key, t));
            s.poll(true, [false; 2], t);
            assert!(s.poll(true, key, t));
            assert_eq!(s.current, Scheme::Driving);
            assert!(!s.poll(true, key, t));
            assert!(s.expanded(t));
            assert!(!s.expanded(t + Duration::from_secs(4)));
            s.poll(false, [false; 2], t);
            assert!(!s.poll(true, key, t));
            s.poll(true, [false; 2], t);
            assert!(s.poll(true, key, t));
            assert_eq!(s.current, Scheme::Walking);
            s.poll(false, [false; 2], t);
        }
    }
}
