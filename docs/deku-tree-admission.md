# Inside the Deku Tree: dungeon admission

Status on branch `feat/oot-deku-on-nofloat-2026-10-16`: the admission work of `feat/oot-deku-admission-2026-10-16` (base `a790b54`)
merged onto the no-float build `8239f88` (zero float, zero 64-bit helpers; SDK b5365b18, editor c096eee0).
Walking out of the Deku Tree's Mouth now loads the Deku Tree scene (ydan, room 0) with its
mesh, collision, spawn and light setting, plays it under the gameplay camera with the full
Player (sword, shield, hurt clips, ledge climb, targeting), and the scene's exit polygon returns
Link to the clearing. Only the five bushes are admitted (through the Forest owner): room 0 is empty
of Skulltulas, Skullwalltulas, Babas, the web, the chest, the hearts and the Navi hints. This file records what is built, how it fits the
limits, what was measured, and the exact work that is left.

## What is built

| Piece | Where |
| --- | --- |
| Entrance 0 (spot04 exit list entry 0: exit polygons 1492 and 1493 inside the Mouth) resolves to ydan spawn 0, black fade. `SceneId::DekuTree`, `DEKU_FROM_KOKIRI`, `respawn(0)` | `scene_runtime.rs` |
| Return: ydan exit entry 0 (entrance 0x209, polygons 108 and 109) resolves to Kokiri spawn 1, white fade. Spawn 1 starts in room 1 (`Spawn.room`), so the return requests and finishes room 1 like `Room_Init` does (`spawn_room`) | `scene_runtime.rs`, `main.rs` transition arm |
| Room 0 mesh (chunk 48, 105,628 B) and scene collision (chunk 49, 64,160 B) load in the forest bundle's place through the Mode lease: `load_forest_bundle(dungeon = true)`, no new owner root | `scene_bundle.rs::load_dungeon`, `scene_actors/mode.rs` |
| Light setting 0 (`LIGHT_MODE_SETTINGS` scenes hold it until an actor switches it) and spawn list, resident: 44 B OENV (the extractor keeps the first setting, `--env-first 1`) and 24 B | `main.rs` (`YDAN_ENV`, `YDAN_SPAWNS`, `apply_scene_env`) |
| New `Kit::Dungeon`: sword and shield banks like the interior kit, plus the combat set (focus, guard, hurt clips and the ledge clips). `Kit::combat()` replaces the `Forest` checks in the clip admission | `gameplay_objects.rs` |
| `SceneId::follow_camera()` selects the follow camera, camera collision, sword gate, ledge classification and the end-of-tick attention phase for Kokiri and the Deku Tree. The backdrop is the fog colour (skybox id 0x1D is never drawn) | `scene_runtime.rs`, `main.rs` |
| Extraction: `make ydan-extract` (also run by `make extract`): mesh, COL, TRN, spawns, OENV, room 0 OACT | `Makefile`, `tools/oot-extract` |
| Pack: chunks 48 and 49; `arena-check` has twelve `deku-*` phases | `Makefile`, `tools/arena-pack-check.rs` |

Test-only build features, all off in the shipping disc: `dekutest` (Link is placed on the mouth exit
polygon, then on the room 0 exit polygon 400 ticks later), `mouthtest` (Kokiri reloads at spawn 1 and
the pad does the real Mouth meeting, choice and opening), `dekustay` (no return, for frame rate).

## Bugs found on the way

- The transformed `Bg_Treemouth` collision is 866 bytes and its scratch (`background_scratch`) was 216
  words, 864 bytes. The Mouth's first update in room 1 panicked (`original mouth transform bounds`).
  Nothing could reach room 1 before the ledge climb, so the Mouth had only ever run in host checks.
  The scratch is 218 words now.
