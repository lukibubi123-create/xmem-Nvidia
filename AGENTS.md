# Agent guide — VIctory xmem (NVIDIA)

This file is the durable handoff and working guide for future agent sessions. Read it before investigating or changing the repository. Keep it current whenever the project state, measurements, decisions, or next steps materially change.

## Repository and scope

- Repository: `lukibubi123-create/xmem-Nvidia`
- Default branch: `main`
- Current focus: Group 1.1 — Vulkan command submission / barrier overhead on the NVIDIA path.
- Primary implementation area: `nvidia/um-layer/`
- NVIDIA-specific project notes and measurements: `nvidia/README.md`

## Working rules

1. **Verify before asserting.** Inspect the current branch and source before describing implementation details. Distinguish measured facts, source observations, hypotheses, and proposed experiments.
2. **Preserve behavior during diagnosis.** For Group 1.1, begin with instrumentation only. Do not change synchronization, queue behavior, command ordering, rendering, or memory-management semantics as part of the initial measurement work.
3. **No unrequested writes.** Do not commit, push, merge, or modify project files unless the user explicitly asks. The user has explicitly requested this handoff file; that permission does not authorize unrelated code changes.
4. **Small, reviewable changes.** Explain the purpose and expected overhead of instrumentation. Keep it configurable and disabled by default where practical.
5. **Validate honestly.** Report exactly which builds/tests were run and their outcomes. Never claim a build, test, benchmark, or repository change succeeded unless the tool output confirms it.
6. **Keep this file current.** Update the status, decisions, measurements, and next actions after meaningful progress. Do not overwrite useful history; move completed work into the log below.
7. **Use project documentation as project-specific source.** Check `nvidia/README.md` and relevant source before relying on this summary; documentation may have changed.

## Baseline context (from `nvidia/README.md`)

The README's street-route observations describe:

- Approximately **13,600 small GPU commands** and **1,500 barriers** per frame.
- Approximately **740 passes** and **35–40 ms/frame** of GPU work in the described indoor/open-world measurement.
- The card was reported at about **99% busy**, roughly **115 W of 200 W**, and about **6% memory bandwidth** in the street-route observation.
- A separate residency measurement reports about **2.2 GB/s PCIe reads** and concludes that title-memory placement is not what holds the frame in that test; command/barrier overhead, wave emulation, and ray tracing are identified as likely contributors.
- Ray tracing is reported at about **13 ms/frame** in that observation.

These figures are contextual measurements, not guaranteed current results. Preserve the route, scene, driver, build, and settings when comparing runs. Do not conflate the separate indoor pass-stamp measurement with the street-route residency measurement.

## Group 1.1 — current plan

**Status: instrumentation implemented; build/runtime validation and measurements pending.**

First inspect the actual NVIDIA Vulkan layer implementation and identify how it wraps device/queue function pointers. Then design a low-impact, instrumentation-only change to measure:

- Application-facing `vkQueueSubmit` and `vkQueueSubmit2` call counts.
- Actual downstream/driver submit calls separately, so layer-generated submissions are not mistaken for application submissions.
- Command-buffer counts per submit.
- Wait and signal semaphore counts per submit.
- CPU wall-clock duration spent in the submit wrapper, with aggregate count/total/max and preferably a histogram or buckets if the implementation can do so cheaply.
- Any layer-internal submissions and their reason, counted separately where identifiable.

Prefer periodic aggregate reporting over per-submit logging. Make logging configurable and disabled by default. If a trustworthy frame boundary already exists in the layer, consider per-frame aggregation; otherwise report interval totals/rates and explicitly state that they are not frame-aligned.

### Measurement cautions

- A wrapper's elapsed CPU time is not GPU execution time and does not by itself measure time the GPU spends waiting.
- Count application submissions separately from layer-internal submissions.
- Avoid adding a queue/device idle, fences, timestamp queries, or other synchronization solely for diagnostics.
- Avoid hot-path allocation, formatting, or per-call I/O.
- Account for thread safety: queue submits may originate from multiple threads.
- Check whether both legacy and submit2 entry points are exposed through the layer's dispatch tables and whether aliases/extensions need handling.
- Keep counters' scope clear (per device, per queue, or process-wide); do not aggregate incompatible scopes silently.

## Next actions

