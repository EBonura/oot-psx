//! Playable Link: the on-foot subset of `z_player.c` (child Link, no held
//! item, no Z-targeting), ported function by function.
//!
//! | z_player.c                                   | here                         |
//! |----------------------------------------------|------------------------------|
//! | `Player_UpdateCommon` (movement + bg check)  | [`Player::update`]           |
//! | `Player_ProcessControlStick`                 | [`Player::process_stick`]    |
//! | `Player_CalcSpeedAndYawFromControlStick`     | [`Player::speed_and_yaw`]    |
//! | `Player_ProcessSceneCollision` / `Actor_UpdateBgCheckInfo` / `func_8002E2AC` | [`Player::scene_collision`] |
//! | `func_8083AA10` (leaving the ground)         | [`Player::check_leave_ground`]|
//! | `Player_Action_Idle`                         | [`Player::action_idle`]      |
//! | `Player_Action_TurnInPlace`                  | [`Player::action_turn`]      |
//! | `Player_Action_80842180` (run)               | [`Player::action_run`]       |
//! | `Player_Action_8084411C` (midair / landing)  | [`Player::action_fall`]      |
//! | `Player_Action_Roll`                         | [`Player::action_roll`]      |
//! | `Player_Action_Talk`                         | [`Player::action_talk`]      |
//! | `func_80841EE4` / `func_8084029C` (run cycle)| [`Player::run_anim`]         |
//! | `Player_UpdateShapeYaw`                      | end of [`Player::update`]    |
//! | ledge classification / `Player_ActionHandler_12` / catch / `Action_80845668`, `8084BBE4`, `8084BDFC` | [`ledge`] (Player-action partition) |
//!
//! Fixed-point conventions (see `fixed.rs`): positions Q8, speeds Q12, angles
//! s16 binang. One call to [`Player::update`] is one 20 Hz game tick.
//!
//! Targeting and strafing use `player_focus`, water uses `swim`, and fall
//! damage is applied by `player_hit`. The free walk/run gait uses both
//! stance clips. The uphill and downhill walk substitutes are still absent.

#[path="player_focus.rs"]
pub mod focus;
#[path="player_ledge.rs"]
pub mod ledge;
#[path="player_climb.rs"]
pub mod climb;
#[path="player_push.rs"]
pub mod push;
#[path="player_stance.rs"]
pub mod stance;
#[path="player_swim.rs"]
pub mod swim;
#[path="player_dive.rs"]
pub mod dive;
#[path="player_hop.rs"]
mod hop;
#[path="player_slope.rs"]
mod slope;
#[path="player_start.rs"]
pub mod start;

use psx_math::Wide;
use crate::bind;
use psx_pad::{button, PadState};

use crate::collision::{Col, BGCHECK_Y_MIN};
use crate::fixed::{self, ONE, UPDATE_SCALE};
use crate::skeleton::Skm;

// ── Animation indices in `link.skm` (extractor `want` order, skm.rs) ────────
pub const ANIM_IDLE: u8 = 0;
pub const ANIM_WALK: u8 = 1;
pub const ANIM_RUN: u8 = 2;
pub const ANIM_TURN: u8 = 6;
pub const ANIM_WALK_END_L: u8 = 7;
pub const ANIM_WALK_END_R: u8 = 8;
pub const ANIM_LANDING_WAIT: u8 = 9;
pub const ANIM_LANDING: u8 = 10;
pub const ANIM_SHORT_LANDING: u8 = 11;
pub const ANIM_ROLL: u8 = 12;
pub const ANIM_TALK: u8 = 13;
pub const ANIM_TALK_WAIT: u8 = 14;
pub const ANIM_HIP_DOWN: u8 = 15;
pub const ANIM_JUMP: u8 = 16;
pub const ANIM_RUN_JUMP: u8 = 17;
pub const ANIM_RUN_JUMP_END: u8 = 18;
pub const ANIM_TUNNEL_START: u8 = 19;
pub const ANIM_TUNNEL_END: u8 = 20;
/// `gPlayerAnim_sude_nwait`, the cutscene idle (`func_808515A4`), baked every fifth frame (the body bank's `want` list, oot-extract skm.rs).
pub const ANIM_NWAIT: u8 = 25;
/// `gPlayerAnim_link_demo_furimuki`, the cutscene turn to look back (`PLAYER_CSACTION_9`), baked every fourth of its 80 frames.
pub const ANIM_FURIMUKI: u8 = 24;
/// The idle fidgets of the body bank (`sFidgetAnimations[type][1]`): look around (`FIDGET_LOOK_AROUND`), stretch (`FIDGET_STRETCH_*`),
/// tunic (`FIDGET_ADJUST_TUNIC`), foot tap (`FIDGET_TAP_FEET`), and the critical-health start and loop.
pub const FIDGET_LOOK: u8 = 29;
pub const FIDGET_STRETCH: u8 = 30;
pub const FIDGET_TUNIC: u8 = 31;
pub const FIDGET_TAP: u8 = 32;
pub const FIDGET_HEAT1: u8 = 33;
pub const FIDGET_HEAT2: u8 = 34;

// ── `sBootData[PLAYER_BOOTS_KOKIRI_CHILD]` (z_player_lib.c) + Player_SetBootData ──
/// `REG(19)`: run acceleration per tick (2.0).
const ACCEL: i32 = 2 * ONE;
/// `REG(27)`: run yaw step (2000 binang, scaled x1.5 by Math_ScaledStepToS).
const RUN_YAW_STEP: i16 = 2000;
/// `REG(35)` / `REG(36)` / `REG(37)` / `REG(38)`: run-cycle rates (child column).
const REG35: i32 = (500 * ONE) / 1000;
const REG36: i32 = (400 * ONE) / 1000;
const REG37: i32 = (800 * ONE) / 1000;
const REG38: i32 = (400 * ONE) / 1000;
/// `REG(48)`: speed above which the run pose takes over (3.7).
const RUN_ANIM_SPEED: i32 = (370 * ONE) / 100;
/// `R_DECELERATE_RATE` (8.0).
pub(crate) const DECELERATE_RATE: i32 = 8 * ONE;
/// `R_RUN_SPEED_LIMIT` (5.5) -- outdoors; `Player_SetBootData` drops it to 5.0
/// in ROOM_TYPE_INDOORS rooms.
const RUN_SPEED_LIMIT: i32 = (550 * ONE) / 100;
/// `R_RUN_SPEED_LIMIT` in a `ROOM_TYPE_INDOORS` room (500: 5.0).
const RUN_SPEED_LIMIT_INDOORS: i32 = 5 * ONE;

/// Native absolute wall angle * 0.00008f, represented in Q12.
/// Even u16::MAX times 32768 fits i32; actual absolute i16 angles are <=32768.
#[inline(always)]
fn wall_speed_scale(yaw_abs: u16) -> i32 {
    (i32::from(yaw_abs) * 32768) / 100000
}

/// `REG(68)`: gravity per tick (-1.0).
const GRAVITY: i32 = -ONE;
/// `Player.actor.minVelocityY` (FRAMERATE_CONST(-20, -24)).
const MIN_VEL_Y: i32 = -20 * ONE;
/// `IREG(66..69)`: auto-jump launch speed table (child column).
const IREG66: i32 = (540 * ONE) / 100;
const IREG67: i32 = (750 * ONE) / 100;
const IREG68: i32 = (125 * ONE) / 100;
const IREG69: i32 = 400;

// ── `sAgeProperties[1]` (child) ──
/// `Player_GetHeight` for child Link (z_actor.c).
pub const HEIGHT: i32 = 44;
/// Native child `ceilingCheckHeight` (crawling uses30).
const CEILING_CHECK_HEIGHT: i32 = 40;
/// `wallCheckRadius`.
const WALL_CHECK_RADIUS: i32 = 14;
/// `Player_ProcessSceneCollision` wall check height.
const WALL_CHECK_HEIGHT: i32 = 26;
/// `unk_34`: the drop height below which leaving a ledge does not try to grab
/// it (`70 * 11/17`).
const LEDGE_GRAB_MIN_DROP: i32 = 45;

/// `sSkeletonBaseTransl` (z_player.c10645), independent of clip and frame.
const LEDGE_BASE_ROOT: [i32; 3] = [-57, 3377, 0];
/// N64 stick magnitude cap (`Lib_GetControlStickData`).
const STICK_MAX: i32 = 60;
/// Control-stick magnitude below which no direction is recorded
/// (`Player_ProcessControlStick`).
const STICK_DIR_MIN: i32 = 55;
/// `PLAYER_STICK_DIR_*`.
const STICK_DIR_NONE: i8 = -1;
const STICK_DIR_FORWARD: i8 = 0;
const STICK_DIR_BACKWARD:i8=2;

/// `SPEED_MODE_*` of `Player_GetMovementSpeedAndYaw`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SpeedMode {
    Linear,
    Curved,
}

/// Which `Player_Action_*` is running.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Idle,
    TurnInPlace,
    Run,
    Fall,
    Roll,
    Talk,
    CrawlEnter,
    Crawl,
    CrawlExit,
    /// `Player_Action_80845668` with the 100/150 step-up clips (grounded ledge).
    LedgeStep,
    /// `Player_Action_80845668` with `250jump_start` (high ledge, auto jump).
    LedgeJump,
    /// `Player_Action_8084BBE4`: hanging from a ledge.
    LedgeHang,
    /// `Player_Action_8084BDFC`: climbing up from a hang.
    LedgeClimb,
    /// `Player_Action_8084BF1C`: on a vine, one animation per hand-over-hand step.
    Climb,
    /// `Player_Action_8084C5F8`: stepping off a vine at the top or the foot.
    ClimbEnd,
    /// `Player_Action_8084B78C`: holding a pushable block, waiting for the stick.
    PushWait,
    /// `Player_Action_8084B898`: pushing it.
    Push,
    /// `Player_Action_8084B9E4`: pulling it.
    Pull,
    /// Letting go of it (the `push_wait_end` clip).
    PushEnd,
    Sword,
    Guard,
    GuardEnter,
    Hurt,
    /// Scripted native cue motion owns lower animation through its admitted actor.
    Cutscene,
    /// `Player_Action_8084D610` / `8084D84C`: swimming on the surface (see [`swim`]). Last: the journeys read the action number.
    Swim,
    /// `Player_Action_8084411C` with the `D_80853D4C` clips: the Z-target backflip and side hops (see [`hop`]).
    Hop,
    /// `Player_Action_SlideOnSlope`: sliding down a steep slope (`FLOOR_EFFECT_1`), then its `slope_slip_end` clip (see [`slope`]).
    Slide,
}

/// [`Player::a_idle`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AIdle {
    None,
    PutAway,
    Navi,
}

/// [`Player::a_label`]: the HUD's `ActionLabel` as numbers (`main.rs` checks them).
pub mod label {
    pub const NONE: u8 = 0;
    pub const GRAB: u8 = 7;
    pub const ATTACK: u8 = 9;
    pub const JUMP: u8 = 10;
    pub const PUT_AWAY: u8 = 11;
    pub const CLIMB: u8 = 12;
    pub const DOWN: u8 = 14;
    /// Then 1, 2 and 3: how much further a dive can go.
    pub const DIVE: u8 = 15;
}

/// One tick of controller input, in N64 terms.
#[derive(Clone, Copy, Default)]
pub struct Input {
    /// Stick, N64 units (+X right, +Y up), magnitude <= 60.
    pub stick_x: i32,
    pub stick_y: i32,
    /// A pressed this tick (`press.button & BTN_A`).
    pub a_press: bool,
    /// B pressed this tick. A swimmer can use it to speed the stroke even with no sword.
    pub b_press: bool,
    /// A held (`cur.button & BTN_A`): releases a ledge hang.
    pub a_held: bool, /* C-up (R2) pressed this tick: Navi's hint (`Player_ActionHandler_Talk`). */ pub c_up_press: bool, /* The jump button pressed this tick (`bind::JUMP`). */ pub jump_press: bool,
}

/// One axis of a centred PS1 stick (-128..127) in N64 stick units: 70 at a full push. One body for both axes.
#[inline(never)]
fn stick_axis(v: i16) -> i32 {
    (v as i32 * 70) / 127
}

impl Input {
    /// Map a PS1 pad to the N64 stick. The DualShock stick spans -128..127; the
    /// N64 stick reads roughly +-70 on an axis before `Lib_GetControlStickData`
    /// caps the magnitude at 60, so a full PS1 deflection lands past the cap
    /// like a full N64 push does. The D-pad stands in for a full deflection.
    #[inline(never)] // once a frame; inlined at seven sites
    pub fn from_pad(state: &PadState, prev: &PadState) -> Input {
        let mut x = 0i32;
        let mut y = 0i32;
        if state.mode.has_sticks() {
            let (lx, ly) = state.sticks.left_centered();
            x = stick_axis(lx);
            y = -stick_axis(ly); // PS1 stick up is negative; N64 up is positive
        }
        let b = state.buttons;
        if b.is_held(bind::STICK_UP) {
            y = STICK_MAX;
        }
        if b.is_held(bind::STICK_DOWN) {
            y = -STICK_MAX;
        }
        if b.is_held(bind::STICK_LEFT) {
            x = -STICK_MAX;
        }
        if b.is_held(bind::STICK_RIGHT) {
            x = STICK_MAX;
        }
        let pressed = b.bits() & !prev.buttons.bits();
        Input {
            stick_x: x,
            stick_y: y,
            b_press: pressed & bind::B != 0,
            a_press: pressed & bind::A != 0,
            a_held: b.is_held(bind::A), c_up_press: pressed & bind::C_UP != 0, jump_press: pressed & bind::JUMP != 0,
        }
    }
}

/// `LinkAnimation_*`: a frame cursor over one SKM animation. Frames advance by
/// `playSpeed * R_UPDATE_RATE * 0.5` per tick (the anims are authored at 30
/// fps and the game ticks at 20), exactly as `SkelAnime_LoopFull` /
/// `SkelAnime_Once` do.
#[derive(Clone, Copy)]
pub struct AnimPlayer {
    pub anim: u8,
    /// Current frame, Q12.
    pub frame: i32,
    /// Frames per 30 fps frame, Q12 (1.0 = normal speed).
    pub play_speed: i32,
    /// Last frame of a once-through animation, Q12 (`endFrame`).
    pub end_frame: i32,
    /// `animLength` (frame count) in Q12.
    pub length: i32,
    pub looping: bool,
    /// `morphTable` of a negative morph (`LinkAnimation_Change` with morph frames below 0): the clip and Q12 frame Link stood in
    /// when the clip changed, frozen, which the pose blends out of by [`Self::morph_weight`].
    /// During a walk/run blend both cursors advance together instead.
    pub morph_anim: u8,
    pub morph_frame: i32,
    /// `morphWeight`, Q12: the share of the secondary pose (0: none).
    pub morph_weight: i32,
}

impl AnimPlayer {
    pub const fn new() -> Self {
        AnimPlayer {
            anim: ANIM_IDLE,
            frame: 0,
            play_speed: ONE,
            end_frame: 0,
            length: ONE,
            looping: true,
            morph_anim: ANIM_IDLE,
            morph_frame: 0,
            morph_weight: 0,
        }
    }

    fn frames(skm: &Skm, anim: u8) -> i32 {
        skm.anims()
            .get(anim as usize)
            .map(|a| a.frame_count as i32)
            .unwrap_or(1)
            .max(1)
    }

    /// `Player_AnimPlayLoop` / `Player_AnimChangeLoopMorph`: loop from frame 0.
    pub fn play_loop(&mut self, skm: &Skm, anim: u8) {
        self.play_loop_speed(skm, anim, ONE);
    }

    pub fn play_loop_speed(&mut self, skm: &Skm, anim: u8, speed: i32) {
        self.morph_weight = 0;
        self.anim = anim;
        self.frame = 0;
        self.play_speed = speed;
        self.length = Self::frames(skm, anim) << 12;
        self.end_frame = self.length - ONE;
        self.looping = true;
    }

    /// `Player_AnimPlayOnce` / `LinkAnimation_PlayOnceSetSpeed`: play from 0 to
    /// the last frame and hold.
    pub fn play_once(&mut self, skm: &Skm, anim: u8) {
        self.play_once_speed(skm, anim, ONE);
    }

    #[inline(never)] // nine inlined sites (animation changes, not per frame)
    pub fn play_once_speed(&mut self, skm: &Skm, anim: u8, speed: i32) {
        self.morph_weight = 0;
        self.anim = anim;
        self.frame = 0;
        self.play_speed = speed;
        self.length = Self::frames(skm, anim) << 12;
        self.end_frame = self.length - ONE;
        self.looping = false;
    }

    /// `LinkAnimation_Change(anim, speed, 0, last, ONCE, -6)` (`Player_AnimChangeOnceMorph`, `Player_ChooseNextIdleAnim`): the clip
    /// starts at once and the pose it replaces, frozen, fades out of it over six frames (four updates).
    #[inline(never)]
    pub fn play_once_morph(&mut self, skm: &Skm, anim: u8, speed: i32) {
        let from = (self.anim, self.frame);
        self.play_once_speed(skm, anim, speed);
        self.morph_out_of(from);
    }

    /// `LinkAnimation_Change(anim, 1.0, 0, 0, LOOP, -6)` (`Player_AnimChangeLoopMorph`, `Player_SetupTurnInPlace`).
    #[inline(never)]
    pub fn play_loop_morph(&mut self, skm: &Skm, anim: u8) {
        let from = (self.anim, self.frame);
        self.play_loop(skm, anim);
        self.morph_out_of(from);
    }

    /// The morph `LinkAnimation_Change` starts when the clip or the start frame (0) differs from the one playing.
    fn morph_out_of(&mut self, (anim, frame): (u8, i32)) {
        if anim != self.anim || frame != 0 {
            (self.morph_anim, self.morph_frame, self.morph_weight) = (anim, frame, ONE);
        }
    }

    /// `LinkAnimation_Change(anim, 1.0, 0, end, ONCE)` with an explicit end frame
    /// (frames): the falling pose is `landing` held on frame 0.
    pub fn play_once_to(&mut self, skm: &Skm, anim: u8, end_frame: i32) {
        self.play_once(skm, anim);
        self.end_frame = end_frame << 12;
    }

    /// Jump the cursor to an absolute frame (Q12) without changing the clip
    /// (`LinkAnimation_LoadToJoint` on a hand-driven cycle).
    pub fn set_frame(&mut self, frame_q12: i32) {
        self.frame = frame_q12;
    }

    /// `LinkAnimation_Update`: advance; returns true when a once-through
    /// animation reaches its end frame (`SkelAnime_Once`).
    #[inline(never)]
    pub fn update(&mut self) -> bool {
        // LinkAnimation_AnimateFrame: `morphWeight -= morphRate * 1.5` each update, the -6 morphs' rate 1/6 (all the port plays).
        self.morph_weight = (self.morph_weight - ONE / 4).max(0);
        let step = fixed::mul(self.play_speed, UPDATE_SCALE);
        if self.looping {
            self.frame += step;
            while self.frame >= self.length {
                self.frame -= self.length;
            }
            while self.frame < 0 {
                self.frame += self.length;
            }
            false
        } else {
            if self.frame == self.end_frame {
                return true;
            }
            if step == 0 {
                return false;
            }
            let next = self.frame + step;
            if (step > 0 && next >= self.end_frame) || (step < 0 && next <= self.end_frame) {
                self.frame = self.end_frame;
                return true;
            }
            self.frame = next;
            false
        }
    }

    /// Current frame as an integer.
    #[inline]
    pub fn cur_frame(&self) -> i32 {
        self.frame >> 12
    }
}

/// An interaction the world offered Link this tick (`Actor_OfferTalk`).
#[derive(Clone, Copy)]
pub struct TalkOffer {
    /// Caller's handle for the actor (index into its actor table).
    pub actor: u16,
    /// The actor's `textId`.
    pub text_id: u16,
    /// `xzDistToPlayer` (units), for the closest-wins rule.
    pub xz_dist: i32,
    /// `actor.category == ACTORCAT_NPC` (Link plays the talk animation).
    pub npc: bool,
    /// `ACTOR_FLAG_TALK_OFFER_AUTO_ACCEPTED`: the talk starts without A (scrubs and many field NPCs in the original).
    pub auto: bool,
}

/// What the world should do after a tick (things `z_player.c` triggers through
/// PlayState that live outside the player here).
#[derive(Clone, Copy, Default)]
pub struct Events {
    /// A defense action was actually selected with an object in hand.
    /// The Lift owner must detach it in the same update.
    #[cfg(feature="moving-guard")]
    pub detach_carried: bool,
    /// Link accepted a talk offer: `(actor handle, textId)`. The caller opens
    /// the textbox and calls [`Player::end_talk`] when it closes.
    pub talk: Option<(u16, u16)>,
    /// Link stood on an exit poly: the entrance index the scene maps it to
    /// (`Player_HandleExitsAndVoids` -> `play->nextEntranceIndex`).
    pub exit: Option<u16>,
    /// The exit poly is a floor conveyor: `sConveyorYaw`, the way `func_80838E70` walks him out instead of his own facing.
    pub exit_yaw: Option<i16>,
    /// Link touched down this tick (`BGCHECKFLAG_GROUND_TOUCH`).
    pub landed: bool,
    pub body_hurt: bool,
    /// A landing that hurts (`func_80843E64`): 1 for a fall of 400 to 799 units, 2 for a longer one (`D_80854600`'s index + 1).
    /// The caller inflicts the damage and requests the quake. 3: a roll ended against a wall ([`bonk`]), no damage, its own quake.
    /// 4: a safe fall over 200 units, rumble only.
    pub fall_impact: u8,
}

/// Ledge handling for this tick. `Some` only where native ledge climbing is
/// owned (Kokiri Forest). `bank` is the late clip bank in the shared slot (absent
/// while the hurt clips hold it) and `bank_free` its weapon variant; it serves
/// the climb only when that variant matches the weapon in hand (`in_hand`).
/// Otherwise a classified climb waits for the caller to admit it (`ledge_wanted`).
/// `leased`: the caller bound the ledge roots to this tick's code lease. It does so
/// only while Link touches a wall or a climb is classified or running, so ticks
/// without ledge activity pay no lease cost; a first wall contact is classified
/// one tick later, with the contact the previous tick left behind.
#[derive(Clone, Copy)]
pub struct LedgeTick<'a> {
    pub bank: Option<&'a Skm<'a>>,
    pub bank_free: bool,
    pub in_hand: bool,
    pub leased: bool,
}
impl<'a> LedgeTick<'a> {
    #[inline(always)]
    fn usable(self) -> Option<&'a Skm<'a>> {
        self.bank.filter(|_| self.bank_free != self.in_hand)
    }
}

pub struct Player {
    /// `actor.world.pos`, Q8.
    pub pos: [i32; 3],
    /// Previous collision-check pass's OC displacement, Q8 (Actor_UpdatePos).
    oc_displacement: [i32; 2],
    /// `actor.prevPos`, Q8.
    prev_pos: [i32; 3],
    /// `this->yaw` (movement direction).
    pub yaw: i16,
    /// `actor.shape.rot.y` (the model's facing).
    pub shape_yaw: i16,
    /// `this->speedXZ`, Q12.
    pub speed_xz: i32,
    /// `actor.velocity.y`, Q12.
    pub vel_y: i32,
    /// `actor.gravity`, Q12.
    gravity: i32,
    pub action: Action,
    /// `av2.actionVar2`.
    av2: i32,
    /// `PLAYER_STATE1_18` of the fall in progress: it began as an auto-jump (func_80838940). The game clears it once the fall is over.
    pub jumped: bool, /* Modern: no launch off an edge, the jump button launches (`manual_jump`). Classic: the reverse. Not Link's own: the game loop writes it after every play poll from the scheme in force (`padtap::in_force`), so a Link rebuilt by a scene change has it on his first tick. */ pub manual: bool,
    /// `this->turnRate`.
    turn_rate: i16,
    /// `stateFlags2 & PLAYER_STATE2_5` for this tick (shape yaw follows yaw).
    shape_follows_yaw: bool,
    /// Mode 14 owns the movement target this tick, before normal steering.
    slow_arrival: bool,
    /// `Player_Action_Roll` `av2.bonked`.
    bonked: bool,

    // ── bg check (`actor.bgCheckFlags` + friends) ──
    pub on_ground: bool,
    ground_touch: bool,
    ground_leave: bool,
    /// `BGCHECKFLAG_WALL`.
    pub touching_wall: bool,
    /// `BGCHECKFLAG_PLAYER_WALL_INTERACT`.
    wall_interact: bool,
    wall_yaw: i16,
    pub wall_poly: Option<u16>,
    /// Copied BG identity; its polygon belongs to its dynamic COL, never static COL.
    pub background_wall: Option<crate::dyna_owners::WallHit>,
    /// `actor.floorHeight` (units) and `actor.floorPoly`.
    pub floor_y: i32,
    pub floor_poly: Option<u16>,
    pub background_floor: Option<crate::dyna_owners::FloorHit>,
    /// `sYDistToFloor`.
    ydist_to_floor: i32,
    /// `this->fallStartHeight` / `this->fallDistance` (units).
    fall_start_height: i32,
    pub fall_distance: i32,
    /// `this->unk_880`: the run speed cap (lowered while pushing into a wall).
    speed_cap: i32,
    /// `play->roomCtx.curRoom.type == ROOM_TYPE_INDOORS` (the room behaviour of the room he is in): `Player_SetBootData` lowers
    /// `R_RUN_SPEED_LIMIT` to 5.0 and `Player_ActionHandler_10` refuses the hops and the jump slash. Set at each arrival.
    pub indoors: bool,
    /// `play->roomCtx.curRoom.environmentType` of the room he is in (the fidget `Player_ChooseNextIdleAnim` falls back on). Set at each arrival.
    pub environment: u8,
    /// Set by the caller before each tick: `Health_IsCritical()`, and Link holds a carried actor (`PLAYER_STATE1_CARRYING_ACTOR`).
    pub health_critical: bool,
    pub carrying: bool,
    /// `this->idleType`: 0 and 1 alternate the default idle with a fidget, -1 (`PLAYER_IDLE_CRIT_HEALTH`) while health is critical.
    idle_type: i8,
    /// `Rand_ZeroOne`'s seed for the fidget pick (`Rand_Next`'s LCG).
    fidget_seed: u32,
    /// `this->floorPitch`.
    floor_pitch: i16,
    /// `sWorldYawToTouchedWall`.
    world_yaw_to_wall: u16,

    // ── ledge climb (`ledgeClimbType`, `ledgeClimbDelayTimer`, `yDistToLedge`) ──
    ledge_type: u8,
    ledge_delay: u8,
    /// `yDistToLedge`, Q8.
    ledge_height: i32,
    /// `distToInteractWall`, Q8.
    ledge_wall_distance: i32,
    /// The pose comes from the late ledge bank (hanging / step-up clips).
    ledge_bank_pose: bool,
    /// `actor.shape.yOffset * actor.scale`, world Q8.
    ledge_y_offset: i32,
    /// Previous animation root (`skelAnime.baseTransl` frame of reference).
    ledge_base_root: [i32; 3],
    /// The wall in contact is a climbable one (`WALL_FLAG_1`) and tall enough.
    climb_ready: bool,
    /// Free-climb surface and PLAYER_STATE2_12 share one byte during a climb.
    climb_flags: u8,
    /// The wall poly in contact has `WALL_FLAG_6` (wall type 7, a pushable block's face).
    touch_push_wall: bool,
    /// The block held by a push action (`unk_3C4`; `None` for a static wall).
    push_wall: Option<crate::dyna_owners::WallHit>,
    push_speed: i32,

