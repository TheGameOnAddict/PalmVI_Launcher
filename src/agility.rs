use crate::{run, stage, Job};
use eframe::egui;
use object::{read::pe::PeFile64, Architecture, Object};
use serde_json::Value;
mod project;
use project::Package;
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::{Component, Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
};

const SDK: u32 = 620;
const DEFAULT_HASH: &str = "70a6d47d335b4a15180544c01a35b84474522a369dc582d85fe057313a3aeaa0";
fn sha256_matches(bytes: &[u8], expected: &str) -> bool {
    let hash = ring::digest::digest(&ring::digest::SHA256, bytes);
    expected.len() == 64
        && hash
            .as_ref()
            .iter()
            .zip(expected.as_bytes().chunks_exact(2))
            .all(|(&byte, hex)| {
                std::str::from_utf8(hex)
                    .ok()
                    .and_then(|v| u8::from_str_radix(v, 16).ok())
                    == Some(byte)
            })
}

fn pinned(dll: &[u8]) -> bool {
    sha256_matches(dll, DEFAULT_HASH)
}

fn download_package(version: &str) -> Result<Vec<u8>, String> {
    let url = format!("https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/{version}/microsoft.direct3d.d3d12.{version}.nupkg");
    let response = ureq::get(&url)
        .call()
        .map_err(|e| format!("Downloading Microsoft's Windows 10 runtime: {e}"))?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(64 << 20)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

struct Runtime {
    dll: Vec<u8>,
    license: Option<Vec<u8>>,
}

fn unpack(bytes: &[u8], pin: &Package) -> Result<Runtime, String> {
    if pin
        .archive_hash
        .as_ref()
        .is_some_and(|h| !sha256_matches(bytes, h))
    {
        return Err(format!(
            "Microsoft.Direct3D.D3D12 {} failed the project's package SHA-256 check.",
            pin.version
        ));
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut entry = |name: &str, limit: u64| -> Result<Vec<u8>, String> {
        let mut file = archive.by_name(name).map_err(|e| format!("{name}: {e}"))?;
        if file.size() > limit {
            return Err(format!("Oversize SDK package entry: {name}"));
        }
        let mut data = Vec::new();
        file.by_ref()
            .take(limit + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        if data.len() as u64 != file.size() {
            return Err(format!("Invalid SDK package entry: {name}"));
        }
        Ok(data)
    };
    let manifest = entry("Microsoft.Direct3D.D3D12.nuspec", 1 << 20)?;
    if !String::from_utf8_lossy(&manifest).contains(&format!("<version>{}</version>", pin.version))
    {
        return Err(format!(
            "The NuGet package does not declare version {}.",
            pin.version
        ));
    }
    let dll = entry("build/native/bin/x64/D3D12Core.dll", 32 << 20)?;
    if !matches_version(&dll, pin.sdk)
        || pin
            .core_hash
            .as_ref()
            .is_some_and(|h| !sha256_matches(&dll, h))
    {
        return Err(format!(
            "D3D12Core.dll from {} failed the x64 SDK version or DLL SHA-256 check.",
            pin.version
        ));
    }
    Ok(Runtime {
        dll,
        license: Some(entry("LICENSE.txt", 1 << 20)?),
    })
}

#[cfg(windows)]
pub(super) fn windows_10() -> Result<bool, String> {
    use windows::{
        core::w,
        Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ},
    };
    let mut buffer = [0u16; 32];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .ok()
        .map_err(|e| format!("Could not read the Windows build number: {e}"))?;
    }
    let end = buffer.iter().position(|n| *n == 0).unwrap_or(buffer.len());
    let build: u32 = String::from_utf16_lossy(&buffer[..end])
        .parse()
        .map_err(|_| "Invalid Windows build number")?;
    if build >= 22000 {
        return Ok(false);
    }
    let minimum_revision = match build {
        18363 => 1350,
        19041 | 19042 => 789,
        19043.. => return Ok(true),
        _ => return Err("This Windows build predates Direct3D 12 Agility support. Update Windows 10 and reinstall the project.".into()),
    };
    use windows::Win32::System::Registry::RRF_RT_REG_DWORD;
    let mut revision = 0u32;
    let mut bytes = 4;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("UBR"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut revision as *mut u32).cast()),
            Some(&mut bytes),
        )
        .ok()
        .map_err(|e| format!("Could not read the Windows update revision: {e}"))?;
    }
    if revision < minimum_revision {
        return Err(format!("Windows {build}.{revision} needs revision {minimum_revision} or later for D3D12 Agility. Update Windows and reinstall the project."));
    }
    Ok(true)
}

