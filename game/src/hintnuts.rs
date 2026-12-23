//! Original En_Hintnuts (0x0192, `z_en_hintnuts.c`) and its En_Nutsball (`z_en_nutsball.c`), the Deku scrubs of the Deku Tree, in fixed
//! point: the hint scrub of rooms 1 and 4 and the three puzzle scrubs of room 9. Lengths are Q8 ([`W`]), scalars Q12 ([`S`]), angles
//! s16 binang. The world (`hintnuts_world.rs`) supplies what the actor system computes around the callback (the collision results, Link's
//! place, the talk and message state) and applies what the callback asks for; this file is the callback.
//!
//! The scrub's flower is a child actor of the original (params 0xA); here it is a flag of the scrub (`flower`), kept in the ENEMY
//! category until the scrub leaves. That category is what the room's clear flag (the barred Door_Shutter) waits for.
//!
//! Remaining differences include floor-slope tilt and the hammer shockwave (`actorCtx.unk_02`, set by
//! `func_80842A28` in z_player.c). The child route has no hammer.
#![allow(dead_code)]
use crate::{
    collision::Col,
    nf::{self, S, W},
    skeleton::Skm,
};

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

// SkelAnime of the scrub's 36 value joint table (root translation and eleven limbs: nine of the body, the flower and the nut), linked
// into the Door owner.
crate::skel_anim!(".overlay.oot_door.text", 36);

impl Clips for Skm<'_> {
    ovl! {
    fn frames(&self, clip: u8) -> Option<i32> {
        if self.num_limbs != 11 { return None; }
        Some(i32::from(self.anims().get(usize::from(clip))?.frame_count))
    }
    }
    ovl! {
    fn joints(&self, clip: u8, frame: usize) -> Option<[i16; 36]> {
        self.frame(usize::from(clip), frame)?.try_into().ok()
    }
    }
}

pub const ACTOR_ID: u16 = 0x0192;
/// Scrubs a room has (room 9 has three).
pub const MAX_SCRUBS: usize = 3;
/// Nuts in the air at once (a scrub throws every 2 to 3 seconds and a nut lives 30 ticks, 300 when it misses).
pub const MAX_NUTS: usize = 3;

/// Clips of `data/actors/hintnuts.skm`, in the order of the cook (`Makefile`, `hintnuts-extract`).
pub const CLIP_SPIT: u8 = 0;
pub const CLIP_BURROW: u8 = 1;
pub const CLIP_UNBURROW: u8 = 2;
pub const CLIP_UP: u8 = 3;
pub const CLIP_LOOK: u8 = 4;
pub const CLIP_FREEZE: u8 = 5;
pub const CLIP_TALK: u8 = 6;
pub const CLIP_STAND: u8 = 7;
pub const CLIP_RUN: u8 = 8;
/// Limbs of the flower and of the nut (0-based), drawn on their own with the hidden-limb mask.
pub const LIMB_FLOWER: usize = 9;
pub const LIMB_NUT: usize = 10;

/// The original sound ids (`NA_SE_EN_NUTS_*`, `NA_SE_SY_ERROR`, `NA_SE_EN_OCTAROCK_ROCK`).
pub mod sfx {
    pub const UP: u16 = 0x387C;
    pub const DOWN: u16 = 0x387D;
    pub const THROW: u16 = 0x387E;
    pub const WALK: u16 = 0x387F;
    pub const DAMAGE: u16 = 0x3880;
    pub const FAINT: u16 = 0x3882;
    pub const ROCK: u16 = 0x38C0;
    pub const ERROR: u16 = 0x4806;
}

/// `ACTORCAT_*` ids of the pool's category lists.
pub const CAT_BG: u8 = 1;
pub const CAT_ENEMY: u8 = 5;
pub const CAT_PROP: u8 = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Act {
    Wait,
    LookAround,
    Stand,
    ThrowNut,
    Burrow,
    BeginRun,
    BeginFreeze,
    Run,
    Talk,
    Leave,
    Freeze,
}

/// EnHintnuts_OverrideLimbDraw. The spit clip advances one whole frame per
/// update. Return Q12 width/depth and height. Keep eight extra fraction
/// bits in the two vertical slopes until the final rounding.
#[inline(always)]
fn cheek_scale(act: Act, frame: i32) -> Option<(i16, i16)> {
    if act != Act::ThrowNut { return None; }
    let (wide, high) = match frame {
        // 0.1167 per frame out, 0.0833 per frame down.
        1..=6 => (4096 + 478 * frame, 4096 - ((87346 * frame + 128) >> 8)),
        // Frame 7 is the end of the one-frame recoil. Relax at 0.1667 per frame.
        7..=10 => (4096, 6144 - ((174798 * (frame - 7) + 128) >> 8)),
        _ => return None,
    };
    Some((wide as i16, high as i16))
}

#[cfg(test)]
#[test]
fn spit_scale_matches_the_original_at_release_and_recovery() {
    for frame in 0..=14 {
        let t = frame as f32;
        let (wide, high) = match frame {
            0..=6 => (1.0 + t * 0.1167, 1.0 - t * 0.0833),
            7 => (1.7 - (t - 6.0) * 0.7, 0.5 + (t - 6.0)),
            8..=10 => (1.0, 1.5 - (t - 7.0) * 0.1667),
            _ => (1.0, 1.0),
        };
        let q12 = |v: f32| (v * 4096.0).round() as i16;
        assert_eq!(cheek_scale(Act::ThrowNut, frame).unwrap_or((4096, 4096)), (q12(wide), q12(high)));
        assert_eq!(cheek_scale(Act::Freeze, frame), None);
    }
}

ovl! {
pub fn draw_pose(scrub: &Scrub, skm: &Skm<'_>, pose: &mut crate::skeleton::Pose) -> bool {
    use crate::skeleton::{rot_y16, LimbOverride};
    let yaw = rot_y16(scrub.shape_y);
    let Some((wide, high)) = cheek_scale(scrub.act, scrub.anim.frame.trunc()) else {
        return pose.compute_joint_table(skm, &scrub.anim.joints, &yaw);
    };
    // SkelAnime_DrawLimbOpa increments the index before the callback and
    // applies its matrix before the joint translation and local rotation.
    let cheek = LimbOverride {
        limb: 4,
        rotation: psx_gte::math::Mat3I16 { m: [[wide, 0, 0], [0, high, 0], [0, 0, wide]] },
        translation: [0; 3],
    };
    pose.compute_joint_table_overrides(skm, &scrub.anim.joints, &yaw, &[cheek])
}
}

