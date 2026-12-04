#!/bin/bash
set -euo pipefail
root=$(cd "$(dirname "$(readlink -f "$0")")/.." && pwd)
version=${DEB_VERSION_OVERRIDE:-$(head -n 1 "$root/debian/changelog" | cut -d"(" -f2 | cut -d")" -f1 | cut -d"-" -f1)}
out_dir="$root/dist"
if [ "$#" -gt 0 ]; then out_dir="$1"; fi
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

command -v dpkg-deb >/dev/null || { echo "dpkg-deb is required" >&2; exit 1; }

# Keep the install location stable: the standalone launcher reads the
# packaged project from /usr/share/victory-xmem/project.
project="$stage/usr/share/victory-xmem/project"
mkdir -p "$project"
tar -C "$root" \
  --exclude='./.git' --exclude='./.github' --exclude='./.githooks' \
  --exclude='./debian' --exclude='./dist' --exclude='./deps' --exclude='./AGENTS.md' \
  --exclude='./local' --exclude='./target' \
  -cf - . | tar -C "$project" -xf -
printf '%s\\n' "$version" > "$stage/usr/share/victory-xmem/project-version"

mkdir -p "$stage/DEBIAN"
cat > "$stage/DEBIAN/control" <<EOF
Package: victory-xmem-project
Version: $version
Architecture: all
Maintainer: VIctory xmem project
Description: VIctory xmem project source and runtime scripts
 The source tree and runtime scripts used by XMem. Build dependencies,
 game files, Proton, Vulkan drivers, and NVIDIA kernel modules are not bundled.
EOF
install -Dm644 "$root/debian/copyright" "$stage/usr/share/doc/victory-xmem-project/copyright"
install -Dm644 "$root/LICENSE" "$stage/usr/share/doc/victory-xmem-project/GPL-3"
mkdir -p "$out_dir"
dpkg-deb --build --root-owner-group "$stage" "$out_dir/victory-xmem-project_${version}_all.deb"
echo "Built $out_dir/victory-xmem-project_${version}_all.deb"
