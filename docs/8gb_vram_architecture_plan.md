# 8 GB VRAM Architecture Plan

Status: implementation in progress  
Branch: `feature/8gb-vram-budget-governor`  
Target: make the unified-memory/ReBAR path robust on 8 GB NVIDIA cards without sacrificing render-critical allocations or introducing avoidable PCIe copies.

## 1. Problem statement

The current allocation policy has multiple partially independent accounting domains:

- Unified-memory title pools may prefer BAR-visible local VRAM for combined/write-combined allocations.
- Render-side host resources (including render targets, depth/UAV resources, twins and committed fallback allocations) are created through separate paths.
- The texture `room()` admission check only governs a subset of descriptor-indexed texture copies.
- NVIDIA currently keeps a fixed fraction of reachable local memory for host resources in `um.rs`; this does not react to the live Vulkan/DXGI budget.
- The `LIVE_VRAM` check and increment are not one atomic reservation, so concurrent allocations can race past the cap.

The observed 8 GB issue is consistent with VRAM pressure, but the design must not assume every freeze is proven to be caused by one allocator. The aim here is a sound 8 GB allocation architecture, not a one-off game-specific workaround.

## 2. Constraints and invariants

1. Preserve unified-memory semantics: title pools remain directly backed by either BAR-visible VRAM or system RAM. Do not introduce staging copies as a default fallback.
2. Keep render-critical host allocations viable. Title pools must not consume the headroom needed for swapchain, render targets, depth/UAV resources and other essential renderer allocations.
3. Treat Vulkan heap budget/usage as dynamic driver-provided guidance, not as physical capacity or a guaranteed reservation.
4. Avoid double-counting. `LIVE_VRAM` is an internal subset of process allocations; when combining it with external process usage, count each byte exactly once.
5. Every reservation must be concurrency-safe and rolled back on allocation failure.
6. Existing non-NVIDIA behavior and current defaults must remain unchanged unless source inspection demonstrates a shared safe implementation.
7. Do not demote/migrate a live pool unless its views, GPU use, fences and address mappings make the transition safe.
8. Keep diagnostic scripts (including `doctor.sh`) untouched.
9. No speculative performance optimizations or broad RAM fallback policy. RAM-backed title pools are the existing unified-memory fallback, not an intermediate copy path.

## 3. Intended architecture

Introduce a shared local-VRAM budget/reservation authority used by the allocation classes that compete for the same physical heap.

Priority order:

1. **Essential renderer resources** — swapchain and render-critical resources must be able to claim reserved headroom.
2. **Title combined pools** — BAR-visible title memory gets the remaining budget; allocations fall back to ordinary system-RAM backing when no safe local capacity remains.
3. **Opportunistic/reconstructable copies** — texture copies and similar caches are admitted only when global headroom allows and can be evicted before essential resources are affected.

The authority should combine:
- live device-local heap budget and usage where available;
- a conservative safety margin / renderer reserve;
- internal reservations for allocations made through this code;
- allocation class and release/rollback behavior.

The precise accounting formula must be derived from the existing Vulkan allocator and resource lifetimes before coding. It must not blindly subtract both driver usage and internal counters if driver usage already includes those allocations.

## 4. Implementation sequence

### Step A — plan and source audit
- Record the architecture and invariants in this document.
- Re-check the current allocator, Vulkan heap-budget query, resource creation paths and release paths on this branch.
- Map each relevant allocation class to the proposed governor and identify any allocations that cannot yet be tracked safely.

### Step B — safe reservation primitive
- Replace the check-then-increment VRAM accounting with an atomic reservation operation (CAS loop or equivalent).
- Ensure allocation failure and early returns release the reservation exactly once.
- Keep existing policy limits initially; do not combine this correctness change with a policy retune.
- Add focused tests for concurrent reservations, limit boundaries and rollback.

### Step C — live budget inputs
- Identify the authoritative Vulkan heap and query its budget/usage through the existing device/allocator context.
- Define a conservative effective capacity without double-counting internal allocations.
- Handle missing/unsupported budget extensions with the existing conservative fallback.
- Avoid querying a different Vulkan device or a standalone diagnostic process.

