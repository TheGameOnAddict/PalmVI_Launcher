#[derive(Clone, Copy, Default)]
struct MouseAxis {
    output: f32,
    idle: f32,
    // Unserved distance in seconds of full stick travel.
    carry: f32,
}
impl MouseAxis {
    fn sample_for_mode(&mut self, counts: i32, elapsed: f32, gain: f32, classic: bool) {
        if classic {
            // Original title-window response. Clamp only at the stick boundary.
            self.output = self.output * 0.8_f32.powf(elapsed / 0.008) + counts as f32 * 0.025 * gain;
        } else {
            self.sample(counts, elapsed, gain);
        }
    }
    fn sample(&mut self, counts: i32, elapsed: f32, sensitivity: f32) -> f32 {
        if elapsed > 0.25 {
            *self = Self::default();
            return 0.0;
        }
        let dt = elapsed.max(0.000_001);
        // Preserve the fine-motion response at 8 ms, also when the game batches
        // more counts into a frame or polls several times inside that frame.
        let blend = -(0.8_f32.ln() * dt / 0.008).exp_m1();
        let distance = counts as f32 * sensitivity * 0.001;
        if distance * self.output < 0.0 {
            *self = Self::default();
        }
        self.idle = if counts == 0 { (self.idle + dt).min(1.0) } else { 0.0 };
        let requested = self.output * (1.0 - blend) + (distance + self.carry) * (blend / dt);
        self.output = requested.clamp(-1.0, 1.0);
        // A stick has a turn-speed limit. Spend brief flicks over following
        // polls, but never accumulate a long turn after the hand stops.
        self.carry = ((requested - self.output) * (dt / blend)).clamp(-0.096, 0.096);
        self.output
    }
}

// Lift the small stick values that a title's center deadzone can swallow.
// Work radially so diagonal aim stays straight. Never feed the lift back into
// the distance accumulator or apply it to native mouse or keyboard input.
fn mouse_stick(axes: [MouseAxis; 2], assist: f32) -> [f32; 2] {
    let xy = axes.map(|a| a.output);
    let radius = xy[0].hypot(xy[1]);
    if radius == 0.0 || radius >= 0.55 || assist <= 0.0 {
        return xy;
    }
    // Ignore the idle timer of an axis that hasn't contributed to this turn.
    let idle = axes.iter().filter(|a| a.output != 0.0)
        .map(|a| a.idle).fold(f32::INFINITY, f32::min);
    let release = ((0.048 - idle) / 0.032).clamp(0.0, 1.0);
    let t = radius / 0.55;
    let fade = 1.0 - t * t * (3.0 - 2.0 * t);
    let gain = 1.0 + assist.clamp(0.0, 0.35) * release * fade / (radius + 0.006);
    xy.map(|v| v * gain)
}
