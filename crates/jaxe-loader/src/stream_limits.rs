//! Adjusts console-sized streaming ring and per-frame texture job list caps
//! at PE load time (byte-verified; cleanly no-ops on other builds/titles):
//! - `JAXE_TITLE_STREAM_RING` (default `32`, range `16..=64`): raises the
//!   title's 16-slot DirectStorage batch ring so fast driving never saturates
//!   the ring into `Sleep(1)` polls.
//! - `JAXE_TITLE_TEX_JOB_CAPS` (default `2`, range `1..=4`): raises per-frame
//!   texture level job list caps so streaming queues drain without lag.

use crate::patch::Patched;

pub struct Field {
    pub at: usize,
    pub width: usize,
    pub original: u32,
}

pub struct Window {
    pub at: usize,
    pub bytes: &'static [u8],
    pub fields: &'static [Field],
}

pub const RING: Window = Window {
    at: 0x28c_b7d0,
    bytes: &[
        0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28, 0x48, 0x83, 0x3d, 0xa7, 0x28, 0x37,
        0x07, 0x00, 0x0f, 0x85, 0x14, 0x01, 0x00, 0x00, 0xb9, 0x80, 0x00, 0x00, 0x00, 0xe8, 0x3f,
        0xb9, 0x6c, 0x02, 0x48, 0x8d, 0x35, 0x88, 0xa6, 0x02, 0x05, 0x48, 0x89, 0x05, 0x89, 0x28,
        0x37, 0x07, 0xc6, 0x05, 0xb9, 0x28, 0x37, 0x07, 0x00, 0xc7, 0x05, 0xa8, 0x28, 0x37, 0x07,
        0xff, 0x0f, 0x00, 0x00, 0x48, 0x8b, 0x05, 0x69, 0xa6, 0x02, 0x05, 0x48, 0x89, 0xf1, 0xba,
        0x00, 0x10, 0x00, 0x00, 0x41, 0xb0, 0x01, 0x41, 0xb9, 0x02, 0x00, 0x00, 0x00, 0xc7, 0x44,
        0x24, 0x20, 0x00, 0x00, 0x00, 0x00, 0xff, 0x90, 0x10, 0x02, 0x00, 0x00, 0x0f, 0xb6, 0x0d,
        0x82, 0x28, 0x37, 0x07, 0x48, 0x8b, 0x15, 0x44, 0x28, 0x37, 0x07, 0x41, 0x89, 0xc8, 0x41,
        0xc1, 0xe0, 0x03, 0x4a, 0x89, 0x04, 0x02, 0x48, 0x8b, 0x05, 0x32, 0x28, 0x37, 0x07, 0x4a,
        0x83, 0x3c, 0x00, 0x00, 0x74, 0x0f, 0xff, 0xc1, 0x88, 0x0d, 0x5a, 0x28, 0x37, 0x07, 0x80,
        0xf9, 0x10, 0x72, 0xa6,
    ],
    fields: &[
        Field { at: 0x18, width: 4, original: 0x80 },
        Field { at: 0x97, width: 1, original: 0x10 },
    ],
};

pub const CAPS: Window = Window {
    at: 0x3bd_d9b0,
    bytes: &[
        0x83, 0xf9, 0x01, 0xb8, 0x00, 0x00, 0x10, 0x00, 0x41, 0xb9, 0x00, 0x04, 0x00, 0x00, 0xba,
        0x00, 0x02, 0x00, 0x00, 0x41, 0xb8, 0x80, 0x00, 0x00, 0x00, 0x44, 0x0f, 0x44, 0xc8, 0x0f,
        0x44, 0xd0, 0x44, 0x0f, 0x44, 0xc0, 0x44, 0x89, 0x0d, 0xed, 0x07, 0x06, 0x06, 0x89, 0x15,
        0xe3, 0x07, 0x06, 0x06, 0x44, 0x89, 0x05, 0xd8, 0x07, 0x06, 0x06, 0xc3,
    ],
    fields: &[
        Field { at: 10, width: 4, original: 0x400 },
        Field { at: 15, width: 4, original: 0x200 },
        Field { at: 21, width: 4, original: 0x80 },
    ],
};

