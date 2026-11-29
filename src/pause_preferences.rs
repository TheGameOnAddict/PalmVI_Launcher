//! Title pause-menu preferences. The runtime reads the highest committed vN of
//! this container. Story progress and the launcher's F1 preferences live elsewhere.
mod mouse_defaults;
use mouse_defaults::Tuning;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const CONTAINER: &str = "7952987A/saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SettingsProfileSettings~0b4e25fca06268d0";
const LIMIT: usize = 2 << 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum Slot {
    Controller,
    MouseKeyboard,
}

impl Slot {
    fn last_tuning(self, project: &Path) -> PathBuf {
        self.path(project).with_extension("last-tuning.json")
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Controller => "Controller",
            Self::MouseKeyboard => "Mouse & keyboard",
        }
    }

    fn path(self, project: &Path) -> PathBuf {
        project.join("pause-menu-presets").join(match self {
            Self::Controller => "controller.json",
            Self::MouseKeyboard => "mouse-keyboard.json",
        })
    }
}

// Only the named title settings container's two blobs may be copied. Their
// opaque contents and companion metadata must survive byte for byte.
#[derive(Serialize, Deserialize, PartialEq)]
struct Snapshot {
    manifest: Vec<u8>,
    blobs: [Vec<u8>; 2],
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

fn read_file(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.file_type().is_file() || crate::storage::linked(&meta) || meta.len() > limit as u64 {
        return Err(invalid("Unexpected settings file type or size."));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid("Settings file exceeds its size limit."));
    }
    Ok(bytes)
}

impl Snapshot {
    fn validate(&self) -> io::Result<()> {
        if self.manifest.len() > 4096 {
            return Err(invalid("The settings manifest is too large."));
        }
        let mut rest = self.manifest.as_slice();
        let mut names = Vec::new();
        while !rest.is_empty() {
            let Some((len, tail)) = rest.split_first_chunk::<4>() else {
                break;
            };
            let Some((name, tail)) = tail.split_at_checked(u32::from_le_bytes(*len) as usize)
            else {
                break;
            };
            names.push(name);
            rest = tail;
        }
        let ok = rest.is_empty()
            && names.len() == 4
            && names[0] == b"SettingsProfileSettings"
            && names[2..].contains(&b"Save Game Data".as_slice())
            && names[2..].contains(&b"Save Game Header".as_slice())
            && self.blobs.iter().all(|b| !b.is_empty() && b.len() <= LIMIT)
            && self.blobs[usize::from(names[2] != b"Save Game Data")].starts_with(b"ASAV");
        if !ok {
            return Err(invalid(
                "The title settings format is unrecognized or incomplete.",
            ));
        }
        Ok(())
    }

    fn from_version(path: &Path) -> io::Result<Self> {
        crate::storage::check_folder(path)?;
        let snapshot = Self {
            manifest: read_file(&path.join("manifest"), 4096)?,
            blobs: [
                read_file(&path.join("0"), LIMIT)?,
                read_file(&path.join("1"), LIMIT)?,
            ],
        };
        snapshot.validate()?;
        Ok(snapshot)
    }
}

fn checked_path(root: &Path, path: &Path) -> io::Result<()> {
    let rel = path
        .strip_prefix(root)
        .map_err(|_| invalid("Settings are outside the project."))?;
    let mut part = root.to_owned();
    crate::storage::check_folder(&part)?;
    for c in rel.components() {
        if !matches!(c, std::path::Component::Normal(_)) {
            return Err(invalid("Invalid settings folder."));
        }
        part.push(c);
        crate::storage::check_folder(&part)?;
    }
    Ok(())
}

fn newest(container: &Path) -> io::Result<Option<u64>> {
    let dirs = match fs::read_dir(container) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    let mut highest = None;
    for dir in dirs {
        let name = dir?.file_name();
        if let Some(n) = name
            .to_str()
            .and_then(|s| s.strip_prefix('v'))
            .and_then(|v| v.parse::<u64>().ok())
        {
            if n > 0 && name == std::ffi::OsStr::new(&format!("v{n}")) {
                highest = highest.max(Some(n));
            }
        }
    }
    Ok(highest)
}

