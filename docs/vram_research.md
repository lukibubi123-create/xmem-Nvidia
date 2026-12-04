# VRAM research: 8 GB NVIDIA / memory admission

Status: investigation in progress. This document records source observations and hypotheses; it is not a diagnosis and proposes no code change.

## Context and user observations

- Test system: RTX 3070 with 8 GB physical VRAM, PikaOS, NVIDIA driver 620.73.4.
- In the 3D scene, the user observed VRAM at 100% in the NVIDIA overlay (the overlay showed about 6.76 GB). After the image froze and audio stopped, VRAM remained full until the process was manually killed.
- With ray tracing disabled (`VICTORY_BVH_BUILDER=0`), the game initially rendered much further and a cutscene moved briefly, but the same eventual freeze occurred.
- An Xbox Series S profile test produced an unhandled `0x80000003` (STATUS_BREAKPOINT) in the game image DLL. This is separate evidence and is not yet linked to VRAM exhaustion.
- The user suspects the 8 GB card may be oversubscribed; this remains a hypothesis.

## Relevant run telemetry supplied by the user

At 2026-12-04 20:26:06, DXGI reported local memory budget about 6,647 MB and process current usage about 2,431 MB (after swap-chain creation: budget 6,645 MB, usage 2,463 MB).

At 20:26:46, the resource admission log reported:

```text
texture room: none
budget=6634 used=5338 textures=1662 pool_room=0 targets=412
kept_for_targets=1245 line=5705 most=6103
under_most=true under_line=false
```

Interpretation:
- DXGI local budget was about 6.63 GB; DXGI current usage for this process had grown to about 5.34 GB.
- The ordinary host-texture admission check denied further texture copies.
- `textures=1662` is one tracked category, not total GPU texture memory.
- `targets=412` is the current host-target/other-copy amount used in the reserve calculation.
- `kept_for_targets=1245` is withheld headroom, not already allocated VRAM.
- `pool_room=0` means no unoccupied texture-pool block bytes were available to count as reusable room.
- The NVIDIA overlay's 6.76 GB and XMem's internal `3053 MB in VRAM` counter are different accounting views and must not be equated to DXGI process usage.

Other log observations:
- A warning followed: `textures picked by index: the card has no room for more; they wait`.
- Existing resident textures were still updated even while new texture admission was denied.
- The log also contained repeated decoration-bake source refresh failures (for example cumulative `failed=19` after eight bakes). The aggregate counter does not identify whether each failure was a missing host resource, mirror failure, deferred staging, or refused upload.
- The supplied excerpts did not establish a GPU device removal or a specific synchronization deadlock.

## Source findings already confirmed

### `resource::room()`

The function gates a specific class of host copies: title-filled textures made for shaders that pick textures by descriptor index. It is not a global GPU-memory admission controller.

It first permits an unconditional floor:
- Up to 2 GiB, capped at one quarter of a nonzero reported local budget.
- If no usable budget is reported, the floor remains 2 GiB.

Above that floor, with a nonzero DXGI budget, it requires both:
- process local usage below 92% of budget;
- `used - pool_room + kept_for_targets` below the configured room percentage of budget.

If DXGI reports a zero/unavailable budget, the fallback permits this category up to 4 GiB (`WITHOUT_BUDGET`) without checking current usage.

### Render-target reserve

The reserve is computed from `HOST_TEXTURES[1] - KINDS[1]`, i.e. host texture bytes beyond the tracked indexed texture copies. The reserve starts from one quarter of local budget, capped at 3,072 MB, less current target/other host-copy bytes.

By default, the reserve can be released after target growth settles: `VICTORY_TARGETS_SETTLED_MB` defaults to 1,024 MB, clamped to the budget-scaled reserve. It is kept again if target allocations grow by a 64 MiB step. This is a planning reserve, not a physical allocation and not a universal enforcement barrier.

### Texture pool

The NVIDIA default pool maximum is one eighth of the reported local budget, capped at 1,536 MB. If the budget is unavailable, the default calculation assumes 8 GiB before dividing by eight. The maximum is initialized once through `OnceLock`.

The pool is an allocator for eligible placed textures. It is not a total VRAM cap. If pool growth is unavailable or the resource is ineligible, `host_texture_in()` can fall back to `CreateCommittedResource` when growth is allowed.