    // ── water (`depthInWater`, `PLAYER_STATE1_27`) ──
    /// `actor.depthInWater`, Q8 ([`swim::NO_WATER`] outside every water box).
    water_depth: i32,
    /// The room whose water boxes apply (`roomCtx.curRoom.num`), set by the scene driver (0x3E: none, the scene has no swimming yet).
    pub water_room: u8,
    /// `PLAYER_STATE1_27`: swimming.
    swimming: bool,
    /// Requested locked swim clip for this tick. Zero means free swimming.
    swim_clip: u8,
    /// The camera setting the camera is asked for this tick (0: none): the water box's while Link is in it and off the ground, the floor's
    /// while he stands on it (`Camera_UpdateWater`, `Camera_GetBgCamIndex`). See [`swim`].
    cam_request: u16,
    /// The last floor setting the camera has data for (what comes back when Link leaves the water), and whether the water setting is on.
    cam_before: u16,
    cam_in_water: bool,

    // ── control stick (`Player_ProcessControlStick`) ──
    stick_mag: i32,
    stick_angle: i16,
    /// The stick's direction in the world (the camera's input yaw plus `stick_angle`), as `Player_GetMovementSpeedAndYaw`'s yaw.
    stick_world_yaw: i16,
    stick_dirs: [i8; 4],
    /// `controlStickSpinAngles`: the stick's angle in 128ths of a turn per sample, -1 inside the dead zone.
    stick_spin: [i8; 4],
    /// The landing clip of the hop in the air (`Action::Hop`), and the stick direction that started it (`actionVar1`: 1 left, 2 back, 3 right).
    hop_end: u8,
    hop_dir: i8,
    hop_fresh: bool,
    /// A hostile actor is locked on this tick (`Player_CheckHostileLockOn`), as the melee tick reported it.
    pub(crate) hostile_lock: bool,
    pub(crate) guard_items: crate::shield_guard::ItemUse,
    stick_idx: usize,
    a_press: bool, c_up_press: bool, /* `naviTextId` from Navi's last tick (0: no hint), set by the caller before the tick. */ pub navi_text: u16,
    /* `naviTextId` was negative and outside 0x2XX: Link talks to Navi at once (`forceTalkToNavi`, Player_ActionHandler_Talk). */ pub navi_forced: bool,
    /// What the A button says for Link's own state (`Player_UpdateInterface`): a [`label`] value, for the HUD where nothing else offers itself.
    pub a_label: u8,
    /// The sword or the Deku Stick is in his hand (`heldItemAction >= PLAYER_IA_SWORD_MASTER`).
    pub(crate) holds_item: bool,
    /// `putAwayCooldownTimer`: ticks before "Put Away" shows and works.
    put_away_wait: u8,
    /// Navi is out with nothing to hover over (`PLAYER_STATE2_NAVI_ACTIVE`, `naviHoverActor == NULL`), from the caller's last tick.
    pub navi_out: bool,
    /// What A did where it rolls nobody (`Player_ActionHandler_Roll`): the held item goes away, or Navi comes or goes.
    pub a_idle: AIdle,

    // ── animation ──
    pub anim: AnimPlayer,
    focus: focus::State,
    crawl_root: [i32; 3],
    crawl_base_xz: [i16; 2],
    crawl_adjust_start: bool,
    crawl_anim_movement: bool, crawl_eye_phase: u16, // `Camera_Subj4` eyeLerpPhase, advances while he crawls
    pub crawl_offer: bool,
    /// `this->unk_868`: the walk/run cycle phase, Q12 frames in [0, 29).
    run_cycle: i32,
    /// `this->unk_864`: walk->run start blend, Q12.
    run_blend: i32,
    /// The walk cycle passed a foot-down point this tick (read once with [`Player::take_step`]).
    step_event: bool,

    // ── talking ──
    /// `this->talkActor` offered this tick.
    talk_offer: Option<TalkOffer>,
    /// The actor Link is talking to (`Player_Action_Talk`).
    talk_actor: Option<u16>,
    /// The message box closed: leave `Talk` next tick.
    talk_closing: bool,
    textbox_btn_cooldown: u8,
    /// Whether the talk partner is an NPC (`ACTORCAT_NPC`: talk anim) or not
    /// (a sign: idle pose).
    talk_npc: bool,
    body: crate::player_body::Body,
    /// Actor.focus.pos from original gameplay HEAD draw; owned numeric data.
    pub attention_focus:[i32;3],
    /// `bodyPartsPos[PLAYER_BODYPART_WAIST]` (Q8) from the last draw (`Camera_Unique1` reads it).
    pub waist:[i32;3],
    /// `modelAnimType`: the animation type the held item selects (see [`stance`]); picks the locomotion clips.
    anim_type: u8,
    /// The steep slopes (see [`slope`]): `pushedSpeed` (Q12) and `pushedYaw`, this tick's `actor.velocity` x/z (Q12, the push included),
    /// the floor's `SurfaceType_GetFloorEffect` and normal (`None`: no floor) and `av1.facingUpSlope`.
    pushed_speed: i32,
    pushed_yaw: i16,
    vel_xz: [i32; 2],
    floor_effect: u8,
    floor_normal: Option<[i16; 3]>,
    slope_up: bool,
    /// `sFloorType` (`SurfaceType_GetFloorType` of his floor).
    floor_type: u8,
    /// `av2.fallDamageStunTimer` of Player_Action_Idle, kept apart from [`Self::av2`] (callers set the action directly).
    fall_stun: u8,
    /// Native held landing pose changes jointTable[0].y only.
    pub landing_model_y: i8,
}

impl Player {
    /// Gameplay draw uses integer actor origin and SKEL_SCALE_DEFAULT=100
    /// (room::limb_xf). Pose translations already include child root scale,
    /// chest/crawl root translation and rotation; do not add root Y again.
    /// Native enum ROOT=1 maps to cooked index0, hence feet5/8 and head10.
    /// Portrait scale/ratio draws never publish this gameplay snapshot.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    pub fn record_body_draw(&mut self,pose:&crate::skeleton::Pose,origin:[i32;3]) {
        if pose.num_limbs as usize<=10 {return;}
        use crate::nf::W;
        self.body.record_draw([W::centi(origin[1],pose.pos[5][1]),W::centi(origin[1],pose.pos[8][1])],
            W::centi(origin[1],pose.pos[10][1]));
        // From his exact position, not the whole-unit draw origin: the camera compares it with that position, and in a hang the
        // waist sits under a unit away, so the origin's dropped fraction would turn its direction.
        let centi_q8=|c:i32| c*64/25;
        self.waist=[self.pos[0]+centi_q8(pose.pos[1][0]),self.pos[1]+self.ledge_y_offset+centi_q8(pose.pos[1][1]),self.pos[2]+centi_q8(pose.pos[1][2])];

