//! Per-project input diagnostics and optional one-session HUD sampling.
use crate::{window_metrics::Worker, App, Job, JobHandle};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod hud;
mod vehicle;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Options {
    pub camera: bool,
    pub seat: bool,
    pub seat_override: Option<bool>,
    #[serde(skip)]
    pub capture_hud: bool,
    pub camera_actions: bool,
    pub direct_view: bool,
    #[serde(skip)]
    pub mouse_only_startup: bool,
}

impl Options {
    pub(crate) fn for_play(&mut self) -> Self {
        let mut selected = *self;
        if selected.mouse_only_startup {
            selected.camera = true;
            selected.camera_actions = true;
            selected.direct_view = true;
        }
        self.capture_hud = false;
        self.mouse_only_startup = false;
        selected
    }
}

const SEATS: [&str; 4] = ["On foot", "Driver", "Passenger", "Failed entry"];
const CAMERA: [&str; 2] = ["Camera moved", "No camera movement"];
const MAX_SAMPLES: usize = 24;

#[test]
fn mouse_only_startup_applies_to_one_launch() {
    let mut pending = Options { mouse_only_startup: true, ..Default::default() };
    let restored: Options = serde_json::from_value(serde_json::to_value(pending).unwrap()).unwrap();
    assert_eq!(restored, Options::default());
    let trial = pending.for_play();
    assert!(trial.mouse_only_startup && trial.camera && trial.camera_actions && trial.direct_view);
    assert_eq!(pending.for_play(), Options::default());
}

#[derive(Default)]
pub(crate) struct Session {
    pub options: Options,
    started: Option<Instant>,
    sample_dir: Option<PathBuf>,
    vehicle_status: Option<String>,
    pub(crate) seat_indicator: Option<crate::controller::Scheme>,
    events_ready: bool,
    event_lines: usize,
    seat_marks: usize,
}

impl Session {
    fn active(&self) -> (bool, bool) {
        (
            self.started.is_some() && self.options.camera,
            self.started.is_some() && self.options.seat,
        )
    }
}

impl App {
    pub(crate) fn input_test_options(&self, repo: &str) -> Options {
        self.saved.project_launch.get(&crate::project_key(repo))
            .map(|profile| profile.input_options).unwrap_or_default()
    }

    pub(crate) fn input_test_active(&self, repo: &str) -> (bool, bool) {
        self.project_jobs
            .get(repo)
            .map(|handle| handle.lock().unwrap().input_trial.active())
            .unwrap_or_default()
    }

    pub(crate) fn vehicle_test_status(&self, repo: &str) -> Option<String> {
        let job = self.project_jobs.get(repo)?.lock().unwrap();
        let trial = &job.input_trial;
        let mut status = trial.vehicle_status.clone()?;
        if trial.events_ready {
            status.push_str(" · Platform event recorder connected");
        }
        Some(status)
    }

    pub(crate) fn mark_input_test(&mut self, repo: &str, label: &str) {
        if let Some(handle) = self.project_jobs.get(repo) {
            mark(&mut handle.lock().unwrap(), label, "launcher");
        }
    }

    pub(crate) fn input_test_sample_dir(&self, repo: &str) -> Option<PathBuf> {
        self.project_jobs
            .get(repo)?
            .lock()
            .unwrap()
            .input_trial
            .sample_dir
            .clone()
    }
}

fn mark(job: &mut Job, label: &str, source: &str) -> bool {
    let session = &job.input_trial;
    let Some(started) = session.started else {
        return false;
    };
    if !(session.options.seat && SEATS.contains(&label)
        || session.options.camera && CAMERA.contains(&label))
    {
        return false;
    }
    let elapsed = started.elapsed().as_secs_f32();
    if SEATS.contains(&label) {
        job.input_trial.seat_marks += 1;
    }
    job.log.push(format!(
        "Input test +{:.2}s: player marked {label} ({source})",
        elapsed
    ));
    true
}

