use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

const SHADER_STAMP: &str = "mandyhub-shaders-ahead.txt";
const SHADER_CACHE: [&str; 3] = [SHADER_STAMP, crate::shader_history::FILE, "shaders"];
const RENDER_CACHE: [&str; 4] = [SHADER_STAMP, crate::shader_history::FILE, "shaders", "pipelines"];

pub(crate) fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn folder_size(path: &Path) -> io::Result<u64> {
    let mut stack = vec![path.to_owned()];
    let mut size = 0u64;
    while let Some(next) = stack.pop() {
        let meta = match fs::symlink_metadata(&next) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            result => result?,
        };
        if linked(&meta) {
            continue;
        }
        if meta.is_dir() {
            for entry in fs::read_dir(next)? {
                stack.push(entry?.path());
            }
        } else {
            size = size.saturating_add(meta.len());
        }
    }
    Ok(size)
}

pub(crate) fn check_folder(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(m) if linked(&m) || !m.is_dir() => Err(io::Error::other(
            "Managed folder is a link or is not a directory.",
        )),
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn check_key(key: &str) -> io::Result<()> {
    if !matches!(
        Path::new(key).components().collect::<Vec<_>>().as_slice(),
        [Component::Normal(_)]
    ) || key.contains(['/', '\\', ':'])
        || key.ends_with(['.', ' '])
    {
        return Err(io::Error::other("Invalid project folder name."));
    }
    Ok(())
}

pub fn usage(root: &Path, key: &str) -> io::Result<[u64; 5]> {
    check_key(key)?;
    for folder in ["repos", "target", "data", "cache"] {
        check_folder(&root.join(folder))?;
        check_folder(&root.join(folder).join(key))?;
    }
    let cache = root.join("cache").join(key);
    let mut render = 0;
    let mut other = 0;
    if cache.is_dir() {
        for entry in fs::read_dir(&cache)? {
            let entry = entry?;
            let bytes = folder_size(&entry.path())?;
            if RENDER_CACHE
                .iter()
                .any(|name| entry.file_name().eq_ignore_ascii_case(name))
            {
                render += bytes;
            } else {
                other += bytes;
            }
        }
    }
    Ok([
        folder_size(&root.join("repos").join(key))?,
        folder_size(&root.join("target").join(key))?,
        render,
        other,
        folder_size(&root.join("data").join(key))?,
    ])
}

pub fn clear_render_cache(root: &Path, key: &str) -> io::Result<()> {
    clear_cache_entries(root, key, &RENDER_CACHE)
}

pub fn clear_shaders(root: &Path, key: &str) -> io::Result<()> {
    clear_cache_entries(root, key, &SHADER_CACHE)
}

pub(crate) fn managed_project_dir(root: &Path, area: &str, key: &str) -> io::Result<PathBuf> {
    check_key(key)?;
    check_folder(root)?;
    let base = root.join(area);
    check_folder(&base)?;
    let project = base.join(key);
    check_folder(&project)?;
    Ok(project)
}

fn clear_cache_entries(root: &Path, key: &str, names: &[&str]) -> io::Result<()> {
    let project = managed_project_dir(root, "cache", key)?;
    for &name in names {
        let path = project.join(name);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Ok(meta) if linked(&meta) => {
                return Err(io::Error::other("Refusing to clear a linked cache."))
            }
            Ok(meta) if meta.is_dir() => fs::remove_dir_all(path)?,
            Ok(_) => fs::remove_file(path)?,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Remove the three folders owned by a managed install. Clear the cache first
/// so a locked cache does not leave an already-uninstalled build in the UI.
pub fn uninstall_project(
    root: &Path,
    key: &str,
    mut removing: impl FnMut(&Path),
) -> io::Result<()> {
    let dirs = ["cache", "repos", "target"].map(|area| managed_project_dir(root, area, key));
    let [cache, source, build] = dirs;
    for dir in [cache?, source?, build?] {
        match fs::symlink_metadata(&dir) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
            Ok(_) => {
                removing(&dir);
                fs::remove_dir_all(&dir).map_err(|e| {
                    io::Error::new(e.kind(), format!("could not remove {}: {e}", dir.display()))
                })?;
            }
        }
    }
    Ok(())
}

#[test]
fn cleanup_only_removes_this_projects_renderer_files() {
    let root = tempfile::tempdir().unwrap();
    for part in [
        "cache/one/shaders",
        "cache/one/pipelines",
        "cache/one/images",
        "data/one",
        "cache/two/shaders",
    ] {
        let path = root.path().join(part);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("file"), b"123").unwrap();
    }
    assert_eq!(usage(root.path(), "one").unwrap(), [0, 0, 6, 3, 3]);
    assert!(clear_render_cache(root.path(), "..").is_err());
    clear_render_cache(root.path(), "one").unwrap();
    assert_eq!(usage(root.path(), "one").unwrap(), [0, 0, 0, 3, 3]);
    assert_eq!(usage(root.path(), "two").unwrap()[2], 3);
}

#[test]
fn clearing_shaders_keeps_pipeline_recordings_and_uninstall_keeps_saves() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for name in [
        "cache/this/shaders/ab/file",
        "cache/this/pipelines/recording",
        "cache/this/other-cache",
        "cache/this/mandyhub-shaders-ahead.txt",
        "repos/this/src/file",
        "target/this/release/player",
        "data/this/slot",
        "checkpoints/favorite",
        "cache/other/shaders/file",
        "target/other/player",
        "shared-cache/shaders/file",
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"fixture").unwrap();
    }
    clear_shaders(root, "this").unwrap();
    clear_shaders(root, "this").unwrap();
    for file in ["shaders", SHADER_STAMP] {
        assert!(!root.join("cache/this").join(file).exists());
    }
    assert!(root.join("cache/this/pipelines/recording").is_file());
    assert!(root.join("cache/this/other-cache").is_file());

    fs::create_dir_all(root.join("cache/this/shaders")).unwrap();
    fs::write(root.join("cache/this/shaders/rebuilt"), b"again").unwrap();
    uninstall_project(root, "this", |_| {}).unwrap();
    uninstall_project(root, "this", |_| {}).unwrap();
    for area in ["repos", "target", "cache"] {
        assert!(!root.join(area).join("this").exists());
    }
    for kept in [
        "data/this/slot",
        "checkpoints/favorite",
        "cache/other/shaders/file",
        "target/other/player",
        "shared-cache/shaders/file",
    ] {
        assert_eq!(fs::read(root.join(kept)).unwrap(), b"fixture");
    }
}

#[test]
fn uninstall_validates_all_targets_before_removing_any() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join("cache/one/shaders")).unwrap();
    fs::write(root.path().join("repos"), b"unexpected file").unwrap();
    for key in ["..", "../one", "one"] {
        assert!(uninstall_project(root.path(), key, |_| panic!("unexpected removal")).is_err());
    }
    assert!(root.path().join("cache/one/shaders").is_dir());
}
