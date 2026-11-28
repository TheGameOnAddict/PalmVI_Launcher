use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::SystemTime,
};

pub(crate) const PROFILE_ENV: &str = "PALMVI_F1_PROFILE_FILE";
const PREFIX: &[u8] = b"PalmVI-F1-settings-catalog/v1\0";
const LIMIT: usize = 256 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Setting {
    pub key: String,
    pub label: String,
    pub choices: Vec<(String, String)>,
    pub keybind: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Catalog {
    pub settings: Vec<Setting>,
    pub home_override: bool,
}

/// Read the fork's literal menu declarations without compiling or evaluating the checkout.
fn tokens(text: &str) -> Vec<&str> {
    let mut v = Vec::new();
    let mut s = text;
    while !s.is_empty() {
        if s.starts_with("//") {
            s = s.split_once('\n').map_or("", |p| p.1);
            continue;
        }
        if s.starts_with("/*") {
            s = s.split_once("*/").map_or("", |p| p.1);
            continue;
        }
        let c = s.chars().next().unwrap();
        if c.is_whitespace() {
            s = &s[c.len_utf8()..];
            continue;
        }
        let n = if c == '"' {
            let mut escaped = false;
            s.char_indices()
                .skip(1)
                .find_map(|(i, ch)| {
                    if ch == '"' && !escaped {
                        return Some(i + 1);
                    }
                    escaped = ch == '\\' && !escaped;
                    None
                })
                .unwrap_or(s.len())
        } else if c.is_ascii_alphanumeric() || c == '_' {
            s.find(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
                .unwrap_or(s.len())
        } else {
            c.len_utf8()
        };
        let (token, rest) = s.split_at(n);
        v.push(token);
        s = rest;
    }
    v
}

fn literal(t: &str) -> Option<&str> {
    t.strip_prefix('"')?
        .strip_suffix('"')
        .filter(|s| !s.contains('\\'))
}

fn decl<'a>(t: &'a [&'a str], name: &str) -> Option<&'a [&'a str]> {
    let i = t.windows(3).position(|p| p == ["const", name, ":"])?;
    let start = i + t[i..].iter().position(|s| *s == "=")? + 1;
    Some(&t[start..start + t[start..].iter().position(|s| *s == ";")?])
}

fn rows(t: &[&str], table: &str, kind: &str) -> Vec<Setting> {
    let Some(table) = decl(t, table) else {
        return vec![];
    };
    let mut settings = Vec::new();
    for i in 0..table.len().saturating_sub(2) {
        if table[i..i + 2] != [kind, "{"] {
            continue;
        }
        let Some(len) = table[i + 2..].iter().position(|s| *s == "}") else {
            continue;
        };
        let fields = &table[i + 2..i + 2 + len];
        let field = |name: &str| {
            fields
                .windows(2)
                .position(|p| p == [name, ":"])
                .and_then(|j| fields.get(j + 2..))
        };
        let Some(var) = field("var").and_then(|f| f.first()) else {
            continue;
        };
        let Some(key) = literal(var).or_else(|| literal(decl(t, var)?.first()?)) else {
            continue;
        };
        if !key.starts_with("VICTORY_")
            || !key
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        {
            continue;
        }
        let Some(label) = field("label").and_then(|f| literal(f.first()?)) else {
            continue;
        };
        let mut choices = Vec::new();
        if kind == "Item" {
            let Some(values) = field("values") else {
                continue;
            };
            let vals = if values.first() == Some(&"&") {
                values
            } else if let Some(v) = values.first().and_then(|v| decl(t, v)) {
                v
            } else {
                continue;
            };
            for tuple in vals
                .iter()
                .take_while(|s| **s != "]")
                .copied()
                .collect::<Vec<_>>()
                .windows(5)
            {
                if tuple[0] == "(" && tuple[2] == "," && tuple[4] == ")" {
                    if let (Some(v), Some(s)) = (literal(tuple[1]), literal(tuple[3])) {
                        choices.push((v.into(), s.into()));
                    }
                }
            }
            if choices.is_empty() {
                continue;
            }
        }
        settings.push(Setting {
            key: key.into(),
            label: label.into(),
            choices,
            keybind: kind == "Bind",
        });
    }
    settings
}

pub(super) fn describe(root: &Path, play: &str) -> Option<Catalog> {
    let src = fs::read_to_string(root.join(super::MENU_FILE)).ok()?;
    let mut settings = rows(&tokens(&src), "ITEMS", "Item");
    if settings.is_empty() {
        return None;
    }
    if src.contains("BINDS.iter()") {
        if let Ok(binds) = fs::read_to_string(root.join("crates/victory-gpu/src/keybinds.rs")) {
            settings.extend(rows(&tokens(&binds), "BINDS", "Bind"));
        }
    }
    Some(Catalog {
        settings,
        home_override: play.contains("victory_core::config::home_override()"),
    })
}

pub(super) fn embedded(catalog: &Catalog) -> Option<String> {
    let json = serde_json::to_vec(catalog).ok()?;
    if json.len() > LIMIT {
        return None;
    }
    let mut blob = PREFIX.to_vec();
    blob.extend((json.len() as u32).to_le_bytes());
    blob.extend(json);
    Some(blob.escape_ascii().to_string())
}

fn read_catalog(exe: &Path) -> Option<Catalog> {
    let mut f = File::open(exe).ok()?;
    let mut buf = [0; 65536];
    let mut carry = 0;
    let mut base = 0;
    loop {
        let n = f.read(&mut buf[carry..]).ok()?;
        if n == 0 {
            return None;
        }
        let len = carry + n;
        if let Some(i) = memchr::memmem::find(&buf[..len], PREFIX) {
            f.seek(SeekFrom::Start(base + (i + PREFIX.len()) as u64))
                .ok()?;
            let mut bytes = [0; 4];
            f.read_exact(&mut bytes).ok()?;
            let n = u32::from_le_bytes(bytes) as usize;
            if n > LIMIT {
                return None;
            }
            let mut json = vec![0; n];
            f.read_exact(&mut json).ok()?;
            let catalog: Catalog = serde_json::from_slice(&json).ok()?;
            let line = |s: &str| s.len() <= 512 && !s.chars().any(char::is_control);
            let valid = !catalog.settings.is_empty()
                && catalog.settings.len() <= 256
                && catalog.settings.iter().all(|s| {
                    s.key.len() <= 128
                        && s.key.starts_with("VICTORY_")
                        && s.key
                            .bytes()
                            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                        && line(&s.label)
                        && !s.label.is_empty()
                        && s.choices.len() <= 128
                        && (s.keybind || !s.choices.is_empty())
                        && s.choices
                            .iter()
                            .all(|(value, label)| line(value) && line(label))
                });
            return valid.then_some(catalog);
        }
        carry = PREFIX.len() - 1;
        carry = carry.min(len);
        buf.copy_within(len - carry..len, 0);
        base += (len - carry) as u64;
    }
}
type CacheEntry = (PathBuf, u64, SystemTime, Option<Arc<Catalog>>);
pub(crate) fn installed(exe: &Path) -> Option<Arc<Catalog>> {
    static CACHE: OnceLock<Mutex<Option<CacheEntry>>> = OnceLock::new();
    let meta = fs::metadata(exe).ok()?;
    let time = meta.modified().ok()?;
    let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
    if let Some((p, len, m, c)) = cache.as_ref() {
        if p == exe && *len == meta.len() && *m == time {
            return c.clone();
        }
    }
    let c = read_catalog(exe).map(Arc::new);
    *cache = Some((exe.to_owned(), meta.len(), time, c.clone()));
    c
}

pub(crate) fn profile(repo: &str) -> PathBuf {
    crate::workspace()
        .join("data")
        .join(crate::slug(repo))
        .join("f1")
        .join("victory-settings.txt")
}
pub(crate) fn legacy(catalog: &Catalog) -> Option<PathBuf> {
    let home = catalog
        .home_override
        .then(|| std::env::var_os("VICTORY_HOME"))
        .flatten()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|s| PathBuf::from(s).join("victory")))?;
    Some(home.join("victory-settings.txt"))
}

fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn effective(path: &Path, old: Option<&Path>) -> io::Result<String> {
    if let Some(s) = read(path)? {
        return Ok(s);
    }
    old.map(read)
        .transpose()
        .map(|v| v.flatten().unwrap_or_default())
}

pub(crate) fn values(s: &str) -> BTreeMap<&str, &str> {
    s.lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect()
}

/// Publish a private copy before the runner gets its path. Concurrent initializers
/// keep the first complete file, and never replace changes saved by the game.
pub(crate) fn initialize(path: &Path, old: Option<&Path>) -> io::Result<()> {
    if path.is_file() {
        return Ok(());
    }
    let text = effective(path, old)?;
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut f = tempfile::NamedTempFile::new_in(parent)?;
    f.write_all(text.as_bytes())?;
    match f.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.error),
    }
}

