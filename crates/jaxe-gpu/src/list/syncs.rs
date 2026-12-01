//! Xbox Series pipeline sync decoding (`SyncTopOfPipeX`, `SyncBottomOfPipeX`).
//!
//! On Xbox, `D3D12XBOX_SYNC_FLAGS` separates pipeline waits (partial flushes,
//! full idle, coherency waits) from pure cache-maintenance operations (GCR bits:
//! GL0/GL1/GL2/constant/metadata invalidation and write-back). On PC D3D12,
//! host barriers already perform cache maintenance, so a cache-only sync orders
//! nothing that the preceding wait did not already order.
//!
//! `JAXE_SYNC_CACHE_ONLY=0` reverts to emitting a full UAV barrier for every
//! sync call.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// `D3D12XBOX_SYNC_FLAGS` bits.
pub(crate) mod flag {
    /// Prefetch parser waits for the micro-engine (indirect arguments / index fetches).
    pub(crate) const PFP_SYNC_ME: u32 = 0x40;
    /// Pure cache-maintenance bits (instruction, GL0/vector, GL1, constant, GL2, metadata).
    pub(crate) const CACHES: u32 = 0xdfbf;
}

/// What a title sync call becomes on host D3D12.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Plan {
    /// Pure cache maintenance: no host barrier and no indirect-batch flush needed.
    Nothing,
    /// Cache maintenance + `PFP_SYNC_ME`: no host barrier, flush open indirect batch.
    Arguments,
    /// Waits for GPU work: emit full UAV barrier + flush open indirect batch.
    Full,
}

pub(crate) fn cache_only_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("JAXE_SYNC_CACHE_ONLY").is_none_or(|v| v != "0"))
}

pub(crate) fn plan(flags: u32, cache_only: bool) -> Plan {
    if !cache_only || flags & !(flag::CACHES | flag::PFP_SYNC_ME) != 0 {
        return Plan::Full;
    }
    if flags & flag::PFP_SYNC_ME != 0 {
        Plan::Arguments
    } else {
        Plan::Nothing
    }
}

static STATS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(crate) fn count(p: Plan) {
    STATS[0].fetch_add(1, Relaxed);
    let idx = match p {
        Plan::Nothing => 1,
        Plan::Arguments => 2,
        Plan::Full => 3,
    };
    STATS[idx].fetch_add(1, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_only_syncs_elide_full_barriers_while_flushes_stay_full() {
        assert_eq!(plan(0xc280, true), Plan::Nothing);
        assert_eq!(plan(0xc380, true), Plan::Nothing);
        assert_eq!(plan(0xc3c0, true), Plan::Arguments);
        assert_eq!(plan(0x100000, true), Plan::Full);
        assert_eq!(plan(0x700000, true), Plan::Full);
        assert_eq!(plan(0xc280, false), Plan::Full);
    }
}
