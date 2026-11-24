#!/usr/bin/env bash
# Checks out celestia-rs at the pinned revision into ./celestia-rs and applies
# the patches the SP1 program needs (patches/celestia-rs/*.patch) until they
# are upstream.
set -euo pipefail

CELESTIA_RS_REPO="${CELESTIA_RS_REPO:-https://github.com/celestiaorg/celestia-rs}"
CELESTIA_RS_REV="4d84c7ce159ac07d0c4d79df1552274fde9f9368"

root="$(cd "$(dirname "$0")/.." && pwd)"
dir="$root/celestia-rs"

if [ -e "$dir/.git" ]; then
  echo "celestia-rs already checked out at $dir"
  exit 0
fi

git clone --quiet "$CELESTIA_RS_REPO" "$dir"
git -C "$dir" checkout --quiet "$CELESTIA_RS_REV"
git -C "$dir" -c user.name=sp1-celestia-stf -c user.email=sp1-celestia-stf@localhost \
  am --quiet "$root"/patches/celestia-rs/*.patch
echo "celestia-rs $CELESTIA_RS_REV + $(ls "$root"/patches/celestia-rs/*.patch | wc -l) patch(es) at $dir"
