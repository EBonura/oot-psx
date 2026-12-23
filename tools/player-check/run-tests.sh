#!/bin/zsh
# Host tests of tools/player-check with the cooked inputs its tests read from the environment.
#   tools/player-check/run-tests.sh [cargo test args]      (needs data/, i.e. `make extract`, at the repository root)
# The tests that name a file by environment variable skip nothing: without these variables they fail with NotPresent.
set -e
ROOT=${0:A:h:h:h}; cd $ROOT; D=$ROOT/data
export OOT_MIDO_DATA=$D OOT_TREE_DATA=$D OOT_TREE_BANK=$D/actors/deku_tree_mouth.tmb OOT_CRAWL_COL=$D/scenes/spot04_scene.col OOT_CRAWL_SKM=$D/link.skm OOT_CHEST_SKM=$D/actors/chest.skm \
  OOT_BOX_COL=$D/actors/chest.col OOT_KEEPER_OACT=$D/rooms/kokiri_shop_room_0.oact OOT_KEEPER_MODEL=$D/actors/kokiri_keeper.skm OOT_SWORD_BANK=$D/sword.swb OOT_TARGETED_SWORD_BANK=$D/sword.swb \
  OOT_DIVE_BANK=$D/actors/link_dive.skm OOT_CLIP_BANK=$D/actors/clips.skm
# Staged discs can use newer clips and sword banks than the local default cook.
# Opt in with the absolute path to that disc's pak directory. Never mix a missing
# staged bank with the checkout's default one.
if [[ -n "$OOT_TEST_PAK" ]]; then
  for bank in room_38.psxc room_56.psxc room_240.psxc; do
    [[ -s "$OOT_TEST_PAK/$bank" ]] || { echo "Missing $OOT_TEST_PAK/$bank" >&2; exit 1; }
  done
  export OOT_SWORD_BANK="$OOT_TEST_PAK/room_38.psxc" OOT_TARGETED_SWORD_BANK="$OOT_TEST_PAK/room_38.psxc"
  export OOT_CLIP_BANK="$OOT_TEST_PAK/room_240.psxc"
  export OOT_CROUCH_BANK="$OOT_TEST_PAK/room_56.psxc"
fi
# The game modules keep their caches in statics (the scene's bounding boxes, the Dyna transform memo): one test at a time, as on the console.
if [[ -z ${OOT_COL_SCENES:-} ]]; then
  scenes=("$D"/scenes/*_scene.col)
  export OOT_COL_SCENES=${(j:,:)scenes}
fi
export RUST_TEST_THREADS=1
cargo test --release --manifest-path tools/player-check/Cargo.toml "$@"