        // z_player_lib.c1872, sPlayerFocusOffsetFromHead={1100,-700,0}.
        let offset=pose.rot[10].transform(psx_gte::math::Vec3I16::new(1100,-700,0));
        self.attention_focus=[W::centi(origin[0],pose.pos[10][0]+offset[0]).0,
            W::centi(origin[1],pose.pos[10][1]+offset[1]).0,
            W::centi(origin[2],pose.pos[10][2]+offset[2]).0];
    }
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    pub fn publish_body(&mut self,state:crate::player_body::State) {
        self.body.publish(self.pos,self.prev_pos,state);
    }
    pub fn body_cylinder(&self)->crate::player_body::Cylinder {self.body.cylinder()}
    pub(crate) fn attention_backward(&self)->bool{self.stick_dirs[self.stick_idx]==STICK_DIR_BACKWARD}

    /// CollisionCheck_OC queues a displacement for next Actor_UpdatePos.
    pub fn queue_oc_displacement(&mut self, displacement: [i32; 2]) {
        self.oc_displacement[0] += displacement[0];
        self.oc_displacement[1] += displacement[1];
    }

    /// Spawn at `pos` (units) facing `yaw`, in the idle action
    /// (`Player_StartMode_Idle` without the entrance-walk timer).
    pub fn new(pos: [i32; 3], yaw: i16) -> Self {
        let p = [pos[0] << 8, pos[1] << 8, pos[2] << 8];
        Player {
            pos: p,
            oc_displacement: [0; 2],
            prev_pos: p,
            yaw,
            shape_yaw: yaw,
            speed_xz: 0,
            vel_y: 0,
            gravity: GRAVITY,
            action: Action::Idle,
            av2: 0,
            jumped: false, manual: false,
            turn_rate: 0,
            shape_follows_yaw: false,
            slow_arrival: false,
            bonked: false,
            on_ground: false,
            ground_touch: false,
            ground_leave: false,
            touching_wall: false,
            wall_interact: false,
            wall_yaw: 0,
            wall_poly: None,
            background_wall: None,
            floor_y: BGCHECK_Y_MIN,
            floor_poly: None,
            background_floor: None,
            ydist_to_floor: 0,
            fall_start_height: pos[1],
            fall_distance: 0,
            speed_cap: RUN_SPEED_LIMIT,
            indoors: false,
            floor_pitch: 0,
            world_yaw_to_wall: 0,
            ledge_type: 0,
            ledge_delay: 0,
            ledge_height: 0,
            ledge_wall_distance: 0,
            ledge_bank_pose: false,
            ledge_y_offset: 0,
            ledge_base_root: LEDGE_BASE_ROOT,
            climb_ready: false,
            climb_flags: 0,
            touch_push_wall: false,
            push_wall: None,
            push_speed: 0,
            water_depth: swim::NO_WATER,
            water_room: 0,
            swimming: false,
            swim_clip: 0,
            cam_request: 0,
            cam_before: 1,
            cam_in_water: false,
            stick_mag: 0,
            stick_angle: 0,
            stick_world_yaw: 0,
            stick_dirs: [STICK_DIR_NONE; 4],
            stick_spin: [-1; 4],
            hop_end: 0,
            hop_dir: 0,
            hop_fresh: false,
            hostile_lock: false,
            guard_items: crate::shield_guard::ItemUse::Free,
            stick_idx: 0,
            a_press: false, c_up_press: false, navi_text: 0, navi_forced: false, a_label: label::NONE, holds_item: false, put_away_wait: 20, navi_out: false, a_idle: AIdle::None,
            anim: AnimPlayer::new(),
            focus: focus::State::new(),
            crawl_root: [0; 3],
            crawl_base_xz: [0; 2],
            crawl_adjust_start: false,
            crawl_anim_movement: false, crawl_eye_phase: 0,
            crawl_offer: false,
            run_cycle: 0,
            run_blend: 0,
            step_event: false,
            talk_offer: None,
            talk_actor: None,
            talk_closing: false,
            textbox_btn_cooldown: 0,
            talk_npc: false,
            body: crate::player_body::Body::new(),
            attention_focus:pos.map(|value|value<<8),
            waist:pos.map(|value|value<<8),
            anim_type: 0,
            pushed_speed: 0,
            pushed_yaw: 0,
            vel_xz: [0; 2],
            floor_effect: 0,
            floor_normal: None,
            slope_up: false,
            floor_type: 0,
            fall_stun: 0,
            landing_model_y: 0,
            environment: 0,
            health_critical: false,
            carrying: false,
            idle_type: 0,
            fidget_seed: 0x1234_5678,
        }
    }

    /// World position in units (feet).
    #[inline]
    pub fn pos_units(&self) -> [i32; 3] {
        [self.pos[0] >> 8, self.pos[1] >> 8, self.pos[2] >> 8]
    }

    /// `Player_SetModelGroup`: the held item action (`PLAYER_IA_*`, see [`stance`]) selects the animation type of the locomotion
    /// clips from the next tick on. The Deku Stick is type 3 (the `_long` fighter clips).
    #[inline]
    pub fn set_item_action(&mut self, item_action: u8, shield: bool) {
        self.anim_type = stance::anim_type_of(item_action, shield);
    }

    /// The animation type of the held item (`modelAnimType`).
    #[inline]
    pub fn anim_type(&self) -> u8 {
        self.anim_type
    }

    /// The clip locomotion group `base` (`ANIM_IDLE`, `ANIM_WALK`, `ANIM_RUN`) plays in the current stance.
    #[inline]
    fn stance_clip(&self, base: u8) -> u8 {
        stance::clip(self.anim_type, base)
    }

    /// Native actor.prevPos for copied collision snapshots; no mutable alias.
    pub fn previous_position_q8(&self) -> [i32; 3] { self.prev_pos }
    pub fn gravity_units(&self)->crate::nf::S{crate::nf::S(self.gravity)}
    /// The sword owner ends air moves on every grounded tick. At the bottom of
    /// a pool, Swim still owns gravity so buoyancy can lift Link off the floor.
    #[inline]
    pub fn end_air_move(&mut self) {
        if self.action != Action::Swim { self.gravity = GRAVITY; }
    }
    /// `func_8083BA90`: Link leaves the ground in the jump slash (the Sword image plays it), gravity -1.2.
    #[inline(always)]
    pub fn launch_jump_slash(&mut self,speed:i32,vel_y:i32){
        self.action=Action::Sword;
        self.ledge_bank_pose=false;
        self.yaw=self.shape_yaw;
        self.speed_xz=speed;
        self.vel_y=vel_y;
        self.gravity=-(12*ONE/10);
        self.on_ground=false;
    }
    /// Original PLAYER_STATE1_21 camera exception (vine and ladder climbing);
    /// adding an action must update this exhaustive match rather than
    /// inheriting a false default.
    pub fn camera_climbing_or_hanging(&self)->bool {
        match self.action {
            Action::Idle|Action::TurnInPlace|Action::Run|Action::Fall|Action::Roll|Action::Talk|
            Action::CrawlEnter|Action::Crawl|Action::CrawlExit|Action::Sword|Action::Guard|
            Action::GuardEnter|Action::Hurt|Action::Cutscene=>false,
            // Ledge hanging sets STATE1_13/14, not the camera's STATE1_21 (ladder/vine).
            Action::LedgeStep|Action::LedgeJump|Action::LedgeHang|Action::LedgeClimb=>false,
            // Vine climbing is the camera's PLAYER_STATE1_21 case.
            Action::Climb|Action::ClimbEnd=>true,
            Action::PushWait|Action::Push|Action::Pull|Action::PushEnd|Action::Swim|Action::Hop|Action::Slide=>false,
        }
    }


    /// This tick's floor probe (`actor.floorHeight`, `actor.floorPoly`).
    #[inline]
    pub fn camera_setting_request(&self) -> u16 {
        self.cam_request
    }

    /// The control stick's magnitude (N64 units, 0..60) of the last Player update: `gSaveContext.entranceSpeed` is taken from the speed it
    /// made when Link walks onto an exit.
    pub fn stick_magnitude(&self) -> u8 {
        self.stick_mag as u8
    }

    /// `R_RUN_SPEED_LIMIT / 100` as `Player_SetBootData` leaves it for the room (child, normal boots).
    #[inline(always)]
    fn run_speed_limit(&self) -> i32 {
        if self.indoors { RUN_SPEED_LIMIT_INDOORS } else { RUN_SPEED_LIMIT }
    }

    pub fn floor(&self) -> Option<(i32, u16)> {
        self.floor_poly.map(|p| (self.floor_y, p))
    }

    /// Player_ActionHandler_2, z_player.c:7383..7391. Link aligns to
    /// the accepted chest before WaitForPutAway, not on a second A press.
    /// 29.4343 units rounded to Q8 is 7535. The floor keeps ownership of Y.
    #[inline(never)]
    pub fn align_for_chest(&mut self, center_q8:[i32;3], yaw:i16) {
        self.pos[0] = center_q8[0] - ((fixed::sin(yaw) * 7535) >> 12);
        self.pos[2] = center_q8[2] - ((fixed::cos(yaw) * 7535) >> 12);
        self.yaw = yaw;
        self.shape_yaw = yaw;
        self.speed_xz = 0;
        self.vel_y = 0;
        self.oc_displacement = [0; 2];
    }

    /// Teleport (units), keeping the current action.
    pub fn set_pos_units(&mut self, p: [i32; 3]) {
        self.pos = [p[0] << 8, p[1] << 8, p[2] << 8];
        self.oc_displacement = [0; 2];
        self.prev_pos = self.pos;
        self.fall_start_height = p[1];
    }

    /// `Actor_OfferTalk` from an actor: closest offer within range wins, as
    /// `Actor_OfferTalkExchange` compares against `talkActorDistance`.
    pub fn offer_talk(&mut self, offer: TalkOffer) {
        self.offer_talk_exchange(offer, false);
    }

    /// Actor_OfferTalkExchange bypasses talkActorDistance for the focused actor.
    pub(crate) fn offer_talk_exchange(&mut self, offer: TalkOffer, locked_on: bool) {
        match self.talk_offer {
            Some(cur) if !locked_on && cur.xz_dist <= offer.xz_dist => {}
            _ => self.talk_offer = Some(offer),
        }
    }

    /// Whether this tick's talk offer (if any) is from an NPC, for the A button
    /// label: read it after the offers and before [`Player::update`] clears it.
    pub fn talk_offer_is_npc(&self) -> Option<bool> {
        self.talk_offer.map(|o| o.npc)
    }

    /// Player_ActionHandler_Talk precedes the throw handler. Neither En_Ishi nor Obj_Tsubo
    /// can itself offer talk, so only automatic offers may preempt Throw while carried.
    /// Forced Navi text is independent of the actor offer and is handled by handler_talk.
    #[inline(always)]
    pub(crate) fn retain_carry_talk(&mut self) -> bool {
        if self.talk_offer.is_some_and(|offer| offer.auto) {
            return true;
        }
        self.talk_offer = None;
        false
    }

    /// Whether the talk Link took is an NPC's: `Player_StartTalking` waits for the held item's put-away only for
    /// `ACTORCAT_NPC`; any other actor (a scrub) opens its text at once with the sword still in hand.
    pub fn talking_to_npc(&self) -> bool {
        self.talk_npc
    }

    /// The actor Link is talking to (the accepted offer's `actor`), while he talks.
    #[inline]
    pub fn talk_actor(&self) -> Option<u16> {
        if self.action == Action::Talk { self.talk_actor } else { None }
    }

    /// The message box closed (`Message_GetState == TEXT_STATE_CLOSING`).
    pub fn end_talk(&mut self) {
        self.talk_closing = true;
    }

    #[inline]
    pub fn closing_talk(&self) -> bool { self.talk_closing }

    #[inline]
    pub fn is_talking(&self) -> bool {
        self.action == Action::Talk
    }

    /// Resume the already accepted talk owner after native WaitForPutAway.
    /// No second controller press or replacement actor offer is manufactured.
    pub fn resume_putaway_talk(&mut self, skm: &Skm) {
        self.action = Action::Talk;
        self.speed_xz = 0;
        if self.talk_npc { self.anim.play_once(skm, ANIM_TALK); }
        else { self.anim.play_loop(skm, ANIM_IDLE); }
    }

    // ── Player_UpdateCommon ─────────────────────────────────────────────────

    /// One game tick. `cam_input_yaw` is `Camera_GetInputDirYaw` (the active
    /// camera's eye->at yaw). Returns the events the world must act on.
    pub fn update(
        &mut self,
        input: &Input,
        cam_input_yaw: i16,
        col: Option<&Col>,
        skm: &Skm,
    ) -> Events {
        self.dispatch_tick(input,cam_input_yaw,col,skm,None,None,None,None)
    }

    /// Gameplay entry with native ledge handling (Kokiri Forest owns it).
    pub fn update_with_ledge(&mut self,input:&Input,cam_input_yaw:i16,col:Option<&Col>,skm:&Skm,
        ledge:Option<LedgeTick<'_>>)->Events {
        self.dispatch_tick(input,cam_input_yaw,col,skm,None,None,None,ledge)
    }

    /// Guard consumes preceding collision results after movement/collision,
    /// before the action. Dynamic/ledge owners must share this same tick.
    pub fn update_with_guard(&mut self,input:&Input,cam_input_yaw:i16,col:Option<&Col>,skm:&Skm,
        guard:&mut crate::shield_guard::Guard,services:crate::shield_guard::Tick<'_, '_>) -> Events {
        self.dispatch_tick(input,cam_input_yaw,col,skm,Some((guard,services)),None,None,None)
    }

    pub fn update_with_combat(&mut self,input:&Input,cam_input_yaw:i16,col:Option<&Col>,skm:&Skm,
        guard:&mut crate::shield_guard::Guard,services:crate::shield_guard::Tick<'_, '_>,
        hit:crate::player_hit::Tick<'_, '_>) -> Events {
        self.dispatch_tick(input,cam_input_yaw,col,skm,Some((guard,services)),Some(hit),None,None)
    }

    pub fn update_with_melee(&mut self,input:&Input,cam_input_yaw:i16,col:Option<&Col>,skm:&Skm,
        guard:&mut crate::shield_guard::Guard,services:crate::shield_guard::Tick<'_, '_>,
        hit:Option<crate::player_hit::Tick<'_, '_>>,melee:Option<crate::sword::Tick<'_, '_>>)->Events {
        self.dispatch_tick(input,cam_input_yaw,col,skm,Some((guard,services)),hit,melee,None)
    }

    fn dispatch_tick(&mut self,input:&Input,yaw:i16,col:Option<&Col>,skm:&Skm,
        guard:Option<(&mut crate::shield_guard::Guard,crate::shield_guard::Tick<'_, '_>)>,
        hit:Option<crate::player_hit::Tick<'_, '_>>,melee:Option<crate::sword::Tick<'_, '_>>,
        ledge:Option<LedgeTick<'_>>)->Events {
        #[cfg(target_arch="mips")]
        {crate::scene_actors::calls::oot_player_call_tick(self,input,yaw,col,skm,guard,hit,melee,None,None,ledge)}
        #[cfg(not(target_arch="mips"))]
        {self.update_tick_focus_background(input,yaw,col,skm,guard,hit,melee,None,None,ledge)}
    }

    #[inline(always)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    pub(crate) fn update_tick(&mut self,input:&Input,cam_input_yaw:i16,col:Option<&Col>,skm:&Skm,
        mut guard:Option<(&mut crate::shield_guard::Guard,crate::shield_guard::Tick<'_, '_>)>,
        mut hit:Option<crate::player_hit::Tick<'_, '_>>,melee:Option<crate::sword::Tick<'_, '_>>) -> Events {
        self.update_tick_background(input,cam_input_yaw,col,skm,guard,hit,melee,None)
    }

    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    pub(crate) fn update_tick_background(&mut self,input:&Input,cam_input_yaw:i16,col:Option<&Col>,skm:&Skm,
        mut guard:Option<(&mut crate::shield_guard::Guard,crate::shield_guard::Tick<'_, '_>)>,
        mut hit:Option<crate::player_hit::Tick<'_, '_>>,melee:Option<crate::sword::Tick<'_, '_>>,
        dynamic:Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>) -> Events {
        self.update_tick_focus_background(input,cam_input_yaw,col,skm,guard,hit,melee,dynamic,None,None)
    }

    // Shared prefix: a hit must never affect the preceding movement integration.
    #[inline(always)]
    fn move_and_read_stick(&mut self,input:&Input,cam_input_yaw:i16,col:Option<&Col>,skm:&Skm,
        hit:&mut Option<crate::player_hit::Tick<'_, '_>>,
        dynamic:Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>,
        ledge:Option<LedgeTick<'_>>) -> Events {
        let mut ev = Events::default();
        // Player_UpdateCommon counts only actual player updates, after reading the pad.
        self.textbox_btn_cooldown = self.textbox_btn_cooldown.saturating_sub(1);
        // Original Dyna standing-owner transform precedes this Player movement.
        // Flags0 (Mouth/Box) returns unchanged; stale generations release contact.
        if let Some(contact)=self.background_floor {
            if self.on_ground {
                if let Some(carried)=dynamic.and_then(|set|set.carry(contact,self.pos)){self.pos=carried;}
                else{self.background_floor=None;}
            }else{self.background_floor=None;}
        }
        if let Some(hit)=hit.as_mut(){hit.state.begin_update();}
        // Math_Vec3f_Copy(&actor.prevPos, &actor.home.pos): last tick's pos.
        self.prev_pos = self.pos;

        // ── Movement integration (native authored-motion override below) ──
        // actor.speed = speedXZ; actor.world.rot.y = yaw;
        // Actor_UpdateVelocityXZGravity + Actor_UpdatePos (R_UPDATE_RATE*0.5).
        let movement_speed = if self.motion_overridden() {
            0
        } else {
            self.speed_xz
        };
        let mut vx = fixed::mul(movement_speed, fixed::sin(self.yaw));
        let mut vz = fixed::mul(movement_speed, fixed::cos(self.yaw));
        // pushedSpeed along pushedYaw joins the velocity, except while Link hangs, climbs or steps up a ledge (STATE1_13/14/21,
        // Player_Action_80845668) or a cue moves him. Without a conveyor it decays by 1.0 a tick after Player_HandleSlopes (the Sword
        // image's `slope_frame`, after the last tick) stepped it: that decay is done here, before it moves him.
        if self.pushed_speed != 0 { fixed::step_to(&mut self.pushed_speed, 0, ONE); }
        if self.pushed_speed != 0 && !self.motion_overridden() && !self.is_ledge_action() && self.action != Action::Cutscene {
            vx += fixed::mul(self.pushed_speed, fixed::sin(self.pushed_yaw));
            vz += fixed::mul(self.pushed_speed, fixed::cos(self.pushed_yaw));
        }
        self.vel_xz = [vx, vz];
        if !self.motion_overridden() {
            self.vel_y += self.gravity;
            if self.vel_y < MIN_VEL_Y {
                self.vel_y = MIN_VEL_Y;
            }
        }
        // Q12 velocity * 1.5 -> Q8 position: (v * 3 / 2) >> 4.
        self.pos[0] += ((vx * 3) >> 5) + self.oc_displacement[0];
        if !self.motion_overridden() {
            self.pos[1] += (self.vel_y * 3) >> 5;
        }
        self.pos[2] += ((vz * 3) >> 5) + self.oc_displacement[1];
        self.oc_displacement = [0; 2];

        // Native ANIM_FLAG_OVERRIDE_MOVEMENT skips ordinary integration and
        // Player_ProcessSceneCollision during the authored entry/exit only
        // (z_player.c11804..11854). Held-pose crawl uses normal collision.
        if self.motion_overridden() {
            self.pushed_speed = 0;
            if let Some(col) = col { self.camera_floor_request(col); }
        } else {
            self.scene_collision(col, dynamic, &mut ev);
            // ledgeClimbType / yDistToLedge are classified against this tick's
            // wall contact; they are not owned (and not computed) elsewhere.
            if let Some(tick) = ledge {
                if !self.touching_wall {
                    self.climb_ready = false;
                    self.ledge_type = 0;
                    self.ledge_delay = 0;
                    self.ledge_height = 0;
                } else if tick.leased {
                    self.ledge_call(ledge::Stage::Classify, input, cam_input_yaw, col, dynamic, skm, None);
                }
                if self.swimming || self.water_depth > 0 {
                    // The swim clips do not depend on the weapon variant of the ledge clips.
                    // Player_SetupAction to the tread replaces the knockdown's action (func_8083D36C), not a death.
                    if self.water_step(skm, tick.bank) { if let Some(hit) = hit.as_mut() { hit.state.leave_for_water(); } }
                }
            }
        }

        // func_8083AA10: falling / leaving the ground.
        if !self.is_crawling() && !self.is_ledge_action() {
            self.check_leave_ground(col, skm, ledge.and_then(|tick| tick.bank));
        }

        // Player_ProcessControlStick.
        self.process_stick(input, cam_input_yaw);
        self.a_press = input.a_press; self.c_up_press = input.c_up_press;
        ev
    }

    /// Grounded host fixture for the upper shield hit. No Dyna, ledge, water or other damage owner.
    #[cfg(not(target_arch="mips"))]
    pub(crate) fn target_guard_motion(&mut self,input:&Input,body:&Skm,col:&Col,bounced:bool) -> Events {
        let events=self.move_and_read_stick(input,0,Some(col),body,&mut None,None,None);
        self.target_recoil(bounced);
        events
    }

    #[cfg(any(not(target_arch="mips"),feature="moving-guard"))]
    fn target_recoil(&mut self, bounced:bool) {
        if bounced {
            self.speed_xz=-18*ONE;
            self.yaw=self.shape_yaw;
        }
        self.decelerate_to_zero();
    }

    /// Idle interrupt subset used by the host fixture. The upper action is busy, so no roll.
    #[cfg(any(not(target_arch="mips"),feature="moving-guard"))]
    #[inline(always)]
    pub(crate) fn target_guard_interrupt(&mut self,body:&Skm,events:&mut Events,window:bool) -> bool {
        let movement=window && !self.handler_talk(body,events) && self.speed_and_yaw(SpeedMode::Curved,0).2;
        self.talk_offer=None;
        movement
    }

    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub fn update_tick_focus_background(&mut self,input:&Input,cam_input_yaw:i16,col:Option<&Col>,skm:&Skm,
        mut guard:Option<(&mut crate::shield_guard::Guard,crate::shield_guard::Tick<'_, '_>)>,
        mut hit:Option<crate::player_hit::Tick<'_, '_>>,melee:Option<crate::sword::Tick<'_, '_>>,
        dynamic:Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>,focus_tick:Option<focus::FocusTick<'_>>,
        ledge:Option<LedgeTick<'_>>) -> Events {
        self.landing_model_y = 0;
        if focus_tick.is_none(){self.focus.active=false;self.focus.head_active=false;}
        let mut ev=self.move_and_read_stick(input,cam_input_yaw,col,skm,&mut hit,dynamic,ledge);

        if let Some(melee)=melee.as_ref(){self.hostile_lock=melee.hostile;}
        let shield_bounced=guard.as_ref().map_or(false,|(guard,_)|guard.has_bounce());
        if shield_bounced {if let Some(hit)=hit.as_mut(){hit.state.discard_body_hit_for_bounce();}}
        let mut recovered_without_action=false;
        if let Some(hit)=hit.as_mut() {
            match hit.state.consume(self,hit.save,hit.bank,hit.gameplay_owned,hit.melee_at_hit) {
                crate::player_hit::Outcome::Hurt(pulse)=>{
                    // func_80837C0C plays the contact layers even on a fatal hit.
                    movement_sound(0x083F);
                    #[cfg(target_arch="mips")]
                    crate::rumble::request(pulse);
                    #[cfg(not(target_arch="mips"))]
                    let _ = pulse;
                    ev.body_hurt=true;
                    if let Some((guard,_))=guard.as_mut(){guard.cancel_for_body_hit();}
                }
                _=>{},
            }
            let was_recovering=hit.state.owns_player();
            let guard_interrupt=hit.r_held&&guard.as_ref().map_or(false,|(_,services)|
                services.equipment.deku&&!services.parallel&&!services.focus&&services.gameplay_owned);
            let a_interrupt=input.a_press&&(self.talk_offer.is_some()||self.stick_mag>0);
            let recovered=hit.state.action(self,input,guard_interrupt,hit.b_press,a_interrupt,hit.bank,skm);
            recovered_without_action=was_recovering&&recovered&&!a_interrupt&&!guard_interrupt&&!hit.b_press;
        }
        // A hit takes Link out of a ledge action (the hurt action is set directly, not by setup_action).
        if self.action==Action::Hurt&&(self.ledge_bank_pose||self.ledge_y_offset!=0){
            self.ledge_bank_pose=false;self.ledge_y_offset=0;
        }
        // A targeted upper action never requires a lower-body Guard action.
        #[cfg(feature="moving-guard")]
        let upper_request = guard.as_mut().map(|(defense, svc)| {
            let targeted = focus_tick.as_ref().is_some_and(|tick|tick.input.active());
            let ready = melee.as_ref().map_or(true,|m| !m.sword.busy() && !m.stick.changing())
                && !crate::scene_actors::ocarina::active();
            defense.upper_input(svc, self, targeted, ready)
        });
        #[cfg(feature="moving-guard")]
        if let (Some((defense,_)),Some(request)) = (guard.as_mut(),upper_request) {
            if defense.recoil_pending(request) {
                defense.consume_upper_bounce();
                self.guard_items=crate::shield_guard::ItemUse::Locked;
                self.target_recoil(request.bounced);
                defense.upper.recoil_action(request,self,skm,&mut ev);
                ev.landed=self.ground_touch;
                return ev;
            }
        }
        self.holds_item=guard.as_ref().map_or(false,|(_,services)|services.sword_in_hand||services.stick_out);
        let shield_request=guard.as_ref().map_or(false,|(_,services)|
            services.r_held&&services.equipment.deku&&services.gameplay_owned);
        use crate::shield_guard::Interrupt;
        self.guard_items = crate::shield_guard::ItemUse::Free;
        let interrupt = guard.as_mut().map_or(Interrupt::Locked, |(guard, services)|
            guard.update(self, input, cam_input_yaw, services));
        #[cfg(feature="moving-guard")]
        if let (Some((defense,_)),Some(mut request)) = (guard.as_mut(),upper_request) {
            request.admitted &= !defense.owns_player();
            request.bounced = false;
            let cue = defense.upper.tick(request,self);
            // func_808346C4 and Player_ActionHandler_11 both drop the
            // carried actor, before the new animation takes ownership.
            if self.carrying && (self.action == Action::GuardEnter || matches!(cue, Some(crate::target_guard::Cue::Posture))) {
                self.carrying = false;
                ev.detach_carried = true;
            }
            if let Some(cue) = cue {
                // NA_SE_IT_SHIELD_POSTURE and NA_SE_IT_SHIELD_REMOVE. Some
                // scene banks lack these samples. Never substitute a hit sound.
                crate::sfx::play_if_held(match cue {
                    crate::target_guard::Cue::Posture => 0x181f,
                    crate::target_guard::Cue::Remove => 0x1826,
                });
            }
            if defense.upper.shielding() {
                self.guard_items = crate::shield_guard::ItemUse::Locked;
            }
        }

        // Talk precedes Handler 7. Resolve a guard interruption only once,
        // before melee, without ticking the newly selected action this frame.
        if interrupt != Interrupt::Locked && self.action == Action::Guard {
            self.handler_talk(skm, &mut ev);
        }

        // Handler7 occurs before ordinary Idle/Run/Turn animation/turning.
        // The shared motion/collision, Hurt and Guard services ran exactly once.
        let mut charge_walking=false;
        let mut swing_steps=false;
        let idle_interrupt = matches!(interrupt, Interrupt::Lowering | Interrupt::Recoil);
        let mut guard_roll = idle_interrupt && self.a_press;
        let mut focus_roll = false; let mut jump = input.jump_press && self.manual && !shield_request && self.jump_allowed() && guard.as_ref().map_or(true,|(_,services)|services.gameplay_owned);
        if let Some(melee)=melee {
            // Player_ProcessItemButtons chooses the first fresh button, B before C.
            // A swing keeps its original weapon through contact, even after breakage.
            let b = melee.edges & button::SQUARE != 0;
            if !melee.sword.busy() {
                melee.sword.stick = melee.stick.out;
                melee.sword.stick_length = melee.stick.length;
            }
            // No roll while changing items or beginning a draw. An accepted
            // attack or conversation will already have replaced Action::Guard.
            guard_roll &= melee.gameplay_owned && !melee.sword.busy() && !b && !melee.sword.stick;
            charge_walking=melee.sword.charge_walking();
            swing_steps=melee.sword.swing_steps_speed();
            // UpperAction_ChangeHeldItem: A with the stick still put the sword away (the stick, the held items' own tick).
            if self.a_idle==AIdle::PutAway&&melee.sword.in_hand {melee.sword.begin_putaway(melee.bank);self.a_idle=AIdle::None;}
            let free=melee.gameplay_owned&&self.on_ground&&!shield_request
                && !(input.a_press&&self.talk_offer.is_some())
                && !hit.as_ref().map_or(false,|hit|hit.state.owns_player());
            let ordinary=free&&matches!(self.action,Action::Idle|Action::Run|Action::TurnInPlace);
            // A recovering swing is Link in an idle action: B starts the next one.
            // The recovery handler has no ground test. A swing's root motion
            // can leave the ground probe a tick behind.
            let chain=melee.gameplay_owned&&!shield_request&&!hit.as_ref().map_or(false,|hit|hit.state.owns_player())&&melee.sword.can_chain();
            // Player_UseItem sets sUseHeldItem on a repeat of the assigned C button.
            // A fresh B instead selects the equipped sword, including after a broken stick.
            let pressed = !crate::scene_actors::ocarina::active()
                && crate::held_items::melee_press(melee.edges, &melee.buttons, melee.stick, melee.equipped);
            let equipped=melee.equipped||melee.sword.stick;
            let spin=self.can_spin()&&!melee.sword.stick;
            melee.sword.b_held=melee.held;
            melee.sword.equipped=equipped;
            melee.sword.grounded=self.on_ground;
            melee.sword.set_stick(self.stick_dir()==STICK_DIR_FORWARD,spin);
            // The idle handler list checks Talk before Handler 7. Only a
            // drawn sword can interrupt lowering or a late defense_hit here.
            let guard_swing = pressed && idle_interrupt && self.action == Action::Guard
                && free && melee.sword.in_hand && !melee.sword.stick;
            #[cfg(feature = "guard-stab")]
            if interrupt == Interrupt::Talk && self.action == Action::Guard && melee.gameplay_owned {
                if let Some((defense, services)) = guard.as_mut() {
                    // sUseHeldItem means the pressed button names the item already in hand.
                    defense.stab(self, melee.sword, services, pressed && b != melee.sword.stick);
                }
            }
            let taken=pressed&&melee.sword.press_selected(melee.bank,b,ordinary||chain||guard_swing,
                self.stick_dir(),melee.targeting,melee.hostile,spin);
            if pressed {melee.sword.press_seen=u8::from(free)|u8::from(ordinary)<<1|u8::from(chain)<<2|u8::from(taken)<<3|0x10
                |u8::from(self.on_ground)<<5|u8::from(melee.gameplay_owned)<<6|u8::from(shield_request)<<7;} jump &= !taken && !melee.sword.busy() && !melee.stick.changing() && !hit.as_ref().map_or(false,|hit|hit.state.owns_player());
            if taken {
                self.action=Action::Sword;
                self.yaw=self.shape_yaw; // func_80837948 copies shape yaw.
                self.speed_xz=0; // Player_StartAnimMovement, once per acceptance.
            } else if input.a_press&&melee.targeting&&melee.outdoors&&self.floor_effect!=1&&self.floor_type!=7&&ordinary {
                // Player_ActionHandler_10: side/back hop, otherwise jump slash with
                // a held melee weapon or roll with empty hands in a focus action.
                if self.stick_dir()>STICK_DIR_FORWARD {
                    if let Some(bank)=ledge.as_ref().and_then(|tick|tick.bank) {self.start_hop(self.stick_dir(),bank);}
                } else if melee.sword.press_jump(melee.bank,equipped,ordinary) {
                    self.launch_jump_slash(5*ONE,5*ONE);
                } else {
                    focus_roll=self.focus.active&&melee.sword.ready_for_item_get()&&!melee.sword.stick;
                }
            }
            // B in the air (Player_Action_8084411C -> func_8083BBA0) is the Sword image's (`Sword::air_jump`).
            melee.sword.b_pressed=pressed&&melee.gameplay_owned&&!(b&&melee.sword.stick);
            // LowerEligibility::Other excludes the normal focus animation.
            // A charge still owns its end-of-action shape turn. Copy just
            // the validated angle while this Player lease can resolve it.
            melee.sword.charge_facing = if melee.gameplay_owned && self.action == Action::Sword
                && melee.sword.phase == crate::sword::Phase::Charge {
                focus_tick.as_ref().and_then(|tick| {
                    let input = tick.input;
                    if let Some(target) = input.target.filter(|_| input.reticle_spin != 0) {
                        Some(crate::attention_math::atan2_s(
                            target.focus[2].0 - self.pos[2], target.focus[0].0 - self.pos[0]))
                    } else {
                        input.parallel.then_some(input.parallel_yaw)
                    }
                })
            } else { None };
        }

        if jump { self.manual_jump(skm); } // then this->actionFunc(this, play)
        self.shape_follows_yaw = false;
        self.crawl_offer = false;
        // Player_ActionHandler_5 and the falling wall grab need free hands.
        // Handler_12 still allows its type-1 hop, which uses only the body bank.
        let hands_free = !self.carrying;
        let crawl_entered = hands_free && matches!(
            self.action,
            Action::Idle | Action::TurnInPlace | Action::Run
        ) && self.try_enter_crawl(input, col, skm);
        // Player_ActionHandler_12 precedes the ordinary idle/run handlers.
        let ledge_entered = !crawl_entered && !recovered_without_action && !self.fall_stunned() && (self.ledge_type != 0 || self.climb_ready || self.touch_push_wall)
            && matches!(self.action, Action::Idle | Action::TurnInPlace | Action::Run)
            && ledge.map_or(false, |tick| {
                tick.leased
                    && self.ledge_call(ledge::Stage::Enter, input, cam_input_yaw, col, dynamic, skm, tick.usable().filter(|_| hands_free))
            });
        // Focus lists run Talk before Handler_10. Use the same decision for
        // C-up, forced Navi text and A offers instead of simulating an idle tick.
        let dispatch = !crawl_entered && !ledge_entered && !recovered_without_action;
        self.swim_clip = 0;
        let focused = dispatch && focus_tick.as_ref().is_some_and(|tick| {
            if !self.fall_stunned() && matches!(self.action,Action::Idle|Action::Run|Action::TurnInPlace)
                && self.handler_talk(skm,&mut ev) {
                focus_roll=false;
            }
            if focus_roll {self.setup_roll(skm);}
            // Update head and focus ownership even when entering a roll.
            self.focus_action(tick,skm,cam_input_yaw).unwrap_or(false) || focus_roll
        });
        if dispatch && !focused {
            match self.action {
                Action::Idle => self.action_idle(cam_input_yaw, skm, &mut ev),
                Action::TurnInPlace => self.action_turn(cam_input_yaw, skm, &mut ev),
                Action::Run => self.action_run(cam_input_yaw, skm, &mut ev),
                Action::Fall => {
                    // The catch is the `else` of `actionVar2 >= 0`: it needs the
                    // falling pose chosen on an earlier tick.
                    let falling_pose = self.av2 < 0;
                    self.action_fall(cam_input_yaw, skm, &mut ev);
                    if hands_free && falling_pose && self.action == Action::Fall && self.vel_y < 0
                        && self.wall_interact && (self.ledge_type >= 2 || self.climb_ready) {
                        if let Some(tick) = ledge.filter(|tick| tick.leased) {
                            self.ledge_call(ledge::Stage::Catch, input, cam_input_yaw, col, dynamic, skm, tick.usable());
                        }
                    }
                },
                Action::LedgeStep | Action::LedgeJump | Action::LedgeHang | Action::LedgeClimb
                | Action::Climb | Action::ClimbEnd
                | Action::PushWait | Action::Push | Action::Pull | Action::PushEnd => {
                    match ledge {
                        Some(tick) if tick.leased => {
                            // Swimming can begin before the hand variant is synced.
                            // Step clips, including swim_15step_up, never swap slots.
                            let bank = if self.action == Action::LedgeStep { tick.bank } else { tick.usable() };
                            self.ledge_call(ledge::Stage::Run, input, cam_input_yaw, col, dynamic, skm, bank);
                        }
                        // The walk-off hang begun by this tick's func_8083AA10 (before the ledge roots were leased): Player_Action_8084BBE4's
                        // first update only advances the fall clip.
                        _ if self.action == Action::LedgeHang && self.anim.anim == ledge::WALK_OFF_FALL && self.anim.frame == 0 => {
                            self.anim.update();
                        }
                        // Not a ledge-owning tick (scripted/foreign caller): drop to idle.
                        _ => self.setup_idle(skm),
                    }
                },
                // A dive tick ran before this one (`dive::Player::dive_tick`, the Room image).
                Action::Swim => if self.av2 & dive::DIVING == 0 { self.action_swim(input, cam_input_yaw, col, skm, ledge.and_then(|tick| tick.bank)) },
                // The hop's flight and landing run in the Sword image after this tick (`Player::action_hop`), as the sword's moves do.
                Action::Hop => {},
                // The slide runs in the Sword image after this tick (`Player::slope_frame`); its end clip is Player_Action_Idle's.
                Action::Slide => if self.av2 != 0 { self.idle_handlers(cam_input_yaw, skm, &mut ev) },
                Action::Roll => self.action_roll(cam_input_yaw, skm, &mut ev),
                Action::Talk => if ev.talk.is_none() { self.action_talk(skm); },
                // A swing's own Math_StepToF (Player_Action_808502D0) runs in the Sword image (`Sword::apply_motion`) after this tick, so
                // the speed it leaves (the stab's 15, the wall rebound's -14) is the one the next tick moves by.
                Action::Sword => { if self.on_ground && !charge_walking && !swing_steps { self.speed_xz = 0; } },
                Action::Cutscene => { if self.on_ground && !charge_walking { self.speed_xz = 0; } },
                Action::Guard => {
                    // Both eligible cases finish the regular idle list, with
                    // its one deceleration and no advance of a new action.
                    if guard_roll || interrupt == Interrupt::Lowering && !self.a_press && self.stick_mag != 0 {
                        self.idle_handlers(cam_input_yaw, skm, &mut ev);
                    } else {
                        self.decelerate_to_zero();
                    }
                },
                Action::GuardEnter => { self.action = Action::Guard; },
                Action::Hurt => {},
                Action::CrawlEnter | Action::Crawl | Action::CrawlExit => {
                    self.action_crawl(input, col, skm)
                }
            }
        }
        if interrupt != Interrupt::Locked && matches!(self.action,Action::Talk|Action::Sword|Action::Roll|Action::Run|Action::TurnInPlace) {
            if let Some((guard,_)) = guard.as_mut() { guard.cancel_for_body_hit(); }
        }
        #[cfg(feature="moving-guard")]
        if !self.focus.active || !matches!(self.action,Action::Idle|Action::Run|Action::TurnInPlace) {
            if let Some((defense,_)) = guard {defense.upper=Default::default();}
        }
        if !matches!(self.action,Action::Idle|Action::Run|Action::TurnInPlace|Action::Hurt) {
            if let Some(hit)=hit.as_mut(){hit.state.clear_recovery_morph();}
        }
        self.apply_crawl_root(skm);

        // Player_UpdateShapeYaw: with PLAYER_STATE2_5 set the model turns
        // toward the movement yaw by 2000 per tick.
        if self.shape_follows_yaw {
            fixed::scaled_step_to_s(&mut self.shape_yaw, self.yaw, 2000);
        }

        self.update_a_label(focus_tick.as_ref().map_or(false,|tick|tick.input.active()));
        // `talkActor` is only valid for the tick it was offered in.
        self.talk_offer = None;
        ev.landed = self.ground_touch;
        ev
    }


    /// `Player_UpdateInterface`, the part that is Link's own: the offers of doors, talks, crawlspaces and things to lift are the callers'
    /// and go first. Not here: floor type 7 and the Hylian Shield's exceptions (a child's crouch, not in the slice).
    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[cfg_attr(target_arch="mips",optimize(size))]
    fn update_a_label(&mut self, z_target: bool) {
        let dir = self.stick_dir();
        let ordinary = matches!(self.action, Action::Idle | Action::Run | Action::TurnInPlace);
        let block = self.touch_push_wall && self.wall_interact && self.on_ground && self.background_wall.is_some() && ordinary;
        let climb = block && self.ledge_type >= 2 && self.ledge_delay >= 6;
        let outdoors = !self.indoors;
        // A blocking player cutscene leaves doAction at NONE and resets
        // putAwayCooldownTimer. A non-halting subcamera still permits movement.
        let mut label = if crate::onepoint::halting() || self.is_crawling() || matches!(self.action, Action::Cutscene | Action::Talk | Action::LedgeStep) {
            label::NONE
        } else if self.is_push_action() || block && !(climb && self.speed_xz != 0) && self.ledge_height >= 39 * 256 {
            label::GRAB
        } else if climb {
            label::CLIMB
        } else if self.is_climb_action() || self.is_ledge_hang_state() {
            label::DOWN
        } else if self.swimming {
            label::DIVE + self.dive_digit()
        } else if dir <= STICK_DIR_FORWARD && (z_target || outdoors && dir == STICK_DIR_FORWARD && !matches!(self.action, Action::Guard | Action::GuardEnter)) {
            label::ATTACK
        } else if outdoors && z_target && dir > STICK_DIR_FORWARD {
            label::JUMP
        } else if self.holds_item || self.navi_out {
            label::PUT_AWAY
        } else {
            label::NONE
        };
        if label != label::PUT_AWAY {
            self.put_away_wait = 20;
        } else if self.put_away_wait != 0 {
            self.put_away_wait -= 1;
            label = label::NONE;
        }
        self.a_label = label;
    }

    #[inline]
    pub fn is_ledge_action(&self) -> bool {
        matches!(
            self.action,
            Action::LedgeStep | Action::LedgeJump | Action::LedgeHang | Action::LedgeClimb
                | Action::Climb | Action::ClimbEnd
                | Action::PushWait | Action::Push | Action::Pull | Action::PushEnd | Action::Swim
        )
    }

    /// The block-holding actions.
    #[inline]
    pub fn is_push_action(&self) -> bool {
        matches!(self.action, Action::PushWait | Action::Push | Action::Pull | Action::PushEnd)
    }

    /// The block's owner moved the block Link is pulling: it carries him the same way (`Obj_Oshihiki` moves the
    /// player with a pulled block), Q8 world units.
    pub fn shove(&mut self, dx: i32, dz: i32) {
        self.pos[0] += dx;
        self.pos[2] += dz;
    }

    /// The vine actions: the body is placed by animation movement alone, with
    /// ordinary integration and scene collision off (`ANIM_FLAG_OVERRIDE_MOVEMENT`).
    #[inline]
    pub fn is_climb_action(&self) -> bool {
        matches!(self.action, Action::Climb | Action::ClimbEnd)
    }

    /// `PLAYER_STATE1_13 | PLAYER_STATE1_14` (Player_UpdateCamAndSeqModes asks for CAM_MODE_LEDGE_HANG): the grounded climb up a
    /// ledge (`Player_Action_80845668` with the step clips), a hang (the jump's and the walk-off's), and the climb up from it until
    /// `Player_Action_8084BDFC` clears them 34 frames before its end.
    pub fn is_ledge_hang_state(&self) -> bool {
        match self.action {
            Action::LedgeStep | Action::LedgeHang => true,
            Action::LedgeClimb => self.anim.frame < self.anim.end_frame - 34 * ONE,
            _ => false,
        }
    }

    /// Native authored motion owns the body: the crawl clips and the vine climb.
    #[inline]
    fn motion_overridden(&self) -> bool {
        self.crawl_motion_active() || self.is_climb_action()
    }

    /// The pose of this tick comes from the late ledge bank.
    #[inline]
    pub fn uses_ledge_pose(&self) -> bool {
        self.ledge_bank_pose
    }

    /// A climb needing the late bank is classified, or one is in progress.
    #[inline]
    pub fn ledge_wanted(&self) -> bool {
        self.ledge_type >= 2 || self.climb_ready || self.touch_push_wall || self.is_ledge_action()
    }

    /// Draw origin: the step-up clips start the model below the ledge
    /// (`actor.shape.yOffset`) and ease it up while they play.
    #[inline]
    pub fn draw_pos_units(&self) -> [i32; 3] {
        [self.pos[0] >> 8, (self.pos[1] + self.ledge_y_offset) >> 8, self.pos[2] >> 8]
    }

    /// Gate telemetry: `[phase, type | delay << 8, anim | frame << 8, slot]`.
    pub fn ledge_telemetry(&self, slot: u32) -> [u32; 4] {
        let phase = match self.action {
            Action::LedgeStep => 1,
            Action::LedgeJump => 2,
            Action::LedgeHang => 3,
            Action::LedgeClimb => 4,
            _ => 0,
        };
        [
            phase,
            self.ledge_type as u32 | (self.ledge_delay as u32) << 8,
            self.anim.anim as u32 | ((self.anim.frame >> 12) as u32) << 8,
            slot,
        ]
    }

    pub fn ledge_state(&self) -> [i32; 8] {
        [
            self.ledge_type as i32,
            self.ledge_delay as i32,
            self.ledge_height,
            match self.action {
                Action::LedgeStep => 1,
                Action::LedgeJump => 2,
                Action::LedgeHang => 3,
                Action::LedgeClimb => 4,
                _ => 0,
            },
            self.anim.anim as i32,
            self.anim.frame,
            self.ledge_y_offset,
            self.ledge_wall_distance,
        ]
    }


    /// One synchronous call of the Player-action overlay's ledge owner.
    #[inline(always)]
    fn ledge_call(&mut self, stage: ledge::Stage, input: &Input, cam_yaw: i16, col: Option<&Col>,
        dynamic: Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>, skm: &Skm, bank: Option<&Skm>) -> bool {
        let stick_moves = stage == ledge::Stage::Run && matches!(self.action, Action::LedgeStep | Action::ClimbEnd | Action::PushEnd)
            && self.speed_and_yaw(SpeedMode::Curved, cam_yaw).0 != 0;
        let request = ledge::Request { stage, input, cam_yaw, col, dynamic, skm, bank, stick_moves };
        #[cfg(target_arch = "mips")]
        {
            crate::scene_actors::calls::oot_player_action_call_ledge(self, &request)
        }
        #[cfg(not(target_arch = "mips"))]
        {
            ledge::run(self, &request)
        }
    }

    pub fn is_crawling(&self) -> bool {
        matches!(
            self.action,
            Action::CrawlEnter | Action::Crawl | Action::CrawlExit
        )
    }

    fn crawl_motion_active(&self) -> bool {
        self.crawl_anim_movement
            && match self.action {
                Action::CrawlEnter => self.anim.anim == ANIM_TUNNEL_START,
                Action::CrawlExit => matches!(self.anim.anim, ANIM_TUNNEL_START | ANIM_TUNNEL_END),
                _ => false,
            }
    }

    pub fn crawl_state(&self) -> [u32; 5] {
        [
            match self.action {
                Action::CrawlEnter => 1,
                Action::Crawl => 2,
                Action::CrawlExit => 3,
                _ => 0,
            },
            self.crawl_offer as u32,
            self.anim.anim as u32,
            self.anim.frame.max(0) as u32,
            self.crawl_anim_movement as u32,
        ]
    }

    /// Native jointTable[0] XZ restoration after animation movement.
    pub fn crawl_pose_root(&self) -> Option<([i16; 2], bool)> {
        if self.is_crawling() {
            Some((self.crawl_base_xz, self.crawl_motion_active()))
        } else {
            None
        }
    }

    #[optimize(size)]
    fn animation_root(&self, skm: &Skm) -> Option<[i32; 3]> {
        let anim = skm.anims().get(self.anim.anim as usize)?;
        let frame = self.anim.frame.max(0);
        let first = ((frame >> 12) as usize).min(anim.frame_count.saturating_sub(1) as usize);
        // LinkAnimation_AnimateFrame passes curFrame to the native s32 frame
        // argument of AnimTaskQueue_AddLoadPlayerFrame (z_skelanime.c879,1198).
        let a = skm.frame(self.anim.anim as usize, first)?;
        Some([a[0] as i32, a[1] as i32, a[2] as i32])
    }

    fn crawl_clips_available(skm: &Skm) -> bool {
        [(ANIM_TUNNEL_START, 80), (ANIM_TUNNEL_END, 71)]
            .iter()
            .all(|&(index, count)| {
                skm.anims()
                    .get(index as usize)
                    .map_or(false, |a| a.frame_count == count)
                    && skm.frame(index as usize, 0).is_some()
                    && skm.frame(index as usize, count as usize - 1).is_some()
            })
    }

    #[optimize(size)]
    fn start_crawl_animation(&mut self, skm: &Skm, anim: u8, reverse: bool) {
        self.anim
            .play_once_speed(skm, anim, if reverse { -ONE } else { ONE });
        if reverse {
            self.anim.frame = self.anim.length - ONE;
            self.anim.end_frame = 0;
        }
        let Some(root) = self.animation_root(skm) else {
            return;
        };
        self.crawl_root = root;
        // sSkeletonBaseTransl (z_player.c10645), independent of clip/frame.
        self.crawl_base_xz = [-57, 0];
        self.crawl_adjust_start = true;
        self.crawl_anim_movement = true;
        self.speed_xz = 0;
    }

    fn try_enter_crawl(&mut self, input: &Input, col: Option<&Col>, skm: &Skm) -> bool {
        let (Some(col), Some(poly)) = (col, self.wall_poly) else {
            return false;
        };
        if !self.wall_interact
            || self
                .shape_yaw
                .wrapping_sub(self.wall_yaw.wrapping_add(i16::MIN))
                .unsigned_abs()
                >= 0x3000
            || !matches!(col.surface(poly).wall_type(), 5 | 6)
        {
            return false;
        }
        let p = col.polys()[poly as usize];
        let vertices = col.vertices();
        let tri = [
            vertices[(p.v0 & 0x1fff) as usize],
            vertices[(p.v1 & 0x1fff) as usize],
            vertices[(p.v2 & 0x1fff) as usize],
        ];
        let cx = (tri.iter().map(|v| v.x as i32).min().unwrap()
            + tri.iter().map(|v| v.x as i32).max().unwrap())
            * 128;
        let cz = (tri.iter().map(|v| v.z as i32).min().unwrap()
            + tri.iter().map(|v| v.z as i32).max().unwrap())
            * 128;
        let n = col.normal(poly);
        let side = crate::wdiv::div_wrap(
            Wide::mul(self.pos[0] - cx, n[2] as i32).mul_sub(self.pos[2] - cz, n[0] as i32),
            32767,
        );
        // Each availability check decodes four poses. Only a usable tunnel
        // needs them, before offering crawl (including without an A press).
        if side.abs() >= 8 * 256 || !Self::crawl_clips_available(skm) {
            return false;
        }
        self.crawl_offer = true;
        if !input.a_press {
            return false;
        }
        // Project onto the native hole centerline, preserving wall-normal distance.
        let along = crate::wdiv::div_wrap(
            Wide::mul(self.pos[0], n[0] as i32)
                .mul_add(self.pos[1], n[1] as i32)
                .mul_add(self.pos[2], n[2] as i32),
            32767,
        );
        let dist = Wide::mul(p.dist as i32, 256).plus(along).abs().low();
        self.pos[0] = cx + crate::wdiv::mul_div(dist, n[0] as i32, 32767);
        self.pos[2] = cz + crate::wdiv::mul_div(dist, n[2] as i32, 32767);
        self.prev_pos = self.pos;
        self.shape_yaw = self.wall_yaw.wrapping_add(i16::MIN);
        self.yaw = self.shape_yaw;
        self.action = Action::CrawlEnter; self.crawl_eye_phase = 0;
        self.start_crawl_animation(skm, ANIM_TUNNEL_START, false);
        true
    }

    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[optimize(size)]
    fn action_crawl(&mut self, input: &Input, col: Option<&Col>, skm: &Skm) {
        match self.action {
            Action::CrawlEnter => {
                let finished = self.anim.frame == self.anim.end_frame;
                self.anim.update();
                if finished {
                    if self.crawl_anim_movement {
                        self.apply_crawl_root(skm);
                        self.crawl_anim_movement = false;
                    }
                    self.action = Action::Crawl;
                    // Native completion consumes an update before stick movement begins.
                }
            }
            Action::Crawl => {
                let crawl_wall = col
                    .zip(self.wall_poly)
                    .map(|(c, p)| matches!(c.surface(p).wall_type(), 5 | 6))
                    .unwrap_or(false);
                let diff = self
                    .shape_yaw
                    .wrapping_sub(self.wall_yaw)
                    .wrapping_add(if self.speed_xz < 0 { i16::MIN } else { 0 });
                if self.speed_xz != 0
                    && self.touching_wall
                    && crawl_wall
                    && diff.unsigned_abs() > 0x4000
                {
                    let reverse = self.speed_xz < 0;
                    self.shape_yaw = self
                        .wall_yaw
                        .wrapping_add(if reverse { 0 } else { i16::MIN });
                    self.yaw = self.shape_yaw;
                    self.action = Action::CrawlExit;
                    self.start_crawl_animation(
                        skm,
                        if reverse {
                            ANIM_TUNNEL_START
                        } else {
                            ANIM_TUNNEL_END
                        },
                        reverse,
                    );
                } else {
                    self.speed_xz = input.stick_y * 3 * ONE / 100; if self.speed_xz != 0 { self.crawl_eye_phase = self.crawl_eye_phase.wrapping_add(0xBB8); }
                }
            }
            Action::CrawlExit => {
                let finished = self.anim.frame == self.anim.end_frame;
                self.anim.update();
                if finished {
                    self.apply_crawl_root(skm);
                    self.crawl_anim_movement = false;
                    self.setup_idle(skm);
                }
            }
            _ => {}
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    fn apply_crawl_root(&mut self, skm: &Skm) {
        if !self.crawl_motion_active() {
            return;
        }
        let Some(root) = self.animation_root(skm) else {
            return;
        };
        if !self.crawl_adjust_start {
            let dx = root[0] - self.crawl_root[0];
            let dz = root[2] - self.crawl_root[2];
            let sin = fixed::sin(self.shape_yaw);
            let cos = fixed::cos(self.shape_yaw);
            // AnimTask_ActorMovement: raw joint translation * actor.scale (0.01).
            self.pos[0] += crate::wdiv::div_wrap(
                Wide::mul(dx, cos).mul_add(dz, sin).times(256),
                4096 * 100,
            );
            self.pos[2] += crate::wdiv::div_wrap(
                Wide::mul(dz, cos).mul_sub(dx, sin).times(256),
                4096 * 100,
            );
        }
        self.crawl_adjust_start = false;
        self.crawl_root = root;
    }
    // ── Player_ProcessSceneCollision ────────────────────────────────────────

    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    fn scene_collision(&mut self, col: Option<&Col>, dynamic:Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>, ev: &mut Events) {
        let Some(col) = col else {
            return;
        };
        let prev = [
            self.prev_pos[0] >> 8,
            self.prev_pos[1] >> 8,
            self.prev_pos[2] >> 8,
        ];
        let mut cur = self.pos_units();
        self.background_wall=None;
        let mut wall_col=col;
        let mut wall_translation=[0;3];
        let mut wall_poly=None;

        // Actor_UpdateBgCheckInfo FLAG_0: BgCheck_EntitySphVsWall3.
        match col.sph_vs_wall_q8(
            self.pos,
            prev,
            if self.is_crawling() {
                10
            } else {
                WALL_CHECK_RADIUS
            },
            if self.is_crawling() {
                15
            } else {
                WALL_CHECK_HEIGHT
            },
        ) {
            Some((res, poly)) => {
                (self.pos[0], self.pos[2]) = (res[0], res[2]);
                cur = self.pos_units();
                let n = col.normal(poly);
                self.wall_yaw = fixed::atan2s(n[2], n[0]);
                self.wall_poly = Some(poly);
                wall_poly=Some(poly);
                self.touching_wall = true;
            }
            None => self.touching_wall = false,
        }

        // The complete owner/geometry set was validated before this tick.
        // Resolve every native BG owner before the ONE static/dynamic floor choice.
        if let Some(set)=dynamic {
            // Holding a block (`is_push_action`) the check reaches 3 units further so the contact stays while Link stands still (the grab's stand-off is
            // the plain radius); a push of up to 3 units is left alone, a deeper one is undone as always.
            let slack=3*i32::from(self.is_push_action());
            let (resolved,hit)=set.walls(self.pos,prev,
                if self.is_crawling(){10}else{WALL_CHECK_RADIUS+slack},
                if self.is_crawling(){15}else{WALL_CHECK_HEIGHT})
                .expect("validated background geometry");
            if (resolved[0]-self.pos[0]).abs()>slack<<8{self.pos[0]=resolved[0];}
            if (resolved[2]-self.pos[2]).abs()>slack<<8{self.pos[2]=resolved[2];}
            cur=self.pos_units();
            if let Some(hit)=hit {
                self.background_wall=Some(hit);
                let geometry=set.geometry_for(hit.handle,hit.actor).expect("validated wall owner");
                let n=geometry.collision.normal(hit.poly);
                self.wall_yaw=fixed::atan2s(n[2],n[0]);self.touching_wall=true;
                self.wall_poly=None;
                wall_col=geometry.collision;wall_translation=geometry.origin;
                wall_poly=Some(hit.poly);
            }
        }
        if let Some((base_y,_))=col.entity_ceiling(cur,if self.is_crawling(){30}else{CEILING_CHECK_HEIGHT}) {
            if base_y!=cur[1]{self.pos[1]=base_y<<8;self.vel_y=0;cur=self.pos_units();}
        }
        if let Some(set)=dynamic {
            let (resolved,_)=set.ceiling(cur,if self.is_crawling(){30}else{CEILING_CHECK_HEIGHT})
                .expect("validated ceiling owner");
            if resolved[1]!=cur[1]{self.pos[1]=resolved[1]<<8;self.vel_y=0;cur=self.pos_units();}
        }

        // FLAG_2 floor: func_8002E2AC. Probe from prevPos.y + 50.
        let probe_y = prev[1] + 50;
        self.ground_touch = false;
        self.ground_leave = false;
        self.background_floor=None;
        let mut selected_floor=col.entity_floor(cur[0],probe_y,cur[2])
            .map(|(y,poly)|(col,y,poly,false));
        if let Some(set)=dynamic {
            if let Some(hit)=set.floor([cur[0],probe_y,cur[2]],selected_floor.map(|(_,y,_,_)|y))
                .expect("validated floor owner") {
                self.background_floor=Some(hit);
                let geometry=set.geometry_for(hit.handle,hit.actor).expect("validated floor owner");
                selected_floor=Some((geometry.collision,hit.y,hit.poly,true));
            }
        }
        match selected_floor {
            None => {
                self.floor_y = BGCHECK_Y_MIN;
                self.floor_poly = None;
                self.leave_ground_check(BGCHECK_Y_MIN);
            }
            Some((_,fy,poly,is_dynamic)) => {
                self.floor_y = fy;
                self.floor_poly = (!is_dynamic).then_some(poly);
                let diff = fy - cur[1];
                if diff >= 0 {
                    // On or below the ground: snap up.
                    self.pos[1] = fy << 8;
                    if self.vel_y <= 0 {
                        if !self.on_ground {
                            self.ground_touch = true;
                        } else if self.gravity < 0 {
                            // UPDBGCHECKINFO_FLAG_3: keep a downward bias so
                            // slopes stay "touched".
                            self.vel_y = -4 * ONE;
                        } else {
                            self.vel_y = 0;
                        }
                        self.on_ground = true;
                    }
                } else {
                    self.leave_ground_check(diff);
                }
            }
        }
        let cur = self.pos_units();
        self.ydist_to_floor = cur[1] - self.floor_y;
        let wet = col.water_surface(cur[0], cur[2], self.water_room);
        self.water_depth = wet.map_or(swim::NO_WATER, |(y, _)| y * 256 - self.pos[1]);
        self.camera_request(col, wet);

        // Player_HandleExitsAndVoids: an exit poly under Link's feet.
        if let Some((floor_col,_,poly,_)) = selected_floor {
            if let Some(entrance) = floor_col.exit_entrance(poly) {
                // Airborne high above the exit floor: not yet.
                let airborne_skip = !self.on_ground && self.ydist_to_floor > 100;
                if !airborne_skip {
                    ev.exit = Some(entrance);
                    ev.exit_yaw = floor_col.floor_conveyor_yaw(poly);
                }
            }
        }

        // Wall interaction (BGCHECKFLAG_PLAYER_WALL_INTERACT) + the wall speed
        // cap `unk_880`.
        self.wall_interact = false; self.touch_push_wall = false;
        if self.touching_wall {
            // Player_PosVsWallLineTest with sInteractWallCheckOffset =
            // (0, 18, wallCheckRadius + 10), relative to the shape yaw.
            let reach = WALL_CHECK_RADIUS + 10;
            let a = [cur[0], cur[1] + 18, cur[2]];
            let b = [
                cur[0] + ((fixed::sin(self.shape_yaw) * reach) >> 12),
                cur[1] + 18,
                cur[2] + ((fixed::cos(self.shape_yaw) * reach) >> 12),
            ];
            let a=core::array::from_fn(|i|a[i]-wall_translation[i]);
            let b=core::array::from_fn(|i|b[i]-wall_translation[i]);
            if let Some(hit) = wall_col.entity_wall_line_test(a, b) {
                self.wall_interact = true; self.touch_push_wall = wall_col.surface(hit.poly).wall_type() == 7;
                if wall_poly != Some(hit.poly) {
                    let n = wall_col.normal(hit.poly);
                    // The interaction ray can select a different face than the
                    // sphere. Keep the polygon and yaw in the same owner space.
                    if let Some(wall) = &mut self.background_wall {
                        wall.poly = hit.poly;
                    } else {
                        self.wall_poly = Some(hit.poly);
                    }
                    self.wall_yaw = fixed::atan2s(n[2], n[0]);
                }
            }
            let wall_back = self.wall_yaw.wrapping_add(0x7FFF).wrapping_add(1); // wallYaw + 0x8000
            let yaw_diff = self.yaw.wrapping_sub(wall_back);
            self.world_yaw_to_wall = yaw_diff.unsigned_abs();
            // vSpeedScale = sWorldYawToTouchedWall * 0.00008 (Q12: * 0.32768)
            let speed_scale = wall_speed_scale(self.world_yaw_to_wall);
            if !self.on_ground || speed_scale >= ONE {
                self.speed_cap = self.run_speed_limit();
            } else {
                let cap = fixed::mul(self.run_speed_limit(), speed_scale);
                self.speed_cap = if cap < ONE / 10 { ONE / 10 } else { cap };
            }
        } else {
            self.speed_cap = self.run_speed_limit();
        }

        // Floor pitch along the movement yaw (used by the speed calc):
        // floorPitch = Math_Atan2S(1.0, (-(nx*sin) - (nz*cos)) / ny).
        if self.on_ground {
            if let Some((floor_col,_,poly,_)) = selected_floor {
                let n = floor_col.normal(poly);
                if n[1] != 0 {
                    let s = fixed::sin(self.yaw);
                    let c = fixed::cos(self.yaw);
                    // Q15 normal * Q12 trig -> Q27; keep Q12 after / ny (Q15).
                    let num = -((n[0] * s) >> 12) - ((n[2] * c) >> 12); // Q15
                    let v = fixed::div_wide_i32(Wide::of(num).shl_by(12), n[1]); // Q12
                    self.floor_pitch = fixed::atan2s(ONE, v as i32);
                } else {
                    self.floor_pitch = 0;
                }
            }
        } else {
            self.floor_pitch = 0;
        }
        self.floor_effect = selected_floor.map_or(0, |(floor_col, _, poly, _)| floor_col.surface(poly).floor_effect() as u8);
        self.floor_type = selected_floor.map_or(0, |(floor_col, _, poly, _)| floor_col.surface(poly).floor_type() as u8);
        self.floor_normal = selected_floor.map(|(floor_col, _, poly, _)| floor_col.normal(poly).map(|n| n as i16));
    }

    /// `func_8002E234`: leaving the ground when the floor drops more than 11
    /// units away.
    fn leave_ground_check(&mut self, floor_diff: i32) {
        if self.on_ground && floor_diff < -11 {
            self.on_ground = false;
            self.ground_leave = true;
            // UPDBGCHECKINFO_FLAG_4: no downward speed carried into the fall.
            if self.vel_y < 0 {
                self.vel_y = 0;
            }
        }
    }

    // ── func_8083AA10 ───────────────────────────────────────────────────────

    fn check_leave_ground(&mut self, col: Option<&Col>, skm: &Skm, bank: Option<&Skm>) {
        let cur_y = self.pos[1] >> 8;
        self.fall_distance = self.fall_start_height - cur_y;
        if self.on_ground {
            self.fall_start_height = cur_y;
            return;
        }
        if matches!(self.action, Action::Fall | Action::Sword | Action::Hop) {
            return;
        }
        // Player_SetupAction(Player_Action_8084411C, 1). Classic keeps the original's run off an edge (func_8083A4A8); in Modern (`manual`) only the jump button launches him.
        let yaw_diff = self.yaw.wrapping_sub(self.shape_yaw);
        self.setup_action(Action::Fall);
        if self.ground_leave && !self.manual
            && self.ydist_to_floor > 20
            && yaw_diff.unsigned_abs() < 0x2000
            && self.speed_xz > 3 * ONE
        {
            // func_8083A4A8: running off a ledge auto-jumps.
            let anim = if yaw_diff.unsigned_abs() < 0x1000 && self.speed_xz > 4 * ONE {
                ANIM_RUN_JUMP
            } else {
                ANIM_JUMP
            };
            let launch = if self.speed_xz > IREG66 {
                IREG67
            } else {
                IREG68 + (IREG69 * self.speed_xz) / 1000
            };
            // func_80838940
            self.anim.play_once(skm, anim);
            self.vel_y = launch;
            self.on_ground = false;
            self.av2 = 1;
            self.jumped = true;
            return;
        }
        // func_8083A6AC over a drop deeper than unk_34; else he falls in the landing_wait pose.
        if self.ydist_to_floor > LEDGE_GRAB_MIN_DROP && self.try_walk_off_hang(col, bank) {
            return;
        }
        self.anim.play_loop(skm, ANIM_LANDING_WAIT);
    }

    /// `func_8083A6AC`: Link left the ground slowly (no auto jump) over a drop deeper than `unk_34`. The line from his position to 5
    /// units past `prevPos`, at his height, meets the face of the ledge he stepped off: a wall (`|normal.y| < 600`) that `func_8083A5C4`
    /// puts him 1 unit into, facing out along its normal, and he slips over the edge (`link_normal_fall`) into the hang of
    /// `Player_Action_8084BBE4` (the ledge actions run it, [`ledge`]). Not within 80 units over water (`depthInWater < -80`).
    /// The clips are the universal bank's (94, 95: the same in both weapon variants). Scene walls only: the original also tests
    /// the Dyna owners. A climbable wall (WALL_FLAG_3) leads into the free climb with `Fclimb_startB` there, which the bank does not
    /// carry: he falls instead.
    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[optimize(size)]
    fn try_walk_off_hang(&mut self, col: Option<&Col>, bank: Option<&Skm>) -> bool {
        let (Some(col), Some(bank)) = (col, bank) else { return false };
        if self.water_depth >= -80 * 256 || bank.num_anims != crate::sword::CLIP_BANK_ANIMS {
            return false;
        }
        let d = [self.prev_pos[0] - self.pos[0], self.prev_pos[2] - self.pos[2]];
        let len = fixed::hypot(d[0], d[1]);
        let past = |i: usize| (self.prev_pos[i * 2] + if len != 0 { d[i] * (5 * 256) / len } else { 0 }) >> 8;
        let cur = self.pos_units();
        let Some(hit) = col.entity_wall_line_test(cur, [past(0), cur[1], past(1)]) else { return false };
        let p = &col.polys()[hit.poly as usize];
        if (p.ny as i32).abs() >= 600 || col.surface(hit.poly).wall_flags().map_or(false, |flags| flags & 8 != 0) {
            return false;
        }
        let offset = Self::wall_distance_q8(p, self.pos) + 256;
        self.pos[0] -= Self::along_normal(offset, p.nx as i32);
        self.pos[2] -= Self::along_normal(offset, p.nz as i32);
        self.setup_action(Action::LedgeHang);
        self.ledge_bank_pose = true;
        self.speed_xz = 0;
        self.vel_y = 0;
        self.anim.play_once(bank, ledge::WALK_OFF_FALL);
        movement_sound(0x0830); // Player_PlaySfx(NA_SE_PL_SLIPDOWN) only on a walk-off.
        movement_sound(0x6823); // NA_SE_VO_LI_HANG, child.
        self.ledge_base_root = LEDGE_BASE_ROOT;
        self.yaw = fixed::atan2s(p.nz as i32, p.nx as i32);
        self.shape_yaw = self.yaw;
        true
    }

    /// A ledge clip of the weapon variant is playing, so the variant may not swap: every ledge action but the walk-off hang's own fall and
    /// loop (94, 95), which both variants share.
    pub fn ledge_variant_in_use(&self) -> bool {
        self.is_ledge_action() && !(self.action == Action::LedgeHang && matches!(self.anim.anim, 94 | 95))
    }

    // ── Player_ProcessControlStick / Player_GetMovementSpeedAndYaw ─────────

    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    fn process_stick(&mut self, input: &Input, cam_input_yaw: i16) {
        // Lib_GetControlStickData
        let mut mag = fixed::hypot(input.stick_x, input.stick_y);
        if mag > STICK_MAX {
            mag = STICK_MAX;
        }
        // sControlStickAngle = Math_Atan2S(relY, -relX)
        let angle = if mag == 0 {
            0
        } else {
            fixed::atan2s(input.stick_y, -input.stick_x)
        };
        self.stick_mag = mag;
        self.stick_angle = angle;
        let world_yaw = cam_input_yaw.wrapping_add(angle);
        self.stick_world_yaw = world_yaw;
        self.stick_idx = (self.stick_idx + 1) % 4;
        let dir = if mag < STICK_DIR_MIN {
            STICK_DIR_NONE
        } else {
            // (u16)((s16)(worldYaw - shape.rot.y) + 0x2000) >> 14
            ((world_yaw.wrapping_sub(self.shape_yaw).wrapping_add(0x2000) as u16) >> 14) as i8
        };
        self.stick_dirs[self.stick_idx] = dir;
        // (u16)(sControlStickAngle + 0x2000) >> 9, or -1 under the stick threshold.
        self.stick_spin[self.stick_idx] = if mag < STICK_DIR_MIN { -1 } else { ((angle as u16).wrapping_add(0x2000) >> 9) as i8 };
    }

    /// `Player_CanSpinAttack`: the last four stick samples sweep one way through at least ten steps each (a circle).
    #[inline]
    pub fn can_spin(&self) -> bool {
        let mut a = [0i32; 4];
        for (out, &angle) in a.iter_mut().zip(self.stick_spin.iter()) {
            if angle < 0 { return false; }
            *out = i32::from(angle) * 2;
        }
        let first = (a[0] - a[1]) as i8;
        if first.unsigned_abs() < 10 { return false; }
        for i in 1..3 {
            let step = (a[i] - a[i + 1]) as i8;
            if step.unsigned_abs() < 10 || (i32::from(step) * i32::from(first)) < 0 { return false; }
        }
        true
    }

    #[inline]
    fn stick_dir(&self) -> i8 {
        self.stick_dirs[self.stick_idx]
    }


    /// `Player_CalcSpeedAndYawFromControlStick` + `Player_GetMovementSpeedAndYaw`
    /// (no lock-on): `(speed_target Q12, yaw_target, stick_active)`.
    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    fn speed_and_yaw(&self, mode: SpeedMode, cam_input_yaw: i16) -> (i32, i16, bool) {
        let mag = self.stick_mag << 12; // Q12
        let mut speed;
        if mode == SpeedMode::Curved {
            speed = mag - 20 * ONE;
            if speed < 0 {
                speed = 0;
            } else {
                // temp = 1 - cos(speed * 450); speed = temp^2 * 30 + 7
                let ang = ((speed >> 12) * 450) as i16;
                let temp = ONE - fixed::cos(ang);
                speed = fixed::mul(temp, temp) * 30 + 7 * ONE;
            }
        } else {
            speed = (mag * 8) / 10;
        }
        if self.stick_mag != 0 {
            (self.move_speed(speed), self.stick_angle.wrapping_add(cam_input_yaw), true)
        } else {
            (0, self.shape_yaw, false)
        }
    }

    /// The tail of `Player_GetMovementSpeedAndYaw` for a stick that is out: `speed * 0.14 - 8 * floorPitchInfluence^2`,
    /// clamped to [0, speedCap], `floorPitchInfluence = CLAMP(sin(floorPitch), 0, 0.6)`.
    #[inline(always)]
    fn move_speed(&self, speed: i32) -> i32 {
        let inf = fixed::clamp(fixed::sin(self.floor_pitch), 0, (6 * ONE) / 10);
        fixed::clamp(fixed::mul(speed, (14 * ONE) / 100) - 8 * fixed::mul(inf, inf), 0, self.speed_cap)
    }

    /// Match the linear movement target used by `func_80840058`. Uphill input can still yield zero speed.
    #[inline(always)]
    pub fn charge_walk_target(&self, previous_turn: i16, facing: Option<i16>) -> (i32, i16, i8) {
        let speed = if self.stick_mag == 0 { 0 } else { self.move_speed((self.stick_mag << 12) * 8 / 10) };
        if speed == 0 && previous_turn.unsigned_abs() <= 400 { return (0, self.yaw, 0); }
        let side = previous_turn != 0 || self.stick_angle.unsigned_abs().wrapping_sub(0x2000) < 0x4000;
        let yaw = if self.stick_mag == 0 { facing.unwrap_or(self.shape_yaw) } else { self.stick_world_yaw };
        (speed, yaw, if side { -1 } else { 1 })
    }

    // ── Action setup helpers ────────────────────────────────────────────────

    /// `Player_SetupAction`: switch actions, clearing the per-action vars. Inlined
    /// into the Player and Player-action partitions alike (no partition may call the other).
    #[inline(always)]
    /// Player_Action_Idle with `fallDamageStunTimer` running: the action handlers wait.
    fn fall_stunned(&self) -> bool {
        self.action == Action::Idle && self.fall_stun != 0
    }

    fn setup_action(&mut self, action: Action) -> bool {
        if action == self.action {
            return false;
        }
        self.action = action;
        if !self.is_ledge_action() {
            self.ledge_bank_pose = false;
            self.ledge_y_offset = 0;
        }
        self.av2 = 0;
        self.fall_stun = 0;
        self.bonked = false;
        true
    }

    /// Share action resets for the Player overlay's ground handlers. Other
    /// overlays call setup_action directly so they never call into this one.
    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    fn setup_player_action(&mut self, action: Action) {
        self.setup_action(action);
    }

    /// `func_8083C858`: start running (non-Z-target).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    fn setup_run(&mut self, skm: &Skm) {
        self.setup_action(Action::Run);
        self.anim.play_loop(skm, self.stance_clip(ANIM_RUN));
        self.run_blend = 0;
        self.run_cycle = 0;
    }

    /// `func_8083C8DC`.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    fn setup_run_facing(&mut self, yaw: i16, skm: &Skm) {
        self.shape_yaw = yaw;
        self.yaw = yaw;
        self.setup_run(skm);
    }

    /// `Player_SetupTurnInPlace`.
    fn setup_turn(&mut self, yaw: i16, skm: &Skm) {
        self.yaw = yaw;
        self.setup_player_action(Action::TurnInPlace);
        self.turn_rate = 1200;
        // LinkAnimation_Change(turn, 1.0, 0, 0, LOOP, -6).
        self.anim.play_loop_morph(skm, ANIM_TURN);
    }

    /// The spawn's clip (`func_80838E70`, which every start mode reaches: `Player_AnimPlayOnce(Player_GetIdleAnim)`): the idle played
    /// once from frame 0, so it ends and `Player_Action_Idle` picks the next one. [`AnimPlayer::new`]'s one-frame placeholder loops
    /// on frame 0 and never ends.
    pub fn start_idle(&mut self, skm: &Skm) {
        self.anim.play_once(skm, self.stance_clip(ANIM_IDLE));
    }

    /// Player_StartMode_MoveForwardSlow starts at speed 2 before the first
    /// integration. Player_Action_80845CA4 keeps that speed for 15 updates.
    /// The scene's arrival clock alone releases control back to the stick.
    #[inline(always)]
    pub fn arrival_step(&mut self, mode: u8, ticks_left: u8) {
        self.slow_arrival = mode == 14 && ticks_left != 0;
        if self.slow_arrival && ticks_left == 15 {
            self.action = Action::Run;
            self.speed_xz = 2 * ONE;
        }
    }

    /// `func_8083C0E8`: idle with the idle animation played once.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    fn setup_idle(&mut self, skm: &Skm) {
        self.idle_here(skm);
    }
    /// [`Self::setup_idle`]'s body, inlined where another image ends an action (the hop's flight in the Sword image).
    #[inline(always)]
    fn idle_here(&mut self, skm: &Skm) {
        self.setup_action(Action::Idle);
        self.anim.play_once(skm, self.stance_clip(ANIM_IDLE));
        self.yaw = self.shape_yaw;
    }

    /// `func_80853080`: idle, morphing into the idle animation (`Player_AnimChangeOnceMorph`).
    fn setup_idle_morph(&mut self, skm: &Skm) {
        self.setup_player_action(Action::Idle);
        self.anim.play_once_morph(skm, self.stance_clip(ANIM_IDLE), ONE);
        self.yaw = self.shape_yaw;
    }

    /// `func_8083C0B8`: run -> idle with the `walk_end` brake animation
    /// (`func_8083BF50`) chosen from the run cycle phase.
    fn setup_brake(&mut self, skm: &Skm) {
        self.brake_here(skm);
    }

    /// [`Self::setup_brake`]'s body, inlined where another image walks Link (the blue warp, in Gohma's image).
    #[inline(always)]
    fn brake_here(&mut self, skm: &Skm) {
        self.setup_action(Action::Idle);
        let mut phase = self.run_cycle - 3 * ONE;
        if phase < 0 {
            phase += 29 * ONE;
        }
        let anim = if phase < 14 * ONE {
            ANIM_WALK_END_L
        } else {
            ANIM_WALK_END_R
        };
        self.anim.play_once(skm, anim);
        self.yaw = self.shape_yaw;
    }

    /// `Player_SetupRoll`.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    fn setup_roll(&mut self, skm: &Skm) {
        self.setup_player_action(Action::Roll);
        // LinkAnimation_PlayOnceSetSpeed(landing_roll, FRAMERATE_CONST(1.25, 1.5))
        self.anim.play_once_speed(skm, ANIM_ROLL, (125 * ONE) / 100);
    }

    /// `Player_DecelerateToZero`.
    #[inline]
    fn decelerate_to_zero(&mut self) -> bool {
        fixed::step_to(&mut self.speed_xz, 0, DECELERATE_RATE)
    }

    /// `Player_ActionHandler_Talk`: accept a talk offer on A (on the ground).
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    fn handler_talk(&mut self, skm: &Skm, ev: &mut Events) -> bool {
        if !self.on_ground { return false; }
        let offer = match self.talk_offer {
            // forceTalkToNavi: the lock-on and the talk offer are dropped, Navi talks at once (an Elf_Msg spot's forced text).
            _ if self.navi_forced && self.navi_text != 0 => TalkOffer { actor: crate::navi::TALK_HANDLE, text_id: self.navi_text, xz_dist: 0, npc: false, auto: true },
            Some(offer) if self.a_press || offer.auto => offer,
            // A carried rock or pot blocks voluntary C-up, not a forced Navi conversation.
            _ if self.c_up_press && self.navi_text != 0 && !self.carrying => TalkOffer { actor: crate::navi::TALK_HANDLE, text_id: self.navi_text, xz_dist: 0, npc: false, auto: false },
            _ => return false,
        };
        let npc = offer.npc;
        // Player_StartTalking -> Player_SetupTalk
        self.setup_action(Action::Talk);
        self.talk_actor = Some(offer.actor);
        self.talk_closing = false;
        self.talk_npc = npc;
        self.speed_xz = 0;
        if npc {
            self.anim.play_once(skm, ANIM_TALK);
        } else {
            self.anim.play_loop(skm, ANIM_IDLE);
        }
        ev.talk = Some((offer.actor, offer.text_id));
        true
    }

    /// `Player_ActionHandler_Roll`: A with the stick forward rolls
    /// (`Player_TryRoll`; FLOOR_TYPE_7 floors excluded -- not in Kokiri).
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    fn handler_roll(&mut self, skm: &Skm) -> bool {
        if !self.a_press {
            return false;
        }
        if self.stick_dir() == STICK_DIR_FORWARD {
            self.setup_roll(skm);
            return true;
        }
        if !self.hostile_lock {
            self.a_idle = if self.put_away_wait == 0 && self.holds_item { AIdle::PutAway } else { AIdle::Navi };
        }
        false
    }

    // ── Player_Action_Idle ──────────────────────────────────────────────────

    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    fn action_idle(&mut self, cam_yaw: i16, skm: &Skm, ev: &mut Events) {
        // LinkAnimation_Once only reports a held frame if it was already
        // at the end on entry. Reaching frame 8 does not count as a shake.
        let held = self.anim.frame == self.anim.end_frame;
        let finished = self.anim.update();
        if self.fall_stun != 0 {
            // `fallDamageStunTimer`: each update the held landing frame counts it down; at 0 the clip plays on to its end and
            // the handlers come back. Include the last -40 before the timer expires.
            if held {
                self.fall_stun -= 1;
                self.landing_model_y = if self.fall_stun & 1 != 0 { 40 } else { -40 };
                if self.fall_stun == 0 {
                    self.anim.end_frame = self.anim.length - ONE;
                }
            }
            if self.fall_stun != 0 {
                self.decelerate_to_zero();
            } else {
                self.idle_handlers(cam_yaw, skm, ev);
            }
            return;
        }
        // A stance change (the stick comes out) swaps the idle clip at once instead of after the 89 frames of the one playing.
        let idle = self.stance_clip(ANIM_IDLE);
        if finished {
            self.choose_next_idle(skm, idle);
        } else if self.anim.anim != idle && stance::is_idle(self.anim.anim) {
            self.anim.play_once(skm, idle);
        }
        self.idle_handlers(cam_yaw, skm, ev);
    }

    /// `Player_ChooseNextIdleAnim`: every other idle loop (`idleType` 0, 1) is a fidget, picked from the room's environment type or,
    /// four times in five, a common one; while health is critical, the critical-health start once, then its loop. Played once at two
    /// thirds speed, morphing out of the pose before (`LinkAnimation_Change(..., 2/3, ..., ANIMMODE_ONCE, -6)`). A lock-on never reaches
    /// here (the focus actions own Link then). The fidget clips are the free-hands ones (`sFidgetAnimations[type][1]`); animation type
    /// 1, which the original gives the sword-in-hand row `[0]` (with the sword swing and the shield fidget), plays them too, as it plays
    /// the free locomotion clips in this port. Environment types 1 to 3 (cold, warm, hot) have no room in the slice: the default idle.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    fn choose_next_idle(&mut self, skm: &Skm, idle: u8) {
        let anim = if !self.health_critical && { self.idle_type = (self.idle_type + 1) & 1; self.idle_type != 0 } {
            idle
        } else if self.carrying {
            idle
        } else if self.health_critical {
            if self.idle_type >= 0 { self.idle_type = -1; FIDGET_HEAT1 } else { FIDGET_HEAT2 }
        } else {
            // Rand_ZeroOne() * 5: Rand_Next, then the top 23 bits as the fraction.
            self.fidget_seed = self.fidget_seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            match ((self.fidget_seed >> 9) * 5) >> 23 {
                // FIDGET_ADJUST_TUNIC and FIDGET_TAP_FEET are taken whatever the hands hold; the sword swing (0) and the shield (3) need
                // the shield hand (PLAYER_MODELTYPE_RH_SHIELD, animation type 1), whose clips the bank does not have: the room's fidget.
                1 => FIDGET_TUNIC,
                2 => FIDGET_TAP,
                _ => match self.environment { 0 => FIDGET_LOOK, 4..=6 => FIDGET_STRETCH, _ => idle },
            }
        };
        // A bank without the fidgets (the adult's) keeps the default idle.
        let anim = if usize::from(anim) < skm.anims().len() { anim } else { idle };
        self.anim.play_once_morph(skm, anim, ONE * 2 / 3);
    }

    /// `Player_Action_Idle` after its clip: the deceleration, the handlers, the turn. The slide's end clip runs it too (`slope.rs`).
    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[optimize(size)]
    fn idle_handlers(&mut self, cam_yaw: i16, skm: &Skm, ev: &mut Events) {
        self.decelerate_to_zero();

        // When interrupting defense, Talk was checked before the sword.
        // A can only claim a forward roll, never ordinary idle's put-away
        // or Navi fallback. Recoil does not initiate a run when A loses.
        if self.action == Action::Guard {
            if self.a_press && (self.hostile_lock || self.floor_type == 7 || self.stick_dir() != STICK_DIR_FORWARD) {
                return;
            }
        } else if self.handler_talk(skm, ev) {
            return;
        }
        if self.handler_roll(skm) { return; }

        let (speed_target, yaw_target, _) = self.speed_and_yaw(SpeedMode::Curved, cam_yaw);
        if speed_target != 0 {
            self.setup_run_facing(yaw_target, skm);
            return;
        }
        let yaw_diff = yaw_target.wrapping_sub(self.shape_yaw);
        if yaw_diff.unsigned_abs() > 800 {
            self.setup_turn(yaw_target, skm);
            return;
        }
        fixed::scaled_step_to_s(&mut self.shape_yaw, yaw_target, 1200);
        self.yaw = self.shape_yaw;
    }

    // ── Player_Action_TurnInPlace ───────────────────────────────────────────

    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[optimize(size)]
    fn action_turn(&mut self, cam_yaw: i16, skm: &Skm, _ev: &mut Events) {
        self.anim.update();
        let (speed_target, yaw_target, _) = self.speed_and_yaw(SpeedMode::Curved, cam_yaw);
        // (decomp @bug: speedXZ is not touched in this action.)
        if speed_target != 0 {
            self.shape_yaw = yaw_target;
            self.setup_run(skm);
        } else if fixed::scaled_step_to_s(&mut self.shape_yaw, yaw_target, self.turn_rate) {
            self.setup_idle(skm);
        }
        self.yaw = self.shape_yaw;
    }

    // ── Player_Action_80842180 (run) ────────────────────────────────────────

    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    fn action_run(&mut self, cam_yaw: i16, skm: &Skm, ev: &mut Events) {
        self.shape_follows_yaw = true;
        self.run_anim(skm);

        // A scripted entrance uses entranceSpeed, not a curved stick target.
        if self.slow_arrival { return; }

        // sActionHandlerList8: ... TALK ... -ROLL
        if self.handler_talk(skm, ev) || self.handler_roll(skm) {
            return;
        }

        let (mut speed_target, mut yaw_target, _) = self.speed_and_yaw(SpeedMode::Curved, cam_yaw);

        // func_8083C484: a near-reversal decelerates first.
        let yaw_diff = self.yaw.wrapping_sub(yaw_target);
        if yaw_diff.unsigned_abs() > 0x6000 {
            if self.decelerate_to_zero() {
                speed_target = 0;
                yaw_target = self.yaw;
            } else {
                return;
            }
        }

        // func_8083DF68: accelerate / turn.
        fixed::asym_step_to(&mut self.speed_xz, speed_target, ACCEL, (15 * ONE) / 10);
        fixed::scaled_step_to_s(&mut self.yaw, yaw_target, RUN_YAW_STEP);
        // func_8083DDC8: the lean into the run and its turns.
        if self.speed_xz > 5 * ONE {
            self.focus.head.lean(self.speed_xz, self.yaw.wrapping_sub(self.shape_yaw));
        }

        if self.speed_xz == 0 && speed_target == 0 {
            self.setup_brake(skm);
        }
    }

    /// `func_80841EE4` + `func_8084029C`: drive the walk/run cycle from the
    /// speed. `run_cycle` is the 29-frame walk phase; the run clip is sampled
    /// at `phase * 20/29`. The run share is `0.8 * (speed - 3.7)`.
    /// Keep the dominant clip for action transitions, but feed the other
    /// clip to the pose mixer too, exactly while both have positive weight.
    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[optimize(size)]
    fn run_anim(&mut self, skm: &Skm) {
        let blend; // temp1: run weight
        if self.run_blend < ONE {
            self.advance_run_cycle(REG35);
            self.run_blend += UPDATE_SCALE;
            if self.run_blend > ONE {
                self.run_blend = ONE;
            }
            blend = 0; // walk pose (the morph target during the first tick)
        } else {
            let over = self.speed_xz - RUN_ANIM_SPEED;
            if over < 0 {
                self.advance_run_cycle(REG35 + fixed::mul(REG36, self.speed_xz));
                blend = 0;
            } else {
                let w = fixed::mul(REG37, over);
                if w < ONE {
                    self.advance_run_cycle(REG35 + fixed::mul(REG36, self.speed_xz));
                    blend = w;
                } else {
                    self.advance_run_cycle((12 * ONE) / 10 + fixed::mul(REG38, over));
                    blend = ONE;
                }
            }
        }
        let run_frame = (self.run_cycle * 20) / 29;
        let (primary, frame, secondary, other, weight) = if blend >= ONE / 2 {
            (ANIM_RUN, run_frame, ANIM_WALK, self.run_cycle, ONE - blend)
        } else {
            (ANIM_WALK, self.run_cycle, ANIM_RUN, run_frame, blend)
        };
        let primary = self.stance_clip(primary);
        if self.anim.anim != primary {
            self.anim.play_loop(skm, primary);
        }
        self.anim.set_frame(frame);
        self.anim.morph_weight = weight;
        if weight != 0 {
            self.anim.morph_anim = self.stance_clip(secondary);
            self.anim.morph_frame = other;
        }
    }

    /// The walk of a cutscene that moves Link itself (the blue warp's `func_80845BA0`): the walk cycle at `speed` (Q12, under the run's
    /// 3.7), and the brake on the update he stops.
    #[inline(always)]
    pub(crate) fn cue_walk(&mut self, skm: &Skm, speed: i32) {
        if speed == 0 { self.brake_here(skm); return; }
        self.run_cycle_by(REG35 + fixed::mul(REG36, speed));
        let walk = self.stance_clip(ANIM_WALK);
        if self.anim.anim != walk { self.anim.play_loop(skm, walk); }
        self.anim.set_frame(self.run_cycle);
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    fn advance_run_cycle(&mut self, rate: i32) {
        self.run_cycle_by(rate);
    }

    /// `func_8084029C`: step the cycle by `rate * R_UPDATE_RATE * 0.5`, clamped
    /// to +-7.25 frames, wrapping in [0, 29).
    #[inline(always)]
    fn run_cycle_by(&mut self, rate: i32) {
        let mut step = fixed::mul(rate, UPDATE_SCALE);
        step = fixed::clamp(step, -(725 * ONE) / 100, (725 * ONE) / 100);
        let before = self.run_cycle;
        self.run_cycle += step;
        if self.run_cycle < 0 {
            self.run_cycle += 29 * ONE;
        } else if self.run_cycle >= 29 * ONE {
            self.run_cycle -= 29 * ONE;
        }
        // A foot comes down 3 and 17 frames into the cycle (the same split `setup_brake` reads the
        // stride from); a step this tick that carries the cycle across either one is a footstep.
        if fixed::foot_down(before, self.run_cycle, step) {
            self.step_event = true;
        }
    }

    /// Scripted foot plants use the same floor material and step receipt as the walk cycle.
    #[inline(always)]
    pub(crate) fn cue_footfall(&mut self) {
        self.step_event = true;
    }

    /// Whether a foot came down during the last tick (clears the flag): the cue for a footstep sound.
    #[inline]
    pub fn take_step(&mut self) -> bool {
        // Both are taken: the walk of the Z-target (focus) movement has its own cycle.
        let stepped = core::mem::take(&mut self.step_event);
        self.focus.take_step() | stepped
    }

    // ── Player_Action_8084411C (midair + landing) ───────────────────────────

    pub(crate) fn enter_lethal_fall(&mut self, skm:&Skm) {
        if self.action!=Action::Fall {
            self.setup_action(Action::Fall);
            self.anim.play_loop(skm,ANIM_LANDING_WAIT);
            self.av2=1;
        }
    }

    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[optimize(size)]
    fn action_fall(&mut self, cam_yaw: i16, skm: &Skm, ev: &mut Events) {
        let (speed_target, yaw_target, _) = self.speed_and_yaw(SpeedMode::Linear, cam_yaw);
        if !self.on_ground {
            self.anim.update();
            // func_8083DFE0: air control.
            self.speed_xz = fixed::clamp(self.speed_xz, -self.run_speed_limit(), self.run_speed_limit());
            let yaw_diff = self.yaw.wrapping_sub(yaw_target);
            if yaw_diff.unsigned_abs() > 0x6000 {
                if fixed::step_to(&mut self.speed_xz, 0, ONE) {
                    self.yaw = yaw_target;
                }
            } else {
                fixed::asym_step_to(&mut self.speed_xz, speed_target, ONE / 20, ONE / 10);
                fixed::scaled_step_to_s(&mut self.yaw, yaw_target, 200);
            }
            if self.vel_y < 0 {
                if self.av2 >= 0 {
                    if self.touching_wall || self.av2 == 0 || self.fall_distance > 0 {
                        if self.ydist_to_floor > 800 { movement_sound(0x6827); } // NA_SE_VO_LI_FALL_S
                        // Falling pose: `landing` held on frame 0 (morphed in).
                        self.ledge_bank_pose = false;
                        self.anim.play_once_to(skm, ANIM_LANDING, 0);
                        self.av2 = -1;
                    }
                } else if self.av2 == -1 && self.fall_distance > 120 && self.ydist_to_floor > 280 {
                    self.av2 = -2;
                    movement_sound(0x6828); // NA_SE_VO_LI_FALL_L
                }
                // The ledge catch while falling past a wall runs after this action (`Player::tick`, `ledge::Stage::Catch`).
            }
        } else {
            // Landed.
            let mut anim = ANIM_LANDING;
            if self.anim.anim == ANIM_RUN_JUMP {
                anim = ANIM_RUN_JUMP_END;
            } else if self.fall_distance <= 80 {
                anim = ANIM_SHORT_LANDING;
            } else if self.fall_distance < 800 && self.stick_dir() == STICK_DIR_FORWARD {
                self.setup_roll(skm);
                return;
            }
            // func_80843E64: a fall of 400 units or more hurts, but onto FLOOR_TYPE 6 or 9: the caller takes half a heart (a heart
            // from 800) and shakes the camera (`Events::fall_impact`); Link lands in the landing clip held at frame 8 for 10 (20)
            // updates of Player_Action_Idle (`fallDamageStunTimer`). The caller applies feedback only if Link survives.
            fixed::step_to(&mut self.speed_xz, 0, ONE);
            let fall = if matches!(self.floor_type, 6 | 9) { 0 } else { self.fall_distance };
            if fall >= 400 {
                let impact = if self.fall_distance < 800 { 1 } else { 2 };
                ev.fall_impact = impact;
                self.setup_action(Action::Idle);
                self.anim.play_once(skm, ANIM_LANDING);
                self.anim.end_frame = 8 * ONE;
                self.fall_stun = if impact == 1 { 10 } else { 20 };
                self.yaw = self.shape_yaw;
                return;
            }
            if fall > 200 { ev.fall_impact = 4; }
            // func_8083A098 -> idle with the landing animation played once.
            self.setup_action(Action::Idle);
            self.anim.play_once(skm, anim);
            self.yaw = self.shape_yaw;
        }
    }

    // ── Player_Action_Roll ──────────────────────────────────────────────────

    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[optimize(size)]
    fn action_roll(&mut self, cam_yaw: i16, skm: &Skm, ev: &mut Events) {
        self.shape_follows_yaw = true;
        let finished = self.anim.update();

        if self.bonked {
            fixed::step_to(&mut self.speed_xz, 0, 2 * ONE);
            // Player_TryActionInterrupt(5.0): in the last 5 frames a new input
            // may interrupt; otherwise wait for the animation.
            let near_end = self.anim.end_frame - 5 * ONE <= self.anim.frame;
            let mut interrupted = false;
            if near_end {
                if self.handler_talk(skm, ev) || self.handler_roll(skm) {
                    return;
                }
                interrupted = self.speed_and_yaw(SpeedMode::Curved, cam_yaw).2;
            }
            if interrupted || finished {
                self.setup_player_action(Action::Idle); // func_80839FFC: let the roll / bonk play out.
            }
            return;
        }

        // Bonk: 7+ speed straight into a wall.
        if self.speed_xz >= 7 * ONE && self.wall_interact && self.world_yaw_to_wall < 0x2000 {
            self.anim.play_once(skm, ANIM_HIP_DOWN);
            self.speed_xz = -self.speed_xz; bonk(ev);
            self.bonked = true;
            return;
        }

        if self.anim.cur_frame() >= 20 {
            self.setup_player_action(Action::Idle); // func_80839FFC: let the roll / bonk play out.
            return;
        }

        let (mut speed_target, _, _) = self.speed_and_yaw(SpeedMode::Curved, cam_yaw);
        // Rolling is 1.5x the walking speed for the same stick, at least 3.0.
        speed_target = fixed::mul(speed_target, (15 * ONE) / 10);
        if speed_target < 3 * ONE || self.stick_dir() != STICK_DIR_FORWARD {
            speed_target = 3 * ONE;
        }
        // func_8083DF68(speedTarget, shape.rot.y)
        fixed::asym_step_to(&mut self.speed_xz, speed_target, ACCEL, (15 * ONE) / 10);
        fixed::scaled_step_to_s(&mut self.yaw, self.shape_yaw, RUN_YAW_STEP);
    }

    // ── Player_Action_Talk ──────────────────────────────────────────────────

    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[optimize(size)]
    fn action_talk(&mut self, skm: &Skm) {
        if self.talk_closing {
            // TEXT_STATE_CLOSING -> func_80853080
            self.talk_closing = false;
            self.textbox_btn_cooldown = 10;
            self.talk_actor = None;
            self.setup_idle_morph(skm);
            return;
        }
        if self.anim.update() && self.talk_npc {
            self.anim.play_loop(skm, ANIM_TALK_WAIT);
        }
    }
}