1. Inspect `nvidia/um-layer/` and locate the device/queue dispatch setup and wrappers for `vkQueueSubmit` / `vkQueueSubmit2`.
2. Trace how the layer forwards calls to the next layer/driver and identify any submissions generated internally by the layer.
3. Check existing logging, environment-variable conventions, synchronization primitives, and teardown/reporting paths.
4. Propose the smallest instrumentation design before editing code.
5. Build the instrumented layer, run the existing layer test, and benchmark the same reproducible route/settings.
6. Compare baseline and instrumented runs to quantify instrumentation overhead before trusting the measurements.

## Decision log

- Initial scope is measurement-only; no synchronization or rendering optimizations yet.
- Application submissions and layer-generated submissions must be reported separately.
- No frame attribution should be claimed unless a reliable frame boundary is found and verified.

## Progress log

### 2026-12-03 — handoff initialized

- Confirmed the repository is `lukibubi123-create/xmem-Nvidia`, default branch `main`.
- Read the root `README.md` and `nvidia/README.md`.
- Confirmed `nvidia/um-layer/` is the NVIDIA Vulkan-layer implementation area.
- Group 1.1 source inspection, instrumentation, build, tests, and measurements are still pending.

### 2026-12-03 — post-merge Group 1.1 source inspection

- Re-read the current `main` versions of `nvidia/README.md`, `nvidia/um-layer/um_layer.c`, and this handoff file after the user's merge.
- The layer already intercepts both `vkQueueSubmit` and `vkQueueSubmit2` (including the `vkQueueSubmit2KHR` alias) through its device-proc-address dispatch.
- The existing submit wrappers are synchronization plumbing for the layer's sparse-memory binds, not Group 1.1 performance instrumentation. They do not currently expose the planned application-vs-downstream submit counts, command-buffer/wait/signal counts, or CPU submit-duration aggregates.
- Important distinction in current implementation:
  - With a layer-owned bind queue active, `layer_QueueSubmit2` flushes pending binds and appends the layer's timeline semaphore wait to the first submit info (when needed) and its completion signal to the last submit info, then makes one downstream `QueueSubmit2` call.
  - With a layer-owned bind queue active, legacy `layer_QueueSubmit` may make a separate downstream wait-only submit before the application's submit (when pending binds exist), forwards the application's submit, and makes a separate signal-only submit afterwards. Thus the legacy path can create up to two extra downstream submit calls per intercepted application call. This is a key reason Group 1.1 must distinguish app calls from driver-facing calls.
  - The layer also sends sparse bind operations via `QueueBindSparse` on its own queue; these are not `vkQueueSubmit` calls and should be counted separately if relevant.
- Existing layer telemetry already counts submissions that encountered unfinished binds and reports bind/flush-related timing, but it does not measure CPU time spent inside the submit wrappers or the detailed submit payload requested for Group 1.1.
- Existing optional features/settings in `nvidia/README.md` are mostly unrelated to command-submit overhead. `VICTORY_UM_PIPEBIN=<dir>` enables the optional pipeline-binary path only when set and supported; `VICTORY_UM_PIPEDUMP`/`PIPECHECK` are diagnostics. `VICTORY_UM_LOG` controls existing layer reporting (default level 1 in source). Shader/pipeline translation switches such as `VICTORY_HALVES_SYNC` and `VICTORY_WAVE_FORM` are separate from queue submission.
- The README reports the layer's test coverage on driver 620.73.04 (RTX 4070) with zero failures; this is a layer test statement, not proof of full game-performance validation on every 620 GPU/driver combination.
- Conclusion: the merge has not made Group 1.1 redundant. The key submit wrappers already exist, and their different legacy-vs-submit2 forwarding behavior gives us a concrete, minimal instrumentation target. No source code was changed as part of this inspection; only this handoff log is updated.
- Next: inspect the full logging/counter lifecycle and locking/reporting paths, then propose a measurement-only patch. Preserve the existing submit and bind synchronization behavior exactly.

### 2026-12-03 — Group 1.1 counter/locking audit and instrumentation design