pub(crate) struct Running {
    job: JobHandle,
    worker: Option<Worker>,
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.worker.take());
        let mut job = self.job.lock().unwrap();
        let trial = &job.input_trial;
        if trial.options.seat {
            let recorder = if trial.events_ready { "connected" } else { "no connection recorded" };
            let summary = format!("Vehicle test: event recorder {recorder}, {} event observations, {} player marks.", trial.event_lines, trial.seat_marks);
            job.log.report(summary);
        }
        job.input_trial.started = None;
        job.input_trial.seat_indicator = None;
    }
}

pub(crate) struct VehicleTrial(vehicle::Channel);

pub(crate) fn timestamp_vehicle_event(trial: &mut Session, line: &str) -> Option<String> {
    if !trial.options.seat || !line.starts_with("PalmVI vehicle event") {
        return None;
    }
    let elapsed = trial.started?.elapsed().as_secs_f32();
    if line.starts_with("PalmVI vehicle events: observer ready") {
        trial.events_ready = true;
    } else if line.starts_with("PalmVI vehicle events +") {
        trial.event_lines += 1;
    }
    Some(format!("Vehicle observation +{elapsed:.2}s: {line}"))
}

pub(crate) fn prepare_vehicle(job: &JobHandle, cmd: &mut std::process::Command) -> Option<VehicleTrial> {
    cmd.env_remove(vehicle::ENV);
    cmd.env_remove(crate::controller::offline_runtime::seat_variable());
    cmd.env_remove("PALMVI_VEHICLE_EVENTS_V1");
    let mut state = job.lock().unwrap();
    if !state.input_trial.options.seat {
        return None;
    }
    if !state.input_trial.options.camera_actions {
        drop(state);
        let setup = crate::controller::configure_seat_host(cmd);
        state = job.lock().unwrap();
        if let Err(error) = setup {
            let message = format!("Vehicle detection unavailable: {error}");
            state.log.report(message.clone());
            state.input_trial.vehicle_status = Some(message);
            return None;
        }
    }
    cmd.env("PALMVI_VEHICLE_EVENTS_V1", "1");
    match vehicle::Channel::create() {
        Ok(channel) => {
            if cmd.get_envs().any(|(key, value)| key == "PALMVI_SEAT_PLUGIN_V2" && value == Some(std::ffi::OsStr::new("1"))) {
                channel.configure_as(cmd, &crate::controller::offline_runtime::seat_variable());
            } else {
                channel.configure(cmd);
            }
            Some(VehicleTrial(channel))
        }
        Err(err) => {
            let message = format!("Vehicle detection unavailable: {err}");
            state.log.report(message.clone());
            state.input_trial.vehicle_status = Some(message);
            None
        }
    }
}

pub(crate) fn begin(job: &JobHandle, pid: u32, vehicle: Option<VehicleTrial>) -> Option<Running> {
    let mut state = job.lock().unwrap();
    let options = state.input_trial.options;
    if !options.camera && !options.seat {
        return None;
    }
    state.input_trial.started = Some(Instant::now());
    state.input_trial.seat_indicator = None;
    drop(state);
    let worker = options.seat.then(|| seat_worker(job.clone(), pid, vehicle, options.capture_hud));
    Some(Running {
        job: job.clone(),
        worker,
    })
}

