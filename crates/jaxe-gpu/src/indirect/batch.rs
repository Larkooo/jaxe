//! Clamps of many executions in one pass: the arguments of every indirect
//! execution between two points where they may change are bounded together,
//! at the first of them.
//!
//! Two switches control the pass's shape ([`Shape`]):
//! - `JAXE_CLAMP_SCAN` (on by default; `0` disables): single-workgroup
//!   prefix-sum shader (zero atomic CAS contention, saves ~0.9-1.26 ms GPU/frame).
//! - `JAXE_INDIRECT_BATCH_WIDE` (on by default; `0` disables): widens tables
//!   from 256 jobs / 4 sources to 1,024 jobs / 8 sources so consecutive batches
//!   coalesce without splitting (~0.8 ms GPU/frame saved).

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::{Clamp, uav_barrier};
use crate::host::transition;

/// The jobs of a default-sized pass (kept for replay & legacy tests).
pub(crate) const JOBS: u32 = 256;
/// The jobs of a wide pass (`JAXE_INDIRECT_BATCH_WIDE`).
pub(crate) const WIDE_JOBS: u32 = 1024;
/// The bytes of a default table in upload memory: the count, then the jobs.
#[cfg(test)]
pub(crate) const TABLE: u64 = table_bytes(JOBS);
/// The bytes of a clamped record's place in the scratch buffer.
pub(crate) const SLOT: u32 = 32;
/// The source buffers a default-sized pass can read.
pub(crate) const SOURCES: usize = 4;
/// Maximum source buffers a wide pass can read.
pub(crate) const MOST_SOURCES: usize = 8;
/// The most executions charged by one job: the most a record costs (2^26)
/// as often still fits 32 bits.
pub(crate) const TIMES: u32 = 31;

/// Bytes of a table holding `jobs` jobs.
pub(crate) const fn table_bytes(jobs: u32) -> u64 {
    16 + 16 * jobs as u64
}

/// Active shape of batched indirect clamps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub(crate) jobs: u32,
    pub(crate) sources: usize,
    pub(crate) scan: bool,
}

impl Shape {
    pub(crate) const OLD: Shape = Shape {
        jobs: JOBS,
        sources: SOURCES,
        scan: false,
    };

    pub(crate) fn current() -> Shape {
        static SHAPE: std::sync::OnceLock<Shape> = std::sync::OnceLock::new();
        *SHAPE.get_or_init(|| {
            let wide = std::env::var_os("JAXE_INDIRECT_BATCH_WIDE").is_none_or(|v| v != "0");
            let scan = super::rest() == 1
                && std::env::var_os("JAXE_CLAMP_SCAN").is_none_or(|v| v != "0");
            let shape = Shape {
                jobs: if wide { WIDE_JOBS } else { JOBS },
                sources: if wide { MOST_SOURCES } else { SOURCES },
                scan,
            };
            if shape != Shape::OLD {
                tracing::info!(
                    jobs = shape.jobs,
                    sources = shape.sources,
                    scan = shape.scan,
                    "batched argument clamps configured (JAXE_INDIRECT_BATCH_WIDE / JAXE_CLAMP_SCAN)"
                );
            }
            shape
        })
    }

    pub(crate) fn table(&self) -> u64 {
        table_bytes(self.jobs)
    }

    pub(crate) fn groups(&self) -> u32 {
        if self.scan { 1 } else { self.jobs.div_ceil(64) }
    }

    pub(crate) fn source(&self) -> String {
        let n = self.sources;
        let srvs: Vec<String> = (0..=n).map(|i| format!("SRV(t{i})")).collect();
        let mut s = format!(
            "#define RS \"{}, UAV(u0), UAV(u1)\"\n#define JOBS {}u\n",
            srvs.join(", "),
            self.jobs
        );
        for i in 0..n {
            s += &format!("ByteAddressBuffer src{i} : register(t{i});\n");
        }
        s += &format!("ByteAddressBuffer jobs : register(t{n});\n");
        s += "uint load(uint source, uint at) {\n";
        for i in 0..n - 1 {
            s += &format!("    if (source == {i}) return src{i}.Load(at);\n");
        }
        s += &format!("    return src{}.Load(at);\n}}\n", n - 1);
        s += OUT;
        s += BOUND;
        s += if self.scan { SCAN_BODY } else { BODY };
        s
    }
}

const OUT: &str = r#"
RWByteAddressBuffer dst_args : register(u0);
RWByteAddressBuffer budget : register(u1);
"#;

