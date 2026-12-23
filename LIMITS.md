# Known differences from the N64 original

The bar: a difference from the N64 is a bug unless a PS1 hardware limit is proven. Each entry says what differs, where it
was seen (frames under the local `review/` folder), the cause as far as it is known, whether a PS1 limit is proven or the
thing is simply not built yet, and a cost estimate. "Not built" entries are work, not limits. An entry leaves this file when
its fix lands.

Status words: **not built** (the port has no implementation), **diverges** (implemented, differs), **limit** (a PS1 limit is
proven, with the measurement).

## A button label while a message is open: matches (built)

* Built: while a message box is open the A button carries "Next" while the text prints and on every page that has another one after
  it, and "Return" once an ending message (`MESSAGE_END`, `MESSAGE_FADE`) has all its text out, as `z_message.c` does with
  `Interface_SetDoAction` (`DO_ACTION_NEXT`, `DO_ACTION_RETURN`). Choices, events and persistent boxes keep "Next". Both textures
  are the ROM's `do_action_static` (`tools/oot-extract` `--hud-buttons`), cut into the HUD atlas; `message::action_label` picks the
  label, the item-get box uses it too. Journeys `oot-talk-ko1b`, `-midob` (Next) and `-signb` (Return) assert `OOT_A_LABEL`.
* Seen: `review/a-label/talk-n64-vs-ours.png` (Kokiri, Mido, signpost, N64 left).
* Not covered: the N64 does not set Return while a cutscene runs (`csCtx.state`); the port has no message box in its cutscenes that
  reaches this path, so nothing is lost.

## Hover arrow over the attention target (Attention_Draw, gLockOnArrowDL): diverges (built; what is left)

* Built: `game/src/attention_arrow.rs` draws `gLockOnArrowDL` (model, `gHilite3Tex` and the texgen tables cooked from the ROM
  by `tools/oot-extract --lock-on-arrow`) over `arrowHoverActor` (its own Arrow owner image, module 20, `scene_actors::arrow`), `lockOnArrowOffset * scale.y + 17` above its focus, turning
  3000 binang a frame, scaled (0.035, 0.06, 0.05), in the category's attention colour, with no depth test (under the reticle).
  It goes away while Link is locked on to the only target, as on the N64. Journeys `tests/journey-hover-arrow-kokiri.toml`
  (Kokiri, then locked on) and `-sign.toml` (directional signpost) assert it (`OOT_ATTENTION_ARROW`).
* Seen: the local `review/hover-arrow/` (N64 and port frames side by side: Kokiri, signpost, locked on).
* Diverges, not a PS1 limit: (1) shading: the N64 picks the texel per pixel from interpolated texgen coordinates; the PS1 has no
  texgen, so each corner takes the texel its own vertex normal picks (32 bins of the texgen dot) and the triangle is Gouraud
  shaded between the three: a texel edge inside a triangle comes out as a blend. The Arrow image builds the triangles with the
  frame; a resident loop draws them when the frame is presented, just before the HUD (the HUD image has no slack for it). (2) The spin phase follows the port's tick counter, not the N64's `gameplayFrames` (12007 at the
  retail signpost frame), so paired frames show the arrow at a different turn. (3) The LookAt the texgen uses is the camera's
  right and up axes; the N64 keeps whatever LookAt the last hilite actor set (the camera's axes toward that actor).

## Minimap blending and area coverage

* Built: Kokiri Forest's area map at the bottom right and the two compass arrows (`game/src/minimap.rs`; z_map_exp.c
  `Minimap_Draw`, `Minimap_DrawCompassIcons`). `tools/oot-extract --minimap` cooks it from the ROM: the IA4 texture from
  `map_grand_static`, its place (202,160) and size 96 x 62, the area's compass row (8, 8, 660, -730) from `gMapDataTable`'s
  arrays in `code` (found by their shape: the size and offset arrays chain, every width x height / 2 is its size), and the arrow's
  three vertices from `gCompassArrowDL`. Link's arrow (200,255,0) at his x/z turned by `(0x7FFF - shape.rot.y) / 0x400` tenths
  of a radian, the spawn's (200,0,0) where he entered the scene. The map goes with the HUD (`minimapAlpha`: rises to 170, dims in
  the talk row; the arrows only at 170, as on the N64). Journey `tests/journey-minimap-kokiri.toml` (gate-talk build) asserts the
  map and arrows drawn, Link's arrow centre at the retail position, and nothing drawn while Link talks (`OOT_MINIMAP`).
