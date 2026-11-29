use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const SAVE_PATH: &str = "7952987A/saves";
const SETTINGS_SOURCE: &str = "palmvi-settings-source";

pub fn delete_save(workspace: &Path, source: &Path) -> io::Result<PathBuf> {
    let workspace = workspace.canonicalize()?;
    let source = source.canonicalize()?;
    let relative = source.strip_prefix(&workspace).map_err(|_| {
        io::Error::new(
            ErrorKind::InvalidInput,
            "The save is outside PalmVI’s workspace.",
        )
    })?;
    let save_folder = relative.starts_with("data") && relative.ends_with(SAVE_PATH);
    let checkpoint = relative.parent() == Some(Path::new("checkpoints"))
        && relative
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("Checkpoint - "));
    if !(save_folder || checkpoint) || !source.is_dir() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "This is not a PalmVI save folder.",
        ));
    }
    let deleted = workspace.join("deleted-saves");
    fs::create_dir_all(&deleted)?;
    if deleted.canonicalize()? != deleted {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "The deleted saves folder is redirected.",
        ));
    }
    let id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let backup = deleted.join(format!("{}-{id}", std::process::id()));
    fs::create_dir(&backup)?;
    let destination = backup.join(relative);
    let result = fs::create_dir_all(destination.parent().unwrap())
        .and_then(|()| fs::rename(source, &destination));
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&backup);
        return Err(error);
    }
    Ok(destination)
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum LaunchSave {
    Continue,
    Fresh,
    Copy(PathBuf),
}

/// Find the managed project that owns the in-game preferences associated with this save.
pub fn settings_source(data_root: &Path, project: &Path, choice: &LaunchSave) -> Option<PathBuf> {
    let root = data_root.canonicalize().ok()?;
    let (owner, data) = match choice {
        LaunchSave::Fresh => return None,
        LaunchSave::Continue => (project.canonicalize().ok()?, active_data(project).ok()?),
        LaunchSave::Copy(path) => {
            let path = path.canonicalize().ok()?;
            let data = path.parent()?.parent()?.to_owned();
            if path != data.join(SAVE_PATH) { return None; }
            let relative = data.strip_prefix(&root).ok()?;
            let mut parts = relative.iter();
            let owner = root.join(parts.next()?);
            if let Some(profiles) = parts.next() {
                if profiles != "profiles"
                    || !parts.next().and_then(|id| id.to_str())
                        .is_some_and(|id| id.bytes().all(|byte| byte.is_ascii_digit()))
                    || parts.next().is_some() {
                    return None;
                }
            }
            (owner, data)
        }
    };
    let source = fs::read_to_string(data.join(SETTINGS_SOURCE)).ok()
        .filter(|name| {
            let mut parts = Path::new(name).components();
            matches!(parts.next(), Some(std::path::Component::Normal(_))) && parts.next().is_none()
        })
        .map_or(owner, |name| root.join(name));
    if source.parent() != Some(root.as_path()) || source == project.canonicalize().unwrap_or_else(|_| project.to_owned()) {
        return None;
    }
    Some(source)
}

pub fn remember_settings_source(data: &Path, source: &Path) -> io::Result<()> {
    let name = source.file_name().and_then(|name| name.to_str())
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "Invalid settings source"))?;
    fs::write(data.join(SETTINGS_SOURCE), name)
}

#[test]
fn a_copied_save_keeps_its_settings_source_when_continued() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let source = root.path().join("source_project");
    let target = root.path().join("target_project");
    let saves = source.join("profiles/1").join(SAVE_PATH);
    fs::create_dir_all(&saves)?;
    fs::write(saves.join("slot"), b"local progress")?;
    let choice = LaunchSave::Copy(saves);
    let owner = settings_source(root.path(), &target, &choice).unwrap();
    assert_eq!(owner, source.canonicalize()?);
    prepare_with(&target, &choice, |data| remember_settings_source(data, &owner))?;
    assert_eq!(settings_source(root.path(), &target, &LaunchSave::Continue), Some(owner));
    assert_eq!(settings_source(root.path(), &target, &LaunchSave::Fresh), None);
    Ok(())
}

pub fn active_data(project: &Path) -> io::Result<PathBuf> {
    match fs::read_to_string(project.join("active-save")) {
        Ok(id) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => {
            let profile = project.join("profiles").join(id);
            if profile.is_dir() {
                Ok(profile)
            } else {
                Err(io::Error::new(
                    ErrorKind::NotFound,
                    "The active save profile is missing",
                ))
            }
        }
        Ok(_) => Err(io::Error::new(
            ErrorKind::InvalidData,
            "Invalid active save profile",
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(project.to_owned()),
        Err(error) => Err(error),
    }
}

pub fn save_folder(project: &Path) -> Option<PathBuf> {
    let path = active_data(project).ok()?.join(SAVE_PATH);
    contains_files(&path).then_some(path)
}

pub fn discover_external(roots: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    use std::collections::BTreeSet;
    let mut found = BTreeSet::new();
    for root in roots {
        let data_dirs = [root.clone(), root.join("data"), root.join("storage"), root.join("userdata"), root.join("save")];
        for dir in data_dirs {
            if let Some(path) = save_folder(&dir).and_then(|path| path.canonicalize().ok()) {
                found.insert(path);
            }
            found.extend(previous_saves(&dir).into_iter().filter_map(|(_, path)| path.canonicalize().ok()));
        }
    }
    found.into_iter().collect()
}

#[test]
fn finds_direct_launch_saves_once_without_mutating_them() {
    let root = tempfile::tempdir().unwrap();
    let slot = root.path().join("data").join(SAVE_PATH);
    fs::create_dir_all(&slot).unwrap();
    fs::write(slot.join("slot"), b"progress").unwrap();
    let discovered = discover_external([root.path().to_owned(), root.path().join("data")]);
    assert_eq!(discovered, vec![slot.canonicalize().unwrap()]);
    assert_eq!(fs::read(slot.join("slot")).unwrap(), b"progress");
}

pub fn previous_saves(project: &Path) -> Vec<(String, PathBuf)> {
    let Ok(active) = active_data(project) else {
        return Vec::new();
    };
    let mut profiles: Vec<_> = fs::read_dir(project.join("profiles"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path != &active && contains_files(&path.join(SAVE_PATH)))
        .collect();
    profiles.sort_unstable_by(|a, b| b.cmp(a));
    let mut saves: Vec<_> = profiles
        .into_iter()
        .enumerate()
        .map(|(index, path)| (format!("Previous save {}", index + 1), path.join(SAVE_PATH)))
        .collect();
    let original = project.join(SAVE_PATH);
    if active != project && contains_files(&original) {
        saves.push(("Original save".into(), original));
    }
    saves
}

fn contains_files(path: &Path) -> bool {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            entry.file_type().is_ok_and(|kind| {
                kind.is_file() || (kind.is_dir() && contains_files(&entry.path()))
            })
        })
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let destination = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &destination)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), destination)?;
        } else {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "Unsupported entry in save folder",
            ));
        }
    }
    Ok(())
}