- Audited `um.counts[64]`, `stats()`, `flush()`, `send_binds_after()`, `count_wait()`, and both submit wrappers in `nvidia/um-layer/um_layer.c`.
- Existing `C_SUBMITS` is incremented by `count_wait()` only on the layer-owned-bind-queue path, so it is not a complete count of application submit API calls. It must not be presented as a global/application submit count.
- Existing UM counters are updated in UM/bind paths and reported by `stats()` on the existing periodic cadence. They are coupled to `um.lock` and memory/bind reporting. Do not put new hot-path submit metrics in `um.counts[]` or make submit wrappers acquire `um.lock` solely for telemetry.
- `stats()` reports cumulative memory/bind counters roughly every 10 seconds and resets only selected interval counters (bind-late/behind metrics); most other counters are lifetime totals. The new submit report should have its own clearly defined interval semantics and should not change existing reporting.
- Proposed opt-in: `VICTORY_UM_SUBMIT_LOG=1`, default off. Cache the setting once, consistent with existing environment-setting helpers. When disabled, the submit wrappers should take the existing code path without timestamp reads, payload traversal, allocations, or additional locks.
- When enabled, collect per-device atomic counters (or an equivalent low-contention design) separately from `um.counts[]`:
  - Application API calls, split legacy/submit2; number of VkSubmitInfo batches; command buffers; wait and signal semaphores.
  - Downstream driver-facing calls, split legacy/submit2, including every extra wait/signal submit generated by the legacy wrapper.
  - Sparse `QueueBindSparse` calls/ranges separately; do not mislabel these as queue submits.
  - Wrapper wall time (entry to return), and downstream-call wall time accumulated separately; interval count, total, max, and optionally histogram buckets for useful tail latency.
  - Track errors/return codes separately if useful; do not alter VkResult handling.
