//! The Kokiri villagers' (En_Ko, z_en_ko.c) per-tick rules the actor runtime applies: when a villager shows
//! (`func_80A98DB4`), which way it looks (`EnKo_ChildStart` and its `Npc_TrackPoint` calls), its blink
//! (`EnKo_Blink`), and the head and torso overrides its draw applies (`EnKo_OverrideLimbDraw`).
//!
//! In Kokiri Forest a villager fades out when Link is farther than its `appearDist` (180 units across the
//! ground, 240 for type 5) and fades back in when he comes near; it is drawn only while it shows, and its
//! animation stands still while it is hidden (`EnKo_Update`). Elsewhere (the shop) it always shows.
use crate::npc_track::{self, Blink, Limits, Tracking};
use crate::skeleton::{LimbOverride, Skm, MAX_LIMBS};

/// Animations baked into `kokiri_boy.skm` / `kokiri_girl.skm`, in the
/// extractor's order (Makefile): the `object_os_anime` clips.
pub const KO_ANIM_IDLE: u8 = 0; // gKokiriIdleAnim
pub const KO_ANIM_LIFTING_ROCK: u8 = 1; // gKokiriLiftingRockAnim
pub const KO_ANIM_STAND_UP: u8 = 2; // gKokiriStandUpAnim
pub const KO_ANIM_PUNCHING: u8 = 3; // gKokiriPunchingAnim
pub const KO_ANIM_BLOCKING: u8 = 4; // gKokiriBlockingAnim
pub const KO_ANIM_CUTTING_GRASS: u8 = 5; // gKokiriCuttingGrassAnim
pub const KO_ANIM_STANDING: u8 = 6; // gKokiriStandingAnim
pub const KO_ANIM_SITTING_ARMS_UP: u8 = 7; // gKokiriSittingArmsUpAnim
pub const KO_ANIM_SITTING: u8 = 8; // gKokiriSittingAnim
/// The boy's cook only: type 0 wipes his forehead while talking (`func_80A97D68`).
pub const KO_ANIM_WIPING_FOREHEAD: u8 = 9; // gKokiriWipingForeheadAnim
/// The poses `sOsAnimeLookup` picks once Link has the Kokiri Emerald (`ENKO_FQS_CHILD_STONE`), after the clips above. The boy's cook:
pub const KO_ANIM_RECLINING_STANDING: u8 = 10; // gKokiriRecliningStandingAnim (type 0)
pub const KO_ANIM_STANDING_APPREHENSIVE: u8 = 11; // gKokiriStandingApprehensiveAnim (types 3 and 7)
pub const KO_ANIM_SITTING_CROSSED_ARMS_LEGS: u8 = 12; // gKokiriSittingCrossedArmsLegsAnim (type 8)
/// The girl's cook:
pub const KO_ANIM_STANDING_HAND_ON_CHEST: u8 = 9; // gKokiriStandingHandOnChestAnim (type 1)
pub const KO_ANIM_STANDING_RIGHT_ARM_UP: u8 = 10; // gKokiriStandingRightArmUpAnim (type 6)

/// `ENKO_TYPE_CHILD_FADO`.
pub const TYPE_FADO: u8 = 12;
/// `lookDist`: `sInteractInfo` 30 plus the 20-unit collider radius (`func_80A98CD8`).
pub const LOOK_DIST: i32 = 50;
/// A villager is drawn from this alpha up. The N64 blends it in over about seven ticks; the PS1 draws the
/// skeleton opaque, from the half-way point of the fade.
pub const DRAW_ALPHA: u8 = 128;
/// Below this alpha the villager cannot be targeted or talked to (`ACTOR_FLAG_ATTENTION_ENABLED`).
pub const ATTENTION_ALPHA: u8 = 10;
/// The cooked limb index of the head (`limbIndex` 15) and of the torso (`limbIndex` 8).
pub const HEAD_LIMB: usize = 14;
pub const TORSO_LIMB: usize = 7;

/// `sInteractInfo[type].appearDist`.
pub fn appear_dist(ty: u8) -> i32 {
    if ty == 5 { 240 } else { 180 }
}

/// `Math_SmoothStepToF(&modelAlpha, show ? 255 : 0, 0.3, 40, 1)`, in whole alpha steps.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn fade(alpha: u8, show: bool) -> u8 {
    fade_step(alpha, show)
}

/// [`fade`]'s step, inlined where another image needs it (the flight's draw in the Prologue image).
#[inline(always)]
pub fn fade_step(alpha: u8, show: bool) -> u8 {
    let target = if show { 255 } else { 0 };
    let difference = target - i32::from(alpha);
    if difference == 0 {
        return alpha;
    }
    let step = difference * 3 / 10;
    let next = if step != 0 { i32::from(alpha) + step.clamp(-40, 40) } else { i32::from(alpha) + difference.signum() };
    // A minimum step past the target lands on it.
    (if (target - next).signum() == -difference.signum() { target } else { next }) as u8
}

/// A placement's alpha when it spawns: 0 for En_Ko (`EnKo_Init`), 255 for Saria (`EnSa_Init`).
pub fn initial_alpha(id: u16) -> u8 {
    if id == 0x0146 { 255 } else { 0 } // En_Sa (actors::EN_SA)
}

/// `Actor_UpdateAlphaByDistance`'s `Math_SmoothStepToS(&alpha, show ? 255 : 0, 6, 20, 1)` (Saria, radius 400).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn fade_by_distance(alpha: u8, show: bool) -> u8 {
    let target = if show { 255 } else { 0 };
    let difference = target - i32::from(alpha);
    let step = difference / 6;
    if step > 1 || step < -1 {
        return (i32::from(alpha) + step.clamp(-20, 20)) as u8;
    }
    if difference > 0 { (i32::from(alpha) + 1).min(255) as u8 } else if difference < 0 { (i32::from(alpha) - 1).max(0) as u8 } else { alpha }
}

/// NPC tracking mode. Only Saria's idle glance uses head-only tracking.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    None,
    HeadAndTorso,
    FullBody,
    Head,
}

/// EnKo_IsWithinTalkAngle narrows the absolute difference to s16 before
/// comparing. Exactly half a turn wraps to -32768, as on the N64.
#[inline(always)]
fn in_talk_angle(toward_player: i16, facing: i16) -> bool {
    toward_player.wrapping_sub(facing).wrapping_abs() < 0x3ffc
}

/// func_80A9877C suppresses offers while idle when EnKo_ChildStart or
/// EnKo_ChildStone returns zero. Several tracking callbacks always return one.
/// Saria uses EnSa_UpdateTalking without an angle check in Kokiri Forest.
#[inline(always)]
pub fn allows_talk_angle(ty: u8, stone: bool, toward_player: i16, facing: i16) -> bool {
    let directional = match ty {
        0 => !stone,
        3 => stone,
        2 | 4 | 5 | 7 | 8 | 9 | 11 => true,
        _ => false,
    };
    !directional || in_talk_angle(toward_player, facing)
}

