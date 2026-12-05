//! Two of ZiZc3's VI-Patch effects for the PS5 build (github.com/ZiZc3/VI-Patch):
//! no vignette when aiming or moving fast (`VICTORY_NO_AIM_VIGNETTE=1`) and no
//! lens flare (`VICTORY_NO_LENS_FLARE=1`). Each is off without its switch.
//!
//! What the title does (`game_scarlett_master.exe` 1.0.2.1, image offsets):
//! +0x496970 applies exposure spot meter modifiers by camera state (`SPOTMETER_aiming`
//! and `SPOTMETER_fast`); skipping both jumps removes the aiming/fast vignette.
//! +0x494dc4 calls performance mode's post-effect modifier slot (+0x494eb0); redirecting
//! that call to our stub applies `PhotoMode_LensFlaresMin` (`0x17e9_ad94`) every frame.

const AIM: (usize, &[u8]) = (0x49_6aaf, &[0x80, 0x3d, 0xf6, 0x0f, 0x70, 0x07, 0x01, 0x75, 0x27]);
const FAST: (usize, &[u8]) = (0x49_6b47, &[0xa8, 0x40, 0x0f, 0x94, 0xc1, 0x08, 0xd9, 0xf6, 0xc1, 0x01, 0x75, 0x43]);

const FLARE_CALL_AT: usize = 0x49_4dc4;
const FLARE_CALL: [u8; 12] = [0x48, 0x8b, 0x0d, 0xc5, 0xab, 0x6e, 0x0a, 0xe8, 0xe0, 0x00, 0x00, 0x00];
const FLARE_SLOT: usize = 0x49_4eb0;
const FIND: usize = 0x49_4d20;
const APPLY: usize = 0x52a_9890;
const SET: usize = 0xab4_68c0;
const ONE: usize = 0x5fc_6ed8;
const LENS_FLARES_MIN: u32 = 0x17e9_ad94;

/// What became of a patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patched {
    Done,
    /// The bytes are not the ones expected: nothing written.
    Differs,
    Failed(&'static str),
}

fn jumps(image: &[u8]) -> Option<[usize; 2]> {
    let jne = |(at, bytes): (usize, &[u8])| {
        (image.get(at..at.checked_add(bytes.len())?)? == bytes).then_some(at + bytes.len() - 2)
    };
    Some([jne(AIM)?, jne(FAST)?])
}

/// No vignette when aiming or moving fast, on the image of `size` bytes at `base`.
///
/// # Safety
/// The image stays mapped and readable, and no thread runs its code or
/// changes its mappings until this returns.
#[cfg(windows)]
pub unsafe fn apply_aim_vignette(base: usize, size: usize) -> Patched {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    // SAFETY: the caller's mapped, readable image.
    let image = unsafe { std::slice::from_raw_parts(base as *const u8, size) };
    let Some([aim, fast]) = jumps(image) else { return Patched::Differs };
    let (aim, fast) = (base + aim, base + fast);
    let (mut old_aim, mut old_fast) = (0, 0);
    // SAFETY: one byte inside the image.
    if unsafe { VirtualProtect(aim as *const _, 1, PAGE_EXECUTE_READWRITE, &mut old_aim) } == 0 {
        return Patched::Failed("Windows would not make it writable");
    }
    // SAFETY: as above.
    let writable = unsafe { VirtualProtect(fast as *const _, 1, PAGE_EXECUTE_READWRITE, &mut old_fast) } != 0;
    if writable {
        for at in [aim, fast] {
            // SAFETY: writable now, and nothing runs it (caller guarantee). `jmp rel8`.
            unsafe {
                (at as *mut u8).write(0xeb);
                FlushInstructionCache(GetCurrentProcess(), at as *const _, 1);
            }
        }
    }
    let mut old = 0;
    if writable {
        // SAFETY: restores the original protection.
        unsafe { VirtualProtect(fast as *const _, 1, old_fast, &mut old) };
    }
    // SAFETY: as above.
    unsafe { VirtualProtect(aim as *const _, 1, old_aim, &mut old) };
    if writable { Patched::Done } else { Patched::Failed("Windows would not make it writable") }
}

fn flare_stub(stub: usize, base: usize) -> Option<Vec<u8>> {
    fn rel(code: &mut Vec<u8>, stub: usize, to: usize) -> Option<()> {
        let end = stub + code.len() + 4;
        code.extend(i32::try_from(to as i64 - end as i64).ok()?.to_le_bytes());
        Some(())
    }
    let mut code = vec![0x48, 0x83, 0xec, 0x28, 0xe8];
    rel(&mut code, stub, base + FLARE_SLOT)?;
    code.extend([0x48, 0x8d, 0x0d]);
    rel(&mut code, stub, base + SET)?;
    code.push(0xba);
    code.extend(LENS_FLARES_MIN.to_le_bytes());
    code.push(0xe8);
    rel(&mut code, stub, base + FIND)?;
    code.extend([0x48, 0x85, 0xc0, 0x0f, 0x84]);
    let hole = code.len();
    code.extend([0; 4]);
    code.extend([0x48, 0x89, 0xc1, 0xc5, 0xfa, 0x10, 0x0d]);
    rel(&mut code, stub, base + ONE)?;
    code.extend([0x41, 0xb8, 0xff, 0xff, 0xff, 0xff, 0xe8]);
    rel(&mut code, stub, base + APPLY)?;
    let skipped = (code.len() - hole - 4) as i32;
    code[hole..hole + 4].copy_from_slice(&skipped.to_le_bytes());
    code.extend([0x48, 0x83, 0xc4, 0x28, 0xc3]);
    Some(code)
}

