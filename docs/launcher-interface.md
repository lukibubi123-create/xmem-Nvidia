# XMem–Launcher core interface and capabilities

This document defines the **project-side compatibility contract** between
`xmem-Nvidia` and the separate `xmem-launcher` repository. It describes the
current implementation; it does not introduce new commands or change runtime
behavior.

The launcher owns its own update mechanism, UI progress display, release
checking, and installation workflow. Those are launcher responsibilities,
**not XMem capabilities**. XMem must never declare requirements for launcher
features such as self-update, project-update UI, download progress, log
streaming, or cancellation UI.

## Interface version

Current interface version: **1**.

The version covers the existing project command contract as a whole. Increment
it only when a fundamental, incompatible change is made to how the launcher
invokes or interprets project routines—for example, removing or renaming an
action, changing required arguments, or changing established exit semantics.
Adding an optional project routine or optional setting does not by itself
require an interface-version increment.

## Capability IDs

Feature IDs describe only project operations the launcher can invoke.

| Feature ID | Current implementation | Meaning |
|---|---|---|
| `game_launch` | `./run.sh play` | Launch the game through the configured XMem/Proton runtime. Includes the existing optional `VICTORY_UM_LOG=2` launch override; that is not a separate capability. |
| `shader_processing` | `./run.sh shaders` | Process the game's `shaders.rpf`. |
| `pipeline_warmup` | `./run.sh warm` | Warm pipelines using the existing `warm --used` routine. |
| `system_diagnostics` | `./run.sh doctor` | Run the project's full system/runtime diagnostics. |
| `project_setup` | `./setup.sh` | Set up or repair the project's dependencies and build prerequisites. Microsoft SDK/MSVC license acceptance remains explicit; the launcher may pass `ACCEPT_MS_LICENSE=1` only after the user accepts. |
| `diagnostics_build` | `PROFILE=diag ./build.sh` | Build the existing diagnostics profile. This is a project build operation, not a launcher diagnostic or progress feature. |

### Current baseline classification

The current launcher implements all six operations above. The XMem project
currently declares:

- **Required:** `game_launch`, `shader_processing`, `pipeline_warmup`,
  `project_setup`.
- **Recommended:** `system_diagnostics`, `diagnostics_build`.

Setup is required because a user must be able to install or repair the
project's dependencies and build prerequisites before the game can be
launched successfully. A launcher that cannot invoke `./setup.sh` cannot
complete a fresh project setup, so a project release must not be offered as
compatible with it. The other three required operations cover the normal
runtime workflow. Diagnostics and the diagnostics-profile build remain
recommended; lacking them should warn, not block a project update. Change
these classifications deliberately when a project release genuinely changes
what it needs from the launcher.

## Release metadata

The project-side declaration lives in the repository-root
`launcher-compat.json`. It is versioned with the project and is available
from the corresponding Git tag. The same file is included in the project
source/package.

The launcher can read this small file from the release tag before downloading
the Debian package. The current launcher does **not yet** perform this
compatibility check; this document and file define the contract for that
future implementation.

Fields:

- `interface_version`: required integer for the project command contract.
- `required_features`: feature IDs the launcher must support; a missing ID
  blocks the project update.
- `recommended_features`: feature IDs that should be supported; missing IDs
  produce a warning but do not block the update.

The release author must classify requirements explicitly. The launcher must
not infer importance from feature names or silently promote recommended
features to required ones.

## Existing command semantics

All commands run from the selected project directory as the logged-in user:

- `./run.sh play`
- `./run.sh shaders`
- `./run.sh warm`
- `./run.sh doctor`
- `./setup.sh` (or, after explicit license acceptance,
  `/usr/bin/env ACCEPT_MS_LICENSE=1 ./setup.sh`)
- `/usr/bin/env PROFILE=diag ./build.sh`

The project command contract and current process/exit behavior are documented
in the launcher's
[`docs/project-interface-current.md`](https://github.com/lukibubi123-create/xmem-launcher/blob/main/docs/project-interface-current.md).
That document remains the detailed source for exact invocation and process
semantics.

## Rules for future changes

1. Keep feature IDs stable once released. Do not reuse an ID for a different
   operation.
2. Add a new ID only for a new launcher-invokable XMem project operation.
3. Put it in `required_features` only when an older launcher genuinely cannot
   use the new project release's core workflow without it. Otherwise use
   `recommended_features`.
4. Do not create capability IDs for launcher-owned concerns such as update
   checking/installing, UI, progress display, log presentation, or cancellation
   controls.
5. Preserve the current shell commands and behavior unless a separately
   reviewed interface change is explicitly agreed. Keep this document and
   `launcher-compat.json` in sync.
