# Resident headroom: where the OoT image's bytes go and how a feature gets some

Every `build-disc.sh` run ends its link step with `headroom:` lines (`tools/qualified/headroom.sh`, any map works:
`sh tools/qualified/headroom.sh game.map [base.map]`). The base is the installed library map unless `HEADROOM_BASE` names another.

    headroom: link slack 19,856 B (bss end 0x801F0170, bound 0x801F4F00 = STACK_INIT - STACK_RESERVE 0xB000; the link fails below 0) | pad spare 6,564 B | SDK-bound margin 32,144 B (...) | text ... data ... bss ... pad statics ...
    headroom: biggest statics: PRIMS_TEX 135,168; SKEL_PRIMS_TEX 45,056; ...
    headroom: movers vs base (statics >= 256 B): BBOX_CACHE -28,032; ...
    arena-slack: tightest <phase> N B | tightest gameplay <phase> N B
    window-slack Overworld capacity=321256: bytes each image may grow before the workspace jumps a 64 KB window: forest+10372 ... player_action+1732 hud+0

**Link slack** is the number to spend: the distance from `__bss_end` to the bound the link asserts. Older logs printed "image margin ... to the RAM
bound", measured against 0x801F7F00 (the SDK's 32 KB reserve); that is the SDK-bound margin, `STACK_RESERVE - 32 KB` bigger than the link slack.

## The two budgets

RAM from the top: the stack, `.bss`, `.data`, the loader arena (1,105,920 B, boot code, streamed assets, overlay storage and the actor workspace),
the dispatch pad, resident `.text`.

* **Link slack.** The link asserts `__bss_end <= STACK_INIT - STACK_RESERVE` (`game/build_layout.rs`, `STACK_RESERVE = 0xB040`, 44 KB and 64 B). The shell
  prints the margin against the SDK's old 32 KB reserve (`0x801F7F00`), so the SDK-bound margin must be at least 12,288 B (it was 10,240 with the old 42 KB reserve, raised by 2 KB because the deepest journey path left 256 B). The floor is the stack: the journeys assert
  `OOT_STACK_DEPTH <= 44864` and the deepest paths (scene load with the music engine live, the Deku Tree's room construction: `run_game`'s frame is
  28.5 KB) reach about 42.7 KB (41.8 KB on the full cold-boot journey). It only moves if those paths get shallower. `.data` and `.bss` growth cost margin 1:1.
* **Pad spare.** The arena start must sit at residue `0x4014` modulo 64 KB (the actor-code capacity is a sawtooth in the arena end). Resident `.text` plus
  the statics tagged `.bss.oot_pad` fill the space below it; what is left is the spare. Text growth is absorbed here for free; at zero the whole
  dispatch jumps a 64 KB period and the link fails.

The two trade 1:1. A zero-initialised static moves between `.bss` and the pad with

    #[cfg_attr(target_arch = "mips", link_section = ".bss.oot_pad")]
    static mut POOL: [T; N] = [ZERO; N];

(pad spare falls by the size, margin rises by it; untag to go back). Only zero-initialised statics may be tagged (a zero word is a nop to the hazard
scan over the pad). So `pad spare + (margin - 10,240)` is the real free total; keep the pad spare for text growth (a feature adds 0.5 to 2 KB of text)
and spend the rest of the headroom on statics.

## Mechanisms that keep things out of the resident image

