#!/usr/bin/env bash
# Builds the desktop app and packages it for Ubuntu/Debian with dpkg-deb.
# Tauri's own .deb step is not used: it adds a downloaded GStreamer plugin that this app
# does not need (and whose checksum did not match when this was written).
set -euo pipefail
cd "$(dirname "$0")/../desktop"
npm ci --no-audit --no-fund
npm run build
cd ..
# Same as "tauri build --no-bundle", which fails when the system is out of file watchers.
cargo build --release -p tetherlink --features tauri/custom-protocol
ver=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
root=$(mktemp -d); trap 'rm -rf "$root"' EXIT
chmod 755 "$root"
install -Dm755 target/release/tetherlink "$root/usr/bin/tetherlink"
for s in 32x32 128x128; do
  install -Dm644 "desktop/src-tauri/icons/$s.png" "$root/usr/share/icons/hicolor/$s/apps/tether-link.png"
done
install -Dm644 LICENSE "$root/usr/share/doc/tether-link/copyright"
install -d "$root/usr/share/applications" "$root/DEBIAN"
cat > "$root/usr/share/applications/tether-link.desktop" <<D
[Desktop Entry]
Type=Application
Name=Tether Link
Comment=Texts, notifications and calls from your phone
Exec=tetherlink
Icon=tether-link
Categories=Utility;
StartupWMClass=tetherlink
D
cat > "$root/DEBIAN/control" <<D
Package: tether-link
Version: $ver
Architecture: $(dpkg --print-architecture)
Maintainer: Tether Link contributors
Section: utils
Priority: optional
Depends: libwebkit2gtk-4.1-0, libgtk-3-0t64 | libgtk-3-0, libayatana-appindicator3-1, libdbus-1-3
Description: Texts, notifications and calls from your Android phone
 Local and encrypted; no account and no server.
D
mkdir -p dist
dpkg-deb --root-owner-group --build "$root" "dist/tether-link_${ver}_$(dpkg --print-architecture).deb"
