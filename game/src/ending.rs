//! The Great Deku Tree's ending in Kokiri Forest, after the blue warp (`DoorWarp1_ChildWarpOut`: the first time out of Gohma's lair it
//! sets EVENTCHKINF 07 and 09, gives the Kokiri Emerald and enters `ENTR_KOKIRI_FOREST_0` with `CS_INDEX_1`).
//!
//! The entrance's cutscene index picks a scene layer (`gSaveContext.sceneLayer = 4 + CS_INDEX_n`) whose header carries its own spawn
//! list (where the warp sets Link down) and the script that plays on arrival. Three of spot04's layers hold the ending's Kokiri
//! parts: layer 5 the Deku Tree's speech (`gKokiriForestKokiriEmeraldPart1Cs`), layer 4 Farore's part of the creation story
//! (`Part7Cs`) and layer 6 the Emerald and the tree's death (`Part9Cs`). Each script ends in a `CS_CMD_DESTINATION`
//! (`CutsceneCmd_Destination`, z_demo.c): Part1 goes on to the creation story in the cutscene map, Gerudo Valley and Death Mountain
//! (`CS_DEST_CUTSCENE_MAP_GANON_HORSE`), which comes back to Kokiri for Farore (`CS_DEST_KOKIRI_FOREST_FARORE`, layer 4); Part7 goes to
//! the Triforce's creation (`CS_DEST_CUTSCENE_MAP_TRIFORCE_CREATION`), which comes back for the Emerald
//! (`CS_DEST_KOKIRI_FOREST_RECEIVE_KOKIRI_EMERALD`, layer 6); Part9 hands play back at `ENTR_KOKIRI_FOREST_11`
//! (`CS_DEST_KOKIRI_FOREST_FROM_KOKIRI_EMERALD`, a black fade; Kokiri Forest is loaded again from its base layer).
//!
//! The creation story between them is the same machinery in other scenes: every destination is a scene load of its own ([`HOPS`]), on
//! the destination's cutscene layer, behind the transition `CutsceneCmd_Destination` names. Part1 -> the cutscene map's layer 5
//! (`gCutsceneMapKokiriEmeraldPart2Cs`, Ganondorf's vision) -> its layer 4 (Part3, the goddesses' descent) -> Gerudo Valley's layer 5
//! (Part4, Din) -> its layer 4 (Part5, the red earth) -> Death Mountain Trail's layer 4 (Part6, Nayru) -> Kokiri Forest's layer 4 (Part7,
//! Farore) -> the cutscene map's layer 6 (Part8, the Triforce) -> Kokiri Forest's layer 6 (Part9). Each load frees the scene before it,
//! as `Play_Init` does, and reads the part's scene's bundle with the Forest kit (`bundle_chunk`).
use crate::cutscene;

/// `CS_DEST_CUTSCENE_MAP_GANON_HORSE` (Part1's destination) and `CS_DEST_CUTSCENE_MAP_TRIFORCE_CREATION` (Part7's), `include/cutscene.h`.
const DEST_GANON_HORSE: u16 = 0x01;
const DEST_TRIFORCE_CREATION: u16 = 0x06;

/// The original scene ids the ending's parts play in (`scene_table.h`): Kokiri Forest, the cutscene map, Gerudo Valley, Death Mountain Trail.
pub const SCENE_KOKIRI: u8 = 0x55;
pub const SCENE_CUTSCENE_MAP: u8 = 0x47;
pub const SCENE_GERUDO_VALLEY: u8 = 0x5A;
/// The `CS_MISC_LIGHTNING` frames of Gerudo Valley's layers 4 and 5 and of the vision: the Story owner's code cannot carry a walk of the script.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.rodata")]
static STRIKES: [u16; 12] = [34, 70, 80, 50, 100, 15, 28, 134, 152, 563, 724, 959];

#[inline(always)]
pub fn strikes(scene: u8, layer: u8) -> &'static [u16] {
    match (scene, layer) {
        (SCENE_GERUDO_VALLEY, 4) => &STRIKES[..3],
        (SCENE_GERUDO_VALLEY, 5) => &STRIKES[3..5],
        (SCENE_CUTSCENE_MAP, 5) => &STRIKES[5..],
        _ => &[],
    }
}
pub const SCENE_DEATH_MOUNTAIN_TRAIL: u8 = 0x60;

/// How a destination leaves the part (`CutsceneCmd_Destination`'s `transitionType`, `Play_Update`): `TRANS_TYPE_FADE_BLACK`, the
/// fills (`TRANS_MODE_FILL_WHITE_INIT`, screen fill (160, 160, 160); `TRANS_MODE_FILL_BROWN_INIT`, (170, 160, 150): 20 frames each way,
/// the port's 60-unit fade) and `TRANS_TYPE_INSTANT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HopFade {
    Black,
    FillWhite,
    FillBrown,
    Instant,
}

/// One destination of the ending's scripts: the entrance it enters (`nextEntranceIndex`), that entrance's scene, the cutscene layer
/// (`4 + cutsceneIndex`), the transition, and where its layer's spawn sits in `ending_spawns.bin` (Makefile, spawn 0 of each layer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hop {
    pub dest: u16,
    pub entrance: u16,
    pub scene: u8,
    pub layer: u8,
    pub fade: HopFade,
    pub spawn: u8,
}

/// `CutsceneCmd_Destination` (z_demo.c) for the ending's destinations, in the order the story takes them.
pub const HOPS: [Hop; 8] = [
    // CS_DEST_CUTSCENE_MAP_GANON_HORSE: ENTR_CUTSCENE_MAP_0, CS_INDEX_1, TRANS_TYPE_FADE_BLACK (Part1 -> Part2).
    Hop { dest: 0x01, entrance: 0x00A0, scene: SCENE_CUTSCENE_MAP, layer: 5, fade: HopFade::Black, spawn: 0 },
    // CS_DEST_CUTSCENE_MAP_THREE_GODDESSES: ENTR_CUTSCENE_MAP_0, CS_INDEX_0, TRANS_TYPE_FILL_WHITE (Part2 -> Part3).
    Hop { dest: 0x02, entrance: 0x00A0, scene: SCENE_CUTSCENE_MAP, layer: 4, fade: HopFade::FillWhite, spawn: 1 },
    // CS_DEST_GERUDO_VALLEY_DIN_PART_1: ENTR_GERUDO_VALLEY_0, CS_INDEX_1, TRANS_TYPE_FILL_WHITE (Part3 -> Part4).
    Hop { dest: 0x03, entrance: 0x0117, scene: SCENE_GERUDO_VALLEY, layer: 5, fade: HopFade::FillWhite, spawn: 2 },
    // CS_DEST_GERUDO_VALLEY_DIN_PART_2: ENTR_GERUDO_VALLEY_0, CS_INDEX_0, TRANS_TYPE_FILL_BROWN (Part4 -> Part5).
    Hop { dest: 0x09, entrance: 0x0117, scene: SCENE_GERUDO_VALLEY, layer: 4, fade: HopFade::FillBrown, spawn: 3 },
    // CS_DEST_DEATH_MOUNTAIN_TRAIL_NAYRU: ENTR_DEATH_MOUNTAIN_TRAIL_0, CS_INDEX_0, TRANS_TYPE_FILL_WHITE (Part5 -> Part6).
    Hop { dest: 0x04, entrance: 0x013D, scene: SCENE_DEATH_MOUNTAIN_TRAIL, layer: 4, fade: HopFade::FillWhite, spawn: 4 },
    // CS_DEST_KOKIRI_FOREST_FARORE: ENTR_KOKIRI_FOREST_0, CS_INDEX_0, TRANS_TYPE_FILL_WHITE (Part6 -> Part7).
    Hop { dest: 0x05, entrance: 0x00EE, scene: SCENE_KOKIRI, layer: 4, fade: HopFade::FillWhite, spawn: 5 },
    // CS_DEST_CUTSCENE_MAP_TRIFORCE_CREATION: ENTR_CUTSCENE_MAP_0, CS_INDEX_2, TRANS_TYPE_FILL_WHITE (Part7 -> Part8).
    Hop { dest: DEST_TRIFORCE_CREATION, entrance: 0x00A0, scene: SCENE_CUTSCENE_MAP, layer: 6, fade: HopFade::FillWhite, spawn: 6 },
    // CS_DEST_KOKIRI_FOREST_RECEIVE_KOKIRI_EMERALD: ENTR_KOKIRI_FOREST_0, CS_INDEX_2, TRANS_TYPE_INSTANT (Part8 -> Part9).
    Hop { dest: 0x07, entrance: 0x00EE, scene: SCENE_KOKIRI, layer: 6, fade: HopFade::Instant, spawn: 7 },
];