1. **Scene table** (`loader::scene_table`, `collision.rs`). Tables that belong to one scene class live in the arena, in a region the workspace call reserves
   right below the actor workspace (`ASSET_CEILING` is the table's start; the workspace keeps its place at the arena end). The collision bounding boxes
   were a 28 KB static in the pad; now `Class::Overworld` reserves 1,696 x 12 B and `Class::Tree` 2,336 x 12 B (`consumer.rs table_bytes`),
   `Class::Nightmare` none. The table appears and moves with the workspace (`Consumer::new`, `Consumer::resize`, `release_empty`), so the table's users
   rebuild after a reserve: `collision::refresh_cache` re-parses the last blob, `forget_cache` runs before the table goes. `arena-pack-check` adds the
   table to every class phase and fails the pack when a cooked scene has more polys than its class table (`OOT_BBOX_N` in the journeys proves the
   cache is live, otherwise queries silently run through the slower vertex tests).
   **To add a table** (Hyrule Field's, the Castle's): size it by the class's biggest scene in a `pub const` next to its user, add it to
   `consumer.rs table_bytes`, make the user tolerate "no table / too small" (fall back, never fail), rebuild in a `refresh` hook called by the two
   workspace calls, and let `arena-pack-check` read the const (as it does `OVERWORLD_CACHED_POLYS`) and fail the pack when a cooked input outgrows it.
   Mind the phase slack: the table is charged to every phase of its class (Kokiri -20 KB, Deku/lair -28 KB). Never put a table in a class whose phase
   is the arena's binding one (`nightmare-code`).
2. **Pack-time sized tables** (`tools/arena-pack-check.rs` + `vram.rs`): texture slot tables are exactly as big as the biggest cooked model and the pack
   fails when one outgrows them. Same pattern for any per-model table.
3. **Overlays and the actor workspace** (`docs/code-workspace.md`): code that is live in one scene class belongs in an owner image, not in resident text.

4. **Scene manifest** (`scenes/scenes.toml`, `game/src/scene_table.rs`, `docs/adding-a-scene.md`). Scene routing, bundle chunks, spawn rooms, music and kit are rows of one
   manifest and a generated table, not match arms. Resident cost: the entrance table (4 B a row, every decomp entrance of a manifest scene) and the spawn, light-setting
   and fixed-camera blobs of each scene; `make scenes-check` prints it (`scene-table: N B resident`) and fails above 3,072 B. That limit is the trigger for moving the
   blobs into a per-scene chunk (plan in docs/adding-a-scene.md). The first manifest build cost 768 B of link slack and 288 B of pad spare before the entrance
   table was packed to 4 B a row (it was 8); see the REGISTRY landing for the final figures. Never use a `match` with more than a few arms in a function that an
   overlay (`.overlay.*`) inlines: it compiles to a jump table in resident rodata that points into cold code, and overlay-compose refuses it (`cold address escapes a typed direct call`);
   the bundle rows are a const array for that reason.

## Rules that keep it working

* `run_game` keeps its line count and gets no closures: sample PGO is keyed by line offsets (+25 lines there cost 4.5 KB).
* A static's address does not matter to the code, but a new function in a hot module can disturb the profile; check the ship link's
  `rebound ... missing N` line (105 on main 7fccaba) does not rise.
* Measure with `ship.sh` (relaxed ship-style link, 45 s, no disc): it prints nothing but writes `game.map`; run `headroom.sh` on it. Gate feature sets
  (`dekutest`, `bosstest`, `itemtest`, ...) add statics and text: check them too.
* Do not alias live caches. Scratch that is dead between two passes can share bytes only after the passes' order is proved.

## The actor workspace windows (the other cliff)

The actor code workspace (`scene_actors::layout`) holds each class's owner images; an image may not straddle a 64 KB window boundary (windows are
centred on 64 KB multiples), so the capacity is a sawtooth: a single image growing by a few bytes can make the workspace jump a whole window
(+65 KB of arena; main 7fccaba -> b98695b went 321,256 -> 386,792 when the Player action owner grew 1.9 KB). The capacity step of every build
prints `window-slack` for both classes: the bytes each image may still grow before that jump. Read it before adding code to an owner; `hud+0`
only means the Hud image leads every group, so anything it gains shifts the rest. To get slack back: `#[cfg_attr(target_arch = "mips", optimize(size))]`
on owner functions that run only occasionally (the push/pull action and the climb/ledge classification did it for 2.1 KB).
### Install order is part of the capacity (the per-group model)

