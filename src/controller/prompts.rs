use super::{prompt_movie, Layout, Scheme};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use ring::digest::{digest, SHA256};
use std::{
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    process::Command,
};
use tempfile::TempDir;

const OFFSET: u64 = 293433344;
const SIZE: usize = 28148;
const ORIGINAL: &str = "941a5c682e6f3cd6ab1768a6e4d7e5f2a052692ca3f2d55a9dbcbb129072302c";
const ARCHIVE: &str = "data.rpf";

fn read_icons(file: &mut fs::File) -> Result<(Vec<u8>, Vec<u8>), String> {
    file.seek(SeekFrom::Start(OFFSET))
        .map_err(|e| e.to_string())?;
    let mut input = vec![];
    file.take(256 * 1024)
        .read_to_end(&mut input)
        .map_err(|e| e.to_string())?;
    let mut decoder = ZlibDecoder::new(input.as_slice());
    let mut movie = Vec::new();
    (&mut decoder)
        .take(SIZE as u64 + 1)
        .read_to_end(&mut movie)
        .map_err(|e| format!("Unrecognized icon resource ({e})"))?;
    let hash: String = digest(&SHA256, &movie)
        .as_ref()
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect();
    if movie.len() != SIZE || hash != ORIGINAL {
        return Err("Unrecognized game icon resource; controller prompts retained".into());
    }
    let n = decoder.total_in() as usize;
    input.truncate(n);
    Ok((input, movie))
}
fn capabilities(player: &Path) -> io::Result<(bool, bool)> {
    let mut file = fs::File::open(player)?;
    let mut buf = vec![0; 65536];
    let mut carry = 0;
    let mut stream = false;
    let mut local = false;
    loop {
        let n = file.read(&mut buf[carry..])?;
        if n == 0 {
            break;
        }
        let data = &buf[..carry + n];
        local |= memchr::memmem::find(data, b"PALMVI_ICON_PAIR_V1").is_some();
        stream |= memchr::memmem::find(data, b"VICTORY_REPLACE_STREAMS").is_some();
        // The scheme-aware reader takes precedence even when the static stream
        // marker occurs much earlier in the executable.
        if local {
            break;
        }
        let end = data.len();
        carry = end.min(24);
        buf.copy_within(end - carry..end, 0);
    }
    Ok((local, stream))
}
fn mirror(src: &Path, dst: &Path, root: bool) -> io::Result<()> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        let from = entry.path();
        let to = dst.join(&name);
        if root
            && (name.eq_ignore_ascii_case(ARCHIVE) || name.eq_ignore_ascii_case(crate::EXE_NAME))
        {
            continue;
        }
        let meta = fs::symlink_metadata(&from)?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(io::Error::other("The game folder contains a reparse point"));
            }
        }
        if meta.is_dir() {
            fs::create_dir(&to)?;
            mirror(&from, &to, false)?;
        } else if meta.is_file() {
            fs::hard_link(from, to)?;
        } else {
            return Err(io::Error::other("Unsupported entry in the game folder"));
        }
    }
    Ok(())
}

