#!/bin/zsh
# Run one tests/journey-<name>.toml on a qualified build (tools/qualified/build-disc.sh output dir).
#   tools/qualified/run-journey.sh <build-out-dir> <journey-name> <report-dir>
# Rewrites the journey's `symbols` line to the build's publication/game.map (the journeys name
# dist/oot-psx.map). GATE overrides the psoxide-gate executable.
set -e
HERE=${0:A:h}; WT=${HERE:h:h}
B=${1:?build out dir}; NAME=${2:?journey name}; OUT=${3:?report dir}
B=${B:A}; mkdir -p $OUT; OUT=${OUT:A}
GATE=${GATE:-"$($HERE/pinned-emulator.sh)/psoxide-gate"}
T=$OUT/journey-$NAME.toml
sed "s#^symbols = .*#symbols = [\"$B/publication/game.map\"]#" $WT/tests/journey-$NAME.toml > $T
"$GATE" run $T --disc $B/disc/oot-psx.cue --no-hw --out $OUT/$NAME
