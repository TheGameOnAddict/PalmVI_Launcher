use std::{fs, io::{Cursor, Read}, path::{Path, PathBuf}, process::Command, time::Duration};

const REV: &str = "57b1946d1a72ef055766ac76f2145151ee53feb6";
const SOURCE_HASH: &str = "613e82e46b24bebcca578e773e61cfd84ce07b94482559bdaf43702bfed743cf";
const CORE_HASH: &str = "fa9bfcadee5bb047987620b440f5a7eeef998f0bcbb0e957b0ca5c242509603b";
const TABLE_HASH: &str = "4cf36d398780c4bc669eb61cebbcdf2d92eb7c75423119fa1d4561264198f4f7";
const CORE: &str = "shvi_core.dll";
const TABLE: &str = "natives/1794606036.json";
const MANIFEST: &str = "palmvi-input-manifest.json";
const CAMERA_CHANNEL: &str = include_str!("../../tools/camera-action/camera_channel.hpp");
const LOOK_ACTIONS: &str = include_str!("../../tools/camera-action/look_actions.hpp");
const MOUSE_SMOOTHING: &str = include_str!("../../tools/camera-action/mouse_smoothing.hpp");
const WORLD_ROTATION: &str = include_str!("../../tools/camera-action/world_rotation.hpp");
const DIRECT_VIEW: &str = include_str!("../../tools/camera-action/direct_view.cpp");
const SEAT_PROBE: &str = include_str!("../../tools/seat-probe/seat_probe.cpp");
const PLUGINS: [(&str, &str); 2] = [
    ("PalmVI-Camera-Action", include_str!("../../tools/camera-action/camera_action.cpp")),
    ("PalmVI-Seat-Probe", SEAT_PROBE),
];

fn hash(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes).as_ref().iter().map(|b|format!("{b:02x}")).collect()
}

fn read_hash(path: &Path) -> Result<String, String> {
    fs::read(path).map(|b| hash(&b)).map_err(|e| format!("{}: {e}", path.display()))
}

fn download(url: &str, expected: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    ureq::get(url).timeout(Duration::from_secs(60)).call().map_err(|e| e.to_string())?
        .into_reader().take(4 * 1024 * 1024).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if hash(&bytes) != expected { return Err("Input runtime download failed its SHA-256 check.".into()); }
    Ok(bytes)
}

fn run(title: &str, cmd: &mut Command) -> Result<(), String> {
    crate::hide_window(cmd);
    let output = cmd.output().map_err(|e| format!("{title}: {e}"))?;
    if output.status.success() { return Ok(()); }
    let detail = format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    let tail: Vec<_> = detail.lines().rev().take(8).collect();
    Err(format!("{title}: {}\n{}", output.status, tail.into_iter().rev().collect::<Vec<_>>().join("\n")))
}

fn cmake() -> PathBuf {
    if let Some(cl) = find_msvc_tools::find("x86_64-pc-windows-msvc", "cl.exe") {
        for ancestor in Path::new(cl.get_program()).ancestors() {
            let cmake = ancestor.join("Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin/cmake.exe");
            if cmake.is_file() { return cmake; }
        }
    }
    "cmake.exe".into()
}

fn prebuilt_core() -> Result<Vec<u8>, String> {
    let archive = download("https://nightly.link/modpapi/scripthook-vi/actions/artifacts/15213133843.zip",
        "e42eb1b099b83af08a087d57a9ab8e6a5cdbf17292a3953639536838ca270e32")?;
    let mut zip = zip::ZipArchive::new(Cursor::new(archive)).map_err(|e|e.to_string())?;
    let mut bytes = Vec::new();
    zip.by_name("game/shvi/shvi_core.dll").map_err(|e|e.to_string())?.read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if hash(&bytes) != CORE_HASH { return Err("Unexpected SDK runtime checksum.".into()); }
    Ok(bytes)
}

fn unpack_sdk(scratch: &Path) -> Result<PathBuf, String> {
    let bytes = download(&format!("https://codeload.github.com/modpapi/scripthook-vi/zip/{REV}"), SOURCE_HASH)?;
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e|e.to_string())?;
    zip.extract(scratch).map_err(|e|e.to_string())?;
    let folder = PathBuf::from(format!("scripthook-vi-{REV}"));
    let header = scratch.join(&folder).join("sdk/include/shvi/natives_full.hpp");
    if !header.is_file() {
        return Err(format!("The pinned input SDK is missing its header: {}", header.display()));
    }
    // cl.exe does not resolve verbatim Windows paths passed to /I. Use an
    // include directory relative to the compiler's working directory.
    Ok(folder)
}

pub(super) fn view_variable() -> String {
    let revision = hash(format!("{REV}{CAMERA_CHANNEL}{LOOK_ACTIONS}{MOUSE_SMOOTHING}{WORLD_ROTATION}{DIRECT_VIEW}").as_bytes());
    format!("PALMVI_DIRECT_VIEW_{}", &revision[..16])
}

