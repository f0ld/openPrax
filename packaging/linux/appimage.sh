#!/usr/bin/env bash
# Builds openprax-<version>-<arch>.AppImage from the release binaries (P3-13).
# Usage: packaging/linux/appimage.sh <version> [out-dir]
# Needs `appimagetool` in PATH, or APPIMAGETOOL pointing to it. Libraries
# come from the host system, as with the .deb; build on the oldest
# supported distribution so glibc is old enough.
set -euo pipefail

version="$1"
out="${2:-.}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
arch="$(uname -m)"
appdir="$(mktemp -d)/openPrax.AppDir"

install -Dm755 "$root/target/release/openprax" "$appdir/usr/bin/openprax"
install -Dm755 "$root/target/release/openprax-cli" "$appdir/usr/bin/openprax-cli"
install -Dm644 "$root/packaging/linux/org.openprax.openPrax.desktop" \
  "$appdir/usr/share/applications/org.openprax.openPrax.desktop"
install -Dm644 "$root/packaging/linux/org.openprax.openPrax.metainfo.xml" \
  "$appdir/usr/share/metainfo/org.openprax.openPrax.appdata.xml"
install -Dm644 "$root/packaging/icons/openprax.svg" \
  "$appdir/usr/share/icons/hicolor/scalable/apps/org.openprax.openPrax.svg"
install -Dm644 "$root/packaging/icons/openprax-256.png" \
  "$appdir/usr/share/icons/hicolor/256x256/apps/org.openprax.openPrax.png"
# appimagetool takes the desktop entry and icon from the top of the AppDir.
ln -s usr/share/applications/org.openprax.openPrax.desktop "$appdir/org.openprax.openPrax.desktop"
ln -s usr/share/icons/hicolor/256x256/apps/org.openprax.openPrax.png "$appdir/org.openprax.openPrax.png"
ln -s org.openprax.openPrax.png "$appdir/.DirIcon"
ln -s usr/bin/openprax "$appdir/AppRun"

mkdir -p "$out"
ARCH="$arch" "${APPIMAGETOOL:-appimagetool}" --no-appstream "$appdir" \
  "$out/openprax-$version-linux-$arch.AppImage"