### Step D — renderer resource accounting
- Use the adapter's process-wide local-memory `CurrentUsage` as the shared accounting source for D3D12 host allocations (committed fallback resources, render targets, depth/UAV images, twins and buffers) and the Vulkan title pools on the same adapter.
- Do not add a second per-resource byte ledger for allocations already represented by `CurrentUsage`; that would double-count them.
- Derive the remaining renderer reserve from its configured total reserve minus the renderer's estimated current share (`CurrentUsage - LIVE_VRAM`).
- Keep class-specific counters for diagnostics and cache eviction, not as a second global allocation total.
- Keep title-pool admission behind the shared governor; the separate texture-copy admission/eviction policy remains a targeted cache policy and is reviewed in Step F.

### Step E — title pool policy
- Allow combined/write-combined title pools to use only the remaining local budget after renderer reserve and current allocations.
- Preserve direct BAR-visible backing when admitted; otherwise use the existing RAM-backed unified-memory path.
- On NVIDIA, raise the default total renderer reserve to at least 65% of the live process budget, while retaining the existing 50%-of-reachable-VRAM baseline as a floor.
- Keep `VICTORY_UM_CARD_KEEP_MB` as an explicit absolute override.
- Keep other vendors' behavior stable. The 65% ratio is provisional and must be validated against 8 GB and 12 GB workloads before being treated as final.

### Step F — opportunistic resource pressure
- Reuse the existing DXGI process budget signal for texture-copy admission, idle-copy eviction, texture-block reclamation and mip pressure.
- Source audit confirms these paths already query the same host adapter budget/usage; no duplicate global byte counter is added.
- Evict only resources whose contents can safely be recreated.
- Keep fence and GPU lifetime rules intact.

### Step G — validation and tuning
- Run formatting, unit tests and the project's available build/check targets where the environment permits.
- Review reservation balance and allocation paths statically.
- Document what was and was not tested.
- Tune 8 GB defaults only from measured behavior; do not treat 12 GB README measurements as direct 8 GB targets.

## 5. Initial measurable outcomes

- No concurrent over-reservation beyond the configured local-memory limit.
- No reservation leaks on failed allocations or resource destruction.
- Renderer-critical allocations retain explicit headroom.
- Combined title pools can fall back to RAM without an extra staging/copy layer.
- Texture-copy admission responds to global pressure rather than only its own narrow pool.
- Existing non-NVIDIA behavior remains unchanged.

## 6. Risks and open questions

- Vulkan heap budget is a driver/OS estimate and may change asynchronously.
- Some Vulkan allocations may be made by external libraries or paths not owned by this project; they may appear in driver usage but cannot be individually classified.
- The correct renderer reserve must be based on actual allocation classes and observed peaks, not a guessed fixed number.
- Pool promotion/demotion is intentionally out of initial scope until mapping, aliasing, GPU synchronization and address stability are proven safe.
- A global governor can expose lifetime/accounting bugs; every reserve/release pair needs explicit ownership.

## 7. Progress log

- [x] Created this implementation branch from `main`.
- [x] Step A: source audit on the implementation branch.
- [x] Step B: atomic reservation primitive (implemented; tests added, execution pending).
- [x] Step C: live budget inputs (NVIDIA title-pool admission now uses the in-process DXGI budget/usage; tests added, execution pending).
- [x] Step D: renderer resource accounting (shared process-wide adapter usage; no duplicate per-resource ledger).
- [x] Step E: title pool policy (live budget plus adaptive NVIDIA renderer reserve; 65% is provisional).
- [x] Step F: opportunistic resource pressure (existing texture admission/eviction and mip policies already consume the same DXGI budget signal).
- [ ] Step G: validation and tuning.
- [x] Added a dedicated Windows CI workflow for `cargo test -p victory-gpu --lib`; both parallel and serial test runs failed.

### Implementation note — atomic reservation

The first runtime change uses a compare-exchange reservation on `LIVE_VRAM` before calling Vulkan. Failed Vulkan allocations roll the reservation back; pool destruction and deferred destruction release it through the same checked helper. The existing per-vendor capacity policy is unchanged. Unit tests cover boundaries, release/rollback arithmetic and concurrent callers. Their execution has not yet been confirmed.

### Implementation note — live budget input and renderer accounting

For NVIDIA, combined title-pool admission samples the host adapter's DXGI local-memory budget and process usage. DXVK exposes the Vulkan heap budget/usage through this DXGI query. The process usage already includes the allocations made by the host D3D12 renderer and the title pools on the same adapter.

The effective total title-pool ceiling is:

`min(existing title-pool ceiling, budget - max(renderer current use, configured total renderer reserve))`

