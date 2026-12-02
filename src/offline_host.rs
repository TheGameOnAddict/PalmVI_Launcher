use crate::source_edit::SourceEdit;
use std::path::Path;

const HOST: &str = include_str!("../data/palmvi_offline_host.rs");
const NATIVE_LOOK: &str = include_str!("../data/palmvi_native_look.rs");
const CALLHOOK: &str = include_str!("../data/palmvi_native_look_callhook.rs");
const MARK: &str = "// PalmVI offline input host";

pub(crate) fn prepare(workspace: &Path) -> Result<Option<SourceEdit>, String> {
    const ENTRY: &str = "let main = unsafe { Arc::new(image).spawn_main(dlls)? };";
    let run = "apps/victory/src/run.rs";
    let Ok(source) = std::fs::read_to_string(workspace.join(run)) else {
        return Ok(None);
    };
    let loader = workspace.join("crates/victory-loader/src");
    let hle = workspace.join("crates/victory-hle/src");
    let can_disable_existing = !source.contains("mousehook::install")
        || (std::fs::read_to_string(hle.join("mousehook.rs"))
            .is_ok_and(|s| s.contains("if !gameinput::native_mouse_enabled()"))
            && std::fs::read_to_string(hle.join("modules/gameinput.rs"))
                .is_ok_and(|s| s.contains("VICTORY_NATIVE_MOUSE")));
    let has_callhook = std::fs::read_to_string(loader.join("lib.rs"))
        .is_ok_and(|s| s.contains("pub mod callhook;"))
        && std::fs::read_to_string(loader.join("callhook.rs")).is_ok_and(|s| {
            [
                "pub struct Regs",
                "pub rcx: u64",
                "pub ret: u64",
                "pub unsafe fn hook_entry(",
                "pub fn after_stub(",
            ]
            .iter()
            .all(|marker| s.contains(marker))
        });
    let native = can_disable_existing;
    let offline =
        !source.contains("scripthook_host::start") && !source.contains("victory_on_title_mapped");
    if !native && !offline {
        return Ok(None);
    }
    let mut block = format!("{MARK}\n    #[cfg(windows)]\n    {{\n");
    if native {
        let callhook = if has_callhook {
            "use victory_loader::callhook;".into()
        } else {
            format!("mod callhook {{\n{CALLHOOK}\n}}")
        };
        block.push_str(&format!("#[cfg(target_arch = \"x86_64\")]\nmod palmvi_native_look {{\n{callhook}\n{NATIVE_LOOK}\n}}\n#[cfg(target_arch = \"x86_64\")]\npalmvi_native_look::start(image.base(), image.info().size_of_image as usize);\n"));
    }
    if offline {
        block.push_str(&format!("mod palmvi_offline_host {{\n{HOST}\n}}\npalmvi_offline_host::start(image.base(), image.info().size_of_image as u64, exe);\n"));
    }
    block.push_str("    }\n    ");
    SourceEdit::insert(workspace, run, MARK, block, |source| {
        let (before, after) = source.split_once(ENTRY)?;
        (!after.contains(ENTRY)
            && before.contains("image.info()")
            && before.contains("image.base()"))
        .then_some(before.len())
    })
}

#[cfg(windows)]
#[test]
#[ignore = "requires a disposable compatible source checkout and cached build dependencies"]
fn native_look_compiles_in_player() {
    let root =
        std::path::PathBuf::from(std::env::var_os("PALMVI_NATIVE_LOOK_TEST_CHECKOUT").unwrap());
    let path = root.join("apps/victory/src/run.rs");
    let original = std::fs::read_to_string(&path).unwrap();
    let mut edit = prepare(&root).unwrap().expect("compatible player source");
    assert!(std::fs::read_to_string(&path)
        .unwrap()
        .contains("mod palmvi_native_look"));
    let status = std::process::Command::new("cargo")
        .current_dir(&root)
        .args([
            "check",
            "--locked",
            "--offline",
            "-p",
            "victory",
            "--bin",
            "victory",
        ])
        .status()
        .unwrap();
    edit.restore().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    assert!(status.success());
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
mod compatibility_tests {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
    use windows_sys::Win32::System::Memory::{
        VirtualAlloc, VirtualFree, VirtualProtect, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE,
        PAGE_EXECUTE_READ, PAGE_READWRITE,
    };

    fn read<const N: usize>(address: usize) -> Option<[u8; N]> {
        Some(unsafe { (address as *const [u8; N]).read_unaligned() })
    }

    mod callhook {
        include!("../data/palmvi_native_look_callhook.rs");
    }

    #[test]
    fn bundled_trampoline_preserves_the_return_value() {
        static STUB: AtomicUsize = AtomicUsize::new(0);
        static RETURN: AtomicU64 = AtomicU64::new(0);
        static INPUT: AtomicU64 = AtomicU64::new(0);
        static OUTPUT: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C" fn before(regs: *mut callhook::Regs) {
            let regs = unsafe { &mut *regs };
            RETURN.store(regs.ret, Relaxed);
            INPUT.store(regs.rcx, Relaxed);
            regs.ret = STUB.load(Relaxed) as u64;
        }
        unsafe extern "C" fn after(result: u64, ret: *mut u64) {
            OUTPUT.store(result, Relaxed);
            unsafe { *ret = RETURN.load(Relaxed) };
        }

        let prologue = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
        let page = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                4096,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        assert!(!page.is_null());
        let mut body = prologue.to_vec();
        // Return the argument plus one, then undo the prologue's register saves.
        body.extend([
            0x48, 0x8d, 0x41, 1, 0x5b, 0x5d, 0x5f, 0x5e, 0x41, 0x5e, 0x41, 0x5f, 0xc3,
        ]);
        let mut old = 0;
        unsafe { std::ptr::copy_nonoverlapping(body.as_ptr(), page.cast(), body.len()) };
        assert_ne!(
            unsafe { VirtualProtect(page, 4096, PAGE_EXECUTE_READ, &mut old) },
            0
        );
        assert!(unsafe { callhook::hook_entry(page as usize, &[0; 8], before) }.is_err());
        STUB.store(callhook::after_stub(after).unwrap(), Relaxed);
        unsafe { callhook::hook_entry(page as usize, &prologue, before) }.unwrap();
        let function: unsafe extern "C" fn(u64) -> u64 = unsafe { std::mem::transmute(page) };
        assert_eq!(unsafe { function(42) }, 43);
        assert_eq!(INPUT.load(Relaxed), 42);
        assert_eq!(OUTPUT.load(Relaxed), 43);
        assert_ne!(unsafe { VirtualFree(page, 0, MEM_RELEASE) }, 0);
    }
}