/// The prior actor pass's focusActor and draw. The next Player update will
/// consume these offers before the new NPC pass, so hover is not a lock.
pub struct TalkView<'a> {
    pub lock: &'a Option<crate::dyna_owners::ActorOwner>,
    pub rotation: &'a [[i16; 3]; 3],
    pub translation: &'a [i32; 3],
    pub plane: u16,
}

/// One forest entry point for the Player's talk-distance arbitration. Each
/// actor still applies its own eligibility checks before submitting an offer.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
pub fn publish_talk(link: &mut crate::player::Player, offer: crate::player::TalkOffer, locked_on: bool) {
    link.offer_talk_exchange(offer, locked_on);
}

/// Actor_OfferTalkExchange uses an inclusive cylinder. Check both axes
/// before squaring to keep remote candidates out of the i32 product.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
#[inline(never)]
pub fn talk_range_q8([dx,dy,dz]: [i32; 3], radius:i32) -> bool {
    let r = radius << 8;
    dy.abs() <= r && dx.abs() <= r && dz.abs() <= r && dx*dx + dz*dz <= r*r
}

/// EnAObj_WaitTalk adds the default CollisionCheck_InitInfo radius (10)
/// to 50. EnKanban_Init instead lowers the whole sign by 15 for a child.
#[inline(always)]
pub fn sign_range_q8(mut delta:[i32;3], arrow:bool) -> bool {
    if !arrow { delta[1] += 15 << 8; }
    talk_range_q8(delta, if arrow { 60 } else { 68 })
}

/// Only a lock can bypass the radius. Scale distant locks down before atan2.
#[inline(always)]
pub fn talk_yaw_q8(dx:i32, dz:i32, locked:bool) -> i16 {
    let shift = if locked { 8 } else { 0 };
    crate::fixed::yaw_of(dx >> shift, dz >> shift)
}

impl TalkView<'_> {
    /// Npc_UpdateTalking uses Actor_GetScreenPos on the cached head focus.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn on_screen(&self, focus_q8: [i32; 3]) -> bool {
        let [x, y] = crate::nf::actor_screen_q8(focus_q8, self.rotation, self.translation, self.plane);
        (0..=320).contains(&x) && (0..=240).contains(&y)
    }

    #[inline(always)]
    pub fn offer_q8(&self, link: &mut crate::player::Player, save: &crate::save::SaveContext,
        owner: crate::dyna_owners::ActorOwner, ty: u8, facing: i16, delta: [i32; 3], head: [i32; 3]) {
        let [dx, _, dz] = delta;
        // Actor_OfferTalkExchange bypasses the distance limits only for the
        // same live profile, slot and generation. The other tests still apply.
        let locked_on = *self.lock == Some(owner);
        if (locked_on || talk_range_q8(delta, 50)) && allows_talk_angle(
            ty, save.inventory.quest_items & (1 << 18) != 0, talk_yaw_q8(dx, dz, locked_on), facing,
        ) && self.on_screen(head) {
            publish_talk(link, crate::player::TalkOffer {
                actor: u16::from(owner.slot),
                text_id: crate::ko_text::text_id(ty, save),
                xz_dist: crate::fixed::hypot(dx >> 8, dz >> 8),
                npc: true,
                auto: false,
            }, locked_on);
        }
    }
}

/// `EnKo_ChildStart` (a fresh save, `ENKO_FQS_CHILD_START`): the tracking mode and preset of each type.
/// `in_angle` is `EnKo_IsWithinTalkAngle` (Link within 0x3FFC of the villager's facing), `xz` Link's distance
/// across the ground, `talking` whether Link is talking to this villager.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn child_start(ty: u8, in_angle: bool, xz: i32, talking: bool) -> (Mode, &'static Limits) {
    let angle = if in_angle { Mode::HeadAndTorso } else { Mode::None };
    match ty {
        // func_80A97D68: the head and torso only while talking.
        0 => (if talking { Mode::HeadAndTorso } else { Mode::None }, &npc_track::PRESET_2),
        // func_80A98034: while talking, inside the talk angle.
        2 => (if talking { angle } else { Mode::None }, &npc_track::PRESET_5),
        // func_80A97F70: the head and torso only while talking.
        4 => (if talking { Mode::HeadAndTorso } else { Mode::None }, &npc_track::PRESET_5),
        // func_80A97F20: the whole body, always.
        6 => (Mode::FullBody, &npc_track::PRESET_2),
        // func_80A97E18: inside the talk angle and lookDist; the whole body while talking.
        1 | 3 | 10 | TYPE_FADO => (
            if talking { Mode::FullBody } else if xz > LOOK_DIST { Mode::None } else { angle },
            &npc_track::PRESET_2,
        ),
        // func_80A97EB0 (types 5, 7, 8, 9, 11): inside the talk angle, at any distance.
        _ => (angle, &npc_track::PRESET_2),
    }
}

/// `EnKo_ChildStone` (`ENKO_FQS_CHILD_STONE`: Link has the Kokiri Emerald): types 0 and 1 turn their whole body to Link always
/// (`func_80A98124`, the same as `func_80A97F20`), type 3 looks inside the talk angle at any distance (`func_80A97EB0`); every other
/// type keeps its [`child_start`] rule.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn child_stone(ty: u8, in_angle: bool, xz: i32, talking: bool) -> (Mode, &'static Limits) {
    if ty <= 1 {
        (Mode::FullBody, &npc_track::PRESET_2)
    } else if ty == 3 {
        (if in_angle { Mode::HeadAndTorso } else { Mode::None }, &npc_track::PRESET_2)
    } else {
        child_start(ty, in_angle, xz, talking)
    }
}

/// Whether type `ty` turns its whole body to Link wherever he is, held look or not: type 6 always (`func_80A97F20`), types 0 and 1
/// with the Kokiri Emerald (`func_80A98124`).
#[inline(always)]
pub fn full_body_always(ty: u8, stone: bool) -> bool {
    ty == 6 || stone && ty <= 1
}

/// `EnKo_GetForestQuestState` for the child Link: `ENKO_FQS_CHILD_STONE` once he has the Kokiri Emerald, else `ENKO_FQS_CHILD_START`
/// (the Zelda's Letter column, EVENTCHKINF_40, is past the slice). The villagers' tick keeps it from the save each tick.
#[inline(always)]
pub fn stone() -> bool {
    life().stone
}

/// `func_80A97BC0`, the child columns: the height above the villager's origin it looks from (only type 3 differs with the Emerald).
pub fn y_offset(ty: u8, stone: bool) -> i32 {
    if stone && ty == 3 {
        return 10;
    }
    match ty {
        3 | 8 | 9 | 11 => -10,
        7 => 10,
        _ => 0,
    }
}

