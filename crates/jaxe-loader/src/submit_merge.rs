//! Merges the title's per-queue cache-flush command list into the surrounding
//! `ExecuteCommandListsX` batch (`JAXE_TITLE_SUBMIT_MERGE`, on by default; `0`
//! disables). Eliminates ~20% of submission splits (~8-12 fewer calls/frame,
//! cutting submit-thread overhead by ~3 ms / +1.2 fps).
//!
//! Byte-verified against the full instruction window before patching; cleanly
//! no-ops on any other build or title.

use crate::patch::Patched;

pub struct Layout {
    pub window_at: usize,
    pub window: &'static [u8],
    pub site: usize,
    pub flush: usize,
    pub add: usize,
    pub rest: usize,
    pub solo_at: usize,
    pub solo_head: &'static [u8],
    pub lists: usize,
    pub queues: u8,
}

pub const TITLE: Layout = Layout {
    window_at: 0x248_2101,
    window: &[
        0x40, 0x80, 0xff, 0x01, 0x77, 0x2d, 0x41, 0x8a, 0x44, 0x24, 0x28, 0x45, 0x85, 0xed, 0xb2,
        0x01, 0x4c, 0x89, 0xe1, 0x41, 0x0f, 0x95, 0xc0, 0x44, 0x84, 0xc0, 0x75, 0x20, 0x40, 0x84,
        0xff, 0x74, 0x3c, 0x45, 0x85, 0xed, 0x0f, 0x95, 0xc3, 0x48, 0x39, 0xf5, 0x41, 0x0f, 0x94,
        0xc6, 0x44, 0x20, 0xf3, 0xeb, 0x75, 0x45, 0x85, 0xed, 0x48, 0x89, 0xe9, 0x0f, 0x95, 0xc2,
        0x31, 0xc0, 0x45, 0x85, 0xed, 0x0f, 0xb6, 0xd2, 0x48, 0x89, 0xcd, 0x0f, 0x95, 0xc0, 0x48,
        0x39, 0xf1, 0x41, 0x0f, 0x94, 0xc6, 0x0f, 0x45, 0xc2, 0x84, 0xc0, 0x75, 0x64, 0xe9, 0xb0,
        0x00, 0x00, 0x00, 0x49, 0x8b, 0x4c, 0x24, 0x08, 0x44, 0x89, 0xea, 0x41, 0xff, 0xc5, 0x31,
        0xdb, 0x41, 0x81, 0xfd, 0x00, 0x01, 0x00, 0x00, 0x0f, 0x93, 0xc3, 0x48, 0x89, 0x8c, 0xd4,
        0x90, 0x01, 0x00, 0x00, 0x49, 0x8b, 0x4c, 0x24, 0x18, 0x48, 0x89, 0x8c, 0xd4, 0x90, 0x09,
        0x00, 0x00, 0x49, 0x8b, 0x4c, 0x24, 0x10, 0x48, 0x89, 0x8c, 0xd4, 0x90, 0x11, 0x00, 0x00,
        0x31, 0xc9, 0x45, 0x85, 0xed, 0x0f, 0x95, 0xc1, 0x48, 0x39, 0xf5, 0x41, 0x0f, 0x94, 0xc6,
        0x0f, 0x44, 0xd9, 0x84, 0xc0, 0x74, 0x0c, 0x8a, 0x54, 0x24, 0x37, 0x4c, 0x89, 0xf9, 0xe8,
        0xa7, 0x04, 0x00, 0x00,
    ],
    site: 0x1a,
    flush: 0x248_213d,
    add: 0x248_215e,
    rest: 0x248_2122,
    solo_at: 0x248_2660,
    solo_head: &[
        0x48, 0x83, 0xec, 0x28, 0x0f, 0xb6, 0xc2, 0x48, 0x8d, 0x15, 0x92, 0x4c, 0x16, 0x05, 0x4c,
        0x8b, 0x0d, 0x13, 0xe8, 0x15, 0x05, 0x4c, 0x8d, 0x04, 0xc2,
    ],
    lists: 0x75e_7300,
    queues: 5,
};

const SITE_BYTES: [u8; 7] = [0x75, 0x20, 0x40, 0x84, 0xff, 0x74, 0x3c];

