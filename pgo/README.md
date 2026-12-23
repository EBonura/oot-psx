# Gameplay profile

`oot.prof` is the portable sample profile `tools/qualified/build-disc.sh` binds onto the build (psoxide-pgo rebind to the
twin ELF, then `-Zprofile-sample-use`). `OOT_PGO=0` builds without it.

Collected by `tools/qualified/pgo-collect.sh` from a collect disc (`OOT_PGO_COLLECT=1 build-disc.sh`, the twin flags and
no profile) replaying the cold-boot route to the Kokiri spawn plus a village walk (route ticks 18400..20570 and
21250..23500), with the emulator sampling the program counter every 61 instructions. Top-level functions with fewer
than 1000 samples are dropped: the long tail makes LLVM inline helpers into cold overlay code, which grows
`player_action` and `collision_engine` until the Deku window packing needs another 64 KB window (arena-check fails).

Build flags that go with it (build-disc.sh): `-Cllvm-args=-pgso=true` (profile-cold code is optimised for size: 4.8 KB of
resident text, which the music engine needs; the spawn route measures 8.013 fps against 8.027 without it, the walk 11.459
against 11.498) and `-Cllvm-args=-enable-npm-pgo-inline-deferral=false` (with deferral `player_action` grows by 10 KB).

Rules when touching code: a profile this old keeps binding by function name and line offset, so a refactor can leave a hot
function unbound and slow; recollect after changing `room.rs`, `skeleton.rs` or `collision.rs`. `build-disc.sh` prints
the size of `run_game` (one function; a MIPS conditional branch reaches 128 KB) and stops at 126000 bytes. With the
profile it is about 68 KB, without it about 121 KB.

## Current profile (stripes fix)

The unprofiled twin no longer fits the image (its text overflows the arena padding), so `pgo-collect.sh` was run on a
profile-guided build (`OOT_PGO_COLLECT` unset, the committed profile bound, line tables on) instead of a collect disc.
Entries of `oot_psx::room::*` and `oot_psx::wide_uv::*` come from that collection, except `subdiv_emit`; everything
else (the gameplay and music functions) is the previous profile, because a fresh collection samples the music engine
as hot and the optimised engine alone grows the text past the padding. The resident functions of the render path are
placed first, in a measured order (`OOT_HOT_ORDER`, `game/build_layout.rs`): the direct-mapped 4 KB instruction cache
made the spawn frame rate move by 8 percent with the order alone.

## SDK c75f63928 refresh

The repin to SDK main grew the resident text by 4.6 KB and moved every function, and the spawn route fell from 7.280 to 7.080
presented fps (instructions per frame +0.7 percent, instruction-cache refill words per frame +12.5 percent). The profile was
collected again with `pgo-collect.sh` on the shipping build and merged the way the previous one was: the `oot_psx::room::*`
and `oot_psx::wide_uv::*` entries except `subdiv_emit` come from the new collection (`emit_fast_core` is new), everything else
is kept. That alone gave 7.140; the hot order (`OOT_HOT_ORDER`, `game/build_layout.rs`) was then measured again over four orders and
none (7.140, 7.060, 7.280, 6.940): `split_model`, `set_proj`, `subdiv_emit`, `render_chunk`, then the leaf emitter, the wide
resolver and the vertex colour gives 7.280 again.

## SDK b635a9d20 / emulator d31e7075 (2026-11-08)

The pin move changes no game code (the SDK commits between d442e2b64 and b635a9d20 touch only `tools/psoxide-pgo`), so the shipped
build is byte-identical: disc a738b3d5, spawn 7.280 presented fps (20.01 ticks/s), ship link slack 1,368 B, pad spare 6,676 B,
T gate config link slack 980 B and pad spare 260 B, on the pinned emulator d31e7075 as on bb788f5b.

`psoxide-pgo rebind` prints how much of the profile binds onto the twin: **85.5%** for this profile on the code it ships with,
and 76.7% for a profile freshly collected from that same build. Neither is a stale profile. `pgo-collect.sh` samples the
profile-applied build, while the twin the profile is rebound onto has no profile, so inlining and discriminators differ. The
figure is only enforced (refused below 90%) for profiles `psoxide-pgo collect` wrote, and is a note here.

Re-collected on the pinned SDK (`pgo-collect.sh` on the shipping build), with the merge described above (the `room::*` and
`wide_uv::*` entries except `subdiv_emit` from the new collection, the rest kept):

