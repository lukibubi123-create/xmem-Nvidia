#!/bin/bash
set -euo pipefail
root=$(cd "$(dirname "$(readlink -f "$0")")/.." && pwd)
version=${DEB_VERSION_OVERRIDE:-$(head -n 1 "$root/debian/changelog" | cut -d"(" -f2 | cut -d")" -f1 | cut -d"-" -f1)}
out_dir="$root/dist"
if [ "$#" -gt 0 ]; then out_dir="$1"; fi
stage=$(mktemp -d)

command -v dpkg-deb >/dev/null || { echo "dpkg-deb is required" >&2; exit 1; }
command -v msgfmt >/dev/null || { echo "msgfmt is required (install gettext)" >&2; exit 1; }
pycache=$(mktemp -d)
trap 'rm -rf "$stage" "$pycache"' EXIT
PYTHONPYCACHEPREFIX="$pycache" python3 -m py_compile "$root/gui/victory-xmem"

install -Dm755 "$root/gui/victory-xmem" "$stage/usr/lib/victory-xmem/victory-xmem"
install -Dm755 "$root/gui/launcher" "$stage/usr/bin/victory-xmem"
install -Dm644 "$root/gui/io.github.lukibubi123-create.xmem-nvidia.desktop" "$stage/usr/share/applications/io.github.lukibubi123-create.xmem-nvidia.desktop"
install -Dm644 "$root/gui/io.github.lukibubi123-create.xmem-nvidia.svg" "$stage/usr/share/icons/hicolor/scalable/apps/io.github.lukibubi123-create.xmem-nvidia.svg"
install -Dm644 "$root/gui/io.github.lukibubi123-create.xmem-nvidia.metainfo.xml" "$stage/usr/share/metainfo/io.github.lukibubi123-create.xmem-nvidia.metainfo.xml"

# Ship the complete project source tree. The GUI makes a writable per-user
# working copy on first launch; build products and downloaded dependencies
# therefore never need to live in /usr/share.
project="$stage/usr/share/victory-xmem/project"
mkdir -p "$project"
tar -C "$root" \
  --exclude='./.git' --exclude='./.github' --exclude='./.githooks' \
  --exclude='./debian' --exclude='./dist' --exclude='./deps' --exclude='./AGENTS.md' \
  --exclude='./local' --exclude='./target' \
  -cf - . | tar -C "$project" -xf -
printf '%s\n' "$version" > "$stage/usr/share/victory-xmem/project-version"

for catalog in "$root"/gui/po/*.po; do
  lang=$(basename "$catalog" .po)
  mkdir -p "$stage/usr/share/victory-xmem/locale/$lang/LC_MESSAGES"
  msgfmt --check -o "$stage/usr/share/victory-xmem/locale/$lang/LC_MESSAGES/victory-xmem.mo" "$catalog"
done

mkdir -p "$stage/DEBIAN"
cat > "$stage/DEBIAN/control" <<EOF
Package: victory-xmem-gui
Version: $version
Architecture: all
Maintainer: VIctory xmem project
$(sed -n '/^Depends:/,$p' "$root/debian/control")
EOF
install -Dm644 "$root/debian/copyright" "$stage/usr/share/doc/victory-xmem-gui/copyright"
install -Dm644 "$root/LICENSE" "$stage/usr/share/doc/victory-xmem-gui/GPL-3"
mkdir -p "$out_dir"
dpkg-deb --build --root-owner-group "$stage" "$out_dir/victory-xmem-gui_${version}_all.deb"
echo "Built $out_dir/victory-xmem-gui_${version}_all.deb"
