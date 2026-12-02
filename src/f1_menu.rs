use crate::source_edit::SourceEdit;
use std::path::Path;
pub(crate) mod settings;

const CALL: &str = "let picture = painted(lines, self.scale, colours, self.pitch as usize);";
const MARK: &str = "// BEGIN PalmVI F1 appearance";
const SIZE: &str = "const fn size(scale: u32) -> (u32, u32)";
const MODULE: &str = "// BEGIN PalmVI F1 panel";
const MENU_FILE: &str = "crates/victory-gpu/src/host/menu.rs";
const COPY: &str = "list.CopyTextureRegion(&to, x, y, 0, &from, Some(&part));";
const CLIP_MARK: &str = "// BEGIN PalmVI F1 rounded copy";

fn insertion(source: &str) -> Option<usize> {
    for signature in [
        "use windows::Win32::Graphics::Dxgi::Common::*;",
        "fn size(scale: u32) -> (u32, u32)",
        "fn lit(lines: &[String], x: u32, y: u32) -> bool",
        "fn painted(lines: &[String], scale: u32, colours: [&[u8]; 2], pitch: usize) -> Vec<u8>",
        "fn write(&mut self, lines: &[String])",
        "const CELL: (u32, u32)",
        "const RIM: u32",
        "DLSS",
        "let (x, y) = if line.is_some()",
        "fn open() -> bool",
        COPY,
        SIZE,
        "((COLUMNS * CELL.0 + 2 * RIM) * scale, (LINES * CELL.1 + 2 * RIM) * scale)",
    ] {
        if !source.contains(signature) {
            return None;
        }
    }
    let (start, tail) = source.split_once(CALL)?;
    if tail.contains(CALL) {
        return None;
    }
    Some(start.len())
}

pub(crate) struct MenuEdit {
    scheme: Vec<SourceEdit>,
    painter: SourceEdit,
    panel: SourceEdit,
    clip: SourceEdit,
    profile: Option<SourceEdit>,
    autosave: Option<SourceEdit>,
    legacy_restart: Option<SourceEdit>,
}

impl MenuEdit {
    pub(crate) fn restore(&mut self) -> Result<(), String> {
        for edit in self.scheme.iter_mut().rev() { edit.restore()?; }
        if let Some(edit) = self.legacy_restart.as_mut() {
            edit.restore()?;
        }
        if let Some(profile) = self.profile.as_mut() {
            profile.restore()?;
        }
        if let Some(autosave) = self.autosave.as_mut() { autosave.restore()?; }
        self.clip.restore()?;
        self.painter.restore()?;
        self.panel.restore()
    }
}

fn autosave_on_close(root: &Path, path: &str, guard: &str) -> Result<Option<SourceEdit>, String> {
    const CLOSE: &str = "if vk == VK_F1 || (open && vk == VK_ESCAPE) {";
    const MARKER: &str = "// PalmVI saves changed F1 settings when the menu closes";
    let code = format!("\n{MARKER}\nif open && self.values != self.started && std::env::var_os(\"{guard}\").is_some() && !self.save() {{\n    self.changed = true;\n    continue;\n}}\n");
    SourceEdit::insert(root, path, MARKER, code, |source| {
        let (start, tail) = source.split_once(CLOSE)?;
        (tail.trim_start().starts_with("crate::SETTINGS_MENU_OPEN.store(")
            && !tail.contains(CLOSE) && source.contains("fn save(&mut self) -> bool")
            && source.contains("self.values[i] == self.started[i]"))
            .then_some(start.len() + CLOSE.len())
    })
}