#[cfg(not(windows))]
pub(super) fn windows_10() -> Result<bool, String> {
    Ok(false)
}

pub(super) fn native_feature(metadata: &Value) -> bool {
    metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|pkg| pkg["name"] == "victory" && pkg["features"].get("agility").is_some())
}

// Limit the fallback to recognized VIctory workspaces with a Windows D3D12 renderer.
pub(super) fn compatible(metadata: &Value) -> bool {
    native_feature(metadata)
        || metadata["packages"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|pkg| {
                pkg["name"] == "victory-gpu"
                    && pkg["dependencies"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|dep| {
                            dep["features"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .any(|feature| feature == "Win32_Graphics_Direct3D12")
                        })
            })
}

#[derive(Debug, PartialEq)]
struct Declaration {
    version: u32,
    directory: PathBuf,
}

struct Exports<'a> {
    file: PeFile64<'a>,
    bytes: &'a [u8],
}

impl<'a> Exports<'a> {
    fn parse(bytes: &'a [u8]) -> Result<Self, String> {
        let file = PeFile64::parse(bytes).map_err(|e| e.to_string())?;
        if file.architecture() != Architecture::X86_64 {
            return Err("PalmVI's Agility runtime requires an x64 Windows executable.".into());
        }
        Ok(Self { file, bytes })
    }

    fn data(&self, rva: u32) -> Result<&'a [u8], String> {
        self.file
            .section_table()
            .pe_data_at(self.bytes, rva)
            .ok_or_else(|| "Invalid SDK export address".into())
    }

    fn symbol(&self, name: &[u8]) -> Result<Option<&'a [u8]>, String> {
        let Some(table) = self.file.export_table().map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        for (pointer, index) in table.name_iter() {
            if table
                .name_from_pointer(pointer)
                .map_err(|e| e.to_string())?
                == name
            {
                let target = table.target_by_index(index).map_err(|e| e.to_string())?;
                let object::read::pe::ExportTarget::Address(rva) = target else {
                    return Err("Expected a local D3D12 data export".into());
                };
                return self.data(rva).map(Some);
            }
        }
        Ok(None)
    }

    fn version(&self) -> Result<Option<u32>, String> {
        self.symbol(b"D3D12SDKVersion")?
            .map(|data| {
                let value = data.first_chunk().ok_or("Truncated D3D12SDKVersion")?;
                Ok(u32::from_le_bytes(*value))
            })
            .transpose()
    }

    fn declaration(&self) -> Result<Option<Declaration>, String> {
        match (self.version()?, self.symbol(b"D3D12SDKPath")?) {
            (None, None) => Ok(None),
            (Some(version), Some(path)) if version > 0 => {
                let address = u64::from_le_bytes(*path.first_chunk().ok_or("Truncated D3D12SDKPath")?);
                let rva = address.checked_sub(self.file.relative_address_base())
                    .and_then(|v| u32::try_from(v).ok()).ok_or("Invalid D3D12SDKPath pointer")?;
                let path = std::ffi::CStr::from_bytes_until_nul(self.data(rva)?)
                    .map_err(|_| "Unterminated D3D12SDKPath")?.to_str().map_err(|_| "Invalid D3D12SDKPath")?;
                Ok(Some(Declaration { version, directory: relative_directory(path)? }))
            }
            _ => Err("The executable has an incomplete Agility declaration. Its project must export both D3D12SDKVersion and D3D12SDKPath.".into()),
        }
    }
}

