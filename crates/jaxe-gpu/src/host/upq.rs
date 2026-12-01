//! What changed on the CPU's side of copies in the card's memory goes up on
//! a copy queue of its own (`JAXE_UP_QUEUE=1`; off by default; A/B-able
//! with `JAXE_AB=<s>,JAXE_UP_QUEUE`).
//!
//! Bounded bounce pool (`JAXE_UP_QUEUE_KEEP_MB`, default 256; `0`: unbounded):
//! prevents per-slot power-of-two bounce buffers from growing to gigabytes of
//! VRAM and pushing WDDM over budget (which causes 20-30x slower GPU passes).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

/// Whether it is on now (`JAXE_UP_QUEUE=1`, or its phase of `JAXE_AB`).
pub(super) fn on() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("JAXE_UP_QUEUE") {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("JAXE_UP_QUEUE").is_some_and(|v| v == "1"))
}

/// The most bytes one submission sends this way; more go as before.
const MOST: u64 = 512 << 20;

/// Minimum bounce buffer size.
const LEAST: u64 = 4 << 20;

/// Above 32 MiB, grow in linear 8 MiB steps instead of doubling.
const POW2_UP_TO: u64 = 32 << 20;
const STEP: u64 = 8 << 20;

/// Maximum total VRAM bytes held across all copy-queue bounce buffers
/// (`JAXE_UP_QUEUE_KEEP_MB`, default 256; `0`: unbounded).
fn keep() -> Option<u64> {
    static KEEP: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *KEEP.get_or_init(|| {
        let mb = std::env::var("JAXE_UP_QUEUE_KEEP_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(256);
        (mb > 0).then_some(mb << 20)
    })
}

/// Size of a new bounce buffer for `total` bytes (`bounded`: linear steps past 32 MiB).
fn bounce_size(total: u64, bounded: bool) -> u64 {
    if !bounded || total <= POW2_UP_TO {
        total.next_power_of_two().max(LEAST)
    } else {
        total.next_multiple_of(STEP)
    }
}

/// Best-fit idle slot selection: smallest buffer that fits, else an empty slot,
/// else the largest idle buffer (which will be replaced).
fn pick(sizes: &[Option<u64>], total: u64) -> Option<usize> {
    let fits = sizes
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.filter(|&s| s >= total).map(|s| (s, i)))
        .min()
        .map(|(_, i)| i);
    fits.or_else(|| sizes.iter().position(Option::is_none))
        .or_else(|| {
            sizes
                .iter()
                .enumerate()
                .filter_map(|(i, s)| s.map(|s| (s, i)))
                .max()
                .map(|(_, i)| i)
        })
}

/// Indices into `idle` to evict (largest first) so `held + need <= keep`.
fn room(held: u64, need: u64, keep: u64, idle: &[u64]) -> Option<Vec<usize>> {
    let mut order: Vec<usize> = (0..idle.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(idle[i]));
    let mut held = held;
    let mut out = Vec::new();
    for i in order {
        if held + need <= keep {
            break;
        }
        held = held.saturating_sub(idle[i]);
        out.push(i);
    }
    (held + need <= keep).then_some(out)
}

/// One submission's copy list and VRAM bounce buffer.
pub(super) struct Slot {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    bounce: Option<(ID3D12Resource, u64)>,
    used: u64,
}

// SAFETY: free-threaded D3D12 objects, used by one submission at a time.
unsafe impl Send for Slot {}

impl Slot {
    /// Our buffer, which holds what went up.
    pub(super) fn bounce(&self) -> Option<&ID3D12Resource> {
        self.bounce.as_ref().map(|b| &b.0)
    }
}

struct Queue {
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    sent: u64,
    free: Vec<Slot>,
    held: u64,
}

// SAFETY: as `Slot`.
unsafe impl Send for Queue {}

static QUEUE: Mutex<Option<Option<Queue>>> = Mutex::new(None);

/// `[subs, bytes, copies, fallback, bounded_fallback, evicted]`.
pub(super) static STATS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
static HELD: AtomicU64 = AtomicU64::new(0);

fn make_queue(device: &ID3D12Device) -> Option<Queue> {
    // SAFETY: plain object creation.
    let made = unsafe {
        (|| -> windows::core::Result<Queue> {
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_COPY,
                Priority: D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0,
                ..Default::default()
            })?;
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            Ok(Queue {
                queue,
                fence,
                sent: 0,
                free: Vec::new(),
                held: 0,
            })
        })()
    };
    match made {
        Ok(q) => {
            super::name(&q.queue, || "copies in the card's memory: up queue".into());
            Some(q)
        }
        Err(e) => {
            tracing::warn!(error = %e, "no copy queue for what goes up to copies in the card's memory: it goes on the drawing queue");
            None
        }
    }
}

fn make_slot(device: &ID3D12Device) -> Option<Slot> {
    // SAFETY: plain object creation.
    unsafe {
        (|| -> windows::core::Result<Slot> {
            let allocator: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY)?;
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(
                0,
                D3D12_COMMAND_LIST_TYPE_COPY,
                &allocator,
                None,
            )?;
            list.Close()?;
            Ok(Slot {
                allocator,
                list,
                bounce: None,
                used: 0,
            })
        })()
        .ok()
    }
}

