//! Overrides hidden enum graphics quality settings in the title's live
//! `rage__fwSystemSettingsCollection` (`JAXE_TITLE_QUALITY=name=value,...`,
//! off when unset).
//!
//! Because the console build stripped enum names from `settings.xml`, 26+
//! graphics quality knobs (`directionalShadowQuality`, `localShadowQuality`,
//! `globalIlluminationQuality`, `volumetricsQuality`, `hairQuality`,
//! `tessellation`, `reflectionQuality`, `waterQuality`, etc.) cannot be tuned
//! via XML. This byte-verified patch hooks `GetCurrentSettings` and
//! `ApplySystemSettingsToRenderer` so every reader and live settings listener
//! sees the requested enum values without touching `settings.xml`.

use crate::patch::Patched;

pub struct Knob {
    pub name: &'static str,
    pub offset: usize,
    pub max: u32,
}

pub const KNOBS: &[Knob] = &[
    Knob { name: "ambientLightingQuality", offset: 0x44, max: 7 },
    Knob { name: "directionalShadowQuality", offset: 0x50, max: 3 },
    Knob { name: "globalIlluminationQuality", offset: 0x58, max: 7 },
    Knob { name: "hairQuality", offset: 0x60, max: 7 },
    Knob { name: "lightingQuality", offset: 0x64, max: 7 },
    Knob { name: "localShadowQuality", offset: 0x68, max: 3 },
    Knob { name: "mirrorQuality", offset: 0x6c, max: 7 },
    Knob { name: "particleQuality", offset: 0x70, max: 7 },
    Knob { name: "reflectionQuality", offset: 0x74, max: 7 },
    Knob { name: "tessellation", offset: 0x80, max: 7 },
    Knob { name: "textureQuality", offset: 0x84, max: 7 },
    Knob { name: "volumetricsQuality", offset: 0x88, max: 7 },
    Knob { name: "waterQuality", offset: 0x8c, max: 7 },
    Knob { name: "decalQuality", offset: 0xb0, max: 7 },
    Knob { name: "particleLightingQuality", offset: 0x128, max: 7 },
    Knob { name: "scatteringVolumeQuality", offset: 0x148, max: 7 },
    Knob { name: "terrainQuality", offset: 0x16c, max: 7 },
    Knob { name: "terrainShadowQuality", offset: 0x170, max: 7 },
    Knob { name: "treeQuality", offset: 0x178, max: 7 },
    Knob { name: "imposterQuality", offset: 0x180, max: 7 },
    Knob { name: "volumetricsLightingQuality", offset: 0x190, max: 7 },
    Knob { name: "waterLightingQuality", offset: 0x19c, max: 7 },
    Knob { name: "waterReflectionQuality", offset: 0x1ac, max: 7 },
    Knob { name: "waterRefractionQuality", offset: 0x1b0, max: 7 },
    Knob { name: "waterSimulationQuality", offset: 0x1b4, max: 7 },
    Knob { name: "waterTessellationQuality", offset: 0x1bc, max: 7 },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Store {
    pub offset: usize,
    pub value: u32,
}

pub fn parse(spec: &str) -> Result<Vec<Store>, String> {
    let mut stores: Vec<Store> = Vec::new();
    for item in spec.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
        let (name, value) = item
            .split_once('=')
            .ok_or_else(|| format!("{item}: expected name=value"))?;
        let knob = KNOBS
            .iter()
            .find(|k| k.name.eq_ignore_ascii_case(name.trim()))
            .ok_or_else(|| format!("{}: unknown quality knob", name.trim()))?;
        let value: u32 = value
            .trim()
            .parse()
            .map_err(|_| format!("{item}: value must be an integer"))?;
        if value > knob.max {
            return Err(format!("{item}: max is {}", knob.max));
        }
        stores.retain(|s| s.offset != knob.offset);
        stores.push(Store { offset: knob.offset, value });
    }
    if stores.is_empty() {
        return Err("empty specification".into());
    }
    Ok(stores)
}

pub fn name_of(offset: usize) -> &'static str {
    KNOBS.iter().find(|k| k.offset == offset).map_or("?", |k| k.name)
}

pub fn asked() -> Option<Vec<Store>> {
    let spec = std::env::var("JAXE_TITLE_QUALITY").ok()?;
    if spec.trim().is_empty() {
        return None;
    }
    match parse(&spec) {
        Ok(stores) => Some(stores),
        Err(why) => {
            eprintln!("jaxe: JAXE_TITLE_QUALITY={spec}: {why}");
            None
        }
    }
}

pub struct Layout {
    pub thunk_at: usize,
    pub thunk: &'static [u8],
    pub getter_at: usize,
    pub getter_head: &'static [u8],
    pub apply_at: usize,
    pub apply_head: &'static [u8],
}

pub const PROLOGUE: [u8; 8] = [0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38];

pub const TITLE: Layout = Layout {
    thunk_at: 0x504_c1b0,
    thunk: &[0xe9, 0x0b, 0x00, 0x00, 0x00],
    getter_at: 0x504_c1c0,
    getter_head: &[
        0x48, 0x83, 0xec, 0x28, 0x48, 0x8b, 0x05, 0x15, 0x7b, 0xa8, 0x05, 0x48, 0x8d, 0x15, 0x3e,
        0x78, 0x02, 0x00, 0x48, 0x8b, 0x48, 0x08, 0x48, 0x8b, 0x01, 0x48, 0x8b, 0x40, 0x48,
    ],
    apply_at: 0x224_34a0,
    apply_head: &[
        0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38, 0xc5, 0xf8, 0x29, 0x74, 0x24, 0x20, 0x89,
        0xd3, 0x48, 0x89, 0xce, 0x84, 0xd2,
    ],
};

