#!/usr/bin/env bash
#
# Character-model check: capture every skeleton the PS1 `modeltest` scene shows
# (front / left / back / top) with the headless PSoXide emulator and lay the
# captures under the extractor's host reference sheets (`data/preview/*.png`,
# written by `make extract`), one comparison PNG per model.
#
#   row 0  reference: N64-truth textures + N.L lighting   (what it SHOULD look like)
#   row 1  reference: cooked PS1 textures + baked shade   (what the PS1 is GIVEN)
#   row 2  PS1 capture through room::render_skeleton      (what the PS1 DRAWS)
#
# A defect in rows 0+1 is extraction; row 1 only is texture cook / shade bake;
# row 2 only is the runtime renderer.
#
# Usage:
#   tools/modelcheck.sh [outdir]          (default /tmp/oot-agent-models/check)
# Env:
#   MODELS="0 1 2"   subset of model indices (CROSS cycle order, see below)
#   VIEWS="0 1 2 3"  subset of view presets (SQUARE cycle order)
#   JOBS=4           parallel emulator runs
#   NOBUILD=1        reuse the existing modeltest disc
#   HIRES=1          also dump a 4x internal-resolution FRONT view per model
#
# Model order (game/src/main.rs MT_SKELS): 0 child Link, 1 adult Link,
# 2 Kokiri boy, 3 Kokiri girl, 4 Zelda rider, 5 Impa rider, 6 Ganondorf rider.
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="${1:-/tmp/oot-agent-models/check}"
mkdir -p "$out"
# The emulator lives in its own repo (EBonura/PSoXide-emulator): build its
# frontend there (cargo build -p frontend --release); override with PSX_FRONTEND.
FE="${PSX_FRONTEND:-$HOME/Desktop/repos/PSoXide-emulator/target/release/frontend}"
disc="$out/mt.cue"
names=(child_link adult_link kokiri_boy kokiri_girl zelda_rider impa_rider ganondorf_rider)
MODELS="${MODELS:-0 1 2 3 4 5 6}"
VIEWS="${VIEWS:-0 1 2 3}"
JOBS="${JOBS:-4}"

if [ ! -x "$FE" ]; then
  echo "frontend not found: $FE (set PSX_FRONTEND)" >&2
  exit 1
fi

# Image steps (ppm -> png, the comparison sheets) are warpcheck subcommands.
WC="$repo/tools/warpcheck/target/release/warpcheck"
[ -x "$WC" ] || (cd "$repo/tools/warpcheck" && cargo build --release -q)

if [ -z "${NOBUILD:-}" ]; then
  (cd "$repo/game" && cargo build --release --features modeltest 2>&1 | grep -E "^error" -A 6 || true)
  (cd "$repo/.psoxide/tools/mkisopsx" && cargo run --release -q -- \
      --exe "$repo/game/target/mipsel-sony-psx/release/oot-psx.exe" \
      --out "$out/mt.bin" --volume OOTMDL >/dev/null)
fi

# One capture: model m (m CROSS presses), view v (v SQUARE presses). Presses
# are spaced 100 route ticks apart from tick 150; 340M steps covers ~1400 ticks.
capture() {
  local m="$1" v="$2"
  local pulses="" t=150 i
  for ((i = 0; i < m; i++)); do pulses+="${pulses:+,}0x4000@${t}+8"; t=$((t + 100)); done
  for ((i = 0; i < v; i++)); do pulses+="${pulses:+,}0x8000@${t}+8"; t=$((t + 100)); done
  local ppm="$out/ps1_${names[$m]}_v${v}.ppm"
  "$FE" launch --path "$disc" --steps 340000000 ${pulses:+--pad-pulses "$pulses"} \
      --dump-display "$ppm" >/dev/null 2>&1
  "$WC" topng "$ppm"
  rm -f "$ppm"
}
export -f capture
export FE disc out WC
export names_str="${names[*]}"

jobs=()
for m in $MODELS; do
  for v in $VIEWS; do jobs+=("$m $v"); done
done
printf '%s\n' "${jobs[@]}" | xargs -P "$JOBS" -I{} bash -c 'set -- {}; names=($names_str); capture "$1" "$2"'

# Optional 4x internal-resolution FRONT view (motion-free, best for texture /
# shade judgement). The live sim never exits on its own: --steps caps it.
if [ -n "${HIRES:-}" ]; then
  for m in $MODELS; do
    pulses="" ; t=150
    for ((i = 0; i < m; i++)); do pulses+="${pulses:+,}0x4000@${t}+8"; t=$((t + 100)); done
    d="$out/hires_${names[$m]}"
    rm -rf "$d"; mkdir -p "$d"
    "$FE" launch --path "$disc" --steps 340000000 ${pulses:+--pad-pulses "$pulses"} \
        --live-sim-dump "$d" --live-sim-scale 4 --live-sim-cycles 30000000 \
        --live-sim-from 600000000 --live-sim-frames 1 >/dev/null 2>&1 || true
    rm -f "$d/batches.bin"
    for f in "$d"/*.ppm; do
      [ -f "$f" ] && "$WC" topng "$f" && rm -f "$f"
    done
  done
fi

# Compose: preview rows (2560 x 480 each) + PS1 row (4 x 320x240 upscaled 2x).
"$WC" modelsheet "$out" "$repo/data/preview" $MODELS