fn view_folder(game: &Path) -> Result<TempDir, String> {
    // Try the user's temp directory first, including for games in Program Files.
    // Actually link a file to check the volume, since drive letters can have mount points.
    let temporary = std::env::temp_dir();
    let mut reason = String::from("No separate writable directory on the game volume");
    for parent in std::iter::once(temporary.as_path()).chain(game.parent()) {
        if parent.canonicalize().is_ok_and(|p| p.starts_with(game)) {
            continue;
        }
        let result = tempfile::Builder::new()
            .prefix("PalmVI-input-")
            .tempdir_in(parent)
            .and_then(|dir| {
                fs::hard_link(game.join(crate::EXE_NAME), dir.path().join(crate::EXE_NAME))?;
                Ok(dir)
            });
        match result {
            Ok(dir) => return Ok(dir),
            Err(error) => reason = error.to_string(),
        }
    }
    Err(format!(
        "A writable same-volume folder with hard-link support is required ({reason})"
    ))
}
fn compress_for_slot(movie: &[u8], capacity: usize) -> Result<Vec<u8>, String> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(movie).map_err(|e| e.to_string())?;
    let mut compressed = encoder.finish().map_err(|e| e.to_string())?;
    // This fixed archive slot can be tight with two schemes and custom colors.
    // Only spend extra time on optimal deflate when the faster encoder overflows.
    if compressed.len() > capacity {
        compressed.clear();
        zopfli::compress(zopfli::Options::default(), zopfli::Format::Zlib, movie, &mut compressed)
            .map_err(|e| e.to_string())?;
    }
    if compressed.len() > capacity {
        return Err(format!("Mapped prompt art needs {} compressed bytes; this archive has {capacity}", compressed.len()));
    }
    Ok(compressed)
}
fn private_archive(src: &Path, dir: &Path, expected: &[u8], movie: &[u8]) -> Result<(), String> {
    let compressed = compress_for_slot(movie, expected.len())?;
    // Only this archive is copied. Hard-linked siblings are never opened for writing here.
    let mut source = fs::File::open(src.join(ARCHIVE)).map_err(|e| e.to_string())?;
    let mut target = fs::OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(dir.join(ARCHIVE))
        .map_err(|e| e.to_string())?;
    io::copy(&mut source, &mut target).map_err(|e| format!("Copying the prompt archive: {e}"))?;
    target
        .seek(SeekFrom::Start(OFFSET))
        .map_err(|e| e.to_string())?;
    let mut found = vec![0; expected.len()];
    target.read_exact(&mut found).map_err(|e| e.to_string())?;
    if found != expected {
        return Err("The game archive changed during preparation".into());
    }
    target
        .seek(SeekFrom::Start(OFFSET))
        .and_then(|_| target.write_all(&compressed))
        .and_then(|_| target.write_all(&vec![0; expected.len() - compressed.len()]))
        .map_err(|e| e.to_string())?;
    mirror(src, dir, true).map_err(|e| format!("Preparing the same-volume prompt folder: {e}"))
}

