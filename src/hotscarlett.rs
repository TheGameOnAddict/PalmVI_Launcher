//! Managed launch decisions from the HotScarlett Windows launcher. The wrapper
//! and its settings are read as data. PalmVI owns saves and cache paths.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub(super) const BUILD_PROFILE: &str = "diagfast";
pub(super) const BUILD_FEATURES: &str = "diagnostics,mimalloc";
const SCRIPT: &str = "scripts/hotscarlett.ps1";
const SETTINGS: &str = "settings.txt";
const EXAMPLE: &str = "settings.example.txt";
const MAX_TEXT_BYTES: u64 = 256 * 1024;

// Literal switches in the audited HotScarlett wrapper.
// Keep executable, storage, automatic input, and preflight controls out of the
// allowlist. A later wrapper can update the values or remove switches.
const STANDING_KEYS: &[&str] = &[
    "VICTORY_ASYNC_SUBMIT",
    "VICTORY_BACK_OWN_VIEW",
    "VICTORY_BAKE_DELTA",
    "VICTORY_BAKE_TEXTURES_MS",
    "VICTORY_BATCH_KEEP",
    "VICTORY_CARD_AWAKE",
    "VICTORY_CARD_BUFFERS_MIN_KB",
    "VICTORY_CARD_FILLS_BATCH",
    "VICTORY_CARD_METER",
    "VICTORY_CARD_REHASH_RUNS",
    "VICTORY_CARD_STEPS",
    "VICTORY_CONST_DEDUP",
    "VICTORY_COPY_PLAIN",
    "VICTORY_CUT_TABLES",
    "VICTORY_DSP_CONVOLVE",
    "VICTORY_FILL_ASIDE",
    "VICTORY_FILL_TITLE",
    "VICTORY_FRAME_LOG",
    "VICTORY_GATHER_DISPATCH",
    "VICTORY_GROUPS_SPLIT",
    "VICTORY_GUARDS_FAST",
    "VICTORY_INDIRECT_BATCH",
    "VICTORY_INDIRECT_GATHER",
    "VICTORY_INDIRECT_WINDOW",
    "VICTORY_JOIN_COPIES",
    "VICTORY_JOIN_PARTS",
    "VICTORY_LATE_WAIT_LISTS",
    "VICTORY_LDS_FIRST_INIT",
    "VICTORY_LEVELS_ON_DEMAND",
    "VICTORY_LISTS_OPEN",
    "VICTORY_LIST_ALIAS_EXACT",
    "VICTORY_LIST_HOLD",
    "VICTORY_LOOPS_WAVE",
    "VICTORY_MAP_LOCK_FINE",
    "VICTORY_MAP_THREADS",
    "VICTORY_MIRROR_FAST",
    "VICTORY_OPUS_RESULT",
    "VICTORY_OWNERLESS_VIEWS",
    "VICTORY_PARTIAL_DELTA",
    "VICTORY_PIPELINE_WAIT_MS",
    "VICTORY_PLACED_PAD_IGNORE",
    "VICTORY_PLANE_NOW",
    "VICTORY_POOL_CAP",
    "VICTORY_POOL_DISCARD",
    "VICTORY_POOL_DISCARD_PIECE",
    "VICTORY_QUEUE2",
    "VICTORY_QUEUE_MARKS",
    "VICTORY_REFRESH_ONCE",
    "VICTORY_RELAY",
    "VICTORY_RELAY_COPY",
    "VICTORY_SAMPLERS_MADE",
    "VICTORY_SECTION_PAGES",
    "VICTORY_SEND_SPARE_MB",
    "VICTORY_SHOW_AFTER",
    "VICTORY_SOFT_VIEWS",
    "VICTORY_STAGING_PACK",
    "VICTORY_STAGING_REST_MS",
    "VICTORY_TABLE_MEMO",
    "VICTORY_TABLE_NAMED_ONLY",
    "VICTORY_TEXTURE_NO_WAIT",
    "VICTORY_TEX_PASS_PREFETCH",
    "VICTORY_UPLOAD_AHEAD",
    "VICTORY_WAVE_PAIRS_FIRST",
    "VICTORY_WIDE_BACK",
    "VICTORY_WIDE_MERGE",
    "VICTORY_WIDE_TEXTURES",
    "VICTORY_WORD_HASH",
    "VICTORY_TEX_RECHECK",
    "VICTORY_AMBIENT",
    "VICTORY_AMBIENT_AIR",
    "VICTORY_AMBIENT_MOST",
    "VICTORY_AMBIENT_ALPHA",
];

