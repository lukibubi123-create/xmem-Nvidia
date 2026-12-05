# VIctory xmem for NVIDIA fork by Lukibubi with additional debugging tools

[VIctory](https://github.com/Marvisak/VIctory) on Linux with an NVIDIA RTX
card, built on [VIctory-xmem](https://github.com/lobomfz/VIctory-xmem). The
title's memory is the card driver's own memory, shown at the title's own
addresses to the processor and to the card at once, the way the console shares
it, so nothing is copied back and forth every frame.

No game files in here. Bring your own dump.

## How it gets past the memory wall

The console has one memory; a PC has two, with PCIe in between. Almost every
other build keeps a copy of title memory for the card and keeps both in step
on the processor every frame. xmem removes that copy on AMD by patching the
open Mesa driver.

NVIDIA's Vulkan driver cannot be patched, but its kernel side is open and
Linux's memory tools work with it. With NVIDIA's open kernel modules the
driver's memory (RAM, and the card's own through resizable BAR) is exported as
a Linux dma-buf; a Vulkan layer (`nvidia/um-layer/`) maps it at the title's
addresses with `mremap` and binds the same pages into the card's view through
sparse buffers. Title memory is then not copied at all; what is still copied
each frame (the rest, beside it) takes the processor 1-2 ms (`copy_ms` in the
play log). xmem has no path without this: it does not start without the
layer. Windows has no
public way to put driver memory at an address of the title's choosing, which
is why this is Linux only. Details and measurements:
[nvidia/README.md](nvidia/README.md).

## Status (2026-12-04)

About 20-23 fps at 2560x1440 (Series X profile, the title rendering
1706x960, ray tracing off), 15-18 fps with ray tracing on, on the one
machine tested: Ryzen 7 5800X, 32 GB, RTX 4070 12 GB, Ubuntu 24.04, NVIDIA
615.71.09 with the open kernel modules. Ray tracing is off by default since
2026-12-04, as in other builds: the title's rays cost ~10 ms a frame here,
and a light estimate stands in for them (`VICTORY_BVH_BUILDER=1` turns them
on). The decal heaps' defragmentation runs, and small textures take 4 KiB
multiples instead of 64 KiB (about 1 GB more room for textures, a half to
three quarters fewer surfaces shown grey while their textures wait:
`VICTORY_POOL_SMALL=0` turns it off). Not in that: one compute program that
still needs waves of 64 lanes; and four ray-traced sun shadow pipelines that
NVIDIA's compiler takes over 45 s for.

### Frame rate (2026-12-04)

Replays of the same recorded input (`VICTORY_INPUT_REPLAY`), RTX 4070 12 GB,
Ryzen 7 5800X, driver 615.71.09, output 2560x1440 from the title's 1706x960
(render scale 2/3, the default), frame generation off. Frames a second from
5-second samples, over the stretch each replay repeats (a replay drifts once
the frame rate changes where the player walks): the open world 5-35 s after
the world is ready, the prison 85-125 s.

| Scene | Ray tracing | Median fps | 5 % low (5 s) | Frame time p95 | Runs |
|---|---|---|---|---|---|
| Open world | off (default) | 21.6-23.5 | 15.2-15.7 | 64-66 ms | 3 |
| Open world | on (`VICTORY_BVH_BUILDER=1`) | 15.2-17.8 | 8.7-13.3 | 75-115 ms | 2 |
| Prison | off (default) | 20.1-21.4 | 17.7-18.2 | 55-57 ms | 2 |
| Prison | on (`VICTORY_BVH_BUILDER=1`) | 15.6-17.1 | 13.0-15.8 | 63-77 ms | 2 |
| Open world, 12-60 s | off, render scale 2/3 (default) | 16.3-17.0 | 14.9-15.5 | 64-67 ms | 3 |
| Open world, 12-60 s | off, `VICTORY_RENDER_SCALE=0.5` | 19.6-20.3 | 16.7-19.0 | 53-60 ms | 2 |
| Prison | off, `VICTORY_RENDER_SCALE=0.5` | 25.0-25.4 | 22.2-23.0 | 44-45 ms | 2 |

With ray tracing off the frame line counts ~170-400 dropped dispatches a
frame: those are the structure builder's, left out on purpose ("without rays,
per frame" in the log). `VICTORY_RENDER_SCALE=0.5` (1280x720 inside
2560x1440, ray tracing off) gives 17-24 % more frames a second with a
slightly softer picture (lettering, hair) and nothing else changed; it is an
option, the default stays 2/3. It makes no pipelines of its own since the
embedded samplers keep their places (d4ddd5f): its runs made the same
prepared pipelines from their blobs as the default's. (The open world's
0.5 rows are taken over 12-60 s: one of its replays held a loading stall in
5-35 s.)