pub(crate) fn configure(
    cmd: &mut Command,
    dir: &Path,
    layout: &Layout,
    native_neptune: bool,
) -> Result<(TempDir, &'static str), String> {
    let game_exe = dir.join(crate::EXE_NAME);
    let explicit = cmd
        .get_envs()
        .find(|(k, _)| *k == "VICTORY_REPLACE_STREAMS")
        .map(|(_, v)| v.map(ToOwned::to_owned))
        .unwrap_or_else(|| std::env::var_os("VICTORY_REPLACE_STREAMS"));
    let prior = explicit.as_deref().unwrap_or_default().to_string_lossy();
    if prior
        .split(';')
        .filter_map(|entry| entry.split_once('='))
        .filter_map(|(key, _)| key.split_once('@'))
        .any(|(name, offset)| {
            name.trim().eq_ignore_ascii_case(ARCHIVE) && offset.trim().parse::<u64>() == Ok(OFFSET)
        })
    {
        return Err("The project supplies its own prompt icons".into());
    }
    let mut file = fs::File::open(dir.join(ARCHIVE))
        .map_err(|e| format!("Opening the game icon archive: {e}"))?;
    let (compressed, original) = read_icons(&mut file)?;
    let mut keys = layout.clone();
    if native_neptune {
        // A physical Neptune input profile has its own fixed aliases. The trigger
        // prompts show E for interact and the mouse for shooting.
        keys.virtual_bindings.clear();
        keys.schemes_enabled = false;
        keys.virtual_bindings.insert("LT".into(), b'E');
    }
    let movie = prompt_movie::build(&original, &keys)?;
    let (local, stream) = capabilities(Path::new(cmd.get_program())).map_err(|e| e.to_string())?;
    if local || stream {
        let folder = tempfile::Builder::new()
            .prefix("PalmVI-icons-")
            .tempdir()
            .map_err(|e| e.to_string())?;
        let gfx = folder.path().join("input_icons.gfx");
        fs::write(&gfx, &movie).map_err(|e| e.to_string())?;
        if local {
            fs::write(folder.path().join("original.z"), compressed).map_err(|e| e.to_string())?;
            if keys.uses_schemes() && !keys.dual_prompts {
                let event = cmd.get_envs().find(|(k, _)| *k == "PALMVI_SCHEME_EVENT_V1")
                    .and_then(|(_, v)| v.map(ToOwned::to_owned));
                if let Some(event) = event {
                    let (other, name) = match keys.start_scheme {
                        Scheme::Walking => (Scheme::Driving, "driving.gfx"),
                        Scheme::Driving => (Scheme::Walking, "walking.gfx"),
                    };
                    keys.start_scheme = other;
                    let alternate = prompt_movie::build(&original, &keys)?;
                    fs::write(folder.path().join(name), alternate).map_err(|e| e.to_string())?;
                    cmd.env("PALMVI_ICON_SCHEME_EVENT", event);
                }
            }
            cmd.env("PALMVI_ICON_PAIR_V1", folder.path());
        } else {
            if gfx.to_string_lossy().contains(';') {
                return Err("Prompt path contains the stream list separator".into());
            }
            cmd.env(
                "VICTORY_REPLACE_STREAMS",
                format!(
                    "{}{}{ARCHIVE}@{OFFSET}={}",
                    prior,
                    if prior.is_empty() { "" } else { ";" },
                    gfx.display()
                ),
            );
        }
        let method = if keys.dual_prompts && keys.uses_schemes() {
            "paired artwork (Walking above Driving)"
        } else if local && cmd.get_envs().any(|(k,v)| k == "PALMVI_ICON_SCHEME_EVENT" && v.is_some()) {
            "scheme-specific artwork on game resource loads"
        } else { "runtime resource replacement" };
        return Ok((folder, method));
    }
    if !cmd.get_args().any(|a| Path::new(a) == game_exe) {
        return Err("Player controls its own game directory; prompt folder unavailable".into());
    }
    let src = dir.canonicalize().map_err(|e| e.to_string())?;
    let folder = view_folder(&src)?;
    private_archive(&src, folder.path(), &compressed, &movie)?;
    let mut launch = crate::child_command(cmd);
    for a in cmd.get_args() {
        if Path::new(a) == game_exe {
            launch.arg(folder.path().join(crate::EXE_NAME));
        } else {
            launch.arg(a);
        }
    }
    launch.env("VICTORY_GAME_DIR", folder.path());
    *cmd = launch;
    Ok((folder, "temporary game folder with private icon archive"))
}

#[cfg(windows)]
fn apply_player_switches(cmd: &mut Command, switches: &[(&str, &str)]) {
    cmd.envs(switches.iter().copied());
    if cmd.get_args().next().is_none_or(|arg| arg != "play") {
        return;
    }
    let args: Vec<_> = cmd.get_args().map(ToOwned::to_owned).collect();
    let separator = args.iter().position(|arg| arg == "--").unwrap_or(args.len());
    let mut launch = crate::child_command(cmd);
    launch.stdin(std::process::Stdio::null()).args(&args[..separator]);
    for (key, value) in switches {
        launch.arg("--set").arg(format!("{key}={value}"));
    }
    launch.args(&args[separator..]);
    *cmd = launch;
}

