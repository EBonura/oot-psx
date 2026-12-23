#!/bin/zsh
# Run a tick-denominated tests/journey-<name>.toml on a gatelock build (tools/qualified/build-disc.sh with
# OOT_FEATURES containing gatelock). The route is expanded for the build's frame length first, then played.
#   tools/qualified/run-lock-journey.sh <build-out-dir> <journey-name> <report-dir>
# GATE overrides the psoxide-gate executable. The gate's output (with the guest's `GL` trace lines on a
# gatetrace build) goes to stdout; redirect it to a file to compare builds with `gate-lock diff`.
set -e
HERE=${0:A:h}; WT=${HERE:h:h}
B=${1:?build out dir}; NAME=${2:?journey name}; OUT=${3:?report dir}
B=${B:A}; mkdir -p $OUT; OUT=${OUT:A}
[ -f $B/gate-period ] || { echo "$B is not a gatelock build (no gate-period)"; exit 2; }
PERIOD=$(cat $B/gate-period)
GATE=${GATE:-"$($HERE/pinned-emulator.sh)/psoxide-gate"}
if [[ -z ${GATELOCK:-} ]]; then
    GATELOCK=$B/gate-lock-target/release/gate-lock
    cargo build -q --release --manifest-path $WT/tools/gate-lock/Cargo.toml --target-dir $B/gate-lock-target
fi
T=$OUT/journey-$NAME.toml
$GATELOCK expand $WT/tests/journey-$NAME.toml $T.expanded $PERIOD
sed "s#^symbols = .*#symbols = [\"$B/publication/game.map\"]#" $T.expanded > $T
# A build with the `vramcheck` feature also has the VRAM ledger asserted at the end of the journey.
[ ! -f $B/vramcheck ] || cat $WT/tests/vram-ledger-asserts.toml >> $T
rm $T.expanded
"$GATE" run $T --disc $B/disc/oot-psx.cue --no-hw --out $OUT/$NAME
