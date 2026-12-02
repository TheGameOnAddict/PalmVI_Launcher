use super::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Switches = BTreeMap<String, String>;

fn read_small(path: PathBuf) -> String {
    use std::io::Read;
    let mut text = String::new();
    if let Ok(file) = std::fs::File::open(path) {
        if file.take(512 * 1024 + 1).read_to_string(&mut text).is_ok() && text.len() <= 512 * 1024 {
            return text;
        }
    }
    String::new()
}

fn switch_map(text: &str) -> Switches {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.trim().into(), v.trim().into()))
        .collect()
}

fn edit_switch(text: &mut String, key: &str, value: Option<&str>) {
    let mut lines: Vec<_> = text
        .lines()
        .filter(|line| !line.split_once('=').is_some_and(|(k, _)| k.trim() == key))
        .map(String::from)
        .collect();
    if let Some(value) = value {
        lines.push(format!("{key}={value}"));
    }
    *text = lines.join("\n");
}

fn vendor_section(readme: &str, vendor: &str) -> Switches {
    let mut result = Switches::new();
    let mut section_depth = 0;
    let mut powershell = false;
    let mut fenced = false;
    for line in readme.lines().map(str::trim) {
        if line.starts_with("```") {
            fenced = !fenced;
            powershell = fenced
                && ["```powershell", "```ps1", "```pwsh"]
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(line));
        } else if !fenced && line.starts_with('#') {
            let title = line.trim_start_matches('#');
            let depth = line.len() - title.len();
            if depth > 6 || !title.starts_with(' ') {
                continue;
            }
            if depth <= section_depth {
                section_depth = 0;
            }
            let words: Vec<_> = title.split_ascii_whitespace().collect();
            let other_vendor = words.iter().any(|w| {
                ["AMD", "NVIDIA", "Intel"]
                    .iter()
                    .any(|v| !v.eq_ignore_ascii_case(vendor) && v.eq_ignore_ascii_case(w))
            });
            if other_vendor {
                section_depth = 0;
            } else if depth >= 2 && words.iter().any(|w| w.eq_ignore_ascii_case(vendor)) {
                section_depth = depth;
            }
        } else if section_depth > 0 && powershell {
            if let Some((key, value)) = line.strip_prefix("$env:").and_then(|l| l.split_once('=')) {
                let key = key.trim();
                let v = value.trim().trim_matches(['\'', '"']);
                if tuning_key(key)
                    && v.len() <= 40
                    && !v.is_empty()
                    && v.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                {
                    result.insert(key.into(), v.into());
                }
            }
        }
    }
    result
}

fn tuning_key(key: &str) -> bool {
    key.starts_with("VICTORY_")
        && key
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && !key.ends_with("_DIR")
        && !key.ends_with("_FILE")
        && !key.starts_with("VICTORY_KEY_")
        && !matches!(key, "VICTORY_CONFIG" | "VICTORY_LOG")
}

