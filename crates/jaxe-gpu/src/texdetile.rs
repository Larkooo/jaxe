//! GPU compute detiling of console-tiled 2D textures (`JAXE_GPU_DETILE`).
//!
//! Xbox Series textures live in title memory in RDNA2/GFX10.3 tiled layouts
//! (`SW_256B/4KB/64KB_S/D`). Normally the CPU detiles them element-by-element
//! into a Write-Combined upload staging buffer before `CopyTextureRegion`.
//! Because Write-Combined memory penalizes scattered 8/16-byte writes and the
//! submit thread pays the address-calculation cost synchronously, large
//! streaming textures can spike CPU frame time.
//!
//! With GPU detiling enabled, qualifying 2D textures (>= 64 KiB, non-XOR,
//! single-sampled, 4/8/16-byte elements — i.e., all BC1–BC7 and 32–128 bpp
//! textures) take a single sequential `memcpy` of their raw tiled bytes into
//! the upload buffer on the CPU (full Write-Combined burst throughput), and
//! the prelude command list runs an `8x8` Wave64 compute shader on the GPU
//! to detile directly into a reusable VRAM scratch buffer before VRAM-to-VRAM
//! `CopyTextureRegion` into the destination texture.
//!
//! On by default (`JAXE_GPU_DETILE=0` falls back to CPU detiling).

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use jaxe_formats::texture::{GpuDetileInfo, Layout};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::s;

use crate::host::{Host, HostList, host, transition};

/// Minimum raw tiled texture size (bytes) routed to GPU compute detiling.
/// Smaller textures (<64 KiB) are faster to detile on the CPU than paying a
/// compute dispatch + resource barrier.
const MIN_BYTES: usize = 64 << 10;

/// Maximum linear output scratch size (bytes) routed to GPU detiling.
const MAX_LINEAR_BYTES: u64 = 128 << 20;

/// HLSL SM 5.1 compute shader: detiles one 2D GFX10.3 non-XOR tiled mip/slice
/// from a raw upload `ByteAddressBuffer` (`t0`) into a linear row-pitched
/// device-local `RWByteAddressBuffer` (`u0`).
const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=14, b0), SRV(t0), UAV(u0)"
cbuffer Params : register(b0) {
    uint src_base;
    uint dst_base;
    uint dst_row_pitch;
    uint width;
    uint height;
    uint element_bytes;
    uint bw_log2;
    uint bh_log2;
    uint block_log2;
    uint blocks_per_row;
    uint tail_x;
    uint tail_y;
    uint x_bits;
    uint y_bits;
};
ByteAddressBuffer src_buf : register(t0);
RWByteAddressBuffer dst_buf : register(u0);

uint scatter(uint coord, uint map_bits, uint nbits) {
    uint off = 0u;
    [unroll]
    for (uint i = 0u; i < 8u; i++) {
        if (i < nbits && ((coord >> i) & 1u) != 0u) {
            off |= 1u << ((map_bits >> (i * 4u)) & 0xFu);
        }
    }
    return off;
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= width || id.y >= height) {
        return;
    }
    uint xs = id.x + tail_x;
    uint ys = id.y + tail_y;
    uint block_idx = (ys >> bh_log2) * blocks_per_row + (xs >> bw_log2);
    uint in_block = scatter(xs & ((1u << bw_log2) - 1u), x_bits, bw_log2)
                  | scatter(ys & ((1u << bh_log2) - 1u), y_bits, bh_log2);
    uint src_off = src_base + (block_idx << block_log2) + in_block;
    uint dst_off = dst_base + id.y * dst_row_pitch + id.x * element_bytes;
    if (element_bytes == 16u) {
        dst_buf.Store4(dst_off, src_buf.Load4(src_off));
    } else if (element_bytes == 8u) {
        dst_buf.Store2(dst_off, src_buf.Load2(src_off));
    } else {
        dst_buf.Store(dst_off, src_buf.Load(src_off));
    }
}
"#;

