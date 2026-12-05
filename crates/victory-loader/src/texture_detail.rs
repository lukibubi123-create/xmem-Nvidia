//! Streamed textures one or two levels coarser than the title asks for
//! (`VICTORY_TEXTURE_DETAIL=0|1|2`; 0, the title's own, without it). After
//! larp's texture detail option (GPL-3, the same executable).
//!
//! What the title does (game_scarlett_master.exe 1.0.2.1, image offsets):
//! one leaf function (+0x4f50520, `fn(distance², thresholds, n, scale) ->
//! band` in xmm0, rdx, r8d, xmm3; the band in eax) picks the band of every
//! streamed texture it asks for: the first `i` below `n` with
//! `thresholds[i] > distance² * scale` (an unordered compare is not above),
//! else `n`, through the byte table {3, 2, 1, 0, 0, 0, 0, 0} (+0x6186890).
//! A band is one mip level, 3 the finest, and the thresholds are four times
//! apart (two in distance). Its five callers (the entity, sized, type-2 and
//! drawable request paths) cap the result by the view afterwards.
//!
//! Here the function is replaced whole by [`band`]: the title's band less
//! the levels asked for, at least 0. Every streamed texture is then asked
//! for that many levels coarser at every distance, the nearest ones too,
//! through the title's own jobs. Scaling the thresholds instead would move
//! the bands outward but leave the nearest textures whole.

#[cfg(windows)]
use std::sync::atomic::{AtomicU32, Ordering};

/// The band choice: `test r8d, r8d; je` and the scale's multiply, the
/// first 14 of its 53 bytes (a leaf, nothing jumps into them from outside).
const BAND_CHOICE: usize = 0x4f5_0520;
const BAND_CHOICE_HEAD: [u8; 14] = [
    0x45, 0x85, 0xc0, // test r8d, r8d
    0x74, 0x2c, // je +0x2c
    0xc5, 0xe2, 0x59, 0xc0, // vmulss xmm0, xmm3, xmm0
    0x44, 0x89, 0xc0, // mov eax, r8d
    0x31, 0xc9, // xor ecx, ecx
];

/// `VICTORY_TEXTURE_DETAIL`: levels coarser, 0 to 2. `None` if unset or 0;
/// out of range or not a number is said and left as the title's.
pub fn asked() -> Option<u32> {
    let spec = std::env::var("VICTORY_TEXTURE_DETAIL").ok()?;
    match spec.trim().parse::<u32>() {
        Ok(0) => None,
        Ok(k @ 1..=2) => Some(k),
        _ => {
            tracing::warn!(spec, "texture detail: VICTORY_TEXTURE_DETAIL is not 0, 1 or 2; left as the title's");
            None
        }
    }
}

/// The title's band for `x = distance² * scale` over `thresholds`, less
/// `drop`, at least 0.
pub fn pick(x: f32, thresholds: &[f32], drop: u32) -> u32 {
    // `t > x` is false for an unordered pair, as the title's `ja`.
    let i = thresholds.iter().position(|&t| t > x).unwrap_or(thresholds.len());
    3u32.saturating_sub(i as u32).saturating_sub(drop)
}

#[cfg(windows)]
static DROP: AtomicU32 = AtomicU32::new(0);
/// Calls by the title's own band (0 to 3), before the drop.
#[cfg(windows)]
static BANDS: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

#[cfg(windows)]
fn count(title_band: u32) {
    BANDS[title_band.min(3) as usize].fetch_add(1, Ordering::Relaxed);
}

/// Every 10 s: how many bands the title asked for, by its own band.
#[cfg(windows)]
fn report() {
    loop {
        std::thread::sleep(std::time::Duration::from_secs(10));
        let b: Vec<u64> = BANDS.iter().map(|c| c.load(Ordering::Relaxed)).collect();
        tracing::info!(
            band0 = b[0],
            band1 = b[1],
            band2 = b[2],
            band3 = b[3],
            "texture detail: bands the title picked since the start, by its own band (3 the finest)"
        );
    }
}

/// In place of the title's band choice.
#[cfg(windows)]
unsafe extern "system" fn band(d2: f32, thresholds: *const f32, n: u32, scale: f32) -> u32 {
    let drop = DROP.load(Ordering::Relaxed);
    if n == 0 {
        // With none the title reads nothing (the pointer need not be one).
        count(pick(0.0, &[], 0));
        return pick(0.0, &[], drop);
    }
    // SAFETY: the title's `n` thresholds, as the function replaced reads them.
    let thresholds = unsafe { std::slice::from_raw_parts(thresholds, n as usize) };
    let own = pick(d2 * scale, thresholds, 0);
    count(own);
    own.saturating_sub(drop)
}

/// Replaces the band choice so that streamed textures are asked for `drop`
/// levels coarser; said and left alone if its bytes differ.
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its
/// code yet.
#[cfg(windows)]
pub unsafe fn apply(base: usize, size: usize, drop: u32) {
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};

    if BAND_CHOICE + BAND_CHOICE_HEAD.len() > size {
        tracing::warn!("texture detail: the image is too small for the offset (another build?); left as the title's");
        return;
    }
    let at = base + BAND_CHOICE;
    // SAFETY: inside the mapped image (checked above); nothing runs yet.
    let found = unsafe { std::slice::from_raw_parts(at as *const u8, BAND_CHOICE_HEAD.len()) };
    if found != BAND_CHOICE_HEAD {
        tracing::warn!(
            site = format_args!("{BAND_CHOICE:#x}"),
            "texture detail: the band choice is not replaced, unexpected bytes (another build?)"
        );
        return;
    }
    DROP.store(drop, Ordering::Relaxed);
    let jump = crate::range_allocator::jump_bytes(
        band as unsafe extern "system" fn(f32, *const f32, u32, f32) -> u32 as usize,
    );
    let mut old = 0;
    // SAFETY: `at` is within the mapped image and nothing runs yet.
    unsafe {
        if VirtualProtect(at as *const _, jump.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            tracing::warn!("texture detail: VirtualProtect failed for the band choice; left as the title's");
            return;
        }
        std::ptr::copy_nonoverlapping(jump.as_ptr(), at as *mut u8, jump.len());
        VirtualProtect(at as *const _, jump.len(), old, &mut old);
    }
    let _ = std::thread::Builder::new().name("texture detail report".into()).spawn(report);
    tracing::info!(
        site = format_args!("{BAND_CHOICE:#x}"),
        levels = drop,
        "texture detail: streamed textures asked for this many levels coarser (the band choice replaced)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_band_is_the_titles_table_less_the_drop() {
        let t = [1.0, 4.0, 16.0];
        assert_eq!(pick(0.5, &t, 0), 3);
        assert_eq!(pick(2.0, &t, 0), 2);
        assert_eq!(pick(8.0, &t, 0), 1);
        assert_eq!(pick(100.0, &t, 0), 0);
        assert_eq!(pick(0.5, &t, 1), 2);
        assert_eq!(pick(0.5, &t, 2), 1);
        assert_eq!(pick(8.0, &t, 2), 0);
        assert_eq!(pick(0.0, &[], 0), 3);
        // Unordered: never above, so past every threshold.
        assert_eq!(pick(f32::NAN, &t, 0), 0);
        // Seven thresholds: the table's 0 for the last ones.
        assert_eq!(pick(1e9, &[1.0; 7], 0), 0);
    }
}
