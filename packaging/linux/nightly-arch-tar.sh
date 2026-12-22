#!/usr/bin/env bash
# Stage the Craft Anything Nightly-only handoff for the Arch packager.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
source_tree="$1"
work="$2"
destination="$3"
basename="$4"
stage="$work/$basename"

mkdir -p "$work"
cp -R "$source_tree" "$stage"
mkdir "$stage/bin/.craft-anything-nightly"
mv "$stage/bin/craft-anything" "$stage/bin/.craft-anything-nightly/craft-anything"
cp "$here/nightly-arch-launch.sh" "$stage/bin/craft-anything"
chmod 755 "$stage/bin/craft-anything"
tar -C "$work" -czf "$destination/$basename.tar.gz" "$basename"
echo "wrote $destination/$basename.tar.gz"