/// `sHead[sModelInfo[type].headId].eyeTextures`: the girls' (object_kw1) and Fado's heads blink, the boys'
/// (object_km1) has a single face.
pub fn blinks(ty: u8) -> bool {
    matches!(ty, 1 | 5 | 6 | 9 | 10 | TYPE_FADO)
}

/// The original scene ids of the Kokiri houses (`SCENE_KNOW_IT_ALL_BROS_HOUSE` .. `SCENE_SARIAS_HOUSE`).
pub const SCENE_KNOW_IT_ALL_BROS_HOUSE: u8 = 0x26;
pub const SCENE_TWINS_HOUSE: u8 = 0x27;
pub const SCENE_MIDOS_HOUSE: u8 = 0x28;
pub const SCENE_SARIAS_HOUSE: u8 = 0x29;
/// The Kokiri Shop (`SCENE_KOKIRI_SHOP`): `EnKo_CanSpawn` keeps only type 10 (the girl at the door) for the child Link; its type 5 is
/// the adult's (before the Forest Medallion).
pub const SCENE_KOKIRI_SHOP: u8 = 0x2D;
/// Link's House (`SCENE_LINKS_HOUSE`), whose En_Cow (`EnCow_Init`: killed unless the Link is adult and has the horse race's cow event) the child never sees.
pub const SCENE_LINKS_HOUSE: u8 = 0x34;
/// `En_Cow`, Link's House's cow (z_en_cow.c).
const EN_COW: u16 = 0x01C6;

/// Whether a placement of a Kokiri house's (or the Kokiri Shop's) actor list stays alive past its Init, for the child Link (the port has no adult).
/// En_Ko (`EnKo_CanSpawn`): the Know-It-All Brothers' house keeps types 7, 8 and 11, the twins' house type 9; Mido's and Saria's
/// houses keep none (their En_Ko are the adult-before-the-Medallion rows). A type 7 placement also needs `rot_z` 0 (func_80A99048
/// kills the child's type 7 whose `shape.rot.z` is not 0: the house's rows at (14,9,-36) and (85,0,-84), z 1 and 2, are the adult's).
/// En_Sa (`EnSa_GetType`): Saria stands in her house only
/// with the Fairy Ocarina and before EVENTCHKINF_40, else `SARIA_TYPE_NONE` kills her. Every other id is left to its own runtime
/// (e.g. the chests and Mido). Plain branches: inlined into the Villager
/// image's house construction, no jump table.
#[inline(always)]
pub fn house_spawns(scene: u8, id: u16, params: u16, rot_z: i16, fairy_ocarina: bool, event_40: bool) -> bool {
    if id == 0x0163 {
        // actors::EN_KO
        let ty = (params & 0xFF) as u8;
        if scene == SCENE_KNOW_IT_ALL_BROS_HOUSE {
            return (ty == 7 && rot_z == 0) || ty == 8 || ty == 11;
        }
        if scene == SCENE_TWINS_HOUSE {
            return ty == 9;
        }
        if scene == SCENE_KOKIRI_SHOP {
            return ty == 10;
        }
        return !(scene == SCENE_MIDOS_HOUSE || scene == SCENE_SARIAS_HOUSE);
    }
    if id == EN_COW && scene == SCENE_LINKS_HOUSE {
        return false;
    }
    if id == 0x0146 && scene == SCENE_SARIAS_HOUSE {
        // actors::EN_SA
        return fairy_ocarina && !event_40;
    }
    true
}

/// The text a house Kokiri's choice continues with (`EnKo_UpdateTalkState`, `TEXT_STATE_CHOICE`): the Know-It-All Brothers' 0x1035
/// (0x1036, 0x1037), 0x1038 (0x1039, 0x103A, 0x103B) and 0x103E (0x103F, 0x1040), by `choiceIndex`; `None` for any other text.
/// Plain branches (inlined where it is asked).
#[inline(always)]
pub fn house_choice_next(text_id: u16, choice: u8) -> Option<u16> {
    if text_id == 0x1035 {
        return Some(if choice == 0 { 0x1036 } else { 0x1037 });
    }
    if text_id == 0x1038 {
        return Some(if choice == 0 { 0x1039 } else if choice == 1 { 0x103A } else { 0x103B });
    }
    if text_id == 0x103E {
        return Some(if choice == 0 { 0x103F } else { 0x1040 });
    }
    None
}

/// `EnKo_OverrideLimbDraw`: the head turns about its pivot, the torso by `RotateX(-torsoRot.y)`, `RotateZ(torsoRot.x)`.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn limb_overrides(track: &Tracking) -> [LimbOverride; 2] {
    let (a, b) = torso_turn(track);
    [track.head_override(HEAD_LIMB, npc_track::turn_villager),
        LimbOverride { limb: TORSO_LIMB, rotation: npc_track::turn_villager(a, b), translation: [0; 3] }]
}

/// The torso's turn (`RotateX(-torsoRot.y)`, `RotateZ(torsoRot.x)`) as the two Euler triples `euler_pair` takes.
#[inline(always)]
pub fn torso_turn(track: &Tracking) -> ((i16, i16, i16), (i16, i16, i16)) {
    ((track.torso[1].wrapping_neg(), 0, 0), (0, 0, track.torso[0]))
}

/// `func_80A9877C` while a cutscene runs (`EnMd_Update` has the same branch): the head and torso turn toward the camera's eye
/// (`play->view.eye`) from 40 units above the villager's origin, `Npc_TrackPoint` preset 2 with `NPC_TRACKING_HEAD_AND_TORSO`
/// (the body keeps its yaw). En_Ko type 0 skips it. `pos` and `eye` in units. Inlined into the flight's draw (the Prologue image).
#[inline(always)]
pub fn cutscene_look(track: &mut Tracking, pos: [i32; 3], yaw: i16, eye: [i32; 3]) {
    let (target_yaw, pitch, _) = npc_track::angles_prologue(eye[0] - pos[0], pos[1] + 40 - eye[1], eye[2] - pos[2]);
    let mut yaw = yaw;
    npc_track::track_prologue(track, &mut yaw, target_yaw, pitch, &npc_track::PRESET_2, true, false);
}