`LIVE_GROUPS` in `scene_actors/layout.rs` is not a nominal list: `capacity` lays the images out in that order, window by window, so the
list has to be the order the game really installs a group in (main.rs: `ensure` calls at the scene start, then `tree_construct` and
`lair_construct`). With the hint scrubs the Door owner grew from 5 KB to 24 KB; the old nominal order of the Deku group (Skulltula and
Skullwall listed inside the windows' gaps) then needed a whole window more (452,192 against 386,656), the real order did not.
`oot-actors/cc` (host model of `capacity`, copy the folder, `cargo build --release`; `python3 capcalc.py game.map` from `ship.sh`) prints the
capacity of the overworld class, the tree class and every group `g5` (the Deku Tree) and `g6` (the lair), and takes `ORDER=a,b,c` and `GI=5|6`
to try another install order for one group. Result on the scrub tree: real order = 386,656 for both groups; Camera first or the lair's Door before
Gohma (Door ahead of the 57 KB Gohma image) cost the window. Rule: after any owner grows, run the model on its map with the real order and
`window-slack`, and change the order in layout.rs AND main.rs together. The capacity step now runs an exact version of this model at cook time (below).

The capacity step also prints `install-order`: for each live group the order that leaves the least room used (exact search over the install orders
that respect the real flow: the scene-start set first, then the conditional owners Karebaba, Treemouth, Box, TreasureLight, Dungeon, Skulltula, Skullwall,
Door and Gohma; the Hud owner leads), the capacity it gives, and the capacity of the hand order in `layout::LIVE_GROUPS`. When the best order is smaller
the line says what the hand order costs and the group to reorder (`LIVE_GROUPS` and the `ensure` sequence in main.rs). With the real flow the Deku Tree group ends about 35 KB short of its workspace, so a new owner image of up to that size installed last costs nothing (`new-owner` line). Still open: the runtime's ensure sequences are hand-written in `run_game` (scene start, pause resume, scene
change, the Deku Tree's construction); making them walk one cooked order table needs line-preserving edits there.

## Adding an area (Hyrule Field, the Castle): a checklist

1. **Resident bytes.** Read the `headroom:` line of a ship link (`ship.sh` or a build log). Spend `.data`/`.bss` from the link slack, text from the pad spare;
   keep 3 KB of pad spare for the next lane. A zero-initialised static moves between the two with `.bss.oot_pad`. Do not add a per-area static: put per-area
   tables in the area class's scene table (mechanism 1 above) and per-area data in a WORLD chunk loaded with the scene.
2. **Class.** A new area that is neither an overworld scene nor the Deku Tree needs its own `layout::Class` (a row in `LIVE_GROUPS`, a `table_bytes` arm in
   `consumer.rs`, a capacity in the CAPS chunk through `runtime-capacity.rs.tmpl`) and phases in `tools/arena-pack-check.rs`. The Field's collision table is sized
   by its polys: add `FIELD_CACHED_POLYS` next to the other two in `collision.rs` and let arena-check fail the pack when a cooked scene outgrows it. (The Field itself has 1,579 polys
   and fits the Overworld table of 1,696; Lost Woods has 2,210.) The scene itself is a manifest row first: see docs/adding-a-scene.md.
3. **Owner images.** The capacity step's `new-owner` line says how large an extra owner image can be before the workspace jumps a 64 KB window (Tree: about
   35 KB in the real flow order, 41 KB when the ensure order is the best one; Overworld: 6 to 15 KB); `window-slack` says how far each existing image can grow.
   Code that runs in one area only belongs in a new owner image of its own, never in the resident text.
4. **Arena.** `arena-slack` prints the tightest phase and the tightest gameplay phase. The binding phase is the nightmare beat (26 KB slack) because the
   Kokiri early bundle is preloaded there; gameplay phases have 50 KB (Kokiri) and 57 KB (Deku Tree). A table or owner costs its class's phases the full amount.