pub(crate) fn prepare_darner_autosave(root: &Path) -> Result<Option<SourceEdit>, String> {
    const CLOSE: &str = "fn close_menu(&mut self) {";
    const MARK: &str = "// PalmVI saves changed F1 settings when the menu closes";
    let edit = SourceEdit::insert(root, "crates/darner-gpu/src/host/menu.rs", MARK,
        format!("\n{MARK}\nif self.values != self.started && std::env::var_os(\"PALMVI_DARNER_SESSION\").is_some() && !self.save() {{\n    self.changed = true;\n    return;\n}}\n"), |source| {
            let (start, tail) = source.split_once(CLOSE)?;
            (tail.trim_start().starts_with("crate::SETTINGS_MENU_OPEN.store(false,")
                && !tail.contains(CLOSE) && source.contains("fn save(&mut self) -> bool"))
                .then_some(start.len() + CLOSE.len())
        })?;
    Ok(edit)
}

#[test]
fn autosave_only_attaches_to_a_confirmed_f1_close_handler() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let path = root.join(MENU_FILE);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let source = "fn save(&mut self) -> bool { self.values[i] == self.started[i] }\nif vk == VK_F1 || (open && vk == VK_ESCAPE) { crate::SETTINGS_MENU_OPEN.store(!open); }";
    std::fs::write(&path, source).unwrap();
    let edit = autosave_on_close(root, MENU_FILE, settings::PROFILE_ENV).unwrap().unwrap();
    let edited = std::fs::read_to_string(&path).unwrap();
    assert!(edited.contains("if open && self.values != self.started"));
    assert!(edited.find("!self.save()").unwrap() < edited.find("SETTINGS_MENU_OPEN.store").unwrap());
    drop(edit);
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

fn scheme_presenter(root: &Path) -> Result<Vec<SourceEdit>, String> {
    const DRAW: &str = "pub(super) fn draw(&mut self, host: &Host, list: &HostList, back: &ID3D12Resource, (width, height): (u32, u32), format: DXGI_FORMAT) {";
    const INIT: &str = "Menu { started:";
    const INIT_MARKERS: &[&str] = &[
        "// PalmVI scheme HUD init 1",
        "// PalmVI scheme HUD init 2",
        "// PalmVI scheme HUD init 3",
        "// PalmVI scheme HUD init 4",
    ];
    let path = root.join(MENU_FILE);
    let source = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let constructors = source.matches(INIT).count();
    if constructors == 0 || constructors > INIT_MARKERS.len() {
        return Ok(Vec::new());
    }
    let mut edits = Vec::new();
    for (anchor, mark, code) in [
        ("pub(super) struct Menu {", "// PalmVI scheme HUD field", "scheme_hud: Option<palmvi_scheme::Hud>,"),
        (DRAW, "// PalmVI scheme HUD draw", "if let Some(hud) = &mut self.scheme_hud { hud.draw(host, list, back, width, height, format); }"),
    ] {
        let edit = SourceEdit::insert(root, MENU_FILE, mark, format!("\n{mark}\n{code}\n"), |s| {
            let (before, after) = s.split_once(anchor)?;
            (!after.contains(anchor)).then_some(before.len() + anchor.len())
        })?;
        let Some(edit) = edit else { return Ok(Vec::new()); };
        edits.push(edit);
    }
    for &mark in &INIT_MARKERS[..constructors] {
        // Each insertion breaks the literal anchor, so find the next unpatched
        // constructor. The newer NVIDIA menu also constructs Menu in its tests.
        let edit = SourceEdit::insert(root, MENU_FILE, mark,
            format!("\n{mark}\nscheme_hud: palmvi_scheme::Hud::open(),\n"), |s| {
                s.find(INIT).map(|at| at + "Menu {".len())
            })?;
        let Some(edit) = edit else { return Ok(Vec::new()); };
        edits.push(edit);
    }
    let module = include_str!("../data/palmvi_scheme_presenter.rs");
    if let Some(edit) = SourceEdit::insert(root, MENU_FILE, "mod palmvi_scheme {", format!("\n{module}\n"), |s| Some(s.len()))? {
        edits.push(edit);
        return Ok(edits);
    }
    Ok(Vec::new())
}