const EXTRA_KEYS: &[&str] = &[
    "VICTORY_BVH_BUILDER",
    "VICTORY_COPY_BESIDE",
    "VICTORY_GPU_BACK_MAX_KB",
    "VICTORY_GPU_ONLY",
    "VICTORY_KNOWN_WRITES",
    "VICTORY_PANEL",
    "VICTORY_PIPELINE_BOOK",
    "VICTORY_PORT_CONSTANTS",
    "VICTORY_PROBE_RAYS",
    "VICTORY_SKIP_PIPELINES",
    "VICTORY_STORE_BESIDE",
    "VICTORY_THREAD_TICKET",
    "VICTORY_WATER_TILE_SLOTS",
];

#[derive(Debug)]
pub(super) struct LaunchDefaults {
    pub(super) series_s: bool,
    pub(super) env: BTreeMap<String, OsString>,
    pub(super) prepare: Option<bool>,
    pub(super) warnings: Vec<String>,
}

pub(super) fn supported(root: &Path) -> bool {
    ["Play-HotScarlett.cmd", SCRIPT, EXAMPLE]
        .into_iter()
        .all(|file| root.join(file).is_file())
}

fn read_text(file: &Path) -> io::Result<String> {
    let mut body = Vec::new();
    File::open(file)?
        .take(MAX_TEXT_BYTES + 1)
        .read_to_end(&mut body)?;
    if body.len() as u64 > MAX_TEXT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file exceeds 256 KiB",
        ));
    }
    String::from_utf8(body).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn literal(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-,".contains(&byte))
}

fn set(env: &mut BTreeMap<String, OsString>, key: &str, value: impl Into<OsString>) {
    env.insert(key.to_owned(), value.into());
}

fn short_commit(value: &str) -> Option<&str> {
    let value = value.trim();
    (value.len() >= 7 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| &value[..7])
}

fn standing_defaults(
    script: &str,
    commit: Option<&str>,
) -> Result<BTreeMap<String, OsString>, String> {
    let script = script.lines().map(str::trim);
    let mut block = script.skip_while(|line| *line != "$set = [ordered]@{");
    if block.next().is_none() {
        return Err("HotScarlett no longer uses the recognized literal defaults block.".into());
    }

    let mut env = BTreeMap::new();
    for line in block {
        if line == "}" && !env.is_empty() {
            return Ok(env);
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        for pair in line
            .split(';')
            .map(str::trim)
            .filter(|part| !part.is_empty())
        {
            let (key, value) = pair
                .split_once('=')
                .ok_or("Could not read a HotScarlett default switch.")?;
            let (key, value) = (key.trim(), value.trim());
            if (key, value) == ("HOTSCARLETT_COMMIT", "$commit") {
                if let Some(commit) = commit {
                    set(&mut env, key, commit);
                }
                continue;
            }
            if matches!(
                (key, value),
                ("VICTORY_GAME_DIR", "$Game")
                    | ("VICTORY_CACHE_DIR", "$Cache")
                    | ("VICTORY_DATA_DIR", "$Data")
            ) {
                continue;
            }
            if !STANDING_KEYS.contains(&key) {
                return Err(format!(
                    "The HotScarlett defaults block contains an unsupported switch ({key})."
                ));
            }
            let value = value
                .strip_prefix('\'')
                .and_then(|value| value.strip_suffix('\''))
                .filter(|value| literal(value))
                .ok_or_else(|| format!("HotScarlett must provide a literal value for {key}."))?;
            set(&mut env, key, value);
        }
    }
    Err("HotScarlett did not provide a complete literal defaults block.".into())
}

pub(super) fn launch_defaults(
    root: &Path,
    installed_revision: Option<&str>,
    series_s_override: Option<bool>,
    allow_native_keys: bool,
) -> Result<LaunchDefaults, String> {
    let script = read_text(&root.join(SCRIPT))
        .map_err(|error| format!("Could not read HotScarlett’s defaults ({error})."))?;
    let settings = read_text(&root.join(SETTINGS))
        .or_else(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                read_text(&root.join(EXAMPLE))
            } else {
                Err(error)
            }
        })
        .map_err(|error| format!("Could not read HotScarlett’s settings ({error})."))?;
    let streamline = std::env::var_os("VICTORY_STREAMLINE_DIR");
    let stamp = read_text(&root.join("crates/victory-gpu/COMMIT.txt")).ok();
    let commit = stamp
        .as_deref()
        .and_then(|text| text.lines().next())
        .and_then(short_commit)
        .or_else(|| installed_revision.and_then(short_commit));
    defaults_from_text(
        root,
        &script,
        &settings,
        streamline,
        series_s_override,
        allow_native_keys,
        commit,
    )
}

