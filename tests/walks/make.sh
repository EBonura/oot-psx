#!/bin/zsh
# usage: tests/walks/make.sh <walk-name> [out-name]   -> tests/journey-<walk-name>-walk.toml from walks/<name>.head.toml + the rehearsed legs + <name>.tail.toml
# Needs data/ (make extract) and a built tools/oot-walk (cargo build --release --manifest-path tools/oot-walk/Cargo.toml).
set -e
H=${0:A:h}; T=${H:h:h}; N=${1:?walk name}
BIN=${OOT_WALK:-$T/tools/oot-walk/target/release/oot-walk}
OOT_ROUTE_DATA=$T/data OOT_LEDGE_BANK=${OOT_LEDGE_BANK:-$T/data/actors/clips.skm} $BIN $H/$N.walk $H/$N.legs.toml
# A walk with a .mid.toml pauses at its "wait 41" step: the mid steps (the pad actions of the section) go in before it.
if [ -f $H/$N.mid.toml ]; then
  { cat $H/$N.head.toml; perl -0pe 's/\n\[\[step\]\]\nlabel = "wait 41".*//s' $H/$N.legs.toml; cat $H/$N.mid.toml; perl -0ne 'print "\n[[step]]\nlabel = \"wait 41\"\n$1" if /\n\[\[step\]\]\nlabel = "wait 41"\n(.*)\z/s' $H/$N.legs.toml; cat $H/$N.tail.toml; } > $T/tests/${2:-journey-$N-walk}.toml
else
  { cat $H/$N.head.toml; cat $H/$N.legs.toml; cat $H/$N.tail.toml; } > $T/tests/${2:-journey-$N-walk}.toml
fi
rm $H/$N.legs.toml
echo "wrote tests/${2:-journey-$N-walk}.toml"
