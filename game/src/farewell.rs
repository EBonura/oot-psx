//! Saria's farewell on the bridge out of Kokiri Forest, after the Deku Tree's ending (the first time Link takes the bridge exit).
//!
//! `Cutscene_HandleConditionalTriggers` (z_demo.c): entering Lost Woods by `ENTR_LOST_WOODS_9` (the Kokiri Forest exit onto the bridge,
//! spot10 spawn 9 in room 5) with EVENTCHKINF_C1 clear sets the flag, gives `ITEM_OCARINA_FAIRY` (`Item_Give`, before the cutscene
//! starts) and swaps the entrance for `ENTR_LOST_WOODS_0` with `CS_INDEX_0`: scene layer 4, whose script is `gLostWoodsFairyOcarinaCs`
//! (Saria as `DemoSa_InitBridge`, her lines, the ocarina's fanfare). The script ends in `CS_DEST_HYRULE_FIELD_FROM_FAIRY_OCARINA`:
//! `ENTR_HYRULE_FIELD_3` at a black fade. The script plays through the shared reader ([`crate::cutscene`]); this module holds the
//! trigger and the script's routing.

/// The farewell's bundle (chunk 260, read with the Forest kit while the farewell waits for its Lost Woods load): the script (OTCM blob,
/// script bytes), Saria's bridge skeleton (`saria_bridge.skm`), Link's right hand holding the Fairy Ocarina
/// (`gLinkChildRightHandHoldingFairyOcarinaNearDL`, object_link_child), Link's cue poses (`farewell_link.skm`, [`link_pose`]) and
/// room 5's layer 4 actors (Saria's spawn, [`saria_spawn`]).
pub const PARTS: usize = 6;
pub const PART_SCRIPT: usize = 0;
pub const PART_SARIA: usize = 2;
pub const PART_OCARINA: usize = 3;
pub const PART_LINK: usize = 4;
pub const PART_ACTORS: usize = 5;

/// `ENTR_LOST_WOODS_9`: the bridge, from Kokiri Forest.
pub const BRIDGE_ENTRANCE: u16 = 0x05E0;
/// `ENTR_LOST_WOODS_0`: the entrance the trigger swaps in (with `CS_INDEX_0`).
pub const CUTSCENE_ENTRANCE: u16 = 0x011E;
/// The scene layer `CS_INDEX_0` picks (`gSaveContext.sceneLayer = 4 + CS_INDEX_n`).
pub const LAYER: u8 = 4;
/// `EVENTCHKINF_C1`: the farewell has played.
pub const EVENT_FAREWELL: u16 = 0xC1;
/// `ITEM_OCARINA_FAIRY`.
pub const ITEM_OCARINA_FAIRY: u8 = 0x07;
/// `CS_DEST_HYRULE_FIELD_FROM_FAIRY_OCARINA` and where it sends play, `ENTR_HYRULE_FIELD_3` (`CutsceneCmd_Destination`).
pub const DEST_HYRULE_FIELD: u16 = 0x72;
pub const EXIT_ENTRANCE: u16 = 0x0185;
/// `NA_BGM_OCA_FAIRY_GET`: the script's `CS_CMD_START_SEQ`.
pub const NA_BGM_OCA_FAIRY_GET: u16 = 61;

/// `Cutscene_HandleConditionalTriggers` for this one case: the entrance play goes on with and whether the farewell starts (the
/// caller then sets EVENTCHKINF_C1, gives the Fairy Ocarina and plays layer [`LAYER`]).
pub fn trigger(entrance: u16, farewell_seen: bool) -> (u16, bool) {
    if entrance == BRIDGE_ENTRANCE && !farewell_seen {
        (CUTSCENE_ENTRANCE, true)
    } else {
        (entrance, false)
    }
}