/// The hop a destination takes, if it is one of the ending's.
pub fn hop(dest: u16) -> Option<Hop> {
    HOPS.iter().copied().find(|h| h.dest == dest)
}

/// The bundle a part's scene reads with the Forest kit (Makefile pack-assets): Kokiri Forest's is the ending's own (`crate::CHUNK_ENDING`).
pub const fn bundle_chunk(scene: u8) -> u32 {
    match scene {
        SCENE_CUTSCENE_MAP => 269,
        SCENE_GERUDO_VALLEY => 270,
        SCENE_DEATH_MOUNTAIN_TRAIL => 271,
        _ => 244,
    }
}

/// Where a hop sets Link down: spawn 0 of its layer's own spawn list (`ending_spawns.bin`, 14 bytes a part), as [`arrival`].
pub fn hop_spawn(spawns: &[u8], hop: &Hop) -> Option<([i32; 3], i16, u16)> {
    arrival(spawns.get(usize::from(hop.spawn) * 14..)?)
}
/// The scene layer the blue warp's arrival plays (`CS_INDEX_1`).
pub const ARRIVAL_LAYER: u8 = 5;
/// `ENTR_KOKIRI_FOREST_11`: where Part9 (`CS_DEST_KOKIRI_FOREST_FROM_KOKIRI_EMERALD`) and a second blue warp out of the lair leave Link.
pub const EXIT_ENTRANCE: u16 = 0x0457;

/// The parts of the ending's bundle (chunk 244, read with the Forest kit while the blue warp's arrival waits): Link's cue poses
/// (`clink_demo_standup_wait`, `standup`, `get2`, `get3`) and his arrival's `okarina_warp_goal`, the Kokiri Emerald (Demo_Effect's jewel), then each Kokiri part's script,
/// light settings and actors (layers 4, 5 and 6: OTCM blob, script bytes, the layer header's OENV, room 1's OACT for the layer), as
/// [`Blobs`]; then Farore's aura, goddess and light shower (object_god_lgt, object_efc_lgt_shower) and Demo_Effect's light
/// (gameplay_keep's gEffFlash1DL).
pub const PARTS: usize = 18;
/// The most parts an ending bundle holds: the parts, the skies, the creation story's own actors (`story.rs`).
pub const BUNDLE_PARTS: usize = 32;
pub const PART_POSES: usize = 0;
pub const PART_EMERALD: usize = 1;
pub const PART_SCRIPTS: usize = 2;
pub const PART_GODDESS: usize = 14;
/// After them, in the cutscene map's and Death Mountain Trail's bundles only: the scene's sky (`OSKB` version 3, `skybox::upload`).
/// The cutscene map's bundle has a second, its layer 5's normal sky (config 1, `vr_cloud1`), at [`PART_SKY`] + 1.
pub const PART_SKY: usize = 18;

/// Each layer's script, lights and actors, as the cook writes them: (OTCM blob, script bytes, OENV, room 1's OACT) for layers 4, 5 and 6.
pub type Blobs = [(&'static [u8], &'static [u8], &'static [u8], &'static [u8]); 3];

/// `ACTOR_DOOR_WARP1` and `ACTOR_DEMO_EFFECT` (include/tables/actor_table.h).
pub const DOOR_WARP1: u16 = 0x005D;
pub const DEMO_EFFECT: u16 = 0x008B;
/// `WARP_DESTINATION` (Door_Warp1 params).
const WARP_DESTINATION: u16 = 0x0006;
/// `DEMO_EFFECT_LIGHT` (Demo_Effect params & 0xFF) and the light colours whose env is (0, 200, 0), the one the cook bakes:
/// `DEMO_EFFECT_LIGHT_GREEN` and `_GREEN2` (params >> 12).
const DEMO_EFFECT_LIGHT: u16 = 0x12;
const LIGHT_GREEN: u16 = 2;
const LIGHT_GREEN2: u16 = 6;
/// Demo_Effect's light reads actor cue channel 7 (`DemoEffect_Init`, `cueChannel = 7`).
const LIGHT_CUE_CHANNEL: u16 = 7;

/// `CS_MISC_FADE_KOKIRI_GRASS_ENV_ALPHA`, `CS_MISC_SNOW` and `CS_MISC_DEKU_TREE_DEATH` (`CutsceneMiscType`, include/cutscene.h).
const MISC_FADE_KOKIRI_GRASS: u16 = 0x08;
pub const MISC_SNOW: u16 = 0x09;
const MISC_DEKU_TREE_DEATH: u16 = 0x0B;
/// The script beat the ending's commands are marked under (`cutscene::OOT_CS_EVENT`).
pub const CS_BEAT: u32 = 5;

/// What the clock reaching the script's destination frame asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// The next part: a scene load onto its cutscene layer.
    Scene(Hop),
    /// The ending is over: play resumes at [`EXIT_ENTRANCE`].
    Play,
}

/// The part playing: its scene layer and the cutscene player running its script. The parts play in the Villager owner, as Saria's
/// greeting does (`crate::ending_update`).
pub struct Ending {
    pub layer: u8,
    /// The original id of the scene the part plays in ([`SCENE_KOKIRI`] for the three Kokiri parts).
    pub scene: u8,
    pub play: cutscene::Play<'static>,
    /// The layer header's light settings (OENV), the list the script's `CS_CMD_LIGHT_SETTING`s index.
    pub env: &'static [u8],
    /// The next frame whose music and rumble commands are still to act (`cutscene::events`); the tree's death cry is heard with them.
    pub acted: u32,
    /// Set once the last part has asked for ENTR_KOKIRI_FOREST_11: the scene loads so far, so the load that follows ends the ending.
    pub leaving: Option<u32>,
    /// Room 1's actors on the part's layer (OACT): the placements the part's Demo_Effect and Door_Warp1 come from.
    pub actors: &'static [u8],
    /// The layer's Demo_Effect light (`DEMO_EFFECT_LIGHT`), if it places one.
    pub light: Option<LightFx>,
    /// The arrival layer's Door_Warp1 `WARP_DESTINATION` after its init ([`arrival_warp`]): `Some(true)` while it lives.
    pub warp: Option<bool>,
    /// Link floating down from the blue warp ([`Descent`]) while Part1 plays; `None` once he has landed (or in any other part).
    pub descent: Option<Descent>,
    /// Where the descent ended: Link's height (units) and the part's clock when his cue took him over (`Player_StartCsAction`).
    pub landed: Option<(i32, u32)>,
}