#[test]
fn scheme_presenter_patches_the_live_menu_and_the_upstreams_test_menu() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = root.join(MENU_FILE);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let source = "pub(super) struct Menu {\n}\nfn live() { Menu { started: 0 }; }\n#[test] fn sample() { let mut m = Menu { started: 0 }; }\npub(super) fn draw(&mut self, host: &Host, list: &HostList, back: &ID3D12Resource, (width, height): (u32, u32), format: DXGI_FORMAT) {\n}\n";
    std::fs::write(&path, source).unwrap();
    let edits = scheme_presenter(root).unwrap();
    let patched = std::fs::read_to_string(&path).unwrap();
    assert_eq!(patched.matches("scheme_hud: palmvi_scheme::Hud::open(),").count(), 2);
    assert!(patched.contains("PALMVI_HUD_VISIBLE_V1"));
    drop(edits);
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

const PLAY: &str = "apps/victory/src/play.rs";
// Earlier RT players assemble the F1 relaunch arguments from scratch and drop --set.
fn preserve_legacy_restart_choice(workspace: &Path) -> Result<Option<SourceEdit>, String> {
    const OLD: &str = r#"format!("play {}{}", quoted(&exe), if o.no_framegen_ready { " --no-framegen-ready" } else { "" })"#;
    const MARK: &str = "/* PalmVI F1 restart timer */";
    let replacement = [MARK, r#"
        format!("play {}{}{}", quoted(&exe),
            if o.no_framegen_ready { " --no-framegen-ready" } else { "" },
            if s.get("VICTORY_WARMUP_RESTART").is_some_and(|v| v == "0") {
                " --set VICTORY_WARMUP_RESTART=0"
            } else { "" })
        "#].concat();
    SourceEdit::edit(workspace, PLAY, MARK, replacement, OLD, |source| {
        let (before, after) = source.split_once(OLD)?;
        (before.contains(r#"if !s.contains_key("VICTORY_WARMUP_RESTART")"#)
            && before.trim_end().ends_with(r#""VICTORY_MENU_ARGS".to_owned(),"#)
            && !after.contains(OLD)).then_some(before.len())
    })
}

pub(crate) fn prepare(workspace: &Path) -> Result<Option<MenuEdit>, String> {
    let hook = format!("{MARK}\nlet painted = |lines: &[String], scale, colours, pitch| {{
        if palmvi_panel::enabled() {{
            if !Menu::open() {{ return palmvi_panel::fps_line_pixels(lines, scale, colours, pitch); }}
            if let Some(picture) = palmvi_panel::render(lines, scale, self.format, pitch) {{ return picture; }}
        }}
        painted(lines, scale, colours, pitch)
    }};\n");
    let Some(painter) = SourceEdit::insert(workspace, MENU_FILE, MARK, hook, insertion)? else {
        return Ok(None);
    };
    let atlas = include_bytes!("../data/palmvi_f1.atlas")
        .escape_ascii()
        .to_string();
    let renderer = include_str!("../data/palmvi_f1.rs").replace("PALMVI_ATLAS_BYTES", &atlas);
    let panel = format!(
        "{MODULE}\n{renderer}\nfn size(scale: u32) -> (u32, u32) {{
        if palmvi_panel::enabled() {{ (palmvi_panel::W * scale, palmvi_panel::H * scale) }}
        else {{ palmvi_original_size(scale) }}
    }}\n// END PalmVI F1 panel\nconst fn palmvi_original_size(scale: u32) -> (u32, u32)"
    );
    let Some(panel) =
        SourceEdit::edit(workspace, MENU_FILE, MODULE, panel, SIZE, |s| s.find(SIZE))?
    else {
        return Ok(None);
    };
    let clip_code = format!(
        "{CLIP_MARK}
        if line.is_none() && palmvi_panel::enabled() {{
            let h = h.min(palmvi_panel::painted_height(scale));
            let y = palmvi_panel::raised_y((height - h) / 2, height);
            palmvi_panel::rounded_bands(w, h, scale, |left, top, right, bottom| {{
                let band = D3D12_BOX {{ left, top, front: 0, right, bottom, back: 1 }};
                list.CopyTextureRegion(&to, x + left, y + top, 0, &from, Some(&band));
            }});
        }} else {{
            {COPY}
        }}
        // END PalmVI F1 rounded copy\n"
    );
    let Some(clip) =
        SourceEdit::edit(workspace, MENU_FILE, CLIP_MARK, clip_code, COPY, |source| {
            let (before, after) = source.split_once(COPY)?;
            (!after.contains(COPY)).then_some(before.len())
        })?
    else {
        return Ok(None);
    };
    // Only attach an editor to binaries whose native entry point actually reads
    // and saves these choices. The self-contained catalog also travels in ZIPs.
    const HOME: &str = "let menu_file = home.join(\"victory-settings.txt\");";
    let play = std::fs::read_to_string(workspace.join(PLAY)).unwrap_or_default();
    let mut profile = None;
    if play.contains(HOME) && play.contains("VICTORY_MENU_FILE") && play.contains("parse_menu(") {
        if let Some(blob) =
            settings::describe(workspace, &play).and_then(|c| settings::embedded(&c))
        {
            let mark = "// BEGIN PalmVI project F1 settings";
            let block=format!("{mark}\nstd::hint::black_box(b\"{blob}\");\nlet menu_file = std::env::var_os(\"{}\").filter(|p| !p.is_empty()).map(std::path::PathBuf::from).unwrap_or_else(|| home.join(\"victory-settings.txt\"));\n// END PalmVI project F1 settings\n",settings::PROFILE_ENV);
            profile = SourceEdit::edit(workspace, PLAY, mark, block, HOME, |s| s.find(HOME))?;
        }
    }
    Ok(Some(MenuEdit {
        scheme: scheme_presenter(workspace)?,
        painter,
        panel,
        clip,
        profile,
        autosave: autosave_on_close(workspace, MENU_FILE, settings::PROFILE_ENV)?,
        legacy_restart: preserve_legacy_restart_choice(workspace)?,
    }))
}