/// Where the script sends play once its clock reaches the destination frame: `Some(entrance)` from then on.
pub fn next(commands: &crate::cutscene::Commands, frame: u32) -> Option<u16> {
    let (dest, at) = commands.destination()?;
    (dest == DEST_HYRULE_FIELD && frame >= u32::from(at)).then_some(EXIT_ENTRANCE)
}

/// What Saria does on the bridge (`DemoSa_CsBridge_CheckNextAction`, z_demo_sa.c: actor cue channel 1, acted on when its id changes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saria {
    /// Cue 4 (and before her first cue, `DemoSa_InitBridge`): not drawn.
    Hidden,
    /// Cue 12, after cue 4 (`DemoSa_CsBridge_LookAtLink`): put at the cue's start point and faded in over 10 updates
    /// (`DemoSa_Action_BridgeFadeIn`, `DemoSa_CsBridge_Fade`), then looking sad.
    FadeIn,
    /// Cue 12 otherwise, or once faded in: `gSariaWaitOnBridgeAnim`, looped, eyes sad.
    LookingSad,
    /// Cue 13: `gSariaHoldOcarinaAnim`, looped, the ocarina in her hands, eyes closed.
    ClutchOcarina,
    /// Cue 14: `gSariaGiveLinkOcarinaAnim` once (8-frame morph), then `gSariaHoldOutOcarinaAnim` looped.
    GiveOcarina,
}

/// Her right hand (0-based limb 14, object_sa `gSariaRightHandLimb`) and the appended hand holding the ocarina, the limb after her
/// sixteen (the head's overflow part comes after it).
pub const RIGHT_HAND: u32 = 14;
pub const HAND_WITH_OCARINA: u32 = 16;

/// Saria's clips in the farewell's own skeleton (`saria_bridge.skm`, cooked from object_sa with her sad eyes and closed mouth):
/// `gSariaWaitOnBridgeAnim`, `gSariaHoldOcarinaAnim`, `gSariaGiveLinkOcarinaAnim`, `gSariaHoldOutOcarinaAnim`.
pub const CLIP_WAIT: u8 = 0;
pub const CLIP_HOLD: u8 = 1;
pub const CLIP_GIVE: u8 = 2;
pub const CLIP_HOLD_OUT: u8 = 3;
/// `kREG(17) + 10.0f`: the fade-in's updates.
pub const FADE_UPDATES: u8 = 10;
/// The bridge model has 16 limbs plus the hand alternate and the head overflow.
pub const BRIDGE_JOINTS: usize = 3 + 18 * 3;
const GIVE_UPDATES: u8 = 8;

/// Saria on the bridge (Demo_Sa with params 5, `DemoSa_InitBridge`): her action, the cue id she last took, the fade, where the cue put
/// her, and her clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bridge {
    pub action: Saria,
    cue: u16,
    /// `fadeTimer`, in updates (0 to [`FADE_UPDATES`]): her alpha is `fade * 255 / 10`.
    pub fade: u8,
    pub pos: [i32; 3],
    pub yaw: i16,
    pub clip: u8,
    // Demo_Sa advances one whole frame per update. These clips have at most 24 frames.
    frame: u8,
    // Negative morph time freezes the outgoing clip at the instant of the change.
    frozen: (u8, u8),
}

impl Bridge {
    /// `DemoSa_InitBridge`: hidden, `gSariaWaitOnBridgeAnim` set.
    pub const fn new() -> Self {
        Self { action: Saria::Hidden, cue: 0, fade: 0, pos: [0; 3], yaw: 0, clip: CLIP_WAIT, frame: 0, frozen: (CLIP_WAIT, 0) }
    }

    /// The limbs her draw hides (`render_skeleton_hidden`, 0-based): `DemoSa_OverrideLimbDraw` draws limb 15 (1-based, her right hand)
    /// as `gSariaRightHandAndOcarinaDL` while `isHoldingOcarina` (cues 13 and 14), else as her bare hand. The skeleton carries both
    /// (`--limb-alt 15:0x7B80`: the hand with the ocarina is appended limb [`HAND_WITH_OCARINA`]).
    pub fn hidden_limbs(&self) -> u32 {
        if matches!(self.action, Saria::ClutchOcarina | Saria::GiveOcarina) { 1 << RIGHT_HAND } else { 1 << HAND_WITH_OCARINA }
    }

