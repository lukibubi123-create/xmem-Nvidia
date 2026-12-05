//! The title's streaming budget, lowered at its graphics init
//! (`VICTORY_STREAM_BUDGET_MB=<MB>`; off without it). After larp's
//! `--stream-budget` (GPL-3, the same executable).
//!
//! What the title does (game_scarlett_master.exe 1.0.2.1, image offsets):
//! its graphics init writes constants sized for a console's memory into one
//! pool budget (+0x9c3e060, eight bytes, 6,236 MB on Series X) and ten
//! category budgets (+0x98d26e0, eight bytes each), then calls the pager's
//! init (+0x1e6c110, `fn(window size, pool size) -> bool`) with arguments it
//! took from them, and only then hands out streamed memory. Every hand-out
//! is checked against the pool budget, and its fit lowers the level caps of
//! the lowest-priority owners of a category that is over its budget. The
//! card memory the layer gives streamed textures and buffers follows what
//! the title streams, so a card with less memory than the console needs the
//! title to stream less; the budgets are the title's own means for that.
//! Lowering the pool's alone would refuse loads without telling the fit what
//! to thin, hence the categories, lowered in the same ratio.
//!
//! The budgets live in the image's zeroed data and are written at the init,
//! so they cannot be changed at load. Here the pager's init is wrapped: the
//! title's own runs first (its windows and pool keep the sizes it asked for),
//! then the budgets are lowered, on the init's thread and before any
//! hand-out. A budget is a multiple of 64 KiB, as the title counts its use.
//! Only lower: a value at or above the title's leaves the title's. `0`
//! lowers nothing and only reports. Either way the title's use of the pool,
//! its peak and its budget are logged every 10 s from then on.

#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

/// The pager's init: seven pushes and `sub rsp, 40h`, no RIP-relative
/// instruction among them.
const PAGER_INIT: usize = 0x1e6_c110;
const PAGER_INIT_PROLOGUE: [u8; 15] = [
    0x41, 0x57, // push r15
    0x41, 0x56, // push r14
    0x41, 0x55, // push r13
    0x41, 0x54, // push r12
    0x56, // push rsi
    0x57, // push rdi
    0x53, // push rbx
    0x48, 0x83, 0xec, 0x40, // sub rsp, 40h
];
/// The pool budget (eight bytes) and the ten category budgets after it;
/// the pool's use, its peak (eight bytes each) and the byte set when a
/// hand-out found no room in a job's budget.
const POOL_BUDGET: usize = 0x9c3_e060;
const POOL_USED: usize = 0x98d_26d8;
const POOL_PEAK: usize = 0x75d_db98;
const STARVED: usize = 0x98d_26d0;
const CATEGORY_BUDGETS: usize = 0x98d_26e0;
const CATEGORIES: usize = 10;

/// `VICTORY_STREAM_BUDGET_MB`: the pool budget asked for, in bytes, a
/// multiple of 64 KiB; `Some(0)` to report only. `None` if unset or not a
/// number (said).
pub fn asked() -> Option<u64> {
    let spec = std::env::var("VICTORY_STREAM_BUDGET_MB").ok()?;
    match spec.trim().parse::<u64>() {
        Ok(mb) => Some((mb << 20) & !0xFFFF),
        _ => {
            tracing::warn!(spec, "streaming budget: VICTORY_STREAM_BUDGET_MB is not a number of MB; left as it is");
            None
        }
    }
}

/// `budget` scaled by `asked / own`, down to a multiple of 64 KiB.
pub fn scaled(budget: u64, asked: u64, own: u64) -> u64 {
    if own == 0 {
        return budget;
    }
    ((u128::from(budget) * u128::from(asked) / u128::from(own)) as u64) & !0xFFFF
}

#[cfg(windows)]
static BASE: AtomicUsize = AtomicUsize::new(0);
#[cfg(windows)]
static TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
#[cfg(windows)]
static ASKED: AtomicU64 = AtomicU64::new(0);
#[cfg(windows)]
static DONE: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
type PagerInitFn = unsafe extern "system" fn(usize, usize) -> usize;

#[cfg(windows)]
unsafe extern "system" fn wrapped_pager_init(window_size: usize, pool_size: usize) -> usize {
    // SAFETY: `TRAMPOLINE` holds the displaced prologue and the jump back,
    // set before the hook was written.
    let ret = unsafe {
        let orig: PagerInitFn = std::mem::transmute(TRAMPOLINE.load(Ordering::Relaxed));
        orig(window_size, pool_size)
    };
    if !DONE.swap(true, Ordering::Relaxed) {
        // SAFETY: the budgets are in the mapped image (bounds checked at
        // install); the init's thread is here and no hand-out came yet.
        unsafe { lower(BASE.load(Ordering::Relaxed), ASKED.load(Ordering::Relaxed)) };
        let base = BASE.load(Ordering::Relaxed);
        let _ = std::thread::Builder::new().name("stream budget report".into()).spawn(move || report(base));
    }
    ret
}

/// Every 10 s: the title's use of the pool, its peak and its budget, and
/// whether a hand-out found no room.
#[cfg(windows)]
fn report(base: usize) {
    loop {
        std::thread::sleep(std::time::Duration::from_secs(10));
        // SAFETY: eight-byte and one-byte values in the mapped image
        // (bounds checked at install), written by the title's threads; a
        // torn read only misreports one line.
        let (used, peak, budget, starved) = unsafe {
            (
                ((base + POOL_USED) as *const u64).read_volatile(),
                ((base + POOL_PEAK) as *const u64).read_volatile(),
                ((base + POOL_BUDGET) as *const u64).read_volatile(),
                ((base + STARVED) as *const u8).read_volatile(),
            )
        };
        tracing::info!(
            used_mb = used >> 20,
            peak_mb = peak >> 20,
            budget_mb = budget >> 20,
            starved,
            "streaming budget: the title's streamed pool in use"
        );
    }
}

