#!/bin/zsh
# Rebuild the 3D models (crates/client/src/models/*.glb) from the Blender scripts in art/.
#
#   scripts/build-art.sh                  # all models
#   scripts/build-art.sh gunship,tank     # just these
#   PREVIEW=1 scripts/build-art.sh tank   # also render previews to target/art-preview/
#
# Needs Blender (set BLENDER if it isn't in /Applications or on PATH). The .glb files are
# committed, so building the game doesn't need Blender.
set -eu
cd "$(dirname "$0")/.."
BLENDER=${BLENDER:-$(command -v blender || echo /Applications/Blender.app/Contents/MacOS/Blender)}
mkdir -p target/art
cargo run -q -p shared --example dump_specs > target/art/specs.json
args=(--specs target/art/specs.json --out crates/client/src/models)
[ -n "${1:-}" ] && args+=(--only $1)
[ -n "${PREVIEW:-}" ] && args+=(--preview target/art-preview)
"$BLENDER" --background --factory-startup --python art/build.py -- $args 2>&1 \
  | grep -E "EXPORTED|Error|Traceback|line [0-9]+|Saved:" | grep -v "^Fra:"