/// One range: the card side, its offset, the CPU side, the bytes.
pub(super) type Range<'a> = (&'a ID3D12Resource, u64, &'a ID3D12Resource, u64);

/// # Safety
/// Live buffers, the ranges lie in them; the CPU's sides hold the bytes to
/// send; `drawing` is the queue the lists that read the card sides go to.
pub(super) unsafe fn send(
    host: &super::Host,
    drawing: &ID3D12CommandQueue,
    ranges: &[Range<'_>],
    mut record: impl FnMut(usize, &ID3D12Resource, u64),
) -> Option<Slot> {
    let began = std::time::Instant::now();
    let total: u64 = ranges.iter().map(|r| r.3.next_multiple_of(256)).sum();
    if total == 0 || total > MOST {
        STATS[3].fetch_add(1, Relaxed);
        return None;
    }
    let mut guard = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(q) = guard
        .get_or_insert_with(|| make_queue(&host.device))
        .as_mut()
    else {
        STATS[3].fetch_add(1, Relaxed);
        return None;
    };
    let keep = keep();
    if keep.is_some_and(|limit| bounce_size(total, true) > limit) {
        STATS[3].fetch_add(1, Relaxed);
        STATS[4].fetch_add(1, Relaxed);
        return None;
    }
    let sizes: Vec<Option<u64>> = q
        .free
        .iter()
        .map(|s| s.bounce.as_ref().map(|b| b.1))
        .collect();
    let Some(mut slot) = pick(&sizes, total)
        .map(|index| q.free.swap_remove(index))
        .or_else(|| make_slot(&host.device))
    else {
        STATS[3].fetch_add(1, Relaxed);
        return None;
    };
    if slot.bounce.as_ref().is_none_or(|b| b.1 < total) {
        let size = bounce_size(total, keep.is_some());
        if let Some((old, old_size)) = slot.bounce.take() {
            q.held = q.held.saturating_sub(old_size);
            super::retire_resource(old);
        }
        if let Some(limit) = keep {
            let idle: Vec<(usize, u64)> = q
                .free
                .iter()
                .enumerate()
                .filter_map(|(i, s)| s.bounce.as_ref().map(|b| (i, b.1)))
                .collect();
            let idle_sizes: Vec<u64> = idle.iter().map(|&(_, s)| s).collect();
            let Some(go) = room(q.held, size, limit, &idle_sizes) else {
                q.free.push(slot);
                HELD.store(q.held, Relaxed);
                STATS[3].fetch_add(1, Relaxed);
                STATS[4].fetch_add(1, Relaxed);
                return None;
            };
            for i in go {
                if let Some((gone_res, gone)) = q.free[idle[i].0].bounce.take() {
                    q.held = q.held.saturating_sub(gone);
                    super::retire_resource(gone_res);
                    STATS[5].fetch_add(1, Relaxed);
                }
            }
        }
        let Some(made) = host.uav_buffer(size) else {
            q.free.push(slot);
            HELD.store(q.held, Relaxed);
            STATS[3].fetch_add(1, Relaxed);
            return None;
        };
        super::name(&made, || {
            format!("copies in the card's memory: what goes up, {} MB", size >> 20)
        });
        slot.bounce = Some((made, size));
        q.held += size;
        HELD.store(q.held, Relaxed);
    }
    let (bounce, _) = slot.bounce.clone()?;
    // SAFETY: the slot's last submission has run; caller guarantees buffer lifetimes.
    let recorded = unsafe {
        (|| -> windows::core::Result<()> {
            slot.allocator.Reset()?;
            slot.list.Reset(&slot.allocator, None)?;
            let mut at = 0u64;
            let mut i = 0;
            while i < ranges.len() {
                let (_, offset, cpu, mut bytes) = ranges[i];
                let start_at = at;
                at += bytes.next_multiple_of(256);
                let cpu_raw = windows::core::Interface::as_raw(cpu);
                while i + 1 < ranges.len()
                    && bytes.is_multiple_of(256)
                    && windows::core::Interface::as_raw(ranges[i + 1].2) == cpu_raw
                    && ranges[i + 1].1 == offset + bytes
                {
                    i += 1;
                    let next_bytes = ranges[i].3;
                    bytes += next_bytes;
                    at += next_bytes.next_multiple_of(256);
                }
                slot.list.CopyBufferRegion(&bounce, start_at, cpu, offset, bytes);
                i += 1;
            }
            slot.list.Close()?;
            q.queue
                .ExecuteCommandLists(&[Some(windows::core::Interface::cast(&slot.list)?)]);
            q.sent += 1;
            q.queue.Signal(&q.fence, q.sent)?;
            Ok(())
        })()
    };
    if let Err(e) = recorded {
        tracing::warn!(error = %e, "what goes up to copies in the card's memory could not go on the copy queue: as before");
        q.free.push(slot);
        STATS[3].fetch_add(1, Relaxed);
        return None;
    }
    let fence = q.fence.clone();
    let sent = q.sent;
    drop(guard);
    // SAFETY: our fence signaled by the copy queue.
    {
        let _p2_dw = crate::phase2_prof::span(crate::phase2_prof::t::CB_UPQ_DRAW_WAIT);
        if let Err(e) = unsafe { drawing.Wait(&fence, sent) } {
            tracing::warn!(error = %e, "the drawing queue could not wait for the up queue: waited on the CPU");
            // SAFETY: null event waits synchronously until fence reaches `sent`.
            let _ = unsafe {
                fence.SetEventOnCompletion(sent, windows::Win32::Foundation::HANDLE::default())
            };
        }
    }
    let mut at = 0u64;
    let mut total_bytes = 0u64;
    for (i, r) in ranges.iter().enumerate() {
        record(i, &bounce, at);
        total_bytes += r.3;
        at += r.3.next_multiple_of(256);
    }
    STATS[0].fetch_add(1, Relaxed);
    STATS[1].fetch_add(total_bytes, Relaxed);
    STATS[2].fetch_add(ranges.len() as u64, Relaxed);
    crate::port_cbv::TRACE_UPQ[0].fetch_add(1, Relaxed);
    crate::port_cbv::TRACE_UPQ[1].fetch_add(total_bytes, Relaxed);
    crate::port_cbv::TRACE_UPQ[2].fetch_add(ranges.len() as u64, Relaxed);
    crate::port_cbv::TRACE_US[1].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    Some(slot)
}

/// A plan's slot, back once its submission has run.
pub(super) fn give_back(mut slot: Slot) {
    slot.used = super::now_ms();
    let mut guard = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(Some(q)) = guard.as_mut() {
        q.free.push(slot);
    }
}

/// Releases idle bounce buffers older than `idle_ms` past `keep_bytes` of idle
/// headroom so spike allocations don't pin VRAM permanently.
pub(super) fn trim(idle_ms: u64, keep_bytes: u64) {
    let mut guard = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(Some(q)) = guard.as_mut() else {
        return;
    };
    let now = super::now_ms();
    let mut order: Vec<(usize, u64)> = q
        .free
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let (_, size) = s.bounce.as_ref()?;
            (now.saturating_sub(s.used) >= idle_ms).then_some((i, *size))
        })
        .collect();
    order.sort_by_key(|&(_, size)| std::cmp::Reverse(size));
    let mut idle_total: u64 = q
        .free
        .iter()
        .filter_map(|s| s.bounce.as_ref().map(|b| b.1))
        .sum();
    for (i, size) in order {
        if idle_total <= keep_bytes {
            break;
        }
        if let Some((res, gone)) = q.free[i].bounce.take() {
            q.held = q.held.saturating_sub(gone);
            idle_total = idle_total.saturating_sub(size);
            super::retire_resource(res);
            STATS[5].fetch_add(1, Relaxed);
        }
    }
    HELD.store(q.held, Relaxed);
}