- The overlay code capacity the runtime computes (`scene_actors::layout::capacity`) is a sawtooth in the
  absolute arena end: 64 KB period, 65 KB tall (about 315 KB to 379 KB for the current owner images).
  The offline `runtime-capacity` model used a fixed address, so a layout change could pass `arena-check`
  and fail on the first clip load. `tools/qualified/build-disc.sh` now feeds the model the real arena
  start of the link, and `build_layout.rs` pads the dispatch section so the arena start keeps the
  residue just past the drop (2 KB above it), which holds the capacity on the low branch (315,860 B,
  against about 321,600 B on the base layout).
- `skipfront` + `skipprologue` builds panic at start (`initial scene action resources`, the hurt clip load
  returns `Arena`) on the base too, so the quick Kokiri start cannot be used for tests.

## Resident image

The 944 B of spare of the base did not hold this feature (it needed about 1,540 B). Derived `Debug`
now expands to nothing for the game crate (`-Zfmt-debug=none` in `game/.cargo/config.toml`): every
`expect` on a `Result` kept its error type's Debug impl and `core::fmt` resident for a panic message the
handler never prints, 15.8 KB of image. No shipping code formats a Debug value.

| | base | this branch |
| --- | --- | --- |
| `__bss_end` margin to `0x801F7F00` | 944 B | 9,648 B |
| resident text growth before the arena residue costs a 64 KB period | not modelled | 4,712 B |
| soft-float call sites (ratchet 3623) | 3623 | 3623 |

Both numbers bound the next work: text growth above 4,712 B, or any bss/data growth above 9,648 B,
fails the link loudly. Raise the residue constant in `build_layout.rs` (2 KB of capacity per 2 KB of
text) only after `arena-check` has been run against the new capacity.

## Arena

`arena-check` passes with the real capacity (315,860 B). The largest existing phase is still the
nightmare, 1,104,496 B of 1,105,920 B. The Deku Tree phases peak at 806,400 B (`deku-ledge-load`; the Forest owner install in the tree is
745,144 B), so about 299 KB of arena is free for the room 0 actors: EnSt model 27,376 B, Deku Baba bank
(chunk 43, 21,140 B), chest model and collision 24,880 B, plus the web and EnSw banks that are not cooked yet.

## Evidence

All journeys run with `psoxide-gate run <journey> --disc <disc> --no-hw` from a cold New Game.

- `tests/journey-deku-mouth.toml` (build with `mouthtest`): 19 of 19 pass. Kokiri reloads at spawn 1, the
  Mouth meeting plays (Meeting, the Yes/No choice, Yes), the Mouth opens, Link walks in, the exit
  polygon starts the fade (`OOT_EXIT_CONTACTS`), the scene id word goes 85 to 0 and room 0 renders under
  `INSIDE THE DEKU TREE`. Frames: `mouth-approach`, `mouth-talk-*`, `mouth-transition`, `mouth-inside`.
  The test hook stands Link at the choice spot once the opening has finished, because the Meeting
  walks him back into the tunnel 1,400 units from the Mouth (its player cues, as in the original) and
  the walk through the tunnel is a separate route.
- `tests/journey-deku-admission.toml` (build with `dekutest`): 24 of 24 pass. Entry, the five bushes
  drawn, four sword swings with the grass cut counter rising (the hook equips the Kokiri Sword), a walk,
  the Pause round trip inside the tree, and the return to Kokiri spawn 1 in room 1 with the clearing and
  Navi back.
- Frame rate (`tools/perf-gate`, spawn window of the New Game route; base measures 5.200 fps and 20.05
  ticks per second, the committed pin is 5.160 and 20.01): this branch 5.160 fps and 20.01 ticks per
  second, so -0.8% against the base and exactly the pin, inside the 5% gate. The commit with only the
  Debug flag and the arena residue (`935ce5b`) measures 5.200, so the 0.8% comes from the layout the
  Deku Tree code leaves, not from a per-frame cost that was found. Room 0 of the Deku Tree, same method
  with `dekustay`: 19.86 presented fps (3.02 vblanks per frame), 20.01 ticks per second. The camera sits
  in a small room with five bushes; this says nothing about rooms with the Skulltulas and Babas.