/// What hit the AC cylinder since the last tick.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Strike {
    #[default]
    None,
    /// A blade (or anything else that is not an En_Nutsball): the scrub burrows.
    Other,
    /// An En_Nutsball (the scrub's own, thrown back by Link's shield).
    Nut,
}

/// Everything the actor system works out before the actor's callback.
#[derive(Clone, Copy, Default)]
pub struct Context {
    pub player: [W; 3],
    pub strike: Strike,
    /// `BGCHECKFLAG_WATER` at the last resolved position.
    pub in_water: bool,
    /// `OC1_HIT`: Link's body overlaps the scrub's cylinder.
    pub oc_hit: bool,
    /// `actor.isLockedOn`.
    pub locked_on: bool,
    /// `Actor_TalkOfferAccepted`: Link accepted this scrub's offer on the last tick.
    pub talk_accepted: bool,
    /// `Message_GetState == TEXT_STATE_EVENT`.
    pub message_event: bool,
    /// `actor.projectedPos.z < 0`: behind the camera.
    pub behind_camera: bool,
    /// `Camera_GetCamDirYaw` of the active camera.
    pub cam_yaw: i16,
}

/// What the tick asks the world to do.
#[derive(Clone, Copy, Default)]
pub struct Events {
    pub sounds: [u16; 3],
    pub sound_count: u8,
    /// An En_Nutsball at this position and yaw.
    pub nut: Option<([W; 3], i16)>,
    /// An En_Item00 recovery heart (params 3) at this position.
    pub heart: Option<[i32; 3]>,
    /// `Actor_OfferTalkNearColChkInfoCylinder`: the offer (text id, xz distance).
    pub offer: Option<(u16, W)>,
    /// `Message_CloseTextbox`.
    pub close_text: bool,
    /// `Flags_SetClear(room)` (the third puzzle scrub).
    pub set_clear: bool,
    /// The scrub's category changed (`Actor_ChangeCategory`) and the flower's.
    pub category: Option<u8>,
    pub flower_category: Option<u8>,
    /// `Actor_Kill`.
    pub kill: bool,
}
impl Events {
    #[inline(always)]
    fn sound(&mut self, id: u16) {
        if usize::from(self.sound_count) < self.sounds.len() {
            self.sounds[usize::from(self.sound_count)] = id;
            self.sound_count += 1;
        }
    }
}

#[derive(Clone, Copy)]
pub struct Scrub {
    pub slot: u8,
    /// `params & 0xFF` after Init: 0 the hint scrubs, 1 to 3 the puzzle order.
    pub params: u8,
    pub text: u16,
    text_copy: u16,
    pub act: Act,
    /// This scrub's category and its flower's (`ACTORCAT_*`).
    pub category: u8,
    pub flower: u8,
    pub pos: [W; 3],
    pub home: [W; 3],
    /// `world.rot.y` and `shape.rot.y`; the flower keeps `flower_yaw`.
    pub rot_y: i16,
    pub shape_y: i16,
    pub flower_yaw: i16,
    pub speed: S,
    pub vel_y: S,
    pub anim: Anim,
    /// `animFlagAndTimer`: a count, with the flag 0x1000 of a stand that follows a throw.
    timer: u16,
    /// `unk_196`: the heading of the run.
    run_yaw: i16,
    /// `collider.dim.height` in whole units, and `AC_ON`, `OC1_ON`.
    pub height: i16,
    pub ac_on: bool,
    pub oc_on: bool,
    /// `ACTOR_FLAG_TALK_OFFER_AUTO_ACCEPTED`, `ACTOR_FLAG_ATTENTION_ENABLED`, hostile and friendly.
    pub auto_talk: bool,
    pub attention: bool,
    pub friendly: bool,
    /// The blue colour filter of a fainted scrub.
    pub faint: bool,
    /// `ACTOR_FLAG_UPDATE_CULLING_DISABLED`.
    pub always_update: bool,
    pub ground: bool,
    /// `wallYaw` of the wall the last move ran into.
    pub wall: Option<i16>,
    pub gone: bool,
    /// `Rand_ZeroOne` state.
    rand: u32,
    pub pending: Strike,
}

/// `sPuzzleCounter`'s value range is small; one world keeps it.
pub type Counter = i16;

crate::decomp_trig!(, ".overlay.oot_door.text");
ovl! {
/// `Math_ApproachF` on a length.
fn approach_w(value: &mut W, target: W, fraction: S, step: W) {
    if *value != target {
        let mut amount = (target - *value) * fraction;
        if amount >= step { amount = step; } else if amount <= -step { amount = -step; }
        *value += amount;
    }
}
}
ovl! {
/// `Math_StepToF` on a scalar; true at the target.
fn step_to(value: &mut S, target: S, step: S) -> bool {
    if step != S::ZERO {
        let step = if target < *value { -step } else { step };
        *value += step;
        if (*value - target).0.signum() * step.0.signum() >= 0 || *value == target {
            *value = target;
            return true;
        }
    } else if target == *value {
        return true;
    }
    false
}
}
ovl! {
/// `Math_StepToF` on a length.
fn step_to_w(value: &mut W, target: W, step: W) -> bool {
    if step != W::ZERO {
        let step = if target < *value { -step } else { step };
        *value += step;
        if (*value - target).0.signum() * step.0.signum() >= 0 || *value == target {
            *value = target;
            return true;
        }
    } else if target == *value {
        return true;
    }
    false
}
}
ovl! {
/// `Math_ApproachS`: `value += clamp((target - value) / scale, +-step)`.
fn approach_angle(value: &mut i16, target: i16, scale: i16, step: i16) {
    let diff = target.wrapping_sub(*value) / scale;
    *value = if diff > step { value.wrapping_add(step) } else if diff < -step { value.wrapping_sub(step) } else { value.wrapping_add(diff) };
}
}
ovl! {
/// `Math_SmoothStepToS`; returns the difference it started from.
fn smooth_angle(value: &mut i16, target: i16, scale: i16, step: i16, minimum: i16) -> i16 {
    let diff = target.wrapping_sub(*value);
    if *value != target {
        let size = diff / scale;
        if size > minimum || size < -minimum {
            *value = value.wrapping_add(size.clamp(-step, step));
        } else if diff >= 0 {
            *value = value.wrapping_add(minimum);
            if target.wrapping_sub(*value) <= 0 { *value = target; }
        } else {
            *value = value.wrapping_sub(minimum);
            if target.wrapping_sub(*value) >= 0 { *value = target; }
        }
    }
    diff
}
}
crate::decomp_rand01!(, ".overlay.oot_door.text");
crate::decomp_yaw!(pub, ".overlay.oot_door.text");
ovl! {
/// `sqrt(dx * dx + dz * dz)`.
fn dist_xz(a: [W; 3], b: [W; 3]) -> W {
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    (dx * dx + dz * dz).sqrt()
}
}

