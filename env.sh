root=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
[ -f "$root/run.conf" ] && source "$root/run.conf"
state=$root/local
# Tools setup.sh found under versioned names (clang-cl-20...), linked here.
[ -d "$root/deps/bin" ] && export PATH="$root/deps/bin:$PATH"
export WINEPREFIX=$state/prefix
export WINEDEBUG=${WINEDEBUG:--all}
export WINEFSYNC=${WINEFSYNC:-1}
export GLIBC_TUNABLES=${GLIBC_TUNABLES:-glibc.pthread.rseq=0}
# The card: AMD runs the RADV setup.sh builds; NVIDIA runs its own driver with
# nvidia/um-layer giving the same unified memory. VICTORY_GPU=amd|nvidia picks.
# An NVIDIA card wins over AMD graphics: a Ryzen's integrated Radeon sits next
# to the NVIDIA card on many machines and is not what the game runs on.
if [ -z "${VICTORY_GPU:-}" ]; then
  VICTORY_GPU=amd
  for dev in /sys/bus/pci/devices/*; do
    [[ $(cat "$dev/class" 2>/dev/null) = 0x03* ]] || continue
    if [ "$(cat "$dev/vendor" 2>/dev/null)" = 0x10de ]; then
      VICTORY_GPU=nvidia
      break
    fi
  done
fi
export VICTORY_GPU
if [ "$VICTORY_GPU" = nvidia ]; then
  for icd in /usr/share/vulkan/icd.d/nvidia_icd.json /etc/vulkan/icd.d/nvidia_icd.json /usr/share/vulkan/icd.d/nvidia_icd.x86_64.json; do
    if [ -f "$icd" ]; then export VK_DRIVER_FILES=$icd; break; fi
  done
  # DXVK's dxgi reports an NVIDIA card as AMD by default; VIctory picks its paths by the real one.
  export DXVK_CONFIG="dxgi.hideNvidiaGpu = False${DXVK_CONFIG:+; $DXVK_CONFIG}"
  # A box with more than one Vulkan card re-picks the card every run (the first
  # that has everything it is asked for), so the title can land on another card
  # than the run before. VKD3D_VULKAN_DEVICE (vkd3d-proton's device index or
  # UUID, e.g. set in run.conf) pins it; exported here so it reaches wine from
  # wherever it was set, and unset changes nothing.
  if [ -n "${VKD3D_VULKAN_DEVICE:-}" ]; then
    export VKD3D_VULKAN_DEVICE
  fi
  # NVIDIA's own shader cache stops at 1 GB by default and drops the oldest:
  # the title's ~95,000 pipelines take more, and dropped ones are compiled again.
  export __GL_SHADER_DISK_CACHE=1 __GL_SHADER_DISK_CACHE_SKIP_CLEANUP=1
  export __GL_SHADER_DISK_CACHE_SIZE=${__GL_SHADER_DISK_CACHE_SIZE:-32000000000}
  # A cache of the game's own, apart from ~/.cache/nvidia: the shared one,
  # grown to 9 GB through warms, gave back hardly any of the ~600 compute
  # pipelines NVIDIA makes slowly (590 ms each on average, every run); a
  # fresh one gave them back from its second run (164 ms, then 19 ms).
  # It must hold the play runs' pipelines alone: once the diagnostics
  # build's had gone in too, the same runs took 1,491 ms a compute pipeline,
  # worse than with an empty cache (114 ms). run.sh gives warm, shaders and
  # any other build a folder of their own.
  if [ -z "${__GL_SHADER_DISK_CACHE_PATH:-}" ]; then
    nvidia_cache_ours=1
    export __GL_SHADER_DISK_CACHE_PATH=$state/nvidia-shaders
  fi
  export VICTORY_UM_LAYER=$root/deps/um-layer
  export VK_LAYER_PATH=$VICTORY_UM_LAYER${VK_LAYER_PATH:+:$VK_LAYER_PATH}
  export VK_INSTANCE_LAYERS=VK_LAYER_VICTORY_unified_memory${VK_INSTANCE_LAYERS:+:$VK_INSTANCE_LAYERS}
else
  export VK_DRIVER_FILES=$root/deps/mesa-inst/share/vulkan/icd.d/radeon_icd.x86_64.json
fi
export MESA_SHADER_CACHE_DIR=$state/mesa-cache
export VKD3D_SHADER_CACHE_PATH=$state/vkd3d-cache

# Select one Wine runtime for setup, builds, diagnostics and game launches.
# PROTON is an explicit choice: never silently replace a missing selection.
select_wine_runtime() {
  local cand old_lib="${WINE_LIB_DIR:-}" part
  local -a candidates=() ld_parts=() kept_ld=()
  PROTON_DIR=""

  # Remove a library path from a previous selection before recomputing it.
  if [ -n "$old_lib" ] && [ -n "${LD_LIBRARY_PATH:-}" ]; then
    IFS=: read -r -a ld_parts <<< "$LD_LIBRARY_PATH"
    for part in "${ld_parts[@]}"; do
      [ "$part" = "$old_lib" ] || kept_ld+=("$part")
    done
    LD_LIBRARY_PATH=$(IFS=:; echo "${kept_ld[*]}")
    export LD_LIBRARY_PATH
  fi
  WINE_LIB_DIR=""

  if [ "${USE_SYSTEM_WINE:-0}" != 1 ]; then
    if [ -n "${PROTON:-}" ]; then
      if [ ! -x "$PROTON/files/bin/wine" ] || [ ! -x "$PROTON/files/bin/wineserver" ]; then
        echo "Configured Proton is incomplete or unavailable: $PROTON" >&2
        echo "Check PROTON in run.conf, or select Automatic / System Wine." >&2
        return 1
      fi
      PROTON_DIR="$PROTON"
    else
      candidates=(
        /usr/share/steam/compatibilitytools.d/proton-cachyos-slr
        "$HOME"/.local/share/Steam/compatibilitytools.d/*
        "$HOME"/.steam/steam/compatibilitytools.d/*
        "$HOME"/.steam/root/compatibilitytools.d/*
        "$HOME"/.var/app/com.valvesoftware.Steam/data/Steam/compatibilitytools.d/*
        "$HOME"/.local/share/Steam/steamapps/common/Proton*
        "$HOME"/.steam/steam/steamapps/common/Proton*
        "$HOME"/.steam/root/steamapps/common/Proton*
        "$HOME"/.var/app/com.valvesoftware.Steam/data/Steam/steamapps/common/Proton*
      )
      for cand in "${candidates[@]}"; do
        case "${cand,,}" in *backup*) continue ;; esac
        if [ -x "$cand/files/bin/wine" ] && [ -x "$cand/files/bin/wineserver" ]; then
          PROTON_DIR="$cand"
          break
        fi
      done
    fi
  fi

  if [ -n "$PROTON_DIR" ]; then
    export PROTON_DIR
    export WINE_BIN="$PROTON_DIR/files/bin/wine"
    export WINESERVER_BIN="${PATCHED_WINESERVER:-$PROTON_DIR/files/bin/wineserver}"
    WINE_LIB_DIR="$PROTON_DIR/files/lib/x86_64-linux-gnu"
    export WINE_LIB_DIR
    if [ -d "$WINE_LIB_DIR" ]; then
      export LD_LIBRARY_PATH="$WINE_LIB_DIR${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    fi
  else
    unset PROTON_DIR
    export WINE_BIN="$(command -v wine 2>/dev/null || echo wine)"
    export WINESERVER_BIN="${PATCHED_WINESERVER:-$(command -v wineserver 2>/dev/null || echo wineserver)}"
  fi
}
select_wine_runtime || return 1

win() { printf 'Z:%s' "${1//\//\\}"; }
