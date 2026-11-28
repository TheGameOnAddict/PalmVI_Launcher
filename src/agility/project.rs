use std::{fs, io::ErrorKind, path::Path};

/// A literal Microsoft package version and optional checksums from a project's fetch script.
/// Read these as data. Package and core hashes refer to different files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Package {
    pub version: String,
    pub sdk: u32,
    pub core_hash: Option<String>,
    pub archive_hash: Option<String>,
}

impl Package {
    pub fn default_runtime() -> Self {
        Self {
            version: "1.620.2".into(),
            sdk: super::SDK,
            core_hash: Some(super::DEFAULT_HASH.into()),
            archive_hash: None,
        }
    }
}

fn assign(slot: &mut Option<String>, value: String) -> Result<(), String> {
    if slot.as_ref().is_some_and(|old| *old != value) {
        return Err("Conflicting Agility SDK pins in the project's fetch scripts.".into());
    }
    *slot = Some(value);
    Ok(())
}

fn parse(script: &str) -> Result<Option<Package>, String> {
    let script = script.to_ascii_lowercase();
    if !script.contains("microsoft.direct3d.d3d12") || !script.contains("d3d12core.dll") {
        return Ok(None);
    }
    let (mut version, mut core_hash, mut archive_hash) = (None, None, None);
    for line in script.lines() {
        let Some((lhs, rhs)) = line.trim().split_once('=') else {
            continue;
        };
        let name = lhs
            .trim()
            .strip_prefix("[string]")
            .unwrap_or(lhs.trim())
            .trim();
        let rhs = rhs.trim_start();
        let Some(quote @ ('\'' | '"')) = rhs.chars().next() else {
            continue;
        };
        let Some((value, tail)) = rhs[1..].split_once(quote) else {
            continue;
        };
        let tail = tail.trim_start_matches([',', ')', ';', ' ', '\t']);
        if !tail.is_empty() && !tail.starts_with('#') {
            continue;
        }
        match name {
            "$version" | "$sdkversion" | "$agilityversion" => {
                // Computed script values cannot safely identify an exact NuGet package.
                if !value.starts_with('$') {
                    assign(&mut version, value.to_owned())?;
                }
            }
            "$core" | "$corehash" | "$core_sha256" | "$dllhash" | "$package" | "$packagehash"
            | "$package_sha256" => {
                if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
                    let slot = if name.starts_with("$package") {
                        &mut archive_hash
                    } else {
                        &mut core_hash
                    };
                    assign(slot, value.to_owned())?;
                } else if name.contains("hash")
                    || name.contains("sha256")
                    || value.len() == 64
                    || (value.len() >= 32 && value.bytes().all(|b| b.is_ascii_hexdigit()))
                {
                    return Err(format!(
                        "Invalid literal SHA-256 for {name} in the Agility fetch script."
                    ));
                }
            }
            _ => {}
        }
    }
    let Some(version) = version else {
        return Ok(None);
    };
    let parts: Vec<_> = version.split('.').collect();
    if parts.len() != 3
        || parts[0] != "1"
        || !parts
            .iter()
            .all(|p| p.parse::<u32>().is_ok_and(|n| n.to_string() == *p))
    {
        return Err(format!("Unsupported Microsoft.Direct3D.D3D12 project pin {version:?}. Expected a stable 1.x.y package version."));
    }
    let sdk = parts[1].parse().unwrap();
    if sdk == 0 {
        return Err("Invalid zero Agility SDK version.".into());
    }
    Ok(Some(Package {
        version,
        sdk,
        core_hash,
        archive_hash,
    }))
}

pub(super) fn detect(dirs: &[&Path]) -> Result<Option<Package>, String> {
    let mut found = None;
    for (index, dir) in dirs.iter().enumerate() {
        if dirs[..index].contains(dir) {
            continue;
        }
        for name in [
            "scripts/get-d3d12.ps1",
            "get-d3d12.ps1",
            "scripts/get-agility.ps1",
            "get-agility.ps1",
        ] {
            let path = dir.join(name);
            let script = match fs::read_to_string(&path) {
                Ok(script) => script,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("Reading {}: {e}", path.display())),
            };
            if let Some(pkg) = parse(&script).map_err(|e| format!("{}: {e}", path.display()))? {
                if found.as_ref().is_some_and(|old| old != &pkg) {
                    return Err(
                        "The workspace and repository specify conflicting Agility runtime pins."
                            .into(),
                    );
                }
                found = Some(pkg);
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_hashes_stay_attached_to_their_own_files_in_either_order() {
        let package_hash = "ab".repeat(32);
        let dll_hash = "cd".repeat(32);
        let assignments = [
            format!("$package = '{package_hash}'"),
            format!("$core = '{dll_hash}'"),
        ];
        for (first, second) in [
            (&assignments[0], &assignments[1]),
            (&assignments[1], &assignments[0]),
        ] {
            let text = format!("# Microsoft.Direct3D.D3D12 D3D12Core.dll\n[string]$Version = '1.614.1',\n{first}\n{second}\n$layers = '{}'\n", "ef".repeat(32));
            let pkg = parse(&text).unwrap().unwrap();
            assert_eq!(pkg.sdk, 614);
            assert_eq!(pkg.core_hash.as_ref(), Some(&dll_hash));
            assert_eq!(pkg.archive_hash.as_ref(), Some(&package_hash));
            assert!(parse(&text.replace("1.614.1", "../614")).is_err());
            assert!(parse(&text.replace(&dll_hash, &dll_hash[..63])).is_err());
        }
    }
}
