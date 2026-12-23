# Gohma's lair (ydan_boss)

The Deku Tree's boss room, `SceneId::DekuBoss` (original scene id 17). Entered through the tree's exit-to-lair entrance 0x40F (spawn 0, room 1), left
through the blue warp to Kokiri Forest (entrance 0x0EE, here spawn 1 in the Mouth's clearing, white fade) or back to the tree through 0x252.

## What is where

| | |
| --- | --- |
| scene and rooms | chunks 150 (room 0 mesh), 151 (room 1 mesh), 152 (collision), 153 (transition actors), 154 and 156 (actor lists, 156 is empty); `make ydan-boss-extract` |
| Gohma | owner module 16 (`scene_actors/gohma.rs`, chunk 207, link 0x80508000, one root `oot_gohma_call_run` taking a `gohma_world::Op`), its cooked bank `data/actors/gohma.gmb` (chunk 208: 85 limb skeleton, 19 clips in static and dynamic form, four SKM parts of at most 32 limbs), parsed in place into the world at the room's construction |
| larvae | `goma.rs` (`z_en_goma.c`: egg, hatch, chase, jump, hurt, stun, die); skeleton `goma_larva.skm` (148, 23 limbs, rides the Mido slot), egg (149), shell fragment (157) |
| reward | heart container model and text (219, 220), the blue warp's portal cone (221); `Item_B_Heart` and `Door_Warp1` are `gohma_world.rs` |
| the fight | `gohma.rs` is `z_boss_goma.c` (every action), `gohma_world.rs` is what the actor system and the collision system do around it |

Link's side: the Deku Nut (C-left Triangle, C-down Circle, C-right L2 on the PS pad; this mapping is an assumption, the slice had no C items), the throw clip
(clip 1 of the door-surprise bank, 1.5 frames an update as `LinkAnimation` runs at 20 Hz), the nut's flight and its 200 by 200 flash, and the first person
view (C-up, here R2: the stick turns him, B, A or C-up leave it) that the meeting waits for. They live in the Gohma owner and work in the lair only;
the rest of the Tree's puzzles that use them are not ported.

## The fight, as the original

Encounter (door, the wait at (150, 350), the camera, the title card is not drawn yet), Gohma on the ceiling (walk, spawn three larvae, wait for them), the
fall when they are dead or when the eye is hit, the floor phases (walk toward Link while it has patience, attack posture, strike, rest, recovery, walk away,
climb), the stun by a nut or a seed (patience left) and the sword on the eye while it is stunned (Kokiri blade 1 point of the 10, every non-jump swing),
the defeat (the limbs break off, the body decays), the heart container and the warp. The doorway is a wall once the meeting has played
(`Door_Shutter` of style Gohma, drawn later).

## Journeys

`journey-gohma-room`, `journey-gohma-fight` (the `bosspilot` bot, see `docs/gate-lock-journeys.md`), `journey-gohma-reward` (a cleared room: heart, item get, warp, Kokiri).

## Resources that bit, so the next one is cheaper

* Resident RAM is exact: the statics end 0x801F5700 (the stack reserve starts there) and every resident byte counts. Journey receipts go in `.bss.oot_pad`
  (zero-initialised statics only), texts go in kit chunks (`stick_text`, `nut_text`, `heart_text` are not statics).
* The stack: the link guarantees `STACK_RESERVE` (0xB040) and the journeys assert the deepest word stays inside it with 256 bytes to spare. A `World` or a
  `Bank` by value on the load path (they travel through `Models`, `Result` and a typed callback) cost 4 KB of it and corrupted `loader::DIRECTORY`,
  which sits at the end of `.bss`: the symptom was a load error that changed from build to build (`Header`, `Missing`, `Drive`). Build large owner state in place.
* `speed * sin` overflows i32 above speed 8 in Q12 times Q15 (shift the sine first).
* `shape.yOffset` (4000 for Gohma) lifts the body 40 units: without it the eye sat under the floor and no blade could reach it.
* Actions see the wall of the *previous* background check (`ctx.wall = self.wall`); otherwise FloorMain never climbs.

## Not done

Gohma's sounds (they need their own effects bank next to the Deku music bank: 28 effects would take the SFX bank from 188 KB to 263 KB, over the SPU RAM with
the forest bank), boss music and the title card, the CLUT tints of the env-coloured parts, the death decay (texture pixels) and the flying limb pieces, the
nut's sparkle and the white flash, the door block's model and fall, the slingshot, the item assignment screen, and the Kokiri Forest ceremony that the warp
leads to (the scene's alternate header with cutscene index 1).

## Budget cost of the lair (code workspace and loads)

- The Gohma owner image is 57,436 B (text 57,064). The lair's live group (Hud, Forest, Player, PlayerAction, CollisionEngine, Camera, Door, Gohma) needs
  Gohma in a 64 KB window of its own, and only 40,980 B of the last window lie below the arena end (arena start residue 0x4014). The code workspace
  (`scene_actors::layout::capacity`) is therefore 381,228 B instead of 315,692 B (main without the lair): 65,536 B less asset arena in every scene.
  `arena-check` peaks (forest 681,436 B plus 381,228 B of workspace) fit in the 1,105,920 B arena with 43 KB spare instead of 108 KB.
- Measured cost: `deku-web` journey 22,589 ticks against 22,249 on main (+1.5%): about 280 ticks from the capacity (the same build with Gohma left out of
  the lair group, capacity 315,692, took 22,349), about 40 from WORLD.PAK's third directory page (the loader now walks down for ids below the cached page),
  the rest from larger boot work.
- Gohma's chunks are 207 to 222, after every existing chunk id, so the old chunks keep the directory places they had on main.
- To get the capacity back to 315,692 the lair group must not hold the 54 KB Forest owner (the capacity grows by the size of whatever Forest subset stays) or
  the Gohma image must shrink to 40,844 B or less. Follow-up: split the Forest owner so the lair loads only its bush and drop subset (wins back about 40 KB of arena).