impl Ending {
    /// The part of scene layer `layer` (4 to 6) from frame 0.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
    pub fn start(layer: u8, blobs: &Blobs) -> Option<Ending> {
        let (otcm, bytes, env, actors) = *blobs.get(usize::from(layer.checked_sub(4)?))?;
        Some(Ending { layer, scene: SCENE_KOKIRI, play: cutscene::Play::start(cutscene::Script::new(otcm, bytes)?), env, acted: 0,
            leaving: None, actors, light: LightFx::placed(actors), warp: None, descent: None, landed: None })
    }

    /// The part's layer when it plays in Kokiri Forest, else 0: what the Kokiri parts' own actors (Farore, the showers) key on.
    #[inline(always)]
    pub fn kokiri_layer(&self) -> u8 {
        if self.scene == SCENE_KOKIRI { self.layer } else { 0 }
    }

    /// The part's script player (a function, not a closure, for the frame loop's `Option` chains).
    #[inline(always)]
    pub fn play(&self) -> &cutscene::Play<'static> {
        &self.play
    }

    /// Whether the frames from [`Ending::acted`] to the clock hold the script's `NA_SE_EV_DEKU_DEATH` (`CutsceneCmd_Misc`: while its
    /// `CS_MISC_DEKU_TREE_DEATH` acts, at `curFrame == 783`). Asked before `cutscene::events` moves `acted` on.
    #[inline(always)]
    pub fn death_cry_due(&self) -> bool {
        let c = &self.play.script.commands;
        self.acted <= DEATH_SOUND_FRAME && self.play.frame >= DEATH_SOUND_FRAME
            && misc_count(c, MISC_DEKU_TREE_DEATH, DEATH_SOUND_FRAME) > misc_count(c, MISC_DEKU_TREE_DEATH, DEATH_SOUND_FRAME - 1)
    }

    /// The light setting the part's script has the scene in at its clock (`CutsceneCmd_SetLightSetting` sets `lightSettingOverride`,
    /// `Environment_Update` blends to it at the target's rate); before its first `CS_CMD_LIGHT_SETTING` the layer's own header decides
    /// ([`crate::env::Env::start_setting`]): spot04's ending layers are `LIGHT_MODE_SETTINGS`, so setting 0 of the layer's list (Part1's
    /// olive light and golden fog), not the clock's.
    #[inline(always)]
    pub fn light(&self, day_time: u16) -> Option<crate::env::EnvSetting> {
        let env = crate::env::Env::new(self.env)?;
        let cues = crate::env::light_cues(Some(&self.play.script.commands));
        if self.play.frame < cues[0].0 {
            return Some(env.start_setting(day_time));
        }
        crate::env::cue_setting(Some(&env), self.play.frame, &cues)
    }

    /// The script's screen fill at the clock (`CutsceneCmd_Transition`: Part9's gray flash over 212 to 228).
    #[inline(always)]
    pub fn fill(&self) -> Option<(cutscene::FillColor, u8)> {
        self.play.script.commands.fill(self.play.frame << 12)
    }

    /// The part's Demo_Effect light, one update ([`LightFx::tick`]).
    #[inline(always)]
    pub fn light_tick(&mut self) {
        if let Some(l) = self.light.as_mut() {
            l.tick(self.play.actor_cue(LIGHT_CUE_CHANNEL));
        }
    }

    /// Where play goes now: `None` while the clock has not reached the script's destination frame.
    // In the Villager image with its only caller (`ending_update`).
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
    pub fn next(&self) -> Option<Next> {
        let (dest, frame) = self.play.script.commands.destination()?;
        if self.play.frame < u32::from(frame) {
            return None;
        }
        Some(hop(dest).map_or(Next::Play, Next::Scene))
    }
}

/// `CS_MISC_TIME_ADVANCE_TO_NIGHT` (Part8's: the clock runs to dusk while the Triforce forms).
const MISC_TIME_ADVANCE_TO_NIGHT: u16 = 0x19;
/// The skybox ids a part's scene draws (`SCENE_CMD_SKYBOX_SETTINGS`, the layer env's trailer): `SKYBOX_NORMAL_SKY`, `SKYBOX_CUTSCENE_MAP`.
const SKYBOX_NORMAL_SKY: u8 = 1;
const SKYBOX_CUTSCENE_MAP: u8 = 5;

/// What a part draws behind its scene (`Play_Draw`): `Skybox_Draw` for `SKYBOX_NORMAL_SKY` and `SKYBOX_CUTSCENE_MAP`, the fog
/// colour's fill for the rest (Kokiri Forest's and Gerudo Valley's layers are `SKYBOX_UNSET_1D`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Fill,
    /// The normal sky's configs `a` and `b` (`skybox::upload` slots) at `blend`, turned by `rot` (binary angle about y).
    Normal { a: u8, b: u8, blend: u8, rot: i16 },
    /// The cutscene map's `vr_holy0` toward `vr_holy1` at `blend`, six faces, turned by `rot`.
    Holy { blend: u8, rot: i16 },
}

impl Ending {
    /// The story's clock at the part's frame: `day` (the port's play clock) moved on 30 a frame while the script's
    /// `CS_MISC_TIME_ADVANCE_TO_NIGHT` acts, held under 19:00 (`CutsceneCmd_Misc`). NTSC's `skyboxTime` follows it up.
    pub fn day_time(&self, day: u16) -> u16 {
        let n = misc_count(&self.play.script.commands, MISC_TIME_ADVANCE_TO_NIGHT, self.play.frame);
        (u32::from(day) + 30 * n).min(u32::from(crate::env::clock_time(19, 0)) - 1) as u16
    }

    /// The part's sky at its clock, `day` the port's play clock. Death Mountain Trail's layer 4 is `SKYBOX_NORMAL_SKY` with
    /// `skyboxConfig` 0, which at 10:00 is the day sky alone (`gTimeBasedSkyboxConfigs[0]`: indices 1 and 1); the cutscene map's
    /// layer 5 is `SKYBOX_NORMAL_SKY` with config 1 (the `vr_cloud` files, not cooked: its fill stays). The sky turns 0.001 rad
    /// a frame (normal) or 0.005 (the cutscene map) from the scene's load (`Play_Update`, `skyboxCtx.rot.y`). The cutscene map's
    /// layer 5 shows config 1's noon row (`vr_cloud1` alone, its bundle's second sky, uploaded into the same slot).
    pub fn sky(&self, day: u16) -> Sky {
        let Some(id) = crate::env::Env::new(self.env).and_then(|e| e.skybox_id()) else { return Sky::Fill };
        let f = self.play.frame as i32;
        match (id, self.scene) {
            (SKYBOX_NORMAL_SKY, SCENE_DEATH_MOUNTAIN_TRAIL | SCENE_CUTSCENE_MAP) => Sky::Normal { a: 1, b: 1, blend: 0, rot: (-10 * f) as i16 },
            (SKYBOX_CUTSCENE_MAP, _) => Sky::Holy { blend: holy_blend(self.day_time(day)), rot: (-52 * f) as i16 },
            _ => Sky::Fill,
        }
    }
}