- `arena-check` (real capacity 315,860 B), the post-link hazard and stack guards, and the soft-float
  ratchet (3623) pass in `tools/qualified/build-disc.sh`.

## Merge onto the no-float build

The deku commits added no float or 64-bit arithmetic, so the merge needed no conversion: `tools/check-no64.sh`, the
soft-float and int64 ratchet (0 and 0) and the SDK symbol gate pass, and the capacity model still gives 315,860 B
(the low branch). Numbers against the no-float base `8239f88`:

| | `8239f88` (editor c096eee0) | this branch |
| --- | --- | --- |
| `__bss_end` margin to `0x801F7F00` | 10,476 B | 9,948 B (the `-Zfmt-debug=none` flag is worth only 3.7 KB since the no-float image dropped most of `core::fmt`) |
| code capacity (`arena-check`) | 322,684 B | 315,860 B |
| Kokiri spawn, `tools/perf-gate` | 6.260 fps, 19.97 ticks/s | 6.180 fps, 20.01 ticks/s (-1.3%) |

The editor pin (c096eee0 instead of 14b79c70) is neutral: the base rebuilt on it measures 6.260 exactly. The -1.3% is not the
code capacity (an 8 KB larger arena start residue, 324,052 B, still measures 6.180) and not the Debug flag (a build without
`-Zfmt-debug=none` also measures 6.180); the main loop swaps `scene_id == Kokiri` for `follow_camera()` in about twenty
places and adds the Deku Tree arms, and no single per-frame cost was found. Open.

## journey-deku-entry

`tests/journey-deku-entry.toml` (about 2,300 steps, 98,000 to 100,000 ticks: crawl, sword, 84 grass cycles, shield purchase,
Forest return, 246 checks) is a pad route, and the gate has no branches, so a position the route reaches by coasting differs
by 5 to 25 units between builds (the sim runs at a fixed rate while a build's load times shift the tick phase of every pad
hold). On `8239f88` it stopped at step 127 (the crawlspace zone is 16 units wide, x -793..-777, and Link arrived at -794); on this
branch's first build at step 153 (x -257 at the chest, window -251..-223). It is no longer tied to one build:

* Closed-loop settle pairs at every place the route needs a position: a low-stick push toward the window from each side, each
  a `hold_until` that is a no-op when its condition already holds, followed by a 20-tick rest. Places: the crawlspace zone, the chest
  front, the two corners of the chest-side corridor, z before the westward grass leg (a rock near z 1586 stops a leg that
  starts too far south), z before the chest-front leg, the legs of the Shop detour (each leg's lateral drift), x before the Shop
  door, and the door push in three legs.
* Camera yaw windows near half a turn read the yaw as an unsigned 16-bit value (30500..35000): the Parallel relatch yaw is 31712
  on one build and exactly 32768 on another, and the signed window 31000..32700 split at the wrap.
* The chest-front height window is 170..190, not exactly 178 (the slope under the chest changes it with x).
* `gateseed` (test-only feature, off in the shipping disc): the grass-drop random generator is seeded with 1, not the frame
  clock, so the rupee income (the route needs 40 and cuts 70 times) does not depend on load times. The shipping disc, with the
  clock seed, also passes, so the feature is a convenience for a reproducible run, not a requirement.

Passes 246 of 246 on: the shipping disc (clock seed), the `gateseed` build, and the no-float base `8239f88` (see NOTES for the
run list). Probes: `probe/mk.sh` inserts position probes (a failing `eq 99999` assert prints the value) into a copy of the
journey, which is how each window above was chosen from a passing and a failing build.

## Remaining plan

Room 0 holds 27 original placements, in `ydan_room_0.oact` order: EnSw 0x95 x3 (Skullwalltula, wall),
EnSt 0x37 x3 (Skulltula, ceiling), EnKusa 0x125 x5 (params 0xff01, bushes), EnDekubaba 0x55 x3, EnBox
0x0a (params 0x823), BgYdanSp 0x0f (floor web, params 0xfc5), ElfMsg 0x11b x9, EnItem00 0x15 x2
(params 0x2c03 and 0x2d03, hearts). In dependency order:

1. **Dungeon owner (module id 1, chunk 125).** `Scene::Dungeon` exists in the enum and in `consumer.rs`
   (chunk 125) but has no publication and `layout::capacity` rejects it. Add `scene_actors/dungeon.rs`
   with typed roots (init, update, collide, draw, destroy for the room), `OOT_DUNGEON_DESCRIPTOR` and
   `OOT_DUNGEON_CALLS`, the `OOT_DUNGEON` linker window (`build_layout.rs`), the entry in
   `tools/qualified/prepare_plan.py`, `run_guards.py` (images and roots counts),
   `runtime-capacity.rs.tmpl`, `ACTOR_DUNGEON_PACKAGE` and chunk 125 in the Makefile, a live group
   `[Hud, Dungeon, Player, PlayerAction, CollisionEngine, Camera]` in `layout.rs` and `arena-pack-check.rs`
   (code-parse-125 and the install phase). The `Scene::Dungeon` slot of `publications()` is already
   `None` and waiting. Expected resident cost: about 60 B of veneer and 16 B of publication per root.
   Then re-measure the residue: the new image enters every Deku Tree group, and the capacity drop moves.
2. **Services the original packets require and the port lacks.** `st::world::Services` and the EnSw
   equivalent take an admitted engine adapter: ceiling ray (the collision engine has `entity_ceiling`),
   collider registration (cylinders and a sphere, AT/AC/OC through `actor_collision`, as Karebaba does),
   effect spawning (dust, the death flames), Item00 drops (`collectible`, shared with the grass drops),
   and the blur. There is no no-op implementation by design. Implement them once, in the Dungeon owner,
   with the existing `ActorSystem` identities (`bind_native_enemy`, `bind_background`).
3. **Sources and banks.** The reviewed packets live in the bundle-only branches
   `native-deku-tree-web-installed` (727f242f), `native-en-st-room0-installed` (db9cf5e4) and
   `native-en-dekubaba-installed-light` (8cafaebf); all three merge clean onto the base. Their
   extractor part for the web bank (`732ff75`) and the EnSw bank are not cooked. Apply them in the order
   web, EnSt, Baba; pick the EnSt of `st/` over the campaign branch's second implementation.
4. **Main loop.** One lease per phase, like the Mouth: create the room's actors after the Kokiri/DekuTree
   arm (the arm already requests and finishes the room), update before the Player tick for the web (it
   consumes the previous Dyna floor owner), register contacts with the sword quads
   (`melee_at_hit` is `Some(false)` in the tree today; the Dungeon owner must publish the real one),
   draw after the room and before Link, destroy on every exit and on the kit change. Replace the
   `scene_id != DekuTree` special case in the `melee_at_hit` branch.
5. **Pickups.** Done for the bushes: the Forest owner is admitted in the tree, `Kit::Dungeon` loads the
   grass bank, the scene's placements fill the pool through `reconstruct_scene`, and the sword-hit, prop,
   currency and draw phases select on `follow_camera`. The two hearts are still inert: `classify` only
   knows rupee Item00 (`params & 0xff <= 2`) and the drop table has no heart model.
6. **ElfMsg (`elf_msg.rs` on the Room0 branch) and EnBox** (the Box owner exists; the chest model and
   collision are Forest kit objects and join `Kit::Dungeon`).
7. **The rest of the interior** (room 1 onward: shutter, platform, Hintnuts, Slingshot, ladder, vine,
   web descent, swim) and the Gohma, blue warp and Emerald are the overlay-stack branches
   (`native-wp04-opening-union`, `native-interior-object-ownership`, `native-en-box-profile`) and
   nothing on any ref. Room 0 needs only the neighbours of the web descent (room 3) once the web breaks.
8. **Route.** The cold route from the New Game to the Mouth (sword chest, shield, Mido stepping aside,
   the river crossing by the ledge climb, the tunnel) is not authored. Until it is, the Mouth journey
   starts at spawn 1 and the tunnel walk (2,813, 0, -563 to the clearing) stays a test hook.
9. **Pad route fragility.** Done (see journey-deku-entry above).

## Dungeon owner and the Room 0 floor web (2026-10-17)

The Dungeon owner (module 1, chunk 125, link 0x80428000) is built and admitted in the tree after Camera (the install
order matters for the capacity model: any earlier place shifts it by a 64 KB window). It carries the Room 0 floor web
(Bg_Ydan_Sp, placement 15): `web_floor.rs` (original action in fixed point, differential-tested against the f32 original in
`tools/fixed-check/tests/web_floor.rs`), `web_world.rs` (pool identity, Dyna floor, kill/Destroy, draw), chunks 50..52.
The hole in the scene collision under the web is covered: Link stands on it; a landing from over 750 units within 80 units of
its centre breaks it (disabled collision, destroyed switch 5) and he falls to the basement. Journey `tests/journey-deku-web.toml`
(build with `webtest`). Still open from the plan above: EnSw (no packet exists), EnSt and EnDekubaba (packets in the bundle
`_archive/branch-bundles-2026-10-15/oot-psx.bundle`, f32 code, must be ported to nf::W/S like karebaba), the engine services they
need (colliders, drops, effects), burning the web (needs a lit Deku Stick).

## Rooms beyond room 0 (2026-10-19)

The tree is no longer room 0 alone. The 12 rooms of ydan (0 to 11) are packed: meshes 1 to 11 as chunks 161..171 (`160 + room`), the actor
lists as 177..187 (`176 + room`, room 11 has none: an empty list), and the scene's transition actors (TRN, 12 joints) as chunk 188.
`make ydan-extract` writes them (`data/rooms/ydan_room_N.prm`, `data/scenes/ydan_room_N.oact`).

- One room is resident. `scene_bundle::load_dungeon` reserves a room slot of 53 sectors (the largest room, 3 at 107,056 bytes) and streams room 0 into it
  with `loader::load_into`; every other room replaces it in place (the arena is a stack and the banks above the bundle cannot move).
  `tools/arena-pack-check.rs` fails the pack if a room outgrows the slot; the tree peak is `deku-ledge-load` 874,040 of 1,105,920.
- The room joints are the scene's En_Holl actors: `transitions::Trn::next_room` now also models `ENHOLL_V_INVISIBLE` (type 2: a cylinder of radius 120
  around the actor, height band 50..200, above = front room, below = back room, `EnHoll_VerticalInvisible`), next to the horizontal invisible ones.
  Joint 9 (0, -320, 0) is the web hole: falling through the broken web enters room 3; 3|9 is vertical, 7|3 horizontal. The nine Door_Shutters
  (id 0x2e) are the Door owner's (see "Doors" below).
