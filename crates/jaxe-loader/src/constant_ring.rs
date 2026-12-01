//! Patches the title's per-frame constant ring at PE load time (byte-verified;
//! cleanly no-ops on other builds/titles):
//! - `JAXE_TITLE_CBV_ALIGN`: raises constant buffer alignment from 16 bytes
//!   (Xbox D3D12.X) to 256 bytes (native PC D3D12 CBV alignment) so the GPU
//!   layer binds ~23,000 per-draw and root CBVs in place without per-draw
//!   copying (`all` by default; `256`/`views` for per-draw views only; `0`/`off`
//!   leaves the title untouched).
//! - `JAXE_TITLE_RING_PAGES`: widens the constant ring from 32 pages of 256 KiB
//!   (8 MiB) to `32..=256` pages (defaults to `64` = 16 MiB whenever 256-byte
//!   CBV alignment is active so the larger stride never stalls waiting for free
//!   ring pages).

use crate::patch::Patched;

/// One immediate operand site in the title PE image.
pub struct Immediate {
    pub window: usize,
    pub imm: usize,
    pub bytes: &'static [u8],
}

/// Six per-draw constant buffer allocation sites (`mov r8d, 10h ; ... ; call`).
pub const VIEWS: [Immediate; 6] = [
    Immediate {
        window: 0x378dd,
        imm: 2,
        bytes: &[0x41, 0xb8, 0x10, 0x00, 0x00, 0x00, 0x89, 0xf2, 0xe8, 0xf6, 0x7a, 0xd6, 0x04],
    },
    Immediate {
        window: 0x4d9f530,
        imm: 2,
        bytes: &[
            0x41, 0xb8, 0x10, 0x00, 0x00, 0x00, 0x4c, 0x89, 0xe1, 0x89, 0xda, 0xe8, 0xa0, 0xfe,
            0xff, 0xff,
        ],
    },
    Immediate {
        window: 0x248d6ed,
        imm: 2,
        bytes: &[0x41, 0xb8, 0x10, 0x00, 0x00, 0x00, 0x89, 0xfa, 0xe8, 0xe6, 0x1c, 0x91, 0x02],
    },
    Immediate {
        window: 0x4c11d,
        imm: 2,
        bytes: &[0x41, 0xb8, 0x10, 0x00, 0x00, 0x00, 0x89, 0xf2, 0xe8, 0xf6, 0x62, 0xde, 0x04],
    },
    Immediate {
        window: 0x4eeccd0,
        imm: 2,
        bytes: &[
            0x41, 0xb8, 0x10, 0x00, 0x00, 0x00, 0x4c, 0x89, 0xe1, 0x89, 0xf2, 0xe8, 0x40, 0x57,
            0xf4, 0xff,
        ],
    },
    Immediate {
        window: 0x248d79d,
        imm: 2,
        bytes: &[0x41, 0xb8, 0x10, 0x00, 0x00, 0x00, 0x89, 0xfa, 0xe8, 0x76, 0x4c, 0x9a, 0x02],
    },
];

/// Constant ring page count (`mov r14d, 20h` = 32 pages of 256 KiB).
pub const PAGES: Immediate = Immediate {
    window: 0x5c5ff43,
    imm: 9,
    bytes: &[
        0x48, 0xc7, 0xc1, 0x00, 0x00, 0xff, 0xff, 0x41, 0xbe, 0x20, 0x00, 0x00, 0x00, 0x41, 0xbf,
        0x00, 0x00, 0x04, 0x00,
    ],
};

/// Constant ring allocation entry (`push rsi ; sub rsp, 20h ; ...`).
pub struct Entry {
    pub at: usize,
    pub bytes: &'static [u8],
}

pub const ENTRIES: [Entry; 2] = [
    Entry {
        at: 0x4d9f3e0,
        bytes: &[
            0x56, 0x48, 0x83, 0xec, 0x20, 0xe8, 0x16, 0x00, 0x00, 0x00, 0x48, 0x89, 0xc1, 0x48,
            0x89, 0xc6, 0xe8, 0x2b, 0x00, 0x00, 0x00, 0x48, 0x89, 0xf0, 0x48, 0x83, 0xc4, 0x20,
            0x5e, 0xc3,
        ],
    },
    Entry {
        at: 0x4e32420,
        bytes: &[
            0x56, 0x48, 0x83, 0xec, 0x20, 0xe8, 0x16, 0x00, 0x00, 0x00, 0x48, 0x89, 0xc1, 0x48,
            0x89, 0xc6, 0xe8, 0xeb, 0xcf, 0xf6, 0xff, 0x48, 0x89, 0xf0, 0x48, 0x83, 0xc4, 0x20,
            0x5e, 0xc3,
        ],
    },
];