/// `Environment_UpdateSkybox` for `SKYBOX_CUTSCENE_MAP` (`skyboxConfig` 3): inside a `changeSkybox` row of
/// `gTimeBasedSkyboxConfigs[3]` the blend is `Environment_LerpWeight(end, start, skyboxTime) * 255`, else 0 (`vr_holy0` alone).
pub fn holy_blend(t: u16) -> u8 {
    use crate::env::clock_time as ct;
    let rows = [(ct(5, 0) + 1, ct(6, 0)), (ct(7, 0), ct(8, 0) + 1), (ct(16, 0), ct(17, 0) + 1), (ct(18, 0) + 1, ct(19, 0) + 1)];
    for (start, end) in rows {
        if t >= start && t < end {
            return (u32::from(t - start) * 255 / u32::from(end - start)) as u8;
        }
    }
    0
}

/// Link's pose under the part's player cue (`sCueToCsActionMap`, the `sCsActionEntries` rows, z_player.c): `(from the ending's pose
/// bank, clip, clip time Q12)`, or `None` for the walks (cues 1 to 4, the player code's own clips). Every clip runs at 2/3 of its speed
/// at the 1.5 frames an update of 20 Hz play: one clip frame a cutscene frame, counted from the frame after the cue starts (as the
/// opening's nightmare cues on the retail trace). Cue 11 loops clink_demo_standup_wait (`PLAYER_CSACTION_17`, type 7); cue 10 plays
/// clink_demo_standup once (`_16`, type 5), cue 8 clink_demo_get2 (`_14`) and cue 9 clink_demo_get3 (`_15`), each held on its last
/// frame (update type 11); cue 5 loops the body bank's nwait (`PLAYER_CSACTION_8`, `func_808515A4`, baked every fifth frame).
/// While Link floats down from the blue warp he is in his own clip ([`Descent`]), and the cue's pose starts when it takes him over.
pub fn link_pose(e: &Ending) -> Option<(bool, usize, u32)> {
    if let Some(d) = e.descent.as_ref() {
        return Some((true, CLIP_WARP_GOAL, d.time));
    }
    let play = &e.play;
    let c = play.script.camera.player_command(play.frame)?;
    let since = play.frame.saturating_sub((u32::from(c.start) + 1).max(e.landed.map_or(0, |l| l.1)));
    Some(match c.id {
        11 => (true, 0, (since % 30) << 12),
        10 => (true, 1, since.min(77) << 12),
        8 => (true, 2, since.min(19) << 12),
        9 => (true, 3, since.min(19) << 12),
        5 => (false, usize::from(crate::player::ANIM_NWAIT), (since << 12) / 5),
        _ => return None,
    })
}

/// Part9's NA_SE_EV_WHITE_OUT: Demo_Effect's light plays it at this `curFrame` (DemoEffect_UpdateLightEffect).
pub const WHITE_OUT_FRAME: u32 = 197;

/// The ending holds its last frame during the exit fade. Loading the death
/// cry again then would undo CUT_OFF and leave the old bank over the farewell.
#[inline(always)]
pub fn death_bank_due(acted: u32, frame: u32) -> bool {
    const PART9B_FRAME: u32 = 740;
    acted <= PART9B_FRAME && frame >= PART9B_FRAME
}

/// The Kokiri Emerald (Demo_Effect `DEMO_EFFECT_JEWEL_KOKIRI`, actor cue channel 1) at the clock: its position and yaw. Drawn while
/// its cue is not id 1 (`DemoEffect_DrawJewel`); `DemoEffect_UpdateJewelChild` puts it at the cue's point and turns it 0x400 an update.
pub fn emerald(play: &cutscene::Play) -> Option<([i32; 3], i16)> {
    let (pos, _, id, _, _) = play.actor_cue(1)?;
    (id != 1).then_some((pos, (play.frame as i16).wrapping_mul(0x400)))
}

/// Farore at the clock ([`farore`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Farore {
    /// The cue's point (units) and yaw (`DemoEffect_SetPosRotFromCue` with `shouldUpdateFacing`).
    pub pos: [i32; 3],
    pub yaw: i16,
    /// The goddess's turn about her aura's axis: `godLgt.rotation` (1 to 120, then 0, one a draw) times 3 degrees.
    pub turn: i16,
    /// This is the first frame of her cue id 3: `NA_SE_IT_DM_FLYING_GOD_DASH`.
    pub dash: bool,
}

/// Farore (Demo_Effect `DEMO_EFFECT_GOD_LGT_FARORE`, actor cue channel 2) at the clock, Part7 only. `DemoEffect_UpdateGodLgtFarore` puts
/// it at the cue's point (`DemoEffect_SetPosRotFromCue`), and on cue id 3 spawns the Lgt Shower ([`showers`]) and plays
/// `NA_SE_IT_DM_FLYING_GOD_DASH` with `SEQ_CS_EFFECTS_FARORE_MAGIC`; `DemoEffect_DrawGodLgt` draws it (the green aura,
/// `gGoldenGoddessAuraDL` with prim (170, 255, 170) and env (0, 200, 0), and the goddess, `gGoldenGoddessBodyDL`, turning 3 degrees a
/// draw) while its cue is not id 2, at actor scale 2.4 (entered by ENTR_KOKIRI_FOREST_0), holding `NA_SE_EV_GOD_FLYING`.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
pub fn farore(play: &cutscene::Play, layer: u8) -> Option<Farore> {
    if layer != 4 {
        return None;
    }
    let (pos, yaw, id, start, _) = play.actor_cue(2)?;
    let rotation = (play.frame + 1) % 121;
    (id != 2).then_some(Farore { pos, yaw, turn: (rotation * 32768 / 60) as i16, dash: id == 3 && play.frame == start })
}

/// The Lgt Showers (`DEMO_EFFECT_LGT_SHOWER`) alive at the clock, Part7 only: one spawned on each update Farore's cue is id 3, 150 units
/// under her, at scale (0.23, 0.15, 0.23); `DemoEffect_UpdateLgtShower` takes 3 from its alpha (255) and grows it by 1.05 an update
/// until the alpha is 3 or less. Each: its point (units), alpha, and X/Z and Y scales (Q12).
pub fn showers(play: &cutscene::Play, layer: u8) -> [Option<([i32; 3], u8, i32, i32)>; 2] {
    let mut out = [None; 2];
    if layer != 4 {
        return out;
    }
    let mut n = 0;
    let mut spawn = 0u32;
    while n < out.len() && spawn <= play.frame {
        // The cue window holding `spawn`: a shower for each of its frames while its id is 3.
        let Some((pos, _, id, start, end)) = play.script.camera.actor_cue_window(2, spawn) else { break };
        if id == 3 {
            let age = play.frame - spawn;
            if age < 85 {
                let (mut xz, mut y) = (942, 614);
                for _ in 0..age {
                    xz = xz * 4301 >> 12;
                    y = y * 4301 >> 12;
                }
                out[n] = Some(([pos[0], pos[1] - 150, pos[2]], (255 - 3 * age) as u8, xz, y));
                n += 1;
            }
            spawn += 1;
        } else {
            spawn = end.max(start + 1).max(spawn + 1);
        }
    }
    out
}

/// The placements of an OACT blob (header 8 bytes, entries of 16: id, position, rotation, params) as (id, position, params).
fn placements(actors: &[u8]) -> impl Iterator<Item = (u16, [i32; 3], u16)> + '_ {
    let n = actors.get(6..8).map_or(0, |c| usize::from(u16::from_le_bytes([c[0], c[1]])));
    actors.get(8..).unwrap_or(&[]).chunks_exact(16).take(n).map(|e| {
        let h = |o: usize| u16::from_le_bytes([e[o], e[o + 1]]);
        (h(0), [h(2) as i16 as i32, h(4) as i16 as i32, h(6) as i16 as i32], h(14))
    })
}

