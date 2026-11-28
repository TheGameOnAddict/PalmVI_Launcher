use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

type Records = BTreeMap<String, Record>;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(from = "Records", into = "Records")]
pub struct History(Arc<Mutex<Records>>);

#[derive(Clone, Default, Serialize, Deserialize)]
struct Record {
    total_ms: u64,
    session_ms: u64,
    samples: u64,
    mean_fps: f64,
    latest_fps: Option<f64>,
    #[serde(default)]
    draw_bins: BTreeMap<u32, FpsAverage>,
    #[serde(skip)]
    session_draw_bins: BTreeMap<u32, FpsAverage>,
    #[serde(skip)]
    has_draw_log: bool,
    #[serde(skip)]
    window: Option<crate::window_metrics::Reading>,
    #[serde(default)]
    all_sessions: Option<FpsAverage>,
    #[serde(default)]
    gameplay: FpsAverage,
    #[serde(skip)]
    capture: Option<Instant>,
    #[serde(skip)]
    started: Option<Instant>,
}

impl Record {
    fn average(&self) -> FpsAverage {
        // Older versions saved only the most recent session and its sample count.
        self.all_sessions.unwrap_or(FpsAverage {
            samples: self.samples,
            mean: self.mean_fps,
        })
    }

    fn snapshot(&self, now: Instant) -> Self {
        let mut record = self.clone();
        for (draws, avg) in std::mem::take(&mut record.session_draw_bins) {
            record.draw_bins.entry(draws).or_default().merge(avg);
        }
        if let Some(started) = record.started.take() {
            let ms = now.saturating_duration_since(started).as_millis() as u64;
            record.total_ms = record.total_ms.saturating_add(ms);
            record.session_ms = ms;
        }
        record
    }

    fn average_fps(&self) -> Option<f64> {
        let avg = self.average();
        (avg.samples > 0).then_some(avg.mean)
    }
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct FpsAverage {
    samples: u64,
    mean: f64,
}

impl FpsAverage {
    fn merge(&mut self, other: Self) {
        if other.samples > 0 {
            self.samples += other.samples;
            self.mean += (other.mean - self.mean) * (other.samples as f64 / self.samples as f64);
        }
    }
    fn observe(&mut self, value: f64) {
        self.samples += 1;
        self.mean += (value - self.mean) / self.samples as f64;
    }
}

pub struct ProfileStats {
    pub(crate) window: Option<crate::window_metrics::Reading>,
    pub playtime: String,
    pub average_fps: Option<f64>,
    pub latest_fps: Option<f64>,
    pub playing: bool,
}

impl From<Records> for History {
    fn from(records: Records) -> Self {
        Self(Arc::new(Mutex::new(records)))
    }
}

impl From<History> for Records {
    fn from(history: History) -> Self {
        let records = history.0.lock().unwrap();
        let now = Instant::now();
        records
            .iter()
            .map(|(key, record)| (key.clone(), record.snapshot(now)))
            .collect()
    }
}

pub const DEFAULT_DRAW_CUTOFF: u32 = 180;
pub const MAX_DRAW_CUTOFF: u32 = 1000;

impl History {
    #[cfg(test)]
    pub fn start(&self, key: String) -> Session {
        self.start_with_cutoff(key, DEFAULT_DRAW_CUTOFF)
    }

    pub fn start_with_cutoff(&self, key: String, cutoff: u32) -> Session {
        let mut records = self.0.lock().unwrap();
        let record = records.entry(key.clone()).or_default();
        *record = Record {
            total_ms: record.total_ms,
            all_sessions: Some(record.average()),
            gameplay: record.gameplay,
            draw_bins: record.snapshot(Instant::now()).draw_bins,
            started: Some(Instant::now()),
            ..Record::default()
        };
        Session {
            history: self.clone(),
            key,
            cutoff: cutoff.min(MAX_DRAW_CUTOFF),
        }
    }

