// Match only the original compressed keyboard-prompt resource prepared for this launch.
struct PromptIcons {
    original: Vec<u8>,
    initial: Vec<u8>,
    other: Option<(usize, bool, Vec<u8>)>,
}
#[cfg(windows)]
fn alternate_icons(folder: &std::path::Path, size: usize) -> Option<(usize, bool, Vec<u8>)> {
    use windows_sys::Win32::System::Threading::OpenEventW;
    let name = std::env::var("PALMVI_ICON_SCHEME_EVENT").ok()?;
    let suffix = name.strip_prefix("Local\\PalmVI-scheme-")?;
    if suffix.len() != 32 || !suffix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    for (file, driving) in [("driving.gfx", true), ("walking.gfx", false)] {
        if let Ok(art) = std::fs::read(folder.join(file)) {
            if art.len() == size && art.starts_with(b"GFX\x2a") {
                let event = unsafe { OpenEventW(0x0010_0000, 0, wide.as_ptr()) };
                if !event.is_null() { return Some((event as usize, driving, art)); }
            }
        }
    }
    None
}
static PALMVI_ICONS: std::sync::OnceLock<Option<PromptIcons>> = std::sync::OnceLock::new();
if let Some(resource) = PALMVI_ICONS.get_or_init(|| {
    let folder=std::path::PathBuf::from(std::env::var_os("PALMVI_ICON_PAIR_V1")?);
    let original=std::fs::read(folder.join("original.z")).ok()?;
    let icons=std::fs::read(folder.join("input_icons.gfx")).ok()?;
    if original.len() <= 8 || icons.len() != 28148 || !icons.starts_with(b"GFX\x2a") { return None; }
    #[cfg(windows)]
    let other = alternate_icons(&folder, icons.len());
    #[cfg(not(windows))]
    let other = None;
    Some(PromptIcons { original, initial: icons, other })
}) {
    if out.len() >= resource.initial.len() && source.starts_with(&resource.original) {
        let mut icons = &resource.initial;
        #[cfg(windows)]
        if let Some((handle, driving, art)) = &resource.other {
            let status = unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(*handle as _, 0) };
            if status == if *driving { 0 } else { 258 } { icons = art; }
            if matches!(status, 0 | 258) {
                use std::sync::atomic::{AtomicU8, Ordering};
                static LAST_LOADED: AtomicU8 = AtomicU8::new(2);
                let drive = status == 0;
                if LAST_LOADED.swap(u8::from(drive),Ordering::Relaxed) != u8::from(drive) {
                    eprintln!("PalmVI prompts: game loaded {} artwork", if drive { "Driving" } else { "Walking" });
                }
            }
        }
        out[..icons.len()].copy_from_slice(icons);
        return Ok(icons.len());
    }
}