fn copy_save(from: &Path, to: &Path) -> io::Result<()> {
    if !contains_files(from) {
        return Err(io::Error::new(
            ErrorKind::NotFound,
            "The selected save is empty or missing",
        ));
    }
    copy_tree(from, to)
}

#[cfg(test)]
pub fn prepare(project: &Path, choice: &LaunchSave) -> io::Result<PathBuf> {
    prepare_with(project, choice, |_| Ok(()))
}

pub fn prepare_with(
    project: &Path,
    choice: &LaunchSave,
    setup: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    if *choice == LaunchSave::Continue {
        let data = active_data(project)?;
        setup(&data)?;
        return Ok(data);
    }
    let id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos()
        .to_string();
    let profiles = project.join("profiles");
    fs::create_dir_all(&profiles)?;
    let data = profiles.join(&id);
    fs::create_dir(&data)?;
    let marker = project.join(format!("active-save-{id}.tmp"));
    let result = (|| {
        if let LaunchSave::Copy(source) = choice {
            copy_save(source, &data.join(SAVE_PATH))?;
        }
        setup(&data)?;
        fs::write(&marker, &id)?;
        fs::rename(&marker, project.join("active-save"))
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(marker);
        let _ = fs::remove_dir_all(data);
        return Err(error);
    }
    Ok(data)
}

pub fn checkpoint(root: &Path, name: &str, source: &Path) -> io::Result<PathBuf> {
    let name = name.trim();
    if name.is_empty()
        || name.len() > 60
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " _-".contains(c))
    {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Use 1–60 letters, numbers, spaces, hyphens or underscores.",
        ));
    }
    fs::create_dir_all(root)?;
    let destination = root.join(format!("Checkpoint - {name}"));
    fs::create_dir(&destination)?;
    if let Err(error) = copy_save(source, &destination) {
        let _ = fs::remove_dir_all(destination);
        return Err(error);
    }
    Ok(destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_a_checkpoint_preserves_its_contents_and_rejects_other_folders() -> io::Result<()> {
        let root =
            std::env::temp_dir().join(format!("mandyhub-deleted-saves-{}", std::process::id()));
        fs::create_dir(&root)?;
        let result = (|| {
            let checkpoint = root.join("checkpoints/Checkpoint - Example");
            fs::create_dir_all(&checkpoint)?;
            fs::write(checkpoint.join("manifest"), b"example")?;
            assert!(delete_save(&root, &root.join("checkpoints")).is_err());
            let deleted = delete_save(&root, &checkpoint)?;
            assert!(!checkpoint.exists());
            assert_eq!(fs::read(deleted.join("manifest"))?, b"example");
            Ok(())
        })();
        fs::remove_dir_all(root)?;
        result
    }

    #[test]
    fn fresh_and_copied_profiles_preserve_original_and_checkpoint() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("mandyhub-saves-{}", std::process::id()));
        fs::create_dir(&root)?;
        let result = (|| {
            let project = root.join("project");
            let original = project.join(SAVE_PATH);
            fs::create_dir_all(&original)?;
            fs::write(original.join("slot"), b"original")?;
            let checkpoints = root.join("checkpoints");
            checkpoint(&checkpoints, "Intro complete", &original)?;

            let fresh = prepare(&project, &LaunchSave::Fresh)?;
            assert_eq!(active_data(&project)?, fresh);
            assert!(save_folder(&project).is_none());
            assert_eq!(
                previous_saves(&project),
                vec![("Original save".into(), original.clone())]
            );

            let snapshot = checkpoints.join("Checkpoint - Intro complete");
            let copied = prepare(&project, &LaunchSave::Copy(snapshot.clone()))?;
            let slot = copied.join(SAVE_PATH).join("slot");
            assert_eq!(prepare(&project, &LaunchSave::Continue)?, copied);
            assert_eq!(fs::read(&slot)?, b"original");
            fs::write(slot, b"changed")?;
            assert_eq!(fs::read(snapshot.join("slot"))?, b"original");
            assert_eq!(fs::read(original.join("slot"))?, b"original");
            assert!(prepare(&project, &LaunchSave::Copy(root.join("missing"))).is_err());
            assert_eq!(active_data(&project)?, copied);
            Ok(())
        })();
        fs::remove_dir_all(root)?;
        result
    }
}