    /// Her face states for `vram::Face::show` (records: right eye, left eye): `DemoSa_CsBridge_ClutchOcarina` sets
    /// `SARIA_EYE_CLOSED` and the hand-over keeps it (state 1, `--face-swaps 8:0x3848/9:0x3848`); otherwise her sad eyes (state 0).
    pub fn face(&self) -> [u8; 3] {
        let closed = u8::from(matches!(self.action, Saria::ClutchOcarina | Saria::GiveOcarina));
        [closed, closed, 0]
    }

    /// Her alpha (`this->alpha`): 0 hidden, rising over the fade, 255 after.
    pub fn alpha(&self) -> u8 {
        match self.action {
            Saria::Hidden => 0,
            Saria::FadeIn => (u32::from(self.fade) * 255 / u32::from(FADE_UPDATES)) as u8,
            _ => 255,
        }
    }

    fn change(&mut self, clip: u8) {
        if clip == CLIP_GIVE { self.frozen = (self.clip, self.frame); }
        self.clip = clip;
        self.frame = 0;
    }

    /// DemoSa_CsBridge_GiveOcarina uses -8.0f. Keep the outgoing pose on
    /// the cue update and blend it into advancing frames 1 through 7. The
    /// old table is resampled from its indices to avoid persistent storage.
    #[inline(always)]
    pub fn joints<'a>(&self, model: &'a crate::skeleton::Skm<'_>, scratch: &'a mut [i16; BRIDGE_JOINTS]) -> Option<&'a [i16]> {
        let sample = |clip: u8, frame: u8| model.frame(usize::from(clip), usize::from(frame));
        let current = sample(self.clip, self.frame)?;
        if self.clip != CLIP_GIVE || self.frame >= GIVE_UPDATES { return Some(current); }
        let old = sample(self.frozen.0, self.frozen.1)?;
        let weight = i32::from(GIVE_UPDATES - self.frame) * (4096 / i32::from(GIVE_UPDATES));
        let out = scratch.get_mut(..current.len())?;
        for ((dst, &joint), &frozen) in out.iter_mut().zip(current).zip(old) {
            *dst = crate::skeleton::morph_joint(joint, frozen, weight);
        }
        Some(out)
    }

    /// SkelAnime_Once reports completion on the update that starts on the final frame.
    /// SkelAnime_LoopFull includes that frame before wrapping to zero.
    fn advance(&mut self, frames: u32) -> bool {
        if u32::from(self.frame) < frames.saturating_sub(1) {
            self.frame += 1;
        } else if self.clip != CLIP_GIVE {
            self.frame = 0;
        } else {
            return true;
        }
        false
    }

    /// `DemoSa_CsBridge_CheckNextAction` with cue `cue` of channel 1 (`(id, start point, yaw)`, `None` while the channel holds
    /// none).
    fn check_next(&mut self, cue: Option<(u16, [i32; 3], i16)>) {
        let Some((id, from, yaw)) = cue else { return };
        if id == self.cue {
            return;
        }
        match id {
            4 => self.action = Saria::Hidden,
            12 if self.cue == 4 => {
                // DemoSa_SetStartPosRotFromCue.
                (self.pos, self.yaw, self.fade, self.action) = (from, yaw, 0, Saria::FadeIn);
            }
            12 => {
                self.change(CLIP_WAIT);
                self.action = Saria::LookingSad;
            }
            13 => {
                self.change(CLIP_HOLD);
                self.action = Saria::ClutchOcarina;
            }
            14 => {
                self.change(CLIP_GIVE);
                self.action = Saria::GiveOcarina;
            }
            _ => {}
        }
        self.cue = id;
    }

    /// One update (`DemoSa_Update` through the bridge actions). `frames(clip)`: the clip's frame count.
    pub fn update(&mut self, cue: Option<(u16, [i32; 3], i16)>, frames: impl Fn(u8) -> u32) {
        match self.action {
            Saria::Hidden => self.check_next(cue),
            Saria::FadeIn => {
                self.advance(frames(self.clip));
                self.fade = (self.fade + 1).min(FADE_UPDATES);
                if self.fade >= FADE_UPDATES {
                    self.action = Saria::LookingSad;
                }
            }
            Saria::LookingSad | Saria::ClutchOcarina => {
                self.advance(frames(self.clip));
                self.check_next(cue);
            }
            Saria::GiveOcarina => {
                if self.advance(frames(self.clip)) {
                    self.change(CLIP_HOLD_OUT);
                }
                self.check_next(cue);
            }
        }
    }
}

