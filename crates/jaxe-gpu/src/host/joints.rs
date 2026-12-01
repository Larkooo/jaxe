//! Sends joined submission parts in a single `ExecuteCommandLists` call
//! (`JAXE_JOIN_SEND`, on by default; `0` disables) by splicing a pre-recorded
//! full-wait joint command list between parts, eliminating kernel submission
//! overhead and GPU idle gaps between back-to-back parts.

use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::Host;

struct Joint {
    _allocator: ID3D12CommandAllocator,
    list: ID3D12CommandList,
    sent: u64,
}

// SAFETY: closed D3D12 command lists and their allocators are free-threaded.
unsafe impl Send for Joint {}

static JOINTS: Mutex<Vec<Joint>> = Mutex::new(Vec::new());

const MOST: usize = 256;

/// Whether joined parts are sent in one `ExecuteCommandLists` call (`JAXE_JOIN_SEND=0` disables).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("JAXE_JOIN_SEND").is_none_or(|v| v != "0"))
}

/// Returns `n` free joint command lists tagged for submission fence `value`.
/// Returns `None` if allocation fails or the cap is reached (caller falls back
/// to separate `ExecuteCommandLists` calls).
pub(super) fn take(host: &Host, n: usize, value: u64) -> Option<Vec<ID3D12CommandList>> {
    // SAFETY: plain query of our fence.
    let done = unsafe { host.fence.GetCompletedValue() };
    let mut joints = JOINTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::with_capacity(n);
    for joint in joints.iter_mut() {
        if out.len() == n {
            break;
        }
        if joint.sent <= done {
            joint.sent = value;
            out.push(joint.list.clone());
        }
    }
    while out.len() < n {
        if joints.len() >= MOST {
            return None;
        }
        let joint = make(host, value)?;
        out.push(joint.list.clone());
        joints.push(joint);
    }
    Some(out)
}

fn make(host: &Host, value: u64) -> Option<Joint> {
    // SAFETY: plain D3D12 creation; list records one full wait and closes immediately.
    unsafe {
        let allocator: ID3D12CommandAllocator = host
            .device
            .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
            .ok()?;
        let list: ID3D12GraphicsCommandList = host
            .device
            .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
            .ok()?;
        super::name(&list, || "jaxe: joint of parts (full wait)".to_owned());
        super::place::wait_for_all(host, &list);
        list.Close().ok()?;
        Some(Joint {
            _allocator: allocator,
            list: list.cast().ok()?,
            sent: value,
        })
    }
}