where renderer current use is estimated as `process usage - LIVE_VRAM`. This avoids counting title pools twice and preserves a total reserve for all renderer resource classes, not only render targets. If the DXGI query is unavailable or reports no budget, the existing conservative ceiling remains the fallback. Other vendors retain their previous policy.

No duplicate per-resource global byte ledger is added: the process-wide driver accounting already covers committed host resources, targets, depth/UAV images, twins and buffers on the adapter. Existing class-specific counters remain useful for diagnostics and targeted eviction.

The calculation has unit tests for available headroom, renderer usage exceeding its reserve, budget shrink and underflow-safe clamping. The Windows test job has not yet completed successfully, so these tests are not validated.

### Implementation note — renderer accounting decision

Source audit confirmed that host D3D12 resources are allocated through the host device on the same adapter queried by DXGI. The query's process-wide `CurrentUsage` is therefore the right shared signal for committed host resources, render targets, depth/UAV images, twins and buffers. Manually summing `HOST_TEXTURES`, `MADE`, `ALIVE`, BVH and title-pool counters into that value would double-count overlapping categories. Those counters remain for category diagnostics and cache decisions only.

### Implementation note — adaptive NVIDIA reserve

The initial NVIDIA profile keeps at least 65% of the live process budget for renderer resources, or the existing 50%-of-reachable-VRAM reserve if that is larger. The remaining share is the title-pool ceiling, further reduced when the renderer already uses more than its reserve. This is a conservative starting point derived directionally from the README's 12 GB measurements; it is not claimed to be optimal. `VICTORY_UM_CARD_KEEP_MB` remains an explicit absolute override. Unit tests cover the 8/12 GB scaling, the baseline floor and override behavior. Their execution has not yet been confirmed.

### Implementation note — opportunistic pressure paths

The existing texture `room()` admission, `let_go_idle()` eviction planning, pool block reclamation and `over_cap()` mip reduction already use the host adapter's DXGI budget/usage. They remain class-specific pressure mechanisms under the same process-wide budget signal; the new title-pool governor does not duplicate their counters or replace their fence-safe lifetime rules.

### Validation follow-up — dedicated GPU test job

A dedicated Windows workflow was added at `.github/workflows/victory-gpu.yml`. It runs `cargo test -p victory-gpu --lib`, including Windows-gated tests in `um.rs` that were not covered by the existing HLE/shader test job.

The initial parallel run (commit `7ffa36a`) started 336 tests. Five failures were reported in descriptor-related tests, followed by a Windows `STATUS_ACCESS_VIOLATION` (`0xc0000005`) before a normal test summary. At that point, the captured output did not expose the individual assertion details.

### Validation follow-up — serial diagnostic rerun

The workflow was changed in commit `6a57768` to run:

`cargo test -p victory-gpu --lib -- --test-threads=1 --nocapture`

