//! Experimental glass screen-space reflections (`JAXE_GLASS_SSR=1`, off by default).
//!
//! Flips the single immediate byte of `test cl, 5` -> `test cl, 7` in the
//! reflection pre-pass selector so glass surfaces (`1 << 1`) run
//! `CS_RayPrePass_Alpha_SSR` for reflections even when hardware/BVH RT is off.
//! Strictly byte-verified across 16 surrounding bytes.

use crate::patch::Patched;

pub const SITE_AT: usize = 0x359_2854;
pub const MASK_OFFSET: usize = 2;
pub const EXPECTED: [u8; 16] = [
    0xf6, 0xc1, 0x05, 0x0f, 0x95, 0xc1, 0x89, 0xca, 0xf6, 0xd2, 0x08, 0xc2, 0xf6, 0xc2, 0x01, 0x74,
];
pub const MASK_WITH_GLASS: u8 = 0x07;

pub fn parse(set: Option<&str>) -> bool {
    matches!(set.map(str::trim), Some("1" | "on" | "true"))
}

/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its code yet.
#[cfg(windows)]
pub unsafe fn apply(base: usize, size: usize) -> Patched {
    use crate::patch::{matches, write_code};
    // SAFETY: caller guarantees mapped readable image.
    match unsafe { matches(base, size, SITE_AT, &EXPECTED) } {
        Err(why) => return Patched::Failed(why),
        Ok(false) => return Patched::Differs,
        Ok(true) => {}
    }
    // SAFETY: verified single immediate byte in unexecuted image.
    match unsafe { write_code(base + SITE_AT + MASK_OFFSET, &[MASK_WITH_GLASS]) } {
        Ok(()) => Patched::Done,
        Err(why) => Patched::Failed(why),
    }
}

/// Applies `JAXE_GLASS_SSR=1` if requested.
///
/// # Safety
/// Same as [`apply`].
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize) {
    if !parse(std::env::var("JAXE_GLASS_SSR").ok().as_deref()) {
        return;
    }
    // SAFETY: caller guarantees mapped unexecuted image.
    if unsafe { apply(base, size) } == Patched::Done {
        println!("glass SSR: enabled glass screen-space reflection pre-pass (JAXE_GLASS_SSR)");
        tracing::info!("patched glass SSR pre-pass mask 0x05 -> 0x07");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flag() {
        assert!(!parse(None));
        assert!(!parse(Some("0")));
        assert!(parse(Some("1")));
        assert!(parse(Some("on")));
    }
}