impl Scrub {
    /// Actor_UpdateAll tests PLAYER_STATE1_29 before culling. A defeated
    /// hint scrub is BG and must still run its dialogue and escape.
    #[inline(always)]
    pub fn paused_by_door(&self, door_locked: bool) -> bool {
        door_locked && self.category == CAT_ENEMY
    }

    ovl! {
    /// `EnHintnuts_Init` of a placement: the text from the params (`text_prefix` is what `Actor_SetTextWithPrefix` derives from the scene:
    /// 0x1000 for the Deku Tree, the forest and Link's house, 0x2000 for the field, and so on), the standing state, the flower child.
    /// `None` for a scrub the original kills at once (`kill_text` is the text of the one that dies once its puzzle room is clear,
    /// 0x109B in the Deku Tree; `puzzle_clear` says that room is).
    pub fn new(slot: u8, entry: &crate::actors::Entry, c: &Skm<'_>, text_prefix: u16, kill_text: u16, puzzle_clear: bool, seed: u32) -> Option<Self> {
        let text = text_prefix | (entry.params >> 8);
        if text == kill_text && puzzle_clear { return None; }
        let pos = entry.pos().map(W::units);
        let mut scrub = Self {
            slot, params: (entry.params & 0xFF) as u8, text, text_copy: text, act: Act::Wait, category: CAT_ENEMY, flower: CAT_ENEMY,
            pos, home: pos, rot_y: entry.rot_y, shape_y: entry.rot_y, flower_yaw: entry.rot_y, speed: S::ZERO, vel_y: S::ZERO,
            anim: Anim::empty(), timer: 0, run_yaw: 0, height: 5, ac_on: false, oc_on: true, auto_talk: false, attention: true,
            friendly: false, faint: false, always_update: false, ground: true, wall: None, gone: false, rand: seed, pending: Strike::None,
        };
        scrub.setup_wait(c)?;
        Some(scrub)
    }
    }

    ovl! {
    /// `Animation_Play*` / `Animation_MorphTo*`: the clip from frame 0 to its last, at `speed`.
    fn change(&mut self, c: &Skm<'_>, clip: u8, looping: bool, speed: S, morph: i32) -> Option<()> {
        let last = c.frames(clip)? - 1;
        self.anim.change(c, clip, speed, S::ZERO, S::int(last), looping, morph)
    }
    }

    ovl! {
    fn setup_wait(&mut self, c: &Skm<'_>) -> Option<()> {
        self.change(c, CLIP_UP, false, S::ZERO, 0)?;
        self.timer = (100 + ((rand01(&mut self.rand).0 * 50) >> 12)) as u16;
        self.height = 5;
        self.pos = self.home;
        self.ac_on = false;
        self.act = Act::Wait;
        Some(())
    }
    }
    ovl! {
    fn setup_look(&mut self, c: &Skm<'_>) -> Option<()> {
        self.change(c, CLIP_LOOK, true, S::ONE, 0)?;
        self.timer = 2;
        self.act = Act::LookAround;
        Some(())
    }
    }
    ovl! {
    fn setup_throw(&mut self, c: &Skm<'_>) -> Option<()> {
        self.change(c, CLIP_SPIT, false, S::ONE, 0)?;
        self.act = Act::ThrowNut;
        Some(())
    }
    }
    ovl! {
    fn setup_stand(&mut self, c: &Skm<'_>) -> Option<()> {
        self.change(c, CLIP_STAND, true, S::ONE, -3)?;
        self.timer = if self.act == Act::ThrowNut { 2 | 0x1000 } else { 1 };
        self.act = Act::Stand;
        Some(())
    }
    }
    ovl! {
    fn setup_burrow(&mut self, c: &Skm<'_>, e: &mut Events) -> Option<()> {
        self.change(c, CLIP_BURROW, false, S::ONE, -5)?;
        e.sound(sfx::DOWN);
        self.act = Act::Burrow;
        Some(())
    }
    }
    ovl! {
    fn setup_run(&mut self, c: &Skm<'_>) -> Option<()> {
        self.change(c, CLIP_RUN, true, S::ONE, 0)?;
        self.timer = 5;
        self.act = Act::Run;
        Some(())
    }
    }
    ovl! {
    fn setup_talk(&mut self, c: &Skm<'_>) -> Option<()> {
        self.change(c, CLIP_TALK, true, S::ONE, -5)?;
        self.act = Act::Talk;
        self.speed = S::ZERO;
        Some(())
    }
    }
    ovl! {
    fn setup_leave(&mut self, c: &Skm<'_>, e: &mut Events) -> Option<()> {
        self.change(c, CLIP_RUN, true, S::ONE, -5)?;
        self.speed = S::int(3);
        self.timer = 100;
        self.rot_y = self.shape_y;
        self.oc_on = false;
        self.always_update = true;
        e.sound(sfx::DAMAGE);
        e.heart = Some(self.pos.map(W::trunc));
        self.act = Act::Leave;
        Some(())
    }
    }
    ovl! {
    fn setup_freeze(&mut self, c: &Skm<'_>, counter: &mut Counter, e: &mut Events) -> Option<()> {
        self.change(c, CLIP_FREEZE, true, S::ONE, 0)?;
        self.attention = false;
        self.faint = true;
        self.timer = 0;
        e.sound(sfx::FAINT);
        if *counter == -3 {
            e.sound(sfx::ERROR);
            *counter = -4;
        }
        self.act = Act::Freeze;
        Some(())
    }
    }

