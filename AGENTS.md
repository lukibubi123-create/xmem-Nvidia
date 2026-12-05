# Agent guide — VIctory xmem (NVIDIA)

This is the durable handoff for future agent sessions. Read it before investigating or changing the repository. Keep it current after meaningful implementation, validation, configuration, or runtime-test changes.

## Repository and working rules

- Repository: `lukibubi123-create/xmem-Nvidia`
- Default branch: `main`
- Project: VIctory xmem NVIDIA path, Rust HLE/GPU code, Vulkan unified-memory layer, and project runtime/scripts. The GTK desktop application lives in the separate `lukibubi123-create/xmem-launcher` repository.
- User's target environment: PikaOS (Debian Sid), NVIDIA driver 620; user travels, so do not assume the target machine is currently available.
- User does not want driver downgrades.
- Respond in German. Be concise and technically transparent.
- Verify current source before making claims. Distinguish source-level reasoning, CI compile/test evidence, and actual runtime validation.
- Do not commit, push, merge, or modify files without explicit user authorization. Make small, reviewable changes when authorized.
- User values avoiding unnecessary GitHub Actions runs/credits. Review changes carefully before triggering another run.
- Keep this file current; move completed work into the progress log rather than leaving stale "pending" statements in active sections.

## Upstream integration priority

- Keeping this NVIDIA fork close to its actual upstream, `CrumbleCode/VIctory-xmem-Nvidia`, is the highest-priority recurring maintenance task. When upstream advances, review and integrate those changes before starting unrelated feature work or extended local debugging, unless the user explicitly reprioritizes.
- Do not confuse this repository with AMD-specific forks or branches. Confirm the configured upstream repository and the source commit/PR before every integration.
- Integrate upstream on a dedicated branch and through a reviewable PR; never overwrite local NVIDIA-specific work or merge directly into `main` as an unreviewed shortcut.
- Review the complete upstream delta from the common ancestor, including prerequisite commits and dependent changes. Do not cherry-pick only the newest commit when it depends on earlier upstream implementation.
- Resolve conflicts deliberately in favor of preserving this fork's NVIDIA path and local fixes while incorporating compatible upstream behavior. Record any intentionally deferred upstream changes and why.
- Run focused formatting, build, unit-test, and CI checks for affected components before proposing the integration. Distinguish CI/build evidence from actual gameplay/runtime validation.
- Keep `run.conf`, user data, and machine-specific settings untouched during upstream syncs. Update this guide's progress log after each meaningful integration.


## Current configuration and launch path

- Local project settings live in root `run.conf`. `run.sh` loads it and exports its variables; command-line `VAR=value` arguments override the file.
- Current tracked `run.conf` settings:
  ```bash
  VICTORY_UM_SUBMIT_LOG=1
  VICTORY_NO_NEUTRAL=0
  VKD3D_CONFIG=small_vram_rebar
  ```
- `VICTORY_UM_SUBMIT_LOG=1`: opt-in Vulkan unified-memory queue telemetry.
- `VICTORY_NO_NEUTRAL=0`: keeps experimental tiny texture stand-ins disabled by default.
- `VKD3D_CONFIG=small_vram_rebar`: explicitly enables VKD3D-Proton's small-VRAM ReBAR path. This is required for the intended unified-memory mapping on GPUs with 8 GiB or less VRAM when ReBAR is enabled in firmware. The user has ReBAR enabled in BIOS and currently selects current Proton Experimental in the GUI.
- Source-level launch-path review: `run.conf` is sourced with automatic export enabled, and the launcher starts Proton/Wine through child processes, so `VKD3D_CONFIG` is inherited by Proton and VKD3D-Proton. This verifies environment propagation by the shell process chain, not that the installed Proton Experimental build recognizes the option or that the game actually uses the desired mapping.
- Next runtime check on the user's machine: inspect VKD3D-Proton logs to confirm `small_vram_rebar` is recognized and the ReBAR path is active. Then compare transfer activity/frame times. Do not call runtime behavior verified until this is observed.

