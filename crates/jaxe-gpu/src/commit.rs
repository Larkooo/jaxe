//! Windows commit-limit safety valve (`JAXE_COMMIT_VALVE`, on by default; `0`
//! disables).
//!
//! On AMD D3D12 drivers, even `DEFAULT` heap (VRAM) allocations charge 1:1
//! against Windows' system commit limit. Exhausting commit causes file reads
//! and allocations to fail with `ERROR_NO_SYSTEM_RESOURCES` even when tens of
//! gigabytes of physical RAM appear free.
//!
//! Samples `GlobalMemoryStatusEx().ullAvailPageFile` during periodic sweeps:
//! - Below `LOW` (8 GiB, `JAXE_COMMIT_LOW_MB`): tightens cache idle durations.
//! - Below `FLOOR` (4 GiB, `JAXE_COMMIT_FLOOR_MB`, hysteresis +2 GiB): drains
//!   regenerable caches (upq bounce pool, prelude pool, 64 KiB pre-alloc pool,
//!   spare chunks) and compacts the process heap.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

const MIB: u64 = 1 << 20;
const LOW: u64 = 8 << 30;
const FLOOR: u64 = 4 << 30;
const AGAIN: u64 = 2 << 30;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("JAXE_COMMIT_VALVE").is_none_or(|v| v != "0"))
}

fn mib_setting(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(default, |mb| mb * MIB)
}

fn low_line() -> u64 {
    static BYTES: OnceLock<u64> = OnceLock::new();
    *BYTES.get_or_init(|| mib_setting("JAXE_COMMIT_LOW_MB", LOW))
}

fn floor() -> u64 {
    static BYTES: OnceLock<u64> = OnceLock::new();
    *BYTES.get_or_init(|| mib_setting("JAXE_COMMIT_FLOOR_MB", FLOOR))
}

static HEADROOM: AtomicU64 = AtomicU64::new(u64::MAX);
static PRESSED: AtomicBool = AtomicBool::new(false);
static LOW_NOW: AtomicBool = AtomicBool::new(false);
static COMPACTED_AT: AtomicU64 = AtomicU64::new(0);
static WAS_ENGAGED: AtomicBool = AtomicBool::new(false);
static ENGAGED: AtomicU64 = AtomicU64::new(0);

fn commit_left() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: zero-initialized struct with dwLength set.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: valid mutable pointer.
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(m.ullAvailPageFile)
}

fn next_pressed(was: bool, left: u64, floor: u64) -> bool {
    if was {
        left < floor + AGAIN
    } else {
        left < floor
    }
}

pub(crate) fn sample() {
    if !on() {
        return;
    }
    let Some(left) = commit_left() else {
        return;
    };
    HEADROOM.store(left, Relaxed);
    LOW_NOW.store(left < low_line(), Relaxed);
    let was = PRESSED.load(Relaxed);
    let now = next_pressed(was, left, floor());
    if now != was {
        PRESSED.store(now, Relaxed);
        if !now {
            tracing::info!("commit valve released: {} MB commit left", left / MIB);
        }
    }
}

pub(crate) fn low() -> bool {
    on() && LOW_NOW.load(Relaxed)
}

pub(crate) fn pressed() -> bool {
    on() && PRESSED.load(Relaxed)
}

fn compact_heap() {
    let now = crate::host::now_ms();
    let last = COMPACTED_AT.load(Relaxed);
    if last != 0 && now < last + 10_000 {
        return;
    }
    COMPACTED_AT.store(now.max(1), Relaxed);
    use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};
    // SAFETY: compacts the current process heap.
    unsafe { HeapCompact(GetProcessHeap(), 0) };
}

pub(crate) fn valve(release: impl FnOnce()) {
    if !pressed() {
        WAS_ENGAGED.store(false, Relaxed);
        return;
    }
    release();
    compact_heap();
    if !WAS_ENGAGED.swap(true, Relaxed) {
        let n = ENGAGED.fetch_add(1, Relaxed) + 1;
        let left = HEADROOM.load(Relaxed) / MIB;
        tracing::warn!(
            count = n,
            left_mb = left,
            floor_mb = floor() / MIB,
            "commit valve engaged: reclaiming regenerable caches and compacting process heap"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    #[test]
    fn commit_valve_hysteresis() {
        let f = 4 * GIB;
        assert!(!next_pressed(false, 5 * GIB, f));
        assert!(!next_pressed(false, f, f));
        assert!(next_pressed(false, f - 1, f));
        assert!(next_pressed(true, f + GIB, f));
        assert!(!next_pressed(true, f + AGAIN, f));
    }
}