    ovl! {
    /// `EnHintnuts_HitByScrubProjectile1` and `2` (the scrub struck by an En_Nutsball).
    fn hit_by_nut(&mut self, c: &Skm<'_>, counter: &mut Counter, e: &mut Events) -> Option<()> {
        if self.text != 0 && self.category == CAT_ENEMY && (self.params == 0 || *counter == 2) {
            self.attention = true;
            self.friendly = true;
            self.category = CAT_BG;
            e.category = Some(CAT_BG);
        }
        self.change(c, CLIP_UNBURROW, false, S::ONE, -3)?;
        self.height = 37;
        e.sound(sfx::DAMAGE);
        self.ac_on = false;
        if self.params > 0 && self.params < 4 && self.category == CAT_ENEMY {
            if *counter == -4 { *counter = 0; }
            if i16::from(self.params) == *counter + 1 {
                *counter += 1;
            } else {
                if *counter > 0 { *counter = -*counter; }
                *counter -= 1;
            }
            self.always_update = true;
            self.act = Act::BeginFreeze;
        } else {
            self.act = Act::BeginRun;
        }
        Some(())
    }
    }

    ovl! {
    /// `EnHintnuts_CheckProximity`: the talk offer of a scrub that is no longer an enemy.
    fn check_proximity(&mut self, ctx: &Context, e: &mut Events) {
        if self.category != CAT_ENEMY {
            self.auto_talk = ctx.oc_hit || ctx.locked_on;
            let distance = dist_xz(self.pos, ctx.player);
            if distance < W::units(130) {
                self.text = self.text_copy;
                // Actor_OfferTalkExchange skips the radius-68 cylinder for
                // the locked actor, still inside CheckProximity's 130.
                if ctx.locked_on || (distance <= W::units(68) && (ctx.player[1] - self.pos[1]).abs() <= W::units(68)) {
                    e.offer = Some((self.text, distance));
                }
            }
        }
    }
    }

    ovl! {
    /// `EnHintnuts_Update` up to the move: the collider result, then the action.
    pub fn update(&mut self, c: &Skm<'_>, ctx: &Context, counter: &mut Counter, flower_child: &mut u8, col: Option<&Col<'_>>) -> Option<Events> {
        let mut e = Events::default();
        if self.gone { return Some(e); }
        let strike = core::mem::take(&mut self.pending);
        match strike {
            Strike::None => {}
            Strike::Other => self.setup_burrow(c, &mut e)?,
            Strike::Nut => self.hit_by_nut(c, counter, &mut e)?,
        }
        self.act(c, ctx, counter, flower_child, &mut e)?;
        if !matches!(self.act, Act::Freeze | Act::BeginFreeze) {
            let prev = self.pos;
            // `Actor_MoveXZGravity` at the 20 Hz update rate (1.5).
            let vx = S((self.speed.0 * (sin(self.rot_y) >> 3)) >> 12);
            let vz = S((self.speed.0 * (cos(self.rot_y) >> 3)) >> 12);
            self.vel_y = (self.vel_y - S::ONE).max(S::int(-20));
            self.pos[0] += (vx * S::ratio(3, 2)).to_w();
            self.pos[1] += (self.vel_y * S::ratio(3, 2)).to_w();
            self.pos[2] += (vz * S::ratio(3, 2)).to_w();
            self.background(col, prev);
        }
        Some(e)
    }
    }

    ovl! {
    /// EnHintnuts_Update passes a wall check height of 20 and radius 18
    /// to Actor_UpdateBgCheckInfo. The cylinder height is the ceiling check.
    fn background(&mut self, col: Option<&Col<'_>>, prev: [W; 3]) {
        self.ground = false;
        self.wall = None;
        let Some(col) = col else { return };
        if let Some((hit, poly)) = col.sph_vs_wall(self.pos.map(W::trunc), prev.map(W::trunc), 18, 20) {
            self.pos[0] = W::units(hit[0]);
            self.pos[2] = W::units(hit[2]);
            // `Math_Atan2S(normal.z, normal.x)`: the direction along the wall.
            let n = col.normal(poly);
            self.wall = Some(crate::fixed::atan2s(n[2] >> 3, n[0] >> 3));
        }
        let probe = (prev[1] + W::units(50)).trunc();
        if let Some((floor, _)) = col.entity_floor(self.pos[0].trunc(), probe, self.pos[2].trunc()) {
            if self.pos[1] <= W::units(floor) {
                self.pos[1] = W::units(floor);
                self.vel_y = S::ZERO;
                self.ground = true;
            }
        }
    }
    }