/// For the frame-rate line.
pub(super) fn line(frames: f64) {
    let [subs, bytes, copies, before, kept, gone] =
        [0, 1, 2, 3, 4, 5].map(|i| STATS[i].swap(0, Relaxed) as f64 / frames);
    if subs + before > 0.0 {
        let bound = match keep() {
            Some(limit) => format!("cap {} MB (JAXE_UP_QUEUE_KEEP_MB)", limit >> 20),
            None => "unbounded (JAXE_UP_QUEUE_KEEP_MB=0)".into(),
        };
        tracing::info!(
            "copies in the card's memory brought up on a copy queue per frame (JAXE_UP_QUEUE): {subs:.1} submissions, \
             {copies:.0} ranges, {:.1} MB; {before:.1} fallback ({kept:.2} capped); bounce pool {} MB ({bound}, {gone:.2} evicted)",
            bytes / 1048576.0,
            HELD.load(Relaxed) >> 20
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    #[test]
    fn sizes_are_powers_of_two_then_linear_steps() {
        assert_eq!(bounce_size(1, true), LEAST);
        assert_eq!(bounce_size(5 * MB, true), 8 * MB);
        assert_eq!(bounce_size(32 * MB, true), 32 * MB);
        assert_eq!(bounce_size(33 * MB, true), 40 * MB);
        assert_eq!(bounce_size(130 * MB, true), 136 * MB);
        assert_eq!(bounce_size(130 * MB, false), 256 * MB);
    }

    #[test]
    fn best_fit_slot_and_largest_first_eviction_stay_within_bound() {
        let sizes = [Some(256 * MB), Some(8 * MB), None, Some(16 * MB)];
        assert_eq!(pick(&sizes, 6 * MB), Some(1));
        assert_eq!(pick(&sizes, 10 * MB), Some(3));
        assert_eq!(pick(&sizes, 100 * MB), Some(0));
        assert_eq!(pick(&sizes, 300 * MB), Some(2));
        assert_eq!(
            room(200 * MB, 80 * MB, 256 * MB, &[64 * MB, 8 * MB, 100 * MB]),
            Some(vec![2])
        );
        assert_eq!(
            room(240 * MB, 80 * MB, 256 * MB, &[8 * MB, 32 * MB]),
            None
        );
    }
}