pub(super) fn ensure_direct_view(host: &Path) -> Result<(), String> {
    let variable = view_variable();
    let plugins = host.join("plugins");
    let name = format!("PalmVI-{}.asi", variable.to_ascii_lowercase());
    let dest = plugins.join(&name);
    if dest.is_file() { return Ok(()); }
    let scratch = tempfile::tempdir().map_err(|e|e.to_string())?;
    let sdk = unpack_sdk(scratch.path())?;
    fs::write(scratch.path().join("camera_channel.hpp"), CAMERA_CHANNEL).map_err(|e|e.to_string())?;
    fs::write(scratch.path().join("look_actions.hpp"), LOOK_ACTIONS).map_err(|e|e.to_string())?;
    fs::write(scratch.path().join("world_rotation.hpp"), WORLD_ROTATION).map_err(|e|e.to_string())?;
    fs::write(scratch.path().join("mouse_smoothing.hpp"), MOUSE_SMOOTHING).map_err(|e| e.to_string())?;
    let cpp = format!("#define PALMVI_VIEW_VARIABLE L\"{variable}\"\n{DIRECT_VIEW}");
    compile_plugin(scratch.path(), &sdk, &dest, &cpp)
}

pub(super) fn ensure_seat_v2(host: &Path) -> Result<(), String> {
    let variable = seat_variable();
    let dest = host.join("plugins").join(format!("PalmVI-{}.asi", variable.to_ascii_lowercase()));
    if dest.is_file() { return Ok(()); }
    let scratch = tempfile::tempdir().map_err(|e|e.to_string())?;
    let sdk = unpack_sdk(scratch.path())?;
    let cpp = format!("#define PALMVI_SEAT_ENV L\"{variable}\"\n{SEAT_PROBE}");
    compile_plugin(scratch.path(), &sdk, &dest, &cpp)
}

pub(crate) fn seat_variable() -> String {
    let revision = hash(format!("{REV}{SEAT_PROBE}").as_bytes());
    format!("PALMVI_SEAT_V2_{}", &revision[..16])
}

fn compile_plugin(scratch: &Path, sdk: &Path, dest: &Path, cpp: &str) -> Result<(), String> {
    fs::write(scratch.join("plugin.cpp"), cpp).map_err(|e|e.to_string())?;
    let mut cl = find_msvc_tools::find("x86_64-pc-windows-msvc","cl.exe")
        .ok_or("Install the x64 Visual C++ build tools to build the input plugin.")?;
    run("Build input plugin", cl.current_dir(scratch)
        .args(["/nologo","/std:c++20","/EHsc","/O2","/MT","/LD","/I"]).arg(sdk.join("sdk/include"))
        .args(["plugin.cpp","/link","/OUT:plugin.asi"]))?;
    // The game may be on a different volume from TEMP. Publish the completed
    // plugin from a staging file on the destination volume.
    let mut compiled = fs::File::open(scratch.join("plugin.asi")).map_err(|e|e.to_string())?;
    let mut staged = tempfile::NamedTempFile::new_in(dest.parent().ok_or("Missing plugin folder")?).map_err(|e|e.to_string())?;
    std::io::copy(&mut compiled, staged.as_file_mut()).map_err(|e|e.to_string())?;
    match staged.persist_noclobber(dest) {
        Ok(_) => Ok(()),
        Err(_) if dest.is_file() => Ok(()),
        Err(e) => Err(format!("Installing input plugin: {e}")),
    }
}