    ovl! {
    fn act(&mut self, c: &Skm<'_>, ctx: &Context, counter: &mut Counter, flower_child: &mut u8, e: &mut Events) -> Option<()> {
        let distance = dist_xz(self.pos, ctx.player);
        let dy = (ctx.player[1] - self.pos[1]).abs();
        let toward = yaw_of(ctx.player[0] - self.pos[0], ctx.player[2] - self.pos[2]);
        let near = distance < W::units(120);
        match self.act {
            Act::Wait => {
                let slow = self.anim.speed < S::ratio(1, 2);
                if slow && self.timer != 0 { self.timer -= 1; }
                if self.anim.on_frame(9) { self.ac_on = true; } else if self.anim.on_frame(8) { e.sound(sfx::UP); }
                let frame = self.anim.frame.max(S::int(9)).min(S::int(12));
                self.height = 5 + ((frame - S::int(9)) * S::int(9)).trunc() as i16;
                if !slow && near {
                    self.setup_burrow(c, e)?;
                } else if self.anim.advance(c)? {
                    if near {
                        self.setup_burrow(c, e)?;
                    } else if self.timer == 0 && distance > W::units(320) {
                        self.setup_look(c)?;
                    } else {
                        self.setup_stand(c)?;
                    }
                }
                if slow && distance > W::units(160) && dy < W::units(120) && (self.timer == 0 || distance < W::units(480)) {
                    self.anim.speed = S::ONE;
                }
            }
            Act::LookAround => {
                self.anim.advance(c)?;
                if self.anim.on_frame(0) && self.timer != 0 { self.timer -= 1; }
                if near || self.timer == 0 { self.setup_burrow(c, e)?; }
            }
            Act::Stand => {
                self.anim.advance(c)?;
                if self.anim.on_frame(0) && self.timer != 0 { self.timer -= 1; }
                if self.timer & 0x1000 == 0 { approach_angle(&mut self.shape_y, toward, 2, 0xE38); }
                if near || self.timer == 0x1000 {
                    self.setup_burrow(c, e)?;
                } else if self.timer == 0 {
                    self.setup_throw(c)?;
                }
            }
            Act::ThrowNut => {
                approach_angle(&mut self.shape_y, toward, 2, 0xE38);
                if near {
                    self.setup_burrow(c, e)?;
                } else if self.anim.advance(c)? {
                    self.setup_stand(c)?;
                } else if self.anim.on_frame(6) {
                    // 23 units along the facing and 12 up (Q15 sine times 23 * 256 stays inside an i32).
                    let at = [self.pos[0] + W((sin(self.shape_y) * (23 * 256)) >> 15), self.pos[1] + W::units(12),
                        self.pos[2] + W((cos(self.shape_y) * (23 * 256)) >> 15)];
                    e.nut = Some((at, self.shape_y));
                    e.sound(sfx::THROW);
                }
            }
            Act::Burrow => {
                if self.anim.advance(c)? {
                    self.setup_wait(c)?;
                } else {
                    let frame = self.anim.frame.max(S::ONE).min(S::int(3));
                    self.height = 5 + ((S::int(3) - frame) * S::int(12)).trunc() as i16;
                }
                if self.anim.on_frame(4) { self.ac_on = false; }
                approach_w(&mut self.pos[0], self.home[0], S::ratio(1, 2), W::units(3));
                approach_w(&mut self.pos[2], self.home[2], S::ratio(1, 2), W::units(3));
            }
            Act::BeginRun => {
                if self.anim.advance(c)? {
                    self.run_yaw = toward.wrapping_add(0x8000u16 as i16);
                    self.setup_run(c)?;
                }
                approach_angle(&mut self.shape_y, toward, 2, 0xE38);
            }
            Act::BeginFreeze => {
                if self.anim.advance(c)? { self.setup_freeze(c, counter, e)?; }
            }
            Act::Run => self.run(c, ctx, distance, toward, e)?,
            Act::Talk => {
                self.anim.advance(c)?;
                smooth_angle(&mut self.shape_y, toward, 3, 0x400, 0x100);
                if ctx.message_event { self.setup_leave(c, e)?; }
            }
            Act::Leave => {
                self.anim.advance(c)?;
                if self.timer != 0 { self.timer -= 1; }
                if self.anim.on_frame(0) || self.anim.on_frame(6) { e.sound(sfx::WALK); }
                let target = match self.wall {
                    Some(wall) => wall,
                    None => {
                        let diff = toward.wrapping_sub(ctx.cam_yaw).wrapping_sub(0x8000u16 as i16);
                        if i32::from(diff).abs() >= 0x4001 {
                            ctx.cam_yaw.wrapping_add(0x8000u16 as i16)
                        } else {
                            ctx.cam_yaw.wrapping_sub(diff >> 1).wrapping_add(0x8000u16 as i16)
                        }
                    }
                };
                // `Math_ScaledStepToS(&shape.rot.y, target, 0x800)`: 0x800 times the update scale 1.5.
                let step: i16 = 0xC00;
                let diff = target.wrapping_sub(self.shape_y);
                self.shape_y = if diff > step { self.shape_y.wrapping_add(step) } else if diff < -step { self.shape_y.wrapping_sub(step) } else { target };
                self.rot_y = self.shape_y;
                if self.timer == 0 || ctx.behind_camera {
                    e.close_text = true;
                    if self.params == 3 { e.set_clear = true; *counter = 3; }
                    if *flower_child == CAT_ENEMY {
                        *flower_child = CAT_PROP;
                        e.flower_category = Some(CAT_PROP);
                    }
                    e.kill = true;
                    self.gone = true;
                }
            }
            Act::Freeze => {
                self.anim.advance(c)?;
                if self.anim.on_frame(0) { e.sound(sfx::FAINT); }
                if self.timer == 0 {
                    if *counter == 3 {
                        if *flower_child == CAT_ENEMY {
                            *flower_child = CAT_PROP;
                            e.flower_category = Some(CAT_PROP);
                        }
                        self.timer = 1;
                    } else if *counter == -4 {
                        self.timer = 2;
                    }
                } else if step_to_w(&mut self.pos[1], self.home[1] - W::units(35), W::units(7)) {
                    if self.timer == 1 {
                        e.kill = true;
                        self.gone = true;
                    } else {
                        self.attention = true;
                        self.always_update = false;
                        self.faint = false;
                        self.setup_wait(c)?;
                    }
                }
            }
        }
        Some(())
    }
    }

    ovl! {
    /// `EnHintnuts_Run`.
    fn run(&mut self, c: &Skm<'_>, ctx: &Context, distance: W, toward: i16, e: &mut Events) -> Option<()> {
        self.anim.advance(c)?;
        let on_zero = self.anim.on_frame(0);
        if on_zero && self.timer != 0 { self.timer -= 1; }
        if on_zero || self.anim.on_frame(6) { e.sound(sfx::WALK); }
        step_to(&mut self.speed, S::ratio(15, 2), S::ONE);
        if smooth_angle(&mut self.rot_y, self.run_yaw, 1, 0xE38, 0xB6) == 0 {
            if ctx.in_water || (self.wall.is_none() && self.timer == 0) {
                let to_home = yaw_of(self.home[0] - self.pos[0], self.home[2] - self.pos[2]);
                let diff = to_home.wrapping_sub(toward);
                // EnHintnuts_Run sends wet scrubs straight home, even against a wall or toward Link.
                if ctx.in_water || i32::from(diff).abs() >= 0x2001 {
                    self.run_yaw = to_home;
                } else {
                    let sign: i32 = if diff >= 0 { 1 } else { -1 };
                    self.run_yaw = (sign * -8192 + i32::from(toward)) as i16;
                }
            } else if let Some(wall) = self.wall {
                self.run_yaw = wall;
            } else {
                self.run_yaw = toward.wrapping_add(0x8000u16 as i16);
            }
        }
        self.shape_y = self.rot_y.wrapping_add(0x8000u16 as i16);
        let _ = distance;
        if ctx.talk_accepted {
            self.setup_talk(c)?;
        } else if self.timer == 0 && dist_xz(self.pos, self.home) < W::units(20) && (self.pos[1] - self.home[1]).abs() < W::units(2) {
            self.speed = S::ZERO;
            if self.category == CAT_BG {
                self.friendly = false;
                self.auto_talk = false;
                self.category = CAT_ENEMY;
                e.category = Some(CAT_ENEMY);
            }
            self.setup_burrow(c, e)?;
        } else {
            self.check_proximity(ctx, e);
        }
        Some(())
    }
    }