/// Door_Warp1 `WARP_DESTINATION` on a part's layer (`DoorWarp1_Init` -> `DoorWarp1_SetupWarp`): `None` without one; else whether it
/// survives its init. It kills itself unless the entrance is one of the adult warp arrivals or the layer is a cutscene layer
/// (`IS_CUTSCENE_LAYER`, every ending layer), or when Link's start mode (`params & 0xF00`) is not 0x200 (the blue warp's), or
/// when Link stands more than 100 units from it on XZ (`Actor_WorldDistXZToActor`). Room actors are spawned on the first update,
/// before any cue moves Link, so `link` is where the arrival set him down: spot04 layer 5's spawn (4272, -175, -430) is 1415 units
/// from its warp (2857, 0, -594, Link's cue point), and the N64's arrival shows no warp light. `DoorWarp1_Destination` and its
/// draw are not ported: no slice layer keeps one alive.
pub fn arrival_warp(actors: &[u8], link: [i32; 3], player_params: u16) -> Option<bool> {
    let (_, pos, _) = placements(actors).find(|&(id, _, params)| id == DOOR_WARP1 && params == WARP_DESTINATION)?;
    let (dx, dz) = (link[0] - pos[0], link[2] - pos[2]);
    let near = dx.abs() <= 100 && dz.abs() <= 100 && dx * dx + dz * dz <= 100 * 100;
    Some(player_params & 0xF00 == 0x200 && near)
}

/// Demo_Effect `DEMO_EFFECT_LIGHT` (z_demo_effect.c): a billboarded flash (gEffFlash1DL, drawn twice turning opposite ways) that
/// grows under its cue. Spot04 layer 6 places one, params 0x2112: green (`DEMO_EFFECT_LIGHT_GREEN`, prim white, env (0, 200, 0)),
/// large (`params >> 8 & 0xF`); its channel-7 cue id 2 (Part9 frames 196 to 217) is the flash on the treetop before the gray fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LightFx {
    pub large: bool,
    /// The actor scale (Q12): 0 from `DemoEffect_Init`.
    pub scale: i32,
    /// `light.rotation` (degrees) and `light.scaleFlag`.
    pub rotation: u16,
    pub scale_flag: u8,
    /// Its cue's point (units) and id, as the last update read them.
    pub pos: [i32; 3],
    pub cue: Option<u16>,
}

impl LightFx {
    /// `DemoEffect_Init` of the layer's light (the first green one placed), if any.
    pub fn placed(actors: &[u8]) -> Option<LightFx> {
        let (_, pos, params) = placements(actors).find(|&(id, _, params)| id == DEMO_EFFECT && params & 0xFF == DEMO_EFFECT_LIGHT
            && matches!(params >> 12, LIGHT_GREEN | LIGHT_GREEN2))?;
        Some(LightFx { large: params >> 8 & 0xF != 0, scale: 0, rotation: 0, scale_flag: 0, pos, cue: None })
    }

    /// `DemoEffect_UpdateLightEffect` with the cue of channel 7 (`play.actor_cue`): at its point; under id 2, while `rotation` is
    /// under 240, the scale grows by 0.05 an update to 2.03 (large) or 0.001 to 0.23, and `rotation` gains 6, `scaleFlag` 1. No cue of
    /// the slice is id 3 (the shrink, `Math_SmoothStepToF` to 0), so it is not ported.
    pub fn tick(&mut self, cue: Option<([i32; 3], i16, u16, u32, u32)>) {
        let Some((pos, _, id, _, _)) = cue else { return };
        self.pos = pos;
        self.cue = Some(id);
        if id == 2 {
            if self.rotation < 240 {
                let (step, cap) = if self.large { (205, 8315) } else { (4, 942) };
                if self.scale < cap {
                    self.scale += step;
                }
            }
            self.rotation += 6;
            self.scale_flag = self.scale_flag.wrapping_add(1);
        }
    }

    /// `DemoEffect_DrawLightEffect`: drawn while its cue is not id 1 (and its scale is not 0), as (point, scale Q12 with the
    /// `scaleFlag & 1` pulse of 1.05, turn in binary angle). Its first draw skips (`light.flicker`); that one is spent on the frame
    /// before the script's first cue, when the actor is still at scale 0.
    pub fn draw(&self) -> Option<([i32; 3], i32, i16)> {
        if self.cue == Some(1) || self.scale == 0 {
            return None;
        }
        let scale = if self.scale_flag & 1 != 0 { self.scale * 4301 >> 12 } else { self.scale };
        Some((self.pos, scale, (i32::from(self.rotation) * 32768 / 180) as i16))
    }
}

/// How many times a script's `CS_CMD_MISC` entry of `kind` has acted by the end of `frame`: `CutsceneCmd_Misc` runs it on each frame
/// from `startFrame` while `curFrame < endFrame` (0 without such an entry).
#[inline(never)] // three sites of ~600 B (the ending only)
#[optimize(size)]
fn misc_count(c: &cutscene::Commands, kind: u16, frame: u32) -> u32 {
    c.misc_window(kind).map_or(0, |(start, end)| (frame + 1).min(u32::from(end)).saturating_sub(u32::from(start)))
}

/// Kokiri Forest's segment 0x0B env alpha, the Deku Tree's bark (`Scene_DrawConfigKokiriForest`: `spA0 * 0.1`, `spA0` 500 alive). On
/// Part9's layer (6) it is `drawParams[0] + 500`, which the script's `CS_MISC_DEKU_TREE_DEATH` raises by 20 each frame it acts while
/// under 1650: the tree withers. On a gameplay layer once EVENTCHKINF_07 is set (`withered`) it is 2150; the cutscene layers 4 and 5
/// (and the arrival waiting on layer 5, `arriving`) show it alive. `part`: the part playing.
pub fn tree_env_alpha(part: Option<&Ending>, arriving: bool, withered: bool) -> u8 {
    let spa0 = match part {
        Some(e) if e.layer == 6 => 500 + (20 * misc_count(&e.play.script.commands, MISC_DEKU_TREE_DEATH, e.play.frame)).min(1660),
        Some(_) => 500,
        None if withered && !arriving => 2150,
        None => 500,
    };
    (spa0 / 10) as u8
}

/// Kokiri Forest's segment 0x0A env alpha, the grass (`Scene_DrawConfigKokiriForest`: `spA3`, 128). On Part7's layer (4) it is
/// `255 - drawParams[0]`, which the script's `CS_MISC_FADE_KOKIRI_GRASS_ENV_ALPHA` raises by 4 each frame it acts while at most 127.
pub fn grass_env_alpha(part: Option<&Ending>) -> u8 {
    match part {
        Some(e) if e.layer == 4 => (255 - (4 * misc_count(&e.play.script.commands, MISC_FADE_KOKIRI_GRASS, e.play.frame)).min(128)) as u8,
        _ => 128,
    }
}

/// Part9's frame for the tree's death cry: `CS_MISC_DEKU_TREE_DEATH` plays `NA_SE_EV_DEKU_DEATH` at `curFrame == 783`.
pub const DEATH_SOUND_FRAME: u32 = 783;

