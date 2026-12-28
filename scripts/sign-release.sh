#!/usr/bin/env bash
# Sign a draft release on YOUR machine and publish it: scripts/sign-release.sh v0.5.0
# Needs `gh` (logged in) and `minisign`. The secret key must never reach GitHub.
set -euo pipefail

TAG="${1:?usage: scripts/sign-release.sh vX.Y.Z}"
KEY="${MINISIGN_KEY:-$HOME/.minisign/rustyrar.key}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
cd "$ROOT"

gh release download "$TAG" --dir "$WORK"
(cd "$WORK" && sha256sum --check SHA256SUMS.txt)
minisign -S -s "$KEY" -m "$WORK/SHA256SUMS.txt" -t "RustyRAR $TAG"
minisign -V -p crates/rustyrar-native/minisign.pub -m "$WORK/SHA256SUMS.txt"

read -r -p "Publish $TAG? [y/N] " answer
[[ "$answer" == "y" ]] || exit 1
gh release upload "$TAG" "$WORK/SHA256SUMS.txt.minisig" --clobber
gh release edit "$TAG" --draft=false --latest