### Additional allocations

The host resource code includes direct committed-resource paths. Depth resources with unordered-access flags can receive a colour twin and, depending on format/planes, additional resources. These are not ordinary pooled texture pieces. Their exact accounting and admission controls still need to be traced.

## Preliminary hypotheses (not conclusions)

1. The 8 GB configuration may allow enough non-indexed, render-target, depth-twin, or other committed resources to consume the remaining DXGI budget after indexed texture admission has already stopped.
2. The target reserve may not constrain all resource creation paths; it is used by the indexed-texture room calculation, not as a global allocator limit.
3. If DXGI budget reporting is zero or changes unexpectedly on this driver/Proton combination, fallback behavior could be materially more permissive. The supplied 20:26 excerpt does show a nonzero budget, so this is not established for that snapshot.
4. RT increases resource pressure or changes the workload, but the eventual freeze without RT means RT is not a necessary condition for the failure.
5. The decoration-bake failures may contribute to missing visual data, but do not yet explain the full freeze.

## Next investigation

Trace all call sites and accounting for:
- `hosted_for()`, `hosted()`, `host_resource()`;
- `host_texture()`, `host_texture_in()`, and direct `CreateCommittedResource` calls;
- `twin_texture()` and depth/stencil auxiliary allocations;
- `HOST_TEXTURES`, `KINDS`, target reserve accounting, and any residency/budget checks around those allocations.

Then distinguish which allocations are:
1. counted in `targets`;
2. counted in `KINDS[1]`;
3. subject to `room()`;
4. subject to a separate residency or budget limit;
5. not represented by these counters.

No runtime files or settings have been changed as part of this research.


## Step 1 completed: allocation paths and accounting

### Where the admission check actually runs

The decisive check for indexed textures is in `draw.rs`'s `heap_textures` pass:
- It asks `room_lately()` before making/updating a new indexed texture.
- If room is closed, it may still call `in_existing_heap()`. That path calls `hosted_for(..., fit=Some(...))`, which calls `host_texture_in(..., grow=false)`: it can reuse an existing pool block, but cannot grow the pool or fall back to a committed allocation.
- If it cannot reuse an existing block, the descriptor slot is held back and retried later.
- Already-existing host copies can still be updated because that does not require another texture allocation.

This is a targeted admission mechanism for the indexed-texture queue, not a guard around every call to `hosted()` or `host_resource()`.

Other draw/descriptor paths call `host_resource()`, `host_copy()`, `host_transition()`, or `twin()`. These reach `hosted_for(..., fit=None)`; if the host copy does not exist, they call `host_texture()` with growth enabled. No `room()` check is performed inside `hosted_for()` or `host_texture_in()`. This means those callers can create a host texture even when the indexed-texture queue's admission line is closed.

### What the counters include

- `HOST_TEXTURES[0/1]` is incremented/decremented by every `HostTexture::new/Drop`: count and bytes of host texture objects.
- `KINDS[0/1]` is incremented only when a `HostTexture` is marked `filled`, i.e. a copy of a title-filled texture whose contents come from title memory.
- `targets = HOST_TEXTURES[1] - KINDS[1]` therefore includes the host copies of render-target/depth/UAV resources and `HostTexture`-wrapped depth twins/plane twins. It is not just the game's original render-target textures.
- Depth twins are created as separate committed textures, then wrapped with `HostTexture::new`, so their texture bytes are included in `HOST_TEXTURES` and in `targets`.
- For depth-stencil formats, the stencil transfer `through` buffer is created separately by `host.uav_buffer()`. It is a committed device-local buffer and is not included in `HOST_TEXTURES` / `targets`. The buffer path has separate `MADE[4]` / `MADE[5]` counters.
- `shared_buffer()` and texture staging/upload buffers use custom L0 or upload heaps; they are not the same category as local default-heap textures. They still matter to total system memory, but should not be mistaken for local texture bytes.

### Allocation paths by type

1. **Indexed title-filled textures**
   - Normal path: `hosted_for(..., fit=None)` → `host_texture()` → `host_texture_in(..., grow=true)`.
   - Eligible textures first try the 64 MiB texture-block pool.
   - If the pool cannot provide a piece (including reaching its configured block cap), the normal path can fall through to `CreateCommittedResource`. Thus the pool maximum does not cap total texture memory.
   - The indexed queue's special closed-room recovery path uses `grow=false`, so it only reuses holes in blocks already allocated.

