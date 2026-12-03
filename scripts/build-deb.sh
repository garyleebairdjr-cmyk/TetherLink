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
for s in 32x32 64x64 128x128 256x256 512x512; do
  install -Dm644 "desktop/src-tauri/icons/$s.png" "$root/usr/share/icons/hicolor/$s/apps/tether-link.png"
done
install -Dm644 LICENSE "$root/usr/share/doc/tether-link/copyright"
install -Dm644 desktop/src-tauri/icons/icon.svg "$root/usr/share/icons/hicolor/scalable/apps/tether-link.svg"
install -Dm755 packaging/linux/firewall "$root/usr/lib/tether-link/firewall"
install -Dm644 packaging/linux/link.tether.firewall.policy "$root/usr/share/polkit-1/actions/link.tether.firewall.policy"
install -d "$root/usr/share/applications" "$root/DEBIAN"
install -m755 packaging/linux/{config,postinst,prerm,postrm} "$root/DEBIAN/"
install -m644 packaging/linux/templates "$root/DEBIAN/templates"
cat > "$root/usr/share/applications/tether-link.desktop" <<D
[Desktop Entry]
Type=Application
Name=Tether Link
Comment=Texts, notifications and calls from your phone
Exec=tetherlink
Icon=tether-link
Categories=Network;InstantMessaging;Utility;
StartupWMClass=tetherlink
Actions=quit;

[Desktop Action quit]
Name=Quit Tether Link
Exec=tetherlink --quit
D
cat > "$root/DEBIAN/control" <<D
Package: tether-link
Version: $ver
Architecture: $(dpkg --print-architecture)
Maintainer: Tether Link contributors
Section: utils
Priority: optional
Depends: debconf (>= 0.5) | debconf-2.0, libwebkit2gtk-4.1-0, libgtk-3-0t64 | libgtk-3-0, libayatana-appindicator3-1, libdbus-1-3, libpulse0
Recommends: pkexec | policykit-1
Description: Texts, notifications and calls from your Android phone
 Local and encrypted; no account and no server.
D
chmod 644 "$root/usr/share/applications/tether-link.desktop"
mkdir -p dist
rm -f "dist/tether-link_${ver}_$(dpkg --print-architecture).deb"
dpkg-deb --root-owner-group --build "$root" "dist/tether-link_${ver}_$(dpkg --print-architecture).deb"
