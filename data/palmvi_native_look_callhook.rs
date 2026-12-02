// SPDX-License-Identifier: GPL-3.0-or-later
// The Windows x64 camera trampoline uses the register preservation and return
// sequence from TrustNo1-Coder/Darner's crates/darner-loader/src/callhook.rs.
use std::{ffi::c_void, io, ptr::copy_nonoverlapping};

#[repr(C)]
pub struct Regs {
    r11: u64,
    r10: u64,
    r9: u64,
    r8: u64,
    rdx: u64,
    pub rcx: u64,
    rax: u64,
    flags: u64,
    pub ret: u64,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(
        address: *const c_void,
        size: usize,
        allocation: u32,
        protection: u32,
    ) -> *mut u8;
    fn VirtualFree(address: *mut u8, size: usize, free_type: u32) -> i32;
    fn VirtualProtect(address: *mut u8, size: usize, protect: u32, old: *mut u32) -> i32;
    fn FlushInstructionCache(process: isize, address: *const u8, size: usize) -> i32;
}

const PAGE: usize = 4096;

fn place(code: &[u8], near: Option<usize>) -> io::Result<usize> {
    assert!(code.len() <= PAGE);
    let allocate = |address: usize| unsafe { VirtualAlloc(address as _, PAGE, 0x3000, 4) };
    let page = if let Some(entry) = near {
        const GRANULARITY: usize = 0x10000;
        let aligned = entry & !(GRANULARITY - 1);
        (GRANULARITY..0x7000_0000)
            .step_by(GRANULARITY)
            .flat_map(|distance| [aligned.checked_sub(distance), aligned.checked_add(distance)])
            .flatten()
            .filter(|address| *address >= GRANULARITY)
            .map(allocate)
            .find(|ptr| !ptr.is_null())
            .unwrap_or(std::ptr::null_mut())
    } else {
        allocate(0)
    };
    if page.is_null() {
        return Err(io::Error::last_os_error());
    }
    unsafe { copy_nonoverlapping(code.as_ptr(), page, code.len()) };
    let mut old = 0;
    if unsafe { VirtualProtect(page, PAGE, 0x20, &mut old) } == 0 {
        let error = io::Error::last_os_error();
        unsafe { VirtualFree(page, 0, 0x8000) };
        return Err(error);
    }
    unsafe { FlushInstructionCache(-1, page, code.len()) };
    Ok(page as usize)
}

pub fn after_stub(after: unsafe extern "C" fn(u64, *mut u64)) -> io::Result<usize> {
    let mut code = vec![0x48, 0x83, 0xec, 8, 0x50, 0x48, 0x83, 0xec, 0x30];
    code.extend([0xf3, 0x0f, 0x7f, 0x44, 0x24, 0x20]); // preserve XMM0
    code.extend([0x48, 0x89, 0xc1, 0x48, 0x8d, 0x54, 0x24, 0x38, 0x48, 0xb8]);
    code.extend((after as usize).to_le_bytes());
    code.extend([0xff, 0xd0, 0xf3, 0x0f, 0x6f, 0x44, 0x24, 0x20]);
    code.extend([0x48, 0x83, 0xc4, 0x30, 0x58, 0xc3]);
    place(&code, None)
}

/// The exact whole-instruction prologue is checked before any code is changed.
/// The host calls this before spawning the mapped title's first thread.
pub unsafe fn hook_entry(
    entry: usize,
    prologue: &[u8; 8],
    before: unsafe extern "C" fn(*mut Regs),
) -> io::Result<()> {
    if super::read::<8>(entry).as_ref() != Some(prologue) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut code = vec![
        0x9c, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53,
    ];
    code.extend([0x48, 0x81, 0xec, 0x88, 0, 0, 0]);
    for register in 0..6u8 {
        code.extend([
            0xf3,
            0x0f,
            0x7f,
            0x44 | register << 3,
            0x24,
            0x20 + register * 16,
        ]);
    }
    code.extend([0x48, 0x8d, 0x8c, 0x24, 0x88, 0, 0, 0, 0x48, 0xb8]);
    code.extend((before as usize).to_le_bytes());
    code.extend([0xff, 0xd0]);
    for register in 0..6u8 {
        code.extend([
            0xf3,
            0x0f,
            0x6f,
            0x44 | register << 3,
            0x24,
            0x20 + register * 16,
        ]);
    }
    code.extend([
        0x48, 0x81, 0xc4, 0x88, 0, 0, 0, 0x41, 0x5b, 0x41, 0x5a, 0x41, 0x59, 0x41, 0x58, 0x5a,
        0x59, 0x58, 0x9d,
    ]);
    code.extend(prologue);
    code.extend([0xff, 0x25, 0, 0, 0, 0]);
    code.extend((entry + prologue.len()).to_le_bytes());
    let thunk = place(&code, Some(entry))?;
    let offset =
        i32::try_from(thunk as i64 - (entry + 5) as i64).map_err(|_| io::ErrorKind::InvalidData)?;
    let mut jump = [0x90u8; 8];
    jump[0] = 0xe9;
    jump[1..5].copy_from_slice(&offset.to_le_bytes());
    let mut old = 0;
    if unsafe { VirtualProtect(entry as _, jump.len(), 0x40, &mut old) } == 0 {
        return Err(io::Error::last_os_error());
    }
    unsafe {
        copy_nonoverlapping(jump.as_ptr(), entry as *mut u8, jump.len());
        VirtualProtect(entry as _, jump.len(), old, &mut old);
        FlushInstructionCache(-1, entry as _, jump.len());
    }
    Ok(())
}