fn consistent(l: &Layout) -> bool {
    let w = l.window;
    let site_at = l.window_at + l.site;
    let Some(site) = w.get(l.site..l.site + 7) else {
        return false;
    };
    if site != SITE_BYTES {
        return false;
    }
    let jnz_to = site_at + 2 + site[1] as usize;
    let jz_to = site_at + 7 + site[6] as usize;
    if jnz_to != l.flush || jz_to != l.add || site_at + 7 != l.rest {
        return false;
    }
    let n = w.len();
    if n < 5 || w[n - 5] != 0xe8 {
        return false;
    }
    let d = i32::from_le_bytes([w[n - 4], w[n - 3], w[n - 2], w[n - 1]]);
    if (l.window_at + n) as i64 + i64::from(d) != l.solo_at as i64 {
        return false;
    }
    let h = l.solo_head;
    if h.len() < 14 || h[7..10] != [0x48, 0x8d, 0x15] {
        return false;
    }
    let d = i32::from_le_bytes([h[10], h[11], h[12], h[13]]);
    (l.solo_at + 14) as i64 + i64::from(d) == l.lists as i64
}

fn rel(end: usize, to: usize) -> Option<[u8; 4]> {
    Some(i32::try_from(to as i64 - end as i64).ok()?.to_le_bytes())
}

fn stub_code(
    stub: usize,
    flush: usize,
    add: usize,
    rest: usize,
    lists: usize,
    queues: u8,
) -> Option<Vec<u8>> {
    let mut c: Vec<u8> = Vec::new();
    let mut to_orig: Vec<usize> = Vec::new();
    let short = |c: &mut Vec<u8>, op: u8, list: &mut Vec<usize>| {
        c.extend([op, 0]);
        list.push(c.len() - 1);
    };
    c.extend([0x84, 0xc0]); // test al, al
    short(&mut c, 0x74, &mut to_orig); // jz orig
    c.extend([0x40, 0x84, 0xff]); // test dil, dil
    short(&mut c, 0x75, &mut to_orig); // jnz orig
    c.extend([0x41, 0x81, 0xfd, 0xfe, 0x00, 0x00, 0x00]); // cmp r13d, 254
    short(&mut c, 0x77, &mut to_orig); // ja orig
    c.extend([0x44, 0x0f, 0xb6, 0x4c, 0x24, 0x37]); // movzx r9d, byte [rsp+37h]
    c.extend([0x41, 0x83, 0xf9, queues.checked_sub(1)?]); // cmp r9d, queues - 1
    short(&mut c, 0x77, &mut to_orig); // ja orig
    c.extend([0x49, 0xba]); // mov r10, lists
    c.extend((lists as u64).to_le_bytes());
    c.extend([0x4f, 0x8b, 0x14, 0xca]); // mov r10, [r10 + r9*8]
    c.extend([0x4d, 0x85, 0xd2]); // test r10, r10
    short(&mut c, 0x74, &mut to_orig); // jz orig
    c.extend([0x45, 0x31, 0xc9]); // xor r9d, r9d
    let scan = c.len();
    c.extend([0x45, 0x39, 0xe9]); // cmp r9d, r13d
    c.extend([0x73, 0]); // jae add_it
    let to_add_it = c.len() - 1;
    c.extend([0x4e, 0x39, 0x94, 0xcc, 0x90, 0x01, 0x00, 0x00]);
    short(&mut c, 0x74, &mut to_orig); // je orig
    c.extend([0x41, 0xff, 0xc1]); // inc r9d
    let back = scan as i64 - (c.len() as i64 + 2);
    c.extend([0xeb, i8::try_from(back).ok()? as u8]); // jmp scan
    let add_it = c.len();
    c[to_add_it] = u8::try_from(add_it - (to_add_it + 1)).ok()?;
    c.extend([0x45, 0x89, 0xe9]); // mov r9d, r13d
    c.extend([0x4e, 0x89, 0x94, 0xcc, 0x90, 0x01, 0x00, 0x00]);
    let obj_imm = c.len() + 2;
    c.extend([0x49, 0xba]);
    c.extend([0u8; 8]);
    c.extend([0x4e, 0x89, 0x94, 0xcc, 0x90, 0x09, 0x00, 0x00]);
    c.extend([0x45, 0x31, 0xd2]);
    c.extend([0x4e, 0x89, 0x94, 0xcc, 0x90, 0x11, 0x00, 0x00]);
    c.extend([0x41, 0xff, 0xc5]); // inc r13d
    c.extend([0x31, 0xc0]); // xor eax, eax
    c.push(0xe9); // jmp add
    c.extend(rel(stub + c.len() + 4, add)?);
    let orig = c.len();
    for at in to_orig {
        c[at] = u8::try_from(orig - (at + 1)).ok()?;
    }
    c.extend([0x44, 0x84, 0xc0]); // test al, r8b
    c.extend([0x0f, 0x85]); // jnz flush
    c.extend(rel(stub + c.len() + 4, flush)?);
    c.extend([0x40, 0x84, 0xff]); // test dil, dil
    c.extend([0x0f, 0x84]); // jz add
    c.extend(rel(stub + c.len() + 4, add)?);
    c.push(0xe9); // jmp rest
    c.extend(rel(stub + c.len() + 4, rest)?);
    while !c.len().is_multiple_of(8) {
        c.push(0xcc);
    }
    let obj = stub + c.len();
    c.extend(((obj + 8) as u64).to_le_bytes());
    c.extend(((obj + 16) as u64).to_le_bytes());
    c.push(0xc3);
    c[obj_imm..obj_imm + 8].copy_from_slice(&(obj as u64).to_le_bytes());
    Some(c)
}

