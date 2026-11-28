use std::{collections::VecDeque, time::Duration};

/// Estimates mouse speed over two reports from a common 125 Hz mouse. A game can
/// sample the virtual stick between those reports without seeing it snap to zero.
#[derive(Default)]
pub(super) struct MouseLook {
    samples: VecDeque<(f32, [f32; 2])>,
    duration: f32,
}

impl MouseLook {
    pub(super) fn sample(
        &mut self,
        delta: [i32; 2],
        elapsed: Duration,
        sensitivity: f32,
        deadzone: f32,
    ) -> [i16; 2] {
        const WINDOW: f32 = 0.016;
        let dt = elapsed.as_secs_f32();
        if dt <= 0.0 || dt > 0.05 {
            *self = Self::default();
            return [0, 0];
        }
        let motion = delta.map(|d| d as f32);
        // Discard the old direction as soon as the hand reverses on that axis.
        for (_, counts) in &mut self.samples {
            for axis in 0..2 {
                if counts[axis] * motion[axis] < 0.0 {
                    counts[axis] = 0.0;
                }
            }
        }
        self.samples.push_back((dt, motion));
        self.duration += dt;
        while self.duration > WINDOW {
            let extra = self.duration - WINDOW;
            let Some((length, counts)) = self.samples.front_mut() else {
                break;
            };
            if *length <= extra {
                self.duration -= *length;
                self.samples.pop_front();
            } else {
                let keep = (*length - extra) / *length;
                *counts = counts.map(|value| value * keep);
                *length -= extra;
                self.duration = WINDOW;
            }
        }
        let mut sum = [0.0_f32; 2];
        for (_, counts) in &self.samples {
            sum[0] += counts[0];
            sum[1] += counts[1];
        }
        let distance = sum[0].hypot(sum[1]);
        if distance < 0.01 {
            return [0, 0];
        }
        let strength = (distance * sensitivity.clamp(0.1, 5.0) / (WINDOW * 5600.0)).min(1.0);
        let floor = deadzone.clamp(0.0, 0.35);
        let scale = (floor + (1.0 - floor) * strength) * 32767.0 / distance;
        sum.map(|v| (v * scale).round() as i16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_motion_is_steady_across_polling_rates_and_stops_promptly() {
        for interval in [1, 2, 4, 8] {
            let mut look = MouseLook::default();
            for t in 1..=40 {
                // Same hand speed, with position reports batched at different rates.
                let dx = if t % interval == 0 { interval * 2 } else { 0 };
                let [x, y] = look.sample([dx, 0], Duration::from_millis(1), 1.0, 0.0);
                if t >= 16 {
                    assert!((x - 11703).abs() <= 2, "poll {interval} ms, t {t}: {x}");
                }
                assert_eq!(y, 0);
            }
            for _ in 0..4 {
                look.sample([0, 0], Duration::from_millis(4), 1.0, 0.0);
            }
            assert_eq!(
                look.sample([0, 0], Duration::from_millis(4), 1.0, 0.0),
                [0, 0]
            );
        }
    }

    #[test]
    fn reversal_is_immediate_swipes_are_bounded_and_stalls_clear_input() {
        let mut look = MouseLook::default();
        let tick = Duration::from_millis(4);
        let fast = look.sample([900, 900], tick, 1.0, 0.18);
        assert!((i32::from(fast[0]) - 23170).abs() <= 1 && fast[0] == fast[1]);
        assert!(look.sample([-1, 0], tick, 1.0, 0.18)[0] < 0);
        assert_eq!(
            look.sample([400, 400], Duration::from_millis(300), 1.0, 0.18),
            [0, 0]
        );
        assert_eq!(look.sample([0, 0], tick, 1.0, 0.18), [0, 0]);
    }
}
