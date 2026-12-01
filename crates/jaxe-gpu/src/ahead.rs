//! Buffers of 64 KiB pre-allocated ahead of the title's need for them.
//!
//! Every small title buffer gets a host copy rounded up to 64 KiB (and a
//! second device-local UAV copy under `JAXE_CARD_BUFFERS`). Creating one
//! committed D3D12 resource pair takes ~0.8 ms, and on the first 3D frame of
//! a scene the title allocates ~3,500 such buffers at once (a ~2.8 s freeze).
//!
//! A low-priority background thread (`jaxe-ahead`, steered to E-cores on
//! hybrid CPUs) pre-allocates `JAXE_BUFFERS_AHEAD` (default 4096; `0` disables)
//! 64 KiB pairs during startup logos, then keeps up to 1024 in reserve while
//! VRAM usage stays below 70% of budget.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

/// The size of pre-allocated buffers: what small title buffers (<= 64 KiB) round to.
pub(crate) const SIZE: u64 = 1 << 16;

/// Steady-state reserve kept after the initial burst is filled.
const KEPT: usize = 1024;

struct Shared(ID3D12Resource, usize);
// SAFETY: D3D12 resources are free-threaded; the mapped pointer lives with the resource.
unsafe impl Send for Shared {}

struct Card(ID3D12Resource);
// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Card {}

static SHARED: Mutex<Vec<Shared>> = Mutex::new(Vec::new());
static CARD: Mutex<Vec<Card>> = Mutex::new(Vec::new());
static CARD_WANTED: AtomicBool = AtomicBool::new(false);
static TAKEN: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

fn first() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("JAXE_BUFFERS_AHEAD")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(4096)
            .min(16384)
    })
}

/// Starts the background pre-allocator thread once. Called only when the title
/// actually allocates a card-backed buffer (never inside `jaxe warm`).
pub(crate) fn start() {
    if first() == 0 {
        return;
    }
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        if std::thread::Builder::new()
            .name("jaxe-ahead".into())
            .spawn(fill)
            .is_err()
        {
            tracing::warn!("could not spawn jaxe-ahead buffer pre-allocator thread");
        }
    });
}

/// Signals that title buffers use VRAM card copies and starts pre-allocation.
pub(crate) fn want_card() {
    CARD_WANTED.store(true, Ordering::Relaxed);
    start();
}

/// Pops a pre-allocated 64 KiB CPU-mapped shared buffer if available.
pub(crate) fn shared() -> Option<(ID3D12Resource, *mut u8)> {
    if first() == 0 {
        return None;
    }
    let made = SHARED.lock().unwrap_or_else(|e| e.into_inner()).pop()?;
    TAKEN[0].fetch_add(1, Ordering::Relaxed);
    Some((made.0, made.1 as *mut u8))
}

/// Pops a pre-allocated 64 KiB device-local UAV buffer if available.
pub(crate) fn card() -> Option<ID3D12Resource> {
    if first() == 0 {
        return None;
    }
    CARD_WANTED.store(true, Ordering::Relaxed);
    let made = CARD.lock().unwrap_or_else(|e| e.into_inner()).pop()?;
    TAKEN[1].fetch_add(1, Ordering::Relaxed);
    Some(made.0)
}

/// Drains pre-allocated reserves under memory/commit pressure.
#[allow(dead_code)]
pub(crate) fn trim() -> usize {
    let s = SHARED.lock().unwrap_or_else(|e| e.into_inner()).drain(..).count();
    let c = CARD.lock().unwrap_or_else(|e| e.into_inner()).drain(..).count();
    s + c
}

fn fill() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    // SAFETY: lowers priority of this background thread only.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    crate::cores::keep_on_efficiency_cores("jaxe-ahead");

    let mut waited = 0;
    let host = loop {
        if let Some(host) = crate::host::host() {
            break host;
        }
        waited += 1;
        if waited > 1200 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };

    let began = std::time::Instant::now();
    let mut want = first();
    let mut said = false;
    loop {
        let shared_len = SHARED.lock().unwrap_or_else(|e| e.into_inner()).len();
        let card_len = CARD.lock().unwrap_or_else(|e| e.into_inner()).len();
        let card_wanted = CARD_WANTED.load(Ordering::Relaxed);
        let card_room = card_wanted
            && host
                .video_memory()
                .is_none_or(|[budget, used, ..]| used + SIZE <= budget / 100 * 70);
        let (more_shared, more_card) = (shared_len < want, card_len < want && card_room);
        if !more_shared && !more_card {
            if !said && shared_len >= want && (card_len >= want || !card_room) && card_wanted {
                said = true;
                tracing::info!(
                    "buffers of 64 KiB pre-allocated (JAXE_BUFFERS_AHEAD={}): {} shared, {} card in {:.1} s \
                     (taken {} / {}; keeping {})",
                    first(),
                    shared_len,
                    card_len,
                    began.elapsed().as_secs_f64(),
                    TAKEN[0].load(Ordering::Relaxed),
                    TAKEN[1].load(Ordering::Relaxed),
                    first().min(KEPT)
                );
                want = first().min(KEPT);
            }
            std::thread::sleep(std::time::Duration::from_millis(if said { 20 } else { 50 }));
            continue;
        }
        if more_shared
            && let Some((buffer, data)) = host.shared_buffer_now(SIZE)
        {
            SHARED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(Shared(buffer, data as usize));
        }
        if more_card
            && let Some(buffer) = host.uav_buffer_now(SIZE)
        {
            CARD.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(Card(buffer));
        }
    }
}