pub fn parse_ring(spec: &str) -> Option<u32> {
    spec.trim().parse::<u32>().ok().filter(|n| (16..=64).contains(n))
}

pub fn parse_caps(spec: &str) -> Option<u32> {
    spec.trim().parse::<u32>().ok().filter(|x| (1..=4).contains(x))
}

pub fn with_values(window: &Window, values: &[u32]) -> Option<Vec<u8>> {
    if values.len() != window.fields.len() {
        return None;
    }
    let mut out = window.bytes.to_vec();
    for (field, &value) in window.fields.iter().zip(values) {
        let bytes = value.to_le_bytes();
        if (field.width == 1 && value > 0xff) || (field.width != 1 && field.width != 4) {
            return None;
        }
        out.get_mut(field.at..field.at + field.width)?
            .copy_from_slice(&bytes[..field.width]);
    }
    Some(out)
}

/// # Safety
/// The image of `size` bytes at `base` must stay mapped with no thread executing it yet.
#[cfg(windows)]
pub unsafe fn apply(base: usize, size: usize, window: &Window, values: &[u32]) -> Patched {
    use crate::patch::{matches, write_code};
    let Some(code) = with_values(window, values) else {
        return Patched::Failed("value does not fit field");
    };
    // SAFETY: caller guarantees mapped readable image.
    match unsafe { matches(base, size, window.at, window.bytes) } {
        Err(why) => return Patched::Failed(why),
        Ok(false) => return Patched::Differs,
        Ok(true) => {}
    }
    for field in window.fields {
        let at = field.at..field.at + field.width;
        // SAFETY: verified instruction immediate; no thread executing yet.
        if let Err(why) = unsafe { write_code(base + window.at + field.at, &code[at]) } {
            return Patched::Failed(why);
        }
    }
    Patched::Done
}

/// Applies streaming ring & job-cap sizing patches (`JAXE_TITLE_STREAM_RING`,
/// default `32`, `16` = untouched; `JAXE_TITLE_TEX_JOB_CAPS`, default `2`, `1` = untouched).
///
/// # Safety
/// The image of `size` bytes at `base` must stay mapped with no thread executing it yet.
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize) {
    let ring = match std::env::var("JAXE_TITLE_STREAM_RING") {
        Ok(spec) => parse_ring(&spec).unwrap_or(16),
        Err(_) => 32,
    };
    if ring > 16 {
        // SAFETY: caller guarantees mapped unexecuted image.
        let done = unsafe { apply(base, size, &RING, &[ring * 8, ring]) };
        if done == Patched::Done {
            println!("streaming: raised title batch ring to {ring} slots (JAXE_TITLE_STREAM_RING)");
            tracing::info!(batches = ring, "patched title streaming batch ring");
        }
    }
    let caps = match std::env::var("JAXE_TITLE_TEX_JOB_CAPS") {
        Ok(spec) => parse_caps(&spec).unwrap_or(1),
        Err(_) => 2,
    };
    if caps > 1 {
        let f = CAPS.fields;
        let vals = [f[0].original * caps, f[1].original * caps, f[2].original * caps];
        // SAFETY: caller guarantees mapped unexecuted image.
        let done = unsafe { apply(base, size, &CAPS, &vals) };
        if done == Patched::Done {
            println!(
                "streaming: raised texture job caps to {}/{}/{} per frame (JAXE_TITLE_TEX_JOB_CAPS)",
                vals[0], vals[1], vals[2]
            );
            tracing::info!(?vals, "patched title texture job caps");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_originals_match_window_bytes() {
        for window in [&RING, &CAPS] {
            for f in window.fields {
                let mut b = [0u8; 4];
                b[..f.width].copy_from_slice(&window.bytes[f.at..f.at + f.width]);
                assert_eq!(u32::from_le_bytes(b), f.original);
            }
        }
        assert!(with_values(&RING, &[256, 32]).is_some());
        assert!(with_values(&CAPS, &[2048, 1024, 256]).is_some());
    }
}