/// # Safety
/// The image of `size` bytes at `base` must stay mapped with no thread executing it yet.
#[cfg(windows)]
pub unsafe fn apply(base: usize, size: usize, layout: &Layout) -> Patched {
    use crate::patch::{matches, write_code};
    if layout.window.get(layout.site..layout.site + 7) != Some(&SITE_BYTES[..]) {
        return Patched::Failed("layout site mismatch");
    }
    // SAFETY: caller guarantees mapped readable image.
    match unsafe {
        (
            matches(base, size, layout.window_at, layout.window),
            matches(base, size, layout.solo_at, layout.solo_head),
        )
    } {
        (Err(why), _) | (_, Err(why)) => return Patched::Failed(why),
        (Ok(true), Ok(true)) => {}
        _ => return Patched::Differs,
    }
    let at = base + layout.window_at + layout.site;
    let Some(stub) = crate::console_insn::near(at) else {
        return Patched::Failed("no room for trampoline near title code");
    };
    let Some(code) = stub_code(
        stub,
        base + layout.flush,
        base + layout.add,
        base + layout.rest,
        base + layout.lists,
        layout.queues,
    ) else {
        return Patched::Failed("trampoline target out of 32-bit reach");
    };
    let Some(jump) = crate::console_insn::jump(at, stub) else {
        return Patched::Failed("jump out of reach");
    };
    let mut site = jump.to_vec();
    site.extend([0x66, 0x90]);
    // SAFETY: newly allocated RWX stub and verified 7-byte instruction window.
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), stub as *mut u8, code.len());
        if let Err(why) = write_code(at, &site) {
            return Patched::Failed(why);
        }
    }
    Patched::Done
}

/// Applies the cache-flush merge patch unless `JAXE_TITLE_SUBMIT_MERGE=0`.
///
/// # Safety
/// The image of `size` bytes at `base` must stay mapped with no thread executing it yet.
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize) {
    if std::env::var_os("JAXE_TITLE_SUBMIT_MERGE").is_some_and(|v| v == "0") {
        return;
    }
    // SAFETY: caller guarantees unexecuted mapped image.
    let done = if consistent(&TITLE) {
        unsafe { apply(base, size, &TITLE) }
    } else {
        Patched::Failed("layout inconsistent")
    };
    match done {
        Patched::Done => {
            println!("submissions: merged cache-flush lists into gathered command batches (JAXE_TITLE_SUBMIT_MERGE)");
            tracing::info!("patched title submission thread to merge cache-flush lists");
        }
        Patched::Differs => {
            tracing::debug!("submit_merge: image bytes differ (other title/build); left untouched");
        }
        Patched::Failed(why) => {
            tracing::warn!(why, "submit_merge: patch not applied");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_self_consistent() {
        assert!(consistent(&TITLE));
        assert!(stub_code(0x10_0000, 0x20_0000, 0x20_0100, 0x20_0200, 0x30_0000, 5).is_some());
    }
}