#[derive(Clone, Default)]
struct Capabilities {
    keys: Vec<(String, String, u8)>,
    dlss: bool,
    fsr: bool,
    settings: Switches,
    source: String,
    native_defaults: Switches,
    run_defaults: Switches,
    native: bool,
}
impl Capabilities {
    fn read(root: &Path, vendor: &str) -> Self {
        let darner = crate::darner::supported(root);
        let cli = read_small(root.join(if darner { "apps/darner/src/main.rs" } else { "apps/victory/src/main.rs" }));
        let mut caps = Self {
            dlss: cli.contains("Command::GetDlss") || crate::nvidia_rt::supported(root),
            fsr: cli.contains("Command::GetFsr"),
            ..Self::default()
        };
        let source = read_small(root.join("crates/victory-gpu/src/keybinds.rs"));
        for row in source
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("Bind {"))
        {
            let quoted = |prefix| {
                row.split_once(prefix)
                    .and_then(|(_, tail)| tail.split('"').next())
            };
            let Some(var) = quoted("var: \"").filter(|v| {
                v.starts_with("VICTORY_KEY_")
                    && v.bytes()
                        .all(|b| b.is_ascii_uppercase() || b == b'_' || b.is_ascii_digit())
            }) else {
                continue;
            };
            let Some(label) = quoted("label: \"KEY: ") else {
                continue;
            };
            let value = row
                .split_once("default: ")
                .and_then(|(_, v)| v.split_whitespace().next())
                .unwrap_or("")
                .trim_end_matches([',', '}']);
            let key = if let Some(hex) = value.strip_prefix("0x") {
                u8::from_str_radix(hex, 16).ok()
            } else {
                value
                    .strip_prefix("b'")
                    .and_then(|v| v.strip_suffix('\''))
                    .and_then(|v| {
                        if v.len() == 1 {
                            Some(v.as_bytes()[0])
                        } else {
                            None
                        }
                    })
            };
            if let Some(key) = key {
                caps.keys.push((var.into(), label.into(), key));
            }
        }
        let native = crate::nvidia_rt::supported(root);
        caps.native = darner || native || crate::nvidia_rt::has_overlay_player(root);
        if !caps.native {
            caps.run_defaults = crate::detect_launch_env(root).into_iter().collect();
        }
        if native {
            caps.native_defaults =
                crate::nvidia_rt::fast_switches(&read_small(root.join("PLAY.cmd")))
                    .unwrap_or_default();
        }
        if vendor.is_empty() {
            return caps;
        }
        caps.settings = vendor_section(&read_small(root.join("README.md")), vendor);
        if !caps.settings.is_empty() {
            caps.source = format!("README.md · {vendor} section");
        }
        let filename = format!("play-{}.ps1", vendor.to_ascii_lowercase());
        if let Ok((text, _)) =
            crate::script_preset::parse(&read_small(root.join("scripts").join(&filename)))
        {
            let mut script = switch_map(&text);
            script.retain(|k, _| tuning_key(k));
            if !script.is_empty() {
                caps.settings = script;
                caps.source = filename;
            }
        }
        if caps.settings.is_empty() && native && vendor == "NVIDIA" {
            caps.settings = caps.native_defaults.clone();
            caps.source = "PLAY.cmd · Fast tuning".into();
        }
        caps
    }
}

fn capabilities(ui: &Ui, p: &Project, revision: Option<&str>, vendor: &str) -> Capabilities {
    let root = crate::project_script_root(p);
    let id = ui.make_persistent_id(("project-capabilities", &root, revision, vendor));
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_insert_with(id, || Capabilities::read(&root, vendor))
            .clone()
    })
}

pub(super) fn key_name(key: u8) -> String {
    match key {
        b'A'..=b'Z' | b'0'..=b'9' => (key as char).to_string(),
        8 => "Backspace".into(),
        9 => "Tab".into(),
        13 => "Enter".into(),
        27 => "Esc".into(),
        32 => "Space".into(),
        37 => "Left arrow".into(),
        38 => "Up arrow".into(),
        39 => "Right arrow".into(),
        40 => "Down arrow".into(),
        0xa0 => "Left Shift".into(),
        0xa1 => "Right Shift".into(),
        0xa2 => "Left Ctrl".into(),
        0xa3 => "Right Ctrl".into(),
        _ => format!("0x{key:02X}"),
    }
}

