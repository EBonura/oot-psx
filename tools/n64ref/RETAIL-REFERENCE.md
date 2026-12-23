# Retail OoT reference capture

`retail-capture` runs the user's unmodified N64 retail ROM through an installed
Mupen64Plus-Next libretro core with Angrylion software video. It opens no window
and rejects a hardware video context. Its output is independent of the PS1
port's extracted textures and renderer. The checked ROM is the US 1.2 cartridge
image with SHA256
`49acd3885f13b0730119b78fb970911cc8aba614fe383368015c21565983368d`.
Bring your own legally obtained ROM and an installed libretro core. The tool
reads the ROM and core; it does not modify them.

Build on macOS arm64 or x86_64 with a private target directory:

```sh
export CARGO_TARGET_DIR="$HOME/retail-reference-target"
export CARGO_BUILD_JOBS=2
cargo build --release --manifest-path tools/n64ref/Cargo.toml --bins
cargo test --manifest-path tools/n64ref/Cargo.toml --bin retail-capture
```

Run the recorded new-file route from a cold boot. The tape creates file `A`,
advances Deku Tree dialogue with individual A presses, and reaches Navi's
Kokiri Forest flight and Link's House. Use an empty output directory for each
run. This frontend starts with blank save RAM; the core does not read your live
RetroArch save.

```sh
ROM=/absolute/path/to/baserom.z64
CORE=/absolute/path/to/mupen64plus_next_libretro.dylib
OUT=/absolute/path/to/retail-cold
"$CARGO_TARGET_DIR/release/retail-capture" \
  --rom "$ROM" --core "$CORE" --out "$OUT" \
  --tape tools/n64ref/tapes/new-game-a.txt \
  --frames 2400,6500,9000,10000,30000,30500,31000,32000,32500,33500
```

The run writes `n64-NNNNNN.ppm` and `capture.txt`. The manifest identifies the
ROM, core, capture executable and input tape by SHA256, lists actual core
options queried and advertised, AV geometry, requested frame IDs, actual video
source frame and duplicate age, output file and pixel hashes, save provenance,
and errors. A successful process exit requires every requested frame to be
written, at least one image with color variation, and no software-video or
capture errors. Inspect the images as well: color variation alone does not
prove that a requested scene was reached.

The core callback provides `640x240` pixels but advertises a 4:3 display
aspect. Each raw pixel occupies half a square pixel's display width. Keep the raw
PPM receipt, and present it as `320x240` next to the port's `320x240` capture.
For example, with an existing port PNG and `ffmpeg` plus `rsvg-convert`
installed, render a labeled pair and a hash receipt:

```sh
"$CARGO_TARGET_DIR/release/retail-pair" \
  --n64 "$OUT/n64-032000.ppm" --psx /absolute/path/to/port-wake-up.png \
  --out /absolute/path/to/wake-pair.png \
  --n64-label 'N64 retail VI 32000' --psx-label 'PS1 wake-up checkpoint' \
  --n64-display-aspect 4:3 --status scene-only
```

The left panel is retail N64 and the right is the PS1 port. `retail-pair` writes
a companion `.txt` receipt with input and output SHA256 values and the declared
alignment status. Choose frames by
matching the scene, camera, dialogue page, and animation state, not wall-clock
time or equal frame numbers. If only the scene or dialogue text matches, label
the pair accordingly and do not use its background as a geometry oracle. The
title horse loop is separate from Link's opening nightmare.

For navigation, `--save-state-at FRAME --state-out FILE` writes a libretro state,
SRAM and a metadata sidecar. `--load-state FILE` checks ROM, core, effective
options, input prefix, state and SRAM hashes before restoring. This installed
core needs one warm-up frame before `retro_unserialize`. Its resumed video has
shown small pixel differences from a cold replay, so checkpoint output is for
diagnosis only. Use a cold boot and the complete tape for comparison receipts.
No RAM edits or game patches are involved.

`capture.sh` remains a compatibility adapter for older title tooling but uses
the same windowless Rust executable. The historical title parity code assumes
a fixed frame offset; align shots manually before interpreting its metrics.