#[cfg(test)]
fn current(project: &Path) -> io::Result<PathBuf> {
    let container = crate::saves::active_data(project)?.join(CONTAINER);
    checked_path(project, &container)?;
    let n = newest(&container)?
        .ok_or_else(|| invalid("Save your pause-menu settings in the game first."))?;
    Ok(container.join(format!("v{n}")))
}

pub fn can_promote(project: &Path, slot: Slot) -> bool {
    available(project, slot) || slot.last_tuning(project).is_file()
}

pub fn available(project: &Path, slot: Slot) -> bool {
    slot.path(project).is_file()
}

#[cfg(test)]
fn capture(project: &Path, slot: Slot) -> io::Result<()> {
    let snapshot = Snapshot::from_version(&current(project)?)?;
    save_snapshot(project, &slot.path(project), &snapshot)
}

fn save_snapshot(root: &Path, path: &Path, snapshot: &impl Serialize) -> io::Result<()> {
    let parent = path.parent().unwrap();
    checked_path(root, parent)?;
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(staged.as_file_mut(), snapshot)?;
    staged.persist(path)?;
    Ok(())
}

fn read_snapshot(root: &Path, preset: &Path) -> io::Result<Option<Snapshot>> {
    let snapshot: Option<Snapshot> = read_preset(root, preset)?;
    if let Some(s) = &snapshot {
        s.validate()?;
    }
    Ok(snapshot)
}

fn read_preset<T: serde::de::DeserializeOwned>(
    root: &Path,
    preset: &Path,
) -> io::Result<Option<T>> {
    checked_path(root, preset.parent().unwrap())?;
    let bytes = match read_file(preset, 9 * LIMIT) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    Ok(Some(serde_json::from_slice(&bytes)?))
}

#[cfg(test)]
fn apply(project: &Path, data: &Path, slot: Slot) -> io::Result<()> {
    let snapshot =
        read_snapshot(project, &slot.path(project))?.ok_or_else(|| invalid("Missing preset."))?;
    write_version(project, data, &snapshot)
}

fn write_version(project: &Path, data: &Path, snapshot: &Snapshot) -> io::Result<()> {
    let container = data.join(CONTAINER);
    checked_path(project, &container)?;
    let last = newest(&container)?;
    if let Some(n) = last {
        if Snapshot::from_version(&container.join(format!("v{n}")))?.same_preferences(snapshot) {
            return Ok(());
        }
    }
    let next = last
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| invalid("Settings version overflow."))?;
    fs::create_dir_all(&container)?;
    let staging = tempfile::Builder::new()
        .prefix("palmvi-")
        .suffix(".new")
        .tempdir_in(&container)?;
    for (index, blob) in snapshot.blobs.iter().enumerate() {
        fs::write(staging.path().join(index.to_string()), blob)?;
    }
    fs::write(staging.path().join("manifest"), &snapshot.manifest)?;
    fs::rename(staging.path(), container.join(format!("v{next}")))?;
    Ok(())
}

impl Snapshot {
    // The title can re-save an unchanged preference document with a different
    // timestamp and checksum. Such a write must keep following global defaults.
    fn title_payload(&self) -> Option<&[u8]> {
        let blob = self.blobs.iter().find(|b| b.starts_with(b"ASAV"))?;
        if blob.get(4..8)? != 2u32.to_le_bytes() {
            return None;
        }
        let start = u32::from_le_bytes(blob.get(20..24)?.try_into().ok()?) as usize;
        let length = u32::from_le_bytes(blob.get(28..32)?.try_into().ok()?) as usize;
        if start != 368 || length != blob.len() {
            return None;
        }
        blob.get(start..).filter(|doc| doc.starts_with(b"{"))
    }

