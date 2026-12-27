#!/usr/bin/env bash
# Tells every openPrax that looks for new versions about a published release
# (ADR-015). For the maintainer who holds the release key; run it on your own
# computer after publishing the release on GitHub.
#
# Usage: packaging/publish-update.sh v0.2.0 "Ein Satz, was neu ist." [--security]
#
# Needs gh (signed in) and rsign (cargo install rsign2). The secret key is
# expected where `rsign generate` puts it, or in OPENPRAX_RELEASE_KEY.
set -euo pipefail

tag="$1"
summary="$2"
security="${3:-}"
repo=f0ld/openPrax
root="$(cd "$(dirname "$0")/.." && pwd)"
PATH="$PATH:$HOME/.cargo/bin" # where cargo puts rsign
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

if [ "$(gh release view "$tag" -R "$repo" --json isDraft -q .isDraft)" != false ]; then
  echo "$tag is not published yet" >&2
  exit 1
fi

echo "Downloading the packages of $tag …"
gh release download "$tag" -R "$repo" -D "$work/packages"

git clone -q --depth 1 "https://github.com/$repo.git" "$work/notice"
cd "$work/notice"
if git fetch -q --depth 1 origin updates 2>/dev/null; then
  git switch -q -c updates FETCH_HEAD
else
  git switch -q --orphan updates
fi

(cd "$root" && cargo xtask update-notice "${tag#v}" --packages "$work/packages" \
  --summary "$summary" ${security:+"$security"} --out "$work/notice/update.json")
cat update.json

echo "Signing. rsign asks for the password of the release key."
rsign sign ${OPENPRAX_RELEASE_KEY:+-s "$OPENPRAX_RELEASE_KEY"} \
  -t "openPrax update.json" -x update.json.minisig update.json
(cd "$root" && cargo xtask check-notice "$work/notice/update.json")

read -r -p "Tell every openPrax about $tag now? [y/N] " answer
[ "$answer" = y ] || exit 1
git add update.json update.json.minisig
git -c user.name="openPrax" -c user.email="noreply@github.com" commit -qm "$tag"
git push -q origin updates
echo "Done. openPrax finds $tag at its next search."
