#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
version=${1:-0.1.0}; arch=${2:-all}
stage=$(mktemp -d); trap 'rm -rf "$stage"' EXIT
pkg="$stage/victory-manager"
install -d "$pkg/DEBIAN" "$pkg/usr/bin" "$pkg/usr/share/victory-manager" "$pkg/usr/share/applications" "$pkg/usr/share/icons/hicolor/scalable/apps" "$pkg/usr/share/locale/de/LC_MESSAGES"
install -m 0755 "$root/packaging/victory-manager" "$pkg/usr/bin/victory-manager"
install -m 0644 "$root/gui/victory-manager.py" "$pkg/usr/share/victory-manager/victory-manager.py"
install -m 0644 "$root/packaging/io.github.victory_manager.desktop" "$pkg/usr/share/applications/io.github.victory_manager.desktop"
install -m 0644 "$root/packaging/victory-manager.svg" "$pkg/usr/share/icons/hicolor/scalable/apps/io.github.victory_manager.svg"
msgfmt "$root/po/de.po" -o "$pkg/usr/share/locale/de/LC_MESSAGES/victory-manager.mo"
cat > "$pkg/DEBIAN/control" <<EOF
Package: victory-manager
Version: $version
Section: games
Priority: optional
Architecture: $arch
Maintainer: VIctory xmem contributors
Depends: python3, python3-gi, gir1.2-gtk-4.0, xdg-utils
Description: GTK desktop launcher and manager for VIctory xmem
 A localized GTK4 launcher for the VIctory xmem project.
 The game files and project checkout are installed separately.
EOF
chmod 0755 "$pkg/DEBIAN"
dpkg-deb --root-owner-group --build "$pkg" "$root/victory-manager_${version}_${arch}.deb"
