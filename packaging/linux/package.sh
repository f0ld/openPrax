#!/usr/bin/env bash
# Archive, .deb and AppImage from the release binaries (P3-13, P3-18), for the
# architecture it runs on.
# Usage: packaging/linux/package.sh <version> [out-dir]
# Needs `cargo-deb`; downloads appimagetool and checks its hash.
set -euo pipefail

version="$1"
mkdir -p "${2:-.}"
out="$(cd "${2:-.}" && pwd)"
root="$(cd "$(dirname "$0")/../.." && pwd)"
arch="$(uname -m)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$root"

dir="$work/openprax-$version-linux-$arch"
mkdir "$dir"
cp target/release/openprax target/release/openprax-cli LICENSE README.md CHANGELOG.md \
  docs/schnellstart.md docs/bekannte-probleme.md "$dir/"
tar czf "$out/openprax-$version-linux-$arch.tar.gz" -C "$work" "$(basename "$dir")"

cargo deb -p openprax-ui --no-build -o "$out/"

case "$arch" in
  x86_64) sum=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 ;;
  aarch64) sum=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158 ;;
  *) echo "no AppImage for $arch" >&2; exit 1 ;;
esac
curl -sSfL -o "$work/appimagetool" \
  "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$arch.AppImage"
echo "$sum  $work/appimagetool" | sha256sum -c
chmod +x "$work/appimagetool"
APPIMAGE_EXTRACT_AND_RUN=1 APPIMAGETOOL="$work/appimagetool" \
  packaging/linux/appimage.sh "$version" "$out"