    pub fn averages(&self) -> BTreeMap<String, f64> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(key, record)| {
                record
                    .average_fps()
                    .map(|fps| (key.clone(), fps))
            })
            .collect()
    }

    pub fn reset_fps(&self, key: &str) {
        if let Some(record) = self.0.lock().unwrap().get_mut(key) {
            record.all_sessions = Some(FpsAverage::default());
            record.gameplay = FpsAverage::default();
            record.draw_bins.clear();
            record.session_draw_bins.clear();
        }
    }

    pub fn draw_averages(&self, cutoff_for: impl Fn(&str) -> u32) -> BTreeMap<String, f64> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(key, record)| {
                let mut avg = FpsAverage::default();
                let cutoff = cutoff_for(key).min(MAX_DRAW_CUTOFF);
                for bins in [&record.draw_bins, &record.session_draw_bins] {
                    for (_, value) in bins.range((cutoff + 1)..) {
                        avg.merge(*value);
                    }
                }
                (avg.samples > 0).then(|| (key.clone(), avg.mean))
            })
            .collect()
    }

    pub fn gameplay_averages(&self) -> BTreeMap<String, f64> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(key, record)| {
                let avg = record.gameplay;
                (avg.samples > 0).then(|| (key.clone(), avg.mean))
            })
            .collect()
    }

    pub fn set_capture(&self, key: &str, enabled: bool) {
        if let Some(r) = self
            .0
            .lock()
            .unwrap()
            .get_mut(key)
            .filter(|r| r.started.is_some())
        {
            r.capture = enabled.then(|| Instant::now() + std::time::Duration::from_secs(8));
        }
    }

    pub fn capture_label(&self, key: &str) -> Option<String> {
        let start = self.0.lock().unwrap().get(key)?.capture?;
        let now = Instant::now();
        if now < start {
            return Some(format!(
                "Return to game · starts in {}s",
                (start - now).as_secs() + 1
            ));
        }
        let seconds = (now - start).as_secs();
        (seconds < 30).then(|| format!("Sampling gameplay · {}s left", 30 - seconds))
    }

    pub fn profile(&self, key: &str) -> Option<ProfileStats> {
        let records = self.0.lock().unwrap();
        let record = records.get(key)?;
        Some(ProfileStats {
            window: record.window,
            playtime: duration(
                record
                    .total_ms
                    .saturating_add(record.started.map_or(0, |t| t.elapsed().as_millis() as u64)),
            ),
            average_fps: record.average_fps(),
            latest_fps: record.latest_fps,
            playing: record.started.is_some(),
        })
    }
}

fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0 => "<1s".into(),
        1..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        _ => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
    }
}

pub struct Session {
    history: History,
    key: String,
    cutoff: u32,
}

impl Session {
    pub(crate) fn observe_window(
        &self,
        next: Option<crate::window_metrics::Reading>,
        changed: bool,
    ) {
        let mut records = self.history.0.lock().unwrap();
        let record = records.get_mut(&self.key).unwrap();
        record.window = next;
        if let Some(r) = next.filter(|_| changed && !record.has_draw_log) {
            record
                .session_draw_bins
                .entry(r.draws.min(MAX_DRAW_CUTOFF + 1))
                .or_default()
                .observe(r.base);
        }
    }
    pub fn observe(&self, line: &str) {
        if let Some(value) = renderer_fps(line) {
            let mut records = self.history.0.lock().unwrap();
            let record = records.get_mut(&self.key).unwrap();
            if let Some(draws) = line
                .split_once(" draws/frame")
                .and_then(|(s, _)| s.split_whitespace().last())
                .and_then(|s| s.parse::<u32>().ok())
            {
                // The log carries more precision. Pick one source for each session.
                if !record.has_draw_log {
                    record.session_draw_bins.clear();
                }
                record.has_draw_log = true;
                record
                    .session_draw_bins
                    .entry(draws.min(MAX_DRAW_CUTOFF + 1))
                    .or_default()
                    .observe(value);
            }
            if record.capture.is_some_and(|start| {
                Instant::now()
                    .checked_duration_since(start)
                    .is_some_and(|elapsed| elapsed.as_secs() < 30)
            }) {
                record.gameplay.observe(value);
            }
            let mut avg = record.average();
            avg.observe(value);
            record.all_sessions = Some(avg);
            record.samples += 1;
            record.mean_fps += (value - record.mean_fps) / record.samples as f64;
            record.latest_fps = Some(value);
        }
    }

    pub fn stop_clock(&self) {
        let mut records = self.history.0.lock().unwrap();
        let record = records.get_mut(&self.key).unwrap();
        if let Some(started) = record.started.take() {
            record.session_ms = started.elapsed().as_millis() as u64;
            record.total_ms = record.total_ms.saturating_add(record.session_ms);
        }
    }