pub(crate) fn update(
    path: &Path,
    old: Option<&Path>,
    key: &str,
    value: Option<&str>,
) -> io::Result<()> {
    let source = effective(path, old)?;
    let mut text = String::new();
    let eol = if source.contains("\r\n") || source.is_empty() {
        "\r\n"
    } else {
        "\n"
    };
    for line in source.split_inclusive('\n') {
        if line.split_once('=').is_none_or(|(k, _)| k.trim() != key) {
            text.push_str(line);
        }
    }
    if let Some(v) = value {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push_str(eol);
        }
        text.push_str(key);
        text.push('=');
        text.push_str(v);
        text.push_str(eol);
    }
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut f = tempfile::NamedTempFile::new_in(parent)?;
    f.write_all(text.as_bytes())?;
    f.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_inline_choices_aliases_and_empty_values() {
        let s = r#"const FLAG:&str="VICTORY_ONE"; const ON:&[(&str,&str)]= &[("", "OFF"),("1","ON")]; const ITEMS:&[Item]=&[
          Item { var:FLAG, label:"FIRST", values:ON, live:false },
          Item { var:"VICTORY_TWO", label:"SECOND", values:&[("A","A/B")], live:true } ];"#;
        let result = rows(&tokens(s), "ITEMS", "Item");
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].choices[0].0, "");
        assert_eq!(result[1].choices[0].1, "A/B");
    }
    #[test]
    fn edits_are_private_and_preserve_unknown_and_empty_options() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("old");
        let file = tmp.path().join("f1/profile");
        fs::write(&old, "# comment\r\nVICTORY_NEW=7\r\nVICTORY_A=old\r\n").unwrap();
        update(&file, Some(&old), "VICTORY_A", Some("")).unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "# comment\r\nVICTORY_NEW=7\r\nVICTORY_A=\r\n"
        );
        initialize(&file, Some(&old)).unwrap();
        update(&file, None, "VICTORY_A", None).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("VICTORY_A"));
        assert!(fs::read_to_string(&old).unwrap().contains("=old"));
    }
}