struct Pipeline {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

// SAFETY: D3D12 root signatures and pipeline states are free-threaded.
unsafe impl Send for Pipeline {}
// SAFETY: as above.
unsafe impl Sync for Pipeline {}

struct Scratch {
    buffer: ID3D12Resource,
    capacity: u64,
}

// SAFETY: accessed only under `SCRATCH`'s mutex; the resource is kept alive
// on each command list via `HostList::keep`.
unsafe impl Send for Scratch {}

static SCRATCH: Mutex<Option<Scratch>> = Mutex::new(None);

/// Counters since startup: `[0]` GPU-detiled texture uploads, `[1]` raw tiled
/// bytes detiled on the GPU.
pub(crate) static STATS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// Whether GPU compute detiling is enabled (`JAXE_GPU_DETILE`; on by default,
/// `0` disables).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("JAXE_GPU_DETILE").is_none_or(|v| v != "0"))
}

fn compile(device: &ID3D12Device) -> windows::core::Result<Pipeline> {
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: `SOURCE` and entry strings live through the call; out pointers are ours.
    let compiled = unsafe {
        D3DCompile(
            SOURCE.as_ptr().cast(),
            SOURCE.len(),
            s!("texdetile"),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(e) = compiled {
        if let Some(errors) = errors {
            // SAFETY: the error blob owns its bytes.
            let text = unsafe {
                std::slice::from_raw_parts(
                    errors.GetBufferPointer().cast::<u8>(),
                    errors.GetBufferSize(),
                )
            };
            tracing::warn!("texdetile shader compile failed: {}", String::from_utf8_lossy(text));
        }
        return Err(e);
    }
    let code = code.ok_or_else(windows::core::Error::empty)?;
    // SAFETY: the compiled blob owns its bytes and embeds the root signature.
    unsafe {
        let bytes =
            std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
        let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
        let pso = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: bytes.as_ptr().cast(),
                BytecodeLength: bytes.len(),
            },
            ..Default::default()
        })?;
        Ok(Pipeline { root, pso })
    }
}

fn pipeline(device: &ID3D12Device) -> Option<&'static Pipeline> {
    static PIPELINE: OnceLock<Option<Pipeline>> = OnceLock::new();
    PIPELINE
        .get_or_init(|| match compile(device) {
            Ok(p) => {
                tracing::info!("GPU compute texture detiling pipeline ready (JAXE_GPU_DETILE)");
                Some(p)
            }
            Err(e) => {
                tracing::warn!(error = %e, "GPU compute texture detiling unavailable; falling back to CPU");
                None
            }
        })
        .as_ref()
}

/// Returns true if GPU compute detiling is enabled, the compute pipeline is
/// compiled and ready, and this texture's layout and sizes qualify.
pub(crate) fn can_use(
    host: &Host,
    layout: &Layout,
    raw_bytes: usize,
    linear_bytes: u64,
    first_mip: u32,
    mips: u32,
    footprints: &[D3D12_PLACED_SUBRESOURCE_FOOTPRINT],
) -> bool {
    if !on()
        || raw_bytes < MIN_BYTES
        || linear_bytes == 0
        || linear_bytes > MAX_LINEAR_BYTES
        || u32::try_from(raw_bytes).is_err()
        || footprints.is_empty()
    {
        return false;
    }
    let per_slice = mips.saturating_sub(first_mip);
    if per_slice == 0 {
        return false;
    }
    for (i, fp) in footprints.iter().enumerate() {
        let mip = first_mip + (i as u32 % per_slice);
        let slice = i as u32 / per_slice;
        if u32::try_from(fp.Offset).is_err() || layout.gpu_detile_info(mip, slice).is_none() {
            return false;
        }
    }
    pipeline(&host.device).is_some()
}

/// Acquires (or grows) the reusable VRAM UAV scratch buffer for GPU detiling.
fn acquire_scratch(host: &Host, needed: u64) -> Option<ID3D12Resource> {
    let needed = needed.next_multiple_of(64 << 10).max(4 << 20);
    let mut guard = SCRATCH.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = guard.as_ref()
        && s.capacity >= needed
    {
        return Some(s.buffer.clone());
    }
    let cap = needed.next_power_of_two().min(MAX_LINEAR_BYTES).max(needed);
    let buffer = host.uav_buffer_now(cap)?;
    crate::host::name(&buffer, || format!("texdetile scratch {} MiB", cap >> 20));
    *guard = Some(Scratch {
        buffer: buffer.clone(),
        capacity: cap,
    });
    Some(buffer)
}