// The crawlspace camera. Kept apart at the end of the file so no function above it moves: the
// profile that guides the guest link is keyed by source line.
impl Player {
    /// The crawlspace view (`Camera_Subj4`): first person at the crawl line, looking along the tunnel, the eye
    /// lifting 3.8 units and leaning 3.2 ahead as he drags himself forward. The base height is about half the
    /// 30 unit hole (the scene's crawlspace points are not extracted). Returns (eye, at) in Q8 world units.
    pub fn crawl_camera(&self) -> Option<([i32; 3], [i32; 3])> {
        if !self.is_crawling() {
            return None;
        }
        const EYE_HEIGHT: i32 = 14 * 256;
        let (sin, cos) = (fixed::sin(self.shape_yaw), fixed::cos(self.shape_yaw));
        let lift = fixed::cos(self.crawl_eye_phase as i16).abs();
        let (up, ahead) = (973 * lift >> 12, 819 * lift >> 12);
        let eye = [
            self.pos[0] + (sin * ahead >> 12),
            self.pos[1] + EYE_HEIGHT + up,
            self.pos[2] + (cos * ahead >> 12),
        ];
        let at = [eye[0] + (sin * 25600 >> 12), eye[1], eye[2] + (cos * 25600 >> 12)];
        Some((eye, at))
    }
}