fn rel(end: usize, to: usize) -> Option<[u8; 4]> {
    Some(i32::try_from(to as i64 - end as i64).ok()?.to_le_bytes())
}

fn stores_code(modrm: u8, stores: &[Store]) -> Option<Vec<u8>> {
    let mut code = Vec::with_capacity(stores.len() * 10);
    for s in stores {
        code.extend([0xc7, modrm]);
        code.extend(u32::try_from(s.offset).ok()?.to_le_bytes());
        code.extend(s.value.to_le_bytes());
    }
    Some(code)
}

fn getter_stub(stub: usize, getter: usize, stores: &[Store]) -> Option<Vec<u8>> {
    let mut code = vec![0x48, 0x83, 0xec, 0x28, 0xe8];
    code.extend(rel(stub + 9, getter)?);
    code.extend([0x48, 0x83, 0xc4, 0x28]);
    code.extend(stores_code(0x80, stores)?);
    code.push(0xc3);
    Some(code)
}

fn apply_stub(stub: usize, apply: usize, stores: &[Store]) -> Option<Vec<u8>> {
    let mut code = stores_code(0x81, stores)?;
    code.extend(PROLOGUE);
    code.push(0xe9);
    let end = stub + code.len() + 4;
    code.extend(rel(end, apply + PROLOGUE.len())?);
    Some(code)
}

/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its code yet.
#[cfg(windows)]
pub unsafe fn apply(base: usize, size: usize, layout: &Layout, stores: &[Store]) -> Patched {
    use crate::patch::{matches, write_code};
    if layout.thunk.len() != 5 || layout.thunk[0] != 0xe9 || !layout.apply_head.starts_with(&PROLOGUE) {
        return Patched::Failed("layout sites are not a jump and prologue");
    }
    let jumps_to = (layout.thunk_at + 5) as i64
        + i64::from(i32::from_le_bytes(layout.thunk[1..5].try_into().unwrap_or_default()));
    if jumps_to != layout.getter_at as i64 {
        return Patched::Failed("thunk does not jump to getter");
    }
    // SAFETY: caller guarantees mapped readable image.
    let same = unsafe {
        [
            matches(base, size, layout.thunk_at, layout.thunk),
            matches(base, size, layout.getter_at, layout.getter_head),
            matches(base, size, layout.apply_at, layout.apply_head),
        ]
    };
    for s in same {
        match s {
            Err(why) => return Patched::Failed(why),
            Ok(false) => return Patched::Differs,
            Ok(true) => {}
        }
    }
    let thunk = base + layout.thunk_at;
    let apply = base + layout.apply_at;
    let Some(stubs) = crate::console_insn::near(thunk) else {
        return Patched::Failed("no room for code near title");
    };
    let Some(getter_code) = getter_stub(stubs, base + layout.getter_at, stores) else {
        return Patched::Failed("out of reach");
    };
    let apply_stub_at = stubs + getter_code.len().next_multiple_of(16);
    let Some(apply_code) = apply_stub(apply_stub_at, apply, stores) else {
        return Patched::Failed("out of reach");
    };
    let (Some(to_getter), Some(to_apply)) =
        (rel(thunk + 5, stubs), rel(apply + 5, apply_stub_at))
    else {
        return Patched::Failed("out of reach");
    };
    let mut thunk_code = vec![0xe9];
    thunk_code.extend(to_getter);
    let mut apply_jump = vec![0xe9];
    apply_jump.extend(to_apply);
    apply_jump.extend([0x0f, 0x1f, 0x00]); // 3-byte NOP covering 8-byte prologue
    // SAFETY: private RWX stub memory; verified instructions in unexecuted image.
    unsafe {
        std::ptr::copy_nonoverlapping(getter_code.as_ptr(), stubs as *mut u8, getter_code.len());
        std::ptr::copy_nonoverlapping(
            apply_code.as_ptr(),
            apply_stub_at as *mut u8,
            apply_code.len(),
        );
        if let Err(why) = write_code(apply, &apply_jump) {
            return Patched::Failed(why);
        }
        if let Err(why) = write_code(thunk, &thunk_code) {
            return Patched::Failed(why);
        }
    }
    Patched::Done
}

/// Applies `JAXE_TITLE_QUALITY` enum overrides if configured.
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its code yet.
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize) {
    let Some(stores) = asked() else {
        return;
    };
    let what = stores
        .iter()
        .map(|s| format!("{}={}", name_of(s.offset), s.value))
        .collect::<Vec<_>>()
        .join(", ");
    // SAFETY: caller guarantees mapped unexecuted image.
    if unsafe { apply(base, size, &TITLE, &stores) } == Patched::Done {
        println!("quality: live settings hold {what} (JAXE_TITLE_QUALITY)");
        tracing::info!(levels = %what, "patched title quality settings getter/apply");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_knobs() {
        let s = parse("directionalShadowQuality=1, localshadowquality = 0").unwrap();
        assert_eq!(
            s,
            vec![Store { offset: 0x50, value: 1 }, Store { offset: 0x68, value: 0 }]
        );
        assert!(parse("directionalShadowQuality=4").is_err());
        assert!(parse("unknownKnob=1").is_err());
    }
}
