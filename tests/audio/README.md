# Audio

The music is the original game's own sequences, played live by the SDK's `psx-seq` (an interpreter
for the N64 sequence bytecode) over sample banks cooked from the ROM. Sound effects are the
original's effects sequence, probed on the host and cooked to one voice list per sound id.

## Cooking (`make extract`, `oot-extract <rom> --audio data/audio`)

`tools/oot-extract/src/audio_cook.rs` only chooses what goes together; the reading of the
cartridge's audio tables is the SDK's clean-room `psx-seq-cook`.

| File | What |
| --- | --- |
| `area_<name>.psqb` | one sample bank per area (`forest`, `shop`, `deku`), tables first, then SPU-ADPCM on a 2048 byte boundary |
| `song_<name>.psq` | one song per sequence (`kokiri`, `link_house` share the forest bank) |
| `song_{kokiri,deku_tree_cs}_live.psq` | disc chunks 195 and 205. Six sectors precede each unchanged song. During the Great Deku Tree dialogue they hold the wood door sample (0x2866). Returning to Kokiri restores the original instrument. |
| `sfx.osfb` | OSFB v2: the sound effects' samples, then per sound id the voices the original plays |

They are packed as WORLD.PAK chunks 192 to 194 (banks), 195 to 198 (songs) and 41 (effects).

## Which music plays when

The table is the original's own: `oot-extract <rom> --scene-music <segments.csv> <scene>...` prints the
`SOUND_SETTINGS` command (0x15) of every header of a scene file, and the cutscene walker prints the
`START_SEQ`/`STOP_SEQ` commands of a script (`OOT_CS_DEBUG=1`). The receipt `OOT_MUSIC_SEQ` is the
original's sequence id of what is playing, and the journeys assert it per scene.

| When | Sequence | Source |
| --- | --- | --- |
| title screen | 30 `NA_BGM_TITLE` | the title scene's layer (spot00) |
| file select | 87 `NA_BGM_FILE_SELECT` | the file select |
| new game, Link's House sleep | none | the House's sleep layer (cutscene layer 5, sequence 0) |
| the Hyrule Field nightmare | 35 `NA_BGM_OPENING_GANON` from frame 330 | `START_SEQ` of `gHyruleFieldIntroNightmareCs` |
| the Kokiri flythrough | 75 `NA_BGM_DEKU_TREE_CS` until frame 192, 74 `NA_BGM_NAVI_OPENING` from frame 200 | `STOP_SEQ`/`START_SEQ` of `gKokiriForestIntroNaviFlyingCs` |
| the wake-up in Link's House | 31 `NA_BGM_LINK_HOUSE` | the House's cutscene layer 4 |
| Kokiri Forest | 60 `NA_BGM_KOKIRI` | spot04, child day |
| Link's House | 31 `NA_BGM_LINK_HOUSE` | link_home, child day |
| the shop | 85 `NA_BGM_SHOP` | kokiri_shop |
| Inside the Deku Tree | 28 `NA_BGM_INSIDE_DEKU_TREE` | ydan |
| the Great Deku Tree speaking | 75 `NA_BGM_DEKU_TREE_CS`, then the scene's | the forest's cutscene layers (spot04 headers 4 to 6) |

A new game holds the scene's music (`music::hold_scene`) until the wake-up beat ends. The title bank (162 KB)
and the file select bank (87 KB) are read in the front end, which also starts the sound driver; the
nightmare's bank (134 KB) is read before that beat's clock starts.

## At run time

* `game/src/music.rs`: `enter_scene` picks the area and song. A bank is streamed from the disc a
  sector at a time straight into SPU RAM (it never touches the scene arena); entering a house from
  the forest keeps the bank and only changes the song. `frametime::pump_music` feeds the engine the
  wall-clock time (Timer 1) in 180 Hz updates; the room draw pumps it as well.
* `game/src/sfx.rs`: `play_id(id)` starts the cooked voices of a sound id on the psx-sfx mixer
  (lanes: Link and the interface on SPU voices 0 to 3, the world on 18 to 23; the music has 4 to 17).
* Link's footsteps: the walk cycle's foot-down points (3 and 17 of 29 frames) raise
  `Player::take_step`; the id is `0x0800` plus the sound mapped from the floor material.
  The Forest bridge uses 0x080B, the carpet in the house uses 0x0809, and soft dirt uses 0x0800.
* The statics of the sequencer live in `.bss.oot_pad` (zero-initialised only), the padding in front
  of the overlay arena. See `game/build_layout.rs` for the rule and `tools/qualified/build-disc.sh`
  for the report line `pad: ... B spare`. Text growth eats that spare: when it reaches 0 the arena
  moves 64 KiB and the link fails.

## Gates

* `make audio-gate` renders each cooked song for 60 s through the host model of the sequencer and
  the SPU and compares two hashes per song (the hardware calls and the PCM) with
  `tests/audio/render-hashes.txt`. `make audio-gate UPDATE=--update` rewrites it.
* The tick journeys end with a stack-depth step (`OOT_STACK_DEPTH`, see `docs/gate-lock-journeys.md`): the
  music engine's frames sit on the deepest path of a scene load, so a change to its state or to
  `music::load_bank` is only done when that step still passes.
* The journeys read the receipts `OOT_MUSIC_STARTS`, `OOT_MUSIC_UNSUPPORTED`,
  `OOT_MUSIC_LOAD_ERROR`, `OOT_SFX_PLAYS` and `OOT_FOOTSTEPS`.
* `oot-extract --wav-hashes <dump.wav> <seconds> <windows>` hashes fixed windows of the emulator's
  `--dump-audio` output. The music follows the clock, so the hashes belong to one build.
* Test-hook builds that do not fit next to the sequencer use the `nomusic` feature
  (`game/src/music_off.rs`).

### Great Deku Tree mouth

The cooker checks that only the Kokiri score uses the borrowed instrument.
It checks the sample length, SPU address and effect layout before writing
the bank. The short chest creak must remain available even when the
instrument is restored. To exercise both slot transfers after an audio cook,
run this from the project root.

```sh
OOT_AUDIO_OUT="$PWD/data/audio" cargo test --locked --offline --manifest-path tools/oot-extract/Cargo.toml --bin oot-extract forest_slot -- --ignored
```

On a cold run, check for one transition to effect 0x2866 in cue 3 during
track 75, a return to track 60 and no load, music or unknown sound errors.