## Launcher separation and project package

- The GTK4/libadwaita desktop application is **not part of this repository anymore**. It lives in the separate repository `lukibubi123-create/xmem-launcher`; do not add GUI code, desktop metadata, icons, translations, or GTK dependencies back here unless the user explicitly changes that architecture.
- The extraction was merged by PR #17, “Separate desktop GUI into XMem Launcher”, on 2026-12-04. Merge commit: `ca918df02d28366b9f08b133b270668199e7083e`.
- This repository now builds the project/runtime Debian package `victory-xmem-project` (source package and binary package name), not a GUI package. Its project tree is installed at `/usr/share/victory-xmem/project`; the standalone launcher currently expects that location.
- The launcher is a separate front-end and must invoke the documented project scripts/actions. Keep runtime implementation, scripts, and project configuration here; do not duplicate them in the launcher repository. Do not invent or silently rename commands.
- The extracted launcher currently provides game launch, shader preparation, pipeline warming, diagnostics, setup/repair, diagnostics-profile build, project/game-dump/Proton selection, NVIDIA logging and queue-telemetry settings, language preferences, streamed output, and cancellation. Treat the launcher repository's README and `AGENTS.md` as authoritative for its UI scope.
- The launcher creates a writable project workspace under `~/.local/share/victory-xmem/project` from the packaged source while preserving runtime/user data. Do not change this data layout or overwrite user data casually.
- The project package contains source/runtime files only; it does not bundle game dumps, Steam/Proton, NVIDIA drivers, or third-party toolchains. Package build/inspection belongs to the project-package workflow; it is not a GTK startup test.
- The launcher/project API, compatibility negotiation, and automatic project installation/update management are not yet a settled contract. Agree on the interface and lifecycle before changing either repository to implement them.