2. **Render-target/depth/UAV host copies**
   - `fills(desc)` is false for textures with target, depth, or unordered-access flags.
   - These are not eligible for the filled-texture pool branch in `host_texture_in()`; the normal growth-enabled path creates them as committed resources.
   - Their bytes are counted in `HOST_TEXTURES` and contribute to `targets`, but creation is not itself gated by `room()`.

3. **Depth twins**
   - A depth+UAV texture can receive a colour twin through `twin_texture()`.
   - Stencil formats can additionally receive a separate depth-plane twin and a device-local `through` UAV buffer.
   - The colour/plane textures are counted by `HOST_TEXTURES` through `HostTexture::new`; the `through` buffer is not.
   - These twin resources are separate committed allocations and have no direct check against the `room()` admission threshold.

4. **Other device-local buffers**
   - `host.uav_buffer()` creates a committed default-heap buffer and records its bytes in `MADE[4/5]`; it does not consult the texture room calculation.
   - `shared_buffer()` and upload/staging buffers are separate memory classes and have their own `MADE` counters.

### Residency and allocation failure handling

- `host::resident()` does not implement a VRAM budget or admission limit. It calls `image_fence::allocated()` and returns `Ok(())`.
- `image_fence::allocated()` tracks resources created while earlier GPU submissions may still be in flight, so later image publication can wait for the appropriate fence. It is a lifetime/synchronization mechanism, not a VRAM cap.
- The `not_resident()` helper currently returns `D3D12_HEAP_FLAG_NONE`; the helper's name should not be mistaken for a budget-management policy.
- `residency::allocation_error()` reacts only to `E_OUTOFMEMORY` by pausing texture uploads for 500 ms. `admit_texture_pass()` is just the inverse of that short pause.
- The committed host texture path calls `allocation_error()` on a failed creation. The depth twin and UAV-buffer paths log their own failures, but do not add a separate proactive budget check.
- `prefetch_limit()` is a soft per-frame staging/upload limit (64 MiB in a constrained case); it is not a limit on committed local GPU allocations.

### Other pressure controls that do exist

- `over_cap()` reads DXGI local usage as a percentage of budget. For eligible streamed, placed 2D textures, it skips the largest mips when usage reaches 92% and 97% (maximum side becomes 512 or 256 rather than 1,024). This is a targeted streaming-resolution adjustment, not a global cap on host textures, render targets, or twins.
- `let_go_idle()` uses `vram_plan()` to evict idle host copies of title-filled textures under pressure. The sweep deliberately only releases textures the title fills and that are not host-written; render-target/depth/UAV copies and twins are not candidates for this same eviction path.
- The target reserve is included in the indexed-texture admission calculation and the idle-texture eviction plan. It does not prevent target/twin allocations themselves from being created.

## Updated assessment after Step 1

The strongest source-level finding is now more specific than the initial suspicion:

**The runtime has a VRAM-aware admission/eviction policy for one important texture class, but it does not apply a single global admission limit to all host GPU allocations.**

In particular:
- the indexed texture queue can stop admitting new textures;
- ordinary resource use can still create host copies through other `hosted()` call sites;
- target/depth/UAV textures and depth twins are committed allocations;
- the depth-stencil transfer buffer is a separate device-local committed allocation outside the `HOST_TEXTURES` counter;
- there is no proactive global budget check in `resident()`.

This makes oversubscription on an 8 GB card a technically plausible failure mode, even though the supplied log shows that the indexed texture queue did correctly close its admission line. It does **not** yet prove that these bypass paths caused the freeze, nor quantify their contribution in the user's run.

### Next investigation

The next useful step is to quantify which host allocations actually occur in the failing world:
- correlate the existing `HOST_TEXTURES`, `KINDS`, `TWINS`, `MADE[4/5]`, and DXGI usage counters;
- inspect the exact depth/UAV resource descriptions and twin creation counts in the user's logs;
- trace the decoration-bake failures separately, since their aggregate counter is not yet a VRAM-specific failure code.

No runtime files or settings have been changed as part of this research.