#[cfg(test)]
mod restart_tests {
    use super::*;

    #[test]
    #[ignore = "requires a disposable compatible renderer checkout in PALMVI_HUD_TEST_CHECKOUT"]
    fn native_scheme_presenter_compiles_in_player() {
        let root = std::path::PathBuf::from(std::env::var_os("PALMVI_HUD_TEST_CHECKOUT").unwrap());
        let original = std::fs::read(root.join(MENU_FILE)).unwrap();
        let mut edit = prepare(&root).unwrap().expect("supported menu");
        assert!(!edit.scheme.is_empty(), "missing HUD presenter");
        let check = std::process::Command::new("cargo").current_dir(&root)
            .args(["check", "--offline", "--locked", "-p", "victory-gpu"]).status().unwrap();
        edit.restore().unwrap();
        assert_eq!(std::fs::read(root.join(MENU_FILE)).unwrap(), original);
        assert!(check.success());
    }

    #[test]
    fn older_f1_relaunch_carries_the_disabled_timer_and_restores_the_source() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(PLAY);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let original = r#"
        if !s.contains_key("VICTORY_WARMUP_RESTART") { /* upstream timer */ }
        s.insert("VICTORY_MENU_ARGS".to_owned(),
            format!("play {}{}", quoted(&exe), if o.no_framegen_ready { " --no-framegen-ready" } else { "" }),
        );"#;
        std::fs::write(&path, original).unwrap();
        let mut edit = preserve_legacy_restart_choice(root.path()).unwrap().unwrap();
        let changed = std::fs::read_to_string(&path).unwrap();
        assert!(changed.contains(" --set VICTORY_WARMUP_RESTART=0"));
        assert!(changed.contains(" --no-framegen-ready"));
        edit.restore().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        std::fs::write(&path, r#"s.insert("VICTORY_MENU_ARGS".to_owned(), restart_args(o, &exe));"#).unwrap();
        assert!(preserve_legacy_restart_choice(root.path()).unwrap().is_none());
    }
}
