#!/bin/sh
# The shipping New Game gate is the strict journey: title and file select,
# every prologue beat, then Kokiri gameplay and a walk. CPU and hardware frames
# at 1x and 3x are checked at every checkpoint. Keep this entry point for
# callers of `make newgame-gate`; do not maintain a second release definition.
#
# Usage: tools/newgame-gate.sh [disc.cue]
#   GATE        psoxide-gate executable (default: psoxide-gate on PATH)
#   GOLDEN_DIR  optional reviewed golden directory
#   OUT         report directory (default: a fresh temp directory)
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
disc=${1:-$here/dist/oot-psx.cue}
gate=${GATE:-psoxide-gate}
out=${OUT:-$(mktemp -d "${TMPDIR:-/tmp}/oot-newgame-gate.XXXXXX")}

[ -f "$disc" ] || { echo "newgame-gate: no disc at $disc" >&2; exit 2; }
command -v "$gate" >/dev/null 2>&1 || { echo "newgame-gate: no gate at $gate (set GATE)" >&2; exit 2; }

if [ -n "${GOLDEN_DIR:-}" ]; then
  exec "$gate" run "$here/tests/journey.toml" --disc "$disc" --golden-dir "$GOLDEN_DIR" --strict --out "$out"
fi
exec "$gate" run "$here/tests/journey.toml" --disc "$disc" --strict --out "$out"