#[cfg(test)]
mod crawl_tests {
    use super::*;
    fn assets() -> (Vec<u32>, Vec<u32>) {
        fn aligned(name: &str) -> Vec<u32> {
            let bytes =
                std::fs::read(std::env::var(name).expect("native gameplay asset path required"))
                    .unwrap();
            assert_eq!(bytes.len() % 4, 0);
            bytes
                .chunks_exact(4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
                .collect()
        }
        (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"))
    }

    #[test]
    fn settled_charge_uses_the_previous_validated_shape_turn() {
        let (c, s) = assets();
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        let (_, clips) = focus::tests::actual_banks();
        let held = std::fs::read(std::env::var("OOT_SWORD_BANK").unwrap()).unwrap();
        let bank = crate::sword::Bank::parse(&held).unwrap();
        let moves = Box::leak(std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap().into_boxed_slice());
        // dx=0 uses parallel yaw. The standing action sees turn zero on
        // its first dispatch and the actual signed step on the second.
        for (dx, spin, parallel, forward, turn, class) in [
            (100, 1, 0, 0, 6000, 2), (-100, 1, 0, 0, -6000, 2),
            (100, 0, 0, 0, 0, 0), (0, 0, 400, 0, 400, 0), (0, 0, -400, 0, -400, 0),
            (0, 0, 401, 0, 401, 2), (0, 0, -401, 0, -401, 2),
            (0, 0, 1, 60, 1, 2), (0, 0, -1, 60, -1, 2), (0, 0, 0, 60, 0, 1),
        ] {
            let mut player = Player::new([65, 0, -235], 0);
            for _ in 0..4 { player.update(&Input::default(), 0, Some(&col), &skm); }
            let mut sword = crate::sword::Sword::new();
            sword.moves = Skm::new(moves);
            sword.equipped = true;
            assert!(sword.press_selected(&bank, true, true, -1, false, false, false));
            sword.b_held = true;
            for _ in 0..55 { sword.advance(&bank); }
            player.action = Action::Sword;
            let target = (dx != 0).then_some(focus::FocusTarget {
                owner: crate::dyna_owners::ActorOwner { profile: 1, slot: 0, generation: 1 },
                focus: crate::nf::w3([player.pos[0] + dx * 256, player.pos[1], player.pos[2]]),
            });
            for i in 0..3 {
                let focus = focus::FocusTick { bank: &clips, input: focus::FocusInput {
                    target, friendly: false, parallel: dx == 0, parallel_yaw: parallel,
                    reticle_spin: spin, rotation_blocked: true, model: crate::player_focus_bank::Model::OneHanded,
                }};
                let melee = crate::sword::Tick { sword: &mut sword, bank: &bank, edges: 0,
                    buttons: [0xff; 4], stick: &crate::player_items::Stick::new(), held: i < 2,
                    equipped: true, gameplay_owned: true, targeting: true, hostile: dx != 0, outdoors: true };
                let before = player.shape_yaw;
                player.update_tick_focus_background(&stick(0, i * forward, false), 0, Some(&col), &skm,
                    None, None, Some(melee), None, Some(focus), None);
                sword.advance_lower(&bank, &mut player);
                if i == 2 {
                    assert_eq!(sword.phase, crate::sword::Phase::Slash);
                    assert_eq!(player.shape_yaw, before, "no late charge turn after releasing the spin");
                    continue;
                }
                assert_eq!(sword.probe()[1] >> 16, if i == 0 { 0 } else { class });
                if i == 0 { assert_eq!(player.shape_yaw, turn); }
                assert_eq!((player.speed_xz, player.yaw), (0, 0));
            }
        }
    }

    #[test]
    fn a_locked_run_faces_the_lock_as_it_starts_and_the_movement_after() {
        let (c, s) = assets();
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        let (_, clips) = focus::tests::actual_banks();
        let mut player = Player::new([65, 0, -235], 0);
        for _ in 0..4 { player.update(&Input::default(), 0, Some(&col), &skm); }
        let mut facing = [0; 5];
        for shape in &mut facing {
            let tick = focus::FocusTick { bank: &clips, input: focus::tests::parallel(crate::player_focus_bank::Model::Free) };
            player.update_tick_focus_background(&stick(-24, 54, false), 0, Some(&col), &skm, None, None, None, None, Some(tick), None);
            *shape = player.shape_yaw;
        }
        let movement = player.yaw;
        assert!((3001..6000).contains(&movement), "{movement} {facing:?}");
        assert_eq!(facing, [0, 0, 3000, movement, movement]);
    }

    #[test]
    fn standing_charge_selects_the_next_action_before_its_first_stride() {
        let held = std::fs::read(std::env::var("OOT_SWORD_BANK").unwrap()).unwrap();
        let bank = crate::sword::Bank::parse(&held).unwrap();
        let clips = Box::leak(std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap().into_boxed_slice());
        for (x, y, axis) in [(0, 60, 1), (60, 0, 2), (-60, 0, 2), (0, 0, 0)] {
            let mut player = Player::new([0; 3], 0);
            let mut sword = crate::sword::Sword::new();
            sword.moves = Skm::new(clips);
            sword.equipped = true;
            assert!(sword.press_selected(&bank, true, true, -1, false, false, false));
            sword.b_held = true;
            for _ in 0..55 { sword.advance(&bank); }
            assert_eq!(sword.phase, crate::sword::Phase::Charge);
            let wait = sword.animation.anim;
            player.process_stick(&stick(x, y, false), 0);
            sword.advance_lower(&bank, &mut player);
            assert_eq!(sword.probe()[1] >> 16, axis);
            assert_eq!((sword.animation.anim, player.speed_xz, player.yaw), (wait, 0, 0), "input {x},{y}");
            sword.advance_lower(&bank, &mut player);
            assert_eq!(player.speed_xz > 0, axis != 0);
            assert_eq!(sword.animation.anim != wait, axis != 0);
        }
    }

    #[test]
    fn uphill_charge_wait_keeps_the_wait_pose_and_movement_yaw() {
        // Kokiri Forest, polygon 677. At this pitch the linear target reaches zero
        // through magnitude 8. A light backward push must not start a walking charge.
        let (col_words,skm_words)=assets();
        let col=Col::new(bytes(&col_words)).unwrap();
        let skm=Skm::new(bytes(&skm_words)).unwrap();
        let mut player=Player::new([-616,44,-22],0);
        for _ in 0..4 {player.update(&Input::default(),0,Some(&col),&skm);}
        assert!(player.on_ground && player.floor_poly==Some(677));
        let held=std::fs::read(std::env::var("OOT_SWORD_BANK").unwrap()).unwrap();
        let bank=crate::sword::Bank::parse(&held).unwrap();
        let clips=Box::leak(std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap().into_boxed_slice());
        let mut sword=crate::sword::Sword::new();
        sword.moves=Skm::new(clips);sword.equipped=true;
        assert!(sword.press_selected(&bank,true,true,-1,false,false,false));
        sword.b_held=true;
        for _ in 0..55 {sword.advance(&bank);}
        assert_eq!(sword.phase,crate::sword::Phase::Charge);
        let wait_clip=sword.animation.anim;
        assert!(!sword.charge_walking());
        let mut pad=PadState{mode:psx_pad::PadMode::Analog,..PadState::NONE};
        pad.sticks.left_y=138;
        let input=Input::from_pad(&pad,&PadState::NONE);
        assert_eq!(input.stick_y,-5);
        player.process_stick(&input,0);
        let (speed,yaw,class)=player.charge_walk_target(0, None);
        assert_eq!(speed,0);
        sword.set_walk_target(speed,yaw,class);
        sword.advance(&bank);
        sword.charge_walk(&bank,&mut player);
        assert_eq!((sword.charge_walking(),sword.animation.anim,player.yaw,player.speed_xz),(false,wait_clip,0,0));
        for (x,y,expected) in [(0,8,0),(8,0,0),(0,9,1),(9,0,-1)] {
            player.process_stick(&stick(x,y,false),0);
            let (speed,_,axis)=player.charge_walk_target(0, None);
            assert_eq!((speed>0,axis),(expected!=0,expected));
        }
    }

    #[test]
    fn native_sword_root_retains_actual_wall_collision_and_gravity() {
        let (col_words,skm_words)=assets();
        let col=Col::new(bytes(&col_words)).unwrap();
        let skm=Skm::new(bytes(&skm_words)).unwrap();
        let bank_bytes=std::fs::read(std::env::var("OOT_SWORD_BANK").unwrap()).unwrap();
        let bank=crate::sword::Bank::parse(&bank_bytes).unwrap();
        let mut player=Player::new([-785,120,1045],0);
        for _ in 0..3 { player.update(&Input::default(),0,Some(&col),&skm); }
        assert!(player.touching_wall);
        assert!(player.on_ground);
        let mut sword=crate::sword::Sword::new();
        assert!(sword.press(&bank,true,true,true,false));
        for _ in 0..30 {
            player.update(&Input::default(),0,Some(&col),&skm);
            sword.advance(&bank);
            sword.apply_motion(&bank,&mut player);
            if sword.busy() { player.action=Action::Sword; player.speed_xz=0; }
            else if player.action==Action::Sword { player.action=Action::Idle; }
            assert!(player.on_ground,"ordinary background checks remain active");
        }
        assert_eq!(sword.phase,crate::sword::Phase::Held);
        player.update(&Input::default(),0,Some(&col),&skm);
        assert_eq!(player.pos_units()[1],120);
        assert!(player.pos_units()[2]<=1045,"next native background pass resolves any root delta");
    }
    /// One Player tick with the sword and clip banks, as the Kokiri gameplay loop makes it.
    fn moves_tick(player:&mut Player,input:&Input,col:&Col,skm:&Skm,sword:&mut crate::sword::Sword,bank:&crate::sword::Bank,clips:&Skm,
        pressed:bool,held:bool,targeting:bool) {
        sword.moves=Some(unsafe{core::mem::transmute::<Skm<'_>,Skm<'static>>(*clips)});
        let melee=crate::sword::Tick{sword,bank,edges:if pressed{button::SQUARE}else{0},buttons:[0xff;4],stick:&crate::player_items::Stick::new(),held,equipped:true,gameplay_owned:true,targeting,hostile:false,outdoors:true};
        let ledge=LedgeTick{bank:Some(clips),bank_free:false,in_hand:true,leased:false};
        player.update_tick_focus_background(input,0,Some(col),skm,None,None,Some(melee),None,None,Some(ledge));
        // The Sword owner's frame runs the hop's flight after the tick (`scene_actors::sword`, not part of this host crate).
        player.action_hop(skm,Some(clips));
    }
    fn stick(x:i32,y:i32,a:bool)->Input{Input{stick_x:x,stick_y:y,a_press:a,..Input::default()}}

    #[test]
    fn stick_input_routes_only_its_own_fresh_c_edge_and_hands_the_weapon_back_to_b() {
        use crate::{c_items, held_items, sword::{Bank, Phase, Sword, Tick}};
        let (c,s)=assets();
        let col=Col::new(bytes(&c)).unwrap();
        let skm=Skm::new(bytes(&s)).unwrap();
        let (_,clips)=focus::tests::actual_banks();
        let bank_bytes=std::fs::read(std::env::var("OOT_TARGETED_SWORD_BANK").unwrap()).unwrap();
        let bank=Bank::parse(&bank_bytes).unwrap();
        let buttons = [button::TRIANGLE, button::CIRCLE, button::L2];
        let guard_bank=crate::shield_guard::test_bank();
        for (slot, op, equipped) in [(0,0,false),(1,0,true),(2,0,false),(1,1,true),(1,2,false),
                                      (2,2,true),(0,3,true),(0,4,true),(0,5,true),(1,6,true)] {
            let mut p=Player::new([65,0,-235],0);
            for _ in 0..4 { p.update(&Input::default(),0,Some(&col),&skm); }
            assert!(p.on_ground);
            let mut sword=Sword::new();
            sword.moves=Some(clips);
            if op==5 {
                assert!(sword.press(&bank,true,true,true,false));
                for _ in 0..40 { sword.advance(&bank); }
                assert!(sword.in_hand);
            }
            let mut guard=crate::shield_guard::Guard::new(p.pos);
            let mut items=held_items::HeldItems::new();
            items.scene=crate::scene_runtime::SceneId::Kokiri;
            let mut save=crate::save::SaveContext::new_game();
            save.equipment.button_items=[c_items::NONE;4];
            if equipped {save.equipment.button_items[0]=0x3b;}
            save.equipment.button_items[1+slot]=c_items::STICK;
            save.inventory.ammo[0]=2;
            let mut before=PadState::NONE;
            let mut state=[0;16];
            let mut step=|p:&mut Player,sword:&mut Sword,items:&mut held_items::HeldItems,bits,owned| {
                let pad=PadState{buttons:psx_pad::ButtonState::from_bits(bits),..PadState::NONE};
                let services=crate::shield_guard::Tick{
                    equipment:crate::shield::Equipment{deku:true,kokiri_on_b:equipped},
                    bank:Some(&guard_bank),r_held:pad.buttons.is_held(button::R1),gameplay_owned:owned,
                    parallel:false,focus:false,sword_in_hand:sword.in_hand,stick_out:items.stick.out};
                let melee=Tick{sword,bank:&bank,edges:held_items::button_edges(pad.buttons,before.buttons),
                    buttons:save.equipment.button_items,stick:&items.stick,held:pad.buttons.is_held(button::SQUARE),
                    equipped,gameplay_owned:owned,targeting:false,hostile:false,outdoors:true};
                p.update_tick_focus_background(&Input::from_pad(&pad,&before),0,Some(&col),&skm,Some((&mut guard,services)),None,Some(melee),None,None,None);
                sword.advance(&bank);
                held_items::update_items(items,&pad,&before.buttons,&mut save,p,&crate::skeleton::Pose::new(),
                    owned&&!sword.busy(),sword,None,&mut state);
                assert!(!(items.stick.out&&sword.in_hand));
                before=pad;
            };
            let key=buttons[slot];
            for (i,bits) in [key,key,0,0,0,0].into_iter().enumerate() {
                step(&mut p,&mut sword,&mut items,bits,true);
                // Player_WaitToFinishItemChange: the third update from the sword (fighter2long crosses frame 8), the fourth from empty hands.
                assert_eq!(items.stick.out, i >= if op==5 {2} else {3});
            }
            assert!(items.stick.out && sword.ready_for_item_get());
            items.stick.burn=60;
            let extra=match op {1=>button::TRIANGLE,2=>button::SQUARE,6=>button::R1,_=>0};
            if op==4 {items.stick.begin_putaway();}
            step(&mut p,&mut sword,&mut items,key|extra,op!=3);
            match op {
                0|5 => {
                    assert_eq!((sword.phase,sword.animation.anim,sword.dmg_flags()),(Phase::Slash,13,crate::sword::DMG_DEKU_STICK));
                    assert_eq!(items.stick.burn,59);
                    step(&mut p,&mut sword,&mut items,button::SQUARE,true);
                    assert!(sword.stick && items.stick.out, "a live attack cannot be replaced");
                }
                2 if equipped => {
                    assert_eq!(sword.phase,Phase::Drawing);
                    for _ in 0..12 { step(&mut p,&mut sword,&mut items,0,true); }
                    assert!(sword.in_hand && !sword.stick && !items.stick.out);
                    assert_eq!(items.piece,0,"a handoff is not a broken stick");
                }
                _ => assert!(items.stick.out && sword.ready_for_item_get()),
            }
            assert_eq!(save.inventory.ammo[0],2);
        }
    }

    #[test]
    fn grab_putaway_waits_for_sword_handoff_before_tug_or_lift() {
        let (col_words, skm_words) = assets();
        let col = Col::new(bytes(&col_words)).unwrap();
        let skm = Skm::new(bytes(&skm_words)).unwrap();
        let (_, clips) = focus::tests::actual_banks();
        let bank_bytes = std::fs::read(std::env::var("OOT_TARGETED_SWORD_BANK").unwrap()).unwrap();
        let bank = crate::sword::Bank::parse(&bank_bytes).unwrap();
        for (home, armed) in [([248, 0, 566], false), ([248, 0, 566], true), ([-301, 165, 2255], true)] {
            let mut player = Player::new(home, 0);
            for _ in 0..4 { player.update(&Input::default(), 0, Some(&col), &skm); }
            assert!(player.on_ground);
            let mut sword = crate::sword::Sword::new();
            if armed {
                assert!(sword.press(&bank, true, true, true, false));
                for _ in 0..40 { sword.advance(&bank); }
                assert!(sword.in_hand);
            }
            player.holds_item = sword.in_hand;
            let ready = crate::lift_math::begin_grab(&mut player);
            if !armed { assert!(ready); continue; }
            moves_tick(&mut player, &stick(0, 0, true), &col, &skm, &mut sword, &bank, &clips, false, false, false);
            assert_eq!(sword.phase, crate::sword::Phase::Putaway);
            assert!(!ready);
            for _ in 0..10 {
                sword.advance(&bank);
                if !sword.busy() { break; }
                player.action = Action::Sword;
                moves_tick(&mut player, &Input::default(), &col, &skm, &mut sword, &bank, &clips, false, false, false);
            }
            assert!(sword.ready_for_item_get() && !sword.in_hand);
        }
    }

    #[test]
    fn settled_parallel_a_rolls_with_empty_hands_unless_talk_or_indoor() {
        let (col_words,skm_words)=assets();
        let col=Col::new(bytes(&col_words)).unwrap();
        let skm=Skm::new(bytes(&skm_words)).unwrap();
        let (_,clips)=focus::tests::actual_banks();
        let bank_bytes=std::fs::read(std::env::var("OOT_TARGETED_SWORD_BANK").unwrap()).unwrap();
        let bank=crate::sword::Bank::parse(&bank_bytes).unwrap();
        for (forward,outdoors,talk,expected) in [(0,true,false,Action::Roll),(60,true,false,Action::Roll),
            (0,true,true,Action::Talk),(0,false,false,Action::Idle),(0,true,false,Action::CrawlEnter)] {
            let mut p=Player::new(if expected==Action::CrawlEnter {[-785,120,1045]} else {[65,0,-235]},0);
            let mut sword=crate::sword::Sword::new();
            let mut tick=|p:&mut Player,input:Input| {
                let focus=focus::FocusTick{bank:&clips,input:focus::FocusInput{target:None,friendly:true,
                    parallel:true,parallel_yaw:0,reticle_spin:0,rotation_blocked:false,model:crate::player_focus_bank::Model::Free}};
                let melee=crate::sword::Tick{sword:&mut sword,bank:&bank,edges:0,buttons:[0xff;4],stick:&crate::player_items::Stick::new(),held:false,equipped:true,
                    gameplay_owned:true,targeting:true,hostile:false,outdoors};
                p.update_tick_focus_background(&input,0,Some(&col),&skm,None,None,Some(melee),None,Some(focus),None)
            };
            for _ in 0..4 {tick(&mut p,Input::default());}
            assert!(p.on_ground&&p.focus.active);
            if talk {p.offer_talk(TalkOffer{actor:1,text_id:0x100C,xz_dist:20,npc:true,auto:false});}
            let ev=tick(&mut p,stick(0,forward,true));
            assert_eq!(p.action,expected);
            assert_eq!(ev.talk.is_some(),talk);
            if expected==Action::Roll {
                assert!(!p.focus.active);
                assert_eq!((p.anim.anim,p.anim.frame),(ANIM_ROLL,0));
                tick(&mut p,Input::default());
                assert!(p.anim.frame>0);
            }
            assert!(sword.ready_for_item_get());
        }
    }

    #[test]
    fn z_target_a_with_the_stick_back_or_aside_flips_and_lands() {
        let (col_words,skm_words)=assets();
        let col=Col::new(bytes(&col_words)).unwrap();
        let skm=Skm::new(bytes(&skm_words)).unwrap();
        let clips_bytes=std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap();
        let clips=Skm::new(&clips_bytes).unwrap();
        let bank_bytes=std::fs::read(std::env::var("OOT_TARGETED_SWORD_BANK").unwrap()).unwrap();
        let bank=crate::sword::Bank::parse(&bank_bytes).unwrap();
        for (x,y,clip,end) in [(0,-60,66u8,67u8),(-60,0,68,69),(60,0,70,71)] {
            let mut player=Player::new([-785,120,1045],0);
            let mut sword=crate::sword::Sword::new();
            for _ in 0..3 { moves_tick(&mut player,&stick(0,0,false),&col,&skm,&mut sword,&bank,&clips,false,false,true); }
            assert!(player.on_ground);
            let home=player.pos_units();
            moves_tick(&mut player,&stick(x,y,true),&col,&skm,&mut sword,&bank,&clips,false,false,true);
            assert_eq!((player.action,player.anim.anim),(Action::Hop,clip));
            let mut peak=0;
            let mut landed=false;
            for _ in 0..40 {
                moves_tick(&mut player,&stick(x,y,false),&col,&skm,&mut sword,&bank,&clips,false,false,true);
                peak=peak.max(player.pos_units()[1]-home[1]);
                if player.action==Action::Hop&&player.av2==1 { landed=true; assert_eq!(player.anim.anim,end); break; }
            }
            assert!(landed,"{clip}");
            assert!(peak>3,"the hop leaves the ground ({peak})");
            for _ in 0..30 { moves_tick(&mut player,&stick(0,0,false),&col,&skm,&mut sword,&bank,&clips,false,false,true); }
            assert_eq!(player.action,Action::Idle);
            assert!(!player.uses_ledge_pose());
            assert_eq!(player.shape_yaw,0,"Link keeps facing forward through the flip");
        }
    }

    #[test]
    fn z_target_a_with_the_blade_out_is_the_jump_slash_and_a_second_press_does_nothing_in_the_air() {
        let (col_words,skm_words)=assets();
        let col=Col::new(bytes(&col_words)).unwrap();
        let skm=Skm::new(bytes(&skm_words)).unwrap();
        let clips_bytes=std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap();
        let clips=Skm::new(&clips_bytes).unwrap();
        let bank_bytes=std::fs::read(std::env::var("OOT_TARGETED_SWORD_BANK").unwrap()).unwrap();
        let bank=crate::sword::Bank::parse(&bank_bytes).unwrap();
        let mut player=Player::new([-785,120,1045],0);
        let mut sword=crate::sword::Sword::new();
        sword.equipped=true;
        assert!(sword.press_selected(&bank,true,true,-1,false,false,false));
        for _ in 0..80 { sword.advance(&bank); }
        assert_eq!(sword.phase,crate::sword::Phase::Held);
        for _ in 0..3 { moves_tick(&mut player,&stick(0,0,false),&col,&skm,&mut sword,&bank,&clips,false,false,true); }
        let home=player.pos_units();
        moves_tick(&mut player,&stick(0,0,true),&col,&skm,&mut sword,&bank,&clips,false,false,true);
        assert_eq!(sword.phase,crate::sword::Phase::JumpAir);
        assert!(!player.on_ground);
        let mut live=0;
        for _ in 0..40 {
            moves_tick(&mut player,&stick(0,0,false),&col,&skm,&mut sword,&bank,&clips,false,false,true);
            // the Sword owner's `sword_frame` (the scene_actors owner is not part of this host crate).
            sword.grounded=player.on_ground;
            sword.advance(&bank);
            if sword.phase!=crate::sword::Phase::JumpAir&&player.on_ground { player.end_air_move(); }
            if sword.phase!=crate::sword::Phase::JumpAir { break; }
            live+=usize::from(sword.weapon_active());
        }
        assert!(live>0,"the blade is live in the air");
        assert!(player.on_ground&&sword.phase==crate::sword::Phase::Slash&&sword.animation.anim==64);
        assert_eq!(player.gravity,GRAVITY,"ordinary gravity returns on landing");
        assert!(player.pos_units()[1]-home[1]<=1);
    }

    #[test]
    fn stick_circle_is_a_spin_and_a_line_is_not() {
        let mut p=Player::new([0,0,0],0);
        // The samples sit in a ring of four and `Player_CanSpinAttack` reads it in array order: a circle counts when its newest sample is
        // slot 3 (every fourth tick of a steady circle), as in the original.
        for _ in 0..3 { p.process_stick(&stick(0,0,false),0); }
        // Four samples 45 degrees apart through the full stick (60): a circle.
        for &(x,y) in &[(60,0),(42,42),(0,60),(-42,42)] { p.process_stick(&stick(x,y,false),0); }
        assert!(p.can_spin());
        p.process_stick(&stick(-60,0,false),0);
        assert!(!p.can_spin(),"the next tick reads the ring out of order");
        let mut q=Player::new([0,0,0],0);
        for &(x,y) in &[(60,0),(42,42),(60,0),(42,42)] { q.process_stick(&stick(x,y,false),0); }
        assert!(!q.can_spin(),"back and forth");
        let mut r=Player::new([0,0,0],0);
        for &(x,y) in &[(60,0),(60,0),(60,0),(60,0)] { r.process_stick(&stick(x,y,false),0); }
        assert!(!r.can_spin(),"a held stick");
        let mut t=Player::new([0,0,0],0);
        for &(x,y) in &[(60,0),(42,42),(0,60),(10,10)] { t.process_stick(&stick(x,y,false),0); }
        assert!(!t.can_spin(),"a sample inside the dead zone");
    }

    fn bytes(words: &[u32]) -> &[u8] {
        unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }
    }
    fn entrance(col: &Col) -> Player {
        let (index, poly) = col
            .polys()
            .iter()
            .enumerate()
            .find(|(i, _)| matches!(col.surface(*i as u16).wall_type(), 5 | 6))
            .expect("original crawlspace wall");
        let v = col.vertices();
        let tri = [
            v[(poly.v0 & 0x1fff) as usize],
            v[(poly.v1 & 0x1fff) as usize],
            v[(poly.v2 & 0x1fff) as usize],
        ];
        let x = (tri.iter().map(|v| v.x as i32).min().unwrap()
            + tri.iter().map(|v| v.x as i32).max().unwrap())
            / 2;
        let z = (tri.iter().map(|v| v.z as i32).min().unwrap()
            + tri.iter().map(|v| v.z as i32).max().unwrap())
            / 2;
        let n = col.normal(index as u16);
        let yaw = fixed::atan2s(n[2], n[0]);
        let mut player = Player::new(
            [
                x + n[0] * 14 / 32767,
                tri[0].y as i32,
                z + n[2] * 14 / 32767,
            ],
            yaw.wrapping_add(i16::MIN),
        );
        player.wall_poly = Some(index as u16);
        player.wall_yaw = yaw;
        player.wall_interact = true;
        player.touching_wall = true;
        player
    }
    #[test]
    fn carried_actor_keeps_hands_off_kokiri_walls_until_release() {
        let (c, s) = assets();
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        let data = std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap();
        let bank = Skm::new(&data).unwrap();
        let tick = LedgeTick { bank: Some(&bank), bank_free: true, in_hand: false, leased: true };
        let carry = crate::lift_math::carrying(crate::lift_math::phase::CARRY, true);
        assert!(carry);
        // Normal pickup near the house. Hold the parallel camera and turn
        // into the ladder at X <= -27. Also cover the high forest platform.
        for (pos, yaw, input, expected) in [
            ([217, 0, 579], 10220, stick(55, 43, false), Action::Climb),
            ([-350, 0, -70], i16::MIN, stick(0, 60, false), Action::LedgeJump),
        ] {
            let mut p = Player::new(pos, yaw);
            p.carrying = carry;
            if expected == Action::Climb {
                for _ in 0..160 {
                    p.update_with_ledge(&stick(70, -4, false), yaw, Some(&col), &skm, Some(tick));
                    if p.pos_units()[0] <= -27 { break; }
                }
                assert!(p.pos_units()[0] <= -27);
            }
            for attached in [true, false] {
                p.carrying = attached && carry;
                for _ in 0..120 {
                    p.update_with_ledge(&input, yaw, Some(&col), &skm, Some(tick));
                    if p.is_ledge_action() || p.is_climb_action() { break; }
                }
                if attached {
                    assert!(p.touching_wall && !p.is_ledge_action() && !p.is_climb_action());
                } else {
                    assert_eq!(p.action, expected);
                }
            }
        }
        for attached in [true, false] {
            let mut p = Player::new([65, 0, -235], 0);
            p.on_ground = true;
            p.ledge_type = 1;
            p.ledge_height = 20 * 256;
            p.carrying = attached && carry;
            for delay in [2, 3] {
                p.ledge_delay = delay;
                assert_eq!(p.ledge_call(ledge::Stage::Enter, &Input::default(), 0,
                    Some(&col), None, &skm, None), delay == 3);
            }
            assert_eq!(p.action, Action::Fall);
        }
        let mut p = Player::new([-785, 120, 1045], 0);
        for attached in [true, false] {
            p.carrying = attached && carry;
            p.update(&Input::default(), 24172, Some(&col), &skm);
            assert!(p.touching_wall);
            assert_eq!(p.crawl_offer, !attached);
        }
    }

    #[test]
    fn original_tunnel_standing_contact_accepts_fresh_a_through_update() {
        let (c, s) = assets();
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        let mut player = Player::new([-785, 120, 1045], 0);
        for _ in 0..6 {
            player.update(&Input::default(), 24172, Some(&col), &skm);
            assert!(player.touching_wall);
            assert!(player.crawl_offer);
            assert_eq!(player.action, Action::Idle);
        }
        player.update(
            &Input {
                a_press: true,
                a_held: true,
                ..Input::default()
            },
            24172,
            Some(&col),
            &skm,
        );
        assert_eq!(player.action, Action::CrawlEnter);
        assert_eq!(player.anim.anim, ANIM_TUNNEL_START);
    }

    #[test]
    fn native_crawl_requires_new_a_and_centered_original_wall() {
        let (c, s) = assets();
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        assert!(skm.anims().len() > ANIM_TUNNEL_END as usize);
        let mut player = entrance(&col);
        assert!(!player.try_enter_crawl(&Input::default(), Some(&col), &skm));
        assert!(player.crawl_offer);
        assert!(player.try_enter_crawl(
            &Input {
                a_press: true,
                a_held: true,
                ..Input::default()
            },
            Some(&col),
            &skm
        ));
        assert_eq!(player.action, Action::CrawlEnter);
        assert_eq!(player.anim.anim, ANIM_TUNNEL_START);
        assert!(player.crawl_anim_movement);
        assert_eq!(player.speed_xz, 0);
        let mut offset = entrance(&col);
        let n = col.normal(offset.wall_poly.unwrap());
        offset.pos[0] += n[2] * 9 * 256 / 32767;
        offset.pos[2] -= n[0] * 9 * 256 / 32767;
        assert!(!offset.try_enter_crawl(
            &Input {
                a_press: true,
                a_held: true,
                ..Input::default()
            },
            Some(&col),
            &skm
        ));
    }
    #[test]
    fn native_crawl_final_frame_consumes_tick_and_raw_stick_keeps_yaw() {
        let (c, s) = assets();
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        let mut player = entrance(&col);
        player.try_enter_crawl(
            &Input {
                a_press: true,
                a_held: true,
                ..Input::default()
            },
            Some(&col),
            &skm,
        );
        player.anim.frame = player.anim.end_frame - ONE;
        let yaw = player.yaw;
        player.action_crawl(
            &Input {
                stick_y: 70,
                ..Input::default()
            },
            Some(&col),
            &skm,
        );
        assert_eq!(player.action, Action::CrawlEnter);
        player.apply_crawl_root(&skm);
        let last_world_position = player.pos;
        let mut last_pose = crate::skeleton::Pose::new();
        last_pose.root_scale = 2621;
        last_pose.compute_q12_with_root(
            &skm,
            ANIM_TUNNEL_START as usize,
            player.anim.frame as u32,
            &crate::skeleton::rot_y16(player.shape_yaw),
            player.crawl_pose_root(),
        );
        player.action_crawl(
            &Input {
                stick_y: 70,
                ..Input::default()
            },
            Some(&col),
            &skm,
        );
        assert_eq!(player.action, Action::Crawl);
        assert_eq!(player.crawl_pose_root(), Some(([-57, 0], false)));
        let before = player.pos;
        let mut held = crate::skeleton::Pose::new();
        held.root_scale = 2621;
        held.compute_q12_with_root(
            &skm,
            ANIM_TUNNEL_START as usize,
            player.anim.frame as u32,
            &crate::skeleton::rot_y16(player.shape_yaw),
            player.crawl_pose_root(),
        );
        assert_eq!([held.root[0], held.root[2]], [-57, 0]);
        assert_eq!(
            [last_pose.pos[0][0], last_pose.pos[0][2]],
            [held.pos[0][0], held.pos[0][2]]
        );
        assert_eq!(player.pos, last_world_position);
        assert_eq!(player.pos, before);
        assert_eq!(player.speed_xz, 0);
        player.touching_wall = false;
        player.action_crawl(
            &Input {
                stick_x: 70,
                stick_y: -70,
                a_press: true,
                a_held: true, c_up_press: false, b_press: false, jump_press: false,
            },
            Some(&col),
            &skm,
        );
        assert_eq!(player.speed_xz, -70 * 3 * ONE / 100);
        assert_eq!(player.yaw, yaw);
        assert_eq!(player.anim.frame, player.anim.end_frame);
    }
    #[test]
    fn native_forward_and_backward_exits_use_distinct_clip_directions() {
        let (c, s) = assets();
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        for backwards in [false, true] {
            let mut player = entrance(&col);
            player.action = Action::Crawl;
            player.speed_xz = if backwards { -ONE } else { ONE };
            player.shape_yaw = player
                .wall_yaw
                .wrapping_add(if backwards { 0 } else { i16::MIN });
            player.action_crawl(&Input::default(), Some(&col), &skm);
            assert_eq!(player.action, Action::CrawlExit);
            assert_eq!(
                player.anim.anim,
                if backwards {
                    ANIM_TUNNEL_START
                } else {
                    ANIM_TUNNEL_END
                }
            );
            assert_eq!(player.anim.play_speed, if backwards { -ONE } else { ONE });
            assert_eq!(player.speed_xz, 0);
            player.anim.frame = player.anim.end_frame;
            player.action_crawl(&Input::default(), Some(&col), &skm);
            assert_eq!(player.action, Action::Idle);
            assert!(!player.crawl_anim_movement);
        }
    }

    #[test]
    fn native_animation_translation_uses_base_root_and_moves_world_once() {
        let (c, s) = assets();
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        let mut player = entrance(&col);
        player.try_enter_crawl(
            &Input {
                a_press: true,
                a_held: true,
                ..Input::default()
            },
            Some(&col),
            &skm,
        );
        let position = player.pos;
        player.apply_crawl_root(&skm);
        assert_eq!(player.pos, position); // ADJUST_STARTING_POS consumes first root sample.
        assert_eq!(player.crawl_pose_root(), Some(([-57, 0], true)));
        player.anim.frame = 20 * ONE;
        player.apply_crawl_root(&skm);
        let moved = player.pos;
        assert_ne!(moved, position);
        player.apply_crawl_root(&skm);
        assert_eq!(player.pos, moved); // Same joint sample cannot move twice.
        let mut pose = crate::skeleton::Pose::new();
        pose.root_scale = 2621;
        pose.compute_q12_with_root(
            &skm,
            player.anim.anim as usize,
            player.anim.frame as u32,
            &crate::skeleton::rot_y16(player.shape_yaw),
            player.crawl_pose_root(),
        );
        assert_eq!(pose.root[0], -57);
        assert_eq!(pose.root[2], 0);
    }

    #[test]
    fn actual_player_updates_cross_original_training_tunnel_with_pad_actions() {
        let (c, s) = assets();
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        let mut player = Player::new([-785, 120, 1030], 0);
        for _ in 0..60 {
            player.update(
                &Input {
                    stick_y: 60,
                    ..Input::default()
                },
                0,
                Some(&col),
                &skm,
            );
            if player.crawl_offer {
                break;
            }
        }
        assert!(
            player.crawl_offer,
            "offer missing at {:?}",
            player.pos_units()
        );
        player.update(
            &Input {
                stick_y: 60,
                a_press: true,
                a_held: true,
                ..Input::default()
            },
            0,
            Some(&col),
            &skm,
        );
        assert_eq!(player.action, Action::CrawlEnter);
        let mut saw_held = false;
        let mut saw_exit = false;
        for _ in 0..400 {
            player.update(
                &Input {
                    stick_y: 60,
                    ..Input::default()
                },
                0,
                Some(&col),
                &skm,
            );
            saw_held |= player.action == Action::Crawl;
            saw_exit |= player.action == Action::CrawlExit;
            if saw_exit && player.action == Action::Idle {
                break;
            }
        }
        assert!(
            saw_held && saw_exit,
            "native traversal phases absent: {:?} at {:?}",
            player.action,
            player.pos_units()
        );
        assert_eq!(player.action, Action::Idle);
        assert!(
            player.pos_units()[2] > 1379,
            "did not emerge north of native tunnel: {:?}",
            player.pos_units()
        );
        assert_eq!(player.pos_units()[1], 120);
    }

    #[test]
    fn missing_native_clip_rejects_entry_without_position_or_action_change() {
        let (c, mut s) = assets();
        let col = Col::new(bytes(&c)).unwrap();
        let len = s.len() * 4;
        let raw = unsafe { core::slice::from_raw_parts_mut(s.as_mut_ptr().cast::<u8>(), len) };
        // A bank without the native crawl clips: the cooked bank is one packed layout (its clip count is fixed by the section sizes), so the clips
        // are taken out by emptying their descriptors (frame_count at +0 of each 8-byte AnimDesc at the header's animation start).
        let anim = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]) as usize;
        for clip in [ANIM_TUNNEL_START, ANIM_TUNNEL_END] {
            let d = anim + clip as usize * 8;
            raw[d] = 0;
            raw[d + 1] = 0;
        }
        let skm = Skm::new(bytes(&s)).unwrap();
        let mut player = entrance(&col);
        let position = player.pos;
        assert!(!player.try_enter_crawl(
            &Input {
                a_press: true,
                a_held: true,
                ..Input::default()
            },
            Some(&col),
            &skm
        ));
        assert_eq!(player.pos, position);
        assert_eq!(player.action, Action::Idle);
        assert!(!player.crawl_offer);
        assert!(!player.crawl_anim_movement);
    }

    #[test]
    fn authored_motion_cannot_override_ordinary_or_unrelated_animation_states() {
        let mut player = Player::new([0, 0, 0], 0);
        player.crawl_anim_movement = true;
        assert!(!player.crawl_motion_active());
        player.action = Action::CrawlEnter;
        player.anim.anim = ANIM_IDLE;
        assert!(!player.crawl_motion_active());
        player.anim.anim = ANIM_TUNNEL_START;
        assert!(player.crawl_motion_active());
        player.action = Action::Crawl;
        assert!(!player.crawl_motion_active());
        player.action = Action::CrawlExit;
        player.anim.anim = ANIM_TUNNEL_END;
        assert!(player.crawl_motion_active());
    }
    #[test]
    fn normal_spawn_controller_route_reaches_crawl_entry_without_position_writes() {
        let (c, s) = assets();
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        let mut player = Player::new([-60, -80, 940], 25486);
        let route = [
            ([-190, 480], [23, 57]),
            ([-390, 110], [10, 81]),
            ([-510, -70], [6, 92]),
            ([-710, -50], [39, 219]),
            ([-710, 510], [210, 225]),
            ([-580, 610], [255, 123]),
            ([-595, 760], [190, 219]),
            ([-775, 730], [30, 210]),
            ([-775, 1030], [210, 225]),
        ];
        for (goal, stick) in route {
            let start = player.pos_units();
            let axis = if (goal[0] - start[0]).abs() > (goal[1] - start[2]).abs() {
                0
            } else {
                2
            };
            let target = if axis == 0 { goal[0] } else { goal[1] };
            let increasing = target > start[axis];
            let input = Input {
                stick_x: (stick[0] - 128) * 70 / 127,
                stick_y: -(stick[1] - 128) * 70 / 127,
                a_press: false,
                a_held: false, c_up_press: false, b_press: false, jump_press: false,
            };
            let mut reached = false;
            for _ in 0..500 {
                player.update(&input, 25486, Some(&col), &skm);
                let p = player.pos_units();
                if if increasing {
                    p[axis] >= target
                } else {
                    p[axis] <= target
                } {
                    reached = true;
                    break;
                }
            }
            assert!(
                reached,
                "blocked toward {:?} at {:?}",
                goal,
                player.pos_units()
            );
            for _ in 0..4 {
                player.update(&Input::default(), 25486, Some(&col), &skm);
            }
            let p = player.pos_units();
            assert!(
                (p[0] - goal[0]).abs() < 30 && (p[2] - goal[1]).abs() < 30,
                "route drift toward {:?}: {:?}",
                goal,
                p
            );
        }
        assert_eq!(player.pos_units()[1], 120);
    }
    #[test]
    fn native_wall_speed_cap_survives_oblique_original_contact() {
        let (c, s) = assets();
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        let mut player = Player::new([-60, -80, 940], 25486);
        for (axis, target, greater, stick, ticks) in [
            (0, 135, true, [167, 8], 180),
            (2, 700, false, [55, 25], 180),
        ] {
            let input = Input {
                stick_x: (stick[0] - 128) * 70 / 127,
                stick_y: -(stick[1] - 128) * 70 / 127,
                a_press: false,
                a_held: false, c_up_press: false, b_press: false, jump_press: false,
            };
            for _ in 0..ticks {
                player.update(&input, 25530, Some(&col), &skm);
                let p = player.pos_units();
                if (greater && p[axis] >= target) || (!greater && p[axis] <= target) {
                    break;
                }
            }
            if target == 700 {
                assert!(player.touching_wall);
                assert_eq!(player.wall_poly, Some(501));
                assert!(player.world_yaw_to_wall >= 12500);
                assert_eq!(player.speed_cap, RUN_SPEED_LIMIT);
                break;
            }
        }
    }

    #[test]
    fn wall_speed_scale_matches_native_float_and_clamp_boundary() {
        for yaw_abs in 0u16..=32768 {
            let native = yaw_abs as f32 * 0.00008f32;
            assert_eq!(wall_speed_scale(yaw_abs), (native * ONE as f32) as i32);
            assert_eq!(wall_speed_scale(yaw_abs) >= ONE, native >= 1.0);
        }
        assert_eq!(wall_speed_scale(6400), 2097);
        assert_eq!(wall_speed_scale(6401), 2097);
        assert_eq!(wall_speed_scale(12499), 4095);
        assert_eq!(wall_speed_scale(12500), ONE);
        assert_eq!(wall_speed_scale(32768), 10737);
    }
}

