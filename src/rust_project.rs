use crate::{hide_window, tools};
use serde_json::Value;
use std::path::Path;

pub fn metadata(workspace: &Path) -> Result<Value, String> {
    let mut command = tools::cargo();
    command
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(workspace);
    hide_window(&mut command);
    let output = command
        .output()
        .map_err(|error| format!("Could not run Cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Could not read Cargo metadata: {error}"))
}

fn binaries(package: &Value) -> impl Iterator<Item = &str> {
    package["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|target| {
            target["kind"]
                .as_array()?
                .iter()
                .any(|kind| kind == "bin")
                .then(|| target["name"].as_str())
                .flatten()
        })
}

pub fn victory_binary<'a>(workspace: &Path, metadata: &'a Value, from_catalog: bool) -> Option<&'a str> {
    let packages = metadata["packages"].as_array()?;
    if crate::darner::supported(workspace) {
        return packages.iter().find(|pkg| pkg["name"] == "darner")
            .and_then(|package| binaries(package).find(|name| *name == "darner"));
    }
    if !(from_catalog || ["apps/victory", "crates/victory", "victory"]
            .iter()
            .any(|path| workspace.join(path).join("Cargo.toml").is_file())
            || packages.iter().any(|package| {
                package["name"] == "victory-hle" || package["name"] == "victory-loader"
            })) { return None; }
    let package = packages.iter().find(|pkg| pkg["name"] == "victory")?;
    if let Some(name) = binaries(package).find(|name| *name == "victory") { return Some(name); }
    // Forks can rename the binary while retaining the VIctory package and its main entry.
    let main = Path::new(package["manifest_path"].as_str()?).parent()?.join("src/main.rs");
    package["targets"].as_array()?.iter().find_map(|target| {
        let is_main_bin = target["kind"].as_array()?.iter().any(|kind| kind == "bin")
            && Path::new(target["src_path"].as_str()?) == main;
        is_main_bin.then(|| target["name"].as_str()).flatten()
    })
}

#[cfg(test)]
#[test]
fn selects_a_renamed_victory_main_and_excludes_helper_bins() {
    let mut metadata = serde_json::json!({"packages":[
        {"name":"victory-hle"},
        {"name":"victory","manifest_path":"fixture/apps/victory/Cargo.toml","targets":[
            {"kind":["bin"],"name":"helper","src_path":"fixture/apps/victory/src/bin/helper.rs"},
            {"kind":["bin"],"name":"hotscarlett","src_path":"fixture/apps/victory/src/main.rs"}
        ]}
    ]});
    let root = Path::new("fixture");
    assert_eq!(victory_binary(root, &metadata, false), Some("hotscarlett"));
    metadata["packages"][1]["targets"].as_array_mut().unwrap().pop();
    assert_eq!(victory_binary(root, &metadata, false), None);
}

pub fn select_executable<'a>(metadata: &Value, artifacts: &'a [Value]) -> Option<&'a str> {
    let packages = metadata["packages"].as_array()?;
    let defaults = metadata["workspace_default_members"].as_array()?;
    artifacts
        .iter()
        .filter_map(|artifact| {
            let id = &artifact["package_id"];
            let package = packages.iter().find(|package| package["id"] == *id)?;
            let name = artifact["target"]["name"].as_str()?;
            if !binaries(package).any(|bin| bin == name) {
                return None;
            }
            let executable = artifact["executable"].as_str()?;
            Some((
                !defaults.contains(id),
                package["default_run"] != name,
                package["name"] != name,
                name,
                executable,
            ))
        })
        .min()
        .map(|(_, _, _, _, executable)| executable)
}

#[cfg(test)]
#[test]
fn chooses_default_run_from_workspace_artifacts() {
    let metadata = serde_json::json!({
        "workspace_default_members": ["app"],
        "packages": [
            {"id": "app", "name": "app", "default_run": "runner", "targets": [
                {"name": "app", "kind": ["bin"]}, {"name": "runner", "kind": ["bin"]}
            ]},
            {"id": "helper", "name": "helper", "targets": [{"name": "helper", "kind": ["bin"]}]}
        ]
    });
    let artifacts = [
        serde_json::json!({"package_id": "helper", "target": {"name": "helper"}, "executable": "helper.exe"}),
        serde_json::json!({"package_id": "app", "target": {"name": "app"}, "executable": "app.exe"}),
        serde_json::json!({"package_id": "app", "target": {"name": "runner"}, "executable": "runner.exe"}),
    ];
    assert_eq!(select_executable(&metadata, &artifacts), Some("runner.exe"));
    assert_eq!(select_executable(&metadata, &[]), None);
}
