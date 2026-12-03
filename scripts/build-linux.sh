#!/usr/bin/env bash
# All three Linux packages: dist/*.deb, then the AppImage and .rpm in target/release/bundle/.
set -euo pipefail
cd "$(dirname "$0")/.."
# Packages copy file modes: keep everything they ship writable by its owner only.
umask 022
chmod -R go-w desktop/src-tauri/icons packaging/linux
scripts/build-deb.sh
(cd desktop && npx tauri build --bundles appimage,rpm)
ls -l dist/*.deb target/release/bundle/appimage/*.AppImage target/release/bundle/rpm/*.rpm