* Seen: the local `review/minimap/` (`kokiri-n64-vs-ours-then-talk.png`: retail n64t/ko1b VI 40180 | ours at the same teleport |
  ours talking; `kokiri-minimap-zoom-n64-vs-ours.png`). Link's arrow matches in place and direction. The spawn arrow differs in
  that pair because the retail pilot teleports from a save state (its spawn is the state's entrance), the port's hook from the
  scene start.
* SELECT toggles the map during gameplay. The scene and HUD checks live in `game/src/main.rs`.
  Kokiri Forest and Hyrule Field load their own maps. The Kokiri entrance marker updates after
  the first dungeon visit. In the Deku Tree the player can find the map and compass independently.
  The HUD switches layers with the floor and room. The compass shows the boss and unopened chests.
  The pause screen has its own visited-floor and equipment logic in `pause_ui.rs`.
* A playable Lost Woods visit loads its own map. It does not load during the farewell.
  The original uses index 10, a 64 by 56 texture at (234, 168) with compass data (12, 12, 1100, -720).
  The plain cyan panel matches the original area texture. Its 3,584 pixels include 344 transparent
  texels, 216 dark border texels and 3,024 of one intensity. A post-farewell entry from Kokiri Forest
  showed the map, then SELECT hid and restored it. The full release route has not run on this branch.
* The PS1 map uses palette steps and a 50/50 blend. The original reaches alpha 170/255. With a reference
  background of 100 the palette compensates for the difference. Other backgrounds shift the result,
  and the brightest texels clamp. Compare a captured fade and a fully visible map separately.
* Costing (measured on SDK 74e1, main 9d073c11b4fb):
  * VRAM: 2,976 B (96 x 62 at 4 bits) in the HUD page (X 960, Y 0) at u 128..223, v 32..93, plus a 32-byte CLUT at (1008, 0);
    that part of the page was unused. A dungeon map (96 x 85 I4, 4,080 B) fits the same slot (v 32..127 is free right of u 128).
  * Resident: text +800 B (`minimap::init` 384 B, `capture` 144 B, `run_game` +168 B for the capture call, the opaque path of
    `draw_tri_flat_blended` +104 B); `.data` +16 B and `.bss` +112 B (`MAP` 94 B with room for 16 spans, `VIEW` 16 B); link slack 15,004 -> 14,876 B. Pad spare ship 5,332 -> 4,532, gate
    2,436 -> 1,636, gate-hit 2,164 -> 1,348, gate-hang 2,196 -> 1,396.
  * HUD owner image: the draw and the arrow (464 + 584 B) live in it, with the rupee counter kept inline there
    (`hud::draw_rupees` `#[inline(always)]`: placing the map after it once pushed it out of line, 952 B resident). Workspace
    capacity +2,052 in both classes (Overworld 318,564 -> 320,616, Tree 417,696 -> 419,748); no 64 KB window jumped; tightest arena phase
    `deku-player-install` 31,700 -> 29,648 B. The cooked blob (3,081 B, chunk 241) is streamed once at boot and released.
  * Per frame: the GPU blends what it draws and the CPU waits for it (immediate GP0 writes), so the cost is the pixels. The whole
    96 x 62 quad cost +0.39% spawn-route work/frame at offset 0; the cook now cuts the map into 10 rectangles that hold its
    opaque texels (3,306 of 5,952 texels) and the map is drawn last in the overlay, so nothing after it waits: +0.29% at offset 0
    (4,018,540 -> 4,029,984). With the map never drawn the same code costs -0.04% (layout only).

## Nightmare sound effects: diverges (built; what is left)

* Built: rain, thunder, the cut sting, both horse neighs, Zelda's horse gallop, the landing and the dust, cooked from the
  cartridge by `tools/oot-extract` (`src/nightmare_sfx.rs`) with the nightmare's music bank and played from a cue sheet on the
  cutscene clock. Every row plays on its frame (`tests/journey-nightmare-sfx.toml`); pitch and level are the ones the original's
  sequences give (the host probe runs sequence 0 and the nature ambience, sequence 1).
* Seen: the local `review/nightmare-sfx/` (WAVs of both at cutscene frames 0 to 560, spectrogram pair).
* Diverges, not a PS1 limit: the horses play at a fixed level and centred. The N64 attenuates and pans them by distance from the
  camera (`Actor_PlaySfx` with the actor's projected position), so its gallop is much quieter than the port's. Fix: a level per
  cue row from the actor's distance on that frame (the cutscene data has both paths).
* Not built: sounds the N64 also plays in the nightmare that were not in the approved set: the nature ambience's rushing-water
  stream (48,112 B of SPU-ADPCM; only 18,896 B are left beside the music bank and the sounds above, so it needs the music bank or a
  sample shared), the drawbridge lowering (`NA_SE_EV_BRIDGE_OPEN` frames 11 to 146, `_STOP` 147), the moat
  (`NA_SE_EV_WATER_WALL`, `En_River_Sound`) and Link's two steps (frames 352, 356).
* Limit (voices): the sounds get nine SPU voices (the world lane plus three of the player lane's); at frame 66 the thunder's
  low rumble needs two more and is dropped. The N64 mixes more voices in software.
* Timing: rows play within four VBlanks of their frame. The N64's audio comes three to four cutscene frames after the request
  (its audio pipeline); the port does not add that delay.

## Nightmare close-up of Link: matches retail framing; small colour and texture differences remain

* Shot: Link turns, N64 VI frame 9378, cutscene frame 484. Before the fix (1) his cap was out of frame, (2) his face sat about
  25 pixels up and left of retail and (3) he was about 0.6 x retail in red and green.
* Seen: `review/nightmare-closeup/cs484-limb-origins-n64-before-after.png` (retail limb origins projected through the retail
  view, marked on N64, before and after), `cs340-cs484-n64-vs-ours-after-fix.png`, and
  `cs300-cs400-zelda-ganondorf-n64-before-after.png` (the other close-ups the projection fix moves).
* Measured equal (retail trace `n64/nmcam*.csv`; journey `tests/journey-nightmare-closeup.toml` with the gate-build exports
  OOT_CS_CAMERA, OOT_CS_LINK, OOT_CS_HEAD, OOT_CS_LIMBS): the view (eye (91,53,1295), at (118,-45,1451), fovy 25.6, roll
  -5376, within 0.31 unit), Link's cue (position, yaw, last `furimuki` frame), all 18 limb origins (0.33 unit), the focus point.
* Cause of (1) and (2): the skeleton's view position was kept in whole world units. `look_at` drops the eye's fraction
  (eye 90.94, 52.94, 1294.69 drew from 90, 52, 1294), the origin's view position rounded down again, and each limb's
  translation rounded to a unit; at 30 to 45 units from the eye (H 528) a unit is 12 to 18 pixels. A host replay of that
  integer path put the head origin at (114,120) against retail (137,148). Fixed: a skeleton inside H/2 is now drawn in a
  view space 4 to 32 times finer (all three rows and the translation, H unchanged; the old fold scaled X and Y only and
  truncated H/fold, 528/32 = 16, a 3 percent shrink), and the nightmare hands the skeleton draws its Q4 camera translation
  (`room::set_skel_view_q4`). Skeletons outside H/2 are untouched (bit-identical draws).
* Cause of (3): the nightmare drew Link with the blob's baked shade (`SKEL_LIT` is only turned on by gameplay), and without
  Navi's point light (`EnElf_UpdateLights`, white, radius 100, bound to Player by `Lights_BindPoint`), which retail adds to
  the rig (ambient 10,10,60, 155,235,235 from 73,-73,73, 135,180,190 from the opposite side; those alone cap red at 165).
  Fixed: Link is lit by the rig plus Navi's light where the beat draws her (55 over his origin) through the rig's third slot
  (`room::set_world_point_light`, which every skeleton draw binds). Forehead N64 (168,172,126) now (127,136,110), was (99,115,90); tunic (30,104,27) now (24,99,16),
  was (0,33,8); arm (214,188,123) now (208,191,126); hair (247,159,0) now (211,154,0).
* Remaining: the face is a little greener and darker than retail (Navi is placed straight over his origin; retail's En_Elf
  is at (79.6,56.0,1324.8), 20 units to the side, so her light comes from another angle), and the port's eye is up to 0.31
  unit from retail's whole-unit eye (about 4 pixels). The background and textures differ as elsewhere in the beat.
* Not a proven limit.

## Actor point lights: partly built

* What: the N64 binds every point light of the scene's light list to every actor it draws (`Actor_Draw`, `Lights_BindAll` by
  `world.pos`). Navi's glow (white, radius 100, none in the hat) is now bound the same way to every skeleton draw: the Kokiri
  girl's face in the talk hold measured 123,107,57 against retail 178,154,92 and is now 181,148,82; Mido 107,82,41 -> 148,123,66
  (retail 137,121,60). Frames and table: the lane's review/lessons-audit/.
* Talks: a talk sets PLAYER_STATE1_29 (Player_InCsMode), so the attention search finds nothing and Navi orbits Link at his
  focus point + 5 (49..58 over his feet), as the retail traces show; Mido is someone she hovers over on the way in. The lit
  torches of a room (`Obj_Syokudai`: yellow, flickering 128..255, radius 200 at the stand + 70, shrinking over a timed torch's
  last 20 ticks) are bound too. Frames: the lane's review/light-items/.
* Overlapping torches and Navi now use a second light matrix for lit skeletal runs. Eleven supplied
  Deku Tree torches allow at most three at once by distance. Adding Navi leaves the two environmental
  directions intact. A fourth point beyond that requires revisiting the bound for future rooms.
* The wake-up view binds Navi at her sprite position, and the nightmare riders use both gate torches.
  The direction scale and radial falloff are checked against the original with a one-unit tolerance.
* Remaining work includes verifying the lighting of separately attached pieces and the alternate flat
  shading path. The point calculation uses integer scene coordinates. The two GTE passes round their
  colours separately before addition. Neither discrepancy is established as a hardware limit.

## Far cliffs in the new-game flight: diverges

* What: the far canopy over the Kokiri cliffs shows a light, high-contrast band where the N64 shows soft grey-green hills.
* Seen: `review/flight-cliff-band-main-vs-repin.png`, `review/flight-band-fogflat-before-after.png`.
* Cause (analysis, not measured per pixel): the port fogs textured tris in one pass by moving the vertex colour toward
  `fog * fog_inv`, which multiplies the texture; for a dark texture the target clamps and bright texels get brighter. The
  N64 lerps toward the fog colour (adds it). At that distance the fog factor is only about a quarter to a half.
* Not a proven limit. The exact two-pass fog exists (feature `fog2pass`) and costs 6 percent of frame time and a 57 KB
  arena (measured earlier in the lane); drawing fully fogged tris untextured (branch `lane/fog`) does not reach these tris.
  Open: cap the single-pass gain, or two-pass for the overworld if its arena fits.

## Mido's hair: diverges

* What: same orange hue as the N64 but the N64's is darker.
* Seen: noted by an earlier review (flight frames); no pair saved yet.
* Cause: not known. Not a proven limit.