    /// Actor_Init defaults to ATTENTION_RANGE_3. EnHintnuts_Update places the
    /// focus at the emerging head, lowering it again during the burrow clip.
    #[inline(always)]
    pub fn snapshot(&self, owner: crate::dyna_owners::ActorOwner, cached_world: [i32; 3],
        cached_player_q8: [i32; 3]) -> crate::attention::Snapshot {
        let world = nf::raw3(self.pos);
        let height = match self.act {
            Act::Wait => self.anim.frame.to_w().0,
            Act::Burrow => (20 << 8) - self.anim.frame.0 * (20 << 8) / self.anim.end.0.max(1),
            _ => 20 << 8,
        };
        crate::attention::Snapshot {
            owner, world, focus: [world[0], world[1] + height, world[2]], cached_world, cached_player_q8,
            category: self.category, enabled: self.attention, hostile: !self.friendly, lock_disabled: false,
            range: 3, priority: 0, active: true,
        }
    }

    /// The AC cylinder (radius, height) in whole units; `None` while it is off.
    pub fn ac_cylinder(&self) -> Option<(i32, i32)> {
        (self.ac_on && !self.gone).then_some((18, i32::from(self.height)))
    }
    /// The OC cylinder (radius, height).
    pub fn oc_cylinder(&self) -> Option<(i32, i32)> {
        (self.oc_on && !self.gone).then_some((18, i32::from(self.height)))
    }
}

/// One En_Nutsball: a ball of 13 by 13 that flies straight for 30 ticks, falls after, and breaks on anything.
#[derive(Clone, Copy)]
pub struct Nut {
    pub pos: [W; 3],
    pub rot_y: i16,
    pub speed: S,
    vel_y: S,
    gravity: S,
    pub timer: i16,
    pub spin: i16,
    /// `AT_TYPE_PLAYER` instead of `AT_TYPE_ENEMY`: thrown back by the shield.
    pub reflected: bool,
    pub alive: bool,
    /// What the collision pass found for the next update.
    pub contact: NutContact,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum NutContact {
    #[default]
    None,
    /// The shield bounced it: the yaw of the shield matrix.
    Bounce(i16),
    /// It hit something else (Link's body, a scrub, a sword).
    Hit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NutStep { Inactive, Register, Impact }

impl Nut {
    pub const fn empty() -> Self {
        Self { pos: [W::ZERO; 3], rot_y: 0, speed: S::ZERO, vel_y: S::ZERO, gravity: S::ZERO, timer: 0, spin: 0, reflected: false, alive: false, contact: NutContact::None }
    }
    /// EnNutsball_Update registers its AC cylinder on the same ticks as AT.
    /// Its previous AC_HIT survives a talk freeze. AT_BOUNCED takes precedence.
    #[inline(always)]
    pub fn tick_items(&mut self, col: Option<&Col<'_>>, frozen: bool, hits: &mut crate::item_hits::ItemHits,
                      room: u8, slot: u8) -> NutStep {
        use crate::item_hits::{AcShape, DMG_DEFAULT};
        // Each pool slot lives for the entire pass. Even the first tick of
        // object loading moves before it can have an AC hit of its own.
        let owner = crate::actor_owner::ActorOwner { profile: 0x0193, slot, generation: u32::from(room) };
        if self.speed != S::ZERO && hits.take(owner).is_some() && self.contact == NutContact::None {
            self.contact = NutContact::Hit;
        }
        let step = self.update(col, frozen);
        if step == NutStep::Register {
            hits.register(AcShape { owner, element: 0, centre: self.pos.map(W::s16),
                radius: 13, height: 13, accepts: DMG_DEFAULT });
        }
        step
    }

    ovl! {
    /// EnNutsball_Init. Zero speed identifies WaitForObject until the first update.
    pub fn spawn(pos: [W; 3], rot_y: i16) -> Self {
        Self { pos, rot_y, alive: true, ..Self::empty() }
    }
    }
    ovl! {
    /// EnNutsball_Update skips movement and collision registration together during dialogue.
    pub fn update(&mut self, col: Option<&Col<'_>>, frozen: bool) -> NutStep {
        if !self.alive { return NutStep::Inactive; }
        if self.speed == S::ZERO {
            // The scrub's loaded object contains the nut. WaitForObject runs
            // even while frozen and moves once before Projectile can tick.
            self.speed = S::int(10);
            self.timer = 30;
        } else {
            if frozen { return NutStep::Inactive; }
            self.timer -= 1;
            if self.timer == 0 { self.gravity = -S::ONE; }
            self.spin = self.spin.wrapping_add(0x2AA8);
            let contact = core::mem::take(&mut self.contact);
            if let (NutContact::Bounce(yaw), false) = (contact, self.reflected) {
                self.reflected = true;
                self.rot_y = yaw.wrapping_add(0x8000u16 as i16);
                self.timer = 30;
            } else if contact != NutContact::None {
                // EffectSsHahen_SpawnBurst(play, impactPos (4 up), 6, 0, 7, 3, 15, HAHEN_OBJECT_DEFAULT, 10, NULL).
                crate::death_fx::burst([self.pos[0].0, self.pos[1].0 + 4 * 256, self.pos[2].0], 6 * 256, 7, 3, 15, 10);
                self.alive = false;
                return NutStep::Impact;
            } else if self.timer == -300 {
                self.alive = false;
                return NutStep::Inactive;
            }
        }
        let prev = self.pos;
        // `Actor_MoveXZGravity` (1.5), then the wall and floor of `Actor_UpdateBgCheckInfo(10, 13, 13)`.
        let vx = S((self.speed.0 * (sin(self.rot_y) >> 3)) >> 12);
        let vz = S((self.speed.0 * (cos(self.rot_y) >> 3)) >> 12);
        self.vel_y = (self.vel_y + self.gravity).max(S::int(-20));
        self.pos[0] += (vx * S::ratio(3, 2)).to_w();
        self.pos[1] += (self.vel_y * S::ratio(3, 2)).to_w();
        self.pos[2] += (vz * S::ratio(3, 2)).to_w();
        if let Some(col) = col {
            let mut wall = false;
            if let Some((hit, _)) = col.sph_vs_wall(self.pos.map(W::trunc), prev.map(W::trunc), 13, 10) {
                self.pos[0] = W::units(hit[0]);
                self.pos[2] = W::units(hit[2]);
                wall = true;
            }
            let ground = col.entity_floor(self.pos[0].trunc(), (prev[1] + W::units(50)).trunc(), self.pos[2].trunc())
                .map_or(false, |(floor, _)| self.pos[1] <= W::units(floor));
            if wall || ground {
                // Seen on the next update: the original's flags are set by this move and read by the next `EnNutsball_Projectile`.
                self.contact = NutContact::Hit;
            }
        }
        NutStep::Register
    }
    }
}

/// CollisionCheck_ATQuadVsACCyl. Only the closest AC receives this blade.
/// The bound already includes breakables. A blade never counts as a reflection.
#[inline(always)]
pub(crate) fn strike<'a>(quad: &crate::sword_collision::Quad, mut bound: nf::Sq,
                         scrubs: impl Iterator<Item=&'a mut Scrub>, nuts: &'a mut [Nut]) -> bool {
    use crate::sword_collision::cylinder_hit_distance;
    let mut body = None;
    let mut shot = None;
    for scrub in scrubs {
        let Some((radius, height)) = scrub.ac_cylinder() else { continue };
        if let Some(d) = cylinder_hit_distance(quad, scrub.pos.map(W::trunc), W::units(radius), W::units(height), bound) {
            bound = d;
            body = Some(&mut scrub.pending);
        }
    }
    for nut in nuts {
        if !nut.alive { continue; }
        if let Some(d) = cylinder_hit_distance(quad, nut.pos.map(W::trunc), W::units(13), W::units(13), bound) {
            bound = d;
            shot = Some(&mut nut.contact);
        }
    }
    if let Some(contact) = shot {
        let _ = crate::sword_collision::take_contact(); // COL_MATERIAL_NONE: no mark
        if *contact == NutContact::None { *contact = NutContact::Hit; }
    } else if let Some(pending) = body {
        if *pending == Strike::None { *pending = Strike::Other; }
    } else {
        return false;
    }
    true
}

ovl! {
/// `Math3D_CylVsCylOverlap` on two cylinders given by the bottom centre, radius and height (whole units).
pub(crate) fn cylinders_overlap(a: [W; 3], ar: i32, ah: i32, b: [W; 3], br: i32, bh: i32) -> bool {
    // Collider_UpdateCylinder stores each centre in Vec3s before overlap.
    // Rounding the delta instead changes edge hits, especially near zero.
    let [ax, ay, az] = a.map(|v| i32::from(v.s16()));
    let [bx, by, bz] = b.map(|v| i32::from(v.s16()));
    let (dx, dz) = (ax - bx, az - bz);
    let reach = ar + br;
    // Reject distant pairs before squaring a possible 65535-unit delta.
    dx.abs() <= reach && dz.abs() <= reach && dx * dx + dz * dz <= reach * reach
        && ay + ah >= by && by + bh >= ay
}
}

#[cfg(test)]
mod projectile_tests {
    use super::*;