impl App {
    pub(super) fn project_checklist(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        p: &Project,
        installed: bool,
        busy: bool,
    ) {
        ui.strong("Setup checklist");
        if p.is_git() {
            self.build_tools_status(ui, ctx);
        }
        if installed {
            note(ui, "Project installed");
        } else if p.is_git() {
            if theme::small(
                ui,
                Look::Secondary,
                Some(glyph::DOWNLOAD),
                "Install project",
                !busy,
            )
            .clicked()
            {
                self.start(ctx, p.clone(), Kind::Install);
            }
        } else {
            note(ui, "Project executable missing");
        }
        if !p.runs_standalone() {
            ui.horizontal_wrapped(|ui| {
                if self.files_ok() {
                    note(ui, "Game files ready");
                } else {
                    note(ui, "Game files needed");
                    if ui.button("Choose game folder").clicked() {
                        self.pick_game_folder();
                    }
                }
            });
        }
        if !installed || p.runs_standalone() {
            return;
        }
        let revision = self.state_of(&p.repo).and_then(|s| s.built);
        let caps = capabilities(ui, p, revision.as_deref(), "");
        let Ok(exe) = crate::project_exe(p) else {
            return;
        };
        let Some(here) = exe.parent() else { return };
        let root = crate::project_script_root(p);
        let darner = crate::darner::supported(&root);
        for (available, kind, label, variable, shared, local, files) in [
            (
                caps.dlss,
                Kind::InstallDlss,
                "NVIDIA DLSS",
                "VICTORY_STREAMLINE_DIR",
                "nvidia-sdk/Streamline/bin/x64",
                "nvidia-sdk/Streamline/bin/x64",
                &["sl.interposer.dll"][..],
            ),
            (
                caps.fsr,
                Kind::InstallFsr,
                "AMD FSR",
                "VICTORY_FIDELITYFX_DIR",
                "amd-fidelityfx",
                "amd-sdk/FidelityFX/bin",
                &[
                    "amd_fidelityfx_loader_dx12.dll",
                    "amd_fidelityfx_framegeneration_dx12.dll",
                ][..],
            ),
        ] {
            if !available {
                continue;
            }
            let mut candidates = vec![here.to_owned(), here.join(local), root.join(local)];
            if kind == Kind::InstallFsr {
                candidates.push(here.join("fidelityfx"));
            }
            let darner_variable = if kind == Kind::InstallFsr { "DARNER_FIDELITYFX_DIR" } else { "DARNER_STREAMLINE_DIR" };
            if let Some(path) = std::env::var_os(if darner { darner_variable } else { variable }) {
                candidates.push(path.into());
            }
            if darner {
                candidates.push(crate::darner::home(&p.repo).join(shared));
            } else if let Some(path) = std::env::var_os("LOCALAPPDATA") {
                candidates.push(PathBuf::from(path).join("victory").join(shared));
            }
            let ready = candidates
                .iter()
                .any(|dir| files.iter().all(|f| dir.join(f).is_file()));
            ui.horizontal_wrapped(|ui| {
                note(
                    ui,
                    &format!(
                        "{label} · {}",
                        if ready { "Files detected" } else { "Optional" }
                    ),
                );
                if !ready
                    && theme::small(
                        ui,
                        Look::Secondary,
                        Some(glyph::DOWNLOAD),
                        &format!("Install {label} files"),
                        !busy,
                    )
                    .clicked()
                {
                    self.start(ctx, p.clone(), kind);
                }
            });
        }
    }

    pub(super) fn project_storage(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        p: &Project,
        busy: bool,
    ) {
        type Scan = Arc<Mutex<Option<Result<[u64; 5], String>>>>;
        let root = workspace();
        let key = crate::slug(&p.repo);
        let id = ui.make_persistent_id(("project-storage", &root, &key));
        if busy { ui.data_mut(|d| d.remove::<Scan>(id)); }
        ui.collapsing("Storage breakdown", |ui| {
            let scan = ui.data(|d|d.get_temp::<Scan>(id));
            let result = scan.as_ref().and_then(|s| s.lock().unwrap().clone());
            let pending = scan.is_some() && result.is_none();
            if pending { ui.spinner(); }
            if theme::small(ui,Look::Secondary,Some(glyph::SYNC),"Measure disk usage",!pending && !busy).clicked() {
                let result: Scan = Arc::default();
                ui.data_mut(|d|d.insert_temp(id,result.clone()));
                let (root,key,ctx) = (root.clone(),key.clone(),ctx.clone());
                std::thread::spawn(move || {
                    *result.lock().unwrap() = Some(crate::storage::usage(&root,&key).map_err(|e| e.to_string()));
                    ctx.request_repaint();
                });
            }
            match result {
                Some(Err(e)) => { note(ui,&format!("Could not measure folders: {e}")); }
                Some(Ok(bytes)) => {
                    let source = if p.archive_exe.is_some() { "Extracted build" } else { "Source" };
                    egui::Grid::new(id.with("sizes")).show(ui,|ui| {
                        for (label,n) in [source,"Build output","Shaders and pipelines","Other cache","Saves and project data"].into_iter().zip(bytes) {
                            ui.label(label); ui.label(size_text(n)); ui.end_row();
                        }
                    });
                    let confirm = id.with("confirm");
                    if ui.data(|d| d.get_temp::<bool>(confirm).unwrap_or_default()) {
                        note(ui,"Shader warm-up will be needed again.");
                        if theme::small(ui,Look::Danger,None,"Confirm clear shaders and pipelines",!busy).clicked() {
                            ui.data_mut(|d| {d.remove::<Scan>(id); d.remove::<bool>(confirm);});
                            self.start(ctx,p.clone(),Kind::ClearRenderCache);
                        }
                        if ui.button("Cancel").clicked() { ui.data_mut(|d| d.remove::<bool>(confirm)); }
                    } else if theme::small(ui,Look::Secondary,None,&format!("Clear renderer cache ({})",size_text(bytes[2])),!busy && bytes[2]>0).clicked() {
                        ui.data_mut(|d|d.insert_temp(confirm,true));
                    }
                }
                None => {}
            }
            note(ui,"Measures PalmVI-managed project folders. External folders and linked files are excluded.");
        });
    }