fn prepare(dir: &Path) -> Result<(), String> {
    let scratch = tempfile::tempdir().map_err(|e|e.to_string())?;
    let sdk = unpack_sdk(scratch.path())?;
    let source = scratch.path().join(&sdk);
    fs::write(scratch.path().join("camera_channel.hpp"), CAMERA_CHANNEL).map_err(|e|e.to_string())?;
    fs::write(scratch.path().join("look_actions.hpp"), LOOK_ACTIONS).map_err(|e|e.to_string())?;
    let table = source.join("nativedb/db/1794606036/native_table_full.json");
    if read_hash(&table)? != TABLE_HASH { return Err("Unexpected SDK native table.".into()); }
    fs::create_dir(dir.join("natives")).and_then(|_|fs::copy(table, dir.join(TABLE))).map_err(|e|e.to_string())?;
    match prebuilt_core() {
        Ok(core) => fs::write(dir.join(CORE), core).map_err(|e|e.to_string())?,
        Err(download_error) => {
            // Upstream CI artifacts expire. Build the same pinned revision if needed.
            let build = scratch.path().join("build");
            let cmake = cmake();
            run("Configure the input runtime from source", Command::new(&cmake).arg("-S").arg(&source)
                .arg("-B").arg(&build).args(["-A", "x64"])).map_err(|e|format!("{download_error}\n{e}"))?;
            run("Compile the input runtime", Command::new(cmake).arg("--build").arg(&build)
                .args(["--config","Release","--target","shvi_core","--parallel","2"]))?;
            fs::copy(build.join("Release").join(CORE), dir.join(CORE)).map_err(|e|e.to_string())?;
        }
    }
    let plugins = dir.join("plugins");
    fs::create_dir(&plugins).map_err(|e|e.to_string())?;
    for (name, code) in PLUGINS {
        let file = format!("{name}.cpp");
        fs::write(scratch.path().join(&file), code).map_err(|e|e.to_string())?;
        let mut cl = find_msvc_tools::find("x86_64-pc-windows-msvc","cl.exe")
            .ok_or("Install the x64 Visual C++ build tools from PalmVI Settings to build the input plugins.")?;
        run(name, cl.current_dir(scratch.path()).args(["/nologo","/std:c++20","/EHsc","/O2","/MT","/LD","/I"])
            .arg(sdk.join("sdk/include")).arg(file).arg("/link")
            .arg(format!("/OUT:{name}.asi")))?;
        fs::copy(scratch.path().join(format!("{name}.asi")), plugins.join(format!("{name}.asi")))
            .map_err(|e|e.to_string())?;
    }
    fs::write(dir.join("overlay.off"), []).map_err(|e|e.to_string())?;
    fs::copy(source.join("nativedb/README.md"),dir.join("NativeDB-attribution.md")).map_err(|e|e.to_string())?;
    fs::copy(source.join("nativedb/db/LICENSE"),dir.join("NativeDB-license.txt")).map_err(|e|e.to_string())?;
    let hashes = installed_hashes(dir)?;
    fs::write(dir.join(MANIFEST), serde_json::to_vec(&hashes).map_err(|e|e.to_string())?).map_err(|e|e.to_string())
}

fn installed_hashes(dir: &Path) -> Result<Vec<String>, String> {
    let mut hashes = vec![read_hash(&dir.join(CORE))?, read_hash(&dir.join(TABLE))?];
    for (name, _) in PLUGINS { hashes.push(read_hash(&dir.join(format!("plugins/{name}.asi")))?); }
    Ok(hashes)
}

pub(super) fn ensure(dest: &Path) -> Result<(), String> {
    if !dest.try_exists().map_err(|e| e.to_string())? {
        let staging = tempfile::tempdir_in(dest.parent().ok_or("Missing title directory")?).map_err(|e|e.to_string())?;
        prepare(staging.path())?;
        if let Err(e) = fs::rename(staging.path(), dest) {
            if !dest.is_dir() { return Err(format!("Saving input runtime: {e}")); }
        }
    }
    if dest.join(MANIFEST).try_exists().map_err(|e|e.to_string())? {
        let bytes = fs::read(dest.join(MANIFEST)).map_err(|e|e.to_string())?;
        let expected: Vec<String> = serde_json::from_slice(&bytes).map_err(|e|e.to_string())?;
        let actual = installed_hashes(dest)?;
        if actual != expected || actual[1] != TABLE_HASH { return Err("Existing PalmVI runtime changed. Setup preserved the installed files.".into()); }
    } else if read_hash(&dest.join(CORE))? != CORE_HASH {
        return Err("A different ScriptHook runtime is already present in this game folder. PalmVI preserved it.".into());
    }
    Ok(())
}

pub(crate) fn verify_setup(existing_host: Option<&Path>) -> Result<(), String> {
    let scratch = tempfile::tempdir().map_err(|e|e.to_string())?;
    let title = scratch.path().join("Camera setup test").join(crate::EXE_NAME);
    fs::create_dir(title.parent().unwrap()).map_err(|e|e.to_string())?;
    fs::write(&title, []).map_err(|e|e.to_string())?;
    let mut command = Command::new("victory.exe");
    command.arg("play").arg(&title);
    let dest = super::camera_actions::host_directory(&command)?;
    if let Some(source) = existing_host {
        // Reproduce an upgrade in the scratch directory. Copy only the installed
        // runtime inputs, so the comparison plugin must build from this launcher.
        fs::create_dir_all(dest.join("natives")).map_err(|e|e.to_string())?;
        fs::create_dir(dest.join("plugins")).map_err(|e|e.to_string())?;
        let mut files = vec![PathBuf::from(CORE), PathBuf::from(TABLE)];
        if source.join(MANIFEST).is_file() { files.push(PathBuf::from(MANIFEST)); }
        for (name, _) in PLUGINS { files.push(PathBuf::from(format!("plugins/{name}.asi"))); }
        for file in files {
            fs::copy(source.join(&file), dest.join(&file))
                .map_err(|e| format!("Cannot stage {} for verification: {e}", file.display()))?;
        }
    }
    ensure(&dest)?;
    ensure(&dest)?;
    ensure_direct_view(&dest)?;
    ensure_direct_view(&dest)?;
    ensure_seat_v2(&dest)?;
    ensure_seat_v2(&dest)?;
    println!("Verified the input runtime, native table, camera, comparison and seat plugins, and repeat setup.");
    Ok(())
}