impl Player {
    /// Player_Update masks cur and press for A, B and C-up after Talk.
    /// Keep the original sample for menus, text advance and the next poll's edges.
    #[inline]
    pub fn gameplay_buttons(&self, raw: psx_pad::ButtonState) -> psx_pad::ButtonState {
        if self.textbox_btn_cooldown == 0 { return raw; }
        psx_pad::ButtonState::from_bits(raw.bits() & !(button::CROSS | button::SQUARE | button::R2))
    }
}

// Navi's C-up talk (handler_talk takes it as an offer). Kept apart at the end of the file (the profile is keyed by source line).
#[cfg(test)]
mod navi_c_up_tests {
    use super::*;

    fn aligned(var: &str) -> Vec<u32> {
        let b = std::fs::read(std::env::var(var).unwrap()).unwrap();
        let mut w = vec![0u32; b.len().div_ceil(4)];
        unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), w.as_mut_ptr().cast::<u8>(), b.len()) };
        w
    }
    fn bytes(words: &[u32]) -> &[u8] {
        unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }
    }
    const C_UP: Input = Input { stick_x: 0, stick_y: 0, a_press: false, a_held: false, c_up_press: true, b_press: false, jump_press: false };
    const A: Input = Input { stick_x: 0, stick_y: 0, a_press: true, a_held: true, c_up_press: false, b_press: false, jump_press: false };
    fn offer() -> TalkOffer {
        TalkOffer { actor: 3, text_id: 0x1005, xz_dist: 30, npc: true, auto: false }
    }

    #[test]
    fn release_parallel_on_speak_or_sword_does_not_undo_the_accepted_action() {
        let (c,s)=(aligned("OOT_CRAWL_COL"),aligned("OOT_CRAWL_SKM"));
        let col=Col::new(bytes(&c)).unwrap();
        let skm=Skm::new(bytes(&s)).unwrap();
        let (_,clips)=focus::tests::actual_banks();
        let bank_bytes=std::fs::read(std::env::var("OOT_TARGETED_SWORD_BANK").unwrap()).unwrap();
        let bank=crate::sword::Bank::parse(&bank_bytes).unwrap();
        let actions=[Action::Idle,Action::Talk,Action::Sword].map(|request| {
            let mut p=Player::new([65,0,-235],0);
            let mut sword=crate::sword::Sword::new();
            let focus=|parallel|focus::FocusTick{bank:&clips,input:focus::FocusInput{target:None,friendly:true,
                parallel,parallel_yaw:0,reticle_spin:0,rotation_blocked:false,model:crate::player_focus_bank::Model::Free}};
            for _ in 0..4 {
                p.update_tick_focus_background(&Input::default(),0,Some(&col),&skm,None,None,None,None,Some(focus(true)),None);
            }
            assert!(p.on_ground&&p.focus.active);
            if request==Action::Talk {p.offer_talk(offer());}
            let press=request==Action::Sword;
            let melee=crate::sword::Tick{sword:&mut sword,bank:&bank,edges:if press{button::SQUARE}else{0},buttons:[0xff;4],stick:&crate::player_items::Stick::new(),held:press,equipped:true,
                gameplay_owned:true,targeting:false,hostile:false,outdoors:true};
            let input=if request==Action::Talk {A} else {Input::default()};
            let ev=p.update_tick_focus_background(&input,0,Some(&col),&skm,None,None,Some(melee),None,Some(focus(false)),None);
            assert!(!p.focus.active);
            assert_eq!(ev.talk,(request==Action::Talk).then_some((3,0x1005)));
            assert_eq!(sword.phase==crate::sword::Phase::Drawing,press);
            p.action
        });
        assert_eq!(actions,[Action::Idle,Action::Talk,Action::Sword]);
    }

    #[test]
    fn focused_navi_c_up_precedes_movement_and_forced_hint_wins_over_speak() {
        use crate::nf::W;
        let (c,s)=(aligned("OOT_CRAWL_COL"),aligned("OOT_CRAWL_SKM"));
        let col=Col::new(bytes(&c)).unwrap();
        let skm=Skm::new(bytes(&s)).unwrap();
        let (_,clips)=focus::tests::actual_banks();
        let npc=Some((3,0x1005));
        let hint=|id|Some((crate::navi::TALK_HANDLE,id));
        for (text,forced,offer_npc,input,expect) in [
            (0x104,false,false,C_UP,hint(0x104)), // room 2 ladder
            (0x608,false,false,C_UP,hint(0x608)), // enemy lock
            (0x103,true,false,Input::default(),hint(0x103)),
            (0x103,true,true,A,hint(0x103)),
            (0x104,false,true,Input{a_press:true,..C_UP},npc),
            (0x104,false,false,Input::default(),None),
            (0,false,false,C_UP,None),
        ] {
            let mut p=Player::new([65,0,-235],0);
            let target=focus::FocusTarget{owner:crate::dyna_owners::ActorOwner{profile:1,slot:0,generation:1},
                focus:[W::units(65),W::units(50),W::units(-175)]};
            let tick=|p:&mut Player,input:&Input| {
                let focus=focus::FocusTick{bank:&clips,input:focus::FocusInput{target:Some(target),
                    friendly:text!=0x608,parallel:false,parallel_yaw:0,reticle_spin:0,rotation_blocked:false,
                    model:crate::player_focus_bank::Model::Free}};
                p.update_tick_focus_background(input,0,Some(&col),&skm,None,None,None,None,Some(focus),None)
            };
            for _ in 0..4 {tick(&mut p,&Input::default());}
            assert!(p.focus.active&&p.on_ground);
            p.navi_text=text;
            p.navi_forced=forced;
            if offer_npc {p.offer_talk(offer());}
            let event=tick(&mut p,&input);
            assert_eq!(event.talk,expect,"text {text:#x}");
            assert_eq!(p.action==Action::Talk,expect.is_some());
            assert_eq!(p.talking_to_npc(),expect==npc);
        }
    }

    #[test]
    fn talk_close_masks_ten_player_ticks_without_retriggering_held_buttons() {
        let (c, s) = (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"));
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        let mut p = Player::new([65, 0, -235], 0);
        for _ in 0..4 { p.update(&Input::default(), 0, Some(&col), &skm); }
        let raw = PadState { buttons: psx_pad::ButtonState::from_bits(
            button::CROSS | button::SQUARE | button::R2 | button::L1 | button::R1 | button::CIRCLE),
            ..PadState::NONE };
        assert_eq!(p.gameplay_buttons(raw.buttons), raw.buttons);
        p.offer_talk(offer());
        assert_eq!(p.update(&A, 0, Some(&col), &skm).talk, Some((3, 0x1005)));
        p.end_talk();
        p.update(&Input::default(), 0, Some(&col), &skm);
        assert_eq!(p.action, Action::Idle);
        for tick in 1..=10 {
            let pad = PadState { buttons: p.gameplay_buttons(raw.buttons), ..raw };
            assert_eq!(pad.buttons.bits(), button::L1 | button::R1 | button::CIRCLE, "tick {tick}");
            assert!(!pad.buttons.pressed_since(PadState::NONE.buttons, button::CROSS | button::SQUARE));
            let input = Input::from_pad(&pad, &PadState::NONE);
            assert!(!input.a_press && !input.a_held && !input.c_up_press);
            p.offer_talk(offer());
            assert!(p.update(&input, 0, Some(&col), &skm).talk.is_none());
        }
        // Previous pad stays raw. No new edge when the mask expires.
        let held = PadState { buttons: p.gameplay_buttons(raw.buttons), ..raw };
        assert_eq!(held, raw);
        assert!(!held.buttons.pressed_since(raw.buttons, button::CROSS | button::SQUARE));
        let input = Input::from_pad(&held, &raw);
        assert!(input.a_held && !input.a_press && !input.c_up_press);
        assert!(held.buttons.pressed_since(PadState::NONE.buttons, button::CROSS));
        assert!(held.buttons.pressed_since(PadState::NONE.buttons, button::SQUARE));
        p.offer_talk(offer());
        assert_eq!(p.update(&A, 0, Some(&col), &skm).talk, Some((3, 0x1005)));
    }

    #[test]
    fn carrying_actor_talk_reserves_throw_except_for_an_auto_offer() {
        let (c, s) = (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"));
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        for (carry, npc, auto) in [
            (true, true, false), (true, false, false), (true, true, true),
            (true, false, true), (false, true, false), (false, false, false),
        ] {
            let mut p = Player::new([65, 0, -235], 0);
            for _ in 0..4 { p.update(&Input::default(), 0, Some(&col), &skm); }
            assert!(p.on_ground);
            p.carrying = carry;
            p.offer_talk(TalkOffer { npc, auto, ..offer() });
            if carry {
                assert_eq!(p.retain_carry_talk(), auto, "only an automatic offer outranks Throw");
            }
            let available = !carry || auto;
            assert_eq!(p.talk_offer_is_npc(), available.then_some(npc));
            let ev = p.update(&A, 0, Some(&col), &skm);
            assert_eq!(ev.talk, available.then_some((3, 0x1005)));
        }
    }

    #[test]
    fn carrying_actor_c_up_refuses_optional_navi_but_keeps_forced_talk() {
        let (c, s) = (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"));
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        for (carry, force) in [(true, false), (true, true), (false, false)] {
            let mut p = Player::new([248, 0, 566], 0);
            for _ in 0..4 { p.update(&Input::default(), 0, Some(&col), &skm); }
            assert!(p.on_ground);
            p.carrying = carry;
            p.navi_text = 0x140;
            p.navi_forced = force;
            let input = if force { Input::default() } else { C_UP };
            let ev = p.update(&input, 0, Some(&col), &skm);
            assert_eq!(ev.talk, (force || !carry).then_some((crate::navi::TALK_HANDLE, 0x140)));
            assert_eq!(p.action == Action::Talk, force || !carry);
        }
    }

    #[test]
    fn c_up_talks_to_navi_only_with_a_hint_and_a_wins_over_it() {
        let (c, s) = (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"));
        let col = Col::new(bytes(&c)).unwrap();
        let skm = Skm::new(bytes(&s)).unwrap();
        let settle = || {
            // The type 1 Kokiri's talk spot (tests/walks/talk.env): open, level ground.
            let mut p = Player::new([65, 0, -235], 0);
            for _ in 0..4 { p.update(&Input::default(), 0, Some(&col), &skm); }
            assert!(p.on_ground);
            p
        };
        // No hint: C-up does not talk (the held items open the first person view: `held_items::LOOK`).
        let mut p = settle();
        let ev = p.update(&C_UP, 0, Some(&col), &skm);
        assert!(ev.talk.is_none());
        assert_ne!(p.action, Action::Talk);
        // A hint: C-up opens it.
        let mut p = settle();
        p.navi_text = 0x140;
        let ev = p.update(&C_UP, 0, Some(&col), &skm);
        assert_eq!(ev.talk, Some((crate::navi::TALK_HANDLE, 0x140)));
        assert_eq!(p.talk_actor(), Some(crate::navi::TALK_HANDLE));
        // A villager's offer: C-up still goes to Navi, A to the villager.
        let mut p = settle();
        p.navi_text = 0x140;
        p.offer_talk(offer());
        let ev = p.update(&C_UP, 0, Some(&col), &skm);
        assert_eq!(ev.talk, Some((crate::navi::TALK_HANDLE, 0x140)));
        let mut p = settle();
        p.navi_text = 0x140;
        p.offer_talk(offer());
        let ev = p.update(&A, 0, Some(&col), &skm);
        assert_eq!(ev.talk, Some((3, 0x1005)));
    }
}

impl Player {
    /// The lift's clips (`lift.rs`) are in the universal clip bank, as the ledge clips are: the pose is read from that bank while one plays.
    #[inline(always)]
    pub fn set_bank_pose(&mut self, on: bool) {
        self.ledge_bank_pose = on;
    }
}

// Link's movement sounds, read from his state after his update (the roll's frames, the fall handing over, the auto-jump's launch).
// Resident leaf code called once a tick by the game loop: it calls only the mixer, and the Player image has no room for it. Apart
// at the end of the file, so no function above moves (the link's profile is keyed by line).
impl Player {
    /// After this tick's update: `sRollAnimSfxList` (his voice on frame 1, a footstep and `NA_SE_PL_ROLL` on frame 6, the landing
    /// on frame 18; none once he bonks), func_80843E64 as a fall ends (`Player_PlayLandingSfx`), and func_80838940 for the
    /// auto-jump off a ledge (`Player_PlayJumpingSfx` and his child auto-jump voice). The jump and landing sounds add the
    /// surface sound offset of the floor he stands, or last stood, on (`floorSfxOffset`).
    #[inline(never)]
    #[optimize(size)]
    pub fn movement_sounds(&self, col: Option<&Col>) {
        // SAFETY: single-threaded; only this function touches them.
        let (was, floor) = unsafe { (&mut *core::ptr::addr_of_mut!(MOVE_WAS), &mut *core::ptr::addr_of_mut!(MOVE_FLOOR)) };
        if self.on_ground {
            if let (Some(poly), Some(col)) = (self.floor_poly, col) {
                *floor = col.surface(poly).sfx_offset() as u16;
            }
        }
        let fall = self.action == Action::Fall;
        if self.action == Action::Roll && !self.bonked {
            if self.anim_crossed(1) {
                movement_sound(SFX_VO_SWORD_N_KID);
            } else if self.anim_crossed(6) {
                movement_sound(SFX_WALK + *floor);
                movement_sound(SFX_ROLL);
            } else if self.anim_crossed(18) {
                movement_sound(SFX_LAND + *floor);
            }
        } else if *was && !fall && self.on_ground && self.fall_stun == 0 {
            movement_sound(SFX_LAND + *floor);
        } else if !*was && fall && matches!(self.anim.anim, ANIM_JUMP | ANIM_RUN_JUMP) {
            movement_sound(SFX_JUMP + *floor);
            movement_sound(SFX_VO_AUTO_JUMP_KID);
        }
        *was = fall;
        if self.action == Action::Idle {
            // Player_ProcessFidgetAnimSfxList: the stretch's sigh (child voice), the tunic's cloth pats, the foot taps (a footstep on his
            // floor), the critical-health breath.
            let at = |frames: &[i32]| frames.iter().any(|&f| self.anim_crossed(f));
            match self.anim.anim {
                FIDGET_STRETCH if self.anim_crossed(20) => movement_sound(SFX_VO_RELAX_KID),
                FIDGET_TUNIC if at(&[44, 48, 52, 56, 60]) => movement_sound(SFX_CALM_HIT),
                FIDGET_TAP if at(&[25, 30, 44, 48, 52, 56]) => movement_sound(SFX_WALK + *floor),
                FIDGET_HEAT1 if self.anim_crossed(13) => movement_sound(SFX_VO_BREATH_REST_KID),
                FIDGET_HEAT2 if self.anim_crossed(10) => movement_sound(SFX_VO_BREATH_REST_KID),
                _ => {}
            }
        }
    }

    /// `LinkAnimation_OnFrame` after this tick's update of a once-through clip: whether it reached `frame` (whole frames).
    #[inline(always)]
    fn anim_crossed(&self, frame: i32) -> bool {
        let at = frame << 12;
        let previous = self.anim.frame - fixed::mul(self.anim.play_speed, UPDATE_SCALE);
        previous < at && self.anim.frame >= at
    }
}

/// Whether Link was falling at the last [`Player::movement_sounds`], and the sound offset of the floor he last stood on.
static mut MOVE_WAS: bool = false;
static mut MOVE_FLOOR: u16 = 0;

/// `NA_SE_PL_WALK_GROUND`, `NA_SE_PL_JUMP`, `NA_SE_PL_LAND` (each + the floor's offset), `NA_SE_PL_ROLL`, and Link's child voices
/// (the adult id + 0x20): `NA_SE_VO_LI_SWORD_N`, `NA_SE_VO_LI_AUTO_JUMP`.
const SFX_WALK: u16 = 0x0800;
const SFX_JUMP: u16 = 0x0810;
pub(crate) const SFX_LAND: u16 = 0x0820;
const SFX_ROLL: u16 = 0x083C;
const SFX_VO_SWORD_N_KID: u16 = 0x6820;
const SFX_VO_AUTO_JUMP_KID: u16 = 0x6834;
/// The fidgets' sounds: `NA_SE_VO_LI_RELAX` and `NA_SE_VO_LI_BREATH_REST` (child: + 0x20), `NA_SE_PL_CALM_HIT`.
const SFX_VO_RELAX_KID: u16 = 0x6831;
const SFX_VO_BREATH_REST_KID: u16 = 0x6829;
const SFX_CALM_HIT: u16 = 0x0871;

/// A roll that ends against a wall (`Player_Action_Roll`): Player_RequestQuake(33267, 3, 12) is the caller's (`Events::fall_impact` 3),
/// then Player_RequestRumble(255, 20, 150), NA_SE_PL_BODY_HIT and his child NA_SE_VO_LI_CLIMB_END.
#[inline(always)]
fn bonk(ev: &mut Events) {
    ev.fall_impact = 3;
    crate::rumble::request(crate::rumble::Rumble { strength: 255, duration: 20, decrease: 150 });
    movement_sound(0x083E);
    movement_sound(0x6824);
}

/// A movement sound, where the area's bank has it (the forest's and the tree's carry the roll and the jump; the landings
/// only the tree's): elsewhere it is silent and not counted as a miss. On the console only (the host checks share this file).
#[inline(always)]
fn movement_sound(id: u16) {
    #[cfg(target_arch = "mips")]
    crate::sfx::play_if_held(id);
    #[cfg(all(test, not(target_arch = "mips")))]
    MOVEMENT_CUES.with(|c| c.borrow_mut().push(id));
    #[cfg(all(not(test), not(target_arch = "mips")))]
    let _ = id;
}

#[cfg(all(test, not(target_arch = "mips")))]
std::thread_local! {
    static MOVEMENT_CUES: std::cell::RefCell<Vec<u16>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
mod exit_walk_tests {
    use super::*;
    use crate::collision::PolyClass;

    fn aligned(path: &str) -> Vec<u32> {
        let b = std::fs::read(path).unwrap();
        let mut w = vec![0u32; b.len().div_ceil(4)];
        unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), w.as_mut_ptr().cast::<u8>(), b.len()) };
        w
    }
    fn bytes(words: &[u32]) -> &[u8] {
        unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }
    }
    fn scene_col(stem: &str) -> Vec<u32> {
        aligned(&format!("{}/scenes/{stem}_scene.col", std::env::var("OOT_MIDO_DATA").unwrap()))
    }

    /// Every exit floor of Link's House, the Kokiri houses and the shop is a floor conveyor (`SurfaceType_IsFloorConveyor`, speed 3):
    /// out through the door, -z in the houses (direction 32, 0x8000) and +z in the shop (direction 0).
    #[test]
    fn the_exit_floors_of_the_interiors_are_conveyors_that_point_out() {
        for (stem, yaw) in [("link_home", -0x8000i16), ("kokiri_home", -0x8000), ("kokiri_home3", -0x8000), ("kokiri_home4", -0x8000),
            ("kokiri_home5", -0x8000), ("kokiri_shop", 0)] {
            let words = scene_col(stem);
            let col = Col::new(bytes(&words)).unwrap();
            let exits: Vec<u16> = (0..col.polys().len() as u16).filter(|&p| col.exit_entrance(p).is_some()).collect();
            assert!(!exits.is_empty(), "{stem} has an exit");
            for p in exits {
                assert_eq!(col.floor_conveyor_yaw(p), Some(yaw), "{stem} exit poly {p}");
            }
            let plain = (0..col.polys().len() as u16).find(|&p| col.exit_entrance(p).is_none() && col.polys()[p as usize].class() == PolyClass::Floor);
            assert_eq!(plain.and_then(|p| col.floor_conveyor_yaw(p)), None, "{stem}: an ordinary floor has no conveyor");
        }
    }

    /// Player_HandleExitsAndVoids -> func_80838E70: Link walks onto the Kokiri house's exit at an angle; the exit hands back its conveyor
    /// yaw and, walked along it (`Player_Action_80845CA4` at the entrance speed), he turns square to the door and keeps walking out (-z).
    #[test]
    fn the_walk_out_turns_link_to_the_exit_conveyor() {
        let words = scene_col("kokiri_home");
        let col = Col::new(bytes(&words)).unwrap();
        let skm_words = aligned(&std::env::var("OOT_CRAWL_SKM").unwrap());
        let skm = Skm::new(bytes(&skm_words)).unwrap();
        // Facing the door 0x2000 off square (towards +x), a few steps in front of it.
        let start_yaw = 0x6000i16;
        let mut p = Player::new([-30, 0, -110], start_yaw);
        p.indoors = true;
        for _ in 0..3 { p.update(&Input::default(), 0, Some(&col), &skm); }
        let walk = Input { stick_y: 60, ..Input::default() };
        let mut exit = None;
        for _ in 0..60 {
            let ev = p.update(&walk, p.shape_yaw, Some(&col), &skm);
            if ev.exit.is_some() { exit = Some(ev.exit_yaw); break; }
        }
        let yaw = exit.expect("Link reaches the exit").expect("the exit is a floor conveyor");
        assert_eq!(yaw, -0x8000);
        let z0 = p.pos_units()[2];
        for _ in 0..20 { p.update(&walk, yaw, Some(&col), &skm); }
        assert!(p.shape_yaw.wrapping_sub(yaw).unsigned_abs() < 0x400, "square to the door: {:#x}", p.shape_yaw);
        assert!(p.pos_units()[2] < z0 - 40, "still walking out: {} -> {}", z0, p.pos_units()[2]);
    }

    /// Player_SetBootData: in a ROOM_TYPE_INDOORS room R_RUN_SPEED_LIMIT is 500, so the run tops out at 5.0 instead of 5.5.
    #[test]
    fn an_indoor_room_caps_the_run_at_five() {
        let words = scene_col("kokiri_home");
        let col = Col::new(bytes(&words)).unwrap();
        let skm_words = aligned(&std::env::var("OOT_CRAWL_SKM").unwrap());
        let skm = Skm::new(bytes(&skm_words)).unwrap();
        let top = |indoors: bool| {
            let mut p = Player::new([-60, 0, 100], -0x8000);
            p.indoors = indoors;
            let mut top = 0;
            for _ in 0..24 {
                p.update(&Input { stick_y: 60, ..Input::default() }, -0x8000, Some(&col), &skm);
                top = top.max(p.speed_xz);
            }
            top
        };
        assert_eq!(top(true), RUN_SPEED_LIMIT_INDOORS);
        assert_eq!(top(false), RUN_SPEED_LIMIT);
    }

    #[cfg(feature = "onepointcam")]
    #[test]
    fn web_camera_restarts_putaway_cooldown_but_ladder_camera_does_not() {
        use crate::{followcam::FollowCam, onepoint};
        for (cs, blocked) in [(3020, true), (3010, false)] {
            let mut p = Player::new([0; 3], 0);
            let mut cam = FollowCam::new([0; 3], 0);
            p.holds_item = true;
            for _ in 0..21 { p.update_a_label(false); }
            assert_eq!(p.a_label, label::PUT_AWAY);
            onepoint::request(onepoint::Request {
                alternate_chime: false, cs, timer: 40, cat: 1, pos: [100, 0, 100], rot: [0; 3], face: None,
            });
            for age in 1..=40 {
                cam.update([0; 3], 0, None, false, None, 0);
                if age == 40 { break; }
                assert_eq!(cam.onepoint_halts(), blocked);
                p.update_a_label(false);
                assert_eq!(p.a_label, if blocked { label::NONE } else { label::PUT_AWAY });
            }
            assert!(!cam.onepoint_halts());
            for age in 1..=21 {
                p.update_a_label(false);
                let waiting = blocked && age <= 20;
                assert_eq!(p.a_label, if waiting { label::NONE } else { label::PUT_AWAY });
            }
        }
    }

    /// `Player_UpdateInterface`: Attack while he runs outdoors, nothing indoors, Put Away 20 ticks after it could first say so; and
    /// `Player_ActionHandler_Roll`: a still A is Navi's when his hands are empty.
    #[test]
    fn the_a_button_names_what_link_would_do() {
        let words = scene_col("kokiri_home");
        let col = Col::new(bytes(&words)).unwrap();
        let skm_words = aligned(&std::env::var("OOT_CRAWL_SKM").unwrap());
        let skm = Skm::new(bytes(&skm_words)).unwrap();
        let run = Input { stick_y: 60, ..Input::default() };
        for (indoors, expected) in [(false, label::ATTACK), (true, label::NONE)] {
            let mut p = Player::new([-60, 0, 100], -0x8000);
            p.indoors = indoors;
            for _ in 0..6 { p.update(&run, -0x8000, Some(&col), &skm); }
            assert_eq!(p.a_label, expected);
        }
        let mut p = Player::new([-60, 0, 100], -0x8000);
        p.navi_out = true;
        let blank = (0..40).take_while(|_| { p.update(&Input::default(), -0x8000, Some(&col), &skm); p.a_label == label::NONE }).count();
        assert_eq!((blank, p.a_label), (20, label::PUT_AWAY));
        assert!(p.a_idle == AIdle::None);
        p.update(&Input { a_press: true, ..Input::default() }, -0x8000, Some(&col), &skm);
        assert!(p.a_idle == AIdle::Navi && p.action == Action::Idle);
    }
}

