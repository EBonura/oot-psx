# Room puzzles (the Puzzles owner, module 19)

The fixed-function actors a room's puzzle is built from (switches first; platforms, ladders and blocks follow the same shape) live in
`game/src/room_puzzles.rs`, run by the Puzzles owner (`scene_actors/puzzles.rs`, WORLD chunk 233, mirror 0x80528000, one root
`oot_puzzles_call_run(Op)`). The image is installed last in the Tree workspace (`layout.rs`, group 5, after the Door owner), so it costs
no capacity while the workspace keeps its headroom (oot-ram's model: a new last image fits up to about 34 KB).

## How it works
* A room's actors are a `Set` of plain numbers built from the room's OACT placements (`Op::Init`: actor id, position, yaw, params).
  Their state is the scene switch flags (`ActiveSceneFlags`), which every scene has, and a few counters. No Deku-specific branch.
* `Op::Tick` runs once a tick inside the same lease as the doors (`puzzle_tick` in main.rs, outlined) with what the actors read of the
  game: `Link` (feet position, grounded) and `ItemHits` (the Slingshot/Stick contract: an actor `register`s a hurtable shape each tick and
  `take`s last tick's hit). `Op::Draw` draws from the actor model slot (`vram::ACTOR_MODEL_SWITCH`, cooked from the object with
  `--obj-model`, `--bind` for the segments the display list uses).
* Hooks in main.rs: `construct_tree_room` (Init, per room change), `puzzle_tick` / `puzzle_draw` (called from the existing lease lines), the
  teardown sites that clear `PUZZLES` also clear `ROOM_PUZZLES`. `run_game` keeps its line count (the PGO profile is keyed by line offsets).

## Using it in the next section (Hyrule Field, the Castle, later dungeons)
1. Add the actor's id to the `init` filter in `room_puzzles.rs` and a state struct/phase machine next to `Switch` (port the decomp's action
   functions as one `match` per tick; comment each branch with the function it ports).
2. Cook its model (`Makefile`: `--obj-model ... --obj <object> [--bind N:<object>] --dl-off 0x...`, chunk 23x) and give it a model slot
   (`vram.rs`, `gameplay_objects.rs`; share a slot with a model that is never live in the same kit when you can: a slot costs 168 B resident).
3. Call `construct_tree_room`'s Init for that scene's rooms, and the tick/draw hooks from the scene's lease (`door_on` in main.rs is the
   Deku Tree's; another scene needs the same three calls from its own room-change, tick and draw points: the Op enum does not change).
4. Journeys: a walk fragment (`tests/walks/NAME.walk`, rehearsed on the host with the real Player and scene collision; `tests/walks/make.sh`
   splits a walk at its `wait 41` step when a `NAME.mid.toml` exists, for the pad actions in the middle) and `OOT_PUZZLE_STATE` (gatelock
   builds: [0] torches lit, [4] switches down, [5] scene switch flag 2) for the asserts.