/// The clips a talk switches between for the types that change clip while talking, `[idle, talking]` as `(clip, playing)`
/// (`Animation_ChangeByInfo` in `EnKo_ChildStart`): type 0 lifts its rock and wipes its forehead while talking
/// (`func_80A97D68`: `ENKO_ANIM_LIFTING_ROCK`, `ENKO_ANIM_WIPING_FOREHEAD`), types 2 and 4 punch or cut the grass and hold
/// the blocking pose while talking (`func_80A98034`, `func_80A97F70`: `ENKO_ANIM_PUNCHING`, `ENKO_ANIM_CUTTING_GRASS`,
/// `ENKO_ANIM_BLOCKING_STATIC`). `ENKO_ANIM_BLOCKING_STATIC` is `ANIMMODE_LOOP_PARTIAL` at play speed 0, which starts
/// `curFrame` at 0 and keeps it there (`SkelAnime_LoopPartial` wraps 0 - 1 + 1 back to 0): the blocking clip's frame 0,
/// held. Every one of these clips starts at frame 0 and blends in from the pose before it over 8 frames (morph -8).
/// Inlined (plain branches, no jump table) into each image that picks a clip.
#[inline(always)]
pub fn talk_clips(ty: u8, stone: bool) -> Option<[(u8, bool); 2]> {
    // With the Emerald type 0 keeps his reclining pose while talking (`func_80A98124` changes no clip).
    if ty == 0 && !stone {
        Some([(KO_ANIM_LIFTING_ROCK, true), (KO_ANIM_WIPING_FOREHEAD, true)])
    } else if ty == 2 {
        Some([(KO_ANIM_PUNCHING, true), (KO_ANIM_BLOCKING, false)])
    } else if ty == 4 {
        Some([(KO_ANIM_CUTTING_GRASS, true), (KO_ANIM_BLOCKING, false)])
    } else {
        None
    }
}

/// `morphRate` 1/8 at `R_UPDATE_RATE` 3: the morph weight falls by an eighth (Q12) a tick (`SkelAnime_AnimateFrame`).
pub const MORPH_STEP: u16 = 4096 / 8;

/// The look and the eyes of a villager that shows. Only villagers near Link hold one (see `NEAR`); a villager
/// without one looks straight ahead with its eyes open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Near {
    pub slot: u8,
    pub track: Tracking,
    pub blink: Blink,
    /// Whether the villager plays its talking clip ([`talk_clips`]), which clip, and its cursor (Q12 frames, wrapped by the sampler).
    pub talk: bool,
    pub talk_anim: u8,
    pub talk_frame_q12: u32,
    /// The weight (Q12) of the frozen pose the last clip change left (`morphTable`, `morphWeight`): the clip `from_anim`
    /// at `from_frame_q12`, blended over the new clip until it reaches 0.
    pub morph: u16,
    pub from_anim: u8,
    pub from_frame_q12: u32,
    /// The `gameplayFrames` of the last `Actor_UpdateFidgetTables` ([`fidgets`]); the tables keep it while they are not updated.
    pub fidget_frame: u32,
}

/// Whether type `ty` updates its fidget tables this tick (`EnKo_ChildStart`): every type but 0 (`func_80A97D68` never does; with the
/// Emerald `func_80A98124` does), and types 2 and 4 only while talking (`func_80A98034`, `func_80A97F70`).
pub fn fidgets(ty: u8, talking: bool, stone: bool) -> bool {
    if ty == 0 { stone } else if ty == 2 || ty == 4 { talking } else { true }
}

/// The joint table entries `EnKo_OverrideLimbDraw` sways (`limbIndex` 8, 9 and 12: the torso and the upper arms).
pub const FIDGET_LIMBS: [usize; 3] = [8, 9, 12];


/// How many villagers hold a [`Near`] at once. Their appear distances keep at most two of Kokiri Forest's
/// eight in sight at once (types 1 and Fado, 256 apart); all three Know-It-All Brothers can show at home.
pub const NEAR: usize = 3;
pub const FREE: Near = Near { slot: u8::MAX, track: Tracking::ZERO, blink: Blink::OPEN, talk: false, talk_anim: 0, talk_frame_q12: 0, morph: 0, from_anim: 0, from_frame_q12: 0, fidget_frame: 0 };

/// The entry of `slot`, claiming a free one when `claim` (a villager that shows); `None` when there is none.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn near_entry(table: &mut [Near; NEAR], slot: u8, claim: bool) -> Option<&mut Near> {
    let index = match table.iter().position(|entry| entry.slot == slot) {
        Some(index) => index,
        None if claim => {
            let index = table.iter().position(|entry| entry.slot == u8::MAX)?;
            table[index] = Near { slot, ..FREE };
            index
        }
        None => return None,
    };
    Some(&mut table[index])
}

/// One villager's look for this tick (`func_80A9877C` outside cutscenes): toward Link's position, from
/// `y_offset` above the villager's origin. `rot_y` is the body's live yaw. `player` and `pos` are in units.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn track(ty: u8, stone: bool, pos: [i32; 3], rot_y: &mut i16, track: &mut Tracking, player: [i32; 3], xz: i32, talking: bool) {
    let (dx, dz) = (player[0] - pos[0], player[2] - pos[2]);
    let target_yaw = crate::fixed::yaw_of(dx, dz);
    let in_angle = in_talk_angle(target_yaw, *rot_y);
    let (mode, limits) = if stone { child_stone(ty, in_angle, xz, talking) } else { child_start(ty, in_angle, xz, talking) };
    let pitch = crate::fixed::atan2s(xz, pos[1] + y_offset(ty, stone) - player[1]) as i32;
    track.track(rot_y, target_yaw, pitch, limits, mode != Mode::None, mode == Mode::FullBody);
}

/// `SkelAnime_InterpFrameTable` at the Q12 `frame_q12` of `anim` into `out` (root translation, then every limb's
/// rotation along the shorter arc), as `Pose::compute_q12` samples it. Returns the joint count, 0 when absent.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn sample(skm: &Skm, anim: usize, frame_q12: u32, out: &mut [i16; 3 + MAX_LIMBS * 3]) -> usize {
    crate::skeleton::interp_frame_table(skm, anim, frame_q12, out)
}

/// The fairy every Kokiri keeps (`EnKo_Init`, and `EnSa_Init` for Saria: `Actor_SpawnAsChild` of an `En_Elf` of type `FAIRY_KOKIRI`,
/// z_en_elf.c), which flies round above its parent for as long as the parent lives, shown or not (`ACTOR_FLAG_UPDATE_CULLING_DISABLED`).
/// Positions and velocities are Q4 world units.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fairy {
    /// The parent's actor slot; `u8::MAX` is a free entry.
    pub slot: u8,
    /// `this->timer`, a tick each update from the spawn. The turn round the parent (`unk_2AC`, 0x200 a tick) and the bob (`unk_2AA`,
    /// 0x400 a tick) start at 0 with it and wrap with it at 256 ticks, so both are kept as the timer; so does the halo's pulse.
    pub timer: u8,
    pub pos: [i16; 3],
    pub vel: [i16; 3],
    /// `outerColor` (the halo); the core (`innerColor`) is white.
    pub outer: [u8; 3],
}