- `change_tree_room` (main.rs): a black frame, the old room's native owners take their Destroy (`destroy_web`), the new mesh and its actor list stream in,
  the pool swaps placements (`request_original_room`, finished by the next update) and `construct_tree_room` builds the new room's Dungeon, Skulltula and
  Skullwalltula actors in one lease. `bind_native_enemy` no longer pins room 0 for Babas, Skulltulas and Skullwalltulas.
- Not done: the load is a stall behind a black frame (no overlap of two rooms as the original draws them while Link stands in a joint), the rooms use room 0's
  light setting (room 7 is visibly too dark), the other rooms' non-enemy actors (torches, switches, webs, chests, lifts) stay inert placements.
- Journeys: `tests/journey-deku-rooms.toml` (build `dekutest,webtest`: the web hole opens onto room 3, which draws and builds its three Babas) and
  `tests/journey-deku-tour.toml` (build `dekutest,treetour`: Link is set across the joints 7|3, 3|9 and the web hole in turn; each room, its Baba count and a frame).
- Gate builds: `gatetrace` costs about 3.3 KB of resident text. A journey build with `dekutest,webtest,gatelock,gateseed` leaves 1.4 KB under the dispatch
  boundary; add `gatetrace` only for chain and fps comparisons on builds that have room for it.

