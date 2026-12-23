#!/bin/zsh
# ONE COMMAND: qualified OoT guest build (raw development link -> publication -> guards -> capacity -> pack -> disc).
#   tools/qualified/build-disc.sh <worktree> <out-dir>
# Why not `make build`/`psoxide-pgo apply`: apply links a plain binary through the game's own layout, and OoT's layout cuts
# its owner images out of one raw ELF (the layout checks "LMA changed" fail on the plain-binary link, and the twin overflows
# the image without OOT_LAYOUT_RELAX); the executable therefore gets its gate receipt from `psx-gate --receipt` (step 5b),
# the documented route for a build that does not run apply. (The PC16 fixup that an older note named, a conditional branch in
# run_game reaching past 128 KB, did not occur when apply was tried on the current SDK and toolchain: the compile finished and
# the link failed on the layout; run_game is 63 KB here.) The qualified path applies the committed profile and takes ONE raw link of the final
# ELF (PSOXIDE_LINK_ELF=1, emit-relocs), and every owner image + call root is extracted from that SAME ELF.
# Env overrides: MKISOPSX_BIN (default: built from the pinned .psoxide), TOOLS (a prebuilt, hash-listed directory of the SDK packer and guard tools; default: built from the pinned .psoxide), OOT_FEATURES (cargo features, e.g. emulator-telemetry for capture builds), OOT_GATE_PERIOD (gatelock frame length in VBlanks), TL_GEOM / TL_CURVE (chest-light chunks), MKISOPSX_BIN.
set -e
WT=$(cd "${1:?worktree}" && pwd); OUT=${2:?out-dir}; mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd)
HERE=$WT/tools/qualified
$WT/tools/qualified/decomp-pin.sh check
$WT/tools/qualified/cooked-data.sh check
TL_GEOM=${TL_GEOM:-$WT/data/actors/chest_light.prm}; TL_CURVE=${TL_CURVE:-$WT/data/actors/chest_light.ocvl}
MKISOPSX_BIN=${MKISOPSX_BIN:-$WT/.psoxide/target/release/mkisopsx}
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-3} CARGO_INCREMENTAL=0
# The packer and guard tools come from the SDK revision in components.lock.json, so a repin can never mix an old
# packer with a new runtime (veneers, the trampoline reservation and cache-gate exist only in newer tools). They
# build once per hydrated .psoxide; the staged copy is hash-listed for prepare_plan.py and run_guards.py.
if [ -z "${TOOLS:-}" ]; then
  TOOLS=$OUT/sdk-tools; rm -rf $TOOLS; mkdir -p $TOOLS
  ( cd $WT && cargo build -q --release --manifest-path $WT/.psoxide/Cargo.toml -p psoxide-hazard --bins --target-dir $WT/.psoxide/target ) || { echo "SDK tools build failed"; exit 1; }
  for tool in overlay-compose overlay-package hazard-patch hazard-scan stack-guard cache-gate inline-gate psx-gate; do cp $WT/.psoxide/target/release/$tool $TOOLS/$tool; done
  ( cd $TOOLS; first=1; printf '{'; for tool in *; do [ $first = 1 ] || printf ','; first=0; printf '"%s":"%s"' $tool $(shasum -a 256 $tool | cut -d' ' -f1); done; printf '}\n' ) > $OUT/sdk-tools.json; mv $OUT/sdk-tools.json $TOOLS/SHA256.json
