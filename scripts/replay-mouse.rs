//! Offline constant-distance swipe replay. Uses the same filter as the title adapter.
include!("../data/palmvi_mouse_curve.rs");

struct Travel {
    full_stick_seconds: f64,
    saturated_polls: usize,
    moving_polls: usize,
}

fn replay(counts: i32, motion_seconds: f64, intervals_ms: &[f64]) -> Travel {
    let mut axis = MouseAxis::default();
    let mut travel = Travel { full_stick_seconds: 0.0, saturated_polls: 0, moving_polls: 0 };
    let mut delivered = 0;
    let mut previous_output = 0.0;
    let mut time = 0.0;
    for &milliseconds in intervals_ms.iter().cycle() {
        let dt = milliseconds / 1000.0;
        // The last reported stick position is held until the next poll.
        travel.full_stick_seconds += previous_output * dt;
        time += dt;
        let cumulative = (f64::from(counts) * (time / motion_seconds).min(1.0)).round() as i32;
        let delta = cumulative - delivered;
        delivered = cumulative;
        axis.sample_for_mode(delta, dt as f32, 1.0, true);
        let output = mouse_stick([axis, MouseAxis::default()], 0.0)[0];
        // Match the i16 conversion in palmvi_title_input.rs.
        previous_output = f64::from((output.clamp(-1.0, 1.0) * 32767.0).round() as i16) / 32767.0;
        if delta != 0 {
            travel.moving_polls += 1;
            if output.abs() >= 1.0 {
                travel.saturated_polls += 1;
            }
        }
        // Include the complete release tail, also at low polling rates.
        if time >= motion_seconds + 1.0 {
            break;
        }
    }
    assert_eq!(delivered, counts);
    travel
}

fn main() {
    let schedules: &[(&str, &[f64])] = &[
        ("125 Hz", &[8.0]), ("60 Hz", &[1000.0 / 60.0]),
        ("30 Hz", &[1000.0 / 30.0]), ("15 Hz", &[1000.0 / 15.0]),
        ("mixed 8/33/17/65 ms", &[8.0, 33.0, 17.0, 65.0]),
    ];
    println!("Input polling | slow full-stick ms | fast full-stick ms | fast/slow | fast saturated/moving polls");
    for &(label, schedule) in schedules {
        let slow = replay(400, 0.750, schedule);
        let fast = replay(400, 0.060, schedule);
        println!("{label} | {:.1} | {:.1} | {:.1}% | {}/{}",
            slow.full_stick_seconds*1000.0, fast.full_stick_seconds*1000.0,
            100.0*fast.full_stick_seconds/slow.full_stick_seconds,
            fast.saturated_polls, fast.moving_polls);
    }
}