5. **Pools.** The primitive pools are sized from measured peaks, not guessed: build with `primpeak` (and `nomusic,skelwide` for an uncapped skeleton pool), run the
   area's routes and read `OOT_PRIM_PEAK` / `OOT_PRIM_PEAK_AT` from a journey's last step (`mkpeak.sh` style). Room textured peaks at 2,866 of 3,072 on the
   cold-boot route (the nightmare beat), so a Field view that draws more needs the pool grown or the pools shared (open: room and skeleton peaks happen in
   different frames, a shared pool would hold both for about 1,000 fewer entries).
6. **Gates.** `OOT_BBOX_N` (scene table live), `OOT_STACK_DEPTH <= 44864`, the window-slack/new-owner lines in the build log, the spawn fps (`tools/perf-gate/run.sh`,
   7.320 on main) and the arena check.

## Room kits: assets and owner images scoped to the rooms that need them

A dungeon room with a chest (later: keys, maps, a get-item model) needs about 30 KB the scene's kit does not carry, and the arena's tightest gameplay phase
(`deku-ledge-load`, 16,840 B of slack) cannot hold it next to the 95 KB ledge clip pair. The room kit loads those assets for the room that uses them and gives them back.

* **Arena order** (`gameplay_objects.rs`): `[scene bundle][objects][focus][guard][hurt] | ledge (demand-loaded) | room kit`. The ledge clips are loaded when the Player
  classifies a ledge or climb (`sync_ledge`) and `release_ledge` drops them with no disc read. `Models::admit_room_kit(code, &RoomKit)` releases them, installs the owner
  images the kit lists (`RoomKit::owners`: their packages stage above the hurt clips, so they go before the chunks), then loads `RoomKit::chunks` in order and records the
  marks (`OOT_ROOM_KIT = [live, base, end, mark after the last retire]`). `retire_room_kit()` releases exactly back to `base` (refused when something was loaded above
  the kit; `OOT_ROOM_KIT[3] == [1]` after a clean round trip). Owner images stay installed until the scene's code is retired. A failed admit releases what it took.