    fn same_preferences(&self, other: &Snapshot) -> bool {
        match (self.title_payload(), other.title_payload()) {
            (Some(a), Some(b)) => a == b,
            _ => self == other,
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Preset {
    Tuning(Tuning),
    Local(Snapshot),
}

fn preset_for(workspace: &Path, project: &Path, slot: Slot) -> io::Result<Option<Preset>> {
    if let Some(local) = read_snapshot(project, &slot.path(project))? {
        return Ok(Some(Preset::Local(local)));
    }
    match read_preset(workspace, &slot.path(workspace))? {
        Some(Preset::Local(legacy)) => {
            legacy.validate()?;
            Ok(Some(
                Tuning::capture(&legacy)
                    .map(Preset::Tuning)
                    .unwrap_or(Preset::Local(legacy)),
            ))
        }
        Some(preset) => Ok(Some(preset)),
        None => Ok((slot == Slot::MouseKeyboard).then(|| Preset::Tuning(Tuning::mouse_default()))),
    }
}

pub fn global_custom(workspace: &Path, slot: Slot) -> bool {
    available(workspace, slot)
}

pub fn global_available(workspace: &Path, slot: Slot) -> bool {
    global_custom(workspace, slot)
}

pub fn promote(workspace: &Path, project: &Path, slot: Slot) -> io::Result<()> {
    let tuning = match read_snapshot(project, &slot.path(project))? {
        Some(preset) => Tuning::capture(&preset),
        None => read_preset(project, &slot.last_tuning(project))?,
    }.ok_or_else(|| invalid("Play with this input method and save settings in a compatible game first."))?;
    save_snapshot(workspace, &slot.path(workspace), &tuning)
}

pub fn reset(project: &Path, slot: Slot) -> io::Result<()> {
    let path = slot.path(project);
    checked_path(project, path.parent().unwrap())?;
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

pub fn global_reset(workspace: &Path, slot: Slot) -> io::Result<()> {
    reset(workspace, slot)
}

// On a fresh profile the game may never have had a chance to write its
// controller defaults before receiving a mouse preset. Give it that first
// run when switching back. Park only the SettingsProfileSettings container.
struct Parked {
    directory: tempfile::TempDir,
    container: PathBuf,
    mode_path: PathBuf,
    previous_mode: Option<Vec<u8>>,
}

impl Parked {
    fn new(data: &Path, container: &Path) -> io::Result<Self> {
        let mode_path = data.join("palmvi-input-mode");
        let previous_mode = match read_file(&mode_path, 16) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            value => Some(value?),
        };
        let directory = tempfile::Builder::new()
            .prefix("palmvi-previous-input-")
            .tempdir_in(data)?;
        fs::rename(container, directory.path().join("previous"))?;
        Ok(Self {
            directory,
            container: container.into(),
            mode_path,
            previous_mode,
        })
    }
}

impl Drop for Parked {
    fn drop(&mut self) {
        if newest(&self.container)
            .ok()
            .flatten()
            .and_then(|n| Snapshot::from_version(&self.container.join(format!("v{n}"))).ok())
            .is_some()
        {
            return;
        }
        let previous = self.directory.path().join("previous");
        if self.container.try_exists().is_ok_and(|v| !v)
            && fs::rename(previous, &self.container).is_ok()
        {
            match &self.previous_mode {
                Some(previous) => {
                    let _ = fs::write(&self.mode_path, previous);
                }
                None => {
                    let _ = fs::remove_file(&self.mode_path);
                }
            }
            return;
        }
        // A partial game write or an interrupted restore must keep the intact backup.
        self.directory.disable_cleanup(true);
    }
}

pub struct Session {
    project: PathBuf,
    container: PathBuf,
    slot: Slot,
    before: Option<Snapshot>,
    seed_after_first_save: Option<Tuning>,
    _parked: Option<Parked>,
}

impl Session {
    pub fn prepare_copy(data: &Path, slot: Slot) -> io::Result<Self> {
        let container = data.join(CONTAINER);
        checked_path(data, &container)?;
        let before = if let Some(preset) = read_snapshot(data, &slot.path(data))? {
            write_version(data, data, &preset)?;
            Some(preset)
        } else {
            newest(&container)?
                .map(|n| Snapshot::from_version(&container.join(format!("v{n}"))))
                .transpose()?
        };
        Ok(Self {
            project: data.into(),
            container,
            slot,
            before,
            seed_after_first_save: None,
            _parked: None,
        })
    }

    pub fn prepare(workspace: &Path, project: &Path, data: &Path, slot: Slot) -> io::Result<Self> {
        let container = data.join(CONTAINER);
        checked_path(project, &container)?;
        let current = newest(&container)?
            .map(|n| Snapshot::from_version(&container.join(format!("v{n}"))))
            .transpose()?;
        let preset = preset_for(workspace, project, slot)?;
        let last_mode = read_file(&data.join("palmvi-input-mode"), 16).ok();
        let was_mouse = match last_mode.as_deref() {
            Some(mode) => mode == b"mouse",
            None => current.as_ref().is_some_and(|active| {
                read_snapshot(project, &Slot::MouseKeyboard.path(project))
                    .ok()
                    .flatten()
                    .is_some_and(|p| p.same_preferences(active))
            }),
        };
        let initial = project.join("pause-menu-presets/initial-controller.json");
        let mut parked = None;
        // Keep native preferences found on this project's first managed launch
        // separate from deliberate overrides so future global choices still win.
        if !was_mouse
            && last_mode.is_none()
            && !initial.try_exists()?
            && !available(project, Slot::Controller)
        {
            if let Some(previous) = &current {
                save_snapshot(project, &initial, previous)?;
            }
        }
        let (target, deferred) = match preset {
            Some(Preset::Local(p)) => (Some(p), None),
            Some(Preset::Tuning(tuning)) => {
                let target = if (slot == Slot::Controller && was_mouse) || current.is_none() {
                    let initial = read_snapshot(project, &initial)?;
                    initial.and_then(|p| tuning.apply(&p, false).or(Some(p)))
                } else {
                    current.as_ref().and_then(|p| tuning.apply(p, false))
                };
                (target, Some(tuning))
            }
            None => (read_snapshot(project, &initial)?, None),
        };
        let before = if let Some(target) = target {
            write_version(project, data, &target)?;
            Some(target)
        } else if slot == Slot::Controller
            && (was_mouse || last_mode.is_some())
            && current.is_some()
        {
            parked = Some(Parked::new(data, &container)?);
            None
        } else {
            current
        };
        let seed_after_first_save = deferred.filter(|_| before.is_none());
        fs::create_dir_all(data)?;
        let mut mode = tempfile::NamedTempFile::new_in(data)?;
        std::io::Write::write_all(
            &mut mode,
            if slot == Slot::Controller {
                b"pad"
            } else {
                b"mouse"
            },
        )?;
        mode.persist(data.join("palmvi-input-mode"))?;
        Ok(Self {
            project: project.into(),
            container,
            slot,
            before,
            seed_after_first_save,
            _parked: parked,
        })
    }

    /// Call after the game process exits. The container validated here is the
    /// exact launched save, even if another save has since become active.
    pub fn finish(self) -> io::Result<bool> {
        checked_path(&self.project, &self.container)?;
        let Some(n) = newest(&self.container)? else {
            return Ok(false);
        };
        let after = Snapshot::from_version(&self.container.join(format!("v{n}")))?;
        if self
            .before
            .as_ref()
            .is_some_and(|v| v.same_preferences(&after))
        {
            if let Some(tuning) = Tuning::capture(&after) {
                save_snapshot(&self.project, &self.slot.last_tuning(&self.project), &tuning)?;
            }
            return Ok(false);
        }
        let after = self
            .seed_after_first_save
            .and_then(|t| t.apply(&after, true))
            .unwrap_or(after);
        save_snapshot(&self.project, &self.slot.path(&self.project), &after)?;
        Ok(true)
    }
}

pub fn copy_presets(selected: &Path, project: &Path, destination: &Path) -> io::Result<()> {
    for slot in [Slot::Controller, Slot::MouseKeyboard] {
        let local = read_snapshot(selected, &slot.path(selected))?;
        let preset = match local {
            Some(local) => Some(local),
            None if selected != project => read_snapshot(project, &slot.path(project))?,
            None => None,
        };
        if let Some(preset) = preset {
            save_snapshot(destination, &slot.path(destination), &preset)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saves::{self, LaunchSave};

    #[test]
    #[ignore = "set PALMVI_SETTINGS_SAMPLE to a real vN settings folder to check its format"]
    fn real_settings_capture_round_trips_in_a_temporary_project() -> io::Result<()> {
        let sample =
            PathBuf::from(std::env::var_os("PALMVI_SETTINGS_SAMPLE").expect("sample folder"));
        let tmp = tempfile::tempdir()?;
        let project = tmp.path();
        let local = project.join(CONTAINER).join("v1");
        fs::create_dir_all(&local)?;
        for file in ["manifest", "0", "1"] {
            fs::copy(sample.join(file), local.join(file))?;
        }
        capture(project, Slot::Controller)?;
        let fresh = saves::prepare_with(project, &LaunchSave::Fresh, |data| {
            apply(project, data, Slot::Controller)
        })?;
        for file in ["manifest", "0", "1"] {
            assert_eq!(
                fs::read(sample.join(file))?,
                fs::read(fresh.join(CONTAINER).join("v1").join(file))?
            );
        }
        Ok(())
    }

    fn seed(data: &Path, value: &[u8]) -> io::Result<()> {
        let path = data.join(CONTAINER).join("v7");
        fs::create_dir_all(&path)?;
        let mut manifest = Vec::new();
        for name in [
            "SettingsProfileSettings",
            "Profile settings",
            "Save Game Data",
            "Save Game Header",
        ] {
            manifest.extend_from_slice(&(name.len() as u32).to_le_bytes());
            manifest.extend_from_slice(name.as_bytes());
        }
        fs::write(path.join("manifest"), manifest)?;
        fs::write(path.join("0"), [b"ASAV".as_slice(), value].concat())?;
        fs::write(path.join("1"), b"profile header")?;
        Ok(())
    }

    #[test]
    fn settings_follow_selected_save_without_copying_story_slots() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let project = tmp.path();
        let story = project
            .join(CONTAINER)
            .with_file_name("Player~333dc56ddffd8ea0")
            .join("v1/0");
        fs::create_dir_all(story.parent().unwrap())?;
        fs::write(&story, b"progress")?;
        seed(project, b"pad")?;
        capture(project, Slot::Controller)?;
        seed(project, b"mouse")?;
        capture(project, Slot::MouseKeyboard)?;
        apply(project, project, Slot::Controller)?;
        apply(project, project, Slot::Controller)?;
        assert_eq!(newest(&project.join(CONTAINER))?, Some(8));
        assert_eq!(fs::read(current(project)?.join("0"))?, b"ASAVpad");
        assert_eq!(fs::read(&story)?, b"progress");
        let fresh = saves::prepare_with(project, &LaunchSave::Fresh, |data| {
            apply(project, data, Slot::MouseKeyboard)
        })?;
        assert_eq!(fs::read(current(project)?.join("0"))?, b"ASAVmouse");
        assert!(!fresh.join(story.strip_prefix(project).unwrap()).exists());
        let source = project.join("7952987A/saves");
        let copied = saves::prepare_with(project, &LaunchSave::Copy(source), |data| {
            apply(project, data, Slot::MouseKeyboard)
        })?;
        assert_eq!(
            fs::read(copied.join(story.strip_prefix(project).unwrap()))?,
            b"progress"
        );
        assert_eq!(fs::read(current(project)?.join("0"))?, b"ASAVmouse");
        assert_eq!(fs::read(project.join(CONTAINER).join("v8/0"))?, b"ASAVpad");
        fs::write(Slot::MouseKeyboard.path(project), b"{}")?;
        assert!(
            saves::prepare_with(project, &LaunchSave::Fresh, |p| apply(
                project,
                p,
                Slot::MouseKeyboard
            ))
            .is_err()
        );
        assert_eq!(saves::active_data(project)?, copied);
        Ok(())
    }

    #[test]
    fn capture_rejects_an_incomplete_settings_container_without_overwriting_a_preset()
    -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let project = tmp.path();
        seed(project, b"valid")?;
        capture(project, Slot::MouseKeyboard)?;
        let preset = Slot::MouseKeyboard.path(project);
        let original = fs::read(&preset)?;
        fs::remove_file(current(project)?.join("1"))?;
        assert!(capture(project, Slot::MouseKeyboard).is_err());
        assert_eq!(fs::read(&preset)?, original);
        Ok(())
    }

    #[test]
    fn global_preferences_seed_projects_and_edits_stay_with_the_launched_mode() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let workspace = tmp.path();
        let project = workspace.join("data/a");
        let other = workspace.join("data/b");
        seed(&project, b"current controller")?;
        let mouse = Slot::MouseKeyboard;
        let controller = Slot::Controller;
        assert!(!global_available(workspace, mouse));
        save_snapshot(
            workspace,
            &mouse.path(workspace),
            &fixture(workspace, b"local mouse")?,
        )?;
        let unchanged = Session::prepare(workspace, &project, &project, mouse)?;
        assert!(!unchanged.finish()?);
        assert!(!available(&project, mouse));
        assert!(global_available(workspace, mouse));
        // The game writes a newer complete version into the launched data.
        let run = Session::prepare(workspace, &project, &project, mouse)?;
        write_version(&project, &project, &fixture(workspace, b"quicker camera")?)?;
        assert!(run.finish()?);
        assert!(available(&project, mouse));
        assert!(!available(&project, controller));
        let run = Session::prepare(workspace, &project, &project, controller)?;
        assert_eq!(
            fs::read(current(&project)?.join("0"))?,
            b"ASAVcurrent controller"
        );
        write_version(&project, &project, &fixture(workspace, b"controller aim")?)?;
        assert!(run.finish()?);
        let _ = Session::prepare(workspace, &project, &project, mouse)?;
        assert_eq!(
            fs::read(current(&project)?.join("0"))?,
            b"ASAVquicker camera"
        );
        // Legacy full-document defaults remain readable for older input layouts.
        assert!(promote(workspace, &project, mouse).is_err());
        save_snapshot(
            workspace,
            &mouse.path(workspace),
            &fixture(workspace, b"quicker camera")?,
        )?;
        assert!(global_custom(workspace, mouse));
        let run = Session::prepare(workspace, &other, &other, mouse)?;
        assert_eq!(fs::read(current(&other)?.join("0"))?, b"ASAVquicker camera");
        assert!(!run.finish()?);
        reset(&project, controller)?;
        assert!(!available(&project, controller));
        let _ = Session::prepare(workspace, &project, &project, controller)?;
        assert_eq!(
            fs::read(current(&project)?.join("0"))?,
            b"ASAVcurrent controller"
        );
        global_reset(workspace, mouse)?;
        let run = Session::prepare(workspace, &other, &other, mouse)?;
        assert!(!run.finish()?);
        assert_eq!(fs::read(current(&other)?.join("0"))?, b"ASAVquicker camera");
        Ok(())
    }

    fn fixture(workspace: &Path, settings: &[u8]) -> io::Result<Snapshot> {
        let source = workspace.join("fixture");
        seed(&source, settings)?;
        Snapshot::from_version(&source.join(CONTAINER).join("v7"))
    }

    #[test]
    fn borrowed_pause_preferences_save_only_to_the_save_copy() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("source");
        let target = root.path().join("target");
        let copy = target.join("profiles/1");
        let slot = Slot::MouseKeyboard;
        save_snapshot(&source, &slot.path(&source), &fixture(root.path(), b"source controls")?)?;
        let pad = Slot::Controller;
        save_snapshot(&source, &pad.path(&source), &fixture(root.path(), b"source pad")?)?;
        fs::create_dir_all(&copy)?;
        copy_presets(&source, &source, &copy)?;
        let _ = Session::prepare_copy(&copy, pad)?;
        assert_eq!(fs::read(current(&copy)?.join("0"))?, b"ASAVsource pad");
        let session = Session::prepare_copy(&copy, slot)?;
        assert_eq!(fs::read(current(&copy)?.join("0"))?, b"ASAVsource controls");
        fs::write(current(&copy)?.join("0"), b"ASAVedited controls")?;
        assert!(session.finish()?);
        assert!(available(&copy, slot));
        assert!(!available(&target, slot));
        let _ = Session::prepare_copy(&copy, slot)?;
        assert_eq!(fs::read(current(&copy)?.join("0"))?, b"ASAVedited controls");
        assert_eq!(read_snapshot(&source, &slot.path(&source))?.unwrap().blobs[0], b"ASAVsource controls");
        Ok(())
    }

    #[test]
    fn fresh_controller_session_starts_clean_and_cancel_keeps_mouse_settings() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let ws = tmp.path();
        let p = ws.join("data/fresh");
        let mouse = Slot::MouseKeyboard;
        let pad = Slot::Controller;
        save_snapshot(ws, &mouse.path(ws), &fixture(ws, b"local mouse")?)?;
        assert!(!Session::prepare(ws, &p, &p, mouse)?.finish()?);
        let first_pad = Session::prepare(ws, &p, &p, pad)?;
        assert!(newest(&p.join(CONTAINER))?.is_none());
        drop(first_pad);
        assert!(current(&p)?.is_dir());
        assert!(!available(&p, pad));
        let run = Session::prepare(ws, &p, &p, pad)?;
        assert!(newest(&p.join(CONTAINER))?.is_none());
        seed(&p, b"game defaults")?;
        assert!(run.finish()?);
        assert!(available(&p, pad));
        let _ = Session::prepare(ws, &p, &p, mouse)?;
        let _ = Session::prepare(ws, &p, &p, pad)?;
        assert_eq!(fs::read(current(&p)?.join("0"))?, b"ASAVgame defaults");
        Ok(())
    }