/// Room 0 has eight En_Ko, Saria and Mido. Mido lives outside the En_Ko
/// list, so the final slot follows his moving controller instead of a row.
pub const VILLAGER_FAIRIES: usize = 9;
pub const FAIRIES: usize = VILLAGER_FAIRIES + 1;
pub const NO_FAIRY: Fairy = Fairy { slot: u8::MAX, timer: 0, pos: [0; 3], vel: [0; 3], outer: [0; 3] };

/// `sColorFlags[1..=12]` (r, g, b): 0 none, 1 `200 + Rand_ZeroFloat(55)`, 2 `Rand_ZeroFloat(255)` (`EnElf_GetColorValue`).
pub(crate) const COLOR_FLAGS: [[u8; 3]; 12] =
    [[1, 0, 0], [1, 2, 0], [1, 0, 2], [0, 1, 0], [2, 1, 0], [0, 1, 2], [0, 0, 1], [2, 0, 1], [0, 2, 1], [1, 1, 0], [1, 0, 1], [0, 1, 1]];

/// `EnElf_Init` for `FAIRY_KOKIRI`: spawned at its parent's position, standing still, with an outer colour from a random
/// `colorConfig` (`Rand_ZeroFloat(11.99) + 1`, 1 to 12). `random` is the caller's LCG state.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn spawn_fairy(slot: u8, parent: [i32; 3], random: &mut u32) -> Fairy { fairy_init(slot, parent, random) }

/// [`spawn_fairy`]'s body, for an image of its own (the shopkeeper's fairy, `shopkeeper_actor.rs`).
#[inline(always)]
pub fn fairy_init(slot: u8, parent: [i32; 3], random: &mut u32) -> Fairy {
    let mut next = |range: u32| {
        *random = psx_fx::NrLcg::step(*random);
        (*random >> 16) % range
    };
    let flags = COLOR_FLAGS[next(12) as usize];
    let mut outer = [0u8; 3];
    for k in 0..3 {
        outer[k] = match flags[k] { 1 => 200 + next(56) as u8, 2 => next(256) as u8, _ => 0 };
    }
    Fairy { slot, outer, pos: parent.map(|v| (v << 4) as i16), ..NO_FAIRY }
}

/// One tick of a Kokiri's fairy (`func_80A0353C`): the hover offset turns round (`func_80A02A20` with `func_80A01C38(0)`: radius
/// 20, bob 5, 0x200 and 0x400 a tick), and the fairy steers toward its parent's position 52 units up (`1500 * scale.y + 40` at
/// scale 0.008) plus that offset (`func_80A02C98` at rate 0.2: each axis's wanted speed is a fifth of the gap, at most 20; x and z
/// step 1.5 toward it a tick, y 32), then moves by its velocity times 1.5 (`Actor_UpdatePos`).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn fairy_tick(fairy: &mut Fairy, parent: [i32; 3]) { fairy_follow(fairy, parent) }

/// [`fairy_tick`]'s body, as [`fairy_init`].
#[inline(always)]
pub fn fairy_follow(fairy: &mut Fairy, parent: [i32; 3]) {
    use crate::fixed;
    let (orbit, bob) = ((fairy.timer as u16).wrapping_mul(0x200) as i16, (fairy.timer as u16).wrapping_mul(0x400) as i16);
    let offset = [fixed::sin(orbit) * 20 >> 8, (fixed::sin(bob) * 5 >> 8) + (52 << 4), fixed::cos(orbit) * 20 >> 8];
    for k in 0..3 {
        let wanted = fixed::clamp(((parent[k] << 4) + offset[k] - i32::from(fairy.pos[k])) / 5, -20 << 4, 20 << 4);
        let mut vel = i32::from(fairy.vel[k]);
        fixed::step_to(&mut vel, wanted, if k == 1 { 32 << 4 } else { 24 });
        fairy.vel[k] = vel as i16;
    }
    for k in 0..3 {
        fairy.pos[k] = (i32::from(fairy.pos[k]) + i32::from(fairy.vel[k]) * 3 / 2) as i16;
    }
    fairy.timer = fairy.timer.wrapping_add(1);
}

/// The fairy's glow (`EnElf_Draw`): its position in units, its size pulse (`EnElf_OverrideLimbDraw` limb 8: `1 + 0.1 *
/// sin(timer * 0x1000)`, Q12), the white core and the halo, which fades in and out with `envAlpha` (`timer * 50` folded to 0..255).
/// Inlined into the image that queues it.
#[inline(always)]
pub fn fairy_glow(fairy: &Fairy) -> ([i32; 3], i32, (u8, u8, u8), (u8, u8, u8)) {
    let pulse = crate::fixed::ONE + (crate::fixed::sin((fairy.timer as u16).wrapping_mul(0x1000) as i16) * 410 >> 12);
    let env = (u32::from(fairy.timer) * 50) & 0x1FF;
    let env = if env > 255 { 511 - env } else { env };
    let halo = |c: u8| (u32::from(c) * env / 255) as u8;
    (fairy.pos.map(|v| i32::from(v) >> 4), pulse, (255, 255, 255), (halo(fairy.outer[0]), halo(fairy.outer[1]), halo(fairy.outer[2])))
}

/// The exit blocker (type 3) before the Kokiri Emerald (`func_80A995CC`, `EnKo_Init` with `ENKO_TYPE_CHILD_3`): he stays 80 units
/// from his spawn, on the line from it toward Link, faces where Link was from where he stood, and plays his clip faster the farther
/// that look is from the line (`playSpeed` = `|yawTowardsPlayer - homeYawToPlayer| * 0.003`, from 1 to 3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Blocker {
    /// His actor slot (`u8::MAX` before the first tick) and his spawn (`home.pos`).
    pub slot: u8,
    pub home: [i16; 2],
    /// `skelAnime.playSpeed`, Q12.
    pub speed: i32,
}

/// Kokiri Forest's path 0, the blocker's (`OPTH`: x, y, z i16 triples after an 8-byte header): with the Emerald he stands at its last point.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.rodata")]
pub static BLOCKER_PATH: [u8; 20] = *include_bytes!("../../data/scenes/spot04_path_0.opth");

pub const NO_BLOCKER: Blocker = Blocker { slot: u8::MAX, home: [0; 2], speed: crate::fixed::ONE };

/// One `func_80A995CC` tick: `pos` (x, z) is where he stands and moves to, `player` Link's position (x, z); returns his new
/// `shape.rot.y`. `yawTowardsPlayer` is measured before the move, as `Actor_UpdateAll` does ahead of the update.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn block_tick(blocker: &mut Blocker, pos: &mut [i16; 2], player: [i32; 2]) -> i16 {
    use crate::fixed;
    let home = [i32::from(blocker.home[0]), i32::from(blocker.home[1])];
    let toward = fixed::yaw_of(player[0] - i32::from(pos[0]), player[1] - i32::from(pos[1]));
    let home_yaw = fixed::yaw_of(player[0] - home[0], player[1] - home[1]);
    pos[0] = (home[0] + (fixed::sin(home_yaw) * 80 >> 12)) as i16;
    pos[1] = (home[1] + (fixed::cos(home_yaw) * 80 >> 12)) as i16;
    // The float difference of the two s16 yaws, not wrapped.
    let speed = (i32::from(toward) - i32::from(home_yaw)).abs() * 3 * fixed::ONE / 1000;
    blocker.speed = speed.clamp(fixed::ONE, 3 * fixed::ONE);
    toward
}