#[cfg(windows)]
fn near(at: usize) -> Option<usize> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
    const STUBS_LEN: usize = 4096;
    let at = at & !0xffff;
    (0x10_0000..0x7000_0000)
        .step_by(0x10_0000)
        .flat_map(|d| [at.checked_sub(d), at.checked_add(d)])
        .flatten()
        .find_map(|place| {
            // SAFETY: reserves free RWX memory within rel32 range or fails.
            let got = unsafe { VirtualAlloc(place as *const _, STUBS_LEN, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) }
                as usize;
            (got != 0).then_some(got)
        })
}

/// No lens flare, on the image of `size` bytes at `base`.
///
/// # Safety
/// As [`apply_aim_vignette`].
#[cfg(windows)]
pub unsafe fn apply_lens_flare(base: usize, size: usize) -> Patched {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    // SAFETY: the caller's mapped, readable image.
    let image = unsafe { std::slice::from_raw_parts(base as *const u8, size) };
    if image.get(FLARE_CALL_AT..FLARE_CALL_AT + FLARE_CALL.len()) != Some(&FLARE_CALL[..]) {
        return Patched::Differs;
    }
    let call = base + FLARE_CALL_AT + 7;
    let Some(stub) = near(call) else {
        return Patched::Failed("no room for code near the title's");
    };
    let (Some(code), Ok(to_stub)) = (flare_stub(stub, base), i32::try_from(stub as i64 - (call as i64 + 5))) else {
        return Patched::Failed("out of reach");
    };
    let mut old = 0;
    // SAFETY: our own fresh RWX memory, not running yet.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), stub as *mut u8, code.len()) };
    // SAFETY: the call's 5 bytes, inside the image verified above.
    if unsafe { VirtualProtect(call as *const _, 5, PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        return Patched::Failed("Windows would not make it writable");
    }
    // SAFETY: writable now, nothing runs it yet.
    unsafe {
        std::ptr::copy_nonoverlapping(to_stub.to_le_bytes().as_ptr(), (call + 1) as *mut u8, 4);
        VirtualProtect(call as *const _, 5, old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), stub as *const _, code.len());
        FlushInstructionCache(GetCurrentProcess(), call as *const _, 5);
    }
    Patched::Done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> Vec<u8> {
        let mut image = vec![0xcc; FAST.0 + 0x100];
        for (at, bytes) in [AIM, FAST] {
            image[at..at + bytes.len()].copy_from_slice(bytes);
        }
        image
    }

    #[test]
    fn both_sites_must_match() {
        let good = image();
        let at = jumps(&good).unwrap();
        assert_eq!(at.map(|a| good[a]), [0x75, 0x75]);
        for (site, _) in [AIM, FAST] {
            let mut other = image();
            other[site] ^= 1;
            assert_eq!(jumps(&other), None);
        }
        assert_eq!(jumps(&good[..FAST.0]), None);
    }

    fn target(code: &[u8], stub: usize, at: usize) -> usize {
        (stub as i64 + at as i64 + 4 + i64::from(i32::from_le_bytes(code[at..at + 4].try_into().unwrap()))) as usize
    }

    #[test]
    fn the_flare_stub_calls_the_slot_then_applies_the_modifier() {
        let base = 0x1_4000_0000;
        let stub = base + 0x0f00_0000;
        let code = flare_stub(stub, base).unwrap();
        assert_eq!(target(&code, stub, 5), base + FLARE_SLOT);
        assert_eq!(target(&code, stub, 12), base + SET);
        assert_eq!(&code[17..21], &LENS_FLARES_MIN.to_le_bytes());
        assert_eq!(target(&code, stub, 22), base + FIND);
        assert_eq!(target(&code, stub, 42), base + ONE);
        assert_eq!(target(&code, stub, 53), base + APPLY);
        assert_eq!(target(&code, stub, 31), stub + code.len() - 5);
        assert_eq!(&code[code.len() - 5..], &[0x48, 0x83, 0xc4, 0x28, 0xc3]);
        assert_eq!(target(&FLARE_CALL, FLARE_CALL_AT, 8), FLARE_SLOT);
    }

    #[cfg(windows)]
    #[test]
    fn the_jumps_become_unconditional() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
        };
        let bytes = image();
        // SAFETY: fresh memory allocated inside this test.
        unsafe {
            let place =
                VirtualAlloc(std::ptr::null(), bytes.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            assert!(!place.is_null());
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len());
            assert_eq!(apply_aim_vignette(place as usize, bytes.len()), Patched::Done);
            let after = std::slice::from_raw_parts(place, bytes.len());
            let changed: Vec<usize> = (0..bytes.len()).filter(|&i| after[i] != bytes[i]).collect();
            assert_eq!(changed, jumps(&bytes).unwrap());
            assert!(changed.iter().all(|&i| after[i] == 0xeb));
            assert_eq!(apply_aim_vignette(place as usize, bytes.len()), Patched::Differs);
            VirtualFree(place.cast(), 0, MEM_RELEASE);
        }
    }
}