## Doors (2026-10-24)

The nine Door_Shutters (actor 0x2e of the scene's transition list, `z_door_shutter.c`) are in: `tree_door.rs`, run by the **Door owner**
(module 15, chunk 145, mirror 0x804A8000, `scene_actors/door.rs`: two roots, `door_init` builds the room's set from the TRN and the
flags, `door_run` is the tick or the draw). They were first written into the Dungeon owner, whose image then outgrew the 6,388 B left
in the tail of the Deku group (capacity 315,552 B is a sawtooth in the arena end, one more window costs 64 KB and the arena has 8,488 B
to give), so the door code is its own image placed after the Dungeon's in that tail: 5,180 B, 1,208 B of tail left, capacity unchanged.
The owner is the 16th: `Scene::Door = 15`, `Registry<16>`, `layout::LIVE_GROUPS` row of ten, publication plan 139 roots in 16 images.

What the doors do as the original: A in front of a door (range 20 across, 15 high, under 50 deep, facing it within 0x3000) opens it (rises 200
units, velocity 3 a tick up to 15) and carries Link through (`Player_Action_80845CA4`: first waypoint tested at 30 units, then 120 units on
at 5 a tick, control back when he stands still within 20); the room he walks into is requested when he is 20 units past the door plane
(`change_tree_room`); the door closes once he is 50 units away (`DoorShutter_Close`: velocity 20, 30 when it bars behind him). A type 1
(FRONT_CLEAR) or type 2 (FRONT_SWITCH) door entered from its back room bars when that room is not clear or its switch not set: Link sees the
bars drop (`PLAYER_CSACTION_2`, the 46-frame clip, 32 updates), the door waits, and unbars (5 steps of a fifth) when the clear flag
(permanent or temporary; the door sets the permanent one) or its switch is set. The door model faces the room Link is in; the bars are the
shared bars model of the scene's object (`tree_door_bank.rs`, parsed once by the Mode owner's kit load).

Not ported, and why: the one-point cutscene that looks at the door when it unbars (Navi attention camera), the door sounds, the closing
quake and dust ring, Navi's text on a barred door (`naviTextId`), the camera switch at the doorway (`Camera_ChangeDoorCam`), and the overlap of
the two rooms during the walk: the room change is the black-frame stall described above. The Hintnuts of room 1 and the switches (floor and
eye puzzles) are not ported either, so the journey stands for them with SELECT.

Journey `tests/journey-deku-door.toml` (build `skipfront,skipprologue,dekutest,doortest`): all nine doors in both directions, 146 checks.
Bugs the doors uncovered: the meadow Karebaba install ran in the Tree's room 1 (it tested `follow_camera() && cur_room == 1`; room 1 of the
Tree is only reachable through a door, so no earlier journey met it), and the gatetrace lease buckets indexed past their table for owner 15.

Why the edits of `run_game` in this change keep its line count: the committed sample profile (`pgo/oot.prof`) binds by line offset inside a
function, so one added line in `run_game` re-places the hot functions after it. Measured on the spawn gate (8.020 fps on main): main with ONE
blank line at the top of `run_game` 7.840 fps and `run_game` 5 KB bigger; this change with its new lines as written 7.82 to 7.94 fps; the
same code folded onto the lines it extends (comments as block comments) 8.000 fps with every hot function up to `run_game` at its old address.
A fresh profile of this tree (collected, not committed) measured 7.860 fps: the profile is worth re-collecting once the open lanes have landed,
and until then a change to `run_game` should not add or remove a line.