    /// Native builds can expose a subset of buttons and their own fallback keys.
    /// Display the switches the actual launch will see, including script overrides.
    pub(super) fn runner_bindings(&mut self, ui: &mut Ui, p: &Project, revision: Option<&str>, editable: bool) -> bool {
        let launch = self.saved.launch(&p.repo, false);
        if launch.controller.uses_mapper() { return false; }
        let caps = capabilities(ui, p, revision, self.hardware.vendor().unwrap_or(""));
        if caps.keys.is_empty() { return false; }
        super::controller_map::title(ui, "Project button mapping");
        note(ui,"This player supplies its own native bindings. Select a button to change its project override.");
        let applied = switch_map(&launch.extra);
        let keys = std::array::from_fn(|i| {
            let var = format!("VICTORY_KEY_{}",crate::controller::CONTROLS[i].0);
            let (_,_,fallback) = caps.keys.iter().find(|(v,_,_)| v == &var)?;
            Some(applied.get(&var).and_then(|v| {
                v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")).and_then(|v| u8::from_str_radix(v,16).ok())
                    .or_else(|| (v.len()==1 && v.as_bytes()[0].is_ascii_alphanumeric()).then(||v.as_bytes()[0].to_ascii_uppercase()))
            }).unwrap_or(*fallback))
        });
        let scope = ui.make_persistent_id(("native-bindings", &p.repo));
        let binding = ui.add_enabled_ui(editable, |ui| super::controller_map::diagram(ui,scope,&keys,false,None)).inner;
        if let Some((i,binding)) = binding {
            let var = format!("VICTORY_KEY_{}",crate::controller::CONTROLS[i].0);
            let text = binding.map(|vk| format!("0x{vk:02X}"));
            let profile = self.saved.project_launch.entry(project_key(&p.repo)).or_default();
            let previous = profile.switches.as_deref().unwrap_or(&self.saved.extra_env);
            if switch_map(previous).contains_key(&var) {
                edit_switch(profile.switches.get_or_insert_with(|| self.saved.extra_env.clone()), &var, text.as_deref());
            }
            if let Some(layout) = profile.controller.as_mut() {
                if let Some(vk) = binding {
                    layout.mode = crate::controller::Mode::Native;
                    layout.bindings.insert(crate::controller::CONTROLS[i].0.to_owned(),vk);
                } else {
                    layout.bindings.remove(crate::controller::CONTROLS[i].0);
                }
            }
        }
        true
    }