fn relative_directory(path: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(path.replace('\\', "/"));
    if path.as_os_str().is_empty()
        || !path.components().all(|component| match component {
            Component::CurDir => true,
            Component::Normal(name) => {
                let name = name.to_string_lossy();
                !name.contains(':') && !name.ends_with([' ', '.'])
            }
            _ => false,
        })
    {
        return Err("The project's D3D12SDKPath must be inside its executable folder.".into());
    }
    Ok(path)
}

fn runtime_folder(base: &Path, relative: &Path) -> Result<PathBuf, String> {
    let base = base.canonicalize().map_err(|e| e.to_string())?;
    let mut folder = base.clone();
    for component in relative.components() {
        if let Component::Normal(name) = component {
            folder.push(name);
            match fs::create_dir(&folder) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e.to_string()),
            }
            folder = folder.canonicalize().map_err(|e| e.to_string())?;
            if !folder.starts_with(&base) || !folder.is_dir() {
                return Err(
                    "The SDK folder points outside the build or is not a directory.".into(),
                );
            }
        }
    }
    Ok(folder)
}

fn save_atomic(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = tempfile::NamedTempFile::new_in(dest.parent().ok_or("No runtime directory")?)
        .map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.persist(dest)
        .map_err(|e| format!("Could not replace {}: {e}", dest.display()))?;
    Ok(())
}

fn matches_version(bytes: &[u8], version: u32) -> bool {
    Exports::parse(bytes).is_ok_and(|pe| {
        pe.file.kind() == object::ObjectKind::Dynamic
            && pe.version() == Ok(Some(version))
            && pe.symbol(b"D3D12GetInterface").is_ok_and(|s| s.is_some())
    })
}

fn nuget_packages() -> Option<PathBuf> {
    std::env::var_os("NUGET_PACKAGES")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(".nuget/packages"))
        })
        .map(|dir| dir.join("microsoft.direct3d.d3d12"))
}

fn local_nuget_runtime(sdk: u32, package: Option<&Package>) -> Option<(Runtime, String)> {
    let root = nuget_packages()?;
    let mut versions: Vec<_> = fs::read_dir(&root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if package.is_some_and(|p| p.version != name) {
                return None;
            }
            let parts: Vec<u32> = name
                .split('.')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?;
            (parts.len() == 3 && parts[1] == sdk).then_some((parts, entry.path()))
        })
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    versions.into_iter().find_map(|(_, dir)| {
        if let Some(pin) = package {
            let path = dir.join(format!("microsoft.direct3d.d3d12.{}.nupkg", pin.version));
            if let Some(runtime) = fs::read(path)
                .ok()
                .and_then(|bytes| unpack(&bytes, pin).ok())
            {
                return Some((runtime, format!("local NuGet {}", pin.version)));
            }
            pin.core_hash.as_ref()?;
        }
        let dll = fs::read(dir.join("build/native/bin/x64/D3D12Core.dll")).ok()?;
        if !matches_version(&dll, sdk)
            || package
                .and_then(|p| p.core_hash.as_ref())
                .is_some_and(|h| !sha256_matches(&dll, h))
        {
            return None;
        }
        Some((
            Runtime {
                dll,
                license: fs::read(dir.join("LICENSE.txt")).ok(),
            },
            dir.display().to_string(),
        ))
    })
}

fn package_runtime(pin: &Package, cache: &Path) -> Result<(Runtime, String), String> {
    let cached = cache.join(format!("microsoft.direct3d.d3d12.{}.nupkg", pin.version));
    if let Some(runtime) = fs::read(&cached)
        .ok()
        .and_then(|bytes| unpack(&bytes, pin).ok())
    {
        return Ok((runtime, format!("verified PalmVI cache ({})", pin.version)));
    }
    let bytes = download_package(&pin.version)?;
    let runtime = unpack(&bytes, pin)?;
    fs::create_dir_all(cache).map_err(|e| e.to_string())?;
    save_atomic(&cached, &bytes)?;
    Ok((runtime, format!("Microsoft NuGet ({})", pin.version)))
}

