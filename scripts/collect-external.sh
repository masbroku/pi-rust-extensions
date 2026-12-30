#!/usr/bin/env bash
# Copies the archives of external extensions from their build artifacts into the release directory.
# It takes only the expected file of each artifact, so a build cannot replace another archive.
set -euo pipefail

if [ $# -ne 3 ]; then
  echo "usage: scripts/collect-external.sh <external.json> <artifacts-dir> <release-dir>" >&2
  exit 2
fi
catalog="$1" artifacts="$2" release="$3"

builds="$(jq -r '.[] | . as $extension | .platforms[] | [$extension.name, $extension.binary, .] | @tsv' "$catalog")"
[ -n "$builds" ] || exit 0
while IFS=$'\t' read -r name binary target; do
  case "$target" in
    *-windows-*) file="$binary-$target.zip" ;;
    *) file="$binary-$target.tar.gz" ;;
  esac
  archive="$artifacts/external-$name-$target/$file"
  [ -f "$archive" ] && [ ! -L "$archive" ] || { echo "collect-external: missing $archive" >&2; exit 1; }
  [ ! -e "$release/$file" ] || { echo "collect-external: $file already exists" >&2; exit 1; }
  cp "$archive" "$release/$file"
done <<< "$builds"
