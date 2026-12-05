# Raw-buffer offset overflow

Status: implementation merged in PRs #33 and #35; user confirmed CI green and both PRs merged on 2026-12-05.  
Scope: ordinary raw-view scalar, vector/WIDE, and constant-buffer component-address lowering. No game launch was needed for the regression tests.

## Failure mode

A raw view uses a 32-bit byte offset. A multi-dword load forms later component addresses by adding 4-byte increments to its base. If an addition wraps, an out-of-range component can alias the beginning of the view. This is independent of physical VRAM capacity.

The original scalar regression, `multi_dword_scalar_buffer_load_does_not_wrap_component_offsets`, uses `s_buffer_load_dwordx2`, a dynamic offset of `0xFFFFFFFC`, and a tiny raw SRV with sentinel data at byte zero. Before the fix CI observed `[0, 77]` instead of `[0, 0]`; the in-range control expects `[77, 88]`.

## Implemented fixes

### PR #33 — scalar component addresses

PR #33 guards later component-address additions in both scalar lowering routes in `Lower::smem`:

- raw SRV / picked-view scalar loads;
- raw constant-buffer scalar loads.

A component whose computed address wrapped below its base produces zero rather than reading from the aliased low address.

### PR #35 — remaining raw and constant-buffer paths

PR #35 completed the remaining paths in `crates/victory-shader/src/emit/lower.rs`:

- `raw_dwords` now has checked and unchecked variants. Ordinary raw views use the checked variant; page-mapped title-memory accesses retain their separate 40-bit address handling.
- The checked vector path detects wrap in later component addresses and later four-dword chunk starts. Where a view length is available, the wrap check is combined with the existing component bounds check.
- Dynamic CBV fallback component addresses are checked and masked to zero on wrap. Constant CBV component-offset overflow is handled during translation and becomes zero without a runtime comparison.
- Scalar component zero does not pay an overflow comparison. For vector loads, the first component of the first chunk does not pay an additional wrap comparison.
- Overflow handling masks read-only load results to zero without introducing a per-component GPU control-flow branch. Known-bounded slot-table reads, single-dword reads, and the 40-bit page-mapped title-memory route retain the unchecked helper where their contracts make the ordinary raw-view guard inappropriate or unnecessary.

The regression coverage includes:

- dynamic multi-dword CBV fallback and its in-range control;
- CBV raw-twin / `constants_raw` route;
- dynamically picked CBV and raw-twin views;
- WIDE used-SRV and picked-view scalar routes;
- WIDE vector chunk-start wraparound (including the `dwordx8` second chunk case).

The WIDE-specific tests run in separate processes with `VICTORY_SHADER_OPT=127`, because the shader optimization setting is cached per process.

## Address models that remain separate

Do not apply the ordinary raw-view 32-bit wrap guard indiscriminately to root-memory or `resource::MEMORY` accesses. Title-memory page-directory accesses use a separate 40-bit address/carry model and remain on that path.

The structured-buffer large-index fix from PR #32 is also a separate boundary: structured raw-buffer byte offsets at or above 2 GiB remain conservatively out of range until a windowed-descriptor or equivalent 64-bit strategy is implemented. Preventing component-offset wraparound does not imply support for valid raw resources larger than 4 GiB.

## Validation boundary

- PR #33 and PR #35 were merged after the user confirmed their CI runs were green (2026-12-05).
- The regression tests exercise shader/HLE translation and test-adapter execution; they do not launch the game.
- No target-stack runtime result is claimed. Proton Experimental + the project-pinned vkd3d-proton fork + the Linux NVIDIA driver still require separate validation on the target machine.
- Avoid repeated long game starts for shader compiler iterations. Complete focused tests and source review first, then perform a deliberate target-runtime integration check.