/// The villagers' state beside the actor pool: the looks of the ones near Link, every villager's fairy and the exit blocker's ring. A
/// static rather than fields of the pool, which lives on `run_game`'s frame (the deepest stack the game has), as `world::props()`.
/// It is not reset with the pool (the Forest image has no room for the copy): each villager tick drops the entries whose slot is no
/// longer a live villager of the room, and a slot that is one again in the same room is the same villager.
pub struct Life {
    pub near: [Near; NEAR],
    pub fairies: [Fairy; FAIRIES],
    pub blocker: Blocker,
    /// [`stone`]: Link has the Kokiri Emerald.
    pub stone: bool,
    /// Saria's gestures in Kokiri Forest ([`saria_idle`]).
    pub saria: Gesture,
}

impl Life {
    /// EnMd_Init spawns FAIRY_KOKIRI at the actor. His house and forest
    /// placements differ, so a room change must also restart its orbit.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    pub fn follow_mido(&mut self, mido: Option<&crate::mido::Mido>, random: &mut u32) {
        let fairy = &mut self.fairies[VILLAGER_FAIRIES];
        if let Some(actor) = mido {
            let pos = actor.pos.map(|axis| axis >> 8);
            if fairy.slot != actor.placement as u8 {
                *fairy = spawn_fairy(actor.placement as u8, pos, random);
            }
            fairy_tick(fairy, pos);
        } else {
            *fairy = NO_FAIRY;
        }
    }

    pub const NEW: Life = Life { near: [FREE; NEAR], fairies: [NO_FAIRY; FAIRIES], blocker: NO_BLOCKER, stone: false, saria: Gesture::NEW };
}

/// Saria's `sAnimationInfo2` clips in `saria.skm` (cooked after her four greeting clips; `ENSA_ANIM2_WAIT_ARMS_TO_SIDE` is her idle,
/// clip 0): (clip, loops, morph frames).
const SA_ANIM2: [(u8, bool, u16); 10] = [
    (4, false, 1),  // gSariaTransitionHandsSideToChestToSideAnim
    (5, true, 4),   // gSariaTransitionHandsSideToBackAnim
    (6, true, 1),   // gSariaRightArmExtendedWaitAnim
    (7, false, 1),  // gSariaHandsOutAnim
    (8, true, 1),   // gSariaStandHandsOnHipsAnim
    (9, false, 1),  // gSariaExtendRightArmAnim
    (10, true, 1),  // gSariaTransitionHandsSideToHipsAnim
    (11, true, 1),  // gSariaHandsBehindBackWaitAnim
    (12, false, 1), // gSariaHandsOnFaceAnim
    (0, true, 8),   // gSariaWaitArmsToSideAnim
];
/// `EnSaAnimGroup` 1..=7 (`EnSa_ExtendRightHand` .. `EnSa_HandToChest`): the first clip (`sAnimationInfo2` index), whether it plays
/// reversed (`EnSa_ReverseAnimation`), and the clip that follows once the first reaches its end frame.
const SA_GROUPS: [(u8, bool, u8); 7] = [(3, false, 2), (8, false, 9), (1, false, 7), (1, true, 9), (6, false, 4), (6, true, 9), (5, false, 0)];
pub const SA_GROUP_NONE: u8 = 0;
const SA_GROUP_EXTEND_RIGHT_HAND: u8 = 1;
const SA_GROUP_HANDS_TO_FACE: u8 = 2;
const SA_GROUP_HANDS_BEHIND_BACK: u8 = 3;
const SA_GROUP_HANDS_OUT_FROM_BEHIND_BACK: u8 = 4;
const SA_GROUP_HANDS_ON_HIPS: u8 = 5;
const SA_GROUP_HANDS_OFF_HIPS: u8 = 6;
const SA_GROUP_HAND_TO_CHEST: u8 = 7;
/// `gSariaHandsBehindBackWaitAnim` as a `ko_text::SARIA_ANIM` clip.
const SA_BEHIND_BACK_WAIT: u8 = crate::ko_text::SARIA_ANIM | 11;

/// Saria's gesture state (`EnSa`'s animGroup, animPhase, messageIndex) and the blend of her last clip change.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Gesture {
    pub group: u8,
    pub phase: u8,
    /// The clip plays from its end back to frame 0 (`EnSa_ReverseAnimation`): the pose samples `last - cursor`.
    pub reverse: bool,
    /// `messageIndex`: the boxes this talk has turned (a change of text id or page counts one).
    pub msg_index: u8,
    pub last_msg: (u16, u8),
    /// The talk's text id (`actor.textId`), held from the talk's first box.
    pub text: u16,
    /// The clip cursor the last tick saw, to tell that a looping clip wrapped past its end frame (`Animation_OnFrame`).
    pub prev_cursor: i32,
    /// The frozen pose of the last clip change (its clip and Q12 frame, reversal applied) and what is left of its weight (Q12).
    pub from_clip: u8,
    pub from_frame_q12: u32,
    pub morph: u16,
    pub morph_step: u16,
    /// `mouthIndex` as her face state (`vram::SARIA_FACE` record 0, `--face-swaps 10:...` order): 0 `SARIA_MOUTH_CLOSED2`,
    /// 1 `SARIA_MOUTH_SMILING_OPEN`, 2 `SARIA_MOUTH_FROWNING`, 3 `SARIA_MOUTH_SURPRISED`.
    pub mouth: u8,
    /// `EnSa_Blink`: both eyes (records 1 and 2, segments 8 and 9: open, half, closed; the surprised and sad eyes are not cooked).
    pub blink: Blink,
    /// `interactInfo.headRot` and `.torsoRot` ([`saria_track`]).
    pub track: Tracking,
    turn_phase: u8,
    turn_timer: u8,
    turn_mode: Mode,
}

pub const SA_MOUTH_CLOSED2: u8 = 0;
pub const SA_MOUTH_SMILING_OPEN: u8 = 1;
pub const SA_MOUTH_FROWNING: u8 = 2;
pub const SA_MOUTH_SURPRISED: u8 = 3;

