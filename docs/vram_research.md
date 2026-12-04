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