    pub(super) fn project_controls(&mut self, ui: &mut Ui, p: &Project, revision: Option<&str>) {
        if p.runs_standalone() {
            return;
        }
        let vendor = self.hardware.vendor().unwrap_or("");
        let caps = capabilities(ui, p, revision, vendor);
        let launch = self.saved.launch(&p.repo, false);
        let defaults = &self.saved.extra_env;
        let profile = self
            .saved
            .project_launch
            .entry(project_key(&p.repo))
            .or_default();
        ui.collapsing("Recommended for your GPU", |ui| {
            if caps.settings.is_empty() {
                note(ui, if vendor.is_empty() { "No supported GPU detected." } else { "No GPU-specific tuning found in this project's supported scripts or README." }); return;
            }
            note(ui,&format!("{vendor} · {}",caps.source));
            let mut current = if launch.use_script_defaults { Switches::new() } else { caps.run_defaults.clone() };
            if !profile.nvidia_plain { current.extend(caps.native_defaults.clone()); }
            current.extend(switch_map(&launch.extra));
            let mut from_args = Switches::new();
            if caps.native {
                let mut args = launch.args.iter();
                while let Some(arg) = args.next() {
                    let pair = if arg == "--set" { args.next().map(String::as_str) } else { arg.strip_prefix("--set=") };
                    if let Some((key,val)) = pair.and_then(|s|s.split_once('=')) { from_args.insert(key.into(), val.into()); }
                }
            }
            let mut changes = Vec::new();
            egui::Grid::new("gpu-switch-comparison").striped(true).show(ui,|ui| {
                for h in ["Switch","Recommended","Profile setting"] { ui.strong(h); } ui.end_row();
                for (k,v) in &caps.settings {
                    let active = from_args.get(k).or_else(||current.get(k));
                    ui.label(k.trim_start_matches("VICTORY_")); ui.label(v);
                    if let Some(arg) = from_args.get(k) { ui.label(format!("{arg} (launch argument)")); }
                    else { ui.label(active.map(String::as_str).unwrap_or("Runner default")); }
                    ui.end_row();
                    if active != Some(v) && !from_args.contains_key(k) { changes.push((k,v)); }
                }
            });
            if !changes.is_empty() && ui.button(format!("Apply {} differences to profile",changes.len())).clicked() {
                let text = profile.switches.get_or_insert_with(|| defaults.clone());
                for (k,v) in changes { edit_switch(text,k,Some(v)); }
            }
        });

    }
}

fn size_text(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} GiB", bytes as f64 / (1u64 << 30) as f64)
    } else if bytes >= 1 << 20 {
        format!("{:.1} MiB", bytes as f64 / (1u64 << 20) as f64)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_vendor_tuning_and_keyboard_controls_from_the_installed_project() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let gpu = root.join("crates/victory-gpu/src");
        std::fs::create_dir_all(&gpu).unwrap();
        std::fs::write(
            gpu.join("keybinds.rs"),
            r#"
            Bind { var: "VICTORY_KEY_A", label: "KEY: A", default: 0x0D },
            Bind { var: "VICTORY_KEY_LS_UP", label: "KEY: LEFT STICK UP", default: b'W' },
        "#,
        )
        .unwrap();
        std::fs::write(root.join("README.md"),"## Experimental NVIDIA\n```powershell\n$env:VICTORY_FILL_WORKERS = '4'\n$env:VICTORY_GAME_DIR = 'private'\n```\n## AMD\n```powershell\n$env:VICTORY_FILL_WORKERS = '8'\n```").unwrap();
        let caps = Capabilities::read(root, "NVIDIA");
        assert_eq!(caps.keys[0].2, 13);
        assert_eq!(caps.keys[1].2, b'W');
        assert_eq!(caps.settings.len(), 1);
        assert_eq!(caps.settings["VICTORY_FILL_WORKERS"], "4");
        assert_eq!(
            Capabilities::read(root, "AMD").settings["VICTORY_FILL_WORKERS"],
            "8"
        );
        let mut profile = "VICTORY_OTHER=1\nVICTORY_KEY_A=0x51".to_owned();
        edit_switch(&mut profile, "VICTORY_KEY_A", Some("0x52"));
        assert_eq!(profile, "VICTORY_OTHER=1\nVICTORY_KEY_A=0x52");
        edit_switch(&mut profile, "VICTORY_KEY_A", None);
        assert_eq!(profile, "VICTORY_OTHER=1");
    }

    #[test]
    #[ignore = "set PALMVI_TEST_CONTROLS_ROOT to a checkout with remappable gamepad controls"]
    fn real_runner_accepts_profile_key_and_exposes_keyboard_layout() {
        let root = PathBuf::from(std::env::var_os("PALMVI_TEST_CONTROLS_ROOT").unwrap());
        let caps = Capabilities::read(&root, "NVIDIA");
        assert_eq!(caps.keys.len(), 24);
        assert!(caps.dlss && !caps.settings.is_empty());
        let mut launch = crate::Saved::default().launch("test/native", false);
        edit_switch(&mut launch.extra, "VICTORY_KEY_A", Some("0x52"));
        let cmd =
            crate::nvidia_rt::command(&root.join("victory.exe"), &root, "test/native", &launch)
                .unwrap();
        assert!(cmd.get_args().any(|a| a == "VICTORY_KEY_A=0x52"));
    }
}