/// The script beat the farewell's commands are marked under (`cutscene::OOT_CS_EVENT`).
pub const CS_BEAT: u32 = 6;

/// The farewell playing: the script player and Saria.
pub struct Farewell {
    pub play: crate::cutscene::Play<'static>,
    pub saria: Bridge,
    /// The next frame whose music and rumble commands are still to act (`cutscene::events`).
    pub acted: u32,
    /// Set once the script has asked for Hyrule Field: the scene loads so far, so the load that follows ends the farewell.
    pub leaving: Option<u32>,
    /// Saria's fairy (`EnElf` `FAIRY_KOKIRI`, spawned at her by `DemoSa_InitBridge`): hover case 0 round a point 52 over her
    /// (`func_80A0353C`), the same steering as Navi's case 0, and its update count (the glow's pulse and halo).
    pub fairy: crate::navi_cs::NaviCs,
    pub fairy_timer: u32,
    /// Its halo colour (`outerColor`): `EnElf_Init` draws its `colorConfig` at random (`Rand_ZeroFloat(11.99) + 1`, one of the
    /// twelve `sColorFlags`), then each channel (`EnElf_GetColorValue`: none, `200 + Rand_ZeroFloat(55)` or `Rand_ZeroFloat(255)`).
    pub fairy_outer: [u8; 3],
}

impl Farewell {
    /// The farewell from its first frame; `saria` is Demo_Sa's spawn (position, yaw): she stands there hidden until her cue 12.
    /// `random` seeds her fairy's colour draws.
    pub fn new(play: crate::cutscene::Play<'static>, saria: ([i32; 3], i16), mut random: u32) -> Self {
        let mut bridge = Bridge::new();
        (bridge.pos, bridge.yaw) = saria;
        let mut next = |range: u32| {
            random = psx_fx::NrLcg::step(random);
            (random >> 16) % range
        };
        let flags = crate::villager::COLOR_FLAGS[next(12) as usize];
        let fairy_outer = flags.map(|f| match f { 1 => 200 + next(56) as u8, 2 => next(256) as u8, _ => 0 });
        Self { play, saria: bridge, acted: 0, leaving: None, fairy: crate::navi_cs::NaviCs::new(saria.0), fairy_timer: 0,
            fairy_outer }
    }

    /// Saria's fairy, one update: toward 52 units over her (`1500 * scale.y + 40` at scale 0.008) with hover case 0.
    #[inline(always)]
    pub fn fairy_tick(&mut self) {
        let p = self.saria.pos;
        self.fairy.follow(Some(([p[0], p[1] + 52, p[2]], 0)));
        self.fairy_timer = self.fairy_timer.wrapping_add(1);
    }

    /// The script player (a function, not a closure, for the frame loop's `Option` chains).
    #[inline(always)]
    pub fn play(&self) -> &crate::cutscene::Play<'static> {
        &self.play
    }

    #[inline(always)]
    pub fn play_mut(&mut self) -> &mut crate::cutscene::Play<'static> {
        &mut self.play
    }
}