const BOUND: &str = r#"
static const uint BUDGET = 1u << 27;
static const uint GROUPS = 1u << 20;
void bound(uint kind, inout uint record[5], out uint cost, out uint asked) {
    cost = 0;
    asked = 0;
    if (kind <= 1) {
        if (record[0] >= 1u << 23) {
            record[0] = 0;
            record[1] = 0;
        }
        record[1] = min(record[1], (1u << 26) / max(record[0], 1u));
        cost = record[0] * record[1];
    } else if (kind == 2) {
        uint3 g = uint3(record[0], record[1], record[2]);
        g = min(g, uint3(g.x <= WIDEST ? WIDEST : 65535u, 65535u, 65535u));
        if ((g.y != 0 && g.x > GROUPS / g.y) || (g.z != 0 && g.x * g.y > GROUPS / g.z)) {
            g = uint3(0, 0, 0);
        }
        cost = g.x * g.y * g.z * 64u;
        record[0] = g.x;
        record[1] = g.y;
        record[2] = g.z;
    } else {
        if (record[0] > 65535u) {
            record[0] = 0;
            record[1] = 0;
            record[2] = 0;
        }
        asked = record[0];
        bool one = ONE_DIM && record[0] > 0;
        record[1] = one ? 1u : min(record[1], 1u);
        record[2] = one ? 1u : min(record[2], 1u);
        cost = record[0] * record[1] * record[2] * 128u;
    }
}
"#;