fn stage_runtime(
    exe: &Path,
    sdk: &Declaration,
    project_dirs: &[&Path],
    cache: &Path,
    pin: Option<&Package>,
) -> Result<String, String> {
    if let Some(pin) = pin {
        if pin.sdk != sdk.version {
            return Err(format!("The executable exports SDK {}, but the project pins Microsoft.Direct3D.D3D12 {}. Rebuild with matching Agility declarations.", sdk.version, pin.version));
        }
    }
    let dir = runtime_folder(
        exe.parent().ok_or("Missing executable directory")?,
        &sdk.directory,
    )?;
    let dest = dir.join("D3D12Core.dll");
    let default_package = Package::default_runtime();
    let package = pin.or_else(|| (sdk.version == SDK).then_some(&default_package));
    let require_default_hash = pin.is_none()
        && sdk.version == SDK
        && project_dirs
            .iter()
            .any(|dir| crate::nvidia_rt::supported(dir));
    let accepts = |dll: &[u8]| {
        matches_version(dll, sdk.version)
            && (!require_default_hash || pinned(dll))
            && pin.is_none_or(|p| p.core_hash.as_ref().is_some_and(|h| sha256_matches(dll, h)))
    };
    if fs::read(&dest).is_ok_and(|dll| accepts(&dll)) {
        return Ok(format!(
            "Verified existing SDK {} at {}",
            sdk.version,
            dest.display()
        ));
    }
    let supplied = std::env::var_os("VICTORY_D3D12_CORE")
        .map(PathBuf::from)
        .into_iter()
        .chain(
            project_dirs
                .iter()
                .flat_map(|dir| [dir.join("D3D12Core.dll"), dir.join("D3D12/D3D12Core.dll")]),
        )
        .find_map(|path| {
            let dll = fs::read(&path).ok()?;
            if !accepts(&dll) {
                return None;
            }
            let license = fs::read(path.with_file_name("microsoft-d3d12-license.txt")).ok();
            Some((Runtime { dll, license }, path.display().to_string()))
        });
    let (runtime, source) = if let Some(local) =
        supplied.or_else(|| local_nuget_runtime(sdk.version, package))
    {
        local
    } else if let Some(pin) = package {
        // Older PalmVI installations cached only the verified 1.620.2 DLL.
        let legacy = cache.join("1.620.2-x64/D3D12Core.dll");
        if let Some(dll) = (pin == &default_package)
            .then(|| fs::read(legacy).ok())
            .flatten()
            .filter(|dll| pinned(dll) && accepts(dll))
        {
            (
                Runtime { dll, license: None },
                "verified PalmVI cache (1.620.2)".to_owned(),
            )
        } else {
            package_runtime(pin, cache)?
        }
    } else {
        return Err(format!("This project declares Agility SDK {}. Install its matching x64 Microsoft.Direct3D.D3D12 NuGet package or place its D3D12Core.dll in {} and reinstall.", sdk.version, dir.display()));
    };
    if let Some(license) = runtime.license {
        save_atomic(&dir.join("microsoft-d3d12-license.txt"), &license)?;
    }
    save_atomic(&dest, &runtime.dll)?;
    Ok(format!(
        "Installed SDK {} from {source} at {}",
        sdk.version,
        dest.display()
    ))
}

fn inspect(exe: &Path) -> Result<Option<Declaration>, String> {
    let bytes = fs::read(exe).map_err(|e| format!("Could not read {}: {e}", exe.display()))?;
    Exports::parse(&bytes)?.declaration()
}

