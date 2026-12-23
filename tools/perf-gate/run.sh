#!/bin/zsh
# Per-commit spawn frame-rate gate.
#   tools/perf-gate/run.sh <disc.cue> <game.map> [--update]
# Boots the disc headless, presses A through the New Game opening (it waits for A on every dialogue
# page), idles at the Kokiri spawn and measures the presented frame rate over a fixed window
# (see src/main.rs), plus the simulation ticks per second. Fails when either is more than 5% below
# tools/perf-gate/baseline.txt.
# FRONTEND overrides the retained headless emulator.
set -e
HERE=${0:A:h}
DISC=${1:?disc .cue}; MAP=${2:?game.map of the same build}; MODE=${3:-}
# The gameplay tick counter (OOT_GATE_STATE+8) rides along in the route log.
GATE=$(awk '$NF=="OOT_GATE_STATE"{print $1; exit}' $MAP)
[ -n "$GATE" ] || { echo "OOT_GATE_STATE not in $MAP"; exit 2; }
WATCH=$(printf "0x%X" $(( 0x$GATE + 8 )))
FRONTEND=${FRONTEND:-"$($HERE/../qualified/pinned-emulator.sh)/frontend"}
WORK=${WORK:-$(mktemp -d)}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$WORK/target}
cargo build -q --release --manifest-path $HERE/Cargo.toml
# The title (its first press shows the logo, the second leaves), File 1, the name entry (four letters, START, END), File 1 and Yes, then A every 150 ticks (extra presses are
# ignored).
PRESS="1400:cross:20,1550:cross:20,2500:cross:20,2800:cross:6,2950:cross:6,3100:cross:6,3250:cross:6,3400:start:6,3600:cross:6,3900:cross:6,4200:cross:6"
for t in $(seq 8200 150 41700); do PRESS="$PRESS,${t}:cross:6"; done
rm -f $WORK/card.mcd
"$FRONTEND" launch --path "$DISC" --memcard $WORK/card.mcd --dualshock-pad --steps 9000000000 \
  --press "$PRESS" --route-watch-u32 $WATCH --route-log $WORK/route.csv --stop-at-poll 9700 > $WORK/run.out 2> $WORK/run.err
"$CARGO_TARGET_DIR/release/perf-gate" $WORK/route.csv $HERE/baseline.txt $MODE