const BODY: &str = r#"
groupshared uint costs[64];
groupshared uint fits[64];
groupshared uint largest_asked;
groupshared uint all_asked;
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    uint count = jobs.Load(0);
    bool active = id.x < count;
    uint4 job = uint4(0, 0, 0, 0);
    uint record[5] = {0, 0, 0, 0, 0};
    uint cost = 0;
    uint asked = 0;
    uint kind = 0;
    uint words = 0;
    if (gi == 0) {
        largest_asked = 0;
        all_asked = 0;
    }
    if (active) {
        job = jobs.Load4(16 + id.x * 16);
        kind = (job.x >> 4) & 15;
        words = min((job.x >> 8) & 15, 5);
        for (uint w = 0; w < words; w++) {
            record[w] = load(job.x & 15, job.y + w * 4);
        }
        bound(kind, record, cost, asked);
        cost *= job.x >> 16;
    }
    costs[gi] = cost;
    GroupMemoryBarrierWithGroupSync();
    if (active && kind > 2) {
        uint was;
        InterlockedMax(largest_asked, asked, was);
        InterlockedAdd(all_asked, min(asked, 1u << 24), was);
    }
    uint first = id.x - gi;
    uint n = count > first ? min(64u, count - first) : 0u;
    if (gi == 0 && n > 0) {
        uint before;
        budget.InterlockedOr(0, 0, before);
        [allow_uav_condition]
        while (before < BUDGET) {
            uint next = before;
            for (uint j = 0; j < n; j++) {
                uint c = costs[j];
                if (c > 0 && next < BUDGET) {
                    next = (BUDGET - next < c) ? (REST ? BUDGET : next) : (next + c);
                }
            }
            if (next == before) break;
            uint prev;
            budget.InterlockedCompareExchange(0, before, next, prev);
            if (prev == before) break;
            before = prev;
        }
        uint at = before;
        uint refused = 0;
        uint biggest = 0;
        for (uint k = 0; k < n; k++) {
            uint c = costs[k];
            uint fit = 1;
            if (c > 0) {
                fit = (at < BUDGET && BUDGET - at >= c) ? 1u : 0u;
                at = (at >= BUDGET || BUDGET - at < c) ? (REST ? BUDGET : at) : (at + c);
                refused += 1 - fit;
                biggest = max(biggest, c);
            }
            fits[k] = fit;
        }
        uint told;
        if (refused > 0) {
            budget.InterlockedAdd(12, refused, told);
        }
        if (biggest >= (1u << 22)) {
            budget.InterlockedMax(16, biggest, told);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (gi == 0 && n > 0 && all_asked > 0) {
        uint was;
        budget.InterlockedMax(4, largest_asked, was);
        budget.InterlockedAdd(8, all_asked, was);
    }
    if (!active) {
        return;
    }
    if (fits[gi] == 0) {
        record[0] = 0;
        record[1] = 0;
        if (kind > 1) {
            record[2] = 0;
        }
    }
    for (uint s = 0; s < words; s++) {
        dst_args.Store(job.z + s * 4, record[s]);
    }
}
"#;

const SCAN_BODY: &str = r#"
static const uint SAT = BUDGET + 1u;
groupshared uint sums[JOBS];
groupshared uint before_all;
groupshared uint largest_asked;
groupshared uint all_asked;
groupshared uint refused_all;
groupshared uint biggest_all;
[RootSignature(RS)]
[numthreads(JOBS, 1, 1)]
void main(uint3 group : SV_GroupID, uint gi : SV_GroupIndex) {
    uint count = jobs.Load(0);
    uint4 job = jobs.Load4(16 + gi * 16);
    uint4 noted = uint4(0, 0, 0, 0);
    uint biggest_noted = 0;
    if (gi == 0) {
        noted = budget.Load4(0);
        biggest_noted = budget.Load(16);
        largest_asked = 0;
        all_asked = 0;
        refused_all = 0;
        biggest_all = 0;
    }
    bool active = group.x == 0 && gi < count;
    uint record[5] = {0, 0, 0, 0, 0};
    uint cost = 0;
    uint asked = 0;
    uint kind = (job.x >> 4) & 15;
    uint words = active ? min((job.x >> 8) & 15, 5) : 0;
    for (uint w = 0; w < words; w++) {
        record[w] = load(job.x & 15, job.y + w * 4);
    }
    if (active) {
        bound(kind, record, cost, asked);
        cost *= job.x >> 16;
    }
    sums[gi] = min(cost, SAT);
    if (gi == 0) {
        before_all = noted.x;
    }
    GroupMemoryBarrierWithGroupSync();
    uint was;
    if (active && kind > 2) {
        InterlockedMax(largest_asked, asked, was);
        InterlockedAdd(all_asked, min(asked, 1u << 24), was);
    }
    [unroll]
    for (uint d = 1; d < JOBS; d <<= 1) {
        uint add = gi >= d ? sums[gi - d] : 0u;
        GroupMemoryBarrierWithGroupSync();
        sums[gi] = min(sums[gi] + add, SAT);
        GroupMemoryBarrierWithGroupSync();
    }
    uint before = before_all;
    bool fit = cost == 0 || before + sums[gi] <= BUDGET;
    if (active && !fit) {
        InterlockedAdd(refused_all, 1u, was);
    }
    if (active && cost > 0) {
        InterlockedMax(biggest_all, cost, was);
    }
    GroupMemoryBarrierWithGroupSync();
    if (gi == 0 && group.x == 0) {
        uint total = sums[JOBS - 1];
        uint next = before + total > BUDGET ? BUDGET : before + total;
        uint4 now = uint4(next, noted.y, noted.z, noted.w + refused_all);
        if (all_asked > 0) {
            now.y = max(now.y, largest_asked);
            now.z += all_asked;
        }
        if (any(now != noted)) {
            budget.Store4(0, now);
        }
        if (biggest_all >= (1u << 22) && biggest_all > biggest_noted) {
            budget.Store(16, biggest_all);
        }
    }
    if (!active) {
        return;
    }
    if (!fit) {
        record[0] = 0;
        record[1] = 0;
        if (kind > 1) {
            record[2] = 0;
        }
    }
    for (uint s = 0; s < words; s++) {
        dst_args.Store(job.z + s * 4, record[s]);
    }
}
"#;

/// Legacy 4-source 256-job source string, kept for the frame replayer (`batch_for`).
#[cfg(any(test, feature = "diagnostics"))]
pub(crate) fn old_source() -> String {
    Shape::OLD.source()
}

/// The words of a record of `kind` (PC argument numbering).
pub(crate) fn words(kind: u32) -> Option<u32> {
    super::min_stride(kind).map(|bytes| bytes / 4)
}

/// A job's first word.
pub(crate) fn job(source: u32, kind: u32, times: u32) -> u32 {
    source | (kind << 4) | (words(kind).unwrap_or(0) << 8) | (times << 16)
}

/// The jobs of a pass as the CPU fills them, and where each record lives.
#[derive(Default)]
pub(crate) struct Table {
    at: usize,
    base: u32,
    jobs: u32,
    sources: [u64; MOST_SOURCES],
    times: Vec<u32>,
    known: std::collections::HashMap<(u32, u32, u32), u32>,
}

impl Table {
    #[cfg(test)]
    pub(crate) unsafe fn new(at: *mut u8, base: u32, sources: [u64; SOURCES]) -> Table {
        // SAFETY: caller's invariants.
        unsafe { Table::with_jobs(at, base, &sources, JOBS) }
    }

    /// A table of `jobs` jobs at `at` naming `sources` (up to `MOST_SOURCES`).
    ///
    /// # Safety
    /// `at` is `table_bytes(jobs)` bytes of mapped 4-byte-aligned upload memory.
    pub(crate) unsafe fn with_jobs(at: *mut u8, base: u32, sources: &[u64], jobs: u32) -> Table {
        // SAFETY: caller's invariants.
        unsafe { at.cast::<u32>().write_volatile(0) };
        let mut named = [0u64; MOST_SOURCES];
        for (to, from) in named.iter_mut().zip(sources) {
            *to = *from;
        }
        Table {
            at: at as usize,
            base,
            jobs,
            sources: named,
            ..Table::default()
        }
    }

    pub(crate) fn place(&mut self, id: u64, offset: u64, kind: u32) -> Option<u64> {
        let source = self.sources.iter().position(|&s| s == id && s != 0)? as u32;
        let offset = u32::try_from(offset).ok().filter(|o| o.is_multiple_of(4))?;
        offset.checked_add(words(kind)? * 4)?;
        let key = (source, offset, kind);
        let table = self.at as *mut u32;
        let place = |i: u32| u64::from(self.base + i * SLOT);
        if let Some(&i) = self.known.get(&key)
            && self.times[i as usize] < TIMES
        {
            self.times[i as usize] += 1;
            // SAFETY: inside mapped table.
            unsafe {
                table
                    .add(4 + 4 * i as usize)
                    .write_volatile(job(source, kind, self.times[i as usize]));
            }
            return Some(place(i));
        }
        let i = self.times.len() as u32;
        if i == self.jobs {
            return None;
        }
        self.times.push(1);
        self.known.insert(key, i);
        // SAFETY: `i < self.jobs`.
        unsafe {
            let to = table.add(4 + 4 * i as usize);
            to.write_volatile(job(source, kind, 1));
            to.add(1).write_volatile(offset);
            to.add(2).write_volatile(self.base + i * SLOT);
            to.add(3).write_volatile(0);
            table.write_volatile(i + 1);
        }
        Some(place(i))
    }
}

fn enhanced() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        if std::env::var_os("JAXE_CLAMP_ENHANCED").is_some_and(|v| v == "0") {
            return false;
        }
        let Some(host) = crate::host::host() else {
            return false;
        };
        let mut o = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
        // SAFETY: feature struct of exact size.
        let known = unsafe {
            host.device.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS12,
                (&raw mut o).cast(),
                size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS12>() as u32,
            )
        };
        known.is_ok() && o.EnhancedBarriersSupported.as_bool()
    })
}