fn defaults_from_text(
    root: &Path,
    script: &str,
    settings: &str,
    streamline: Option<OsString>,
    series_s_override: Option<bool>,
    allow_native_keys: bool,
    commit: Option<&str>,
) -> Result<LaunchDefaults, String> {
    let mut env = standing_defaults(script, commit)?;
    let settings: BTreeMap<_, _> = settings
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter_map(|(key, value)| {
            let key = key.trim();
            (!key.is_empty()
                && key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphabetic() || byte == b'_'))
            .then(|| (key.to_ascii_lowercase(), value.trim().trim_matches('"')))
        })
        .collect();
    let setting = |name: &str| settings.get(name).copied().unwrap_or_default();
    let enabled = |name: &str| {
        matches!(
            setting(name).to_ascii_lowercase().as_str(),
            "on" | "yes" | "true" | "1"
        )
    };
    let series_s = series_s_override.unwrap_or_else(|| {
        matches!(
            setting("console").to_ascii_lowercase().as_str(),
            "s" | "series s" | "seriess"
        )
    });
    let prepare = match setting("prepare").to_ascii_lowercase().as_str() {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    };
    let mut warnings = Vec::new();

    let ray = if enabled("ray_tracing") {
        "VICTORY_BVH_BUILDER"
    } else {
        "VICTORY_PROBE_RAYS"
    };
    for (key, value) in [
        (ray, "1"),
        ("VICTORY_PIPELINE_BOOK", "1"),
        ("VICTORY_COPY_BESIDE", "1"),
        ("VICTORY_STORE_BESIDE", "1"),
        ("VICTORY_GPU_BACK_MAX_KB", "256"),
    ] {
        set(&mut env, key, value);
    }
    if enabled("panel") {
        set(&mut env, "VICTORY_PANEL", "1");
    }

    let keys = setting("keys");
    if !keys.is_empty() && !keys.eq_ignore_ascii_case("pad") {
        if allow_native_keys {
            let file = root.join(keys);
            if !file.is_file() {
                return Err(
                    "HotScarlett could not find the native keyboard file from settings.txt.".into(),
                );
            }
            set(&mut env, "VICTORY_KEYBOARD_EVENTS", "1");
            set(&mut env, "VICTORY_NATIVE_INPUT", "1");
            set(&mut env, "VICTORY_NATIVE_KEYS", file.into_os_string());
        } else {
            warnings.push("HotScarlett’s native keys setting is inactive with the selected PalmVI input mode.".into());
        }
    }

    let dlss = setting("dlss").to_ascii_lowercase();
    match dlss.as_str() {
        "" | "off" => {}
        "dlaa" | "quality" | "balanced" | "performance" if series_s => {
            warnings.push("HotScarlett’s DLSS setting is inactive in Series S mode.".into());
        }
        "dlaa" | "quality" | "balanced" | "performance" => {
            let folder = match setting("streamline") {
                "" => streamline.filter(|value| !value.is_empty()),
                configured => Some(configured.into()),
            }
            .map(|path| root.join(path))
            .filter(|path| path.join("sl.interposer.dll").is_file())
            .ok_or("HotScarlett’s DLSS setting needs the NVIDIA Streamline folder containing sl.interposer.dll.")?;
            set(&mut env, "VICTORY_DLSS", dlss);
            set(&mut env, "VICTORY_DLSS_OUTPUT", "4k");
            set(&mut env, "VICTORY_STREAMLINE_DIR", folder.into_os_string());
            let preset = setting("dlss_preset").to_ascii_uppercase();
            if matches!(preset.as_bytes(), [b'A'..=b'O']) {
                set(&mut env, "VICTORY_DLSS_PRESET", preset);
            }
        }
        _ => {
            return Err(
                "HotScarlett’s dlss setting must be off, quality, balanced, performance or dlaa."
                    .into(),
            )
        }
    }

    let mut skipped = 0;
    for pair in setting("extra")
        .split(';')
        .filter(|part| !part.trim().is_empty())
    {
        if let Some((key, value)) = pair.split_once('=') {
            let key = key.trim().to_ascii_uppercase();
            let value = value.trim();
            if STANDING_KEYS.contains(&key.as_str()) || EXTRA_KEYS.contains(&key.as_str()) {
                if value.is_empty() {
                    env.remove(&key);
                    continue;
                }
                if literal(value) {
                    set(&mut env, &key, value);
                    continue;
                }
            }
        }
        skipped += 1;
    }
    if skipped > 0 {
        warnings.push(format!(
            "PalmVI ignored {skipped} unsupported HotScarlett extra setting(s)."
        ));
    }
    Ok(LaunchDefaults {
        series_s,
        env,
        prepare,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::fs;

    const LAUNCHER: &str = "\
$set = [ordered]@{
    VICTORY_GAME_DIR = $Game
    VICTORY_CACHE_DIR = $Cache
    VICTORY_DATA_DIR = $Data
    HOTSCARLETT_COMMIT = $commit
    # Several literal values can share a line.
    VICTORY_ASYNC_SUBMIT = '1'; VICTORY_SOFT_VIEWS = 'copies'
    VICTORY_FRAME_LOG = '1'
    VICTORY_AMBIENT_ALPHA = '1'
}
Set-Content -LiteralPath ignored.txt -Value ignored
";

    fn expect_switch(defaults: &LaunchDefaults, key: &str, value: &str) {
        assert_eq!(
            defaults.env.get(key).map(OsString::as_os_str),
            Some(OsStr::new(value))
        );
    }

    #[test]
    fn launch_uses_example_without_creating_or_running_the_author_files() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::create_dir(root.join("scripts")).unwrap();
        fs::write(root.join(SCRIPT), LAUNCHER).unwrap();
        fs::write(root.join("Play-HotScarlett.cmd"), "").unwrap();
        fs::write(root.join(EXAMPLE), "console = x\ndlss = off\n").unwrap();
        assert!(supported(root));
        let defaults = launch_defaults(root, Some("b108ddd1b3d9a6d"), None, false).unwrap();
        assert!(!defaults.series_s);
        assert_eq!(defaults.prepare, None);
        assert_eq!(BUILD_PROFILE, "diagfast");
        assert_eq!(BUILD_FEATURES, "diagnostics,mimalloc");
        expect_switch(&defaults, "VICTORY_FRAME_LOG", "1");
        expect_switch(&defaults, "HOTSCARLETT_COMMIT", "b108ddd");
        expect_switch(&defaults, "VICTORY_AMBIENT_ALPHA", "1");
        expect_switch(&defaults, "VICTORY_SOFT_VIEWS", "copies");
        expect_switch(&defaults, "VICTORY_PROBE_RAYS", "1");
        expect_switch(&defaults, "VICTORY_PIPELINE_BOOK", "1");
        expect_switch(&defaults, "VICTORY_COPY_BESIDE", "1");
        expect_switch(&defaults, "VICTORY_STORE_BESIDE", "1");
        expect_switch(&defaults, "VICTORY_GPU_BACK_MAX_KB", "256");
        assert!(!defaults.env.contains_key("VICTORY_GAME_DIR"));
        assert!(!defaults.env.contains_key("VICTORY_CACHE_DIR"));
        assert!(!defaults.env.contains_key("VICTORY_DATA_DIR"));
        assert!(!root.join(SETTINGS).exists());
        assert!(!root.join("ignored.txt").exists());
    }

    #[test]
    fn settings_apply_safe_overrides_without_activating_managed_side_effects() {
        let defaults = defaults_from_text(
            Path::new("fixture"),
            LAUNCHER,
            "\u{feff}  Console = series S\nprepare = no\nRay_tracing = YES\npanel=1\n\
             keys = absent.toml\ndlss = quality\n\
             extra = VICTORY_FRAME_LOG=0;VICTORY_ASYNC_SUBMIT=;VICTORY_PREPARE=1;VICTORY_DATA_DIR=bad",
            None,
            None,
            false,
            None,
        ).unwrap();
        assert!(defaults.series_s);
        assert_eq!(defaults.prepare, Some(false));
        expect_switch(&defaults, "VICTORY_BVH_BUILDER", "1");
        expect_switch(&defaults, "VICTORY_PANEL", "1");
        expect_switch(&defaults, "VICTORY_FRAME_LOG", "0");
        for key in [
            "VICTORY_PROBE_RAYS",
            "VICTORY_DLSS",
            "VICTORY_NATIVE_KEYS",
            "VICTORY_ASYNC_SUBMIT",
            "VICTORY_PREPARE",
            "VICTORY_DATA_DIR",
        ] {
            assert!(!defaults.env.contains_key(key), "{key}");
        }
        assert_eq!(defaults.warnings.len(), 3);
    }

    #[test]
    fn project_console_override_and_explicit_native_input_use_author_paths() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::create_dir(root.join("streamline")).unwrap();
        fs::write(root.join("streamline/sl.interposer.dll"), "").unwrap();
        fs::write(root.join("my keys.txt"), "").unwrap();
        let defaults = defaults_from_text(
            root,
            LAUNCHER,
            "console = s\nprepare = yes\ndlss = Balanced\ndlss_preset = k\nkeys = \"my keys.txt\"\n",
            Some("streamline".into()),
            Some(false),
            true,
            None,
        ).unwrap();
        assert!(!defaults.series_s);
        assert_eq!(defaults.prepare, Some(true));
        expect_switch(&defaults, "VICTORY_DLSS", "balanced");
        expect_switch(&defaults, "VICTORY_DLSS_OUTPUT", "4k");
        expect_switch(&defaults, "VICTORY_DLSS_PRESET", "K");
        expect_switch(&defaults, "VICTORY_NATIVE_INPUT", "1");
        expect_switch(&defaults, "VICTORY_KEYBOARD_EVENTS", "1");
        assert_eq!(
            defaults.env["VICTORY_NATIVE_KEYS"],
            root.join("my keys.txt").into_os_string()
        );
        assert_eq!(
            defaults.env["VICTORY_STREAMLINE_DIR"],
            root.join("streamline").into_os_string()
        );
        assert!(defaults.warnings.is_empty());
    }

    #[test]
    fn rejects_dynamic_or_unknown_defaults() {
        for invalid in [
            LAUNCHER.replace("'copies'", "$some_variable"),
            LAUNCHER.replace("VICTORY_FRAME_LOG", "VICTORY_AUTO_INPUT"),
            LAUNCHER.replace("$commit", "$other_variable"),
            LAUNCHER.replace("}\n", ""),
        ] {
            assert!(standing_defaults(&invalid, None).is_err());
        }
    }
}
