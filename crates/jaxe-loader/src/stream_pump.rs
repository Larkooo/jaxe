//! Patches the title's end-of-frame texture streaming level pump to retire
//! completed DirectStorage batches *before* scanning waiting job lists
//! (`JAXE_TITLE_PUMP_RETIRE`, on by default; `0` disables).
//!
//! Without this patch, a batch submitted at the end of frame N finishes during
//! frame N+1, yet the pump checks page busy marks *before* polling/retiring the
//! batch ring — stalling dependent mip upgrades by an entire extra frame.
//! Strictly byte-verified so non-matching builds/titles are untouched.

use crate::patch::Patched;

pub struct Layout {
    pub window_at: usize,
    pub window: &'static [u8],
    pub site: usize,
    pub retire_at: usize,
    pub retire_head: &'static [u8],
    pub waiting: usize,
}

pub const TITLE: Layout = Layout {
    window_at: 0x4fd_22e4,
    window: &[
        0x48, 0x8d, 0x0d, 0x55, 0xbd, 0xc6, 0x04, 0x49, 0xbe, 0xf8, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0x1f, 0xe8, 0x46, 0x28, 0x03, 0xfb, 0x48, 0x8b, 0x05, 0x07, 0xb5, 0xc6, 0x04, 0x48,
        0x85, 0xc0, 0x0f, 0x84, 0x00, 0x01, 0x00, 0x00,
    ],
    site: 0x16,
    retire_at: 0x12_1f20,
    retire_head: &[
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec,
        0x38, 0x48, 0x83, 0x3d, 0xe0, 0xb8, 0xb1, 0x09, 0x00,
    ],
    waiting: 0x9c3_d808,
};

fn site_reads_waiting(layout: &Layout) -> bool {
    let s = &layout.window[layout.site..];
    if s.len() < 7 || s[..3] != [0x48, 0x8b, 0x05] {
        return false;
    }
    let d = i32::from_le_bytes([s[3], s[4], s[5], s[6]]);
    (layout.window_at + layout.site + 7) as i64 + i64::from(d) == layout.waiting as i64
}

fn rel(end: usize, to: usize) -> Option<[u8; 4]> {
    Some(i32::try_from(to as i64 - end as i64).ok()?.to_le_bytes())
}

/// Trampoline at `stub`: `sub rsp, 28h ; call retire ; add rsp, 28h ; mov rax, [waiting] ; ret`.
fn stub_code(stub: usize, retire: usize, waiting: usize) -> Option<Vec<u8>> {
    let mut code = vec![0x48, 0x83, 0xec, 0x28, 0xe8];
    code.extend(rel(stub + 9, retire)?);
    code.extend([0x48, 0x83, 0xc4, 0x28, 0x48, 0x8b, 0x05]);
    code.extend(rel(stub + 20, waiting)?);
    code.push(0xc3);
    Some(code)
}

/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its code yet.
#[cfg(windows)]
pub unsafe fn apply(base: usize, size: usize, layout: &Layout) -> Patched {
    use crate::patch::{matches, write_code};
    if !site_reads_waiting(layout) {
        return Patched::Failed("site is not a read of waiting lists");
    }
    // SAFETY: caller guarantees mapped readable image.
    match unsafe {
        (
            matches(base, size, layout.window_at, layout.window),
            matches(base, size, layout.retire_at, layout.retire_head),
        )
    } {
        (Err(why), _) | (_, Err(why)) => return Patched::Failed(why),
        (Ok(true), Ok(true)) => {}
        _ => return Patched::Differs,
    }
    let at = base + layout.window_at + layout.site;
    let Some(stub) = crate::console_insn::near(at) else {
        return Patched::Failed("no room for code near title");
    };
    let Some(code) = stub_code(stub, base + layout.retire_at, base + layout.waiting) else {
        return Patched::Failed("out of reach");
    };
    let Some(to_stub) = rel(at + 5, stub) else {
        return Patched::Failed("out of reach");
    };
    let mut call = vec![0xe8];
    call.extend(to_stub);
    call.extend([0x66, 0x90]); // 2-byte NOP to cover the 7-byte mov
    // SAFETY: private RWX stub memory; verified 7-byte instruction in unexecuted image.
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), stub as *mut u8, code.len());
        if let Err(why) = write_code(at, &call) {
            return Patched::Failed(why);
        }
    }
    Patched::Done
}

/// Applies the retire-before-issue patch unless `JAXE_TITLE_PUMP_RETIRE=0`.
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its code yet.
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize) {
    if std::env::var_os("JAXE_TITLE_PUMP_RETIRE").is_some_and(|v| v == "0") {
        return;
    }
    // SAFETY: caller guarantees mapped unexecuted image.
    let done = unsafe { apply(base, size, &TITLE) };
    if done == Patched::Done {
        println!(
            "streaming: title level pump retires finished batches before issuing (JAXE_TITLE_PUMP_RETIRE)"
        );
        tracing::info!("patched title texture streaming pump to retire before issue");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_and_stub_are_consistent() {
        assert!(site_reads_waiting(&TITLE));
        let stub = 0x1_4000_0000usize;
        let code = stub_code(stub, stub + 0x1000, stub + 0x2000).unwrap();
        assert_eq!(code.len(), 21);
        assert_eq!(code[4], 0xe8);
        assert_eq!(code[20], 0xc3);
    }
}