fi
[ $(df -Pk "$OUT" | tail -1 | awk '{print $4}') -gt 7340032 ] || { echo "less than 7 GB free"; exit 2; }
SRC=$(git -C $WT rev-parse HEAD 2>/dev/null || echo unknown)
echo "== 0 source guard (no i64/u64/i128/u128/f32/f64 outside tests; psx_math::Wide is the only wide arithmetic)"; sh $HERE/../check-no64.sh
# A panic is a BREAK at the faulting instruction (-Cpanic=immediate-abort): core::fmt, the panic Location records and
# their file names stay out of the image, and psx-rt's exception handler records Cause/EPC/BadVAddr
# (__psx_rt_fault_*; `psoxide-size faults` reads them from a RAM dump). PSOXIDE_PANIC_MESSAGES=1 restores the
# formatted panic. `--config` appends to the build.rustflags in game/.cargo/config.toml (-Zfmt-debug=none
# lives there).
PANIC_FLAGS=()
if [ -z "${PSOXIDE_PANIC_MESSAGES:-}" ] || [ "$PSOXIDE_PANIC_MESSAGES" = 0 ]; then PANIC_FLAGS=(-Zunstable-options -Cpanic=immediate-abort); fi
# The delay-slot and load-delay flags every game shares, as the pinned SDK defines them ("-Cflag","-Cflag"). The hazards
# they expose are rerouted and proven absent by hazard-patch / hazard-scan (run_guards.py).
SLOT_FLAGS=($(sed -n 's/^PSX_DELAY_SLOT_FLAGS := //p' $WT/.psoxide/tools/sdk-examples.mk | tr -d '"' | tr ',' '\n'))
[ ${#SLOT_FLAGS} -gt 0 ] || { echo "PSX_DELAY_SLOT_FLAGS is not in the pinned SDK (tools/sdk-examples.mk)"; exit 1; }
# Crate identity that does not depend on where the checkout is. Cargo hashes the absolute path of the SDK path
# dependencies (../.psoxide is outside the game/ workspace root), rustc turns that hash into every crate's symbol
# disambiguator, and the item order follows: the same tree in two directories gave exes that differ in 85,544 bytes
# and a walk window that moved 0.6%. psoxide-rustc (SDK tools/psoxide-pgo) replaces the one value with a hash of the
# crate's name, features and root-relative path, for the guest compiles only. PSOXIDE_RUSTC names a prebuilt binary.
REPRO_RUSTC=${PSOXIDE_RUSTC:-}
if [ -z "$REPRO_RUSTC" ] && [ -f $WT/.psoxide/tools/psoxide-pgo/src/bin/psoxide-rustc.rs ]; then
  cargo build -q --release --locked --manifest-path $WT/.psoxide/Cargo.toml -p psoxide-pgo --bin psoxide-rustc --target-dir $OUT/pgo-target || { echo "psoxide-rustc build failed"; exit 1; }
  REPRO_RUSTC=$OUT/pgo-target/release/psoxide-rustc
fi
[ -x "$REPRO_RUSTC" ] || echo "WARNING: the pinned SDK has no psoxide-rustc: this build's layout depends on the checkout path"
# Optional guest-only inlining experiment. Keep the SDK and build scripts on
# their normal settings. The full slotkit,castgear fit trial used 65 without
# PGO. Apply the same threshold to the profile twin and final guest.
guest_args=()
if [[ -n "${OOT_INLINE_THRESHOLD:-}" ]]; then
  [[ $OOT_INLINE_THRESHOLD == <-> ]] || { echo "OOT_INLINE_THRESHOLD must be a non-negative integer" >&2; exit 1; }
  guest_args+=("-Cllvm-args=-inline-threshold=$OOT_INLINE_THRESHOLD")
  echo "guest LLVM inline threshold $OOT_INLINE_THRESHOLD"
fi
# One raw development link of the final ELF: link_elf <target-dir> <link-map> [extra rustflags...]
link_elf() {
  local tdir=$1 map=$2; shift 2
  local flags=("${SLOT_FLAGS[@]}" "${PANIC_FLAGS[@]}" "$@") cfg=() joined="" repro=()
  for f in "${flags[@]}"; do joined="${joined:+$joined,}\"$f\""; done
  [ -n "$joined" ] && cfg=(--config "build.rustflags=[$joined]")
  [ -x "$REPRO_RUSTC" ] && repro=(RUSTC_WRAPPER=$REPRO_RUSTC PSOXIDE_REPRO_ROOT=$WT PSOXIDE_REPRO_INNER=${RUSTC_WRAPPER:-})
  ( cd $WT/game && PSOXIDE_LINK_ELF=1 OOT_LINK_MAP=$map env ${LINK_RELAX:+OOT_LAYOUT_RELAX=1} ${repro[@]} cargo rustc --release "${cfg[@]}" ${OOT_FEATURES:+--features} ${OOT_FEATURES} --target-dir $tdir -j$CARGO_BUILD_JOBS -- "${guest_args[@]}" 2>&1 | grep -v "MIPS-I support" | grep "^error\|Finished\|rust-lld" )
}
# The ELF twin only supplies symbols to rebind the profile onto: it is never run, so its link may overflow the
# RAM image bound (LINK_RELAX -> OOT_LAYOUT_RELAX, game/build_layout.rs). The twin carries no profile and so is
# larger than the shipped build; the shipped link keeps every bound.
# Profile-guided build (pgo/oot.prof, committed): the ELF twin is linked first with line tables (the same flags the
# profile was collected under), the portable profile is rebound onto its symbols (crate hashes differ per checkout),
# and the final link adds -Zprofile-sample-use. OOT_PGO=0 builds without; OOT_PGO_COLLECT=1 links the twin as the
# final build (a runnable disc to replay under the PC sampler; see pgo/README.md).
PGO_COLLECT_FLAGS=(-Cdebuginfo=1 -Cstrip=none)
PGO_PROFILE=${PGO_PROFILE:-$WT/pgo/oot.prof}
# pgso: profile-cold code is optimised for size (the music engine is 36 KB of text and the arena placement leaves 25 KB of room before the image outgrows its 64 KB period: PGSO returns 4.8 KB, a deterministic -0.2% frame rate on the spawn route). No inline deferral: with it the overlays (player_action +10 KB) outgrow the Deku window packing. OOT_PGO_FLAGS replaces the variant flags.
PGO_FLAGS=(${=OOT_PGO_FLAGS--Cllvm-args=-pgso=true -Cllvm-args=-enable-npm-pgo-inline-deferral=false})
LINK_FLAGS=()
if [ "${OOT_PGO_COLLECT:-0}" = 1 ]; then
  LINK_FLAGS=("${PGO_COLLECT_FLAGS[@]}")
elif [ "${OOT_PGO:-1}" != 0 ] && [ -f "$PGO_PROFILE" ]; then
  PGO_BIN=${PGO_BIN:-$OUT/pgo-target/release/psoxide-pgo}
  [ -x "$PGO_BIN" ] || cargo build -q --release --locked --manifest-path $WT/.psoxide/Cargo.toml -p psoxide-pgo --target-dir $OUT/pgo-target
  echo "== 0b profile twin (line tables, no profile)"
  rm -f $OUT/target-twin/mipsel-sony-psx/release/oot-psx $OUT/target-twin/mipsel-sony-psx/release/oot-psx.exe; LINK_RELAX=1 link_elf $OUT/target-twin $OUT/twin.map "${PGO_COLLECT_FLAGS[@]}"
  TWIN=$OUT/target-twin/mipsel-sony-psx/release/oot-psx; [ -f $TWIN ] || TWIN=$TWIN.exe; [ -f $TWIN ] || { echo "twin link failed"; exit 1; }
  # psoxide-pgo reads the repository of the profile's source from its working directory and resolves the line tables' file names (relative to game/) against it: run it in game/, inside the worktree, so
  # a gate twin can be built from any directory (an out dir outside the clone no longer stops at "not in a git repository").
  ( cd $WT/game && $PGO_BIN rebind "$PGO_PROFILE" $TWIN $OUT/rebound.prof ) || { echo "profile rebind failed"; exit 1; }
  LINK_FLAGS=("${PGO_COLLECT_FLAGS[@]}" -Zprofile-sample-use=$OUT/rebound.prof "${PGO_FLAGS[@]}")
fi
echo "== 1 raw development link"; link_elf $OUT/target $OUT/game.map "${LINK_FLAGS[@]}"
ELF=$OUT/target/mipsel-sony-psx/release/oot-psx; [ -f $ELF ] || ELF=$ELF.exe; [ -f $ELF ] || { echo "link failed (see rust-lld error above)"; exit 1; }
# devram: the development arena must end where this link's 2 MB arena ends modulo 4 KB, or owner images (installed from the arena
# end down) alias resident code in the I-cache differently from the 2 MB build and devram busy misreads it (game/build.rs
# dev_arena_start). The offset depends on the resident text size, so link, read it, and link once more with the start that matches.
if grep -q '__oot_dev_arena_start = ' $OUT/game.map; then
  dev_align() {
    local boot=$(awk '$NF=="." && $(NF-2)=="__oot_boot_start" {print $1; exit}' $OUT/game.map)
    local ship=$(awk '$5=="__oot_arena_end" && $6=="=" && $7=="__oot_arena_start" {print $NF; exit}' $OUT/game.map)
    [ -n "$boot" ] && [ -n "$ship" ] || { echo "devram: cannot read the 2 MB arena end from the map"; exit 1; }
    printf '0x%X' $((0x80200000 + ((0x$boot + ship) & 0xFFF)))
  }
  # The start's own value changes a few instructions (an address whose low half is 0 needs no addiu), so repeat to a fixed point.
  for pass in 1 2 3 4; do
    WANT=$(dev_align); HAVE=$(awk '$5=="__oot_dev_arena_start" {v=$NF; sub(/^ABSOLUTE\(/,"",v); sub(/\)$/,"",v); print v; exit}' $OUT/game.map)
    export OOT_DEV_ARENA_START=$HAVE
    [ $((WANT)) = $((HAVE)) ] && break
    [ $pass = 4 ] && { echo "WARNING devram: the arena end does not settle at the 2 MB arena end modulo 4 KB ($HAVE against $WANT): devram busy aliasing differs from the 2 MB build"; break; }
    echo "devram: arena start $HAVE -> $WANT (end at the 2 MB arena end modulo 4 KB); relinking"
    export OOT_DEV_ARENA_START=$WANT; link_elf $OUT/target $OUT/game.map "${LINK_FLAGS[@]}"
    [ -f $ELF ] || { echo "link failed (see rust-lld error above)"; exit 1; }
  done
fi
# The walk start a test build compiled in (game/src/player_start.rs, option_env!): what this shell has and what rustc saw, from the
# crate's dep-info (`# env-dep:NAME=value` when set, a bare `# env-dep:NAME` when not).
DEPINFO=($OUT/target/mipsel-sony-psx/release/deps/oot_psx-*.d(N))
echo "start preset: shell ${OOT_PLAYER_START:-unset} | rustc $( (( $#DEPINFO )) && sed -n 's/^# env-dep:OOT_PLAYER_START=//p' $DEPINFO[1] | head -1)"
# run_game is one function and a MIPS conditional branch reaches 128 KB: past that LLVM stops with "out of range PC16 fixup".
# Say so before the packer does (a profile that inlines more into it, or new code, can cross the line without warning).
RUN_GAME=$(perl -ane 'if($F[3] eq "1" && $F[4] eq "oot_psx::run_game"){print hex($F[2]);exit}' $OUT/game.map)
echo "run_game: ${RUN_GAME:-?} bytes (conditional branch range 131072)"
[ -z "$RUN_GAME" ] || [ "$RUN_GAME" -lt 126000 ] || { echo "run_game outgrew the MIPS conditional-branch range: split it or outline cold code"; exit 1; }
# The padding in front of the boot region (game/build_layout.rs): what is tagged .bss.oot_pad, what is left, and the
# margin between the end of BSS and the RAM bound. Text growth eats the padding; a statics move into it to make room.
map_sym() { awk -v s="$1" '$NF=="." && $(NF-2)==s {print $1; exit}' $OUT/game.map; }
PAD_START=$(map_sym __oot_pad_start); PAD_USED=$(map_sym __oot_pad_used_end); PAD_END=$(map_sym __oot_dispatch_end); BSS_END=$(map_sym __bss_end)
# The stack top of THIS link (psoxide.ld: STACK_INIT = RAM_BASE + RAM_SIZE - 0x100, RAM_SIZE_OVERRIDE when the map carries one,
# as a program hosted under the scene core does with 0x1FE000), so the SDK-bound line is true for a hosted and a stock link.
grep -q 'RAM_SIZE = DEFINED(RAM_SIZE_OVERRIDE)' $OUT/game.map || { echo "the map has no psoxide.ld RAM_SIZE line: cannot read the stack top"; exit 1; }
RAM_SIZE_OV=$(awk '$5=="RAM_SIZE_OVERRIDE" && $6=="=" {print $7; exit}' $OUT/game.map)
STACK_INIT=$((0x80000000 + ${RAM_SIZE_OV:-0x200000} - 0x100)); SDK_BOUND=$((STACK_INIT - 0x8000))
if [ -n "$PAD_START" ] && [ -n "$BSS_END" ]; then
  echo "pad: $((0x$PAD_USED - 0x$PAD_START)) B of statics in $((0x$PAD_END - 0x$PAD_START)) B ($((0x$PAD_END - 0x$PAD_USED)) B spare); SDK-bound margin $((SDK_BOUND - 0x$BSS_END)) B ($(printf '0x%X' $SDK_BOUND) = STACK_INIT $(printf '0x%X' $STACK_INIT) - 32 KB; the link bound is STACK_RESERVE lower, see the headroom line)"
fi
# Feature devram (8 MB development RAM, never shipped; game/build.rs): what the 2 MB build would lack. The link gives the resident image
# DEV_IMAGE_SLACK more room (game/build_layout.rs), so everything after the arena reservation sits that much lower than in the 2 MB build.
# A pad spare above 32 KB is a padding jump (text grew past the 64 KB window residue; the 2 MB build's spare is never near that).
# The map's assignment lines show the location counter, not a symbol's value: the arena start is the ABSOLUTE() text, its size loader.rs DEV_ARENA_WORDS.
DEV_START=; DEV_END=
if grep -q '__oot_dev_arena_start = ' $OUT/game.map; then
  DEV_START=$(awk '$5=="__oot_dev_arena_start" {v=$NF; sub(/^ABSOLUTE\(0[xX]/,"",v); sub(/\)$/,"",v); print v; exit}' $OUT/game.map)
  DEV_WORDS=$(awk '/^pub const DEV_ARENA_WORDS: usize = /{print $(NF-2); exit}' $WT/game/src/loader.rs)
  [ -n "$DEV_START" ] && [ -n "$DEV_WORDS" ] && [ -n "$PAD_START" ] && [ -n "$BSS_END" ] || { echo "devram: cannot read the development arena or the pad symbols"; exit 1; }
  DEV_END=$(printf '%X' $((0x$DEV_START + DEV_WORDS * 4096)))
  DEV_SLACK=$(awk '/pub const DEV_IMAGE_SLACK: u32 = /{sub(/;/,"",$NF); print $NF; exit}' $WT/game/build_layout.rs)
  SHIP_RESERVE=$(awk '/pub const STACK_RESERVE_BYTES: u32 = /{sub(/;/,"",$NF); print $NF; exit}' $WT/game/build_layout.rs)
  [ -n "$DEV_SLACK" ] && [ -n "$SHIP_RESERVE" ] || { echo "devram: cannot read DEV_IMAGE_SLACK / STACK_RESERVE_BYTES"; exit 1; }
  SPARE=$((0x$PAD_END - 0x$PAD_USED)); PAD_OVER=0; [ $SPARE -gt 32768 ] && PAD_OVER=$((65536 - SPARE))
  RES_OVER=$((0x$BSS_END + DEV_SLACK - (STACK_INIT - SHIP_RESERVE)))
  echo "devram: arena 0x$DEV_START..0x$DEV_END | pad over $PAD_OVER B | resident statics over the 2 MB bound $RES_OVER B (negative: room left; includes a pad jump) | arena: see arena-over lines | stack: OOT_STACK_DEPTH against each journey's bound (reserve $SHIP_RESERVE B; devram reads 16 B deeper on kokiri-shop-entry)"
  export OOT_DEVRAM_ARENA_BYTES=$((0x$DEV_END - 0x$DEV_START))
fi
# The resident headroom every lane sees: margin over the 10,240 B stack-reserve floor, pad spare, the biggest statics and what moved against
# the installed library map (HEADROOM_BASE overrides). See docs/resident-headroom.md.
sh $HERE/headroom.sh $OUT/game.map || true
# Functions the committed order names that this link does not have: each one shifts what follows it, so search again before a release.
ORDER=${PSOXIDE_LINK_ORDER:-$WT/pgo/oot.order}
[ "$ORDER" = - ] || awk 'NR==FNR{if (/^_R/) {want[$1]; n++} next} match($0, /_R[A-Za-z0-9_]*\)$/){have[substr($0, RSTART, RLENGTH-1)]} END{for (f in want) if (!(f in have)) m++; printf "function order: %d of %d functions of the order file in this link%s\n", n-m, n, m ? " (STALE: search again before a release)" : ""}' "$ORDER" $OUT/game.map
STAGE=$OUT/publication; rm -rf $STAGE; mkdir -p $STAGE
echo "== 2 publication plan"; WT=$WT STAGE=$STAGE ELF=$ELF MAP=$OUT/game.map TOOLS=$TOOLS SOURCE=$SRC python3 $HERE/prepare_plan.py
echo "== 3 compose + hazard patch/scan + stack guard"; WT=$WT STAGE=$STAGE python3 $HERE/run_guards.py
echo "== 3b soft-float and 64-bit helper ratchet (call sites only decrease; the PS1 has no FPU or 64-bit ALU)"
CARGO_TARGET_DIR=$OUT/perf-gate-target cargo build -q --release --manifest-path $WT/tools/perf-gate/Cargo.toml
$OUT/perf-gate-target/release/soft-float $ELF $WT/tools/perf-gate/soft-float-ratchet.txt
echo "== 3c guest symbol gate (no 64-bit or soft-float helper is linked)"; sh $WT/.psoxide/tools/guest_symbol_gate.sh $OUT/game.map
echo "== 3d inline gate (sdk/profile.toml [inline]: a listed frame-path function must not be linked as a function; psoxide-pgo apply runs this after its link, the qualified build has no apply)"
$TOOLS/inline-gate $STAGE/final/guard.exe --map $OUT/game.map --profile $WT/.psoxide/sdk/profile.toml || { echo "inline gate failed"; exit 1; }
echo "== 4 code capacity"; # The real arena bounds of THIS link: the window-aligned placement the runtime computes (Consumer::new) depends on
# the absolute arena end (start + the 2 MB arena's bytes, loader.rs ARENA_WORDS as `K * 1024 [+ W];`), so a fixed model address
# would let a layout change pass here and fail at run time.
ARENA_START=$(awk '$5=="__oot_boot_start"&&$6=="="{print $1; exit}' $OUT/game.map)
[ -n "$ARENA_START" ] || { echo "arena start not in the map"; exit 1; }
SHIP_WORDS=$(awk '/^const ARENA_WORDS: usize = [0-9]+ \* 1024( \+ [0-9]+)?;$/{w=$5*1024; if ($8=="+") {v=$9; sub(/;/,"",v); w+=v}; print w; exit}' $WT/game/src/loader.rs)
[ -n "$SHIP_WORDS" ] || { echo "cannot read the 2 MB arena (loader.rs ARENA_WORDS)"; exit 1; }
FLOOR=0x$ARENA_START; END=$(printf '0x%X' $((0x$ARENA_START + SHIP_WORDS * 4)))
# devram: the workspace hangs from the development arena's end (same 64 KB window offset as the shipping end, so the same capacity).
[ -n "$DEV_START" ] && { FLOOR=0x$DEV_START; END=$(printf '0x%X' $((0x$DEV_END))); }
sed -e "s#{{WT}}#$WT#g" -e "s#{{FLOOR}}#$FLOOR#g" -e "s#{{END}}#$END#g" $HERE/runtime-capacity.rs.tmpl > $STAGE/runtime-capacity.rs
rustc --edition 2021 -O -o $STAGE/runtime-capacity $STAGE/runtime-capacity.rs 2>/dev/null
CAPS=$($STAGE/runtime-capacity $STAGE/final 2>$STAGE/capacity.stderr); CAP=$(echo "$CAPS"|sed -n 1p); CAPT=$(echo "$CAPS"|sed -n 2p); echo "capacity=$CAP tree=$CAPT"; grep -E "^(window-slack|install-order|new-owner)" $STAGE/capacity.stderr || true
F=$STAGE/final
echo "== 5 pack assets + arena check"
make -C $WT pack-assets FEATURES="${OOT_FEATURES:-}" DIST=$OUT/disc ACTOR_CODE_CAPACITY_BYTES=$CAP ACTOR_TREE_CODE_CAPACITY_BYTES=$CAPT ACTOR_CAPACITY_TABLE=$STAGE/final/capacity.bin ACTOR_RUNTIME_EXE=$F/runtime.exe \
  ACTOR_FOREST_PACKAGE=$F/forest.pak ACTOR_SHOP_PACKAGE=$F/shop.pak ACTOR_MODE_PACKAGE=$F/mode.pak ACTOR_PLAYER_PACKAGE=$F/player.pak \
  ACTOR_TREEMOUTH_PACKAGE=$F/treemouth.pak ACTOR_BOX_PACKAGE=$F/box.pak ACTOR_KAREBABA_PACKAGE=$F/en_karebaba.pak \
  ACTOR_TREASURE_LIGHT_PACKAGE=$F/treasure_light.pak ACTOR_CAMERA_PACKAGE=$F/camera.pak ACTOR_COLLISION_ENGINE_PACKAGE=$F/collision_engine.pak \
  ACTOR_PLAYER_ACTION_PACKAGE=$F/player_action.pak ACTOR_HUD_PACKAGE=$F/hud.pak ACTOR_DUNGEON_PACKAGE=$F/dungeon.pak ACTOR_SKULLTULA_PACKAGE=$F/skulltula.pak ACTOR_SKULLWALL_PACKAGE=$F/skullwall.pak ACTOR_DOOR_PACKAGE=$F/door.pak ACTOR_GOHMA_PACKAGE=$F/gohma.pak ACTOR_NIGHTMARE_PACKAGE=$F/nightmare.pak ACTOR_PUZZLES_PACKAGE=$F/puzzles.pak ACTOR_ARROW_PACKAGE=$F/arrow.pak ACTOR_LIFT_PACKAGE=$F/lift.pak ACTOR_VILLAGER_PACKAGE=$F/villager.pak ACTOR_WORLD_PACKAGE=$F/world.pak ACTOR_SWORD_PACKAGE=$F/sword.pak ACTOR_ROOM_PACKAGE=$F/room.pak ACTOR_DIVE_PACKAGE=$F/dive.pak ACTOR_PROLOGUE_PACKAGE=$F/prologue.pak ACTOR_EGGS_PACKAGE=$F/eggs.pak ACTOR_STORY_PACKAGE=$F/story.pak ACTOR_OCARINA_PACKAGE=$F/ocarina.pak ACTOR_PAUSE_PACKAGE=$F/pause.pak \
  ACTOR_TREASURE_LIGHT_GEOMETRY=$TL_GEOM ACTOR_TREASURE_LIGHT_CURVE=$TL_CURVE
[ -x "$MKISOPSX_BIN" ] || cargo build -q --release --manifest-path $WT/.psoxide/Cargo.toml -p mkisopsx --target-dir $WT/.psoxide/target || { echo "mkisopsx build failed"; exit 1; }
# The gate receipt (sdk/docs/GATE.md, G3). The qualified build composes the executable from one ELF with the SDK's packer
# and guards (steps 2 and 3) and does not run `psoxide-pgo apply`, which cannot produce it: apply links a plain binary,
# and the owner images are cut from the raw ELF. `psx-gate --receipt` is the documented route for such a build: it runs the
# architecture gate over the program (the cargo arguments of the build) and stamps the receipt into the finished executable.
# Nothing may touch runtime.exe after this line.
echo "== 5b gate receipt"; ( cd $WT && $TOOLS/psx-gate --sdk $WT/.psoxide --crate game --receipt $F/runtime.exe -- build --release ${OOT_FEATURES:+--features} ${OOT_FEATURES} ) || { echo "gate receipt failed"; exit 1; }
# A scene disc (the SDK scene core): SCENES.TBL at LBA 22, the boot exe at 23, WORLD.PAK still at 1024. OoT is one program
# with one scene and never switches, so it never reads the table. With .boot (bootsplash) the exe stores .data, .boot, then
# the core's image, and mkisopsx finds the core at its end, so the row covers .boot too.
CORE_BIN=$WT/.psoxide/sdk/crates/psx-core/prebuilt/psx-core.bin
printf 'program PSX.EXE -\nscene   BOOT    PSX.EXE start\n' > $OUT/disc/oot.scenes
# WORLD.PAK placement (scenes/pack-order.txt): every chunk in id order, the listed ids moved after their anchor, the plan copies last.
ls $OUT/disc/pak | sed -n 's/^room_\([0-9]*\)\.psx[cw]$/\1/p' | sort -n | awk -v F=$WT/scenes/pack-order.txt '
  BEGIN { while ((getline l < F) > 0) if (l ~ /^after /) { split(l, h, ":"); split(h[1], a, " "); n = split(h[2], ids, " ");
          g[a[2]] = ""; for (i = 1; i <= n; i++) { g[a[2]] = g[a[2]] " " ids[i]; moved[ids[i]] = 1 } } }
  { if (!($1 in moved)) { print $1; if ($1 in g) { n = split(g[$1], ids, " "); for (i = 1; i <= n; i++) print ids[i] } } }' > $OUT/disc/pack.order
[ $(wc -l < $OUT/disc/pack.order) -eq $(ls $OUT/disc/pak | grep -c '^room_[0-9]*\.psx[cw]$') ] || { echo "pack order: wrong count"; exit 1; }
echo "== 6 disc"; "$MKISOPSX_BIN" --exe $F/runtime.exe --out $OUT/disc/oot-psx.bin --volume OOTPSX --world-pack-rooms-dir $OUT/disc/pak --world-pack-order-file $OUT/disc/pack.order \
  --scenes $OUT/disc/oot.scenes --core-image $CORE_BIN
case "$OOT_FEATURES" in *gatelock*|*gatetrace*) # the period the journeys are expanded for (frametime::lock)
  echo ${OOT_GATE_PERIOD:-$(sed -n 's/.*option_env!("OOT_GATE_PERIOD"), *\([0-9]*\)).*/\1/p' $WT/game/src/frametime.rs)} > $OUT/gate-period;; esac
case "$OOT_FEATURES" in *vramcheck*) : > $OUT/vramcheck;; esac # run-lock-journey.sh then asserts the VRAM ledger count
echo "DISC $OUT/disc/oot-psx.cue  MAP $STAGE/game.map"
