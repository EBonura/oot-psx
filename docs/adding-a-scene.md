# Adding a scene

A scene the player can enter is a row of `scenes/scenes.toml`. The runtime table (`game/src/scene_table.rs`) is generated from it, so a scene that fits an
existing class and kit needs the row, the cook (also from the row) and its journey, and no Rust.

## What the manifest decides

`SceneId` is the row's index. From the row the runtime reads the original scene id, the title shown on entering, the workspace class (overworld, tree,
nightmare), the object kit (forest, interior, dungeon, boss), whether the gameplay follow camera runs, whether the light setting is held or follows the clock,
the music track, the spawns that start outside room 0, the bundle (which chunks load, how) and the scene chunk with the spawn, light-setting and fixed-camera blobs.
Entrances come from the decomp's `entrance_table.h`: every entrance whose scene is in the manifest becomes a table row with the fade its transition type names
(`TRANS_TYPE_FADE_WHITE` white, `_BLACK_FAST` fast black, everything else black). `[[entrance]]` rows replace a decomp row by index (the port's own routing) and
name an entrance for code that starts a transition itself. `Continue` and exit-list routing both read this one table, so a saved entrance of any manifest scene continues.

## Steps for a scene cooked from its row alone (the way new scenes go)

1. Add a `[[scene]]` row. Set `chunk_base` to the next free block (the rows list the blocks in use; a scene takes `2 * rooms + 3` ids from its base:
   room meshes, then the collision, the transition actors, one actor list per room, then the scene chunk). Leave `room_chunks`, `col_chunk` and `trn_chunk` out.
   `name` is the ROM name (`spot00`), `id` the scene-table index from `third_party/oot/include/tables/scene_table.h`.
   `navi_hints` is the scene header's `SCENE_CMD_SPECIAL_FILES` hint file (`naviQuestHintFileId`: 0 none, 1 overworld, 2 dungeon), read from the ROM's scene file.
2. `make scenes` (regenerates `game/src/scene_table.rs`; `make scenes-check` fails when it is stale and runs before `make pack-assets`).
3. `make extract` cooks it: `oot-extract --scene-cook` runs the extractor once per output (room meshes with their baked static actors, actor lists, collision,
   transition actors, spawns, light settings, fixed camera) and `--scene-pack-list` feeds the pack, so the Makefile has no per-scene lines.
4. The arena check gets a phase for the scene from its row (`tools/arena-pack-check.rs` reads the manifest). It fails the pack when the scene's
   collision has more polygons than its class's table (`OVERWORLD_CACHED_POLYS`, `TREE_CACHED_POLYS` in `collision.rs`) or a room outgrows the slot.
5. A journey enters the scene (a Continue from a card whose saved entrance is one of its entrances works for every scene, no hook) and asserts the scene id,
   `OOT_BBOX_N` (the collision cache is live), the stack depth and no load error. Copy `tests/journey-field-enter.toml`.
6. Unported actors: the cook writes `data/scenes/<stem>_room_N_actors.txt`: the actor ids of each room's list with counts, names and whether the game source mentions them (a heuristic: an actor nobody mentions is skipped silently, kept in the pool with the unknown profile that neither updates nor draws), so the survey of what a scene
   still lacks is a file, not a guess.

Scenes whose rows carry `room_chunks`, `col_chunk` and `interior_chunks` (the five that existed before the manifest) keep their chunk ids and their Makefile cook
recipes; moving them to `chunk_base` needs a new pack, so it is a separate, byte-checked change.

## When a scene needs code

* A new workspace class (a bigger collision table, different owner groups): `layout::Class`, `consumer.rs table_bytes`, the capacity step and arena phases
  (see `docs/resident-headroom.md`, "Adding an area"). The Field fits the Overworld class (1,579 polygons against 1,696); Lost Woods (2,210) needs the Tree-sized table.
* A new object kit: `gameplay_objects::Kit` and its admission. The Field reuses the forest kit.
* A new music area: a `MusicArea` the manifest names and a bank in `music.rs` (`track_of` maps each to its `Area`).
* Scene-specific content (Mido, a chest, a boss) is keyed by kit and class in the owners, not by scene.

## Scene chunks (spawns, light settings, fixed camera)

The spawn list (12 bytes a spawn), the light settings (44 to 492 bytes) and the fixed camera (16 bytes) of a scene live in the scene's own WORLD chunk
(`scn` in the row; `oot-extract --scene-scn` writes `data/scenes/<stem>_scene.scn` from the cooked blobs at the end of `make extract`, and the pack list
carries it). `game/src/scene_data.rs` reads the chunk of the scene whose blobs are asked for into one sector-sized buffer in the padding, so the resident
cost is 2 KB plus 8 bytes of directory for any number of scenes (before: 5 scenes cost about 1.3 KB, the Field would have added 0.8 KB). A scene's chunk is
read the first time one of its blobs is asked for (`scene_spawn` at scene change, `apply_scene_env` at entry) and not again until another scene's blobs are
asked for. Do not hold the slices past the scene, and do not ask for another scene's blobs while one is being played (the title's and the boot's reads
of Kokiri's light settings are the only cross-scene reads left).

A scene chunk is at most one sector (the cook fails above 2,048 bytes). A scene with `chunk_base` takes the id after its last chunk (`chunk_base + 2 * rooms + 2`),
so a block is `2 * rooms + 3` ids; the older rows list theirs with `scn`.

What is still resident per scene: a scalar row (`BUNDLES`, the match arms of the generated accessors) and the entrance table at 4 bytes a row (every decomp
entrance of every manifest scene: 165 rows with the Field). The entrance table is the next thing to move out of the image (a chunk read when an exit is
taken); `make scenes-check` prints its size and fails above 3,072 B.
