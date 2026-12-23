#!/usr/bin/env bash
# CycloneDX bill of materials for openprax and openprax-cli, all platforms in
# one file each (P3-17).
# Usage: packaging/sbom.sh <version> [out-dir]
# Needs `cargo-cyclonedx` 0.5 and `jq`.
set -euo pipefail

version="$1"
out="${2:-.}"
root="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p "$out"
cd "$root"
SOURCE_DATE_EPOCH="$(git log -1 --format=%ct)"
export SOURCE_DATE_EPOCH

# It writes next to every Cargo.toml.
trap 'rm -f crates/*/*_bin.cdx.json xtask/*_bin.cdx.json' EXIT
cargo cyclonedx -q --manifest-path crates/openprax-ui/Cargo.toml --format json \
  --spec-version 1.5 --target all --describe binaries \
  --features openprax-store/vendored-openssl

# OpenSSL and SQLCipher are C code inside Rust crates. cargo-cyclonedx knows
# only the crates, so a scanner would miss an advisory for either library.
# dependency_version <crate> <dependency>: the version this crate really uses.
dependency_version() {
  cargo metadata --format-version 1 --locked --features openprax-store/vendored-openssl |
    jq -er --arg c "$1" --arg d "$2" '
      (.packages | map({key: .id, value: .}) | from_entries) as $p
      | [.resolve.nodes[] | select($p[.id].name == $c) | .dependencies[] | $p[.]
         | select(.name == $d) | .version]
      | if length == 1 then .[0] else error("\($c) -> \($d): not exactly one version") end'
}
# 400.1.0+4.1.0
openssl="$(dependency_version openssl-sys openssl-src)"
openssl="${openssl#*+}"
# 421.0.0+sqlcipher-4.21.0-sqlite-3.54.1-libtomcrypt-1.18.2
[[ "$(dependency_version libsqlite3-sys sqlcipher-src)" =~ sqlcipher-([0-9.]+)-sqlite-([0-9.]+) ]]
sqlcipher="${BASH_REMATCH[1]}"
sqlite="${BASH_REMATCH[2]}"
[[ "$openssl" =~ ^[0-9.]+$ ]]

for bom in crates/openprax-ui/openprax_bin:openprax crates/openprax-cli/openprax-cli_bin:openprax-cli; do
  jq --arg openssl "$openssl" --arg sqlcipher "$sqlcipher" --arg sqlite "$sqlite" '
    def c($name; $v; $licence; $vendor; $product): {
      type: "library", "bom-ref": "bundled:\($name)@\($v)", name: $name, version: $v,
      scope: "required", licenses: [{expression: $licence}],
      cpe: "cpe:2.3:a:\($vendor):\($product):\($v):*:*:*:*:*:*:*",
      purl: "pkg:generic/\($name | ascii_downcase)@\($v)",
    };
    .components += [
      c("OpenSSL"; $openssl; "Apache-2.0"; "openssl"; "openssl"),
      c("SQLCipher"; $sqlcipher; "BSD-3-Clause"; "zetetic"; "sqlcipher"),
      c("SQLite"; $sqlite; "blessing"; "sqlite"; "sqlite")
    ]' "${bom%:*}.cdx.json" |
    sed "s|path+file://$root/|path+file:///|g" > "$out/${bom#*:}-$version-sbom.cdx.json"
done