/// `ACTOR_DEMO_SA`.
const DEMO_SA: u16 = 0x00C9;

/// Demo_Sa's spawn in room 5's layer 4 actors (`DemoSa_InitBridge`, params 5): position and yaw.
pub fn saria_spawn(actors: &crate::actors::Oact<'_>) -> Option<([i32; 3], i16)> {
    let e = actors.entries().iter().find(|e| e.id == DEMO_SA)?;
    Some(([e.pos_x.into(), e.pos_y.into(), e.pos_z.into()], e.rot_y))
}

/// Link's clips in [`PART_LINK`], in `build_farewell_link_bank`'s order (tools/oot-extract skm.rs).
const BIKKURI: usize = 0;
const OKARINA_START: usize = 1;
const OKARINA_SWING: usize = 2;
const OM_GET_MAE: usize = 3;
const OM_GET: usize = 4;
const NW_MODORU: usize = 5;
const KOUTAI: usize = 6;
const KOUTAI_WAIT: usize = 7;
/// The body bank's clips the cues share: `gPlayerAnim_link_demo_furimuki` (baked every fourth of its 80 frames) and `sude_nwait`.
const FURIMUKI: usize = crate::player::ANIM_FURIMUKI as usize;
const NWAIT: usize = crate::player::ANIM_NWAIT as usize;

/// From cue 17 on (300 to 370), Link's right hand is `gLinkChildRightHandHoldingFairyOcarinaNearDL`: its init (`func_80851D2C`) sets
/// the ocarina's models (`Player_SetModels`, `PLAYER_MODELTYPE_RH_OCARINA`) and nothing later in the script sets them back (cue 66
/// keeps that hand as `PLAYER_MODELTYPE_RH_FF`).
pub fn ocarina_in_hand(play: &crate::cutscene::Play) -> bool {
    play.frame > OCARINA_FROM
}
const OCARINA_FROM: u32 = 300;

/// A clip played once at `rate` (clip frames per cutscene frame, Q12) and then `then`, looped at one frame a cutscene frame
/// (`func_80851248` and `func_80851294`: when `LinkAnimation_Update` finishes the first, the second at `PLAYER_ANIM_ADJUSTED_SPEED`).
/// `(own bank, clip, time Q12)`; `then` time is in its own frames divided by `div` (the body bank's nwait is baked every fifth).
/// The update that reaches the last frame shows it (clamped there), and the next one starts `then` at 0: the retail RAM has
/// okarina_start on 11 at cutscene frame 312 and the swing on 3 at 316, om_get_mae on 48 at 403 and om_get on 1 at 406.
fn once_then(since: u32, clip: (usize, u32), rate: u32, then: (bool, usize, u32, u32)) -> (bool, usize, u32) {
    let end = (clip.1 - 1) << 12;
    // The first update whose previous time had reached the end.
    let first = (end + rate - 1) / rate + 1;
    if since < first {
        return (true, clip.0, (since * rate).min(end));
    }
    let after = since - first;
    (then.0, then.1, ((after % then.2) << 12) / then.3)
}