## Tested on

One machine: Ryzen 7 5800X, 32 GB RAM, RTX 4070 12 GB (Ada), Linux Mint /
Ubuntu 24.04 base under X11 (Cinnamon), NVIDIA 615.71.09 (620.73.04 tried on
2026-12-03, see the lips below) with the open kernel modules, GE-Proton
11-15, 2560x1440. Nothing else has been run here yet.

`./run.sh doctor` checks a machine against this (driver, kernel modules,
Resizable BAR, Vulkan extensions, card, Proton, RAM, disk, desktop) and says
PASS, WARN or FAIL with why; `play` prints its warnings in short.

## Needs

- An NVIDIA RTX card with the open kernel modules, driver 620.73 or 615
  (both tested here: 620.73.04 and 615.71.09; 595 was reported to work on an
  RTX 3090). Avoid 620.70.x, untested here, which can freeze the desktop on
  failed GPU mappings:
  [NVIDIA PR #1542](https://github.com/NVIDIA/open-gpu-kernel-modules/pull/1542).
- Resizable BAR on (BIOS: Above 4G Decoding and Re-Size BAR).
- At least 12 GB of VRAM. Cards with 8 GB do not get to the world (reported):
  in the world the card holds ~8.6 GB here (RTX 4070 12 GB, driver budget
  ~10 GB): ~3 GB of title memory, the 1.5 GB texture pool, render targets,
  the ray tracing structures and vkd3d-proton's own. `run.sh doctor` fails
  below ~11 GB.
- To build: LLVM 19 or newer (clang-cl, lld-link, llvm-lib; versioned names
  such as `clang-cl-20` are found), the MinGW toolchain with widl, Rust
  (rustup), glslang, meson's needs; `setup.sh` names what is missing with the
  command that installs it on Debian/Ubuntu/Mint, Fedora and Arch.

## Optional Series X streaming heap

`VICTORY_TILE_HEAP_MB` is unset by default, preserving the title's 6,236 MiB
Series X streaming heap. For a smaller allocation, set it in `run.conf`:
`VICTORY_TILE_HEAP_MB=4096` requests 4 GiB; `3977` is the Series S heap
size. Accepted values are 1,024–6,236 MiB.

This changes the size the title requests before it starts; it does not migrate
an already allocated pool or turn RAM-backed pages into VRAM. A smaller heap
can reduce pinned memory use, but the title may reload assets more often or
show late/blurry textures. The patch is only applied when the expected
instruction bytes are present in the supported game image; another build is
left unchanged and reported in the log.

## Known problems

- With ray tracing off (the default) some dark rooms fill with an
  orange-brown haze, e.g. the prison's common room: the light estimate that
  stands in for the rays lights the air there. `VICTORY_BVH_BUILDER=1` gives
  the ray-traced picture, at ~4-6 fps less.
- With driver 620.73 the player character's lips look pursed and pushed
  forward (not with 615.71.09); the cause is not found yet. It comes from
  the face network's programs (leaving them out gives a neutral mouth), and
  was not their translation's rounding of 16-bit floats, its forms for
  32-lane waves, nor the 16-bit typed buffer path, each tried on its own.
- Only Ada (RTX 40) is tested here. An RTX 3090 (Ampere) on driver 595 was
  reported to work (~14 fps over 40 minutes with ray tracing, the card the
  limit). Its world was black for the first 10-20 minutes before: NVIDIA's
  shader cache missed the large ray tracing pipelines every start (their
  embedded samplers' places differed from run to run), fixed since; see
  [nvidia/README.md](nvidia/README.md#shaders-and-pipelines).
- On Cinnamon the desktop was reported to crash with the game in a window:
  `VICTORY_FULLSCREEN=1`.
- The very first run on a new NVIDIA shader cache (and the first after a
  translator change) misses objects for its first minutes while pipelines
  are made.
- Where Enter does not reach the account screen (key events to the window
  lost), `AUTO_ENTER=1` presses it through the game's stand-in pad instead
  (at set times until the world draws); by hand:
  `VICTORY_KEYS=25:Enter,30:Enter,35:Enter,45:Enter,60:Enter,75:Enter,90:Enter`.
- `setup.sh` asks for Microsoft's license for the Windows SDK; without a
  terminal, read it and run it again with `ACCEPT_MS_LICENSE=1`.

## Run

```sh
./setup.sh
echo 'GAME=/path/to/your/dump' > run.conf
./run.sh shaders
./run.sh play
```

`setup.sh` fetches and builds vkd3d-proton, the NVIDIA layer, a wineserver for
your Wine, the Windows SDK and VIctory itself. It names any tool it misses.
Saves, caches and logs stay in `local/`.

The first `play` prepares every pipeline from your dump before the game opens:
on NVIDIA this takes hours the first time. If you interrupt it, run `play`
again and it resumes. Close the game through its window rather than killing
it, so the driver keeps its shader cache.

Settings go after the mode, or in `run.conf`:

| Setting | Effect |
|---------|--------|
| `CONSOLE=series-s` | Series S profile |
| `VICTORY_OUTPUT=2560x1440` | Render size |
| `VICTORY_FULLSCREEN=1` | Borderless full screen |
| `VICTORY_FULLSCREEN_RES=2560x1440` | Its size, if not the screen's |
| `VICTORY_BVH_BUILDER=1` | Ray tracing on (off by default: ~4-6 fps more without it; a light estimate stands in) |
| `VICTORY_RENDER_SCALE=0.5` | The title's render scale (2/3 by default): 0.5 is 1280x720 inside 2560x1440, 17-24 % more frames a second with ray tracing off, a slightly softer picture ([nvidia/README.md](nvidia/README.md)) |
| `VICTORY_SKIP_BINK=1` | Skip the title's movies that play once (logos, intro); `all` skips the looping menu backgrounds too (they stay dark). Off by default |
| `MUTE=1` | No sound |
| `AUTO_ENTER=1` | Pass the account screen by itself (Enter through the stand-in pad until the world draws; `AUTO_ENTER=xtest`: X11 key events to the window, as before) |

The NVIDIA settings are in [nvidia/README.md](nvidia/README.md#settings).

## Debian package

The project source can be packaged separately from the desktop application:

```sh
sudo apt install dpkg-dev
bash debian/build-deb.sh
sudo apt install ./dist/victory-xmem-project_0.4.0_all.deb
```

The GTK4/libadwaita desktop application now lives in the separate
[XMem Launcher repository](https://github.com/lukibubi123-create/xmem-launcher).
It is not part of this runtime project and can be installed independently.
The launcher expects this project's source package at
`/usr/share/victory-xmem/project`.

The XMem–Launcher core capability contract is defined in
[docs/launcher-interface.md](docs/launcher-interface.md), with the current
release declaration in [launcher-compat.json](launcher-compat.json).


## Patches

`patches/` holds what changes in vkd3d-proton and Wine (and Mesa, for the AMD
path this came from). Edit under `deps/<name>`, rebuild with
`./setup.sh <name>`, save with `tools/patch.sh <name>`.

## Credits

This is a re-upload: the previous account got nuked. The earlier repository was CrumblePaste/VIctory-xmem-nvidia.

[VIctory-xmem](https://github.com/lobomfz/VIctory-xmem) by lobomfz, the
unified memory this builds on;
[victory-linux-nvidia](https://github.com/dfmbrollins/victory-linux-nvidia) by
dfmbrollins, for pair meetings and other NVIDIA fixes;
[VIctory](https://github.com/Marvisak/VIctory) by Marvisak and contributors,
through [avatarmanz](https://github.com/avatarmanz/VIctory-7900XTX),
[fxceless](https://github.com/fxceless/victory-fork),
[DexNom](https://github.com/DexNom/VIctory),
[Belobug](https://github.com/Belobug/VIctory-Belobug-AMD),
[FQY55kai](https://github.com/FQY55kai/ZJOU-VICTORY),
[myokex](https://github.com/myokex/victory-amd),
[triippywhale](https://github.com/triippywhale/VIctory-7900XTX),
[trustno1-coder](https://github.com/trustno1-coder/VIctory-NVIDIA),
[PastiiJay](https://github.com/PastiiJay/klbf-lab), Geckomacabre,
cxy0072019-sketch and gassy.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