#[cfg(test)]
mod bonk_tests {
    use super::*;

    /// Player_Action_Roll: at 7 units a frame or more straight into a wall Link falls back (speed reversed, hip_down) and the original
    /// asks for a quake (33267, 3, 12), a rumble (255, 20, 150), NA_SE_PL_BODY_HIT and his voice. Slower, nothing.
    #[test]
    fn a_roll_into_a_wall_shakes_the_camera_and_the_pad() {
        let words: Vec<u32> = std::fs::read(std::env::var("OOT_CRAWL_SKM").expect("native gameplay asset path required"))
            .unwrap()
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        let skm = Skm::new(unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }).unwrap();
        for (speed, hit) in [(7 * ONE, true), (7 * ONE - 1, false)] {
            crate::rumble::reset();
            let mut player = Player::new([0; 3], 0);
            player.action = Action::Roll;
            player.speed_xz = speed;
            player.wall_interact = true;
            player.world_yaw_to_wall = 0x1FFF;
            let mut ev = Events::default();
            player.action_roll(0, &skm, &mut ev);
            assert_eq!(player.bonked, hit);
            assert_eq!(ev.fall_impact, if hit { 3 } else { 0 });
            assert_eq!(crate::rumble::strength(), if hit { 255 } else { 0 });
            if hit {
                assert_eq!(crate::rumble::duration(), 20);
                assert_eq!(player.speed_xz, -speed);
                assert_eq!(player.anim.anim, ANIM_HIP_DOWN);
            }
        }
    }
}