impl Gesture {
    pub const NEW: Gesture = Gesture { group: SA_GROUP_NONE, phase: 0, reverse: false, msg_index: 0, last_msg: (0, 0), text: 0,
        prev_cursor: 0, from_clip: crate::ko_text::SARIA_ANIM_IDLE, from_frame_q12: 0, morph: 0, morph_step: 0, mouth: SA_MOUTH_CLOSED2,
        blink: Blink::OPEN, track: Tracking::ZERO, turn_phase: 0, turn_timer: 0, turn_mode: Mode::None };

    /// Her mouth for the draw: the greeting's wave is its cue 2, which sets `SARIA_MOUTH_SMILING_OPEN` (`EnSa_HandleCutscene`; its
    /// other cues set `SARIA_MOUTH_CLOSED2`, and so does the greeting's end in Kokiri Forest); otherwise what her talk last set.
    pub fn mouth_for(&self, clip: u8) -> u8 {
        match clip {
            crate::ko_text::SARIA_ANIM_WAVE => SA_MOUTH_SMILING_OPEN,
            crate::ko_text::SARIA_ANIM_RUN | crate::ko_text::SARIA_ANIM_LOOK_UP => SA_MOUTH_CLOSED2,
            _ => self.mouth,
        }
    }
}

/// Saria's head and torso limbs in `saria.skm` (`EnSa_OverrideLimbDraw` limbs 16 and 9; the cook drops the root's index).
pub const SA_HEAD_LIMB: usize = 15;
pub const SA_TORSO_LIMB: usize = 8;

/// EnSa_PostLimbDraw transforms (400, 0, 0) through the final head matrix at scale 0.01.
/// EnKo_PostLimbDraw uses the origin of its own head limb.
pub fn npc_focus_q8(pos: [i32; 3], anim: u8, pose: &crate::skeleton::Pose) -> [i32; 3] {
    let (head, offset) = if anim & crate::ko_text::SARIA_ANIM != 0 { (SA_HEAD_LIMB, 400) } else { (HEAD_LIMB, 0) };
    core::array::from_fn(|i| {
        let rotated = i32::from(pose.rot[head].m[i][0]) * offset;
        crate::nf::from_limb(pos[i] << 8, pose.pos[head][i], rotated).0
    })
}

/// `Npc_UpdateAutoTurn` with preset 2. Talking interrupts the current wait without
/// resetting the sequence. A signed half turn wraps just as it does in the N64 code.
#[inline(always)]
fn auto_turn(g: &mut Gesture, talking: bool, yaw: i16, delta: [i32; 3], random: &mut u32) -> Mode {
    if talking { return Mode::FullBody; }
    // Only used inside the house. All three components fit the room's bounds.
    let [x, y, z] = delta;
    let far = x * x + y * y + z * z > 170 * 170;
    if far || yaw.wrapping_abs() <= 0x3ffc {
        g.turn_timer = 0;
        g.turn_phase = 0;
        return if far { Mode::None } else { Mode::HeadAndTorso };
    }
    g.turn_timer = g.turn_timer.saturating_sub(1);
    if g.turn_timer != 0 { return g.turn_mode; }
    if g.turn_phase >= 3 { return Mode::FullBody; }
    let glance = g.turn_phase == 1;
    let base = if glance { 10 } else { 30 };
    *random = psx_fx::NrLcg::step(*random);
    g.turn_timer = (base + (base * (*random >> 16) >> 16)) as u8;
    g.turn_phase += 1;
    if glance { Mode::Head } else { Mode::None }
}

/// `EnSa_UpdateTrackingMode`: face Link in the forest except during the greeting.
/// `house_talk` is Some only at home, where Saria uses automatic tracking.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[inline(never)]
#[optimize(size)]
pub fn saria_track(g: &mut Gesture, pos: [i32; 3], rot_y: &mut i16, player: [i32; 3],
                   cutscene: bool, house_talk: Option<bool>, random: &mut u32) {
    let (dx, dz) = (player[0] - pos[0], player[2] - pos[2]);
    let target_yaw = crate::fixed::yaw_of(dx, dz);
    let pitch = crate::fixed::atan2s(crate::fixed::hypot(dx, dz), pos[1] + 4 - player[1]) as i32;
    let mode = if let Some(talking) = house_talk {
        auto_turn(g, talking, target_yaw.wrapping_sub(*rot_y), [dx, player[1] - pos[1], dz], random)
    } else if cutscene { Mode::None } else { Mode::FullBody };
    g.turn_mode = mode;
    const HEAD: npc_track::Limits = npc_track::Limits { torso_yaw: 0, torso_pitch: (0, 0), ..npc_track::PRESET_2 };
    let limits = if mode == Mode::Head { &HEAD } else { &npc_track::PRESET_2 };
    g.track.track(rot_y, target_yaw, pitch, limits, mode != Mode::None, mode == Mode::FullBody);
}

/// `EnSa_OverrideLimbDraw`: the head turns about (900, 0, 0) of its limb (`RotateX(headRot.y)`, `RotateZ(headRot.x)`), the torso by
/// `RotateY(torsoRot.y)`, `RotateX(torsoRot.x)`.
#[inline(always)]
pub fn saria_overrides(track: &Tracking) -> [LimbOverride; 2] {
    [track.head_override_at(SA_HEAD_LIMB, 900, npc_track::turn_villager),
        LimbOverride { limb: SA_TORSO_LIMB, rotation: npc_track::turn_villager((0, track.torso[1], 0), (track.torso[0], 0, 0)), translation: [0; 3] }]
}

/// Whether Saria's clip `clip` (a `ko_text::SARIA_ANIM` clip) loops: the greeting's look-up and the gestures' `ANIMMODE_ONCE` clips hold
/// their last frame.
pub fn saria_loops(clip: u8) -> bool {
    let k = clip & !crate::ko_text::SARIA_ANIM;
    // Actor selection can run outside the Villager image. Fold the table
    // into an immediate so resident code never needs its jump table.
    const ONCE: u32 = {
        let mut bits = 1 << 2;
        let mut i = 0;
        while i < SA_ANIM2.len() {
            let (id, looping, _) = SA_ANIM2[i];
            if !looping {
                assert!(id < 32);
                bits |= 1 << id;
            }
            i += 1;
        }
        bits
    };
    k >= 32 || ONCE & (1 << k) == 0
}

/// `EnKo_CanSpawn`, SCENE_KOKIRI_SHOP, child Link: the girl at the door (type 10, params 0xFF0A) stays, the adult's type 5 (0xFF05) goes;
/// the other placements of the list (En_Ossan, En_Tana, En_Wonder_Item) are left to their own runtimes.
#[test]
fn shop_keeps_only_its_type_10_girl() {
    assert!(house_spawns(SCENE_KOKIRI_SHOP, 0x0163, 0xFF0A, 0, false, false));
    assert!(!house_spawns(SCENE_KOKIRI_SHOP, 0x0163, 0xFF05, 0, false, false));
    for id in [0x003D, 0x00C2, 0x0112] {
        assert!(house_spawns(SCENE_KOKIRI_SHOP, id, 0x1250, 1, false, false));
    }
}