| profile | text | ship pad spare | ship link slack | T slack / pad | spawn fps |
| --- | --- | --- | --- | --- | --- |
| committed (shipped) | 518,552 | 6,676 B | 1,368 B | 980 / 260 B | 7.280 |
| merged re-collection, hot order D | 515,048 | 10,180 B | 1,368 B | 980 / 260 B | 7.260 |
| same, other hot orders (A, B, none) | | | | | 6.960, 7.040, 6.960 |

A fully fresh profile does not link (`player image crosses SDK signed-low window`). The merged one gives back 3.5 KB of text and
pad spare for 0.3% of frame rate, so the committed profile stays. The merged one is kept as `pgo/oot.merged-2026-11-08.prof`: copy it over `oot.prof` (and
measure the hot order again) if resident pad spare gets tight before a frame-rate gain is wanted.

The hot call-site threshold (`psoxide-pgo ladder`'s lever for other games) was tried through `OOT_PGO_FLAGS` on the
committed profile: 2000 links the same image as the default (disc a738b3d5, 7.280), 1000 gives back 3 KB of text (pad spare
9,748 B) at 7.060 fps (-3%), and 4000 fails the full-stack guard. The default stays, so OoT does not run the ladder: its limits
are window and arena capacity and the stack guard, not free RAM above a floor.

## SDK efdd3083c / emulator 3ce0aa9c (2026-11-08)

The SDK size batches (flush, pad, memory card, CD reader, panic path, sequencer, engine UI) change no game code here. With the committed
profile the shipping build is 9c70ee5b7864: resident text 518,552 -> 515,016 B (-3,536), pad spare 6,676 -> 10,212 B, link slack 1,368 -> 1,288 B
(`.data` +80), spawn 7.300 presented fps (was 7.280), 19.99 ticks/s.

`pgo-collect.sh` on that build and the same merge (`room::*` and `wide_uv::*` except `subdiv_emit` from the new collection) was measured and
rejected: text 517,056 B, pad spare 8,164 B, spawn 7.140 fps (-2.2%). The committed profile stays.

`Sequencer::update` now compiles for size and runs in the VBlank interrupt on the 1,024 B private stack. Over the spawn route (poll 8000) the
interrupt stack high-water went from 452 B to 500 B (watched word by word; the emulator's stack profile rooted at `oot_music_interrupt` agrees), the
interrupt count is unchanged (22,480 against 22,463 runs, 600 against 602 skips), and the instructions retired in the music path rose 7.7%
(17.39 M to 18.73 M over the route). No hitch shows in the frame rate, so `optimize(size)` stays.

## WARP_PX 8 (2026-11-10)

`WARP_PX` went from 3 to 8 (game/src/room.rs; 8 was chosen from the subdivision sweep). Fewer edges split, so the render path
runs fewer triangles per frame. The profile was collected again with `pgo-collect.sh` on the WARP 8 build bound to the committed
profile and measured against the committed profile (shipping builds, spawn route, SDK efdd3083c, emulator 3ce0aa9c):

| profile | text | ship pad spare | ship link slack | spawn fps |
| --- | --- | --- | --- | --- |
| committed (kept) | 514,968 | 10,260 B | 1,288 B | 8.340 |
| merged re-collection (`room::*` and `wide_uv::*` replaced, `subdiv_emit` included), saved as `oot.merged-2026-11-10.prof` | 518,032 | 7,188 B | 1,288 B | 8.320 |
| same without `subdiv_emit` | 515,784 | 9,444 B | 1,288 B | 8.160 |

The d5fcfbb9 shipping build with WARP_PX 3 measured 7.300 on the same route. As on 2026-11-08, the merged re-collection is not faster and
costs resident text, so the committed profile stays. The committed profile still binds: the edit above `subdiv_emit` moves line numbers, but
the profile keys functions by name and line offset inside the function. If `room.rs` changes more, measure the same three variants again.

## Opening-cutscene batch (2026-11-10, oot-intro3)

The batch adds `skeleton.rs` (`compute_q12_morph`), `cam_roll.rs`, `wake_clip.rs` and changes the nightmare and wake-up overlays. The committed
profile was collected on the previous tree; the spawn perf-gate read 8.286 fps against 8.356 for main on the same measurement (-0.84%). The
profile was collected again with `pgo-cycle.sh` (`pgo-collect.sh` on the shipping build, 55 functions merged: the `room::*` and `wide_uv::*`
entries from the new collection, everything else kept). Result: see the commit message and the measurement in the lane report.

## SDK repin and the music pump as a dispatcher hook (2026-11-13)

The SDK pin moves from efdd3083c to the revision in components.lock.json (the dispatcher, the pad drivers' removal of the interrupt engine, the
`$28` save, the sequencer's stack frames). The music pump is now a VBlank hook on psx-rt's dispatcher (`vbl::install`) instead of `game/src/music_irq.rs`'s own exception
wrapper, and `diag.rs` no longer installs a wrapper (its stop report is psx-rt's `console-diag`). Nothing in the game writes the exception vector any more.

Measured on the spawn route (tools/perf-gate, emulator 3ce0aa9c, committed profile unchanged), main f732d3a against the repin:

| | main f732d3a | repin |
| --- | --- | --- |
| presented fps / ticks per second | 8.340 / 20.03 | 8.340 / 20.01 |
| resident text | 517,080 | 508,272 |
| link slack | 1,240 | 1,980 |
| pad spare | 8,148 | 16,948 |
| music pump stack (stack-guard, root `music::pump_irq`) | 488 of 1,024 | 352 of 400 |
| source in music_irq.rs + diag.rs | 33,511 B | 14,813 B |

## Building a gate twin from a clean clone, from any directory (2026-11-14)

`tools/qualified/build-disc.sh <clone> <out-dir>` builds from any working directory and writes anywhere (the out dir
does not have to be inside the clone). The profile step used to run `psoxide-pgo rebind` in the caller's directory, and the
tool reads the profile's source from the repository of its working directory: from a directory outside the clone it stopped at
"profile rebind failed ... is not in a git repository". It now runs in the worktree. A clean clone needs, besides
`make components`: `rom/baserom.z64`, `third_party/` (the decomp checkout, ignored by git) and a cooked `data/` (`make extract`),
exactly as the lane's own tree; the stamped `pgo/oot.prof` is committed and needs no stage directory.
The build also writes the executable's gate receipt (step 5b, `psx-gate --receipt`); `psx-gate.toml` lists no `no-receipt`.

## Restamping at a pin (2026-11-14, SDK 9bb3045bdd63)

Only the cap call in `game/src/main.rs` changed, so the stamp's `main.rs` blob and its source commit are the only lines that move; no
function changed a line. `psoxide-pgo stamp` builds its own twin through `--config target.<triple>.rustflags`, which drops the
game's delay-slot flags and the panic flags, and that twin overflows the player window. Passing the game's flags through the same
key keeps the twin the size of the build's own (the lists are joined):

    OOT_LINK_MAP=<dir>/twin.map OOT_LAYOUT_RELAX=1 psoxide-pgo stamp --crate game --work <dir> --profile pgo/oot.prof -- \
      build --release --config 'target.mipsel-sony-psx.rustflags=["-Zfmt-debug=none","-Cllvm-args=-disable-mips-df-succbb-search=false","-Cllvm-args=-disable-mips-df-forward-search=false","-Zunstable-options","-Cpanic=immediate-abort"]'

Run it after the commit that carries the edit, then commit the stamp. A build between the edit and the stamp is fine: `build-disc.sh`
runs the rebind in `game/` (the line tables name files relative to `game/`; from the worktree root every function read as missing and the
build refused with "the profile's hot functions are not in this build"), so the tool carries the profile across the edit. A stale stamp
costs the samples that sat on a changed line (0.37% for a one-line edit in `run_game`), so restamp before measuring.

`build-disc.sh` also runs the SDK's `inline-gate` (step 3d) over the link map against `.psoxide/sdk/profile.toml`: the build has no
`psoxide-pgo apply`, which is where the SDK runs it for the games that use it.

## SDK d559ad157edd, nightly-2026-03-25 (2026-11-16)

The repin moves the pad driver (`psx_pad::poll_state` and `ControllerPort::exchange` became `pad_begin` and `pad_exchange`), the
toolchain moves to the fleet's nightly-2026-03-25, and ten standalone print lines left `run_game`, so the profile was collected
again (`pgo-collect.sh` on a build with the previous profile bound, `min-samples` 1000) and merged the way the earlier
re-collections were: `oot_psx::room::*`, `wide_uv::*`, `run_game*` and the `psx_pad` / `psx_io::periph` entries come from the
new collection (except `subdiv_emit`), everything else is the previous profile, and the new collection's `psx_seq::*`, `music::*`
and `sfx` entries are left out. Collected twice: on the SDK 769c2e5f3e16 build and again on the d559ad157edd build. The committed
profile is the first collection's `run_game` and `room` entries with the pad entries of the second: taking the second collection's
`run_game` or `room` entries makes the Player image cross a 64 KB window ("player image crosses SDK signed-low window"), because
that image has 28 B of slack (`window-slack player+28`); `run_game` is the same source in both collections (no line moved between
the SDK pins), so its entries stay valid. Measured on the spawn route (`tools/perf-gate/run.sh`, same emulator, same route):

| build | presented fps | text vs main | pad spare |
| --- | --- | --- | --- |
| main (8fae0671), SDK b05a6476, floating nightly | 8.520 | | 18,916 B |
| new pin, old profile (stale) | 8.360 | -848 B | 19,764 B |
| new pin, full fresh profile | | +11,832 B | 7,076 B |
| new pin, fresh minus audio entries | 8.320 | +11,152 B | 7,764 B |
| merged profile, 769c2e5f | 8.420 | +3,616 B | 15,300 B |
| merged + six `psx_asset::le` readers, 57b42128 | 8.420 | +2,040 B | |
| committed (d559ad15) | 8.400 | +1,136 B | 17,780 B |

The 1.4 percent against main is the pad cost (about 7 polls a presented frame at 7,300 cycles each is 1.3 percent of the frame).
Frame intervals in the spawn window (vblanks a presented frame): main, merged and committed builds all median 7, 95th percentile 8,
maximum 8. `run_game` is 70,856 B (63,340 B before; limit 126,000 B). The profile binds 100 percent onto its twin (main: 96.8).

## Restamps moved no samples (2026-11-22)

`psoxide-pgo stamp` on a profile that is already stamped rewrites its source record and file blob ids without moving
the sample keys (SDK tool bug; fix on SDK branch keep/pgo-restamp-carry-1122). Every restamp after 0476733 (236e840
.. bb8980e) therefore told the build's rebind that the profile was current while its line offsets were still those of
271f9a4: the rebind carried nothing and the samples landed on whatever line now sits at the old offset. The cost grew
with each landing that moved lines in hot functions (spawn route at 0f56319 +0.06%, at 24ea565 +0.78%).

The committed profile carries 0476733's samples to the current tree: `psoxide-pgo rebind` (without `--prune`) onto the
twin moves the keys across the edits since 271f9a4 (28 files, 6 functions moved lines, 0.32% of samples on lines that are
gone), `portable` gives the committed names back and `stamp` records the tree. The build then feeds LLVM the same profile
as 0476733's file unchanged would (rebound bodies identical), but needs no history: `build-disc.sh`'s rebind of a profile
recorded at 271f9a4 asks for that tree's blobs, and the harness's clean stage builds from a shallow clone ("this clone has
no git blob ..."). Do not restamp a profile with this tool version without that rebind first; until the tool fix lands,
carry the last real collection the same way. `rebind --prune` + `stamp` was measured and rejected: pruning drops the
inline-site blocks the unprofiled twin did not inline, so the build inlines less.

Ship builds at 24ea565, spawn route (`[[speed]]` window, mean of the 8 poll offsets), perf-gate:

| profile | text | pad spare | work per frame | frames | perf-gate |
| --- | --- | --- | --- | --- | --- |
| restamped (bb8980e, shipped) | 521,600 | 3,556 B | 4,036,656 | 332.9 | 8.320 |
| 0476733 carried by rebind (this) | 521,984 | 3,172 B | 4,005,557 | 335.9 | 8.380 |
| 0476733 `rebind --prune` + `stamp` | 517,392 | 7,764 B | 4,073,666 (4 offsets) | 331.0 | |

## Function order

`oot.order` is the order the resident functions are linked in, so that code that runs together does not share lines of the 4 KB
instruction cache. Every build follows it (`game/build_layout.rs` `link_order`); `PSOXIDE_LINK_ORDER=-` leaves the order to the linker.
It is written by the SDK's `psoxide-pgo`, from a disc of the same source:

1. Record fetch traces on that disc with the gate's `--fetch-trace`: moving play in several scenes, a cold boot and a scene load.
2. `psoxide-pgo layout`, then `search` with one `--trace` a scene, the boot and the load at a quarter of the weight, then `place`.
   The linker script to give them is the build's `oot-boot.ld`.
3. Copy the order here, build, and check it with `psoxide-pgo followed`.

`build-disc.sh` prints how many of the functions are in the link. Search again before a release when any is missing or a busy function
changed. The boot and load traces are needed: without them `loader::directory_entry`, `vram::Bands::place` and memcpy can land on the
same lines, which delays the title load.