const ENTRY_HEAD: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x20];

pub const CBV_ALIGN: u32 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Off,
    Views,
    All,
}

pub fn parse_align(spec: &str) -> Option<Align> {
    match spec.trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" | "16" => Some(Align::Off),
        "1" | "on" | "256" | "views" => Some(Align::Views),
        "all" => Some(Align::All),
        _ => None,
    }
}

pub fn parse_pages(spec: &str) -> Option<u32> {
    spec.trim().parse::<u32>().ok().filter(|n| (32..=256).contains(n))
}

pub fn with_immediate(site: &Immediate, value: u32) -> Vec<u8> {
    let mut out = site.bytes.to_vec();
    out[site.imm..site.imm + 4].copy_from_slice(&value.to_le_bytes());
    out
}

#[cfg(windows)]
fn entry_stub(at: usize, stub: usize) -> Option<Vec<u8>> {
    let a = CBV_ALIGN.to_le_bytes();
    let mut out = vec![0x41, 0x81, 0xf8, a[0], a[1], a[2], a[3]]; // cmp r8d, 256
    out.extend([0x73, 0x06]); // jae past mov
    out.extend([0x41, 0xb8, a[0], a[1], a[2], a[3]]); // mov r8d, 256
    out.extend(ENTRY_HEAD); // push rsi ; sub rsp, 20h
    let back = crate::console_insn::jump(stub + out.len(), at + ENTRY_HEAD.len())?;
    out.extend(back);
    Some(out)
}

/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its code yet.
#[cfg(windows)]
pub unsafe fn apply_immediates(
    base: usize,
    size: usize,
    sites: &[Immediate],
    value: u32,
) -> Vec<Patched> {
    use crate::patch::{matches, write_code};
    sites
        .iter()
        .map(|site| {
            // SAFETY: caller guarantees mapped readable image.
            match unsafe { matches(base, size, site.window, site.bytes) } {
                Err(why) => Patched::Failed(why),
                Ok(false) => Patched::Differs,
                Ok(true) => {
                    let code = &with_immediate(site, value)[site.imm..site.imm + 4];
                    // SAFETY: verified immediate inside mapped image; no thread running yet.
                    match unsafe { write_code(base + site.window + site.imm, code) } {
                        Ok(()) => Patched::Done,
                        Err(why) => Patched::Failed(why),
                    }
                }
            }
        })
        .collect()
}

/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its code yet.
#[cfg(windows)]
pub unsafe fn apply_entries(base: usize, size: usize, entries: &[Entry]) -> Vec<Patched> {
    use crate::patch::{matches, write_code};
    let mut room: Option<(usize, usize)> = None;
    entries
        .iter()
        .map(|entry| {
            if !entry.bytes.starts_with(&ENTRY_HEAD) {
                return Patched::Failed("not an entry of the expected form");
            }
            // SAFETY: caller guarantees mapped readable image.
            match unsafe { matches(base, size, entry.at, entry.bytes) } {
                Err(why) => return Patched::Failed(why),
                Ok(false) => return Patched::Differs,
                Ok(true) => {}
            }
            let at = base + entry.at;
            if room.is_none() {
                room = crate::console_insn::near(at).map(|place| (place, 0));
            }
            let Some((place, used)) = room.as_mut() else {
                return Patched::Failed("no room for code near title");
            };
            let stub = *place + *used;
            let (Some(body), Some(jump)) =
                (entry_stub(at, stub), crate::console_insn::jump(at, stub))
            else {
                return Patched::Failed("out of reach");
            };
            if *used + body.len() > crate::console_insn::STUBS_LEN {
                return Patched::Failed("no room for code near title");
            }
            // SAFETY: private RWX stub memory; verified 5-byte prologue in unexecuted image.
            unsafe {
                std::ptr::copy_nonoverlapping(body.as_ptr(), stub as *mut u8, body.len());
                if let Err(why) = write_code(at, &jump) {
                    return Patched::Failed(why);
                }
            }
            *used += body.len().next_multiple_of(16);
            Patched::Done
        })
        .collect()
}

