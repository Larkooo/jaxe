//! Shared byte-verified code-patching helpers for load-time console-sizing
//! adjustments in `jaxe-loader`.

/// Outcome of a byte-verified load-time patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patched {
    Done,
    /// Bytes at the expected offset did not match (another title/build); left untouched.
    Differs,
    Failed(&'static str),
}

/// Verifies that `expected` appears verbatim at `base + offset` within `size`.
///
/// # Safety
/// `[base, base + size)` must be a mapped readable image with no concurrent writers.
#[cfg(windows)]
pub(crate) unsafe fn matches(
    base: usize,
    size: usize,
    offset: usize,
    expected: &[u8],
) -> Result<bool, &'static str> {
    let end = offset
        .checked_add(expected.len())
        .filter(|&e| e <= size)
        .ok_or("patch offset outside image")?;
    let _ = end;
    // SAFETY: range verified inside mapped image.
    let actual = unsafe { std::slice::from_raw_parts((base + offset) as *const u8, expected.len()) };
    Ok(actual == expected)
}

/// Temporarily makes `[at, at + bytes.len())` writable, writes `bytes`,
/// restores the original page protection, and flushes the instruction cache.
///
/// # Safety
/// `[at, at + bytes.len())` must be mapped code with no thread executing it yet.
#[cfg(windows)]
pub(crate) unsafe fn write_code(at: usize, bytes: &[u8]) -> Result<(), &'static str> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut old = 0u32;
    // SAFETY: caller guarantees mapped code range and no concurrent execution.
    unsafe {
        if VirtualProtect(at as *const _, bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err("VirtualProtect(RWX) failed");
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
        let _ = VirtualProtect(at as *const _, bytes.len(), old, &mut old);
        let _ = FlushInstructionCache(GetCurrentProcess(), at as *const _, bytes.len());
    }
    Ok(())
}