/// Link's pose under the farewell's player cues (`sCueToCsActionMap`, the init `D_80854B18` and update `D_80854E50` rows of
/// z_player.c): `(own bank, clip, time Q12)`, the own bank being [`PART_LINK`], else the body bank. Counted from the frame after
/// the cue starts, one clip frame a cutscene frame at `PLAYER_ANIM_ADJUSTED_SPEED` (2/3 at 1.5 a 20 Hz update) and 1.5 at speed 1,
/// as the ending's and the opening's cues. Cue 3 `PLAYER_CSACTION_5` (bikkuri, once, held); 5 `_8` (nwait looped, `func_808515A4`);
/// 6 `_9` (furimuki at speed 1, held); 17 `_26` (okarina_start, then okarina_swing); 66 `_72` (om_get_mae at speed 1, then om_get);
/// 67 `_73` (nw_modoru at speed 1, then sude_nwait); 40 `_48` (clink_demo_koutai, then koutai_wait). The walking cues 1 and 2 are
/// play's walk (`None`).
pub fn link_pose(play: &crate::cutscene::Play) -> Option<(bool, usize, u32)> {
    let c = play.script.camera.player_command(play.frame)?;
    let since = play.frame.saturating_sub(u32::from(c.start) + 1);
    const ONE: u32 = 4096;
    const SPEED_1: u32 = 6144;
    let nwait = (false, NWAIT, 45, 5);
    Some(match c.id {
        3 => (true, BIKKURI, since.min(19) * ONE),
        5 => (false, NWAIT, ((since % 45) * ONE) / 5),
        6 => (false, FURIMUKI, (since * SPEED_1 / 4).min(19 * ONE)),
        17 => once_then(since, (OKARINA_START, 12), ONE, (true, OKARINA_SWING, 68, 1)),
        66 => once_then(since, (OM_GET_MAE, 50), SPEED_1, (true, OM_GET, 30, 1)),
        67 => once_then(since, (NW_MODORU, 20), SPEED_1, nwait),
        40 => once_then(since, (KOUTAI, 35), ONE, (true, KOUTAI_WAIT, 20, 1)),
        _ => return None,
    })
}

/// The clips of the own bank cue 66, 67 and 40 start with `Player_AnimReplace*` (`ANIM_FLAG_DISABLE_CHILD_ROOT_ADJUSTMENT |
/// ANIM_FLAG_ENABLE_MOVEMENT | ANIM_FLAG_ADJUST_STARTING_POS`): `Player_OverrideLimbDrawGameplayCommon` leaves their root translation
/// unscaled (child Link's 0.64 is for the others), and the movement holds the root's x and z where the clip starts (the actor takes
/// the rest, a unit or two here). True for such a pose of [`link_pose`].
pub fn native_root(own: bool, clip: usize) -> bool {
    own && clip >= OM_GET_MAE
}

