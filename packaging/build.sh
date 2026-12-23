#!/usr/bin/env bash
# Release build of openprax and openprax-cli for Linux and macOS, with OpenSSL
# compiled in. Two builds of one commit in the same directory with the same
# compilers give identical files (P3-17); the Release workflow checks that.
# Usage: packaging/build.sh [cargo options, e.g. --target aarch64-apple-darwin]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
# OpenSSL writes the build date into the library, unless this is set.
SOURCE_DATE_EPOCH="$(git log -1 --format=%ct)"
export SOURCE_DATE_EPOCH
# Panic messages and debug strings name source files; without the paths of
# the machine that built them.
export RUSTFLAGS="--remap-path-prefix=$root=/openprax --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
exec cargo build --release --locked -p openprax-ui -p openprax-cli \
  --features openprax-store/vendored-openssl "$@"
