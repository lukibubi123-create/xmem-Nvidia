# Raw-buffer offset overflow

Status: implementation merged in PR #33; CI green (confirmed by the user).  
Scope: multi-dword scalar raw-buffer reads in shader lowering. No game launch was needed for the regression test.

## Failure

A 32-bit byte offset can represent only `0x00000000..=0xFFFFFFFF`. A multi-dword scalar load forms later component addresses by adding 4, 8, or 12 bytes. If that addition wraps, an out-of-range component can alias the beginning of the view.

The regression test `multi_dword_scalar_buffer_load_does_not_wrap_component_offsets` uses `s_buffer_load_dwordx2`, a dynamic byte offset of `0xFFFFFFFC`, and a tiny raw SRV whose first dword contains the sentinel 77. Before the fix, CI observed `[0, 77]` instead of `[0, 0]`: the second component wrapped to byte offset zero. The in-range control at offset zero expects `[77, 88]`.

This is a 32-bit shader byte-offset issue, not a consequence of an 8-GiB or 12-GiB physical VRAM size.

## Fix merged in PR #33

PR #33, **test(shader): catch scalar raw buffer offset wraparound**, was merged to `main` on 2026-12-05 after green CI.

The change guards the component-address additions in the two scalar lowering routes in `Lower::smem`:

- the raw SRV / picked-view scalar-load route;
- the raw constant-buffer scalar-load route.

For a later component, the translated load is performed only when the computed address has not wrapped below the base address. The guarded result is zero when the component address overflows. This avoids using a magic out-of-range sentinel that might be a valid offset in a sufficiently large view.

The regression test directly exercises the raw SRV scalar route and checks the in-range control as well as the wrapping case. The cbuffer route received the corresponding guard, but is not independently covered by this specific regression test.

## Remaining coverage

This fix is deliberately scoped to the scalar component-address additions above. It does **not** establish that every wide/vector raw-buffer access is safe.

Still separate and requiring focused review/tests:

- `Lower::raw_dwords` and the optional `WIDE` path, including its vector component range checks;
- the `constants_raw` route wherever it uses the wide helper;
- root-memory and `resource::MEMORY` accesses, which use the 40-bit page-directory address model rather than an ordinary raw-view byte offset;
- boundary coverage for one-, two-, and four-dword scalar loads, last-valid-dword and straddling-view-end cases, and the cbuffer route itself.

Do not change the 40-bit title-memory mapping based only on this raw-view regression. It has a separate address contract and needs its own evidence.

## Validation boundary

- PR #33's CI was green before merge (user-confirmed).
- The regression is a shader/HLE translation test; it does not launch the game.
- This proves the tested lowering behavior under the CI test adapter. It does not prove execution on the target Proton + project-pinned vkd3d-proton + Linux NVIDIA driver stack.
- Target-stack validation remains a later integration check. Avoid launching the game for each compiler/test iteration; finish focused tests and static path review first.
- Do not infer support for valid raw buffers larger than 4 GiB merely from preventing component-offset wraparound.