/// The scene layer 4 spawn the farewell starts Link at (`ENTR_LOST_WOODS_0`'s spawn 0 in layer 4's own list, room 5): position,
/// yaw and params, from a 14-byte spawn record.
pub fn spawn(record: &[u8]) -> Option<([i32; 3], i16, u16)> {
    let r = record.get(..14)?;
    let s = |o: usize| i16::from_le_bytes([r[o], r[o + 1]]);
    Some(([s(0).into(), s(2).into(), s(4).into()], s(8), u16::from_le_bytes([r[12], r[13]])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cutscene::{Commands, Sequence};

    // object_sa clips in saria_bridge.skm, in CLIP_* order.
    fn bridge_frames(clip: u8) -> u32 {
        [24, 24, 19, 24][usize::from(clip)]
    }

    #[test]
    fn saria_blends_from_the_last_clutch_pose_for_eight_updates() {
        let root = std::env::var("OOT_MIDO_DATA").expect("cooked data");
        let raw = std::fs::read(format!("{root}/actors/saria_bridge.skm")).unwrap();
        let words: Vec<u32> = raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        // SAFETY: read-only view of the aligned words while the bank is live.
        let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) };
        let model = crate::skeleton::Skm::new(bytes).unwrap();
        let clutch = Some((13, [0; 3], 0));
        let give = Some((14, [0; 3], 0));
        // A textbox can delay the handoff to any phase of the clutch loop.
        for phase in 0..24 {
            let mut saria = Bridge::new();
            saria.update(clutch, bridge_frames);
            for _ in 0..phase { saria.update(clutch, bridge_frames); }
            // DemoSa_Action_BridgeClutchOcarina advances before it checks cue 14.
            let old = model.frame(usize::from(CLIP_HOLD), (phase + 1) % 24).unwrap().to_vec();
            for frame in 0..=8 {
                saria.update(give, bridge_frames);
                let current = model.frame(usize::from(CLIP_GIVE), frame).unwrap().to_vec();
                let mut scratch = [0; BRIDGE_JOINTS];
                let actual = saria.joints(&model, &mut scratch).unwrap();
                assert_eq!(actual.len(), BRIDGE_JOINTS);
                for i in 0..BRIDGE_JOINTS {
                    let delta = old[i].wrapping_sub(current[i]);
                    let weight = (8 - frame) as f32 / 8.0;
                    let expected = current[i].wrapping_add((f32::from(delta) * weight) as i16);
                    assert_eq!(actual[i], expected, "clutch {phase} give {frame} joint {i}");
                }
            }
        }
    }

    #[test]
    fn saria_displays_every_give_and_hold_out_frame() {
        let mut saria = Bridge::new();
        let cue = Some((14, [0; 3], 0));
        saria.update(cue, bridge_frames);
        for (clip, count) in [(CLIP_GIVE, 19u32), (CLIP_HOLD_OUT, 24)] {
            for frame in 0..count {
                assert_eq!((saria.clip, u32::from(saria.frame)), (clip, frame));
                saria.update(cue, bridge_frames);
            }
        }
        assert_eq!((saria.clip, u32::from(saria.frame)), (CLIP_HOLD_OUT, 0));
    }

    #[test]
    fn farewell_trigger_and_script() {
        assert_eq!(trigger(BRIDGE_ENTRANCE, false), (CUTSCENE_ENTRANCE, true));
        assert_eq!(trigger(BRIDGE_ENTRANCE, true), (BRIDGE_ENTRANCE, false));
        assert_eq!(trigger(0x011E, false), (0x011E, false));
        let root = std::env::var("OOT_MIDO_DATA").expect("cooked data");
        let bytes = std::fs::read(format!("{root}/scenes/spot10_cs4.ocs")).unwrap();
        let c = Commands::new(&bytes).expect("the farewell's script parses");
        // Saria's lines in order, the ocarina's text (0x004A) among them, and the choice 0x1094 that goes on either way.
        let lines: Vec<u16> = (0..8).filter_map(|n| c.text_entry(n)).map(|t| t.id).collect();
        assert_eq!(lines, [0x1011, 0x1094, 0x1012, 0x1013, 0x004A, 0x1014]);
        assert_eq!(c.sequence(420), Some(Sequence::Start(NA_BGM_OCA_FAIRY_GET)));
        assert_eq!(c.destination(), Some((DEST_HYRULE_FIELD, 1130)));
        assert_eq!((next(&c, 1129), next(&c, 1130)), (None, Some(EXIT_ENTRANCE)));
        // The black fill before the destination (CS_TRANS_BLACK_FILL_IN, 1070 to 1110).
        assert_eq!(c.fill(1110 << 12).map(|f| f.1), Some(255));
        // Saria's cues on channel 1 over the script, as the actions they give her.
        let otcm = std::fs::read(format!("{root}/scenes/spot10_cs4.otcm")).unwrap();
        let cam = crate::titlecam::TitleCam::new(&otcm).expect("the farewell's camera and cues parse");
        let (mut saria, mut seen) = (Bridge::new(), Vec::new());
        for frame in 0..1130 {
            let cue = cam.actor_command(1, frame).map(|c| (c.id, c.from, c.yaw));
            saria.update(cue, bridge_frames);
            if seen.last() != Some(&saria.action) { seen.push(saria.action); }
        }
        assert_eq!(seen, [Saria::Hidden, Saria::FadeIn, Saria::LookingSad, Saria::ClutchOcarina, Saria::GiveOcarina, Saria::LookingSad]);
        // Once given, the ocarina is held out on a loop; she stands where her first cue 12 put her.
        assert_ne!(saria.pos, [0; 3]);
        let spawns = std::fs::read(format!("{root}/scenes/spot10_cs4.spawns")).unwrap();
        assert_eq!(spawn(&spawns), Some(([-1235, -220, 1602], 0, 0x0FFF)));
    }
}