#[cfg(windows)]
pub(crate) fn for_session(
    cmd: &mut Command,
    game: &Path,
    layout: &Layout,
    output: Option<&super::virtual_pad::Output>,
    job: &crate::JobHandle,
) -> Option<TempDir> {
    // Some players independently replace the icon movie and enable native mouse
    // bindings through saved F1 settings. Use stock pad art as the base for either
    // Controller or PalmVI's mapped keyboard artwork, and keep one input owner.
    let managed = layout.mode == super::Mode::Runner || (layout.uses_mapper() && output.is_some());
    let stock_switch = managed && super::runtime_input::supports_stock_prompt_switch(Path::new(cmd.get_program()));
    if stock_switch {
        apply_player_switches(cmd, &[
            ("VICTORY_PROMPTS", "gamepad"),
            ("VICTORY_MNK", "0"),
            ("VICTORY_NATIVE_MOUSE", "0"),
            ("VICTORY_MOUSE_CAPTURE", "0"),
        ]);
    }
    if !layout.uses_mapper() || !layout.keyboard_prompts || output.is_some_and(|o| o.camera_only()) {
        if stock_switch && layout.mode == super::Mode::Runner {
            job.lock().unwrap().log.report("Controller prompts: using the player's gamepad icons.");
        }
        return None;
    }
    if matches!(output, Some(super::virtual_pad::Output::Camera(_))) && !matches!(capabilities(Path::new(cmd.get_program())), Ok((true, _)) | Ok((_, true))) {
        job.lock().unwrap().log.report("Keyboard prompts unavailable: this player needs an in-place icon reader to use custom keycaps with the direct camera.");
        return None;
    }
    let effective =
        crate::launch_folder(cmd, "VICTORY_GAME_DIR").unwrap_or_else(|| game.to_owned());
    match configure(cmd, &effective, layout, output.is_none()) {
        Ok((dir, backend)) => {
            if stock_switch {
                let stream = cmd.get_envs().find(|(key, _)| *key == "VICTORY_REPLACE_STREAMS")
                    .and_then(|(_, value)| value.and_then(|value| value.to_str()))
                    .filter(|value| value.contains(dir.path().to_string_lossy().as_ref()))
                    .map(str::to_owned);
                if let Some(stream) = stream {
                    apply_player_switches(cmd, &[("VICTORY_REPLACE_STREAMS", &stream)]);
                }
            }
            job.lock()
                .unwrap()
                .log
                .report(format!("Keyboard prompts: {backend}."));
            Some(dir)
        }
        Err(error) => {
            job.lock()
                .unwrap()
                .log
                .report(format!("Keyboard prompts unavailable: {error}."));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn controller_icons_override_player_preset_before_forwarded_game_args() {
        let player = tempfile::NamedTempFile::new().unwrap();
        fs::write(player.path(), b"VICTORY_PROMPTS").unwrap();
        let mut cmd = Command::new(player.path());
        cmd.args(["play", "game.exe", "--set", "VICTORY_PROMPTS=keys", "--", "--game-arg"]);
        cmd.env("VICTORY_PROMPTS", "keys").env("VICTORY_MNK", "1");
        let job = crate::JobHandle::default();
        assert!(for_session(&mut cmd, Path::new("."), &Layout::default(), None, &job).is_none());
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(&args[4..], &["--set", "VICTORY_PROMPTS=gamepad", "--set", "VICTORY_MNK=0", "--set", "VICTORY_NATIVE_MOUSE=0", "--set", "VICTORY_MOUSE_CAPTURE=0", "--", "--game-arg"]);
        assert!(cmd.get_envs().any(|(key, value)| key == "VICTORY_PROMPTS" && value.is_some_and(|v| v == "gamepad")));
    }
    #[test]
    fn scheme_aware_reader_wins_over_a_static_stream_marker_in_an_earlier_block() {
        let player = tempfile::NamedTempFile::new().unwrap();
        let mut image = b"VICTORY_REPLACE_STREAMS".to_vec();
        image.resize(65530,0);
        image.extend_from_slice(b"PALMVI_ICON_PAIR_V1");
        fs::write(player.path(), image).unwrap();
        assert_eq!(capabilities(player.path()).unwrap(), (true,true));
    }
    #[test]
    #[ignore = "uses the local game directory in PALMVI_PROMPT_TEST_GAME; never opens a player"]
    fn actual_archive_native_and_portable_routes_follow_remaps() {
        let game = std::path::PathBuf::from(std::env::var_os("PALMVI_PROMPT_TEST_GAME").unwrap());
        let mut src = fs::File::open(game.join(ARCHIVE)).unwrap();
        let (stream, original) = read_icons(&mut src).unwrap();
        let mut layout = Layout {
            mode: super::super::Mode::Universal,
            ..Default::default()
        };
        let baseline = prompt_movie::build(&original, &layout).unwrap();
        #[cfg(windows)]
        {
            let player = tempfile::NamedTempFile::new().unwrap();
            fs::write(player.path(), b"VICTORY_PROMPTS VICTORY_REPLACE_STREAMS").unwrap();
            let mut cmd = Command::new(player.path());
            cmd.arg("play").arg(game.join(crate::EXE_NAME));
            let channel = super::super::pad_channel::Channel::create().unwrap();
            let pad = super::super::virtual_pad::Output::Runtime(channel, None);
            let mut mapped = layout.clone();
            mapped.virtual_bindings.insert("A".into(), b'J');
            let job = crate::JobHandle::default();
            let folder = for_session(&mut cmd, &game, &mapped, Some(&pad), &job).unwrap();
            let args: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy()).collect();
            assert!(args.iter().any(|a| a == "VICTORY_PROMPTS=gamepad"));
            assert!(args.iter().any(|a| a == "VICTORY_MNK=0"));
            assert!(args.iter().any(|a| a.starts_with("VICTORY_REPLACE_STREAMS=") && a.ends_with("input_icons.gfx")));
            let icons = fs::read(folder.path().join("input_icons.gfx")).unwrap();
            assert_eq!(icons, prompt_movie::build(&original, &mapped).unwrap());
            assert_ne!(icons, baseline);
        }
        let proofs = std::env::var_os("PALMVI_PROMPT_STYLE_PROOFS").map(std::path::PathBuf::from);
        if let Some(folder) = &proofs {
            fs::create_dir_all(folder).unwrap();
        }
        let mut style_outputs = std::collections::BTreeSet::new();
        let mut cases = Vec::new();
        for style in super::super::PromptStyle::ALL {
            for (size, expanded) in [("Standard", false), ("Expanded", true)] {
                let mut example = layout.clone();
                example.prompt_style = style;
                example.prompt_colors = style.palette();
                example.expanded_prompts = expanded;
                example.prompt_dimensions = None;
                let movie = prompt_movie::build(&original, &example).unwrap();
                assert_eq!(movie.len(), SIZE);
                assert!(style_outputs.insert(digest(&SHA256, &movie).as_ref().to_vec()));
                if let Some(folder) = &proofs {
                    fs::write(folder.join(format!("{}-{size}.gfx", style.name())), &movie).unwrap();
                }
                example.driving_bindings.insert("RT".into(), b'J');
                example.virtual_bindings.insert("LS_UP".into(), 38);
                let remapped = prompt_movie::build(&original, &example).unwrap();
                assert_ne!(movie, remapped);
                cases.push((style.name(),size,"default",movie));
                cases.push((style.name(),size,"remapped",remapped));
            }
        }
        let mut overflows = Vec::new();
        for (style,size,bindings,movie) in cases {
            match compress_for_slot(&movie,stream.len()) {
                Ok(packed) => {
                    eprintln!("{style} {size} {bindings}: {} / {} bytes", packed.len(), stream.len());
                    let mut decoded=Vec::new();
                    ZlibDecoder::new(packed.as_slice()).read_to_end(&mut decoded).unwrap();
                    assert_eq!(decoded,movie);
                }
                Err(reason) => overflows.push(format!("{style} {size} {bindings}: {reason}")),
            }
        }
        assert!(overflows.is_empty(),"{}",overflows.join("\n"));
        if let Some(path) = std::env::var_os("PALMVI_PROMPT_PREVIEW_MOVIE") {
            fs::write(path, &baseline).unwrap();
        }
        layout.prompt_colors = super::super::PromptColors {
            walking: [162, 245, 223], driving: [255, 176, 202], background: [30, 33, 48],
        };
        let tinted = prompt_movie::build(&original, &layout).unwrap();
        assert_ne!(baseline, tinted);
        if let Some(path) = std::env::var_os("PALMVI_PROMPT_COLOR_PREVIEW") {
            fs::write(path, &tinted).unwrap();
        }
        // Both schemes share one movie, even if the runtime never reloads it.
        layout.driving_bindings.insert("A".into(), b'J');
        let rebound = prompt_movie::build(&original, &layout).unwrap();
        assert_ne!(rebound, tinted);
        let mut driving = layout.clone();
        driving.start_scheme = Scheme::Driving;
        let driving_movie = prompt_movie::build(&original, &driving).unwrap();
        assert_eq!(driving_movie, rebound);
        layout.virtual_bindings.insert("A".into(), b'G');
        layout.virtual_bindings.insert("LS_UP".into(), 38);
        let custom = prompt_movie::build(&original, &layout).unwrap();
        assert_ne!(custom, baseline);
        assert_eq!(custom.len(), original.len());
        let scratch = tempfile::tempdir().unwrap();
        let player = scratch.path().join("player");
        for marker in ["PALMVI_ICON_PAIR_V1", "VICTORY_REPLACE_STREAMS", "plain"] {
            fs::write(&player, marker).unwrap();
            let mut cmd = Command::new(&player);
            cmd.env("PALMVI_SCHEME_EVENT_V1", "test-event");
            cmd.env_remove("VICTORY_REPLACE_STREAMS")
                .arg("play")
                .arg(game.join(crate::EXE_NAME));
            let (folder, _) = configure(&mut cmd, &game, &layout, false).unwrap();
            if marker == "plain" {
                assert!(cmd
                    .get_args()
                    .any(|a| a == folder.path().join(crate::EXE_NAME)));
                let mut copy = fs::File::open(folder.path().join(ARCHIVE)).unwrap();
                copy.seek(SeekFrom::Start(OFFSET)).unwrap();
                let mut data = Vec::new();
                ZlibDecoder::new(copy.take(stream.len() as u64))
                    .read_to_end(&mut data)
                    .unwrap();
                assert_eq!(
                    digest(&SHA256, &data).as_ref(),
                    digest(&SHA256, &custom).as_ref()
                );
            } else {
                assert_eq!(
                    fs::read(folder.path().join("input_icons.gfx")).unwrap(),
                    custom
                );
                if marker == "PALMVI_ICON_PAIR_V1" {
                    assert_eq!(fs::read(folder.path().join("original.z")).unwrap(), stream);
                    assert!(!folder.path().join("driving.gfx").exists());
                    let mut single = layout.clone();
                    single.dual_prompts = false;
                    let mut active = Command::new(&player);
                    active.env("PALMVI_SCHEME_EVENT_V1", "test-event");
                    let (alt, _) = configure(&mut active, &game, &single, false).unwrap();
                    assert_eq!(fs::read(alt.path().join("input_icons.gfx")).unwrap(), prompt_movie::build(&original,&single).unwrap());
                    single.start_scheme = Scheme::Driving;
                    assert_eq!(fs::read(alt.path().join("driving.gfx")).unwrap(), prompt_movie::build(&original,&single).unwrap());
                }
            }
            let path = folder.path().to_owned();
            folder.close().unwrap();
            assert!(!path.exists());
        }
        assert_eq!(read_icons(&mut src).unwrap().0, stream);
    }
}
