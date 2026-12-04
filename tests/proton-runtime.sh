#!/bin/bash
set -euo pipefail

repo=$(cd "$(dirname "$(readlink -f "$0")")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

make_proton() {
  local dir=$1
  mkdir -p "$dir/files/bin"
  printf '#!/bin/sh\nexit 0\n' > "$dir/files/bin/wine"
  printf '#!/bin/sh\nexit 0\n' > "$dir/files/bin/wineserver"
  chmod +x "$dir/files/bin/wine" "$dir/files/bin/wineserver"
}

home="$tmp/home"
cachy="$home/.local/share/Steam/compatibilitytools.d/Proton-CachyOS Latest"
ge="$home/.local/share/Steam/compatibilitytools.d/GE-Proton Latest"
make_proton "$cachy"
make_proton "$ge"
make_proton "$tmp/Explicit Proton"

# Automatic discovery must find a custom compatibilitytools.d install.
env -u PROTON HOME="$home" bash -c '
  source "$1/env.sh"
  [[ "$PROTON_DIR" == "$2" ]]
  [[ "$WINE_BIN" == "$2/files/bin/wine" ]]
  [[ "$WINESERVER_BIN" == "$2/files/bin/wineserver" ]]
' _ "$repo" "$cachy"

# An explicit selection must override auto-detection, including after CLI-style
# settings are applied and select_wine_runtime is called again.
env PROTON="$cachy" HOME="$home" bash -c '
  source "$1/env.sh"
  PROTON="$2"
  select_wine_runtime
  [[ "$PROTON_DIR" == "$2" ]]
  [[ "$WINE_BIN" == "$2/files/bin/wine" ]]
  [[ "$WINESERVER_BIN" == "$2/files/bin/wineserver" ]]
' _ "$repo" "$tmp/Explicit Proton"

# A broken explicit choice must fail instead of silently choosing another one.
if env PROTON="$tmp/missing-proton" HOME="$home" bash -c 'source "$1/env.sh"' _ "$repo"; then
  echo "invalid explicit Proton unexpectedly succeeded" >&2
  exit 1
fi

echo "Proton runtime selection tests passed."