## Not done yet (listed so nobody assumes)
* Dyna collision for the plates, platforms, ladder and blocks. `run_game` accepts one dyna owner per room (web OR chest OR mouth: "multiple
  exclusive room owners"); generalising it means rewriting those lines in place (same line count). The floor plate tests Link's footprint
  instead (he walks through its 18 units).
* The one-point cutscene that frames a first press (the original holds Link and the plate's descent for about 4 s while the camera shows the torch it lights),
  the press sound, the eye's four-texture draw, the eye's facing test, the rusty and crystal switch types.
* Wall webs (`WallWeb`, Bg_Ydan_Sp kind 1) burn on their switch flag or a burning stick tip and are drawn, but have no Dyna wall (Link walks through) and no sparks.
* The golden and timed torch stands (chunks cooked by hand: 10,152 B and 4,316 B) are not drawn: the arena has 2,340 B of slack at its tightest phase
  (`deku-room-kit-ledge-lean`, a chest room with its ledge bank), the stands need about 14.5 KB. The flames draw. `tools/arena-pack-check.rs` derives the Dungeon kit's
  chunks from `Models::load` (a chunk loaded there is in the phases by itself).

## Solid puzzle actors: the Dyna box pool (`dyna_pool.rs`)
Every standing or moving solid of a room's puzzle (switch plate, platform, push block, ladder) takes a slot of `dyna_pool` (6 slots, images in the Dungeon kit's arena, entries in the
pad, no asset). The pool writes a COL image for an axis-aligned box or frustum from its half extents (`BoxSpec`: `half`, `inset` for a sloping side, a
surface type for the top and bottom and one for the four sides), registers the actor in the scene's `Owners` and lends its geometry to every collision
query: `dyna_owners::CollisionSet::new` appends `dyna_pool::views()` to the scene owners' own views, so the Player's floors, walls and ceilings and the attention
and camera lines see all live boxes at once.
* `claim(owners, ActorOwner{profile, slot, generation: 1}, carry)`, `set_box(slot, spec)`, `move_to(owners, slot, origin)` (a mover only changes the origin and the
  registration's transform; `carry` makes Link ride it), `set_enabled`, `release`. The op that owns the actor calls them from its Init and Tick; `release_all` runs at
  every room change (Init) and at the scene teardown (`scene_change.rs`, the kit change) and on the pause-resume line of run_game (Owners asserts that nothing is registered when it drops).
* Reading the world back: Link stands on the actor when `link.background_floor.actor` is its owner (`room_puzzles::Link::floor_actor`, the plate's press); a push block
  reads `link.background_wall` and `Player::push_request()`.
* Surface words: `WALL_PUSH` is wall type 7 (the push block's sides); other wall types go in `SurfaceType::data0` bits 21..25 (`collision.rs`).
* Limits: yaw that is not a multiple of 90 degrees, slanted faces other than the inset frustum, or a cooked shape need the transform kernel and a cooked COL (the
  scene owners' path: mouth, chest, web); at most 6 boxes per room; heights up to 1000, insets up to 2000 (32 bit plane maths).
* Memory: the 6 boxes' COL images (1,728 B) are a reservation of the Dungeon kit's arena (`attach`, from `Models::load`), the entries, parsed Cols and views (824 B) are zeroed pad statics, the code is in the Puzzles overlay except `release_all` and `refresh` (about 450 B resident), and the face table is a named static in the overlay's read-only data (an anonymous const sat in resident `.data`). Against main 86e8687: link slack unchanged (ship 1,248 B, gate A 1,168 B, T 860 B), pad spare ship -880 B, T -464 B, resident text +48 B, arena slack -13 KB (the overlay).
* Host check: `cargo run --release --example dyna_pool_check` in `tools/player-check` (the lib builds; its own `cargo test` and examples are stale against the game API, see NOTES).

## Push blocks (`Obj_Oshihiki`, `Obj_Makeoshihiki`, `room_puzzles::Block`)
A placed block (actor 0xff, params bits 0..3 the size: small 60, medium 100, large 120, huge 200 units a side) and the spawner (actor 0x17d, whose rot z picks the
configuration of `sBlocks` and whose flags pick where the block starts) are blocks of the room's `Set`. A block takes a pool box with the push wall type on its four
sides and a flat top; Link's `Player::push_request` (wall owner, yaw, sign) reaches the tick as `room_puzzles::Push` (a few bytes: the Op is passed by value down the
owner's call chain on the stack). Pushed along the quarter turn nearest his yaw, a block moves 20 units (speed 1 to 4 halves a tick), stops at a wall (`entity_wall_line_test`
from the four points of its middle plane), falls when none of its five floor samples has ground, and a spawned block standing on one of the spawner's three positions sets or
clears the spawner's flags (the block is where it was left the next time the room loads). Not done: a block on another Dyna actor or on another block, the Goron's Bracelet
sizes (large and huge do not move), the pull carrying Link only through `Player::shove`, sound, and the switch-pressing of a block on a plate. Model: chunk 236 (gPushBlockDL
with the silver texture and the Deku Tree's env colour as a tint), vram model slot 14, its `Prm` in the `PUSHBLOCK` pad static (see `gameplay_objects.rs`). The Player's wall
check reaches 3 units further while it holds a block, so the contact survives his standing still (`scene_collision`); host check `block_push_host`.
Journeys: `deku-block-push` (the block of room 3 goes from the ring onto the shelf: 12 pushes, flag 16) and `deku-kneel-burn`.