/// Spawn 0 of the arrival layer's own spawn list (one 14-byte record: position, rotation, the player entry's params), the point
/// `ENTR_KOKIRI_FOREST_0` sets Link down at under `CS_INDEX_1`.
pub fn arrival(spawns: &[u8]) -> Option<([i32; 3], i16, u16)> {
    let r = spawns.get(..14)?;
    let s = |o: usize| i16::from_le_bytes([r[o], r[o + 1]]);
    Some(([s(0).into(), s(2).into(), s(4).into()], s(8), u16::from_le_bytes([r[12], r[13]])))
}

/// `Player_StartMode_BlueWarp` puts Link this far above the spawn (`world.pos.y += 800`).
pub const WARP_HEIGHT: i32 = 800;
/// gPlayerAnim_link_okarina_warp_goal in the ending's pose bank (the fifth clip, 45 frames): Link floating down with his arms out.
pub const CLIP_WARP_GOAL: usize = 4;
/// The clip's frames (Q12): played once to frame 24 while he floats (`LinkAnimation_Change(..., 2.0f / 3.0f, 0.0f, 24.0f,
/// ANIMMODE_ONCE, 0.0f)`), then on to its last frame (`animLength - 1`) once he stands.
const WARP_GOAL_FLOAT_END: u32 = 24 << 12;
const WARP_GOAL_LAST: u32 = 44 << 12;
/// `sYDistToFloor` under which the clip plays and the fall eases (`Player_Action_BlueWarpArrive`).
const WARP_EASE_HEIGHT: i32 = 150;

/// What one update of the descent did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DescentStep {
    Floating,
    /// He touched the ground at the end of the clip's first part: `Player_PlayLandingSfx` (`NA_SE_PL_LAND` + the floor's offset).
    Landed,
    /// The clip is over and he stands: the script's player cue takes him (`Player_StartCsAction` in Kokiri Forest).
    Done,
}

/// Link arriving from the blue warp (`Player_StartMode_BlueWarp`, `Player_Action_BlueWarpArrive`, z_player.c). He starts 800 units
/// up with the clip on frame 0; the player code moves him each update as any actor (gravity -1, at most 20 down, the floor), and
/// once he is less than 150 above the floor his fall eases toward 2 up (`Math_SmoothStepToF(&velocity.y, 2.0f, 0.3f, 8.0f, 0.5f)`:
/// he floats down at about 1.3 units an update) and the clip plays, one frame an update (2/3 speed at 1.5 frames an update).
/// The clip holds frame 24 until he is on the ground; then it plays on to its end and his cue takes over. While a player cue is
/// set, `func_808529D0` puts him at its point and yaw each update with his height kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descent {
    /// The clip's time (Q12).
    pub time: u32,
    end: u32,
    /// `av2.playedLandingSfx`.
    landed: bool,
    /// The height he started at (units), for the journeys.
    pub start_y: i32,
}

impl Descent {
    /// `Player_StartMode_BlueWarp`: Link 800 above where the arrival set him down, still, the clip on frame 0.
    #[inline(always)]
    pub fn start(link: &mut crate::player::Player) -> Descent {
        let p = link.pos_units();
        let start_y = p[1] + WARP_HEIGHT;
        link.set_pos_units([p[0], start_y, p[2]]);
        link.vel_y = 0;
        link.speed_xz = 0;
        link.end_air_move();
        Descent { time: 0, end: WARP_GOAL_FLOAT_END, landed: false, start_y }
    }

    /// `Player_Action_BlueWarpArrive`, after this update's player code (movement and floor) and with the frame's player cue.
    #[inline(always)]
    pub fn step(&mut self, link: &mut crate::player::Player, cue: Option<crate::titlecam::PlayerCommand>) -> DescentStep {
        let mut step = DescentStep::Floating;
        if link.pos_units()[1] - link.floor_y < WARP_EASE_HEIGHT {
            // LinkAnimation_Update (ANIMMODE_ONCE): true once the clip stands on its end frame.
            let finished = self.time == self.end;
            if !finished {
                self.time = (self.time + (1 << 12)).min(self.end);
            } else if !self.landed {
                if link.on_ground {
                    self.end = WARP_GOAL_LAST;
                    self.landed = true;
                    step = DescentStep::Landed;
                }
            } else {
                return DescentStep::Done;
            }
            smooth_step_to(&mut link.vel_y, 2 << 12, 8 << 12, 1 << 11);
        }
        if let Some(c) = cue {
            // func_808529D0 with the height put back.
            link.pos[0] = c.from[0] << 8;
            link.pos[2] = c.from[2] << 8;
            link.yaw = c.yaw;
            link.shape_yaw = c.yaw;
        }
        step
    }
}