/// Releases the reusable VRAM scratch buffer on OOM recovery.
pub(crate) fn drop_scratch() {
    if let Ok(mut guard) = SCRATCH.lock() {
        *guard = None;
    }
}

/// Records GPU compute detiling from `src_buffer` (at `src_base_offset`,
/// UPLOAD heap `GENERIC_READ`) into the reusable VRAM scratch buffer, followed
/// by VRAM-to-VRAM `CopyTextureRegion` into `dst_texture` (already in
/// `COPY_DEST`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn record(
    host_list: &HostList,
    cmd_list: &ID3D12GraphicsCommandList,
    src_buffer: &ID3D12Resource,
    src_base_offset: u64,
    src_bytes: usize,
    linear_bytes: u64,
    layout: &Layout,
    first_mip: u32,
    level0: u32,
    mips: u32,
    footprints: &[D3D12_PLACED_SUBRESOURCE_FOOTPRINT],
    dst_texture: &ID3D12Resource,
) -> bool {
    let Some(h) = host() else {
        return false;
    };
    let Some(pipe) = pipeline(&h.device) else {
        return false;
    };
    let Some(scratch) = acquire_scratch(h, linear_bytes) else {
        tracing::warn!(linear_bytes, "texdetile scratch allocation failed");
        return false;
    };
    let per_slice = mips.saturating_sub(first_mip);
    if per_slice == 0 {
        return false;
    }
    // Keep the scratch buffer alive until this submission finishes even if a
    // later texture replaces the cached scratch with a larger buffer.
    host_list.keep(&scratch);

    // SAFETY: open DIRECT prelude command list; `src_buffer` is UPLOAD/GENERIC_READ,
    // `scratch` starts in COMMON and returns to COMMON before this call exits,
    // and `dst_texture` is already in COPY_DEST.
    unsafe {
        cmd_list.ResourceBarrier(&[transition(
            &scratch,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        )]);
        cmd_list.SetComputeRootSignature(&pipe.root);
        cmd_list.SetPipelineState(&pipe.pso);
        cmd_list.SetComputeRootShaderResourceView(1, src_buffer.GetGPUVirtualAddress() + src_base_offset);
        cmd_list.SetComputeRootUnorderedAccessView(2, scratch.GetGPUVirtualAddress());

        for (i, fp) in footprints.iter().enumerate() {
            let mip = first_mip + (i as u32 % per_slice);
            let slice = i as u32 / per_slice;
            let Some(GpuDetileInfo {
                src_base,
                width,
                height,
                element_bytes,
                bw_log2,
                bh_log2,
                block_log2,
                blocks_per_row,
                tail_x,
                tail_y,
                x_bits,
                y_bits,
            }) = layout.gpu_detile_info(mip, slice)
            else {
                continue;
            };
            let constants: [u32; 14] = [
                src_base,
                fp.Offset as u32,
                fp.Footprint.RowPitch,
                width,
                height,
                element_bytes,
                bw_log2,
                bh_log2,
                block_log2,
                blocks_per_row,
                tail_x,
                tail_y,
                x_bits,
                y_bits,
            ];
            cmd_list.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            cmd_list.Dispatch(width.div_ceil(8), height.div_ceil(8), 1);
        }

        cmd_list.ResourceBarrier(&[transition(
            &scratch,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);

        for (i, footprint) in footprints.iter().enumerate() {
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(dst_texture),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    SubresourceIndex: first_mip - level0 + i as u32,
                },
            };
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&scratch),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: *footprint,
                },
            };
            cmd_list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        }

        cmd_list.ResourceBarrier(&[transition(
            &scratch,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
            D3D12_RESOURCE_STATE_COMMON,
        )]);
    }
    STATS[0].fetch_add(1, Relaxed);
    STATS[1].fetch_add(src_bytes as u64, Relaxed);
    true
}