#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
fn relink(
    job: &Arc<Mutex<Job>>,
    ctx: &egui::Context,
    build: &Command,
    target: &Path,
    version: u32,
) -> Result<(), String> {
    let obj = target.join(format!("palmvi-agility-{version}.obj"));
    if version == SDK {
        let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/agility.obj"));
        if fs::read(&obj).ok().as_deref() != Some(bytes.as_slice()) {
            save_atomic(&obj, bytes)?;
        }
    } else {
        let scratch = tempfile::tempdir_in(target).map_err(|e| e.to_string())?;
        let source = scratch.path().join("agility.c");
        fs::write(&source, include_bytes!("../data/agility.c")).map_err(|e| e.to_string())?;
        let mut cl = find_msvc_tools::find("x86_64-pc-windows-msvc", "cl.exe")
            .unwrap_or_else(|| Command::new("cl.exe"));
        run(
            job,
            ctx,
            cl.current_dir(scratch.path())
                .args(["/nologo", "/c", "/Zl"])
                .arg(format!("/DPALMVI_AGILITY_VERSION={version}"))
                .arg("agility.c"),
        )?;
        save_atomic(
            &obj,
            &fs::read(scratch.path().join("agility.obj")).map_err(|e| e.to_string())?,
        )?;
    }
    // rustc applies the extra linker input to this binary only. Keep Cargo's
    // lockfile, diagnostics features, profile and upstream build scripts intact.
    let mut cmd = Command::new(build.get_program());
    for (key, value) in build.get_envs() {
        if let Some(value) = value {
            cmd.env(key, value);
        } else {
            cmd.env_remove(key);
        }
    }
    cmd.current_dir(build.get_current_dir().ok_or("Missing project directory")?)
        .arg("rustc")
        .args(
            build
                .get_args()
                .skip(1)
                .filter(|arg| *arg != "--message-format=json-render-diagnostics"),
        );
    if !build.get_args().any(|arg| arg == "--bin") {
        cmd.args(["--bin", "victory"]);
    }
    cmd.args(["--", "-C"])
        .arg(format!("link-arg={}", obj.display()));
    run(job, ctx, &mut cmd)
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")))]
fn relink(
    _: &Arc<Mutex<Job>>,
    _: &egui::Context,
    _: &Command,
    _: &Path,
    _: u32,
) -> Result<(), String> {
    Err("Adding SDK declarations requires the Windows x64 MSVC build of PalmVI.".into())
}

pub(super) fn configure(
    job: &Arc<Mutex<Job>>,
    ctx: &egui::Context,
    build: &Command,
    exe: &Path,
    target: &Path,
    repo: &Path,
) -> Result<(), String> {
    stage(job, ctx, "Checking Windows 10 Direct3D 12 support");
    let workspace = build.get_current_dir().ok_or("Missing project directory")?;
    let dirs = [workspace, repo];
    let pin = project::detect(&dirs)?;
    if let Some(pin) = &pin {
        job.lock().unwrap().log.push(format!(
            "Project requests Microsoft.Direct3D.D3D12 {}.",
            pin.version
        ));
    }
    let sdk = match inspect(exe)? {
        Some(sdk) => sdk,
        None => {
            stage(
                job,
                ctx,
                "Linking Windows 10 Agility support into victory.exe",
            );
            relink(job, ctx, build, target, pin.as_ref().map_or(SDK, |p| p.sdk))?;
            inspect(exe)?.ok_or("The linked executable still lacks the Agility SDK exports.")?
        }
    };
    let message = stage_runtime(
        exe,
        &sdk,
        &dirs,
        &crate::workspace().join("runtimes/agility"),
        pin.as_ref(),
    )?;
    job.lock().unwrap().log.push(message);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicting_project_and_executable_versions_preserve_installed_files() {
        let root = tempfile::tempdir().unwrap();
        let dest = root.path().join("D3D12Core.dll");
        fs::write(&dest, b"original").unwrap();
        let declared = Declaration {
            version: 614,
            directory: ".".into(),
        };
        assert!(stage_runtime(
            &root.path().join("fixture.exe"),
            &declared,
            &[],
            root.path(),
            Some(&Package::default_runtime())
        )
        .unwrap_err()
        .contains("exports SDK 614"));
        assert_eq!(fs::read(dest).unwrap(), b"original");
    }

    #[test]
    #[ignore = "requires a project with get-d3d12.ps1 and the corresponding Microsoft NuGet package"]
    fn installs_real_pinned_runtime_and_license_offline() {
        let repo = PathBuf::from(std::env::var_os("PALMVI_TEST_AGILITY_REPO").unwrap());
        let archive = fs::read(std::env::var_os("PALMVI_TEST_AGILITY_PACKAGE").unwrap()).unwrap();
        let pin = project::detect(&[&repo]).unwrap().unwrap();
        let check = unpack(&archive, &pin).unwrap();
        assert!(check.license.as_ref().is_some_and(|l| !l.is_empty()));
        let bogus = Some("ff".repeat(32));
        assert!(unpack(
            &archive,
            &Package {
                archive_hash: bogus.clone(),
                ..pin.clone()
            }
        )
        .err()
        .unwrap()
        .contains("package SHA-256"));
        assert!(unpack(
            &archive,
            &Package {
                core_hash: bogus,
                ..pin.clone()
            }
        )
        .err()
        .unwrap()
        .contains("DLL SHA-256"));
        let root = tempfile::tempdir().unwrap();
        let cached = root
            .path()
            .join(format!("microsoft.direct3d.d3d12.{}.nupkg", pin.version));
        fs::write(cached, archive).unwrap();
        let exe = root.path().join("fixture.exe");
        let sdk = Declaration {
            version: pin.sdk,
            directory: "D3D12".into(),
        };
        let install = || stage_runtime(&exe, &sdk, &[], root.path(), Some(&pin)).unwrap();
        install();
        assert_eq!(
            fs::read(root.path().join("D3D12/D3D12Core.dll")).unwrap(),
            check.dll
        );
        assert_eq!(
            fs::read(root.path().join("D3D12/microsoft-d3d12-license.txt")).unwrap(),
            check.license.unwrap()
        );
        assert!(install().contains("Verified existing"));
    }

    #[test]
    fn detects_renderer_and_native_feature_separately() {
        let plain = serde_json::json!({"packages":[{"name":"victory","features":{}}]});
        let native = serde_json::json!({"packages":[{"name":"victory","features":{"agility":[]}}]});
        let renderer = serde_json::json!({"packages":[{"name":"victory-gpu","dependencies":[{"features":["Win32_Graphics_Direct3D12"]}]}]});
        assert!(!compatible(&plain));
        assert!(compatible(&native) && native_feature(&native));
        assert!(compatible(&renderer) && !native_feature(&renderer));
    }

    #[test]
    fn sdk_paths_stay_inside_the_build() {
        for bad in [
            "",
            "../outside",
            r"D3D12\..\other",
            r"\\server\share",
            "C:/sdk",
            "/sdk",
            "D3D12:stream",
            "folder. ",
        ] {
            assert!(relative_directory(bad).is_err(), "{bad}");
        }
        assert_eq!(relative_directory(".").unwrap(), Path::new("."));
        assert_eq!(
            relative_directory(r".\D3D12\").unwrap().components().last(),
            Some(Component::Normal("D3D12".as_ref()))
        );
    }

    #[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
    #[test]
    fn verifies_real_player_exports_before_and_after_linking() {
        let root = tempfile::tempdir().unwrap();
        let workspace = root.path().join("nested");
        let src = workspace.join("src");
        fs::create_dir_all(src.join("bin")).unwrap();
        fs::create_dir(workspace.join(".cargo")).unwrap();
        fs::write(
            workspace.join(".cargo/config.toml"),
            "[build]\ntarget='x86_64-pc-windows-msvc'",
        )
        .unwrap();
        let target = root.path().join("build output");
        let profile = target.join("x86_64-pc-windows-msvc/debug");
        let exe = profile.join("victory.exe");
        fs::write(workspace.join("Cargo.toml"), "[package]\nname='victory'\nversion='0.0.1'\nedition='2021'\n[features]\ndiagnostics=[]\nagility=[]\n[lib]\ncrate-type=['cdylib']").unwrap();
        let main = r#"
            #[cfg(not(feature="diagnostics"))] compile_error!("Lost project flags");
            #[cfg(feature="agility")] #[no_mangle] pub static D3D12SDKVersion: u32 = 619;
            #[cfg(feature="agility")] #[no_mangle] pub static D3D12SDKPath: &u8 = &b".\0"[0];
            fn main() {}
        "#;
        fs::write(src.join("main.rs"), main).unwrap();
        fs::write(src.join("bin/helper.rs"), "fn main() {}").unwrap();
        fs::write(src.join("lib.rs"), "#[no_mangle] pub static D3D12SDKVersion: u32 = 619;\n#[no_mangle] pub extern \"C\" fn D3D12GetInterface() {}").unwrap();
        fs::write(
            workspace.join("build.rs"),
            r#"fn main() {
            if std::env::var_os("CARGO_FEATURE_AGILITY").is_some() {
                println!("cargo:rustc-link-arg-bin=victory=/EXPORT:D3D12SDKVersion,DATA");
                println!("cargo:rustc-link-arg-bin=victory=/EXPORT:D3D12SDKPath,DATA");
            }
        }"#,
        )
        .unwrap();
        let mut cargo = Command::new(env!("CARGO"));
        cargo
            .current_dir(crate::cargo_workspace(root.path()).unwrap())
            .args([
                "build",
                "--offline",
                "--features",
                "diagnostics",
                "--target-dir",
            ])
            .arg(&target);
        let job = Arc::new(Mutex::new(Job::default()));
        let ctx = egui::Context::default();
        let run_fixture = |build: &mut Command| {
            run(&job, &ctx, build)
                .unwrap_or_else(|e| panic!("{e}\n{}", job.lock().unwrap().log.preview()));
        };
        let artifacts = crate::cargo_artifacts(&job, &ctx, &mut cargo).unwrap();
        assert!(artifacts.iter().any(|a| a["executable"]
            .as_str()
            .is_some_and(|s| Path::new(s) == exe)));
        assert_eq!(inspect(&exe).unwrap(), None);
        relink(&job, &ctx, &cargo, &target, SDK).unwrap();
        let sdk = inspect(&exe).unwrap().unwrap();
        assert_eq!(sdk.version, SDK);
        assert_eq!(sdk.directory, Path::new(r".\D3D12"));
        assert_eq!(inspect(&profile.join("helper.exe")).unwrap(), None);
        assert_eq!(fs::read_to_string(src.join("main.rs")).unwrap(), main);

        // Optional offline smoke check using Microsoft's actual pinned redistributable.
        if let Some(core) = std::env::var_os("PALMVI_TEST_AGILITY_CORE") {
            let bytes = fs::read(core).unwrap();
            assert!(pinned(&bytes) && matches_version(&bytes, SDK));
            let cache = root.path().join("cache");
            fs::create_dir_all(cache.join("1.620.2-x64")).unwrap();
            fs::write(cache.join("1.620.2-x64/D3D12Core.dll"), &bytes).unwrap();
            stage_runtime(&exe, &sdk, &[root.path()], &cache, None).unwrap();
            assert_eq!(
                fs::read(profile.join("D3D12/D3D12Core.dll")).unwrap(),
                bytes
            );
        }

        relink(&job, &ctx, &cargo, &target, 614).unwrap();
        assert_eq!(inspect(&exe).unwrap().unwrap().version, 614);
        cargo.args(["--features", "agility"]);
        run_fixture(&mut cargo);
        let declared = inspect(&exe).unwrap().unwrap();
        assert_eq!(
            declared,
            Declaration {
                version: 619,
                directory: ".".into()
            }
        );
        let dll = fs::read(profile.join("victory.dll")).unwrap();
        assert!(matches_version(&dll, 619) && !matches_version(&dll, 620));
        fs::create_dir(root.path().join("D3D12")).unwrap();
        fs::write(root.path().join("D3D12/D3D12Core.dll"), &dll).unwrap();
        let cache = root.path().join("unused-cache");
        stage_runtime(&exe, &declared, &[&workspace, root.path()], &cache, None).unwrap();
        assert_eq!(fs::read(profile.join("D3D12Core.dll")).unwrap(), dll);
        assert!(stage_runtime(&exe, &declared, &[root.path()], &cache, None)
            .unwrap()
            .contains("Verified existing"));
        assert!(!cache.exists());
    }
}