/// `Math_SmoothStepToF(value, target, 0.3f, step, min_step)` in Q12.
#[inline(always)]
fn smooth_step_to(value: &mut i32, target: i32, step: i32, min_step: i32) {
    if *value == target {
        return;
    }
    let d = (target - *value) * 3 / 10;
    if d >= min_step || d <= -min_step {
        *value += d.clamp(-step, step);
    } else if d > 0 {
        *value = (*value + min_step).min(target);
    } else {
        *value = (*value - min_step).max(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn death_bank_loads_once_even_when_the_final_frame_is_held() {
        assert!(!death_bank_due(739, 739));
        assert!(death_bank_due(740, 740));
        assert!(death_bank_due(739, 741));
        assert!(!death_bank_due(741, 740));
        // events advances acted one past the last processed frame. CUT_OFF
        // must survive every subsequent update of the held destination.
        assert!(!death_bank_due(1001, 1000));
    }

    fn aligned(path: &str) -> &'static [u8] {
        let data = std::fs::read(path).unwrap();
        let words: Vec<u32> = data.chunks(4).map(|b| { let mut w = [0u8; 4]; w[..b.len()].copy_from_slice(b); u32::from_le_bytes(w) }).collect();
        let words = Box::leak(words.into_boxed_slice());
        unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), data.len()) }
    }

    fn blobs() -> Blobs {
        let root = std::env::var("OOT_MIDO_DATA").expect("cooked data");
        let part = |l: u8| (aligned(&format!("{root}/scenes/spot04_cs{l}.otcm")), aligned(&format!("{root}/scenes/spot04_cs{l}.ocs")),
            aligned(&format!("{root}/scenes/spot04_cs{l}.oenv")), aligned(&format!("{root}/scenes/spot04_cs{l}_room_1.oact")));
        [part(4), part(5), part(6)]
    }

    /// The blue warp's arrival on Kokiri Forest's own collision: Link starts 800 over layer 5's spawn, his player cue (5, from Part1's
    /// frame 1) puts him over its point (2857, -594) with his height kept, he falls at up to 20 an update, eases under 150 to the
    /// float (about 1.3 units an update), holds the clip's frame 24 until he stands, plays it to 44, and only then does the cue take him.
    /// The tick order is the frame's: the player code with no cue (the player phase), then `Player_Action_BlueWarpArrive`, then the clock.
    #[test]
    fn blue_warp_arrival_floats_down_then_hands_to_the_cue() {
        use crate::player::{Action, Input, Player};
        let root = std::env::var("OOT_MIDO_DATA").expect("cooked data");
        let col_words = aligned(&format!("{root}/scenes/spot04_scene.col"));
        let col = crate::collision::Col::new(col_words).unwrap();
        let skm_words = aligned(&std::env::var("OOT_CRAWL_SKM").unwrap());
        let skm = crate::skeleton::Skm::new(skm_words).unwrap();
        let (spawn, yaw, params) = arrival(aligned(&format!("{root}/scenes/spot04_cs5.spawns"))).unwrap();
        assert_eq!((spawn, params & 0xF00), ([4272, -175, -430], 0x200), "layer 5's spawn, start mode PLAYER_START_MODE_BLUE_WARP");
        let blobs = blobs();
        let mut e = Ending::start(ARRIVAL_LAYER, &blobs).unwrap();
        // Player_Init then its start mode at once, as the scene load builds him (scene_change: Player::new, then the ending starts in
        // the same tick): he has never touched the ground, so his first fall keeps its speed (no UPDBGCHECKINFO_FLAG_4 reset).
        let mut link = Player::new(spawn, yaw);
        let mut d = Descent::start(&mut link);
        assert_eq!((d.start_y, link.pos_units()[1]), (625, 625));
        e.descent = Some(d);
        assert_eq!(link_pose(&e), Some((true, CLIP_WARP_GOAL, 0)), "the arrival's own clip while he floats");
        e.descent = None;
        let (mut ticks, mut eased_at, mut landed_at, mut fastest, mut floats) = (0u32, None, None, 0, Vec::new());
        loop {
            ticks += 1;
            assert!(ticks < 400, "Link never landed");
            let before = link.pos_units()[1];
            link.speed_xz = 0;
            link.action = Action::Cutscene;
            link.update(&Input::default(), 0, Some(&col), &skm);
            fastest = fastest.max(before - link.pos_units()[1]);
            let step = d.step(&mut link, e.play.script.camera.player_command(e.play.frame));
            if eased_at.is_none() && d.time > 0 { eased_at = Some(ticks); }
            if landed_at.is_none() && eased_at.is_some() { floats.push(before - link.pos_units()[1]); }
            if step == DescentStep::Landed { landed_at = Some(ticks); assert_eq!(d.time, 24 << 12, "frame 24 held until he stands"); }
            if step == DescentStep::Done { break; }
            e.play.tick(false);
        }
        let landed_at = landed_at.expect("a landing");
        let p = link.pos_units();
        // Over the cue's point, on the floor there (its cue y is 0), facing the cue's yaw.
        assert_eq!((p[0], p[2], link.shape_yaw), (2857, -594, 22027));
        assert!(link.on_ground && (p[1] - link.floor_y).abs() <= 1 && p[1].abs() <= 2, "{p:?} floor {}", link.floor_y);
        // 20 an update at 1.5 frames an update: 30 units an update at most.
        assert_eq!(fastest, 30);
        // The float: 2 units an update once the ease has settled (velocity -1/3 before gravity, times 1.5).
        assert!(floats.len() > 20 && floats.iter().rev().skip(1).take(15).all(|&f| f == 2), "{floats:?}");
        // The clip's second half (24 to 44) after the landing, one frame an update, then the cue: 21 updates.
        assert_eq!(ticks - landed_at, 21);
        assert_eq!(d.time, 44 << 12);
        // No text holds Part1's clock before then: the cue takes him at frame 78 (the journeys' OOT_ENDING_DESCENT word 2).
        assert_eq!((landed_at, ticks, e.play.frame, p[1]), (58, 79, 78, 0));
        // Cue 5's idle starts when it takes him, not at its start frame.
        e.landed = Some((p[1], e.play.frame));
        assert_eq!(link_pose(&e), Some((false, usize::from(crate::player::ANIM_NWAIT), 0)));
    }

    /// The cooked parts: Part1's lines and its destination, Part1 -> Part7 -> Part9 -> play, the choice's second answer, the
    /// warp's arrival point.
    #[test]
    fn ending_parts() {
        let blobs = blobs();
        let mut e = Ending::start(ARRIVAL_LAYER, &blobs).expect("Part1 parses");
        assert_eq!(e.play.script.commands.destination(), Some((DEST_GANON_HORSE, 565)));
        assert_eq!(e.play.script.commands.answer(0x1092, 1), Some(0x1026));
        assert_eq!(e.play.script.commands.answer(0x1092, 0), None);
        let mut opened = Vec::new();
        let mut open = false;
        for _ in 0..2000 {
            if let Some(id) = e.play.tick(open) { opened.push(id); open = true; } else { open = false; }
            if e.next().is_some() { break; }
        }
        assert_eq!(opened, [0x1024, 0x1091, 0x1092, 0x1027]);
        assert_eq!(e.next(), Some(Next::Scene(HOPS[0])));
        let seven = Ending::start(4, &blobs).unwrap();
        assert_eq!(seven.play.script.commands.destination(), Some((DEST_TRIFORCE_CREATION, 190)));
        let nine = Ending::start(6, &blobs).unwrap();
        assert_eq!(nine.play.script.commands.destination(), Some((0x0E, 1170)));
        assert!(Ending::start(3, &blobs).is_none() && Ending::start(7, &blobs).is_none());
        // Part9: Link stands up (cues 11, 10), holds the Emerald up (8, 9) and waits (5); the Emerald shows from 218 to 640 (an actor cue holds from its start frame to the frame before its end).
        let mut nine = nine;
        let mut seen = Vec::new();
        let mut shown = Vec::new();
        while nine.play.frame < 1066 {
            if let Some((bank, clip, _)) = link_pose(&nine) { if seen.last() != Some(&(bank, clip)) { seen.push((bank, clip)); } }
            if emerald(&nine.play).is_some() { shown.push(nine.play.frame); }
            nine.play.tick(false);
        }
        assert_eq!(seen, [(true, 0), (true, 1), (false, 25), (true, 2), (true, 3), (false, 25)]);
        assert_eq!((shown.first(), shown.last()), (Some(&218), Some(&640)));
        // Part1: Navi comes down to Link from the treetop (cue 1 at y 300, then cue 4 to y 45).
        let mut one = Ending::start(ARRIVAL_LAYER, &blobs).unwrap();
        let mut navi = crate::navi::Navi::new([2847, 60, -585]);
        for _ in 0..80 { one.play.tick(false); navi.cue(one.play.navi_cue().expect("Navi on channel 8")); }
        let n = navi.pos_units();
        assert!((n[1] - 45).abs() < 20 && (n[0] - 2847).abs() < 30, "{n:?}");
        // The scripts' music: Part1 stops the tree's theme at 0 and starts NA_BGM_DEKU_TREE_CS (75) at 180; Part9 fades the music at 190
        // and 710, NA_BGM_SPIRITUAL_STONE (50) at 303, the tree's theme again at 580; the death cry at 783 (inside its MISC window).
        let heard = |layer: u8| { let e = Ending::start(layer, &blobs).unwrap();
            (0..1200).filter_map(|f| e.play.script.commands.sequence(f).map(|s| (f, s))).collect::<Vec<_>>() };
        use cutscene::Sequence::*;
        assert_eq!(heard(5), [(0, Stop(75)), (180, Start(75))]);
        assert_eq!(heard(6), [(190, FadeOut(50)), (303, Start(50)), (580, Start(75)), (710, FadeOut(100))]);
        let at = |layer: u8, frame: u32| { let mut e = Ending::start(layer, &blobs).unwrap(); while e.play.frame < frame { e.play.tick(false); } e };
        let cry = |layer: u8, from: u32, to: u32| { let mut e = at(layer, to); e.acted = from; e.death_cry_due() };
        assert!(cry(6, 780, 783) && cry(6, 783, 790) && !cry(6, 784, 790) && !cry(6, 700, 782) && !cry(5, 0, 900));
        // The grass (Part7's CS_MISC_FADE_KOKIRI_GRASS_ENV_ALPHA, 127 to 167) and the bark (Part9's CS_MISC_DEKU_TREE_DEATH, 782 to 890).
        assert_eq!((grass_env_alpha(None), grass_env_alpha(Some(&at(4, 126))), grass_env_alpha(Some(&at(4, 127))), grass_env_alpha(Some(&at(4, 180)))), (128, 255, 251, 127));
        assert_eq!(grass_env_alpha(Some(&at(6, 150))), 128);
        assert_eq!(tree_env_alpha(None, false, false), 50);
        assert_eq!(tree_env_alpha(Some(&at(5, 400)), false, true), 50);
        assert_eq!(tree_env_alpha(Some(&at(6, 781)), false, false), 50);
        assert_eq!(tree_env_alpha(Some(&at(6, 782)), false, false), 52);
        assert_eq!(tree_env_alpha(Some(&at(6, 1000)), false, false), 216);
        assert_eq!(tree_env_alpha(None, false, true), 215);
        assert_eq!(tree_env_alpha(None, true, true), 50);
        // Part9's gray flash: in over 212..216, out over 217..228, nothing after.
        use cutscene::FillColor::Gray;
        assert_eq!(at(6, 211).fill(), None);
        assert_eq!(at(6, 214).fill(), Some((Gray, 127)));
        assert_eq!(at(6, 216).fill(), Some((Gray, 255)));
        assert_eq!(at(6, 228).fill(), Some((Gray, 0)));
        assert!(at(5, 300).fill().is_none() && at(4, 100).fill().is_none());
        // Lights: Part7 holds its layer's setting 1 from frame 0 and has blended to 3 by 180 (it switches at 102); Part9 its setting 2 over the Emerald;
        // Part1 has no light command, so its layer's header decides: LIGHT_MODE_SETTINGS, setting 0 (ambient (60, 60, 50), fog (200, 200, 150)).
        let amb = |e: &Ending| e.light(crate::env::clock_time(10, 0)).map(|s| s.ambient);
        assert_eq!(amb(&at(4, 10)), Some((20, 20, 40)));
        assert_eq!(amb(&at(4, 180)), Some((60, 50, 131)));
        assert_eq!(amb(&at(6, 400)), Some((100, 90, 90)));
        let env5 = crate::env::Env::new(blobs[1].2).unwrap();
        assert!(env5.holds_setting());
        assert_eq!(amb(&at(5, 100)), Some((60, 60, 50)));
        assert_eq!(at(5, 100).light(crate::env::clock_time(10, 0)).map(|s| s.fog_color), Some((200, 200, 150)));
        // Part7: Farore on channel 2.
        let mut seven = Ending::start(4, &blobs).unwrap();
        let mut seen = Vec::new();
        let mut shower = Vec::new();
        while seven.play.frame < 190 {
            let cue = seven.play.actor_cue(2).map(|(_, _, id, s, e)| (id, s, e));
            if seen.last() != Some(&cue) { seen.push(cue); }
            if farore(&seven.play, 4).is_some_and(|f| f.dash) { shower.push(seven.play.frame); }
            seven.play.tick(false);
        }
        // Seen from frame 0 to 78 (cue ids 1, 1, 3, 1, 1), the shower on frame 23, hidden under cue id 2 from 79.
        assert_eq!(seen, [Some((1, 0, 19)), Some((1, 20, 23)), Some((3, 23, 25)), Some((1, 25, 59)), Some((1, 59, 79)), Some((2, 79, 3000))]);
        assert_eq!(shower, [23]);
        assert!(farore(&Ending::start(5, &blobs).unwrap().play, 5).is_none());
        // One shower for each update of cue id 3 (frames 23 and 24), fading by 3 an update.
        let alphas = |f: u32| showers(&at(4, f).play, 4).map(|s| s.map(|s| s.1));
        assert_eq!((alphas(22), alphas(23), alphas(30), alphas(108), alphas(109)), ([None, None], [Some(255), None], [Some(234), Some(237)], [Some(3), None], [None, None]));
        assert_eq!(showers(&at(4, 23).play, 4)[0].map(|s| (s.2, s.3)), Some((942, 614)));
        let root = std::env::var("OOT_MIDO_DATA").unwrap();
        let spawns = std::fs::read(format!("{root}/scenes/spot04_cs5.spawns")).unwrap();
        assert_eq!(arrival(&spawns), Some(([4272, -175, -430], 25486, 0x02FF)));
        // Door_Warp1 WARP_DESTINATION (layer 5 only): killed at its init, Link is set down 1415 units away; it would live at its point.
        let (spawn, _, params) = arrival(&spawns).unwrap();
        assert_eq!(arrival_warp(blobs[1].3, spawn, params), Some(false));
        assert_eq!(arrival_warp(blobs[1].3, [2857, 0, -594], params), Some(true));
        assert_eq!(arrival_warp(blobs[1].3, [2857, 0, -594], 0x0FFF), Some(false));
        assert_eq!(arrival_warp(blobs[2].3, spawn, params), None);
        // Demo_Effect's light: placed on layer 6 only (params 0x2112: green, large), drawn under its channel-7 cue id 2, growing.
        assert!(Ending::start(4, &blobs).unwrap().light.is_none() && Ending::start(5, &blobs).unwrap().light.is_none());
        let mut nine = Ending::start(6, &blobs).unwrap();
        assert_eq!(nine.light.map(|l| l.large), Some(true));
        let mut drawn = Vec::new();
        while nine.play.frame < 400 {
            nine.play.tick(false);
            nine.light_tick();
            if let Some((pos, scale, _)) = nine.light.unwrap().draw() { drawn.push((nine.play.frame, pos, scale)); }
        }
        let (first, last) = (drawn.first().unwrap(), drawn.last().unwrap());
        assert_eq!((first.0, last.0, first.1), (196, 216, [3795, 413, -1103]));
        assert_eq!((first.2, last.2), (205 * 4301 >> 12, 21 * 205 * 4301 >> 12));
        assert_eq!(nine.light.unwrap().rotation, 126);
    }

    #[test]
    fn holy_sky_blends_only_inside_its_change_rows() {
        use crate::env::clock_time as ct;
        // gTimeBasedSkyboxConfigs[3]: vr_holy0 alone outside the changeSkybox rows, a rising blend inside them.
        assert_eq!(holy_blend(ct(10, 0)), 0);
        assert_eq!(holy_blend(ct(16, 0)), 0);
        assert_eq!(holy_blend(ct(16, 30)), 127);
        assert_eq!(holy_blend(ct(17, 0) + 1), 0);
        assert_eq!(holy_blend(ct(19, 0) - 1), 254);
    }

    #[test]
    fn the_storms_strike_on_their_scripts_frames() {
        for (scene, layer, script) in [
            (SCENE_GERUDO_VALLEY, 4, &include_bytes!("../../data/scenes/spot09_cs4.ocs")[..]),
            (SCENE_GERUDO_VALLEY, 5, &include_bytes!("../../data/scenes/spot09_cs5.ocs")[..]),
            (SCENE_CUTSCENE_MAP, 5, &include_bytes!("../../data/scenes/hiral_demo_cs5.ocs")[..]),
        ] {
            let commands = crate::cutscene::Commands::new(script).unwrap();
            let frames: Vec<u16> = (0..2000).filter(|&f| commands.misc_started(2, f, f).is_some()).map(|f| f as u16).collect();
            assert_eq!(strikes(scene, layer), frames);
        }
    }
}