#[cfg(test)]
pub(super) fn record(
    c: &Clamp,
    l: &ID3D12GraphicsCommandList,
    dst_before: (&ID3D12Resource, D3D12_RESOURCE_STATES),
    budget: u64,
    sources: [u64; SOURCES],
    jobs: u64,
    wait: bool,
) {
    record_shape(c, Shape::OLD, l, dst_before, budget, &sources, jobs, wait);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn record_shape(
    c: &Clamp,
    shape: Shape,
    l: &ID3D12GraphicsCommandList,
    (dst, before): (&ID3D12Resource, D3D12_RESOURCE_STATES),
    budget: u64,
    sources: &[u64],
    jobs: u64,
    wait: bool,
) {
    let after = transition(
        dst,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
    );
    let list7 = enhanced()
        .then(|| l.cast::<ID3D12GraphicsCommandList7>().ok())
        .flatten();
    // SAFETY: open command list; live pipeline, sources, scratch, and budget.
    unsafe {
        if let Some(l7) = &list7 {
            if wait {
                l.ResourceBarrier(&[uav_barrier()]);
            }
            let _ = (l7, before);
        } else {
            let first = [
                uav_barrier(),
                transition(dst, before, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
            ];
            l.ResourceBarrier(&first[usize::from(!wait)..]);
        }
        l.SetComputeRootSignature(&c.root);
        l.SetPipelineState(&c.pso);
        for i in 0..shape.sources {
            let addr = sources.get(i).or(sources.first()).copied().unwrap_or(0);
            l.SetComputeRootShaderResourceView(i as u32, addr);
        }
        let n = shape.sources as u32;
        l.SetComputeRootShaderResourceView(n, jobs);
        l.SetComputeRootUnorderedAccessView(n + 1, dst.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(n + 2, budget);
        l.Dispatch(shape.groups(), 1, 1);
        if let Some(l7) = &list7 {
            let records = [D3D12_BUFFER_BARRIER {
                SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
                SyncAfter: D3D12_BARRIER_SYNC_EXECUTE_INDIRECT,
                AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                AccessAfter: D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT,
                pResource: std::mem::ManuallyDrop::new(Some(dst.clone())),
                Offset: 0,
                Size: u64::MAX,
            }];
            l7.Barrier(&[D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_BUFFER,
                NumBarriers: 1,
                Anonymous: D3D12_BARRIER_GROUP_0 {
                    pBufferBarriers: records.as_ptr(),
                },
            }]);
            drop(std::mem::ManuallyDrop::into_inner(
                records.into_iter().next().unwrap().pResource,
            ));
        } else {
            l.ResourceBarrier(&[after]);
        }
    }
}