* **Ledges, climbs and blocks keep working in a kit room.** The arena order is `[focus][guard][hurt][clip bank][kit]`: the universal clip bank (`CHUNK_CLIPS` 240, `oot-extract --clip-bank`: 33 clips,
  the weapon variant's ledge, vine, free-climb and block clips at 0..=26 and the six empty-hand clips parked at 27..=32; packed, 59,036 B) is loaded once with the other action clips at scene entry
  (`admit_hurt_clips` -> `admit_clip_bank`) and stays for the whole scene, in every combat scene. Nothing is read from the disc when Link meets a wall, a ledge or a block, and a room change
  retires and admits the kit only. The weapon variant is switched in RAM (`Models::sync_ledge` -> `swap_ledge_variant`: six `AnimDesc` swaps inside the resident bank). oot-player appends the swim clips
  (33..=40) and `climb_startB` (41) to `ledge_specs`/`build_clip_bank`; `bank_valid` (`player_ledge.rs`) lists the expected frame counts. `arena-check` proves every kit phase on top of the bank.
* **A room change reads the disc as little as possible** (oot-ram 11-01; trace: `loadstat` feature prints `L<lba> N<sectors> V<vblanks>` for every CD read). A random read costs about 21 vblanks plus 0.4 per sector, a follow-on read 3 to 5. Three
  mechanisms: (1) the pack directory is resident (`loader.rs` TABLE: 8 B a chunk in the padding, built once in `init_result`, binary search by id; `arena-check` fails the pack when it has more chunks than `TABLE_MAX`, 1,000 chunks are 8 KB),
  so no lookup reads a directory sector (a room change used five, 104 vblanks); (2) a kit is ONE bundle chunk (`chunk_bundle.rs`: count, lengths, 4-aligned parts; `chunk-cp --bundle`): the chest set, the reward's model and message are built into
  `room_252..257` (one per reward) and `room_258` (the chest set alone, for rewards the resident image holds) by `make pack-assets`, and `Models::room_kit_load(bundle, parts)` splits the views, so the kit costs one read (6 reads before);
  (3) the Door op's peek keeps the room's actor list (up to 1 KB, on `change_tree_room`'s stack) so the list is read once. A new chest reward adds one `reward_bundle` arm and one `--bundle` line in the Makefile; a scene with more rooms adds nothing.
* **VRAM**: the chest uses `vram::chest_slots()` (2 textures, uploaded with the actor atlas), the get-item reward `vram::reward_slots()` (4 textures); the torch's model slot
  10 and `ACTOR_MODEL_SLOTS` are untouched.
* **Owner images in the Tree** (`layout::LIVE_GROUPS` g5 lists Box and TreasureLight last): the capacity model places images first-fit like the SDK (a later image fills an
  earlier gap). With the TreasureLight image compiled for size (14,456 B) both fit the Deku Tree's 385,496 B workspace; the capacity step prints the use of each group and the
  largest extra image that still fits. A kit whose owner images grow past that costs a whole window the arena cannot give the Tree today.
* **The arena check derives its kit lists** (`tools/arena-kits.rs`): the Forest, Interior, Dungeon and Boss kits are read from `Models::load` itself (every `CHUNK_` load, its `if forest` / `else if kit==Kit::Boss` condition evaluated for the kit, in load order), the kit bundle chunks from `chest_site.rs` (`reward_bundle`, `PLAIN_KIT_BUNDLE`),
  so a new chunk loaded in `Models::load` is in the phases without touching the tool. A construct it cannot evaluate (a `match` around a load, a condition on something other than the kit) fails the pack, and so does a `CHUNK_` constant the game names that no phase
  accounts for (an `arena-check FAIL: the game loads chunks no arena phase accounts for` line). Keep the loads of a kit in `Models::load` as `let x = if cond { ... view!(.., CHUNK_X) ... } else { None };`.
* **How a new kit opts in**: (1) put its owner images in `LIVE_GROUPS` for the classes whose rooms use them (last, in install order) and check the `install-order` line;
  (2) give `arena-pack-check` a phase for the room (`deku-room-kit-<reward>` is the template: owner package staging, then the chunks on top of the clip bank);
  (3) have the room-entry code build a `RoomKit` from the room's actor list (the owners and WORLD chunk ids, in load order) and call `admit_room_kit` before the room's
  actors are constructed and `retire_room_kit` on a room or scene change; (4) read the chunks with `room_kit_chunk(i)` in the order given; (5) assert `OOT_ROOM_KIT` in the room's journey.
* **Room 3** (small chest and a pushable block) is no longer a special case: the push clips are in the universal bank, which is under every kit.
* **Open**: the call site (oot-items: the Slingshot chest in Deku Tree room 2), the room-2 journey that walks every edge of the room with the kit resident, and the measured
  length of a room-2 round trip (kit retire + ledge bank reload).

## Packed animation clips (oot-ram, 10-31)
The 66-channel clip banks are stored packed (SKM `AnimDesc.flags` bit 1, format in `game/src/clip_pack.rs`): per clip and per channel a base value and the bit width of the channel's
span, bit-packed over the frames; a constant channel costs nothing but its base. It is lossless (a decoded frame equals the raw frame) and cuts every bank to 40 to 60 percent:
child Link 161,888 -> 94,500 B, focus 60,540 -> 26,056, hurt 30,580 -> 20,000, guard 9,048 -> 4,296, the lean ledge and climb bank 75,672 -> 38,996, the full one 95,140 -> 47,708,
the forest ledge bank 28,312 -> 14,400, adult Link 115,100 -> 79,680 (title only). The cook packs with `--pack-clips` (Makefile) and **proves every clip frame by frame with the game's own decoder**
before it writes the file (`pack_clips_if`; `cargo test` in tools/oot-extract has the codec tests); a clip that would not shrink stays raw. `Skm::new` validates every packed block, `Skm::frame` decodes
into a four-slot ring (`Skm::unpack`, 792 B in the pad) and returns the same `&[i16]` as before: a caller may hold the frames of up to three other packed decodes at once (`compute` holds two).
To pack a new bank: add `--pack-clips` to its cook line. A bank whose consumer reads the raw animation bytes without `Skm::frame` must not be packed (none does today).