/// Applies constant-ring alignment & sizing patches (`JAXE_TITLE_CBV_ALIGN`,
/// default `all`; `JAXE_TITLE_RING_PAGES`, default `64` when CBV alignment is on).
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its code yet.
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize) {
    let count = |done: &[Patched]| done.iter().filter(|d| **d == Patched::Done).count();
    let align = match std::env::var("JAXE_TITLE_CBV_ALIGN") {
        Ok(spec) => parse_align(&spec).unwrap_or(Align::Off),
        Err(_) => Align::All,
    };
    if align != Align::Off {
        // SAFETY: caller guarantees mapped unexecuted image.
        let views = unsafe { apply_immediates(base, size, &VIEWS, CBV_ALIGN) };
        let entries = if align == Align::All {
            // SAFETY: caller guarantees mapped unexecuted image.
            unsafe { apply_entries(base, size, &ENTRIES) }
        } else {
            Vec::new()
        };
        let (v, e) = (count(&views), count(&entries));
        if v > 0 || e > 0 {
            println!(
                "constant ring: 256-byte CBV alignment active ({v}/{} views, {e}/{} alloc entries)",
                VIEWS.len(),
                ENTRIES.len()
            );
            tracing::info!(views = v, entries = e, ?align, "patched title constant ring CBV alignment");
        }
    }
    let pages = match std::env::var("JAXE_TITLE_RING_PAGES") {
        Ok(spec) => parse_pages(&spec),
        Err(_) => (align != Align::Off).then_some(64),
    };
    if let Some(pages) = pages
        && pages > 32
    {
        // SAFETY: caller guarantees mapped unexecuted image.
        let done = unsafe { apply_immediates(base, size, std::slice::from_ref(&PAGES), pages) };
        if count(&done) == 1 {
            let mib = pages / 4;
            println!("constant ring: widened to {pages} pages ({mib} MiB; stock 8 MiB)");
            tracing::info!(pages, mib, "patched title constant ring page count");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_ask_for_16_bytes_then_call_alloc() {
        let targets = [
            ENTRIES[0].at,
            ENTRIES[0].at,
            ENTRIES[0].at,
            ENTRIES[1].at,
            ENTRIES[1].at,
            ENTRIES[1].at,
        ];
        for (site, wanted) in VIEWS.iter().zip(targets) {
            assert_eq!(&site.bytes[..6], &[0x41, 0xb8, 0x10, 0x00, 0x00, 0x00]);
            assert_eq!(site.imm, 2);
            let n = site.bytes.len();
            assert_eq!(site.bytes[n - 5], 0xe8);
            let rel = i32::from_le_bytes(site.bytes[n - 4..].try_into().unwrap());
            let target = (site.window + n) as i64 + i64::from(rel);
            assert_eq!(target, wanted as i64);
        }
        assert_eq!(
            &with_immediate(&VIEWS[0], CBV_ALIGN)[..6],
            &[0x41, 0xb8, 0x00, 0x01, 0x00, 0x00]
        );
        assert_eq!(
            &PAGES.bytes[PAGES.imm - 2..PAGES.imm + 4],
            &[0x41, 0xbe, 0x20, 0, 0, 0]
        );
        for entry in &ENTRIES {
            assert!(entry.bytes.starts_with(&ENTRY_HEAD));
            let rel = i32::from_le_bytes(entry.bytes[6..10].try_into().unwrap());
            assert_eq!(entry.at as i64 + 10 + i64::from(rel), entry.at as i64 + 0x20);
        }
    }

    #[test]
    fn parses_switches() {
        assert_eq!(parse_align("all"), Some(Align::All));
        assert_eq!(parse_align("256"), Some(Align::Views));
        assert_eq!(parse_align("0"), Some(Align::Off));
        assert_eq!(parse_align("512"), None);
        assert_eq!(parse_pages("64"), Some(64));
        assert_eq!(parse_pages("16"), None);
        assert_eq!(parse_pages("300"), None);
    }
}
