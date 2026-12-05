//! The title's Series X streaming heap, reduced before the title runs.
//!
//! The title asks for 6,236 MiB on Series X (the instruction below loads that
//! size into r11) and fills the heap as a streaming cache. A smaller request
//! reduces the backing allocation itself; it does not migrate a live pool or
//! change the XMem page-mapping ABI.
//!
//! Opt-in: a smaller heap can cause more asset reloads, late or blurry
//! textures, or other streaming issues. The code patch is guarded by the
//! original instruction bytes, so an unknown title build is left untouched.

use crate::frame_rate::Patched;
use crate::resolution::Site;

/// `movabs r11, 0x185c00000`: the Series X streaming-heap size.
pub(crate) const TILE_HEAP: Site = Site {
    at: 0x24796bc,
    what: "Series X streaming heap size",
    bytes: &[0x49, 0xbb, 0x00, 0x00, 0xc0, 0x85, 0x01, 0x00, 0x00, 0x00],
};

/// The title's unmodified Series X streaming heap, in MiB.
pub const SERIES_X_TILE_HEAP_MB: u64 = 6236;

/// The Series S streaming heap, in MiB.
pub const SERIES_S_TILE_HEAP_MB: u64 = 3977;

/// `VICTORY_TILE_HEAP_MB=<MiB>`, 1,024 to 6,236; `None` if unset or invalid.
pub fn asked_tile_heap_mb() -> Option<u64> {
    let spec = std::env::var("VICTORY_TILE_HEAP_MB").ok()?;
    let mb = parse_tile_heap_mb(&spec);
    if mb.is_none() {
        eprintln!(
            "VIctory: VICTORY_TILE_HEAP_MB={spec}: expected MiB from 1024 to {SERIES_X_TILE_HEAP_MB}"
        );
    }
    mb
}

pub(crate) fn parse_tile_heap_mb(spec: &str) -> Option<u64> {
    spec.trim()
        .parse::<u64>()
        .ok()
        .filter(|mb| (1024..=SERIES_X_TILE_HEAP_MB).contains(mb))
}

/// The original instruction with `mb` MiB in place of the title's size.
pub(crate) fn tile_heap_code(mb: u64) -> Vec<u8> {
    let mut code = vec![0x49, 0xbb];
    code.extend_from_slice(&(mb << 20).to_le_bytes());
    code
}

/// Applies `VICTORY_TILE_HEAP_MB`; a line in the log and on standard output.
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its
/// code yet.
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize) {
    let Some(mb) = asked_tile_heap_mb() else {
        return;
    };
    // SAFETY: the caller guarantees that the image is mapped and not running.
    let done = unsafe { crate::resolution::write(base, size, &TILE_HEAP, &tile_heap_code(mb)) };
    let offset = format!("{:#x}", TILE_HEAP.at);
    match done {
        Patched::Done => {
            tracing::info!(site = %offset, mb, "memory budget: Series X streaming heap size patched")
        }
        Patched::Differs => tracing::warn!(
            site = %offset,
            "memory budget: not patched, the title's bytes there are not the expected instruction (another build?)"
        ),
        Patched::Failed(why) => {
            tracing::warn!(site = %offset, why, "memory budget: not patched")
        }
    }
    println!(
        "memory budget: {} ({mb} MiB, title default {SERIES_X_TILE_HEAP_MB}) at title+{offset}: {done:?}",
        TILE_HEAP.what
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_size_recreates_the_unmodified_instruction() {
        assert_eq!(tile_heap_code(SERIES_X_TILE_HEAP_MB), TILE_HEAP.bytes);
    }

    #[test]
    fn four_gib_is_encoded_as_the_immediate_size() {
        assert_eq!(
            tile_heap_code(4096),
            [0x49, 0xbb, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00]
        );
    }

    #[test]
    fn series_s_size_is_encoded_as_the_known_heap_size() {
        assert_eq!(
            tile_heap_code(SERIES_S_TILE_HEAP_MB),
            [0x49, 0xbb, 0x00, 0x00, 0x90, 0xf8, 0x00, 0x00, 0x00, 0x00]
        );
    }

    #[test]
    fn sizes_parse_within_the_supported_range() {
        assert_eq!(parse_tile_heap_mb("4096"), Some(4096));
        assert_eq!(parse_tile_heap_mb(" 6236 "), Some(6236));
        assert_eq!(parse_tile_heap_mb("1024"), Some(1024));
        assert_eq!(parse_tile_heap_mb("1023"), None);
        assert_eq!(parse_tile_heap_mb("6237"), None);
        assert_eq!(parse_tile_heap_mb("big"), None);
    }
}