    #[test]
    fn timestamp_only_game_save_keeps_inheriting_defaults() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let ws = tmp.path();
        let p = ws.join("data/timestamps");
        let snapshot = document_fixture(ws)?;
        save_snapshot(ws, &Slot::MouseKeyboard.path(ws), &snapshot)?;
        let session = Session::prepare(ws, &p, &p, Slot::MouseKeyboard)?;
        let directory = current(&p)?;
        let mut snapshot = Snapshot::from_version(&directory)?;
        snapshot.blobs[0][32] ^= 1;
        snapshot.blobs[1][0] ^= 1;
        fs::write(directory.join("0"), &snapshot.blobs[0])?;
        fs::write(directory.join("1"), &snapshot.blobs[1])?;
        assert!(!session.finish()?);
        assert!(!available(&p, Slot::MouseKeyboard));
        Ok(())
    }

    fn document_fixture(ws: &Path) -> io::Result<Snapshot> {
        let mut snapshot = fixture(ws, b"")?;
        let mut body = vec![0; 368];
        body[..4].copy_from_slice(b"ASAV");
        body[4..8].copy_from_slice(&2u32.to_le_bytes());
        body[20..24].copy_from_slice(&368u32.to_le_bytes());
        body.extend_from_slice(br#"{"synthetic":1}"#);
        let size = body.len() as u32;
        body[28..32].copy_from_slice(&size.to_le_bytes());
        snapshot.blobs[0] = body;
        Ok(snapshot)
    }

    #[test]
    fn unsupported_mouse_layout_keeps_current_file_and_preserves_prior_controller_settings()
    -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let ws = temp.path();
        let p = ws.join("data/project");
        let mouse = Slot::MouseKeyboard;
        seed(&p, b"pad")?;
        assert!(!global_available(ws, mouse));
        let cancelled = Session::prepare(ws, &p, &p, mouse)?;
        assert_eq!(newest(&p.join(CONTAINER))?, Some(7));
        assert!(!cancelled.finish()?);
        assert_eq!(fs::read(current(&p)?.join("0"))?, b"ASAVpad");
        assert_eq!(fs::read(p.join("palmvi-input-mode"))?, b"mouse");
        let run = Session::prepare(ws, &p, &p, mouse)?;
        seed(&p, b"local mouse")?;
        assert!(run.finish()?);
        let pad = Session::prepare(ws, &p, &p, Slot::Controller)?;
        assert_eq!(fs::read(current(&p)?.join("0"))?, b"ASAVpad");
        assert!(!pad.finish()?);
        Ok(())
    }

    #[test]
    #[ignore = "supply a local project containing initial-controller.json and mouse-keyboard.json"]
    fn local_mouse_recipe_matches_game_written_preset() -> io::Result<()> {
        let source = PathBuf::from(std::env::var_os("PALMVI_LOCAL_PRESET_PROJECT").unwrap());
        let base = read_snapshot(
            &source,
            &source.join("pause-menu-presets/initial-controller.json"),
        )?
        .unwrap();
        let expected = read_snapshot(&source, &Slot::MouseKeyboard.path(&source))?.unwrap();
        let tuning = Tuning::mouse_default();
        let derived = tuning
            .apply(&base, false)
            .expect("supported player settings");
        assert_eq!(
            derived.title_payload().unwrap(),
            expected.title_payload().unwrap()
        );
        // A second pass over the game's own mouse preset reproduces both headers byte-for-byte.
        assert!(tuning.apply(&expected, false).unwrap() == expected);
        let mut damaged = tuning.apply(&base, false).unwrap();
        damaged.blobs[0][64] ^= 1;
        assert!(tuning.apply(&damaged, false).is_none());

        let tmp = tempfile::tempdir()?;
        let ws = tmp.path();
        let p = ws.join("data/compatible");
        write_version(&p, &p, &base)?;
        let run = Session::prepare(ws, &p, &p, Slot::MouseKeyboard)?;
        assert!(Snapshot::from_version(&current(&p)?)? == derived);
        assert!(!run.finish()?);
        let _ = Session::prepare(ws, &p, &p, Slot::Controller)?;
        assert!(Snapshot::from_version(&current(&p)?)? == base);

        let fresh = ws.join("data/fresh");
        let first = Session::prepare(ws, &fresh, &fresh, Slot::MouseKeyboard)?;
        write_version(&fresh, &fresh, &base)?;
        // The local baseline can already contain edits to stock settings.
        let fresh_derived = tuning.apply(&base, true).unwrap();
        assert!(first.finish()?);
        let _ = Session::prepare(ws, &fresh, &fresh, Slot::MouseKeyboard)?;
        assert!(Snapshot::from_version(&current(&fresh)?)? == fresh_derived);
        promote(ws, &fresh, Slot::MouseKeyboard)?;
        let saved = fs::read(Slot::MouseKeyboard.path(ws))?;
        let saved: serde_json::Value = serde_json::from_slice(&saved)?;
        assert_eq!(saved.as_object().unwrap().len(), 2);
        assert_eq!(saved["tuning_v1"].as_array().unwrap().len(), 9);
        assert_eq!(saved["additional_v2"].as_array().unwrap().len(), 12);
        let next = ws.join("data/next");
        write_version(&next, &next, &base)?;
        let _ = Session::prepare(ws, &next, &next, Slot::MouseKeyboard)?;
        assert!(Snapshot::from_version(&current(&next)?)? == fresh_derived);
        Ok(())
    }
}
