#!/usr/bin/env bash
# run-all.sh [seconds]: builds all fuzz targets and runs them side by side, each
# for that time (default 60). Fails if one of them finds something; the input
# is then in artifacts/<target>/. Needs nightly and cargo-fuzz.
set -euo pipefail
cd "$(dirname "$0")"
seconds=${1:-60}
# The prebuilt cargo-fuzz is a musl binary and would default to the musl
# target, which the address sanitizer does not support.
target=x86_64-unknown-linux-gnu
logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT

cargo +nightly fuzz build --target "$target"
mapfile -t names < <(cargo +nightly fuzz list)
pids=()
for name in "${names[@]}"; do
    mkdir -p "corpus/$name" "seeds/$name"
    cargo +nightly fuzz run --target "$target" "$name" "corpus/$name" "seeds/$name" \
        -- -max_total_time="$seconds" >"$logs/$name" 2>&1 &
    pids+=($!)
done

failed=0
for i in "${!names[@]}"; do
    if wait "${pids[$i]}"; then
        echo "ok      ${names[$i]}: $(grep -a '^Done' "$logs/${names[$i]}" || true)"
    else
        failed=1
        echo "FAILED  ${names[$i]}"
        tail -n 60 "$logs/${names[$i]}"
    fi
done
exit "$failed"