#[test]
fn saria_loop_mask_matches_the_animation_table() {
    for clip in 0..=u8::MAX {
        let k = clip & !crate::ko_text::SARIA_ANIM;
        let expected = k != 2 && SA_ANIM2.iter().find(|e| e.0 == k).map_or(true, |e| e.1);
        assert_eq!(saria_loops(clip), expected, "clip {clip}");
    }
}

/// The Q12 frame Saria's pose samples for cursor `cursor` of a clip with `frames` frames, reversed or not.
pub fn saria_frame(g: &Gesture, cursor: i32, frames: i32) -> u32 {
    let c = cursor.max(0);
    (if g.reverse { (((frames - 1).max(0)) << 12) - c } else { c }).max(0) as u32
}

/// `Animation_ChangeByInfo` with `sAnimationInfo2[anim2]`: the new clip from its first frame (its last when `reverse`), blending in from the
/// pose it leaves over its morph frames. `frames` gives a clip's frame count.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
fn saria_change(g: &mut Gesture, clip: &mut u8, cursor: &mut i32, anim2: u8, reverse: bool, frames: &dyn Fn(u8) -> i32) {
    let (k, _, morph) = SA_ANIM2[usize::from(anim2)];
    g.from_frame_q12 = saria_frame(g, *cursor, frames(*clip));
    g.from_clip = *clip;
    (g.morph, g.morph_step) = (4096, 4096 / morph);
    *clip = crate::ko_text::SARIA_ANIM | k;
    g.reverse = reverse;
    // Frame 0 is drawn this tick: the Forest's update adds a tick's advance after this.
    *cursor = -crate::fixed::UPDATE_SCALE;
    g.prev_cursor = *cursor;
}

fn saria_set_group(g: &mut Gesture, group: u8) {
    g.group = group;
    g.phase = 0;
}

/// `EnSa_Idle` in Kokiri Forest, one tick, with `EnSa_UpdateTextState`'s box count: during a talk its text and box pick a gesture
/// group; otherwise she holds her hands behind her back while Link has no Emerald and she has noticed his fairy or heard about Mido
/// (INFTABLE_SARIA_NOTICED_FAIRY, INFTABLE_SARIA_WAS_TOLD_ABOUT_MIDO); then `EnSa_Animate` runs the group. `msg`: the open box's
/// text id and page (0 for none). Her mouth (`mouthIndex`) changes with some of the groups.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn saria_idle(g: &mut Gesture, clip: &mut u8, cursor: &mut i32, talking: bool, msg: (u16, u8), emerald: bool, hands_back: bool,
    frames: &dyn Fn(u8) -> i32) {
    if g.morph != 0 { g.morph = g.morph.saturating_sub(g.morph_step); }
    if talking {
        if g.text == 0 && msg.0 != 0 { (g.text, g.msg_index, g.last_msg) = (msg.0, 0, msg); }
        if msg != g.last_msg { g.msg_index = g.msg_index.saturating_add(1); g.last_msg = msg; }
        let (i, group) = (g.msg_index, g.group);
        let set = match g.text {
            0x1002 if i == 0 && group != SA_GROUP_EXTEND_RIGHT_HAND => Some(SA_GROUP_EXTEND_RIGHT_HAND),
            0x1002 if i == 2 && group != SA_GROUP_HANDS_TO_FACE => Some(SA_GROUP_HANDS_TO_FACE),
            0x1003 if i == 0 && group != SA_GROUP_HANDS_OUT_FROM_BEHIND_BACK => Some(SA_GROUP_HANDS_OUT_FROM_BEHIND_BACK),
            0x1031 | 0x1032 if i == 0 && group != SA_GROUP_HANDS_OUT_FROM_BEHIND_BACK && *clip == SA_BEHIND_BACK_WAIT =>
                Some(SA_GROUP_HANDS_OUT_FROM_BEHIND_BACK),
            0x1031 if i == 2 && group != SA_GROUP_HANDS_ON_HIPS => Some(SA_GROUP_HANDS_ON_HIPS),
            0x1031 if i == 4 && group != SA_GROUP_HANDS_OFF_HIPS => Some(SA_GROUP_HANDS_OFF_HIPS),
            0x1047 if i == 1 && group != SA_GROUP_HAND_TO_CHEST => Some(SA_GROUP_HAND_TO_CHEST),
            0x1048 if i == 0 && group != SA_GROUP_HAND_TO_CHEST => Some(SA_GROUP_HAND_TO_CHEST),
            _ => None,
        };
        if let Some(group) = set {
            saria_set_group(g, group);
            // The mouths `EnSa_Idle` sets with these groups.
            g.mouth = match (g.text, group) {
                (0x1002, _) => SA_MOUTH_SMILING_OPEN,
                (0x1031, SA_GROUP_HANDS_OUT_FROM_BEHIND_BACK) => SA_MOUTH_SURPRISED,
                (0x1031, SA_GROUP_HANDS_ON_HIPS) => SA_MOUTH_FROWNING,
                (0x1031, SA_GROUP_HANDS_OFF_HIPS) => SA_MOUTH_CLOSED2,
                _ => g.mouth,
            };
        }
        if g.text == 0x1002 && i == 5 { g.mouth = SA_MOUTH_CLOSED2; }
    } else {
        g.text = 0;
        if !emerald && hands_back {
            if g.group != SA_GROUP_HANDS_BEHIND_BACK { saria_set_group(g, SA_GROUP_HANDS_BEHIND_BACK); }
        } else {
            saria_set_group(g, SA_GROUP_NONE);
        }
    }
    // EnSa_Animate: phase 0 starts the group's first clip and falls through; phase 1 waits for its end frame.
    let Some(&(first, reverse, then)) = g.group.checked_sub(1).and_then(|k| SA_GROUPS.get(usize::from(k))) else { return };
    if g.phase == 0 {
        saria_change(g, clip, cursor, first, reverse, frames);
        g.phase = 1;
    }
    if g.phase == 1 {
        let last = frames(*clip) - 1;
        if *cursor >> 12 >= last || *cursor < g.prev_cursor {
            saria_change(g, clip, cursor, then, false, frames);
            g.phase = 2;
        }
    }
    g.prev_cursor = *cursor;
}

static mut LIFE: Life = Life::NEW;

/// The villagers' state (single-threaded: the pool's methods are its only users). Out of line in the resident image, so the owner images
/// that use it reach the static through one call rather than a relocation of their own.
#[inline(never)]
pub fn life() -> &'static mut Life {
    // SAFETY: single-threaded; no two borrows of it overlap (each use holds it within one pool method that does not reach this again).
    unsafe { &mut *core::ptr::addr_of_mut!(LIFE) }
}