- Count payloads from the application structures before the layer mutates/copies them. For legacy `VkSubmitInfo`, sum `commandBufferCount`, `waitSemaphoreCount`, `signalSemaphoreCount`; for `VkSubmitInfo2`, sum `commandBufferInfoCount`, `waitSemaphoreInfoCount`, `signalSemaphoreInfoCount`. These counts are per batch, while `submitCount` is the number of batches in one API call (Khronos ref pages document these structures and the API's batch semantics).
- Instrument all paths, including the early direct-forward path when `!d->bind_queue`, and the fallback when `queue_of()` fails. For legacy submit, count each actual downstream invocation independently: optional wait-only submit, forwarded application submit, optional signal-only submit. For submit2, count its one downstream invocation. Keep app-call counts distinct from downstream-call counts.
- Suggested implementation structure: tiny helper(s) for atomic metric updates and timed downstream dispatch; preserve the existing wrapper control flow and VkResult return paths. Do not add a global mutex. Avoid dynamic allocation and log I/O in the hot path. The opt-in report can exchange/reset interval atomics on a coarse cadence (e.g. 10 s) and print from a safe reporting point; ensure only one reporter wins via an atomic timestamp/flag. If reporting from submit thread, include the report overhead in the opt-in caveat.
- Be careful about concurrency and object lifetime: metrics should be owned by Device and only accessed while the device is live; do not introduce new queue/device waits. A per-device atomic interval is preferable to the existing global UM lock.
- No source code was modified in this audit. No build or runtime test has been performed. Next action after approval: implement the instrumentation-only patch, inspect the diff, build/test on the user's driver-620 setup, then compare opt-in-off baseline against opt-in-on diagnostics.


### 2026-12-03 — Group 1.1 opt-in instrumentation implemented

- User explicitly approved implementation of the measurement-only Group 1.1 patch.
- Added opt-in `VICTORY_UM_SUBMIT_LOG=1` to `nvidia/um-layer/um_layer.c`; it is cached once and defaults off. With it off, submit wrappers do not read timestamps, walk submit payloads, update metrics, or emit telemetry.
- Added per-device atomic telemetry, separate from `um.counts[]` and `um.lock`. The counters cover application legacy/submit2 calls, batches, command buffers, wait/signal semaphores, actual downstream legacy/submit2 calls, internal sparse-bind calls and bind entries, plus cumulative wrapper/downstream CPU time and maxima.
- Instrumented all submit forwarding paths: no-bind-queue direct forwarding, queue lookup fallback, submit2 forwarding, and each actual legacy downstream call (including layer-generated wait-only and signal-only submissions). Application payload counts are collected before the layer modifies/copies submit structures.
- Instrumented the layer's three internal `QueueBindSparse` call sites separately from queue submits. Sparse bind-entry totals are the sum of buffer, image-opaque, and image bind counts in each `VkBindSparseInfo`.
- Reports cumulative per-device totals approximately every 10 seconds when enabled. The report is intentionally not frame-aligned; opt-in instrumentation adds timestamp, atomic-counter, payload-walk, and occasional stderr-report overhead. No queue synchronization, semaphore, submit ordering, or memory-management behavior was intentionally changed.
- Documented the setting in `nvidia/README.md`.
- Commits:
  - `344e140f0a49cfcbe0d74eb608137a022666198a` — initial telemetry implementation.
  - `185056455311fc8d3590ca8f39ff9a30bbbe0d50` — atomic initialization and per-device report scheduling.
  - `48a3a8a69cef1b2455cef3e047fb6fff40c06429` — forward declaration for sparse helper.
  - `d5410358deeae33bef270ea8ade92c8d02e11d1c` — README setting documentation.
- No build or runtime test has yet been run. The next step is compile validation and the existing layer test, followed by a driver-620 run with telemetry off/on to quantify diagnostic overhead. Treat the current patch as implemented but not yet build-verified.


### 2026-12-03 — GitHub Actions compile workflow added

- User confirmed their local environment is PikaOS (Debian Sid) and is currently away from the machine; agreed to use GitHub Actions for interim compile validation.
- Added `.github/workflows/nvidia-layer.yml` (commit `21174bd8949efdbd9b191c409aedd7dc8602f37e`).
- Workflow runs on Ubuntu 24.04 for changes under `nvidia/um-layer/`, the NVIDIA README, or the workflow itself; it can also be started manually.
- It fetches the exact Vulkan-Headers submodule from the vkd3d-proton revision pinned in `setup.sh`, generates the GLSL header, and compiles the layer shared library, vkprobe helper, and test_layer executable.
- This is compile/link validation only. The runner does not have the NVIDIA GPU/620 driver needed to execute the layer test.
- First workflow run has not yet been observed; the commit-scoped Actions lookup returned no runs at the time of this note. Do not mark Group 1.1 build-verified until a successful Actions run is confirmed.
- Next: confirm the workflow is recognized and runs; fix any CI/build failures, then use the user's PikaOS + driver 620 environment for runtime validation when available.


### 2026-12-03 — experimental GTK desktop front-end started

- User approved implementation of a small Debian-packaged GUI with English as the default and German localization. The German label for “Warm pipelines” is intentionally “Pipelines verlegen”.
- Created feature branch `feature/gtk-desktop-app`; do not merge to `main` without review and a successful package build.
- Added a Python GTK4/libadwaita front-end in `gui/victory-xmem`. It calls the existing `run.sh` modes (`play`, `shaders`, `warm`, `doctor`), `setup.sh`, and `PROFILE=diag ./build.sh`; it does not reimplement runtime behavior.
- UI includes project/game/Proton folder selection, settings for `GAME`, `PROTON`, `VICTORY_UM_LOG`, and `VICTORY_UM_SUBMIT_LOG`, live task output, and process-group cancellation.
- Project path and UI language are stored under `~/.config/victory-xmem/preferences.ini`; project runtime options remain in `run.conf`.
- Setup displays an explicit Microsoft SDK/MSVC license confirmation before setting `ACCEPT_MS_LICENSE=1`; no automatic license acceptance.
- Added German and English gettext catalogs, desktop entry/icon/AppStream metadata, Debian package staging script, package README, and a GitHub Actions package workflow.
- Package license follows the repository's GPL-3.0-only license.
- CI validation: GitHub Actions run 47136091962 successfully built the `.deb`, inspected it, installed it on Ubuntu 24.04, and kept the GTK app open in an Xvfb/D-Bus smoke test for the expected timeout. The final package includes the one-click verbose debug-play action. Artifact `victory-xmem-gui-deb` (artifact ID 15740131776) was uploaded. This verifies package creation and basic GUI startup on Ubuntu 24.04, not the game scripts or PikaOS runtime.
- Package CI is green on commit `58373b342536d9f56247b75b59ab0b90b205127c`; the later handoff-only update does not alter application/package files.
- Draft PR #5 is open: https://github.com/lukibubi123-create/xmem-Nvidia/pull/5. Next: test launch, language selection, config preservation, script execution and cancellation on PikaOS. The CI package build does not verify game/runtime behavior.
