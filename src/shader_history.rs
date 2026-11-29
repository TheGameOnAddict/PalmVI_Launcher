use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub const FILE: &str = "palmvi-shader-warmup.json";

pub fn cached_count(cache: &Path) -> usize {
    let entries = |path: &Path| fs::read_dir(path).into_iter().flatten().filter_map(Result::ok);
    let is_shader = |entry: &fs::DirEntry| entry.file_type().is_ok_and(|kind| kind.is_file())
        && entry.file_name().to_str().is_some_and(|name| matches!(name.len(), 62 | 64) && name.bytes().all(|c| c.is_ascii_hexdigit()));
    entries(&cache.join("shaders")).map(|entry| {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            entries(&entry.path()).filter(is_shader).count()
        } else { usize::from(is_shader(&entry)) }
    }).sum()
}

#[test]
fn counts_shader_keys_in_flat_and_sharded_caches() {
    let root = tempfile::tempdir().unwrap();
    let shaders = root.path().join("shaders");
    fs::create_dir_all(shaders.join("ab")).unwrap();
    fs::write(shaders.join("c".repeat(64)), []).unwrap();
    fs::write(shaders.join("ab").join("d".repeat(62)), []).unwrap();
    fs::write(shaders.join("ab").join("pending.tmp"), []).unwrap();
    fs::write(root.path().join("pipelines.bin"), []).unwrap();
    assert_eq!(cached_count(root.path()), 2);
}

pub fn cache_present(root: &Path, key: &str) -> bool {
    crate::storage::managed_project_dir(root, "cache", key)
        .and_then(|dir| dir.join("shaders").read_dir())
        .is_ok_and(|mut entries| entries.next().is_some_and(|entry| entry.is_ok()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Complete,
    Partial,
    Failed,
    Stopped,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Pass {
    pub outcome: Outcome,
    pub summary: String,
    pub time: u64,
    #[serde(default)]
    pub cache_root: Option<std::path::PathBuf>,
    revision: Option<String>,
    executable: Option<(u64, SystemTime)>,
}

fn executable_id(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = path.metadata().ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

impl Pass {
    pub fn new(exe: &Path, revision: Option<String>, outcome: Outcome, summary: String) -> Self {
        Self {
            outcome,
            summary,
            cache_root: None,
            revision,
            executable: executable_id(exe),
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        }
    }

    pub fn write(&self, root: &Path, key: &str) -> io::Result<()> {
        let dir = crate::storage::managed_project_dir(root, "cache", key)?;
        fs::create_dir_all(&dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer(&mut temp, self)?;
        temp.flush()?;
        temp.persist(dir.join(FILE))?;
        Ok(())
    }

    pub fn read(
        root: &Path,
        key: &str,
        exe: &Path,
        revision: Option<String>,
    ) -> Option<(Self, bool)> {
        let dir = crate::storage::managed_project_dir(root, "cache", key).ok()?;
        let pass: Self = serde_json::from_slice(&fs::read(dir.join(FILE)).ok()?).ok()?;
        let previous_build = pass.revision != revision || pass.executable != executable_id(exe);
        Some((pass, previous_build))
    }
}

#[test]
fn last_pass_survives_relaunch_and_update_until_its_project_cache_is_cleared() {
    let root = tempfile::tempdir().unwrap();
    let exe = root.path().join("player.exe");
    fs::write(&exe, b"A").unwrap();
    let rev = Some(String::from("one"));
    let cache = root.path().join("cache/example/shaders");
    fs::create_dir_all(&cache).unwrap();
    assert!(!cache_present(root.path(), "example"));
    fs::write(cache.join("legacy-shader"), b"shader").unwrap();
    assert!(cache_present(root.path(), "example"));
    let pass = Pass::new(
        &exe,
        rev.clone(),
        Outcome::Partial,
        "2 shaders could not translate".into(),
    );
    pass.write(root.path(), "example").unwrap();
    let (read, old) = Pass::read(root.path(), "example", &exe, rev.clone()).unwrap();
    assert_eq!(read.outcome, Outcome::Partial);
    assert!(!old);
    assert!(
        Pass::read(root.path(), "example", &exe, Some("two".into()))
            .unwrap()
            .1
    );
    fs::write(&exe, b"A rebuilt player").unwrap();
    assert!(
        Pass::read(root.path(), "example", &exe, rev.clone())
            .unwrap()
            .1
    );
    crate::storage::clear_shaders(root.path(), "example").unwrap();
    assert!(Pass::read(root.path(), "example", &exe, rev).is_none());
    assert!(!cache_present(root.path(), "example"));
}