The serial rerun (run #4, commit `6a57768`) **also failed**. Serial execution rules out parallel test scheduling as the sole explanation. The captured output identifies these assertion failures:

- `descriptor::host::tests::a_structured_view_made_raw_passes_the_host_check` — `raw_window(4, 0, 100, 20).is_none()` assertion failed at `descriptor/host.rs:5778`.
- `descriptor::host::tests::raw_twins_show_the_views_bytes` — equality assertion failed at `descriptor/host.rs:5806`.
- `descriptor::host::tests::slots_held_for_lack_of_room_come_back_when_there_is_room` — equality assertion failed at `descriptor/host.rs:5998`.
- `descriptor::host::tests::views_off_their_elements_are_told` — `off_elements(8, 0, true, 4, true)` assertion failed at `descriptor/host.rs:5901`.

After these failures, the test process terminated with `STATUS_ACCESS_VIOLATION (0xc0000005)` while proceeding through the descriptor tests. The log excerpt does not establish the access-violation cause or prove that the new `um.rs` governor caused the descriptor assertions. The serial run did not produce a normal test summary; the full `victory-gpu` test suite therefore remains failed/unvalidated.

No tests were skipped or weakened, and no runtime source was changed as part of this diagnostic rerun. Next work must isolate the failing descriptor tests and the access violation, establish whether they reproduce on the base branch, and separately verify the new `um.rs` tests. Do not mark Step G complete until the full suite and the target RTX 3070 behavior have been validated.

### Static review status

The following points have been reviewed in source, but are not runtime-validated:
- `CurrentUsage - LIVE_VRAM` estimates the renderer's current share before applying the renderer reserve.
- The resulting total title-pool ceiling is bounded by the static reachable-BAR policy ceiling.
- New reservations use compare-exchange; Vulkan allocation failure rolls them back.
- Pool destruction and deferred destruction release the reservation when the final view is gone.
- A shrinking driver budget blocks further title-pool admissions but does not relocate or invalidate existing pools.


### Validation correction — CI toolchain mismatch

Run #8 (commit `373e70f`) added isolated descriptor tests and a `main` comparison. Both jobs failed on the same descriptor assertions. The comparison was not valid evidence against the feature branch: the workflow explicitly installed `dtolnay/rust-toolchain@stable`, overriding the repository's pinned `rust-toolchain.toml` (`channel = "1.98.1"`). Thus even the `main` baseline was not tested with the project's declared compiler.

Corrected in commit `a0c39f0`: removed both stable-toolchain overrides and made each job print `rustup show active-toolchain`, allowing the checked-out branch's `rust-toolchain.toml` to select the compiler. Run #9 completed with the pinned `1.98.1` toolchain. The isolated feature test and the full `main` baseline still failed, so the stable-toolchain override was a separate CI defect but not the cause of these assertions.


### Descriptor test follow-up — raw-view alignment

A source-level comparison of the failing assertions found that `RAW_ALIGN` was declared as 4 while the surrounding implementation comments and the tests consistently specify a 16-byte host raw-view alignment. This affected the raw-window admission check, raw-twin window rounding, and `off_elements` behavior. The same mismatch is present on `main`; it is not introduced by the VRAM-governor changes.

The feature branch now changes only that constant from 4 to 16 (commit `eed94da`). This is a targeted correction to the existing host-view contract, not a weakening or removal of tests. The dedicated Windows workflow is triggered by the branch push and will verify the four isolated descriptor tests before running the complete `victory-gpu` suite.

One reported failure, `slots_held_for_lack_of_room_come_back_when_there_is_room`, exercises the texture queue's hold/release ordering and is independent of raw-view alignment. It remains a separate unresolved failure until the next test run gives its exact assertion output. The access violation also remains unexplained. No claim is made that the GPU suite or the VRAM governor is now validated.


### Validation follow-up — held texture queue test semantics

Run #11 confirmed that both raw-view alignment tests pass after commit `eed94da`. The isolated queue test then failed with an exact mismatch: at frame 101, `due()` returned only the two unheld slots, while the assertion expected all four. This is consistent with the implementation: `hold()` sets the held entry's due frame to `u64::MAX`; only an explicit `room()` or `wake()` releases it. Advancing the frame alone cannot release it. The old test comment/assertion described a time-based release that the queue API does not implement, and its later call to `room(5)` also contradicted the earlier implied release at frame 101.

The feature branch test was corrected to assert that held slots remain held across frame advancement, that a rewritten held slot is released as the new write, and that `room()` restores the original order in a separate queue where neither held write was replaced. Runtime queue behavior was not changed. This is a test-semantics correction, not a claim that the full suite passes.

In the same run, the `main` baseline still reported `views_off_their_elements_are_told` with the old `RAW_ALIGN=4` declaration; this is expected to remain a main-only failure because the feature branch has corrected the constant to 16. The full feature suite was not reached because the isolated queue test stopped the job. The Windows access violation on the main baseline remains unresolved and is not attributed to the governor.


### Validation follow-up — run #13 and access-violation isolation

Run #13 (commit `010fb1b`) confirms all four isolated descriptor tests pass on the feature branch after the raw-alignment and queue-test corrections. The serial full-suite run then starts all 336 `victory-gpu` tests and passes through the descriptor host/noneutral tests and `descriptor::tests::views_at_new_addresses_add_no_entries`, but the test executable still exits with Windows `STATUS_ACCESS_VIOLATION (0xc0000005)` before producing a normal test summary. The output begins reporting `descriptor::tests::views_die_with_their_resource` at the end, making that test a candidate for isolation, not a proven crash site.

The same run's main-baseline job still fails the old raw-alignment and queue assertions and also exits with `0xc0000005`; therefore it cannot establish that the remaining access violation is unique to the feature branch. Its source revision is main commit `5fe75d2`, and the toolchain is pinned to Rust 1.98.1.

Commit `b032457` extends the feature-branch CI's isolated-test stage to run `descriptor::tests::views_at_new_addresses_add_no_entries` and `descriptor::tests::views_die_with_their_resource` separately before the full suite. This should distinguish a crash inside one of those tests from a failure caused by accumulated global descriptor/record state or test-process teardown. No runtime fix is made based only on the current log. The VRAM governor remains unvalidated until its focused tests and the complete suite pass; RTX 3070 hardware validation is still outstanding.


### Validation follow-up — run #15 isolated crash and guarded record invalidation

Run #15 (feature commit `b032457`) gives a more precise result than the previous full-suite logs:

- All six isolated tests before the crash were executed independently.
- The four host descriptor tests and `descriptor::tests::views_at_new_addresses_add_no_entries` passed.
- `descriptor::tests::views_die_with_their_resource` itself exits with `STATUS_ACCESS_VIOLATION (0xc0000005)` even when run alone. This is now the reproducible crash site.
- In the subsequent full suite, the queue and raw-element assertions also fail again despite passing in isolated processes. This indicates order/global-state dependence; the prior assumption that their corrections fully resolved the suite was premature.

Source inspection found that `descriptor::forget()` calls `records::forgotten()`, and the latter unconditionally called `canon()`. That can initialize the global GPU-backed canonical record heap during a resource-release path even if the record system was never initialized. The test only creates and invalidates a descriptor view; it should not need to initialize that subsystem.

Commit `51c197f` changes `records::forgotten()` to check the already-published `READY` pointer and return if the canonical record system has not been initialized. If initialized, it uses the process-lifetime `Canon` already published there. This is a targeted lifecycle guard, not yet a confirmed fix: the next Windows CI run must show the isolated test passing and then exercise the complete suite. No claim is made that the remaining order-dependent assertions are resolved.

### Validation follow-up — run #18 and earlier table initialization

Run #18 (commit `7908811`) confirms the previous `records::forgotten()` guard was insufficient: `descriptor::tests::views_die_with_their_resource` still exits with `STATUS_ACCESS_VIOLATION (0xc0000005)` when run alone. The four isolated host descriptor tests and `views_at_new_addresses_add_no_entries` pass.

A second initialization path was then identified. `descriptor::forget()` calls `records::entry_made(i, None)` before `records::forgotten()`. `entry_made()` calls `row()`, and `row()` previously called the lazy `table()` accessor. That accessor constructs the GPU-backed record table on first use. Thus the crash can occur during the test's initial `create_srv()`, before the guarded `forgotten()` callback is reached.

Commit `ec97717` moves the table `OnceLock` to module scope and adds `table_if_initialized()`. Descriptor row updates now use only an already-initialized table; canonical record-system setup remains the only path that initializes it. This preserves updates after initialization while preventing early descriptor events from allocating GPU resources. The change is source-reviewed but not yet CI-confirmed. The next run must first verify the isolated resource-release test, then the full serial suite and the focused governor tests.


### Run #19 — the remaining isolated crash is a test-fixture bug, not the table guard

Run #19 (commit `ec97717`) shows:
- The four isolated `descriptor::host` tests pass.
- `descriptor::tests::views_at_new_addresses_add_no_entries` passes.
- `descriptor::tests::views_die_with_their_resource` still terminates with `STATUS_ACCESS_VIOLATION (0xc0000005)` in isolation, before the full feature suite can run.
- The serial `main` baseline also reaches `views_die_with_their_resource` and terminates with the same access violation. This is not unique to the feature branch.

The previous investigation stopped one call too late. The test sets `resource = 0x7777_0000usize as This` and passes it to `create_srv()`. On Windows, `record()` calls `records::describe()`; `describe()` calls `kind()`; for a non-null shader resource, `kind()` calls `resource::buffer_bytes()`. That function calls `resource(this)`, which directly dereferences `this` as `*const Resource`. The test's fabricated address is not a valid `Resource` object, so the test invokes undefined behavior and predictably can access-violate before `forget()` is reached.

Consequences:
- The `forgotten()` guard and `table_if_initialized()` change were not validated by this test; neither is proven to fix this crash.
- Do not add more runtime guards to accommodate this invalid test pointer.
- Repair the test fixture first: provide a valid in-memory `Resource` object with the correct layout/lifetime (including the Windows `Hosted` field), or restructure the test to exercise resource-index invalidation without passing an invented COM/resource pointer through `create_srv()`. Keep the test's actual contract: stale generation after resource release and a distinct generation when a slot is reused.
- Then run the test alone on both feature and main. Only after it is valid should its result be used to judge the runtime change.

The other full-suite failures remain a separate issue. The feature run's four isolated descriptor tests pass but the full suite reintroduces the queue and raw-element assertions; the main baseline also fails those corresponding assertions. They must be investigated independently for shared global state/order and the RAW_ALIGN branch delta. No claim is made that the suite is green.

Run #19: https://github.com/lukibubi123-create/xmem-Nvidia/actions/runs/47447788711


### Follow-up — why the descriptor test uses `0x7777_0000`

The test's comment and assertions establish the intended use of this value: it is a synthetic resource identity, not a real COM object. The test deliberately reuses the same address across a simulated release so it can verify two invariants:

1. `forget(resource)` invalidates the descriptor record associated with that resource address.
2. Recreating a view with the same resource address produces a different descriptor generation, so a stale record cannot be mistaken for the new one.

This test is present in the original `lobomfz/VIctory-xmem` initial commit (`3d997853`, 2026-11-28), as is the current `records::kind()` classification path. It was therefore not introduced by the NVIDIA fork or by this VRAM-governor branch. The repository history does not expose an earlier revision that explains the author's choice beyond the test's own comment and behavior.

The Windows-only descriptor recording path makes the mismatch explicit: `create_srv()` calls `record()`; on Windows, `record()` calls `records::describe()`; `describe()` calls `kind()`; and `kind()` calls `resource::buffer_bytes()` for a non-null `View::Shader`. `buffer_bytes()` treats that value as a real `Resource` pointer and dereferences it. The fake identity is therefore valid for the descriptor-index/generation unit being tested, but invalid for the full Windows `create_srv()` path now exercised by CI.

This also explains the platform discrepancy: outside Windows, the `records::describe()` call in `record()` is compiled out, so the synthetic pointer is only stored as an integer identity and is not dereferenced. The Windows test path exposes the mismatch.

The correct repair should preserve the original unit-test purpose rather than simply replace the sentinel with an arbitrary allocated object. Preferred options, in order:
- Separate the generation/invalidation test from the Windows host-record classification path, using the narrowest internal helper that tests the resource-key and generation behavior without dereferencing a COM pointer.
- If the full `create_srv()` path itself must be covered, use a genuinely valid test `Resource` with its complete Windows layout and lifetime; do not fabricate a `This` pointer.

No runtime behavior was changed in this investigation. The two record-table initialization guards remain unvalidated by this test until the fixture/path is corrected and the focused Windows test passes.


### Follow-up — Xbox address-space hypothesis checked against the actual API types

The possibility that `0x7777_0000` is an Xbox-specific guest virtual address was checked against the descriptor/resource interfaces, not inferred from the numeric value alone.

Source findings on this branch:

- `object::This` is explicitly `*const Object`, the project's COM-compatible host object pointer type.
- `descriptor::create_srv()` accepts its resource argument as `This` and stores that pointer value in `View::Shader`. It is not declared as a guest GPU virtual address or a generic title-memory address.
- Real resources are created as `Box<Resource>` in `resource::hand_out_resource()`, whose embedded `Object` is initialized with the resource vtable, then handed to the title through `object::hand_out(..., out)`. The title therefore receives a host-side COM-compatible resource object pointer for this API argument.
- Separately, descriptor heaps and placed-memory views can refer to title-owned memory addresses. The source models those as integer addresses (for example the address fields in `Placement` and `View::Placed`), not as `This` resource-object pointers. This is the important distinction between guest/title memory and the resource parameter to `create_srv()`.
- On Windows, `records::kind()` calls `resource::buffer_bytes()` for a non-null shader-resource pointer; `buffer_bytes()` casts it to `Resource*` and dereferences it. That matches the declared `This` contract and explains why the fabricated test value faults.

Conclusion: the source gives no support for interpreting this particular `create_srv(resource: This)` argument as an Xbox guest address. The exact value `0x7777_0000` may coincidentally lie in some Xbox title's virtual address range, but even if it did, that would not make it a valid argument of this host COM interface. No evidence found so far identifies the value as a reserved Xbox range or as a real title resource address. The test is using it as an opaque identity to exercise invalidation/reuse; its Windows fixture violates the API's host-object contract.

This does **not** establish that the wider emulator never translates or handles Xbox guest addresses. It establishes the narrower point needed here: the resource parameter passed to this implementation's `create_srv()` is a host `Resource` object pointer. Keep the fixture fix at the test boundary; do not reinterpret real title addresses or change runtime address handling on the basis of this sentinel.
