#!/bin/zsh
# Collect a fresh PGO profile for pgo/oot.prof from a COLLECT disc.
#   OOT_PGO_COLLECT=1 tools/qualified/build-disc.sh <worktree> <collect-dir>      (twin flags, no profile)
#   tools/qualified/pgo-collect.sh <worktree> <collect-dir> <psoxide-emulator> <work-dir> [min-samples]
# The replay is the cold-boot route to the Kokiri spawn (idle, route ticks 18400..20570) followed by a village walk
# (L1 held, stick legs, ticks 21250..23500), sampled every 61 instructions by the emulator in 30-tick windows.
# The result is <work-dir>/oot.prof: portable names, top-level functions under `min-samples` (default 1000) dropped.
# Why the pruning: a profile with the long tail of barely-sampled functions makes LLVM inline helpers into cold
# overlay code, which grows player_action/collision_engine until the Deku window packing needs another 64 KB window.
set -e
WT=$(cd "${1:?worktree}" && pwd); B=$(cd "${2:?collect build dir}" && pwd); FRONTEND=${3:?psoxide-emulator}; W=${4:?work dir}; MIN=${5:-1000}
mkdir -p $W; W=$(cd $W && pwd)
PGO_BIN=${PGO_BIN:-$W/pgo-target/release/psoxide-pgo}
[ -x $PGO_BIN ] || cargo build -q --release --locked --manifest-path $WT/.psoxide/Cargo.toml -p psoxide-pgo --target-dir $W/pgo-target
MAP=$B/publication/game.map; [ -f $MAP ] || MAP=$B/game.map
GATE=$(awk '$NF=="OOT_GATE_STATE"{print $1; exit}' $MAP); WATCH=$(printf "0x%X" $(( 0x$GATE + 8 )))
PRESS="1400:cross:20,2500:cross:20"; for t in $(seq 6500 150 20500); do PRESS="$PRESS,${t}:cross:6"; done
WALK="21000:l1:200"; t=21200
add() { WALK="$WALK,${t}:l1:$3,${t}:lstick=$1:$3"; t=$((t+$2)); }
add 167/8 150 150; add 55/25 150 150; add 47/31 100 100; add 218/40 250 250; add 30/40 150 150; add 47/31 200 200; add 205/28 300 300
add 128/200 150 150; add 60/20 300 300
rm -f $W/card.mcd
"$FRONTEND" launch --path $B/disc/oot-psx.cue --memcard $W/card.mcd --dualshock-pad --steps 9000000000 \
  --press "$PRESS,$WALK" --route-watch-u32 $WATCH --route-log $W/route.csv --stop-at-poll 9500 \
  --pc-sample-window-log $W/windows.csv --pc-sample-window-ticks 30 --pc-sample-instructions 61 > $W/run.out 2> $W/run.err
awk -F, 'NR>1 && (($1>=18400 && $1<20570) || ($1>=21250 && $1<23500)) {s[$2]+=$3} END{print "pc,samples"; for(p in s) print p","s[p]}' $W/windows.csv > $W/pc.csv
ELF=$B/target/mipsel-sony-psx/release/oot-psx; [ -f $ELF ] || ELF=$ELF.exe
$PGO_BIN $ELF $W/pc.csv $W/raw.prof
$PGO_BIN portable $W/raw.prof $W/portable.prof
perl -e '($min)=(shift); $keep=1; while(<>){ if(/^#/){print;next} if(/^(\S.*):(\d+):(\d+)$/){ $keep = ($2>=$min) } print if $keep }' $MIN $W/portable.prof > $W/oot.prof
echo "wrote $W/oot.prof ($(grep -c '^[^ #]' $W/oot.prof) functions); copy it to pgo/oot.prof and update pgo/README.md"
