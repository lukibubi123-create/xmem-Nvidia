# Raw-buffer offset overflow investigation

Status: investigation in progress  
Base revision: `08b7cbdfa352b470f8f7de4564e25a685b6d90dc` (`main`)  
Scope: shader lowering of multi-dword raw-buffer reads; no game launch

## Why this investigation exists

A 32-bit byte offset can represent only `0x00000000..=0xFFFFFFFF`. When a shader computes the byte address of a later component of a multi-dword load, adding 4, 8, or 12 can wrap to the beginning of the 32-bit range. This is separate from the GPU's physical VRAM capacity: an 8-GiB card does not make a 32-bit raw-buffer offset 64-bit.

The structured-buffer fix merged in PR #32 protects the structured element-index-to-byte-offset conversion. It does not automatically protect every other raw-buffer access path.

## Code paths inspected

### `Lower::raw_dwords` — primary candidate

File: `crates/victory-shader/src/emit/lower.rs`

This helper emits one `rawBufferLoad.f32` for up to four dwords at a time:

1. It computes each chunk start as `addr + 4 * first` using 32-bit DXIL integer arithmetic.
2. It calls `at(h, start, 4)` to clamp the first dword when the host view has a known length.
3. It extracts later components from the same vector load.
4. For each later component, it computes `end = start + (4 * k + 3)` and accepts the component when `end < len`.

The later-component check has no explicit carry/wrap test. If `end` wraps below `len`, the comparison can classify an out-of-range component as in range. The vector raw load also relies on the host/DXIL raw-buffer out-of-bounds behavior for its component offsets.

This is a concrete arithmetic weakness in the guard, but it is not yet proof that NVIDIA's driver returns an aliased low-address value. That requires a regression test that executes the translated shader.

Relevant call sites include scalar buffer loads of multiple dwords in `Lower::smem`, including raw descriptor paths and the `constants_raw` path. The helper is also used to read the host's slot-stride table.

### `s_buffer_load_dwordxN` — default scalar path

In `Lower::smem`, when the optional `WIDE` shader optimization is disabled (the default), a multi-dword scalar load loops over components and forms each address as `addr + 4 * k` before calling `at(h, a, 4)`. That addition is 32-bit. For `addr = 0xFFFFFFFC`, component 1 wraps to zero and its independent range check can accept the start of a small view. This is a more direct candidate than the vector-load-only path above and is the first regression target.

A focused test is being added to `size_tests.rs`: it uses `s_buffer_load_dwordx2`, a dynamic scalar offset of `0xFFFFFFFC`, and a tiny raw SRV whose first dword is 77. The required result is zero for both components; the same instruction at offset zero must still return the in-range control values.

### `Lower::at` — shared range helper

`at(h, off, bytes)` checks the last byte using `off + (bytes - 1) < len`. For aligned dword accesses of four bytes, `off + 3` does not wrap when `off` is a valid 4-byte-aligned `u32` start. Larger spans and callers that form their own component ends still need explicit overflow handling.

### `Lower::flat` / `Lower::root_memory` — separate address model

The global-load path for root descriptors can route through `root_memory`, which reconstructs a 40-bit title-memory address from a 32-bit signed offset and a 64-bit base, then maps it through the 64-KiB page directory. That is not the same as a raw view's 32-bit byte offset. It has a separate signed-offset contract and should not be changed as part of the first raw-view fix without its own evidence.

### `Lower::memory_flat` — separate page-mapped path

Title-memory accesses tracked as `resource::MEMORY` use the 40-bit page-directory path and a vector raw load. They should be tested separately from ordinary raw descriptor views.

## Regression-test plan

Use a deliberately tiny raw buffer with a non-zero sentinel in dword zero. Translate a multi-dword scalar buffer load whose dynamic byte offset is near `0xFFFFFFFC`. An incorrect component wrap would expose the sentinel; correct out-of-range behavior must return zero for every out-of-range component.

The test should cover:

- a normal in-range multi-dword load as a control;
- the last valid dword and a load that straddles the view end;
- offsets near `0xFFFFFFFC`, where later dword components cross the 32-bit boundary;
- the same path with one-, two-, and four-dword loads where the ISA/test harness permits;
- both WARP and hardware execution where available, with the actual adapter reported (a WARP request may resolve to hardware).

The exact instruction encoding and descriptor route must be verified before relying on the test. The test must demonstrably lower through `Lower::raw_dwords`; merely testing `buffer_load_dword` or the already-fixed structured-index path is not sufficient.

## Non-goals for the first change

- Do not infer a 4-GiB limit from the RTX 3070's 8-GiB VRAM.
- Do not change the 40-bit title-memory page mapping or `root_memory` signed-offset behavior without a separate regression test.
- Do not claim support for valid buffers larger than 4 GiB merely by preventing wraparound.
- Do not launch the game for each iteration. Use focused shader tests, DXIL validation, and CI first; reserve target Proton/Linux/NVIDIA runtime validation for a later integration pass.

## Acceptance criteria

1. A regression test proves that the selected shader path reaches `Lower::raw_dwords`.
2. The test fails against the vulnerable lowering and passes with the fix.
3. The fix rejects wrapped component ends as out of range without changing valid in-range multi-dword reads.
4. Existing shader/HLE and GPU test suites pass in CI.
5. This document is updated with the final code path, behavior, test results, and any remaining size limitation.