#[cfg(windows)]
unsafe fn lower(base: usize, asked: u64) {
    let pool = (base + POOL_BUDGET) as *mut u64;
    // SAFETY: caller's promise.
    let own = unsafe { pool.read_volatile() };
    if asked == 0 {
        tracing::info!(title_mb = own >> 20, "streaming budget: the title's budget left as it is (VICTORY_STREAM_BUDGET_MB=0, reporting only)");
        return;
    }
    if own == 0 || asked >= own {
        tracing::warn!(
            asked_mb = asked >> 20,
            title_mb = own >> 20,
            "streaming budget: the budget asked for is not below the title's, which stays"
        );
        return;
    }
    let mut was = [0u64; CATEGORIES];
    let mut now = [0u64; CATEGORIES];
    for i in 0..CATEGORIES {
        let at = (base + CATEGORY_BUDGETS + i * 8) as *mut u64;
        // SAFETY: caller's promise.
        unsafe {
            was[i] = at.read_volatile();
            now[i] = scaled(was[i], asked, own);
            at.write_volatile(now[i]);
        }
    }
    // SAFETY: caller's promise.
    unsafe { pool.write_volatile(asked) };
    let mb = |v: &[u64]| v.iter().map(|b| format!("{:.1}", *b as f64 / 1048576.0)).collect::<Vec<_>>().join(", ");
    tracing::info!(
        "streaming budget: the title's pool budget lowered from {} MB to {} MB (VICTORY_STREAM_BUDGET_MB), its category budgets from [{}] MB to [{}] MB",
        own >> 20,
        asked >> 20,
        mb(&was),
        mb(&now)
    );
}

/// Wraps the pager's init so that the budgets are lowered to `asked` bytes
/// right after it; said and left alone if its bytes differ.
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its
/// code yet.
#[cfg(windows)]
pub unsafe fn apply(base: usize, size: usize, asked: u64) {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualProtect,
    };

    if PAGER_INIT + PAGER_INIT_PROLOGUE.len() > size
        || POOL_BUDGET + 8 > size
        || CATEGORY_BUDGETS + CATEGORIES * 8 > size
        || POOL_USED + 8 > size
        || POOL_PEAK + 8 > size
    {
        tracing::warn!("streaming budget: the image is too small for the offsets (another build?); left as it is");
        return;
    }
    let at = base + PAGER_INIT;
    // SAFETY: inside the mapped image (checked above); nothing runs yet.
    let found = unsafe { std::slice::from_raw_parts(at as *const u8, PAGER_INIT_PROLOGUE.len()) };
    if found != PAGER_INIT_PROLOGUE {
        tracing::warn!(
            site = format_args!("{PAGER_INIT:#x}"),
            "streaming budget: the pager's init is not hooked, unexpected bytes (another build?)"
        );
        return;
    }
    // SAFETY: a fresh RWX page for the displaced prologue and the jump back.
    let trampoline =
        unsafe { VirtualAlloc(std::ptr::null(), 64, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) }.cast::<u8>();
    if trampoline.is_null() {
        tracing::warn!("streaming budget: VirtualAlloc for the trampoline failed; left as it is");
        return;
    }
    // SAFETY: `trampoline` is a 64-byte RWX allocation we own.
    unsafe {
        std::ptr::copy_nonoverlapping(PAGER_INIT_PROLOGUE.as_ptr(), trampoline, PAGER_INIT_PROLOGUE.len());
        let back = crate::range_allocator::jump_bytes(at + PAGER_INIT_PROLOGUE.len());
        std::ptr::copy_nonoverlapping(back.as_ptr(), trampoline.add(PAGER_INIT_PROLOGUE.len()), back.len());
    }
    BASE.store(base, Ordering::Relaxed);
    ASKED.store(asked, Ordering::Relaxed);
    TRAMPOLINE.store(trampoline as usize, Ordering::Relaxed);

    let mut patch = [0x90u8; PAGER_INIT_PROLOGUE.len()];
    patch[..14].copy_from_slice(&crate::range_allocator::jump_bytes(
        wrapped_pager_init as PagerInitFn as usize,
    ));
    let mut old = 0;
    // SAFETY: `at` is within the mapped image and nothing runs yet.
    unsafe {
        if VirtualProtect(at as *const _, patch.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            tracing::warn!("streaming budget: VirtualProtect failed for the pager's init; left as it is");
            return;
        }
        std::ptr::copy_nonoverlapping(patch.as_ptr(), at as *mut u8, patch.len());
        VirtualProtect(at as *const _, patch.len(), old, &mut old);
    }
    tracing::info!(
        site = format_args!("{PAGER_INIT:#x}"),
        asked_mb = asked >> 20,
        "streaming budget: the pager's init wrapped; the budgets are lowered right after it"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_scale_in_the_pools_ratio_to_64_kib() {
        let own = 6236u64 << 20;
        let asked = 4096u64 << 20;
        assert_eq!(scaled(own, asked, own), asked);
        let c = 1000u64 << 20;
        let s = scaled(c, asked, own);
        assert_eq!(s & 0xFFFF, 0);
        assert!(s < c && s > (c * 4096 / 6236) - 0x10000);
        assert_eq!(scaled(c, asked, 0), c);
    }

    #[test]
    fn prologue_is_fifteen_bytes_for_the_jump() {
        assert!(PAGER_INIT_PROLOGUE.len() >= 14);
    }
}