// The manual jump. Kept at the end of the file (the profile is keyed by source line).
impl Player {
    /// Link may jump: he stands on the ground in one of the three ordinary ground actions (standing, turning, running), not in the
    /// stun of a hard landing and not on a steep slope's floor (`FLOOR_EFFECT_1`, where he is about to slide). Every other action
    /// refuses: the air (so no second jump), a roll, a talk, the crawl, the ledge, climb, push and pull actions, a swing, the
    /// guard, a hit, a cue's motion, swimming, a hop and a slide.
    #[inline(always)]
    fn jump_allowed(&self) -> bool {
        self.on_ground && matches!(self.action, Action::Idle | Action::TurnInPlace | Action::Run) && self.fall_stun == 0 && self.floor_effect != 1
    }

    /// The jump button on the ground: `func_8083A4A8` and `func_80838940` exactly as the original's run off an edge called them,
    /// with its own launch table: over `IREG(66)` (5.4) the run jump's `IREG(67)` (7.5), slower `IREG(68) + IREG(69) * speed`
    /// (1.25 + 0.4 v), so a jump from rest is the original's smallest launch, a hop of under one unit. Nothing is added to the
    /// original's physics. The clip is the run jump's when he runs where he faces, else the jump's.
    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[optimize(size)]
    fn manual_jump(&mut self, skm: &Skm) {
        let aligned = self.yaw.wrapping_sub(self.shape_yaw).unsigned_abs() < 0x1000;
        self.setup_action(Action::Fall);
        self.anim.play_once(skm, if aligned && self.speed_xz > 4 * ONE { ANIM_RUN_JUMP } else { ANIM_JUMP });
        self.vel_y = if self.speed_xz > IREG66 { IREG67 } else { IREG68 + (IREG69 * self.speed_xz) / 1000 };
        self.on_ground = false;
        self.av2 = 1;
        self.jumped = true;
    }
}

/// The manual jump (the remake controls): nothing launches Link but a fresh press of the jump button on the ground.
#[cfg(test)]
mod manual_jump_tests {
    use super::*;

    fn aligned(name: &str) -> Vec<u32> {
        let bytes = std::fs::read(std::env::var(name).expect("native gameplay asset path required")).unwrap();
        bytes.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
    }
    fn bytes(words: &[u32]) -> &[u8] {
        unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }
    }
    const JUMP: Input = Input { stick_x: 0, stick_y: 0, a_press: false, a_held: false, c_up_press: false, b_press: false, jump_press: true };
    const RUN: Input = Input { stick_x: 0, stick_y: 60, a_press: false, a_held: false, c_up_press: false, b_press: false, jump_press: false };
    /// Kokiri Forest, the platform edge the reviewed route used to be launched from: (1044, 0, 371), running towards -z.
    const EDGE: [i32; 3] = [1044, 0, 430];
    const SOUTH: i16 = -0x8000;

    fn settled(col: &Col, skm: &Skm, at: [i32; 3]) -> Player { let mut player = settled_classic(col, skm, at); player.manual = true; player }
    fn settled_classic(col: &Col, skm: &Skm, at: [i32; 3]) -> Player { let mut player = Player::new(at, SOUTH); assert!(!player.manual, "a new Link is Classic's until the scheme says otherwise");
        for _ in 0..6 { player.update(&Input::default(), SOUTH, Some(col), skm); }
        assert!(player.on_ground && player.action == Action::Idle);
        player
    }

    #[test]
    fn running_off_an_edge_falls_and_is_never_launched() {
        let (c, s) = (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"));
        let (col, skm) = (Col::new(bytes(&c)).unwrap(), Skm::new(bytes(&s)).unwrap());
        let mut player = settled(&col, &skm, EDGE);
        let ground = player.pos[1];
        let mut left = false;
        for _ in 0..40 {
            player.update(&RUN, SOUTH, Some(&col), &skm);
            assert!(!player.jumped, "no automatic jump");
            assert!(player.pos[1] <= ground, "he never rises off the edge");
            assert!(!matches!(player.anim.anim, ANIM_JUMP | ANIM_RUN_JUMP));
            left |= !player.on_ground;
        }
        assert!(left, "the run reached the edge and left the ground");
        assert!(player.pos[1] < ground - 20 * 256, "and fell");
    }

    #[test]
    fn a_fresh_press_at_a_run_launches_the_run_jump_once() {
        let (c, s) = (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"));
        let (col, skm) = (Col::new(bytes(&c)).unwrap(), Skm::new(bytes(&s)).unwrap());
        let mut player = settled(&col, &skm, [EDGE[0], EDGE[1], EDGE[2] + 60]);
        for _ in 0..8 { player.update(&RUN, SOUTH, Some(&col), &skm); }
        assert!(player.on_ground && player.action == Action::Run && player.speed_xz > IREG66);
        let ground = player.pos[1];
        player.update(&Input { jump_press: true, ..RUN }, SOUTH, Some(&col), &skm);
        assert!(player.jumped && !player.on_ground && player.action == Action::Fall);
        assert_eq!((player.vel_y, player.anim.anim), (IREG67, ANIM_RUN_JUMP), "the run-off jump's own launch and clip");
        // A second press in the air is nothing: the speed goes on falling by gravity alone.
        let mut before = player.vel_y;
        let mut top = ground;
        for _ in 0..6 {
            player.update(&Input { jump_press: true, ..RUN }, SOUTH, Some(&col), &skm);
            assert!(player.vel_y < before, "no second launch in the air");
            before = player.vel_y;
            top = top.max(player.pos[1]);
        }
        assert!(top > ground + 15 * 256);
    }

    #[test]
    fn airborne_audio_uses_separate_clearance_and_distance_thresholds_once_per_fall() {
        let body = aligned("OOT_CRAWL_SKM");
        let skm = Skm::new(bytes(&body)).unwrap();
        for (initial, drop, clear, expected) in [
            (800, 120, 281, &[][..]), (801, 120, 281, &[0x6827]),
            (800, 121, 280, &[]), (800, 121, 281, &[0x6828]), (801, 121, 281, &[0x6827, 0x6828])
        ] {
            for manual in [false, true] {
                let mut p = Player::new([0, 0, 0], SOUTH);
                p.manual = manual;
                p.setup_action(Action::Fall);
                p.on_ground = false;
                p.ydist_to_floor = initial;
                p.vel_y = -1;
                MOVEMENT_CUES.with(|c| c.borrow_mut().clear());
                p.action_fall(SOUTH, &skm, &mut Events::default());
                p.fall_distance = drop;
                p.ydist_to_floor = clear;
                for _ in 0..3 { p.action_fall(SOUTH, &skm, &mut Events::default()); }
                MOVEMENT_CUES.with(|c| assert_eq!(c.take(), expected));
            }
        }
    }

    #[test]
    fn landing_feedback_thresholds_exclude_soft_ground() {
        let (c, s) = (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"));
        let (col, skm) = (Col::new(bytes(&c)).unwrap(), Skm::new(bytes(&s)).unwrap());
        for (distance,floor,expected) in [(200,0,0),(201,0,4),(399,0,4),(400,0,1),
                (799,0,1),(800,0,2),(801,6,0),(401,9,0)] {
            let mut p = settled(&col, &skm, [EDGE[0], EDGE[1], EDGE[2]+60]);
            let mut ev = Events::default();
            p.setup_action(Action::Fall);p.fall_distance=distance;p.floor_type=floor;
            p.action_fall(SOUTH,&skm,&mut ev);
            assert_eq!(ev.fall_impact,expected);
        }
    }
    #[test]
    fn held_landing_offsets_only_the_drawn_root_after_each_stun_decrement() {
        use crate::skeleton::{Pose,rot_y16};
        let (c, s) = (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"));
        let (col, skm) = (Col::new(bytes(&c)).unwrap(), Skm::new(bytes(&s)).unwrap());
        for (distance, duration) in [(400, 10), (800, 20)] {
            let mut p = settled(&col, &skm, [EDGE[0], EDGE[1], EDGE[2]+60]);
            let start = p.pos;
            p.setup_action(Action::Fall);
            p.fall_distance = distance;
            p.action_fall(SOUTH, &skm, &mut Events::default());
            assert_eq!(p.fall_stun, duration);
            for _ in 0..6 {
                p.update(&Input::default(), SOUTH, Some(&col), &skm);
                assert_eq!(p.landing_model_y, 0);
            }
            let base = skm.frame(ANIM_LANDING as usize, 8).unwrap()[1] as i32;
            let mut pose = Pose::new();
            for left in (0..duration).rev() {
                p.update(&Input::default(), SOUTH, Some(&col), &skm);
                assert_eq!(p.fall_stun, left);
                assert_eq!(p.pos, start);
                assert!(pose.compute_q12_movement(&skm, p.anim.anim as usize, p.anim.frame as u32,
                    &rot_y16(p.shape_yaw), p.crawl_pose_root(), None, p.landing_model_y));
                assert_eq!(pose.root[1], base + (left as i32 & 1) * 80 - 40);
            }
            p.update(&Input::default(), SOUTH, Some(&col), &skm);
            assert_eq!(p.landing_model_y, 0);
        }
    }

    #[test]
    fn a_standing_press_is_the_originals_smallest_hop_and_lands_where_it_stood() {
        let (c, s) = (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"));
        let (col, skm) = (Col::new(bytes(&c)).unwrap(), Skm::new(bytes(&s)).unwrap());
        let mut player = settled(&col, &skm, [EDGE[0], EDGE[1], EDGE[2] + 60]);
        let start = player.pos;
        player.update(&JUMP, SOUTH, Some(&col), &skm);
        assert!(player.jumped && player.action == Action::Fall && player.anim.anim == ANIM_JUMP);
        assert_eq!(player.vel_y, IREG68, "the original's launch table at rest: 1.25, nothing added");
        let mut top = start[1];
        let mut ticks = 0;
        while !player.on_ground {
            player.update(&Input::default(), SOUTH, Some(&col), &skm);
            top = top.max(player.pos[1]);
            ticks += 1;
            assert!(ticks < 40);
        }
        assert!(top < start[1] + 256, "the original's launch from rest does not clear one unit (gravity takes it within the tick): {}", top - start[1]);
        assert_eq!(player.pos, start);
        for _ in 0..30 { player.update(&Input::default(), SOUTH, Some(&col), &skm); }
        assert!(player.action == Action::Idle && player.on_ground);
    }

    /// The states that refuse the press: every action but standing, turning and running (the air, a roll, a talk, the crawl, the
    /// ledge and climb actions, the push and pull, a swing, the guard, a hit, a cue's motion, swimming, a hop, a slide), the
    /// landing stun and the steep slope's floor.
    #[test]
    fn the_press_is_refused_outside_the_ordinary_ground_actions() {
        let (c, s) = (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"));
        let (col, skm) = (Col::new(bytes(&c)).unwrap(), Skm::new(bytes(&s)).unwrap());
        for action in [Action::Fall, Action::Roll, Action::Talk, Action::CrawlEnter, Action::Crawl, Action::CrawlExit, Action::LedgeStep,
            Action::LedgeJump, Action::LedgeHang, Action::LedgeClimb, Action::Climb, Action::ClimbEnd, Action::PushWait, Action::Push,
            Action::Pull, Action::PushEnd, Action::Sword, Action::Guard, Action::GuardEnter, Action::Hurt, Action::Cutscene, Action::Swim,
            Action::Hop, Action::Slide] {
            let mut player = settled(&col, &skm, [EDGE[0], EDGE[1], EDGE[2] + 60]);
            player.action = action;
            assert!(!player.jump_allowed(), "{}", action as u8);
        }
        let mut player = settled(&col, &skm, [EDGE[0], EDGE[1], EDGE[2] + 60]);
        assert!(player.jump_allowed());
        player.fall_stun = 3;
        assert!(!player.jump_allowed(), "the landing stun");
        player.fall_stun = 0;
        player.floor_effect = 1;
        assert!(!player.jump_allowed(), "the steep slope");
        player.floor_effect = 0;
        player.on_ground = false;
        assert!(!player.jump_allowed(), "the air");
    }

    #[test]
    fn a_held_button_is_one_press() {
        use psx_pad::{ButtonState, PadState};
        let pad = |bits: u16| PadState { buttons: ButtonState::from_bits(bits), ..PadState::NONE };
        let (none, held) = (pad(0), pad(bind::JUMP));
        assert!(Input::from_pad(&held, &none).jump_press);
        assert!(!Input::from_pad(&held, &held).jump_press, "held: no repeat");
        assert!(!Input::from_pad(&none, &held).jump_press);
        assert!(!Input::from_pad(&pad(bind::A), &none).jump_press);
    }

    /// Classic: the original's automatic jump off an edge, and no jump button.
    #[test]
    fn classic_running_off_an_edge_is_launched_as_the_original() {
        let (c, s) = (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"));
        let (col, skm) = (Col::new(bytes(&c)).unwrap(), Skm::new(bytes(&s)).unwrap());
        let mut player = settled_classic(&col, &skm, EDGE);
        let ground = player.pos[1];
        let mut top = ground;
        let mut launch = None;
        for _ in 0..40 {
            let was = player.on_ground;
            player.update(&RUN, SOUTH, Some(&col), &skm);
            if was && !player.on_ground && launch.is_none() { launch = Some((player.jumped, player.anim.anim, player.action)); }
            top = top.max(player.pos[1]);
        }
        assert_eq!(launch, Some((true, ANIM_RUN_JUMP, Action::Fall)), "the run off the edge is the automatic run jump");
        assert!(top > ground + 15 * 256, "and he rises: {}", top - ground);
    }

    #[test]
    fn classic_ignores_the_jump_press() {
        let (c, s) = (aligned("OOT_CRAWL_COL"), aligned("OOT_CRAWL_SKM"));
        let (col, skm) = (Col::new(bytes(&c)).unwrap(), Skm::new(bytes(&s)).unwrap());
        let mut player = settled_classic(&col, &skm, [EDGE[0], EDGE[1], EDGE[2] + 60]);
        let start = player.pos;
        for _ in 0..4 {
            player.update(&JUMP, SOUTH, Some(&col), &skm);
            assert!(!player.jumped && player.on_ground && player.action == Action::Idle && player.pos == start);
        }
        for _ in 0..3 { player.update(&RUN, SOUTH, Some(&col), &skm); }
        player.update(&Input { jump_press: true, ..RUN }, SOUTH, Some(&col), &skm);
        assert!(!player.jumped && player.on_ground, "nor at a run on the flat");
    }
}

impl Player {
    /// Player_Action_Roll (before the bonk), Player_Action_SlideOnSlope.
    /// Only dirt and sand use func_8084269C. The sound offset already
    /// follows the last supported floor in movement_sounds.
    #[inline(always)]
    pub(crate) fn raises_dust(&self, surface: u16) -> bool {
        surface <= 1 && (self.action == Action::Slide || (self.action == Action::Roll && !self.bonked))
    }

    #[cfg(target_arch = "mips")]
    #[inline(always)]
    pub(crate) fn foot_dust(&self) {
        // SAFETY: movement_sounds finished before the Sword image runs.
        if self.raises_dust(unsafe { MOVE_FLOOR }) {
            // SAFETY: the previous draw's pose is read only during update.
            let pose = unsafe { &*core::ptr::addr_of!(crate::LINK_POSE) };
            crate::death_fx::foot_pair(self.prev_pos, self.floor_y, pose,
                [crate::PLAYER_LIMB_L_FOOT, crate::PLAYER_LIMB_R_FOOT]);
        }
    }
}

#[test]
fn soft_floor_dust_excludes_idle_hard_ground_and_wall_hits() {
    let mut p = Player::new([0; 3], 0);
    assert!(!p.raises_dust(0));
    for action in [Action::Roll, Action::Slide] {
        p.action = action;
        for i in 0..16 { assert_eq!(p.raises_dust(i), i < 2); }
    }
    p.action = Action::Roll;
    p.bonked = true;
    assert!(!p.raises_dust(1));
}


#[cfg(test)]
#[test]
fn free_gait_mixes_the_two_stance_tracks_without_changing_the_cycle() {
    let data = std::fs::read(std::env::var("OOT_CRAWL_SKM").unwrap()).unwrap();
    let words: Vec<u32> = data.chunks_exact(4)
        .map(|v| u32::from_le_bytes(v.try_into().unwrap())).collect();
    assert_eq!(words.len() * 4, data.len());
    // SAFETY: the aligned backing words own the entire slice for this test.
    let skm = Skm::new(unsafe {
        core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 4)
    }).unwrap();
    for (stance, walk, run) in [(0, ANIM_WALK, ANIM_RUN), (3, stance::FIGHTER_WALK_LONG, stance::FIGHTER_RUN_LONG)] {
        let mut player = Player::new([0; 3], 0);
        player.anim_type = stance;
        player.speed_xz = 6 * ONE;
        player.run_anim(&skm);
        assert_eq!((player.anim.anim, player.anim.morph_weight), (walk, 0));
        for over in (-1..=2 * ONE).chain((-1..=2 * ONE).rev()) {
            player.speed_xz = RUN_ANIM_SPEED + over;
            player.run_anim(&skm);
            let weight = ((over * REG37) >> 12).clamp(0, ONE);
            let phase = player.run_cycle;
            let other_phase = phase * 20 / 29;
            let a = player.anim;
            if weight >= ONE / 2 {
                assert_eq!((a.anim, a.frame, a.morph_weight), (run, other_phase, ONE-weight));
                if weight != ONE { assert_eq!((a.morph_anim, a.morph_frame), (walk, phase)); }
            } else {
                assert_eq!((a.anim, a.frame, a.morph_weight), (walk, phase, weight));
                if weight != 0 { assert_eq!((a.morph_anim, a.morph_frame), (run, other_phase)); }
            }
        }
    }
}