    pub fn summary(&self) -> String {
        let records = self.history.0.lock().unwrap();
        let record = &records[&self.key];
        let fps = if record.samples == 0 && !record.session_draw_bins.is_empty() {
            "Window-title FPS readings".into()
        } else if record.samples == 0 {
            "FPS unavailable (no renderer readings)".into()
        } else {
            format!(
                "{:.1} FPS average across {} renderer readings",
                record.mean_fps, record.samples
            )
        };
        let mut base = FpsAverage::default();
        for (_, avg) in record.session_draw_bins.range((self.cutoff + 1)..) {
            base.merge(*avg);
        }
        let mut text = format!("Session playtime {} · {fps}", duration(record.session_ms));
        if base.samples > 0 {
            text.push_str(&format!(
                " · {:.1} base FPS above {} draws/frame ({} {} readings)",
                base.mean,
                self.cutoff,
                base.samples,
                if record.has_draw_log { "log" } else { "title" }
            ));
        }
        if let Some(w) = record.window {
            if let Some(displayed) = w.displayed {
                text.push_str(&format!(
                    " · last caption: {:.0} base, {displayed:.0} with frame generation",
                    w.base
                ));
            }
        }
        text
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop_clock();
    }
}

// Both plain and ANSI-colored tracing prefixes end in whitespace before the FPS value.
fn renderer_fps(line: &str) -> Option<f64> {
    let (prefix, rest) = line.split_once(" fps, ")?;
    let (_, tail) = prefix.rsplit_once("victory_gpu::host")?;
    // Accept only the host's unlabeled base-rate message, including tracing's
    // SGR-colored target separator. An overlay may also print a generated rate.
    let mut tail = tail;
    while let Some(code) = tail.strip_prefix("\x1b[") {
        tail = code.split_once('m')?.1;
    }
    tail = tail.strip_prefix(':')?;
    while let Some(code) = tail.strip_prefix("\x1b[") {
        tail = code.split_once('m')?.1;
    }
    let (ms, _) = rest.split_once(" ms/frame")?;
    let ms: f64 = ms.parse().ok()?;
    let fps: f64 = tail.trim().parse().ok()?;
    (ms.is_finite() && ms >= 0.0 && fps.is_finite() && fps >= 0.0).then_some(fps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn checkpoints_include_live_time_once_and_totals_survive_relaunch() {
        let history = History::default();
        let session = history.start("scarlett".into());
        history
            .0
            .lock()
            .unwrap()
            .get_mut("scarlett")
            .unwrap()
            .started = Some(Instant::now() - Duration::from_secs(90));
        session.observe("\x1b[2mvictory_gpu::host\x1b[0m\x1b[2m:\x1b[0m 12.4 fps, 80.5 ms/frame (42.2 preparing)");
        let live = history.profile("scarlett").unwrap();
        assert!(live.playing);
        assert_eq!(live.playtime, "1m");
        assert_eq!(live.latest_fps, Some(12.4));
        let checkpoint = serde_json::to_string(&history).unwrap();
        let restored: History = serde_json::from_str(&checkpoint).unwrap();
        assert!(!restored.profile("scarlett").unwrap().playing);
        assert!(restored.profile("unplayed").is_none());
        session.stop_clock();
        let ms = history.0.lock().unwrap()["scarlett"].total_ms;
        drop(session);
        assert_eq!(history.0.lock().unwrap()["scarlett"].total_ms, ms);
        let next = restored.start("scarlett".into());
        assert_eq!(restored.profile("scarlett").unwrap().latest_fps, None);
        drop(next);
        assert_eq!(restored.profile("scarlett").unwrap().playtime, "1m");
        assert_eq!(
            restored.profile("scarlett").unwrap().average_fps,
            Some(12.4)
        );
    }

    #[test]
    fn older_readings_and_new_sessions_are_sample_weighted_and_reset_independently() {
        let history: History = serde_json::from_str(r#"{"a":{"total_ms":120000,"session_ms":10000,"samples":3,"mean_fps":20.0,"latest_fps":22.0}}"#).unwrap();
        assert_eq!(history.averages()["a"], 20.0);
        let b = history.start("b".into());
        b.observe("victory_gpu::host: 50 fps, 20 ms/frame");
        let a = history.start("a".into());
        a.observe("victory_gpu::host: 60 fps, 16.7 ms/frame");
        assert_eq!(history.averages()["a"], 30.0);
        history.reset_fps("a");
        let reloaded: History =
            serde_json::from_str(&serde_json::to_string(&history).unwrap()).unwrap();
        assert!(!reloaded.averages().contains_key("a"));
        assert_eq!(reloaded.averages()["b"], 50.0);
        assert_eq!(reloaded.profile("a").unwrap().playtime, "2m");
        a.observe("victory_gpu::host: 40 fps, 25 ms/frame");
        assert_eq!(history.averages()["a"], 40.0);
        assert!(a
            .summary()
            .contains("50.0 FPS average across 2 renderer readings"));
        drop(a);
        drop(history.start("a".into()));
        assert_eq!(history.averages()["a"], 40.0);
    }

    #[test]
    fn exactly_sixty_counts_in_play_history_and_above_the_draw_cutoff() {
        let history: History = serde_json::from_str(r#"{"p":{"total_ms":1000,"session_ms":1000,"samples":2,"mean_fps":45.0,"latest_fps":60.0,"without_exact_60":{"samples":1,"mean":30.0}}}"#).unwrap();
        let session = history.start("p".into());
        session.observe("victory_gpu::host: 60 fps, 16.7 ms/frame, 181 draws/frame");
        session.observe("victory_gpu::host: 60 fps, 16.7 ms/frame, 12 draws/frame");
        session.observe("victory_gpu::host: 30 fps, 33.3 ms/frame, 181 draws/frame");
        assert_eq!(history.averages()["p"], 48.0);
        assert_eq!(history.draw_averages(|_| 180)["p"], 45.0);
    }

    #[test]
    fn only_finite_renderer_measurements_count() {
        assert_eq!(
            renderer_fps("victory_gpu::host: FG 120 fps, 8.3 ms/frame"),
            None
        );
        assert_eq!(renderer_fps("target 60 fps, 16.7 ms/frame"), None);
        assert_eq!(renderer_fps("victory_gpu::host: NaN fps, 0 ms/frame"), None);
        assert_eq!(
            renderer_fps("victory_gpu::host: 20 fps, unknown ms/frame"),
            None
        );
        assert_eq!(
            renderer_fps("victory_gpu::host: 0.0 fps, 0.0 ms/frame"),
            Some(0.0)
        );
    }

    #[test]
    fn draw_cutoff_is_strict_and_generated_frames_never_enter_history() {
        use crate::window_metrics::Reading;
        let history = History::default();
        let run = history.start("project".into());
        for (base, draws) in [(90., 85), (85., 100), (32., 101)] {
            run.observe_window(
                Some(Reading {
                    base,
                    displayed: Some(base * 3.),
                    draws,
                }),
                true,
            );
        }
        assert_eq!(history.draw_averages(|_| 100)["project"], 32.);
        run.observe("victory_gpu::host: 80.0 fps, 12.5 ms/frame, 100 draws/frame");
        run.observe("victory_gpu::host: 31.6 fps, 31.6 ms/frame, 101 draws/frame");
        assert_eq!(history.draw_averages(|_| 100)["project"], 31.6);
        drop(run);
        let run = history.start("project".into());
        run.observe_window(
            Some(Reading {
                base: 40.,
                displayed: Some(120.),
                draws: 210,
            }),
            true,
        );
        let saved: History =
            serde_json::from_str(&serde_json::to_string(&history).unwrap()).unwrap();
        assert_eq!(saved.draw_averages(|_| 100)["project"], 35.8);
        drop(run);
        assert_eq!(history.draw_averages(|_| 100)["project"], 35.8);
        history.reset_fps("project");
        assert!(history.draw_averages(|_| 100).is_empty());
    }

    #[test]
    fn gameplay_windows_exclude_menu_time_and_survive_restart() {
        let history = History::default();
        let session = history.start("p".into());
        let sample = |fps| session.observe(&format!("victory_gpu::host: {fps} fps, 20 ms/frame"));
        sample(190);
        history.set_capture("p", true);
        sample(110);
        history.0.lock().unwrap().get_mut("p").unwrap().capture =
            Some(Instant::now() - Duration::from_secs(1));
        sample(28);
        sample(60);
        history.0.lock().unwrap().get_mut("p").unwrap().capture =
            Some(Instant::now() - Duration::from_secs(31));
        sample(160);
        drop(session);
        let restored: History =
            serde_json::from_str(&serde_json::to_string(&history).unwrap()).unwrap();
        assert_eq!(restored.gameplay_averages()["p"], 44.0);
        assert!(restored.averages()["p"] > 100.0);
        restored.reset_fps("p");
        assert!(restored.gameplay_averages().is_empty());
    }
}
