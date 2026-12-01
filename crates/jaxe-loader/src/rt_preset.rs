//! PC ray-tracing GI preset tuning (`JAXE_RT_PRESET=balanced|performance`,
//! off by default so stock Series X visuals are untouched unless requested).
//!
//! Patches the 256-byte Series X GI Preset 1 struct at `+0x6b4d860` after
//! verifying all 256 stock bytes:
//! - `balanced`: halves ScreenProbe rays (`1.0 -> 0.5`), max tile depth layers
//!   (`4 -> 2`), and GI budget (`24 -> 12`) while keeping half-res VBuffer and
//!   all GI features enabled, tightening glossy roughness cutoff and trimming
//!   far trace distance (`50m -> 35m`).
//! - `performance`: cuts ScreenProbe rays to `35%`, switches RT VBuffer /
//!   Reflection / Alpha targets to quarter-res, and uses Preset 0's smaller GI
//!   cache tier for smooth 60 FPS ray tracing on RX 7800 XT.

use crate::patch::Patched;

pub const PRESET1_AT: usize = 0x6b4_d860;
pub const PRESET_LEN: usize = 256;

pub const EXPECTED_PRESET1: [u8; PRESET_LEN] = [
    0x20, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40,
    0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x18, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x9a, 0x99, 0x99, 0x3e, 0xcd, 0xcc, 0xcc, 0x3e, 0x9a, 0x99, 0x99, 0x3e, 0x9a, 0x99, 0x99, 0x3e,
    0x00, 0x00, 0x00, 0x3f, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x3f, 0x00, 0x00, 0x00, 0x3f,
    0x00, 0x00, 0x80, 0x3e, 0x00, 0x00, 0x40, 0x3f, 0x00, 0x00, 0x80, 0x3e, 0x00, 0x00, 0x80, 0x3e,
    0x00, 0x00, 0x40, 0x3f, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x40, 0x3f, 0x00, 0x00, 0x40, 0x3f,
    0x00, 0x00, 0x40, 0x3f, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x40, 0x3f, 0x00, 0x00, 0x40, 0x3f,
    0x00, 0x00, 0x40, 0x3f, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x40, 0x3f, 0x00, 0x00, 0x40, 0x3f,
    0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x80, 0x3f, 0x01, 0x01, 0x01, 0x01,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00,
    0x04, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x48, 0x42,
    0x00, 0x00, 0x48, 0x42, 0x00, 0x00, 0x48, 0x42, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Balanced,
    Performance,
}

impl Preset {
    pub fn name(self) -> &'static str {
        match self {
            Preset::Balanced => "balanced",
            Preset::Performance => "performance",
        }
    }

    pub fn bytes(self) -> [u8; PRESET_LEN] {
        let mut out = EXPECTED_PRESET1;
        let put_u32 = |buf: &mut [u8; PRESET_LEN], off: usize, v: u32| {
            buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
        };
        let put_f32 = |buf: &mut [u8; PRESET_LEN], off: usize, v: f32| {
            buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
        };
        put_u32(&mut out, 0x04, 2);
        put_u32(&mut out, 0x40, 12);
        match self {
            Preset::Balanced => {
                put_f32(&mut out, 0x08, 0.5);
                for (off, v) in [(0x50, 0.2f32), (0x54, 0.3), (0x58, 0.2), (0x5c, 0.2)] {
                    put_f32(&mut out, off, v);
                }
                for off in [0xdc, 0xe0, 0xe4] {
                    put_f32(&mut out, off, 35.0);
                }
            }
            Preset::Performance => {
                put_f32(&mut out, 0x08, 0.35);
                for off in [0x20, 0x24, 0x28] {
                    put_u32(&mut out, off, 2);
                }
                for (off, v) in [(0x50, 0.15f32), (0x54, 0.25), (0x58, 0.15), (0x5c, 0.15)] {
                    put_f32(&mut out, off, v);
                }
                for base in [0x80, 0x90, 0xa0] {
                    put_f32(&mut out, base, 0.5);
                    put_f32(&mut out, base + 4, 1.0);
                    put_f32(&mut out, base + 8, 0.5);
                    put_f32(&mut out, base + 12, 0.5);
                }
                out[0xbc..=0xc0].fill(0);
                for off in [0xdc, 0xe0, 0xe4] {
                    put_f32(&mut out, off, 0.0);
                }
                put_u32(&mut out, 0xf8, 3);
            }
        }
        out
    }
}

pub fn parse(set: Option<&str>) -> Option<Preset> {
    match set.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("balanced" | "1") => Some(Preset::Balanced),
        Some("performance" | "perf" | "2") => Some(Preset::Performance),
        _ => None,
    }
}

/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its code yet.
#[cfg(windows)]
pub unsafe fn apply(base: usize, size: usize, preset: Preset) -> Patched {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    if PRESET1_AT.checked_add(PRESET_LEN).is_none_or(|end| end > size) {
        return Patched::Failed("outside the image");
    }
    let at = base + PRESET1_AT;
    // SAFETY: bounds checked above.
    let there = unsafe { std::slice::from_raw_parts(at as *const u8, PRESET_LEN) };
    if there != EXPECTED_PRESET1 {
        return Patched::Differs;
    }
    let patched = preset.bytes();
    let mut old = 0u32;
    // SAFETY: verified 256-byte `.data` preset in unexecuted image.
    unsafe {
        if VirtualProtect(at as *const _, PRESET_LEN, PAGE_READWRITE, &mut old) == 0 {
            return Patched::Failed("VirtualProtect failed");
        }
        std::ptr::copy_nonoverlapping(patched.as_ptr(), at as *mut u8, PRESET_LEN);
        VirtualProtect(at as *const _, PRESET_LEN, old, &mut old);
    }
    Patched::Done
}

/// Applies `JAXE_RT_PRESET` if set (`balanced` or `performance`).
///
/// # Safety
/// Same as [`apply`].
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize) {
    let Some(preset) = parse(std::env::var("JAXE_RT_PRESET").ok().as_deref()) else {
        return;
    };
    // SAFETY: caller guarantees mapped unexecuted image.
    if unsafe { apply(base, size, preset) } == Patched::Done {
        println!("rt preset: applied {} GI profile (JAXE_RT_PRESET)", preset.name());
        tracing::info!(preset = preset.name(), "patched RTGI preset 1 table");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_modify_expected_offsets() {
        let u32_at = |b: &[u8; PRESET_LEN], off: usize| {
            u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
        };
        let f32_at = |b: &[u8; PRESET_LEN], off: usize| {
            f32::from_le_bytes(b[off..off + 4].try_into().unwrap())
        };
        assert_eq!(f32_at(&EXPECTED_PRESET1, 0x08), 1.0);
        let bal = Preset::Balanced.bytes();
        assert_eq!(f32_at(&bal, 0x08), 0.5);
        assert_eq!(u32_at(&bal, 0x20), 1);
        let perf = Preset::Performance.bytes();
        assert_eq!(f32_at(&perf, 0x08), 0.35);
        assert_eq!(u32_at(&perf, 0x20), 2);
        assert_eq!(u32_at(&perf, 0xf8), 3);
    }
}