fn seat_worker(job: JobHandle, pid: u32, vehicle: Option<VehicleTrial>, capture_hud: bool) -> Worker {
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::GetAsyncKeyState,
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    };
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let folder: PathBuf = crate::default_workspace()
        .join("input-tests")
        .join(format!("seat-{stamp}-{pid}"));
    if capture_hud {
        job.lock().unwrap().log.report(format!("HUD reference capture enabled. Up to {MAX_SAMPLES} local PNGs in {}.", folder.display()));
    }
    Worker::spawn(move |stop| {
        let down = |key| unsafe { GetAsyncKeyState(key) < 0 };
        let mut family = crate::window_metrics::process_tree(pid);
        let mut refresh = Instant::now();
        let mut held = true;
        let mut samples = 0;
        let mut last_read = None;
        let mut last_poll = None;
        while stop.recv_timeout(Duration::from_millis(25))
            == Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        {
            if let Some(VehicleTrial(channel)) = &vehicle {
                if last_poll.is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(150)) {
                    last_poll = Some(Instant::now());
                    let reading = channel.read();
                    if last_read != Some(reading) {
                        let mut state = job.lock().unwrap();
                        let elapsed = state.input_trial.started.map(|t| t.elapsed().as_secs_f32()).unwrap_or_default();
                        state.input_trial.seat_indicator = reading.indicator(state.input_trial.seat_indicator);
                        state.input_trial.vehicle_status = Some(reading.to_string());
                        state.log.push(format!("Vehicle detection +{elapsed:.2}s: {reading}"));
                        last_read = Some(reading);
                    }
                }
            }
            let window = unsafe { GetForegroundWindow() };
            let mut owner = 0;
            unsafe {
                GetWindowThreadProcessId(window, &mut owner);
            }
            if !family.contains(&owner) && refresh.elapsed() >= Duration::from_secs(1) {
                family = crate::window_metrics::process_tree(pid);
                refresh = Instant::now();
            }
            if window.is_null() || !family.contains(&owner) {
                held = true;
                continue;
            }
            let key = if down(0x11) && down(0x12) {
                (0..4).find(|i| down(0x31 + *i))
            } else {
                None
            };
            let pressed = key.is_some() && !held;
            held = key.is_some();
            if !pressed {
                continue;
            }
            let label = SEATS[key.unwrap() as usize];
            if !mark(&mut job.lock().unwrap(), label, "game shortcut") || !capture_hud || samples >= MAX_SAMPLES {
                continue;
            }
            let name = format!(
                "{:02}-{}.png",
                samples + 1,
                label.to_ascii_lowercase().replace(' ', "-")
            );
            let path = folder.join(name);
            let result = hud::corners(window).and_then(|image| {
                std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                image.save(&path).map_err(|e| e.to_string())
            });
            let message = match result {
                Ok(()) => {
                    samples += 1;
                    if samples == 1 {
                        job.lock().unwrap().input_trial.sample_dir = Some(folder.clone());
                    }
                    format!(
                        "Input test HUD sample {samples}/{MAX_SAMPLES}: {}",
                        path.display()
                    )
                }
                Err(error) => format!("Input test HUD sample unavailable: {error}"),
            };
            job.lock().unwrap().log.push(message);
        }
    })
}

#[test]
fn only_active_trials_accept_relevant_player_labels() {
    let mut job = Job::default();
    job.input_trial.options.seat = true;
    assert!(!mark(&mut job, "Driver", "launcher"));
    job.input_trial.started = Some(Instant::now());
    assert!(mark(&mut job, "Passenger", "launcher"));
    assert!(!mark(&mut job, "Camera moved", "launcher"));
    assert!(!mark(&mut job, "Unrecognized label", "launcher"));
    assert!(job.log.preview().contains("player marked Passenger"));
}

#[test]
fn stock_events_and_player_marks_share_a_clock_and_keep_separate_counts() {
    let mut job = Job::default();
    job.input_trial.options.seat = true;
    assert!(!job.input_trial.options.capture_hud);
    assert!(timestamp_vehicle_event(&mut job.input_trial, "PalmVI vehicle events: observer ready").is_none());
    job.input_trial.started = Some(Instant::now());
    assert!(timestamp_vehicle_event(&mut job.input_trial, "PalmVI vehicle events: observer ready").is_some());
    let line = timestamp_vehicle_event(&mut job.input_trial, "PalmVI vehicle events +0.05s (pid 42): event #1").unwrap();
    assert!(line.starts_with("Vehicle observation +"));
    assert!(mark(&mut job, "Failed entry", "game shortcut"));
    assert!(job.input_trial.events_ready);
    assert_eq!((job.input_trial.event_lines, job.input_trial.seat_marks), (1, 1));
    assert!(job.input_trial.vehicle_status.is_none());
}
