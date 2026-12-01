//! Submission-shared prelude command allocator & list pool (`JAXE_PRELUDE_POOL`,
//! on by default; `0` falls back to per-HostList prelude allocators).
//!
//! On AMD D3D12 drivers, every `ID3D12CommandAllocator` permanently pins ~1 MiB
//! of write-combined system RAM on first record, whereas extra lists on the same
//! allocator cost only ~64 KiB. Sharing one prelude allocator across all preludes
//! in a single submission cuts prelude memory from ~2.1 GB down to a few dozen MB.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_DIRECT, ID3D12CommandAllocator, ID3D12Device,
    ID3D12GraphicsCommandList,
};

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("JAXE_PRELUDE_POOL").is_none_or(|v| v != "0"))
}

struct Pool {
    current: Option<(u64, ID3D12CommandAllocator)>,
    allocators: VecDeque<(u64, ID3D12CommandAllocator)>,
    lists: VecDeque<(u64, ID3D12GraphicsCommandList)>,
}

// SAFETY: D3D12 objects are free-threaded; POOL mutex serializes pool operations.
unsafe impl Send for Pool {}

static POOL: Mutex<Pool> = Mutex::new(Pool {
    current: None,
    allocators: VecDeque::new(),
    lists: VecDeque::new(),
});

static MADE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn pool() -> std::sync::MutexGuard<'static, Pool> {
    POOL.lock().unwrap_or_else(|e| e.into_inner())
}

fn finished_front<T>(queue: &mut VecDeque<(u64, T)>, finished: u64) -> Option<T> {
    match queue.front() {
        Some((submission, _)) if *submission <= finished => queue.pop_front().map(|(_, t)| t),
        _ => None,
    }
}

/// Acquires the shared allocator for `submission` and an open command list
/// reset against it. Caller closes the list and calls [`recorded`].
pub(super) fn take(
    device: &ID3D12Device,
    submission: u64,
    finished: u64,
) -> windows::core::Result<(ID3D12CommandAllocator, ID3D12GraphicsCommandList)> {
    let (allocator, fresh, list) = {
        let mut p = pool();
        let (allocator, fresh) = match &p.current {
            Some((s, allocator)) if *s == submission => (Some(allocator.clone()), false),
            _ => {
                if let Some(earlier) = p.current.take() {
                    p.allocators.push_back(earlier);
                }
                (finished_front(&mut p.allocators, finished), true)
            }
        };
        (allocator, fresh, finished_front(&mut p.lists, finished))
    };
    // SAFETY: allocators and lists are only reused once `submission <= finished`.
    unsafe {
        let allocator = match allocator {
            Some(allocator) => {
                if fresh {
                    allocator.Reset()?;
                }
                allocator
            }
            None => {
                MADE[0].fetch_add(1, Relaxed);
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?
            }
        };
        if fresh {
            let mut p = pool();
            if let Some(other) = p.current.replace((submission, allocator.clone())) {
                p.allocators.push_back(other);
            }
        }
        let list = match list {
            Some(list) => {
                list.Reset(&allocator, None)?;
                list
            }
            None => {
                MADE[1].fetch_add(1, Relaxed);
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?
            }
        };
        Ok((allocator, list))
    }
}

/// Returns a closed prelude list to be recycled once `submission` finishes.
pub(super) fn recorded(submission: u64, list: ID3D12GraphicsCommandList) {
    pool().lists.push_back((submission, list));
}

/// Trims finished allocators/lists beyond a small warm reserve.
pub(super) fn trim(finished: u64) {
    const KEEP_ALLOCATORS: usize = 4;
    const KEEP_LISTS: usize = 64;
    let (allocators, lists) = {
        let mut p = pool();
        let mut allocators = Vec::new();
        while p.allocators.len() > KEEP_ALLOCATORS {
            match finished_front(&mut p.allocators, finished) {
                Some(a) => allocators.push(a),
                None => break,
            }
        }
        let mut lists = Vec::new();
        while p.lists.len() > KEEP_LISTS {
            match finished_front(&mut p.lists, finished) {
                Some(l) => lists.push(l),
                None => break,
            }
        }
        (allocators, lists)
    };
    drop((allocators, lists));
}
