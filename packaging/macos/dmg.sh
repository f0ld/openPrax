#!/usr/bin/env bash
# Builds openprax-<version>-macos-universal.dmg from the release binaries of
# both architectures (P3-15): openPrax.app with icon, a link to "Programme"
# and the German guides. Runs on macOS only.
# Usage: packaging/macos/dmg.sh <version> [out-dir]
set -euo pipefail

version="$1"
out="${2:-.}"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
stage="$work/openPrax"
app="$stage/openPrax.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$out"

for bin in openprax openprax-cli; do
  lipo -create -output "$app/Contents/MacOS/$bin" \
    "$root/target/aarch64-apple-darwin/release/$bin" \
    "$root/target/x86_64-apple-darwin/release/$bin"
done

# Bundle versions are numbers only; the full one comes from Cargo.toml.
cargo_version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -1)"
sed -e "s/@NUMBER@/${cargo_version%%[-+]*}/g" -e "s/@VERSION@/$cargo_version/g" \
  "$here/Info.plist" > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

iconset="$work/openPrax.iconset"
mkdir "$iconset"
for size in 16 32 128 256 512; do
  sips -z $size $size "$root/packaging/icons/openprax-macos-1024.png" \
    --out "$iconset/icon_${size}x${size}.png" > /dev/null
  sips -z $((size * 2)) $((size * 2)) "$root/packaging/icons/openprax-macos-1024.png" \
    --out "$iconset/icon_${size}x${size}@2x.png" > /dev/null
done
iconutil -c icns -o "$app/Contents/Resources/openPrax.icns" "$iconset"

# Ad-hoc signature over the whole bundle, no identity (that is P3-16). With
# only the linker's signature on the program itself, macOS may call the
# download "damaged" instead of offering to open it anyway.
codesign --force --sign - "$app/Contents/MacOS/openprax-cli"
codesign --force --sign - "$app"
codesign --verify --strict --deep "$app"

ln -s /Applications "$stage/Programme"
cp "$root/LICENSE" "$stage/LICENSE.txt"
cp "$root/docs/schnellstart.md" "$root/docs/bekannte-probleme.md" "$root/CHANGELOG.md" "$stage/"

hdiutil create -volname "openPrax" -srcfolder "$stage" -format UDZO -fs HFS+ -ov \
  "$out/openprax-$version-macos-universal.dmg"