## Rust input recording/replay and test status
- Upstream input recording/replay is merged (upstream commit `477a3090f8cdb40cf438ae70bc22b6468daa5caf`, brought into this repo by PR #8 merge commit `8ea0691e76f0f0948abf4b9325ad6c79f5b66927`).
- Recording is opt-in via `VICTORY_INPUT_RECORD=<file>`; replay is opt-in via `VICTORY_INPUT_REPLAY=<file>`. Both are unset in `run.conf`; normal play therefore has tape mode Off by default. If both are set, replay takes precedence.
- Local optimization commit `d2ed5b0e58d9dc2656b7a163adf99b941d9b23c5` adds an `AtomicBool` Off fast path in `crates/victory-hle/src/modules/gameinput.rs`: after initial mode resolution, Off-mode tape calls avoid locking the global mode mutex. Record/replay continue using the existing mutex and file I/O.
- Windows unit-test fix commit `9525ca1e7c3c5b3b4468b77865919ff47b5890f9`: `gameinput/mouse.rs::native_input()` returns false under `cfg(test)`, ensuring fake-host tests do not enter the real Win32 input path. Non-test runtime behavior and `VICTORY_NATIVE_INPUT` handling are unchanged.
- Rust test workflow: `.github/workflows/rust-tests.yml`, runs on `windows-latest` and executes `cargo test --locked -p victory-hle`. Default parallel test execution is retained.
- Earlier Windows run had 148 passing and 3 failing gameinput tests. Review found the tests were entering the native Win32 input path instead of using fake sources. After the `cfg(test)` fix, the user confirmed the latest workflow run completed successfully. Treat this as a successful `victory-hle` Windows CI test run.
- Linux was initially tried and failed to compile because `victory-loader` uses Windows-only APIs/dependencies in this test build. The workflow was moved to Windows rather than making unrelated source cfg changes.
- Remaining validation: test ordinary input on the user's machine, then exercise recording and replay explicitly. Confirm normal play with both tape variables unset has no tape-mutex hot-path overhead. CI does not establish runtime input correctness on the target machine.

## Group 1.1 — Vulkan queue telemetry

- Scope: measure NVIDIA Vulkan-layer queue-submit and sparse-bind overhead without changing synchronization or memory behavior.
- Implementation is in `nvidia/um-layer/um_layer.c`; setting documented in `nvidia/README.md`.
- `VICTORY_UM_SUBMIT_LOG=1` is opt-in and defaults off in source. It tracks per-device atomic metrics separately from `um.counts[]`/`um.lock`: application legacy/submit2 calls, batches, command buffers, wait/signal semaphores, downstream calls (including layer-generated legacy wait-only/signal-only calls), sparse bind calls/ranges, and wrapper/downstream CPU time totals/maxima.
- Reports cumulative per-device totals roughly every 10 seconds; not frame-aligned. When disabled, intended path avoids timestamp reads, payload traversal, metric updates, and telemetry output.
- Build workflow `.github/workflows/nvidia-layer.yml` pins the vkd3d-proton revision used to obtain Vulkan-Headers and compiles/links the layer, `vkprobe`, and `test_layer`.
- Confirmed successful GitHub Actions compile/link run: `47113287855`. This is hosted Ubuntu compile/link evidence only, not NVIDIA driver runtime validation.
- A legacy `vkQueueSubmit` readback test was added to `nvidia/um-layer/test_layer.c` in commits `6983c633f94037695e69152ce53bece48174260f` and follow-up `0aef6143c0da090582c2049043f3ead94d2bfec0` (the latter adds the required `stdbool.h`). The manual target-machine build/run was provided, but no successful local execution has been reported.
- Remaining: run `test_layer` on PikaOS with driver 620; compare telemetry off/on and benchmark the same reproducible route. Do not equate compile/link CI with runtime or performance validation.

## Merged GPU/runtime changes worth knowing

- PR #4 “keeping up with branch” was reviewed and merged. It includes the BC7 dictionary index correction, IEEE half-float conversion/rounding fixes, anisotropic point-mip sampler capability handling, and shadow card-memory reservation/release accounting. Review note: anisotropic capability is cached in a process-global `OnceLock<bool>` even though queried from a device; this could matter in a multi-device process with different capabilities, but was not established as a blocker.
- Upstream tiny-texture stand-ins (`VICTORY_NO_NEUTRAL=1`) are experimental and disabled by default in `run.conf`. They copy small texture stand-ins asynchronously; upstream follow-up adds retries and refresh behavior. Do not enable by default without user approval and target-game testing.
- The user has current Proton Experimental selected. The GUI selector's automatic discovery is not guaranteed to match Steam's per-game compatibility selection; the user's explicit GUI selection is the intended source for this project run.

## Backup repository

- Private backup repository: `lukibubi123-create/xmem-Backup`.
- Snapshot sync is configured to exclude `.github/workflows/***` so the backup workflow does not attempt to push source GitHub Actions workflows without the required `workflows` permission.
- The backup's own `.github/workflows/snapshot.yml` is retained. The first successful source snapshot commit is `4a018d17c7872ae052c294c1bfab8100dc0c9cb6`.
- Source build/test workflows are intentionally not mirrored into the backup snapshot.

## Current next actions

1. Verify `small_vram_rebar` in the user's Proton Experimental / NVIDIA 620 environment from VKD3D-Proton logs; confirm the option is recognized and the ReBAR path is active.
2. Run the existing `test_layer` against the target NVIDIA driver; distinguish this from hosted compile/link CI.
3. Only after those focused checks, exercise gameplay and compare transfer/frametime behavior with the ReBAR path active. Avoid repeated long game starts for shader compiler iterations.
4. Test ordinary input, then input recording/replay. Keep both tape variables unset for normal play.
5. Benchmark Group 1.1 with telemetry disabled and enabled on the same reproducible route; account for the opt-in instrumentation overhead.

## Progress log

### 2026-12-03 — Rust input test workflow corrected
- The Windows workflow initially exposed three failing gameinput tests (148 passed). Inspection traced the failures to unit tests entering the native Win32 input path instead of using fake host sources.
- Added a `cfg(test)` branch returning false from `native_input()`; retained runtime behavior outside tests.
- Restored default parallel test execution after the targeted fix.
- User confirmed the subsequent Windows Rust test workflow completed successfully.

### 2026-12-03 — ReBAR configuration added
- Added `VKD3D_CONFIG=small_vram_rebar` to root `run.conf`.
- The user's BIOS ReBAR setting is enabled; current GUI Proton selection is Proton Experimental.
- Shell environment inheritance from `run.conf` through the launcher to Proton was source-reviewed. Runtime option recognition and actual ReBAR mapping still require log verification on the user's machine.

### 2026-12-03 — handoff refresh
- Reconciled the earlier handoff with the merged GUI/package work, Proton selector, PR #4 GPU changes, upstream input tape merge, local Off fast path, Windows Rust CI result, and current run.conf.
- Corrected old statements that incorrectly left the GUI on a feature branch and described Group 1.1 CI as unverified.


## PR #9 integration and safety follow-up — 2026-12-04

- Upstream PR #9, "Keeping up 4.12.", is integrated on dedicated branch pr9-safety-vram-tuning, based on GitHub's test merge commit of PR #9 into current main (0ce4dbfd7e40386fcdf2ca013d2a0188bb8fce52). This preserves local main-only changes while carrying upstream shader/GPU work.
- PR #10: https://github.com/lukibubi123-create/xmem-Nvidia/pull/10. Merged into `main` on 2026-12-04; merge commit `a9e66bbb4ef7def8762ef26ce133cdfc9b14a73a`. The PR was marked Ready for review before it was merged.
- Texture upload safety: GpuWritten::leaves_title_levels() keeps title-memory uploads eligible when a complete copy is only recorded, not submitted. submitted_whole_from() verifies relevant levels were actually submitted before allowing a full recorded mask to suppress an upload. Regression test: an_unsubmitted_whole_copy_does_not_hide_the_title_upload.
- Fence safety: queue::Written::write() routes overlapping live fence-value writes through fence::write(). The latter updates AtomicU64 under the fence waiters lock, handles 8-byte and low/high 4-byte writes, and signals reached waiters. Other mapped title-memory writes remain unchanged. Regression test: a_write_at_the_fence_address_sets_waiting_events.
- VRAM defaults: NVIDIA texture-pool default is one eighth of reported local-memory budget, capped at 1,536 MB (8 GB -> about 1,024 MB; 12 GB -> 1,536 MB). If the local budget is absent or zero, assume 8 GB (1,024 MB pool). VICTORY_TEXTURE_POOL_MB remains an explicit override; 0 still means no limit.
- Unified-memory BAR reservation was already dynamic on NVIDIA: um.rs keeps half of the reachable local memory for host resources. The fixed 12 GiB fallback is AMD-only (sized for 16 GB AMD cards). The comment now makes this distinction explicit, and a unit test covers 8 GB / 12 GB NVIDIA plus the AMD fallback.
- Render-target reserve: one quarter of reported local-memory budget, capped at 3,072 MB (8 GB -> 2,048 MB; 12 GB -> 3,072 MB). If the budget is absent or zero, assume 8 GB and keep 2,048 MB. The texture floor also uses 2,048 MB when no positive budget is reported; a zero DXGI budget now follows the no-budget room path rather than disabling texture growth. VICTORY_TARGETS_SETTLED_MB default remains 1,024 MB but is clamped to the current reserve. VICTORY_VRAM_BUDGET_MB remains an optional budget ceiling, not a hardcoded 9,216 MB default.
- Pure tests cover the 8/12/16 GB scaling defaults, missing-budget defaults, and zero-budget texture-floor behavior. .github/workflows/rust-tests.yml runs victory-hle and victory-shader tests, plus targeted victory-gpu texture, fence, texture-pool, render-target-reserve, zero-budget texture-floor, and NVIDIA unified-memory tests on Windows.
- 2026-12-04 VRAM follow-up commits: `974a05ac` sets the NVIDIA texture-pool fallback to 8 GiB; `8ec58304` changes the missing-budget render-target reserve to 2 GiB; `c2d8fe28` treats zero DXGI budget as unavailable in texture room/floor logic; `286f6c1c` adds the zero-budget floor regression test to CI.
- For PR #10 head `43388adf95f1a07c70baf0f779910a6ad2200d2b`, GitHub Actions run `47341438525` (NVIDIA Vulkan layer build) completed successfully and run `47341438538` (Rust `victory-hle` and `victory-shader` tests) completed successfully. These are hosted CI results, not target-machine runtime validation.
- PR #10 was merged into `main` with merge commit `a9e66bbb4ef7def8762ef26ce133cdfc9b14a73a`; its head branch was `pr9-safety-vram-tuning`. The PR is closed and merged, not draft or open.
- No target-machine runtime validation is claimed. Wave64 correctness/performance, fence behavior under real D3D12 queues, texture upload correctness, and 8 GB memory pressure still need testing on PikaOS with driver 620.

## Historical package state before GUI extraction

- PR #13 originally bundled the complete project tree under `/usr/share/victory-xmem/project` and retained the old binary package name `victory-xmem-gui` for in-place upgrades. This was superseded by PR #17, which extracted the GUI and renamed the project package to `victory-xmem-project`.
- The standalone launcher manages its writable workspace under `~/.local/share/victory-xmem/project`; see the launcher repository for current behavior. Preserve `run.conf`, `deps/`, `local/`, and `target/` when refreshing shipped project files.
- Project files are bundled; game dumps, Steam/Proton, NVIDIA drivers, and third-party toolchains are not. `setup.sh` continues to fetch pinned dependencies and request explicit Microsoft SDK/MSVC license acceptance.
- The earlier PR #13 package workflow performed a GTK/Xvfb smoke test. That historical validation does not describe the current project-only package workflow and does not establish PikaOS runtime behavior.

## Post-package GPU follow-up — 2026-12-04

- PR #14, "Keeping up no 3", merged via
  `beeed513cba8f7fff29ec186111da3150f8d4310`; no open PRs were present at
  the handoff check.
- `env.sh` now prefers NVIDIA if any NVIDIA PCI display-class device is
  present, avoiding selection of an AMD integrated GPU on hybrid systems.
  `VICTORY_GPU` remains an explicit override.
- `crates/victory-gpu/src/pool.rs` adds optional fullest-block-first texture
  allocation (`VICTORY_POOL_FULLEST=1`, off by default), plus metrics for
  small textures that must use 64 KiB blocks and per-kind block occupancy.
  A new unit test covers fullest-block selection, draining blocks, and leaving
  pieces. README replay notes say no consistent gain was measured, so it
  remains opt-in.
- PR #14 touched exactly `crates/victory-gpu/src/host.rs`,
  `crates/victory-gpu/src/pool.rs`, `env.sh`, and `nvidia/README.md`.
- PR #14 PR checks all passed: NVIDIA Vulkan layer build, Desktop GUI package,
  Rust victory-hle/victory-shader tests at head
  `5144b0025908975052c4b848060a648f932464c4`.
- After merge, all three push workflows passed on current main
  `beeed513cba8f7fff29ec186111da3150f8d4310`: NVIDIA Vulkan layer build,
  Desktop GUI package, and Rust tests. Current main has no open PRs.
- No target-machine PikaOS/NVIDIA 620 runtime validation is claimed.


## Cross-repository launcher manager architecture

- The agreed product direction and requirements are documented in the launcher repository at docs/manager-architecture.md. Read it before planning changes that affect the launcher/project boundary.
- The launcher and XMem project remain independently versioned and independently updated. The launcher owns the GUI, release/update client, installer/updater, and compatibility checker; this repository owns runtime code, shaders, pipelines, project configuration, scripts, and the documented project-side interface.
- The project is to be installed/updated from official GitHub Release Debian packages, not built from source on the user's machine as part of the normal manager flow.
- Compatibility uses interface version 1 plus the project capability registry in `docs/launcher-interface.md` and the release declaration in root `launcher-compat.json`. Only XMem operations the launcher invokes are capabilities; launcher-owned update, progress, UI, log-display, and cancellation features are explicitly out of scope. Required means missing launcher support blocks the project update; recommended means warn but allow. The current required set is game launch, shader processing, pipeline warmup, and project setup; diagnostics and diagnostics-profile build are recommended.
- Project and launcher updates are separate. Do not replace/restart the launcher while project tasks are active. Never run the GTK GUI as root; privileged package installation requires explicit authorization.
- Project package updates must preserve run.conf, user settings, shader/pipeline caches, Proton/Steam, game files/dumps, and other user runtime data. Migration, rollback, integrity verification, package selection, and dependency handling must be designed before implementation.
- The launcher may invoke only the documented project interface. Exact current invocations and process/exit/cancellation semantics are documented in the launcher repository at `docs/project-interface-current.md`; project-side compatibility metadata and feature IDs are defined in `docs/launcher-interface.md` and `launcher-compat.json`. The compatibility metadata is a contract only; the launcher does not yet consume it.
- Do not modify doctor.sh, run.sh, setup/build scripts, or other established runtime scripts merely to accommodate the launcher. Prefer a separately designed additive entry point if required. No runtime/interface implementation is authorized by the architecture document alone.
- Keep both repositories' AGENTS.md files synchronized when cross-repository decisions or implementation status change. The architecture document is the detailed requirements source; this file is the concise project-side handoff.


## Current launcher/project command contract — 2026-12-04

- The source-derived current interface is documented in the launcher repository at docs/project-interface-current.md. This file is the detailed reference; keep it in sync when actual launcher invocations or project script semantics change.
- The user is satisfied with current launcher functionality. Preserve existing actions and behavior while developing the separate update mechanism.
- Current launcher invocations from the selected project working directory:
  - game: ./run.sh play
  - shaders: ./run.sh shaders
  - pipeline warm: ./run.sh warm
  - full diagnostics: ./run.sh doctor
  - debug game start: ./run.sh play VICTORY_UM_LOG=2
  - setup: ./setup.sh; after explicit Microsoft license acceptance: /usr/bin/env ACCEPT_MS_LICENSE=1 ./setup.sh
  - diagnostics build: /usr/bin/env PROFILE=diag ./build.sh
- run.sh accepts doctor|shaders|warm|play. Doctor forwards trailing args to tools/doctor.sh; other modes accept trailing VAR=value environment overrides. The project doctor emits PASS/WARN/FAIL, exits 1 if any FAIL exists and 0 otherwise. run.sh play invokes doctor --brief before launching.
- Launcher streams combined stdout/stderr as UTF-8 (replacement for invalid bytes), closes stdin, runs one task at a time in a new process session, reports the process exit code, and requests cancellation by sending SIGTERM to the process group. This is not a structured progress protocol or guaranteed descendant shutdown.
- Launcher UI reads/writes GAME, PROTON, VICTORY_UM_LOG, and VICTORY_UM_SUBMIT_LOG in run.conf while preserving other lines. Do not overwrite unknown settings.
- This is the current functional baseline, not a versioned machine-readable API. No machine-readable progress/status channel or interface-version/capability query currently exists.
- Do not modify doctor.sh, run.sh, setup.sh, build.sh, or other established scripts merely to formalize the current interface or implement update management. Any such change needs a specific reviewed design and explicit authorization.
- No runtime or launcher code was changed when documenting this interface.


## Shader offset fixes merged — 2026-12-05

- PR #32 merged the structured-buffer large-index overflow fix. Its conservative boundary remains documented in `nvidia/README.md`: structured raw-buffer byte offsets at or above 2 GiB are treated as out of range until a windowed-descriptor or equivalent 64-bit strategy exists.
- PR #33 merged the multi-dword scalar raw-buffer component-offset overflow fix. It guards both the raw SRV/picked-view and raw constant-buffer scalar lowering routes. The regression `multi_dword_scalar_buffer_load_does_not_wrap_component_offsets` directly exercises the raw SRV route with a sentinel at byte zero and an in-range control. The user confirmed PR #33 CI was green.
- At the time of this PR #33 entry, the cbuffer scalar and `raw_dwords`/`WIDE` paths were still open coverage items. PR #35 below subsequently added the guards and focused regression coverage for those ordinary raw-view/CBV paths. The 40-bit root-memory and `resource::MEMORY` page-directory address model remains separate.
- PR #33's shader/HLE CI did not constitute target Proton/Linux/NVIDIA runtime validation; that remains a separate integration check.


## Raw-buffer component-offset overflow — completed 2026-12-05

- PR #33 fixed the scalar raw SRV/picked-view and raw constant-buffer component-offset wraparound.
- PR #35 completed the remaining ordinary raw-view coverage and guards. In `crates/victory-shader/src/emit/lower.rs`, the `raw_dwords` helper now has checked and unchecked variants: ordinary raw views use the checked path; known-bounded/single-dword reads and the separate 40-bit page-mapped title-memory path retain the unchecked path appropriate to their address contract.
- The vector path detects 32-bit wrap in later components and chunk starts, combining the check with the existing length test where possible. Result masking is branchless; the first component of the first chunk avoids an additional wrap comparison.
- Dynamic CBV fallback component addresses are guarded; constant CBV component-offset overflow is resolved to zero at translation time. Scalar component zero avoids an unnecessary runtime comparison.
- Regression coverage added for dynamic CBV fallback, CBV raw-twin, dynamically picked CBV/raw-twin views, and WIDE used-SRV/picked-view/vector chunk-wrap paths. WIDE-specific tests run in fresh processes with `VICTORY_SHADER_OPT=127`.
- User confirmed PR #35 CI was all green and merged it on 2026-12-05 (merge commit `5ada52a01b822a152a8117ad708f2aef911180b6`). No game launch or target Proton/Linux/NVIDIA runtime validation is claimed; those remain separate integration checks.
- The 40-bit root-memory / `resource::MEMORY` page-directory address model remains intentionally distinct from ordinary 32-bit raw-view byte offsets. The structured-buffer 2 GiB conservative boundary from PR #32 is also unchanged.

## Upstream integration — 2026-12-05

- Prepared the upstream `CrumbleCode/VIctory-xmem-Nvidia` head `ceb69185f7c1a1b11d8df840e5b104285f8c7142` on the dedicated integration branch, including its 16-commit dependency chain.
- Preserved fork-only changes while applying upstream changes. The overlapping `run.rs`, `pool.rs`, `resource.rs`, and `um.rs` hunks were integrated around the local memory-budget, VRAM-budget and pool-reservation logic rather than replacing those sections.
- Retained the existing PCIe No Snoop check in `tools/doctor.sh`; it already provides the same read-only diagnostic with additional command-availability handling, so the upstream variant was not duplicated.
- `run.conf` was not changed. The new card guard, pool shrink, streaming-budget and texture-detail switches remain opt-in; the upstream range-allocator fix is enabled by default but can be disabled with `VICTORY_RANGE_ALLOCATOR_FIX=0`.
- Source integration is not runtime validation. Run focused Rust/Windows builds and tests plus CI before considering this branch ready for main; do not claim gameplay validation from CI.


## Upstream integration follow-up — 2026-12-05

- Integrated upstream commit `91b64d55e7830b8577875de9c919658f919f5c1e` (`VICTORY_HOST_RT=report`) on `integration/upstream-2026-12-05`.
- The report wrapper is opt-in and forwards the four XboxBvhBuilder calls to the original DLL. It adds diagnostics only; it does not switch the game to host-built acceleration structures.
- The fork already had the required `um::view_at` helper, so it was reused rather than duplicated. The HLE wrapper module is gated to Windows because its GPU reporting module is Windows-only.
- `run.conf` remains untouched. CI must validate the integration; no gameplay/runtime test is implied.