    #[test]
    fn a_blade_makes_an_exposed_scrub_burrow_without_advancing_the_puzzle() {
        #[repr(align(4))]
        struct Aligned<const N: usize>([u8; N]);
        static SKM: Aligned<{ include_bytes!("../../data/actors/hintnuts.skm").len() }> =
            Aligned(*include_bytes!("../../data/actors/hintnuts.skm"));
        let skm = Skm::new(&SKM.0).unwrap();
        let entry = crate::actors::Entry { id: ACTOR_ID, params: 1, pos_x: 0, pos_y: 0,
            pos_z: 0, rot_x: 0, rot_y: 0, rot_z: 0 };
        let mut scrub = Scrub::new(1, &entry, &skm, 0x1000, 0x109b, false, 1).unwrap();
        let quad = [[-30, 6, -25], [30, 6, -25], [-30, 6, 25], [30, 6, 25]].map(|p| p.map(W::units));
        assert!(!strike(&quad, nf::Sq::MAX, core::iter::once(&mut scrub), &mut []));
        scrub.ac_on = true;
        scrub.height = 32;
        scrub.act = Act::Stand;
        assert!(strike(&quad, nf::Sq::MAX, core::iter::once(&mut scrub), &mut []));
        assert_eq!(scrub.pending, Strike::Other);
        let (mut counter, mut flower) = (0, CAT_ENEMY);
        let ctx = Context { player: [W::units(250), W::ZERO, W::ZERO], ..Context::default() };
        scrub.update(&skm, &ctx, &mut counter, &mut flower, None).unwrap();
        assert_eq!((scrub.act, counter, flower), (Act::Burrow, 0, CAT_ENEMY));
    }

    #[test]
    fn the_scrub_rooms_never_need_a_competing_torch_stand() {
        #[repr(align(4))]
        struct Aligned<const N: usize>([u8; N]);
        fn check<const N: usize>(data: &[u8; N]) {
            let aligned = Aligned(*data);
            let placements = crate::actors::Oact::new(&aligned.0).unwrap();
            assert!(placements.entries().iter().any(|e| e.id == ACTOR_ID));
            assert!(!placements.entries().iter().any(|e| e.id == 0x005E));
        }
        check(include_bytes!("../../data/scenes/ydan_room_1.oact"));
        check(include_bytes!("../../data/scenes/ydan_room_4.oact"));
        check(include_bytes!("../../data/scenes/ydan_room_9.oact"));
    }

    #[test]
    fn nearest_blade_hit_breaks_one_projectile_without_overriding_a_shield() {
        let quad = [[-30, 6, -25], [30, 6, -25], [-30, 6, 25], [30, 6, 25]].map(|p| p.map(W::units));
        let mut nuts = [Nut::spawn([W::ZERO; 3], 0), Nut::spawn([W::ZERO, W::ZERO, W::units(15)], 0)];
        assert!(!strike(&quad, nf::Sq::ZERO, core::iter::empty(), &mut nuts));
        assert!(strike(&quad, nf::Sq::MAX, core::iter::empty(), &mut nuts));
        assert_eq!(nuts[0].contact, NutContact::None);
        assert_eq!(nuts[1].contact, NutContact::Hit);
        nuts[1].contact = NutContact::Bounce(42);
        assert!(strike(&quad, nf::Sq::MAX, core::iter::empty(), &mut nuts));
        assert_eq!(nuts[1].contact, NutContact::Bounce(42));
        nuts[1].alive = false;
        assert!(strike(&quad, nf::Sq::MAX, core::iter::empty(), &mut nuts));
        assert_eq!(nuts[0].contact, NutContact::Hit);
    }

    #[test]
    fn a_seed_or_nut_burst_breaks_only_an_intercepted_scrub_projectile() {
        use crate::item_hits::{Attack, ItemHits, DMG_DEKU_NUT, DMG_SLINGSHOT};
        for dmg in [DMG_SLINGSHOT, DMG_DEKU_NUT] {
            for bounce in [false, true] {
                let mut hits = ItemHits::new();
                let mut nut = Nut::spawn([W::ZERO; 3], 0);
                let mut other = Nut::spawn([W::units(300), W::ZERO, W::ZERO], 0);
                assert_eq!(nut.tick_items(None, false, &mut hits, 9, 0), NutStep::Register);
                assert_eq!(other.tick_items(None, false, &mut hits, 9, 1), NutStep::Register);
                if bounce { nut.contact = NutContact::Bounce(0); }
                let mut attack = Attack { from: [0, 6, 55], to: [0, 6, -20], radius: 4, height: 0, dmg, damage: 1, tag: 0 };
                if dmg == DMG_DEKU_NUT {
                    attack.from = [0; 3]; attack.to = [0; 3]; attack.radius = 200; attack.height = 200;
                }
                assert!(hits.stage_at(attack));
                hits.end_tick();
                assert_eq!(hits.attack_result(0).map(|o| (o.profile, o.slot)), Some((0x193, 0)));
                assert_eq!(nut.tick_items(None, true, &mut hits, 9, 0), NutStep::Inactive);
                assert_eq!(other.tick_items(None, false, &mut hits, 9, 1), NutStep::Register);
                hits.end_tick();
                let expected = if bounce { NutStep::Register } else { NutStep::Impact };
                assert_eq!(nut.tick_items(None, false, &mut hits, 9, 0), expected);
                assert_eq!(nut.reflected, bounce);
                assert_eq!(nut.alive, bounce);
            }
        }
    }

    #[test]
    fn object_ready_moves_once_before_the_first_projectile_tick() {
        let mut nut = Nut::spawn([W::ZERO; 3], 0);
        assert_eq!(nut.update(None, false), NutStep::Register);
        assert_eq!((nut.timer, nut.spin), (30, 0));
        assert!((nut.pos[2].0 - 15 * 256).abs() <= 1);
        for _ in 0..29 { nut.update(None, false); }
        assert_eq!(nut.timer, 1);
        assert_eq!(nut.pos[1], W::ZERO);
        nut.update(None, false);
        assert_eq!(nut.timer, 0);
        assert_eq!(nut.pos[1].0, -384);
    }

    #[test]
    fn only_object_ready_updates_during_talk_then_resumes_the_queued_bounce() {
        let mut nut = Nut::spawn([W::ZERO; 3], 0);
        assert_eq!(nut.update(None, true), NutStep::Register);
        assert!(nut.pos[2] > W::ZERO);
        let first = nut.pos;
        nut.contact = NutContact::Bounce(0);
        for _ in 0..10 { assert_eq!(nut.update(None, true), NutStep::Inactive); }
        assert_eq!(nut.pos, first);
        assert_eq!(nut.contact, NutContact::Bounce(0));
        nut.update(None, false);
        assert!(nut.reflected);
        assert_eq!((nut.timer, nut.spin), (30, 0x2aa8));
        assert!(nut.pos[2] < first[2]);
    }

    #[test]
    fn timeout_despawns_silently_but_an_impact_breaks_once() {
        let mut nut = Nut::spawn([W::ZERO; 3], 0);
        nut.update(None, false);
        let mut hit = nut;
        nut.timer = -299;
        assert_eq!(nut.update(None, false), NutStep::Inactive);
        assert!(!nut.alive);
        hit.contact = NutContact::Hit;
        assert_eq!(hit.update(None, false), NutStep::Impact);
        assert!(!hit.alive);
        assert_eq!(hit.update(None, false), NutStep::Inactive);
    }
}

#[cfg(test)]
mod reflected_contact {
    use super::{cylinders_overlap, W};

    // Collider_UpdateCylinder assigns each world coordinate to the s16
    // position before Math3D_CylVsCylOverlapCenterDist compares the cylinders.
    #[test]
    fn fractional_negative_centres_can_touch_at_the_combined_radius() {
        let scrub = [W::units(-946), W::units(-1880), W::units(-767)];
        let mut nut = [W::units(-977), scrub[1], scrub[2]];
        nut[0].0 -= 192;
        assert!(cylinders_overlap(nut, 13, 13, scrub, 18, 37));
        nut[0].0 -= 64;
        assert!(!cylinders_overlap(nut, 13, 13, scrub, 18, 37));
    }

    #[test]
    fn round_centres_separately_before_testing_diagonal_separation() {
        let scrub = [W::units(-946), W::units(-1880), W::units(-767)];
        let nut = [W(-924 * 256 - 192), scrub[1], W(-745 * 256 - 192)];
        // Q8 separation is 21.25 on each axis, but integer cylinder centres
        // are 22 apart on each axis, outside radius 31.
        assert!(!cylinders_overlap(nut, 13, 13, scrub, 18, 37));
    }

    #[test]
    fn a_touch_at_the_base_includes_the_last_fractional_unit() {
        let scrub = [W::units(-946), W::units(-1880), W::units(-767)];
        let mut nut = [scrub[0], W(-1893 * 256 - 255), scrub[2]];
        assert!(cylinders_overlap(nut, 13, 13, scrub, 18, 37));
        nut[1].0 -= 1;
        assert!(!cylinders_overlap(nut, 13, 13, scrub, 18, 37));
    }
}
