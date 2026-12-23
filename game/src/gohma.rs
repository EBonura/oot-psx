//! Original Boss_Goma (0x0028), Gohma the Parasitic Armored Arachnid, in fixed point.
//!
//! The actions are `z_boss_goma.c` (Encounter, FloorMain, FloorAttackPosture, FloorPrepareAttack, FloorAttack, FloorDamaged,
//! FloorLand, FloorLandStruckDown, FloorStunned, FallJump, FallStruckDown, CeilingIdle, CeilingPrepareSpawnGohmas,
//! CeilingSpawnGohmas, CeilingMoveToCenter, WallClimb, FloorIdle, Defeated) with its eye, hit and colour updates. Lengths are Q8
//! ([`W`]), scalars Q12 ([`S`]), angles s16 binang. The owner (`gohma_world.rs`) supplies the per-tick [`Context`], the collision
//! results and the skeleton's limb positions, and receives [`Events`]: everything the original asks the rest of the game for (the
//! sub camera, Link's cutscene state, effects, sounds, the door, the children, the heart and the warp).
//!
//! The rumble: `Events::rumble` (Rumble_Override) and `Events::quake` (Actor_RequestQuakeAndRumble), by [`rumble_at`].
#![allow(dead_code)]
use crate::{
    gohma_bank::{self as bank, Bank},
    nf::{self, S, W},
    skel_anim::product_not_negative,
};
// Shared with the larvae: one copy in each image that runs them (`goma.rs`).
pub(crate) use crate::goma::{approach_angle, approach_s32, approach_zero, door_push, door_side, rand01, rand_offset, smooth_s32, yaw_of};

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_gohma.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

// SkelAnime of the 258 value joint table (root translation and eighty-five limbs), linked into this owner.
crate::skel_anim!(".overlay.oot_gohma.text", 258);

/// func_80851788 keeps positive incoming speed up to 2.5 and starts stationary Link at 0.1.
#[inline(always)]
pub(crate) fn warp_speed(incoming: i32) -> i16 {
    use crate::fixed::ONE;
    (if incoming <= 0 { ONE / 10 } else { incoming.min(5 * ONE / 2) }) as i16
}

/// PLAYER_CSACTION_10. Integrate the incoming Q12 speed before the action, as Player_Update does.
/// func_80845BA0 asks for a stop strictly inside ten units. func_80845964 keeps a stopped Link still.
#[inline(always)]
pub(crate) fn warp_walk(pos: &mut [i32; 3], target: [W; 3], yaw: &mut i16, speed: &mut i16) {
    use crate::fixed::{self, ONE};
    if *speed == 0 { return; }
    let mut v = i32::from(*speed);
    // Q12 speed is at most 10240 and the direction is signed Q12.
    // The product fits i32. Keep both shifts for negative directions too.
    let step = |dir: i32| (((v * dir) >> 12) * 3) >> 5;
    pos[0] += step(fixed::sin(*yaw));
    pos[2] += step(fixed::cos(*yaw));
    let (dx, dz) = (target[0].0 - pos[0], target[2].0 - pos[2]);
    // The warp accepts only from within 60 units. Squaring these Q8 deltas fits i32.
    if dx * dx + dz * dz < (10 << 8) * (10 << 8) {
        v = (v - 3 * ONE / 2).max(0);
    } else {
        v = (v + 2 * ONE).min(5 * ONE / 2);
        fixed::scaled_step_to_s(yaw, fixed::yaw_of(dx, dz), 2000);
    }
    *speed = v as i16;
}

#[cfg(test)]
mod warp_tests {
    use super::{warp_speed, warp_walk, W};
    use crate::fixed::ONE;

    #[test]
    fn warp_entry_caps_speed_and_keeps_a_slow_walk() {
        assert_eq!([-ONE, 0, 1, ONE, 8 * ONE].map(warp_speed), [409, 409, 1, 4096, 10240]);
    }

    #[test]
    fn warp_brakes_inside_ten_and_keeps_its_heading() {
        let mut pos = [0, -640 << 8, -(10 << 8)];
        let mut speed = (5 * ONE / 2) as i16;
        let mut yaw = 0;
        warp_walk(&mut pos, [W::ZERO; 3], &mut yaw, &mut speed);
        assert_eq!(pos[2], -1600); // 2.5 * 1.5 carries him inside before the brake
        assert_eq!(speed, ONE as i16);
        pos[0] = 80;
        warp_walk(&mut pos, [W::ZERO; 3], &mut yaw, &mut speed);
        assert_eq!((pos, yaw, speed), ([80, -640 << 8, -1216], 0, 0));
        warp_walk(&mut pos, [W::ZERO; 3], &mut yaw, &mut speed);
        assert_eq!(pos, [80, -640 << 8, -1216]);
    }

    #[test]
    fn warp_brake_is_strict_and_checks_the_post_move_position() {
        let mut yaw = 0;
        for (offset, expected) in [(0, 5 * ONE / 2), (1, ONE / 2)] {
            let mut pos = [0, 0, -(13 << 8) + offset];
            let mut speed = (2 * ONE) as i16;
            warp_walk(&mut pos, [W::ZERO; 3], &mut yaw, &mut speed);
            assert_eq!(pos[2], -(10 << 8) + offset);
            assert_eq!(i32::from(speed), expected);
        }
    }

    #[test]
    fn warp_walk_from_just_inside_the_edge_stops_off_centre() {
        for (x, z, yaw) in [(0, -59, 0), (-42, -42, 0x2000)] {
            let mut pos = [x << 8, 0, z << 8];
            let mut facing = yaw;
            let mut speed = warp_speed(0);
            for _ in 0..21 {
                warp_walk(&mut pos, [W::ZERO; 3], &mut facing, &mut speed);
            }
            let d2 = pos[0] * pos[0] + pos[2] * pos[2];
            assert!(((4 << 8)..(10 << 8)).contains(&crate::fixed::isqrt(d2)), "{pos:?}");
            assert_eq!(speed, 0);
        }
    }
}

impl Clips for Bank<'_> {
    fn frames(&self, clip: u8) -> Option<i32> {
        Bank::frames(self, clip)
    }
    fn joints(&self, clip: u8, frame: usize) -> Option<[i16; 258]> {
        Bank::joints(self, clip, frame)
    }
}

pub const ACTOR_ID: u16 = 0x0028;
/// The room centre, the spot the ceiling movement heads for, and the entrance of the arena.
const ROOM_CENTER: [W; 2] = [W::units(-150), W::units(-350)];
/// `NA_SE_EN_GOMA_*` ids (the original's sound ids).
pub mod sfx {
    pub const WALK: u16 = 0x380A;
    pub const HIGH: u16 = 0x380B;
    pub const CLIM: u16 = 0x380C;
    pub const DOWN: u16 = 0x380D;
    pub const CRY1: u16 = 0x380E;
    pub const CRY2: u16 = 0x380F;
    pub const DAM1: u16 = 0x3810;
    pub const DAM2: u16 = 0x3811;
    pub const DEAD: u16 = 0x3812;
    pub const UNARI: u16 = 0x3813;
    pub const DEMO_EYE: u16 = 0x381B;
    pub const LAST: u16 = 0x381C;
    pub const UNARI2: u16 = 0x381D;
    pub const FAINT: u16 = 0x381E;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Action {
    Encounter,
    Defeated,
    FloorAttackPosture,
    FloorPrepareAttack,
    FloorAttack,
    FloorDamaged,
    FloorLandStruckDown,
    FloorLand,
    FloorStunned,
    FallJump,
    FallStruckDown,
    CeilingSpawnGohmas,
    CeilingPrepareSpawnGohmas,
    FloorIdle,
    CeilingIdle,
    FloorMain,
    WallClimb,
    CeilingMoveToCenter,
}

/// `GohmaEyeState`.
const EYE_FOLLOW_BONUS: u8 = 0;
const EYE_NO_FOLLOW: u8 = 1;
const EYE_FOLLOW_NO_BONUS: u8 = 2;
/// `GohmaVisualState`.
const VIS_RED: usize = 0;
const VIS_DEFAULT: usize = 1;
const VIS_DEFEATED: usize = 2;
const VIS_STUNNED: usize = 4;
const VIS_HIT: usize = 5;


/// What hit the eye (`elements[0]`) since the last tick, by the damage flags of the attacker.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Hit {
    #[default]
    None,
    /// A blade; the value is `CollisionCheck_GetSwordDamage` of its damage flags.
    Sword(u8),
    /// `DMG_SLINGSHOT`.
    Seed,
    /// `DMG_DEKU_NUT`.
    Nut,
}

/// Everything the actor system computes before the actor's callback.
#[derive(Clone, Copy, Default)]
pub struct Context {
    pub player: [W; 3],
    /// `xzDistToPlayer`, `Actor_WorldYawTowardActor` and `Actor_WorldPitchTowardActor` of Link.
    pub distance: W,
    pub player_yaw: i16,
    pub player_pitch: i16,
    pub frames: u32,
    /// The floor and wall results of `Actor_UpdateBgCheckInfo` of the previous collision pass.
    pub on_ground: bool,
    pub wall: Option<i16>,
    pub hit: Hit,
    /// `player->unk_A73`: Link threw something this tick (taken by the update).
    pub threw: bool,
    pub began_battle: bool,
    pub cleared: bool,
    /// The camera the original reads from the main camera.
    pub main_eye: [W; 3],
    pub main_at: [W; 3],
    /// `projectedPos` of Gohma (view space): `x`, `y`, `z` in whole units.
    pub projected: [i32; 3],
    pub random: u32,
    /// Some collider element of Gohma touched Link last pass (`ATELEM_HIT`).
    pub at_hit_any: bool,
}

/// What the tick asks the owner to do. Sound ids are the original `NA_SE_*` values.
#[derive(Clone, Copy, Default)]
pub struct Events {
    pub sounds: [u16; 6],
    pub sound_count: u8,
    /// Link's cutscene action (`PLAYER_CSACTION_*`, 0 none); 7 gives control back.
    pub player_cs: u8,
    /// `player->actor.world.pos` x and z, and the facing, set this tick.
    pub player_pos: Option<[W; 2]>,
    pub player_yaw: Option<i16>,
    /// `Cutscene_StartManual` / `Play_CreateSubCamera` / `Play_ReturnToMainCam` + `Cutscene_StopManual`.
    pub cam_start: bool,
    pub cam_stop: bool,
    /// `Play_SetCameraAtEye` this tick (the sub camera, or the main camera during the encounter).
    pub cam: Option<([W; 3], [W; 3])>,
    /// The main camera takes the sub camera's eye and at when it ends.
    pub light_override: Option<(u8, u8)>,
    pub boss_music: u8,
    pub title_card: bool,
    pub finishing_blow: bool,
    pub set_began_battle: bool,
    pub set_clear: bool,
    /// Effects: floor dust rings at (position, scale, count), debris and flames at a position.
    pub dust: [Option<([W; 3], i16, u8)>; 2],
    pub burst: bool,
    pub quake: Option<u8>, pub rumble: u8,
    pub spawn_child: Option<u8>,
    pub spawn_door: bool,
    pub spawn_heart: bool,
    pub spawn_warp: Option<[W; 2]>,
    pub dead: bool,
    /// `EffectSsHahen_Spawn` positions: the debris of a step on the ceiling, of the dying body.
    pub hahen: [Option<[W; 3]>; 15],
    pub clears: [Clear; 3],
    pub clears_len: u8,
    /// `func_8002836C`: the white flames of the dying body.
    pub flames: [Option<[W; 3]>; 4],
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

/// One sphere of the body collider: its limb, its centre in the limb's model space, its radius and the touch damage.
const SPHERES: usize = 14;
pub const SPHERE_LIMBS: [u8; SPHERES] = [5, 11, 12, 13, 14, 22, 23, 30, 57, 64, 74, 75, 82, 82];
pub const SPHERE_RADIUS: [i16; SPHERES] = [20, 20, 15, 12, 25, 30, 15, 15, 20, 20, 30, 15, 15, 15];

#[derive(Clone, Copy)]
pub struct State {
    pub action: Action,
    pub pos: [W; 3],
    /// `world.rot.y`, `shape.rot` and the actor scale in millionths.
    pub rot_y: i16,
    pub shape: [i16; 3],
    pub scale: i32,
    pub speed: S,
    pub gravity: S,
    pub vel_y: S,
    pub anim: Anim,
    pub health: i8,
    pub frame_count: i16,
    patience: i16,
    pub eye_lid_bottom: i16,
    pub eye_lid_top: i16,
    eye_closed_timer: i16,
    pub eye_iris: [i16; 2],
    /// `childrenGohmaState`: 0 not spawned, 1 spawned, -1 dead (set by the child).
    pub children: [i16; 3],
    tail_timers: [i16; 4],
    pub tail_scale: [S; 4],
    spawn_timer: i16,
    pub eye_state: u8,
    do_not_move: bool,
    pub visual_state: usize,
    pub invincibility: i16,
    pub sub_cam: bool,
    sub_eye: [W; 3],
    sub_at: [W; 3],
    sub_follow: S,
    disable_logic: bool,
    pub decaying: i16,
    pub no_backface_culling: bool,
    pub blink: i16,
    looked_at: i16,
    pub state: i16,
    pub until_next: i16,
    timer: i16,
    sfx_faint: i16,
    pub iris_scale: [S; 2],
    pub main_env: [S; 3],
    pub eye_env: [S; 3],
    anim_frames: S,
    defeated_dist: W,
    defeated_angle: i32,
    /// `lastTailLimbWorldPos`, `firstTailLimbWorldPos`, `rightHandBackLimbWorldPos`, `leftHandBackLimbWorldPos`,
    /// `actor.focus.pos`: written from the skeleton's limb positions each tick.
    pub last_tail: [W; 3],
    pub first_tail: [W; 3],
    pub right_hand: [W; 3],
    pub left_hand: [W; 3],
    pub focus: [W; 3],
    /// `defeatedLimbPositions` in whole units and `deadLimbsState` (1 asked, 2 gone).
    pub limb_pos: [[i16; 3]; bank::LIMBS],
    pub dead_limbs: [u8; bank::LIMBS],
    pub attention: bool,
    pub hostile: bool,
    /// The AC/AT elements registered by the last update: AC on, AT on.
    pub ac: bool,
    pub at: bool,
    pub at_hit: bool,
    pub killed: bool,
    pub shadow_scale: i16,
    pub unlit: bool,
    rand: u32,
    /// What the last update observed of the world, kept for the next one.
    pub floor: W,
    pub ground: bool,
    /// The wall the last background check touched, and the yaw of the last wall touched at all (`wallYaw`, which outlives the contact).
    pub wall: Option<i16>,
    wall_yaw: i16,
    /// The door block is down (`DOORSHUTTER_PARAMS(SHUTTER_GOHMA_BLOCK)`): the doorway is a wall.
    pub door_down: bool,
    /// `envCtx.adjAmbientColor` and `adjFogColor`: the flash of the dying body.
    pub adj_ambient: [i16; 3],
    pub adj_fog: [i16; 3],
}



/// The ceiling/ground the actor moves along: the room's dimensions the original hard-codes.
const CEILING_Y: W = W::units(-320);

crate::decomp_trig!(, ".overlay.oot_gohma.text");
ovl! {
/// `Math_ApproachF` on a length.
pub(crate) fn approach_w(value: &mut W, target: W, fraction: S, step: W) {
    if *value != target {
        let mut amount = (target - *value) * fraction;
        if amount >= step { amount = step; } else if amount <= -step { amount = -step; }
        *value += amount;
    }
}
}
/// `Math_SmoothStepToF` on a length; returns the distance left to the target. A length and a scalar share the Q12 multiply and
/// the plain i32 add, compare and abs, so this is [`smooth_s32`] on the same bits (one copy in the Gohma image).
#[inline(always)]
fn smooth_w(value: &mut W, target: W, fraction: S, step: W, minimum: W) -> W {
    // SAFETY: `W` and `S` are both `#[repr(transparent)]` over `i32`.
    W(smooth_s32(unsafe { &mut *(value as *mut W).cast::<S>() }, S(target.0), fraction, S(step.0), S(minimum.0)).0)
}
ovl! {
/// `Rand_CenteredFloat(range)`: `(Rand_ZeroOne() - 0.5) * range` as a length.
fn rand_centered(state: &mut u32, range: i32) -> W {
    W::units(range) * (rand01(state) - S::ratio(1, 2))
}
}

/// The eight colour rows of `BossGoma_UpdateMainEnvColor` (`colors1`, `colors2`) and the eye's.
const COLORS1: [[i32; 3]; 6] = [[255, 17, 0], [0, 255, 170], [50, 50, 50], [0, 255, 170], [0, 255, 170], [0, 255, 170]];
const COLORS2: [[i32; 3]; 6] = [[255, 17, 0], [0, 255, 170], [50, 50, 50], [0, 255, 170], [0, 0, 255], [255, 17, 0]];
const EYE_COLORS: [[i32; 3]; 6] = [[255, 17, 0], [255, 255, 255], [50, 50, 50], [0, 255, 170], [0, 255, 170], [0, 255, 170]];

impl State {
    ovl! {
    /// `BossGoma_Init` and `BossGoma_SetupEncounter`: upside down on the ceiling, ten health, the walk loop.
    pub fn new_at(dest: *mut Self, bank: &Bank<'_>, seed: u32) -> Option<()> {
        // Built where it lives, from zeroes: a `State` literal is 2 KB of the scene load's stack, and the stack has no room to spare.
        // Zero is `Action::Encounter`, `None`, false and nothing for every number; the fields that are not zero follow.
        // SAFETY: the caller hands the address of a `State`'s storage (the world's slab) that nothing else uses.
        unsafe { core::ptr::write_bytes(dest, 0, 1); }
        // SAFETY: zero is a valid `State` (see above).
        let state = unsafe { &mut *dest };
        state.pos = [W::ZERO, W::units(-300), W::ZERO];
        state.shape = [-0x8000, 0, 0];
        state.scale = 10000;
        state.health = 10;
        state.tail_scale = [S::ONE; 4];
        state.eye_state = EYE_FOLLOW_BONUS;
        state.visual_state = VIS_DEFAULT;
        state.disable_logic = true;
        state.iris_scale = [S::ONE; 2];
        state.attention = true;
        state.hostile = true;
        state.shadow_scale = 150;
        state.rand = seed;
        state.gravity = S::ZERO;
        // Gravity -2 once it is let go; the init chain's `gravity` is -2 and Init zeroes it for the ceiling.
        state.change(bank, bank::ANIM_WALK, S::ONE, S::ZERO, true, -15)?;
        Some(())
    }
    }
    ovl! {
    /// `Animation_Change` with a start frame of 0: `end` is the last frame for a loop or the clip's last frame for `ONCE`.
    fn change(&mut self, bank: &Bank<'_>, clip: u8, speed: S, start: S, looping: bool, morph: i32) -> Option<()> {
        let last = bank.frames(clip)? - 1;
        self.anim.change(bank, clip, speed, start, S::int(last), looping, morph)
    }
    }
    ovl! {
    fn last_frame(bank: &Bank<'_>, clip: u8) -> Option<S> {
        Some(S::int(bank.frames(clip)? - 1))
    }
    }
}

// The setups of each action: `BossGoma_Setup*`.
impl State {
    ovl! {
    /// `BossGoma_PlayEffectsAndSfx(arg2, amountMinus1)`: dust rings at the hands, then the stomp sound.
    fn effects_and_sfx(&mut self, which: u8, amount_minus_1: u8, e: &mut Events) {
        if which == 0 || which == 1 || which == 3 {
            e.dust[0] = Some((self.right_hand, 25, amount_minus_1));
        }
        if which == 0 || which == 2 || which == 3 {
            e.dust[1] = Some((self.left_hand, 25, amount_minus_1));
        }
        e.sound(if which == 0 { sfx::DOWN } else { sfx::WALK });
    }
    }
    ovl! {
    /// `BossGoma_SetupDefeated`.
    fn setup_defeated(&mut self, bank: &Bank<'_>, e: &mut Events) -> Option<()> {
        self.change(bank, bank::ANIM_DEATH, S::ONE, S::ZERO, false, -2)?;
        self.action = Action::Defeated;
        self.disable_logic = true;
        self.decaying = 0;
        self.no_backface_culling = false;
        self.until_next = 1200;
        self.state = 0;
        self.attention = false;
        self.hostile = false;
        self.speed = S::ZERO;
        self.shadow_scale = 0;
        e.boss_music = 1; // stop the main sequence
        e.sound(sfx::DEAD);
        Some(())
    }
    }
    ovl! {
    fn setup_floor_idle(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.until_next = rand_offset(&mut self.rand, 20, 30);
        self.change(bank, bank::ANIM_IDLE_CROUCHED, S::ONE, S::ZERO, true, -5)?;
        self.action = Action::FloorIdle;
        Some(())
    }
    }
    ovl! {
    fn setup_ceiling_idle(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.until_next = rand_offset(&mut self.rand, 20, 30);
        self.change(bank, bank::ANIM_HANG, S::ONE, S::ZERO, true, -5)?;
        self.action = Action::CeilingIdle;
        Some(())
    }
    }
    ovl! {
    fn setup_fall_jump(&mut self, bank: &Bank<'_>) -> Option<()> {
        // `Animation_Change(.., 0.0f, ANIMMODE_ONCE)`: the end frame is the start frame, 0, so the clip holds until Gohma lands.
        self.anim.change(bank, bank::ANIM_LAND, S::ONE, S::ZERO, S::ZERO, false, -5)?;
        self.action = Action::FallJump;
        self.speed = S::ZERO;
        self.vel_y = S::ZERO;
        self.gravity = S::int(-2);
        Some(())
    }
    }
    ovl! {
    fn setup_fall_struck_down(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.anim.change(bank, bank::ANIM_CRASH, S::ONE, S::ZERO, S::ZERO, false, -5)?;
        self.action = Action::FallStruckDown;
        self.speed = S::ZERO;
        self.vel_y = S::ZERO;
        self.gravity = S::int(-2);
        Some(())
    }
    }
    ovl! {
    fn setup_ceiling_spawn_gohmas(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.change(bank, bank::ANIM_LAY_EGGS, S::ONE, S::ZERO, true, -15)?;
        self.action = Action::CeilingSpawnGohmas;
        self.spawn_timer = 0;
        Some(())
    }
    }
    ovl! {
    fn setup_ceiling_prepare_spawn(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.change(bank, bank::ANIM_PREPARE_EGGS, S::ONE, S::ZERO, true, -10)?;
        self.action = Action::CeilingPrepareSpawnGohmas;
        self.until_next = 70;
        Some(())
    }
    }
    ovl! {
    fn setup_wall_climb(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.change(bank, bank::ANIM_CLIMB, S::ONE, S::ZERO, true, -10)?;
        self.action = Action::WallClimb;
        self.speed = S::ZERO;
        self.vel_y = S::ZERO;
        self.gravity = S::ZERO;
        Some(())
    }
    }
    ovl! {
    fn setup_ceiling_move_to_center(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.change(bank, bank::ANIM_WALK, S::ONE, S::ZERO, true, -5)?;
        self.action = Action::CeilingMoveToCenter;
        self.speed = S::ZERO;
        self.vel_y = S::ZERO;
        self.gravity = S::ZERO;
        self.until_next = rand_offset(&mut self.rand, 30, 60);
        Some(())
    }
    }
    ovl! {
    fn setup_floor_main(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.change(bank, bank::ANIM_WALK_CROUCHED, S::ONE, S::ZERO, true, -5)?;
        self.action = Action::FloorMain;
        self.until_next = rand_offset(&mut self.rand, 70, 110);
        Some(())
    }
    }
    ovl! {
    fn setup_floor_land(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.change(bank, bank::ANIM_LAND, S::ONE, S::ZERO, false, -2)?;
        self.action = Action::FloorLand;
        self.anim_frames = Self::last_frame(bank, bank::ANIM_LAND)?;
        Some(())
    }
    }
    ovl! {
    fn setup_floor_land_struck_down(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.change(bank, bank::ANIM_CRASH, S::ONE, S::ZERO, false, -2)?;
        self.anim_frames = Self::last_frame(bank, bank::ANIM_CRASH)?;
        self.action = Action::FloorLandStruckDown;
        Some(())
    }
    }
    ovl! {
    fn setup_floor_stunned(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.change(bank, bank::ANIM_STUNNED, S::ONE, S::ZERO, true, -2)?;
        self.action = Action::FloorStunned;
        Some(())
    }
    }
    ovl! {
    fn setup_floor_attack_posture(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.change(bank, bank::ANIM_PREPARE_ATTACK, S::ONE, S::ZERO, false, -10)?;
        self.action = Action::FloorAttackPosture;
        Some(())
    }
    }
    ovl! {
    fn setup_floor_prepare_attack(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.change(bank, bank::ANIM_STAND, S::ONE, S::ZERO, true, -10)?;
        self.action = Action::FloorPrepareAttack;
        self.until_next = 0;
        Some(())
    }
    }
    ovl! {
    fn setup_floor_attack(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.change(bank, bank::ANIM_ATTACK, S::ONE, S::ZERO, false, -10)?;
        self.action = Action::FloorAttack;
        self.state = 0;
        self.until_next = 0;
        Some(())
    }
    }
    ovl! {
    fn setup_floor_damaged(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.change(bank, bank::ANIM_DAMAGE, S::ONE, S::ZERO, false, -2)?;
        self.action = Action::FloorDamaged;
        Some(())
    }
    }
}

// Per-tick services: movement, the background check, the eye, the hit and the colours.
impl State {
    ovl! {
    /// `Actor_MoveXZGravity`: the speed along the facing, gravity on the vertical velocity, then the position by the velocity
    /// at the 20 Hz update rate (1.5).
    fn move_xz_gravity(&mut self) {
        let vx = S((self.speed.0 * (sin(self.rot_y) >> 3)) >> 12);
        let vz = S((self.speed.0 * (cos(self.rot_y) >> 3)) >> 12);
        self.vel_y += self.gravity;
        if self.vel_y < S::int(-20) { self.vel_y = S::int(-20); }
        self.pos[0] += (vx * S::ratio(3, 2)).to_w();
        self.pos[1] += (self.vel_y * S::ratio(3, 2)).to_w();
        self.pos[2] += (vz * S::ratio(3, 2)).to_w();
    }
    }
    ovl! {
    /// `Actor_UpdateBgCheckInfo`: low (below y -400) it checks wall (height 30, radius 30) and floor, on the ceiling only the wall
    /// (height 0, radius 30). Returns the wall yaw (`wallYaw`) when a wall was touched.
    fn background(&mut self, col: Option<&crate::collision::Col<'_>>, prev: [W; 3]) -> Option<i16> {
        let low = self.pos[1] < W::units(-400);
        let mut wall = None;
        if let Some(col) = col {
            let height = if low { 30 } else { 0 };
            if let Some((hit, poly)) = col.sph_vs_wall(self.pos.map(W::trunc), prev.map(W::trunc), 30, height) {
                self.pos[0] = W::units(hit[0]);
                self.pos[2] = W::units(hit[2]);
                let n = col.normal(poly);
                wall = Some(crate::fixed::atan2s(n[0], n[2]));
            }
        }
        if self.door_down { if let Some(yaw) = door_push(&mut self.pos, 30) { wall = Some(yaw); } }
        self.ground = false;
        if low {
            let probe = (prev[1] + W::units(50)).trunc();
            let hit = col.and_then(|col| col.entity_floor(self.pos[0].trunc(), probe, self.pos[2].trunc()));
            if let Some((floor, _)) = hit {
                self.floor = W::units(floor);
                if self.pos[1] <= self.floor {
                    self.pos[1] = self.floor;
                    self.ground = true;
                }
            } else {
                self.floor = W::units(-32000);
            }
        }
        wall
    }
    }
    ovl! {
    /// `BossGoma_UpdateEye`: the lids, the iris and its scale.
    fn update_eye(&mut self, ctx: &Context) {
        if self.disable_logic { return; }
        if self.eye_state == EYE_FOLLOW_BONUS {
            if ctx.threw { self.eye_closed_timer = 12; }
            if self.frame_count % 16 == 0 && rand01(&mut self.rand) < S::ratio(3, 10) { self.eye_closed_timer = 7; }
        }
        if self.children.iter().any(|&c| c > 0) { self.eye_closed_timer = 7; }
        if self.eye_closed_timer != 0 {
            self.eye_closed_timer -= 1;
            approach_angle(&mut self.eye_lid_bottom, -0xA98, 1, 0x7D0);
            approach_angle(&mut self.eye_lid_top, 0x1600, 1, 0x7D0);
        } else {
            approach_angle(&mut self.eye_lid_bottom, 0, 1, 0x7D0);
            approach_angle(&mut self.eye_lid_top, 0, 1, 0x7D0);
        }
        if self.eye_state != EYE_NO_FOLLOW {
            let mut yaw = ctx.player_yaw.wrapping_sub(self.shape[1]);
            let mut pitch = ctx.player_pitch.wrapping_sub(self.shape[0]);
            if self.shape[0] > 0x4000 || self.shape[0] < -0x4000 {
                yaw = (yaw.wrapping_add(-0x8000)).wrapping_neg();
                pitch = -0xBB8;
            }
            yaw = yaw.clamp(-0x1770, 0x1770);
            approach_angle(&mut self.eye_iris[1], yaw, 3, 0x7D0);
            approach_angle(&mut self.eye_iris[0], pitch, 3, 0x7D0);
        } else {
            approach_angle(&mut self.eye_iris[1], 0, 3, 0x3E8);
            approach_angle(&mut self.eye_iris[0], 0, 3, 0x3E8);
        }
        approach_s32(&mut self.iris_scale[0], S::ONE, S::ratio(1, 5), S::ratio(7, 100));
        approach_s32(&mut self.iris_scale[1], S::ONE, S::ratio(1, 5), S::ratio(7, 100));
    }
    }
    ovl! {
    /// `BossGoma_UpdateTailLimbsScale`: the tail limbs inflate one after the other while the children are laid.
    fn update_tail_scale(&mut self) {
        for i in 0..4 {
            if self.tail_timers[i] != 0 {
                self.tail_timers[i] -= 1;
                approach_s32(&mut self.tail_scale[i], S::ratio(3, 2), S::ratio(1, 5), S::ratio(1, 10));
            } else {
                approach_s32(&mut self.tail_scale[i], S::ONE, S::ratio(1, 5), S::ratio(1, 10));
            }
        }
    }
    }
    ovl! {
    /// `BossGoma_UpdateHit`.
    fn update_hit(&mut self, bank: &Bank<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        if self.invincibility != 0 {
            self.invincibility -= 1;
            return Some(());
        }
        if self.eye_closed_timer != 0 || self.action == Action::CeilingSpawnGohmas || ctx.hit == Hit::None { return Some(()); }
        let ceiling = matches!(self.action, Action::CeilingMoveToCenter | Action::CeilingIdle | Action::CeilingPrepareSpawnGohmas);
        if ceiling {
            self.setup_fall_struck_down(bank)?;
            e.sound(sfx::DAM2);
        } else if self.action == Action::FloorStunned && matches!(ctx.hit, Hit::Sword(damage) if damage != 0) {
            let Hit::Sword(damage) = ctx.hit else { return Some(()) };
            self.health -= damage as i8;
            if self.health > 0 {
                e.sound(sfx::DAM1);
                self.setup_floor_damaged(bank)?;
                e.burst = true;
            } else {
                self.setup_defeated(bank, e)?;
                e.finishing_blow = true;
            }
            self.invincibility = 10;
        } else if self.action != Action::FloorStunned && self.patience != 0 && matches!(ctx.hit, Hit::Seed | Hit::Nut) {
            e.sound(sfx::DAM2);
            self.invincibility = 10;
            self.setup_floor_stunned(bank)?;
            self.sfx_faint = 100;
            self.until_next = if ctx.hit == Hit::Nut { 40 } else { 90 };
            self.timer = 4;
            e.quake = Some(4);
        }
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_UpdateMainEnvColor`.
    fn update_main_env(&mut self) {
        let row = |t: &[[i32; 3]; 6]| t[self.visual_state].map(S::int);
        if self.visual_state == VIS_DEFAULT && self.frame_count & 0x10 != 0 {
            for c in &mut self.main_env { approach_s32(c, S::int(50), S::ratio(1, 2), S::int(20)); }
        } else if self.invincibility != 0 {
            self.main_env = if self.invincibility & 2 != 0 { row(&COLORS2) } else { row(&COLORS1) };
        } else {
            let target = row(&COLORS1);
            for (c, t) in self.main_env.iter_mut().zip(target) { approach_s32(c, t, S::ratio(1, 2), S::int(20)); }
        }
    }
    }
    ovl! {
    /// `BossGoma_UpdateEyeEnvColor`.
    fn update_eye_env(&mut self) {
        let target = EYE_COLORS[self.visual_state].map(S::int);
        for (c, t) in self.eye_env.iter_mut().zip(target) { approach_s32(c, t, S::ratio(1, 2), S::int(20)); }
    }
    }
    ovl! {
    /// `BossGoma_UpdateCeilingMovement(dz = 0, targetSpeedXZ, rotateTowardsCenter)`: the walk on the ceiling, its dust and its sound.
    fn ceiling_movement(&mut self, bank: &Bank<'_>, target_speed: S, rotate: bool, e: &mut Events) -> Option<()> {
        self.anim.advance(bank)?;
        approach_s32(&mut self.speed, target_speed, S::ratio(1, 2), S::int(2));
        if rotate {
            let yaw = yaw_of(ROOM_CENTER[0] - self.pos[0], ROOM_CENTER[1] - self.pos[2]).wrapping_add(i16::MIN);
            approach_angle(&mut self.rot_y, yaw, 3, 0x3E8);
        }
        let base = if self.anim.on_frame(9) { Some(self.right_hand) } else if self.anim.on_frame(1) { Some(self.left_hand) } else { None };
        if let Some(base) = base {
            for slot in e.hahen.iter_mut().take(5) {
                let p = [
                    rand_centered(&mut self.rand, 70) + base[0],
                    W::units(30) * rand01(&mut self.rand) + base[1],
                    rand_centered(&mut self.rand, 70) + base[2],
                ];
                // `(s16)(Rand_ZeroOne() * 5.0f) + 10` is the debris' size, drawn after the position.
                let _ = rand01(&mut self.rand);
                *slot = Some(p);
            }
            e.sound(sfx::HIGH);
        }
        Some(())
    }
    }
}

// The actions.
impl State {
    ovl! {
    /// `BossGoma_SetupEncounterState4`: the cutscene of Gohma on the ceiling, Link at the arena entrance.
    fn setup_encounter_state4(&mut self, bank: &Bank<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        self.state = 4;
        self.attention = true;
        e.cam_start = true;
        e.player_cs = 1;
        self.sub_cam = true;
        self.change(bank, bank::ANIM_EYE_ROLL, S::ONE, S::ZERO, false, 0)?;
        self.anim_frames = Self::last_frame(bank, bank::ANIM_EYE_ROLL)?;
        // The room centre, and Link at the entrance, facing the room.
        self.pos[0] = ROOM_CENTER[0];
        self.pos[2] = ROOM_CENTER[1];
        e.player_pos = Some([W::units(150), W::units(300)]);
        e.player_yaw = Some(-0x705C);
        let player = [W::units(150), ctx.player[1], W::units(300)];
        self.rot_y = yaw_of(player[0] - self.pos[0], player[2] - self.pos[2]).wrapping_add(i16::MIN);
        self.sub_eye = [W::units(90), ctx.main_eye[1] + W::units(20), W::units(170)];
        self.until_next = 50;
        self.sub_at = self.pos;
        e.boss_music = 1;
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_Encounter`: the door, the wait for Link to look up, and the meeting with the boss card.
    fn encounter(&mut self, bank: &Bank<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        approach_zero(&mut self.speed, S::ratio(1, 2), S::int(2));
        let player = ctx.player;
        match self.state {
            0 => {
                if (player[0] - W::units(150)).abs() < W::units(60) && (player[2] - W::units(350)).abs() < W::units(60) {
                    if ctx.began_battle {
                        self.setup_encounter_state4(bank, ctx, e)?;
                        e.spawn_door = true;
                    } else {
                        e.player_cs = 8;
                        self.state = 1;
                    }
                }
            }
            1 | 2 => {
                if self.state == 1 {
                    e.cam_start = true;
                    self.sub_cam = true;
                    self.state = 2;
                    self.pos = [W::units(-150), CEILING_Y, W::units(-350)];
                    self.sub_eye = [W::units(-350), W::units(-310), W::units(-350)];
                    e.player_pos = Some([W::units(150), W::units(300)]);
                    self.sub_at = [W::units(150), player[1] - W::units(200) + W::units(25), W::units(300)];
                    self.until_next = 50;
                    self.timer = 80;
                    self.frame_count = 0;
                    self.attention = false;
                }
                let player = [W::units(150), player[1], W::units(300)];
                e.player_yaw = Some(-0x705C);
                e.player_pos = Some([player[0], player[2]]);
                if self.until_next == 0 {
                    let f = self.sub_follow;
                    approach_w(&mut self.sub_eye[0], player[0] - W::units(20), S::ratio(5, 100), W::units(50) * f);
                    approach_w(&mut self.sub_eye[1], player[1] + W::units(25), S::ratio(1, 10), W::units(130) * f);
                    approach_w(&mut self.sub_eye[2], player[2] - W::units(65), S::ratio(5, 100), W::units(30) * f);
                    approach_s32(&mut self.sub_follow, S::ratio(3, 10), S::ONE, S::ratio(5, 1000));
                    if self.timer == 0 {
                        let f = self.sub_follow;
                        approach_w(&mut self.sub_at[1], player[1] + W::units(35), S::ratio(1, 10), W::units(30) * f);
                    }
                    self.sub_at[0] = player[0];
                    self.sub_at[2] = player[2];
                }
                e.cam = Some((self.sub_at, self.sub_eye));
                if self.frame_count == 176 {
                    e.spawn_door = true;
                    e.light_override = Some((3, 0));
                }
                if self.frame_count == 190 { e.player_cs = 2; }
                if self.frame_count >= 228 {
                    e.cam_stop = true;
                    self.sub_cam = false;
                    e.player_cs = 7;
                    self.state = 3;
                }
            }
            3 => {
                let p = ctx.projected;
                if p[0].abs() < 150 && p[1].abs() < 250 && p[2] < 800 && p[2] > 0 {
                    self.looked_at += 1;
                    approach_zero(&mut self.speed, S::ratio(1, 2), S::int(2));
                    approach_angle(&mut self.rot_y, ctx.player_yaw.wrapping_add(i16::MIN), 2, 0xBB8);
                    self.eye_lid_bottom = 0;
                    self.eye_lid_top = 0;
                    self.eye_iris = [0; 2];
                } else {
                    self.looked_at = 0;
                    self.ceiling_movement(bank, S::int(-5), true, e)?;
                }
                if self.looked_at > 15 { self.setup_encounter_state4(bank, ctx, e)?; }
            }
            4 => {
                if self.anim.on_frame(15) { e.sound(sfx::DEMO_EYE); }
                if self.until_next <= 40 {
                    approach_w(&mut self.sub_eye[0], self.pos[0] + W::units(22), S::ratio(1, 5), W::units(100));
                    approach_w(&mut self.sub_eye[1], self.pos[1] - W::units(25), S::ratio(1, 5), W::units(100));
                    approach_w(&mut self.sub_eye[2], self.pos[2] + W::units(45), S::ratio(1, 5), W::units(100));
                    approach_w(&mut self.sub_at[0], self.pos[0], S::ratio(1, 5), W::units(100));
                    approach_w(&mut self.sub_at[1], self.pos[1] + W::units(5), S::ratio(1, 5), W::units(100));
                    approach_w(&mut self.sub_at[2], self.pos[2], S::ratio(1, 5), W::units(100));
                    if self.until_next == 30 { e.light_override = Some((4, 0)); }
                    if self.until_next < 20 {
                        self.anim.advance(bank)?;
                        approach_s32(&mut self.iris_scale[0], S::ONE, S::ratio(8, 10), S::ratio(4, 10));
                        approach_s32(&mut self.iris_scale[1], S::ONE, S::ratio(8, 10), S::ratio(4, 10));
                        if self.anim.on_frame(36) {
                            self.iris_scale = [S::ratio(18, 10); 2];
                        }
                        if self.anim.on_frame(self.anim_frames.trunc()) {
                            self.state = 5;
                            self.anim.change(bank, bank::ANIM_WALK, S::int(2), S::ZERO, Self::last_frame(bank, bank::ANIM_WALK)?, true, -5)?;
                            self.until_next = 30;
                            self.sub_follow = S::ZERO;
                        }
                    }
                }
                e.cam = Some((self.sub_at, self.sub_eye));
            }
            5 => {
                let f = self.sub_follow;
                approach_w(&mut self.sub_eye[0], self.pos[0] + W::units(8 + 90), S::ratio(1, 10), W::units(30) * f);
                approach_w(&mut self.sub_eye[1], player[1], S::ratio(1, 10), W::units(30) * f);
                approach_w(&mut self.sub_eye[2], self.pos[2] + W::units(45 + 40), S::ratio(1, 10), W::units(30) * f);
                approach_s32(&mut self.sub_follow, S::ONE, S::ONE, S::ratio(5, 100));
                self.sub_at = self.pos;
                // `framesUntilNextAction < 0` is unreachable: the timer never goes below zero.
                self.ceiling_movement(bank, S::ratio(-15, 2), false, e)?;
                if self.until_next == 0 {
                    self.change(bank, bank::ANIM_HANG, S::ONE, S::ZERO, true, -5)?;
                    self.state = 9;
                    self.speed = S::ZERO;
                    self.vel_y = S::ZERO;
                    self.gravity = S::int(-2);
                    self.change(bank, bank::ANIM_INITIAL_LANDING, S::ONE, S::ZERO, false, -5)?;
                    e.player_pos = Some([W::ZERO, W::units(-30)]);
                }
                e.cam = Some((self.sub_at, self.sub_eye));
            }
            9 => {
                let f = self.sub_follow;
                approach_w(&mut self.sub_eye[0], self.pos[0] + W::units(8 + 90), S::ratio(1, 10), W::units(30) * f);
                approach_w(&mut self.sub_eye[1], player[1] + W::units(10), S::ratio(1, 10), W::units(30) * f);
                approach_w(&mut self.sub_eye[2], self.pos[2] + W::units(45 + 40), S::ratio(1, 10), W::units(30) * f);
                self.sub_at = self.pos;
                self.anim.advance(bank)?;
                approach_angle(&mut self.shape[0], 0, 2, 0xBB8);
                approach_angle(&mut self.rot_y, ctx.player_yaw, 2, 0x7D0);
                if self.ground {
                    self.state = 130;
                    self.vel_y = S::ZERO;
                    self.change(bank, bank::ANIM_INITIAL_LANDING, S::ONE, S::ZERO, false, -2)?;
                    self.anim_frames = Self::last_frame(bank, bank::ANIM_INITIAL_LANDING)?;
                    self.effects_and_sfx(0, 5, e); e.rumble = 200;
                    self.until_next = 15;
                }
                e.cam = Some((self.sub_at, self.sub_eye));
            }
            130 => {
                let f = self.sub_follow;
                approach_w(&mut self.sub_eye[0], self.pos[0] + W::units(8 + 90), S::ratio(1, 10), W::units(30) * f);
                approach_w(&mut self.sub_eye[1], player[1] + W::units(10), S::ratio(1, 10), W::units(30) * f);
                approach_w(&mut self.sub_eye[2], self.pos[2] + W::units(45 + 40), S::ratio(1, 10), W::units(30) * f);
                approach_angle(&mut self.shape[0], 0, 2, 0xBB8);
                approach_angle(&mut self.rot_y, ctx.player_yaw, 2, 0x7D0);
                self.anim.advance(bank)?;
                self.sub_at[0] = self.pos[0];
                self.sub_at[2] = self.pos[2];
                if self.until_next != 0 {
                    // sinf(framesUntilNextAction * pi / 2) * framesUntilNextAction * 0.7 above the position.
                    let s = nf::sin_s((self.until_next as i32 * 0x4000) as i16);
                    self.sub_at[1] = W::units(i32::from(self.until_next)) * (s * S::ratio(7, 10)) + self.pos[1];
                } else {
                    approach_w(&mut self.sub_at[1], self.focus[1], S::ratio(1, 10), W::units(10));
                }
                if self.anim.on_frame(40) {
                    e.sound(sfx::CRY1);
                    if !ctx.began_battle { e.title_card = true; }
                    e.boss_music = 2;
                    e.set_began_battle = true;
                }
                if self.anim.on_frame(self.anim_frames.trunc()) {
                    self.state = 140;
                    self.change(bank, bank::ANIM_STAND, S::ONE, S::ZERO, true, -10)?;
                    self.until_next = 20;
                }
                e.cam = Some((self.sub_at, self.sub_eye));
            }
            140 => {
                self.anim.advance(bank)?;
                approach_w(&mut self.sub_at[1], self.focus[1], S::ratio(1, 10), W::units(10));
                if self.until_next == 0 {
                    self.until_next = 30;
                    self.state = 150;
                }
                e.cam = Some((self.sub_at, self.sub_eye));
            }
            150 => {
                self.anim.advance(bank)?;
                smooth_w(&mut self.sub_eye[0], self.pos[0] + W::units(150), S::ratio(1, 5), W::units(100), W::centi(0, 10));
                smooth_w(&mut self.sub_eye[1], self.pos[1] + W::units(20), S::ratio(1, 5), W::units(100), W::centi(0, 10));
                smooth_w(&mut self.sub_eye[2], self.pos[2] + W::units(220), S::ratio(1, 5), W::units(100), W::centi(0, 10));
                if self.until_next == 0 {
                    e.cam_stop = true;
                    self.sub_cam = false;
                    self.setup_floor_main(bank)?;
                    self.disable_logic = false;
                    self.patience = 200;
                    e.player_cs = 7;
                } else {
                    e.cam = Some((self.sub_at, self.sub_eye));
                }
            }
            _ => {}
        }
        if self.sub_cam && e.cam.is_none() { e.cam = Some((self.sub_at, self.sub_eye)); }
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_FloorAttackPosture`: the stance before the lunge; Link backing off cancels it.
    fn floor_attack_posture(&mut self, bank: &Bank<'_>, ctx: &Context) -> Option<()> {
        self.anim.advance(bank)?;
        approach_zero(&mut self.speed, S::ratio(1, 2), S::int(2));
        // curFrame >= 19 + 1/3 and <= 30
        let frame = self.anim.frame;
        if frame >= S::ratio(58, 3) && frame <= S::int(30) {
            approach_angle(&mut self.rot_y, ctx.player_yaw, 3, 0xBB8);
        }
        if self.anim.on_frame(Self::last_frame(bank, bank::ANIM_PREPARE_ATTACK)?.trunc()) {
            if ctx.distance < W::units(250) { self.setup_floor_prepare_attack(bank)?; } else { self.setup_floor_main(bank)?; }
        }
        self.eye_state = EYE_FOLLOW_NO_BONUS;
        self.visual_state = VIS_RED;
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_FloorPrepareAttack`: lasts one tick.
    fn floor_prepare_attack(&mut self, bank: &Bank<'_>, e: &mut Events) -> Option<()> {
        self.anim.advance(bank)?;
        if self.until_next == 0 {
            self.setup_floor_attack(bank)?;
            e.sound(sfx::CRY1);
        }
        self.eye_state = EYE_FOLLOW_NO_BONUS;
        self.visual_state = VIS_RED;
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_FloorAttack`: the strike, the rest, the recovery.
    fn floor_attack(&mut self, bank: &Bank<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        self.anim.advance(bank)?;
        match self.state {
            0 => {
                // Any collider element that hit Link starts a ten tick wait.
                if ctx.at_hit_any { self.until_next = 10; }
                if self.anim.on_frame(10) {
                    self.effects_and_sfx(3, 5, e);
                    e.quake = Some(5);
                }
                if self.anim.on_frame(Self::last_frame(bank, bank::ANIM_ATTACK)?.trunc()) {
                    self.state = 1;
                    self.change(bank, bank::ANIM_REST_AFTER_ATTACK, S::ONE, S::ZERO, true, -1)?;
                    if self.until_next == 0 {
                        self.timer = rand_offset(&mut self.rand, 30, 30);
                    }
                }
            }
            1 => {
                if self.anim.on_frame(3) { e.sound(sfx::UNARI2); }
                if self.timer == 0 {
                    self.state = 2;
                    self.change(bank, bank::ANIM_RECOVER_AFTER_ATTACK, S::ONE, S::ZERO, false, -5)?;
                }
            }
            2 => {
                if self.anim.on_frame(Self::last_frame(bank, bank::ANIM_RECOVER_AFTER_ATTACK)?.trunc()) {
                    self.setup_floor_idle(bank)?;
                }
            }
            _ => {}
        }
        self.eye_state = EYE_FOLLOW_NO_BONUS;
        self.visual_state = VIS_RED;
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_FloorDamaged`: the hit animation, then stunned again.
    fn floor_damaged(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.anim.advance(bank)?;
        if self.anim.on_frame(Self::last_frame(bank, bank::ANIM_DAMAGE)?.trunc()) {
            self.setup_floor_stunned(bank)?;
            self.patience = 0;
        }
        self.eye_state = EYE_NO_FOLLOW;
        approach_s32(&mut self.iris_scale[0], S::ratio(4, 10), S::ratio(1, 2), S::ratio(2, 10));
        self.visual_state = VIS_HIT;
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_FloorLandStruckDown`: back on the floor after being struck down; then stunned for 150 ticks.
    fn floor_land_struck_down(&mut self, bank: &Bank<'_>, e: &mut Events) -> Option<()> {
        self.anim.advance(bank)?;
        if self.anim.on_frame(self.anim_frames.trunc()) {
            self.setup_floor_stunned(bank)?;
            self.sfx_faint = 92;
            self.patience = 0;
            self.until_next = 150;
        }
        e.dust[0] = Some((self.pos, 55, 4));
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_FloorLand`: back on the floor of its own accord; the patience is refilled.
    fn floor_land(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.anim.advance(bank)?;
        if self.anim.on_frame(self.anim_frames.trunc()) {
            self.setup_floor_idle(bank)?;
            self.patience = 200;
        }
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_FloorStunned`: the only action in which a blade hurts it.
    fn floor_stunned(&mut self, bank: &Bank<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        if self.sfx_faint <= 90 { e.sound(sfx::FAINT); }
        self.anim.advance(bank)?;
        if self.timer == 1 { e.dust[0] = Some((self.pos, 55, 4)); }
        approach_zero(&mut self.speed, S::ratio(1, 2), S::ONE);
        if self.until_next == 0 {
            self.setup_floor_main(bank)?;
            if self.patience == 0 && ctx.distance < W::units(130) { self.timer = 20; }
        }
        approach_angle(&mut self.shape[0], 0, 2, 0xBB8);
        self.eye_state = EYE_NO_FOLLOW;
        approach_s32(&mut self.iris_scale[0], S::ratio(4, 10), S::ratio(1, 2), S::ratio(2, 10));
        self.visual_state = VIS_STUNNED;
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_FallJump`: Gohma drops from the ceiling after its children died.
    fn fall_jump(&mut self, bank: &Bank<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        self.anim.advance(bank)?;
        approach_angle(&mut self.shape[0], 0, 2, 0xBB8);
        approach_angle(&mut self.rot_y, ctx.player_yaw, 2, 0x7D0);
        if self.ground {
            self.setup_floor_land(bank)?;
            self.vel_y = S::ZERO;
            self.effects_and_sfx(0, 8, e);
            e.quake = Some(5);
        }
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_FallStruckDown`: Gohma falls after Link hit it on the ceiling.
    fn fall_struck_down(&mut self, bank: &Bank<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        self.anim.advance(bank)?;
        approach_angle(&mut self.shape[0], 0, 2, 0xBB8);
        approach_angle(&mut self.rot_y, ctx.player_yaw, 3, 0x7D0);
        if self.ground {
            self.setup_floor_land_struck_down(bank)?;
            self.vel_y = S::ZERO;
            self.effects_and_sfx(0, 8, e);
            e.quake = Some(10);
            e.sound(sfx::DAM1);
        }
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_CeilingSpawnGohmas`: three children, one after the other; it cannot be interrupted.
    fn ceiling_spawn_gohmas(&mut self, bank: &Bank<'_>, e: &mut Events) -> Option<()> {
        self.anim.advance(bank)?;
        if self.frame_count % 16 == 0 { e.sound(sfx::UNARI); }
        approach_zero(&mut self.speed, S::ratio(1, 2), S::int(2));
        self.spawn_timer += 1;
        match self.spawn_timer {
            24 => self.tail_timers[3] = 10,
            32 => self.tail_timers[2] = 10,
            40 => self.tail_timers[1] = 10,
            48 => self.tail_timers[0] = 10,
            _ => {}
        }
        if self.tail_timers[0] == 2 {
            if let Some(i) = self.children.iter().position(|&c| c == 0) {
                e.spawn_child = Some(i as u8);
                self.children[i] = 1;
            }
            if self.children.iter().any(|&c| c == 0) { self.spawn_timer = 23; }
        }
        if self.spawn_timer >= 64 { self.setup_ceiling_idle(bank)?; }
        self.eye_state = EYE_NO_FOLLOW;
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_CeilingPrepareSpawnGohmas`: a red eye for 70 ticks, during which a hit brings Gohma down.
    fn ceiling_prepare_spawn(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.anim.advance(bank)?;
        if self.until_next == 0 { self.setup_ceiling_spawn_gohmas(bank)?; }
        self.eye_state = EYE_NO_FOLLOW;
        self.visual_state = VIS_RED;
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_FloorIdle`.
    fn floor_idle(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.anim.advance(bank)?;
        approach_zero(&mut self.speed, S::ratio(1, 2), S::int(2));
        approach_angle(&mut self.shape[0], 0, 2, 0xBB8);
        if self.until_next == 0 { self.setup_floor_main(bank)?; }
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_CeilingIdle`: lays the children, jumps down when they are dead, waits while one lives.
    fn ceiling_idle(&mut self, bank: &Bank<'_>) -> Option<()> {
        self.anim.advance(bank)?;
        approach_zero(&mut self.speed, S::ratio(1, 2), S::int(2));
        if self.until_next == 0 {
            if self.children.iter().all(|&c| c == 0) {
                self.setup_ceiling_prepare_spawn(bank)?;
            } else if self.children.iter().all(|&c| c < 0) {
                self.setup_fall_jump(bank)?;
            } else if self.children.iter().any(|&c| c == 0) {
                // Unreachable in the original: the spawn action lays all three.
                self.setup_ceiling_spawn_gohmas(bank)?;
            } else {
                self.setup_ceiling_move_to_center(bank)?;
            }
        }
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_FloorMain`: toward Link while it has patience, away from him after; a wall is climbed.
    fn floor_main(&mut self, bank: &Bank<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        self.anim.advance(bank)?;
        if self.anim.on_frame(1) { self.do_not_move = true; }
        else if self.anim.on_frame(30) { self.do_not_move = true; }
        else if self.anim.on_frame(15) { self.do_not_move = true; }
        else if self.anim.on_frame(16) { self.do_not_move = true; }
        if self.anim.on_frame(15) { self.effects_and_sfx(1, 3, e); }
        else if self.anim.on_frame(30) { self.effects_and_sfx(2, 3, e); }
        if self.frame_count % 64 == 0 { e.sound(sfx::CRY2); }
        if !self.do_not_move {
            let rot = ctx.player_yaw;
            if self.patience != 0 {
                self.patience -= 1;
                if ctx.distance < W::units(150) { self.setup_floor_attack_posture(bank)?; }
                approach_s32(&mut self.speed, S::ratio(10, 3), S::ratio(1, 2), S::int(2));
                approach_angle(&mut self.rot_y, rot, 5, 0x3E8);
            } else {
                let mut rot = rot;
                if self.timer != 0 {
                    // Away from Link, walking backwards.
                    approach_s32(&mut self.speed, S::int(-10), S::ratio(1, 2), S::int(2));
                    self.anim.speed = S::int(-3);
                    if self.timer == 1 { self.speed = S::ZERO; }
                } else {
                    approach_s32(&mut self.speed, S::ratio(20, 3), S::ratio(1, 2), S::int(2));
                    self.anim.speed = S::int(2);
                    rot = rot.wrapping_add(i16::MIN);
                }
                approach_angle(&mut self.rot_y, rot, 3, 0x9C4);
            }
        }
        if self.ground { self.vel_y = S::ZERO; }
        if ctx.wall.is_some() { self.setup_wall_climb(bank)?; }
        if self.until_next == 0 && self.patience != 0 { self.setup_floor_idle(bank)?; }
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_WallClimb`: up the wall to the ceiling.
    fn wall_climb(&mut self, bank: &Bank<'_>, e: &mut Events) -> Option<()> {
        self.anim.advance(bank)?;
        if self.frame_count % 8 == 0 { e.sound(sfx::CLIM); }
        approach_s32(&mut self.vel_y, S::int(5), S::ratio(1, 2), S::int(2));
        approach_angle(&mut self.shape[0], -0x4000, 2, 0x7D0);
        approach_angle(&mut self.rot_y, self.wall_yaw.wrapping_add(i16::MIN), 2, 0x5DC);
        if self.pos[1] > CEILING_Y {
            self.setup_ceiling_move_to_center(bank)?;
            self.children = [0; 3];
        }
        Some(())
    }
    }
    ovl! {
    /// `BossGoma_CeilingMoveToCenter`.
    fn ceiling_move_to_center(&mut self, bank: &Bank<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        self.ceiling_movement(bank, S::int(-5), true, e)?;
        if self.frame_count % 64 == 0 { e.sound(sfx::CRY2); }
        approach_angle(&mut self.shape[0], -0x8000, 3, 0x3E8);
        // Avoid walking into a wall.
        if let Some(wall) = ctx.wall {
            let mut angle = self.shape[1].wrapping_add(i16::MIN);
            if angle < wall {
                let diff = wall.wrapping_sub(angle);
                angle = angle.wrapping_add(diff / 2);
            } else {
                let diff = angle.wrapping_sub(wall);
                angle = wall.wrapping_add(diff / 2);
            }
            let step = W::units(5) + W::units(5) * rand01(&mut self.rand);
            self.pos[2] += step.mul_q15(cos(angle)) + rand_centered(&mut self.rand, 2);
            self.pos[0] += step.mul_q15(sin(angle)) + rand_centered(&mut self.rand, 2);
        }
        if self.until_next == 0 && (W::units(-150) - self.pos[0]).abs() < W::units(100) && (W::units(-350) - self.pos[2]).abs() < W::units(100) {
            self.setup_ceiling_idle(bank)?;
        }
        Some(())
    }
    }
}

/// `sDeadLimbLifetime`, indexed by limb (the root limb is 1): the ticks a piece of the dying body lives beyond 100.
const DEAD_LIFETIME: [u8; 90] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 30, 40, 0, 0, 0, 0, 0, 0, 0, 0, 10, 15, 21, 0, 0, 25, 0, 0, 31, 35, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 43, 48, 53, 0, 0, 0, 0, 42, 45, 53, 0, 0, 0, 0, 0, 0, 11, 15, 21, 0, 0, 25, 0,
    0, 30, 35, 0, 0, 0, 0, 0, 0, 0,
];

/// A batch of the decay: `decaying` before it, the table (first pass or second) and how many entries it clears.
#[derive(Clone, Copy, Default)]
pub struct Clear {
    pub pass: u8,
    pub first: i16,
    pub count: u8,
}

impl State {
    /// `DEAD_LIFETIME` of a skeleton limb (0-based), the pieces it leaves.
    pub fn lifetime(limb: usize) -> u8 {
        DEAD_LIFETIME[limb + 1]
    }
    ovl! {
    /// The pixels cleared this tick: four entries of a pass's table, advancing `decaying` (the original stops at 256).
    fn decay(&mut self, pass: u8, e: &mut Events) {
        let first = self.decaying;
        let mut count = 0u8;
        for _ in 0..4 {
            if self.decaying < 0x100 { self.decaying += 1; count += 1; }
        }
        if count != 0 && e.clears_len < e.clears.len() as u8 {
            e.clears[e.clears_len as usize] = Clear { pass, first, count };
            e.clears_len += 1;
        }
    }
    }
    ovl! {
    /// `BossGoma_Defeated`: the death animation, the pieces, the camera round the body, the heart, the warp, the end.
    fn defeated(&mut self, bank: &Bank<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        self.anim.advance(bank)?;
        approach_angle(&mut self.shape[0], 0, 2, 0xBB8);
        if self.anim.on_frame(107) {
            self.effects_and_sfx(0, 8, e); e.rumble = 150;
        }
        self.visual_state = VIS_DEFEATED;
        self.eye_state = EYE_NO_FOLLOW;
        if self.until_next == 1001 {
            for i in 0..90 {
                if DEAD_LIFETIME[i] != 0 && i >= 1 && i <= bank::LIMBS { self.dead_limbs[i - 1] = 1; }
            }
        }
        if self.until_next < 1200 && self.until_next > 1100 && self.until_next % 8 == 0 { e.burst = true; }
        if self.until_next < 1080 && self.state < 3 {
            if self.until_next < 1070 { e.sound(sfx::LAST); }
            for i in 0..4 {
                // The original indexes `defeatedLimbPositions` from 0 while the limbs are 1-based, and the slot 0 is never written.
                let j = (rand01(&mut self.rand).0 * (bank::LIMBS as i32) >> 12) as usize;
                let p = self.limb_pos[j.min(bank::LIMBS - 1)];
                if p[1] < 10000 {
                    e.flames[i] = Some([
                        W::units(i32::from(p[0])) + rand_centered(&mut self.rand, 20),
                        W::units(i32::from(p[1])) + rand_centered(&mut self.rand, 10),
                        W::units(i32::from(p[2])) + rand_centered(&mut self.rand, 20),
                    ]);
                }
            }
            for i in 0..15 {
                let j = (rand01(&mut self.rand).0 * (bank::LIMBS as i32) >> 12) as usize;
                let p = self.limb_pos[j.min(bank::LIMBS - 1)];
                if p[1] < 10000 {
                    e.hahen[i] = Some([
                        W::units(i32::from(p[0])) + rand_centered(&mut self.rand, 20),
                        W::units(i32::from(p[1])) + rand_centered(&mut self.rand, 10),
                        W::units(i32::from(p[2])) + rand_centered(&mut self.rand, 20),
                    ]);
                    let _ = rand01(&mut self.rand);
                }
            }
        }
        match self.state {
            0 => {
                self.state = 1;
                e.cam_start = true;
                e.player_cs = 1;
                self.sub_cam = true;
                self.sub_eye = ctx.main_eye;
                self.sub_at = ctx.main_at;
                let dx = self.sub_eye[0] - self.pos[0];
                let dz = self.sub_eye[2] - self.pos[2];
                self.defeated_dist = (dx * dx + dz * dz).sqrt();
                // Math_FAtan2F(dx, dz): the angle of the horizontal offset, kept as a Q12 binang.
                self.defeated_angle = i32::from(yaw_of(dx, dz)) << 12;
                self.timer = 270;
            }
            1 => {
                let dx = W::units(100).mul_q15(sin(self.shape[1]));
                let dz = W::units(100).mul_q15(cos(self.shape[1]));
                let mut px = ctx.player[0];
                let mut pz = ctx.player[2];
                approach_w(&mut px, self.pos[0] + dx, S::ratio(1, 2), W::units(5));
                approach_w(&mut pz, self.pos[2] + dz, S::ratio(1, 2), W::units(5));
                e.player_pos = Some([px, pz]);
                if self.until_next < 1080 {
                    self.no_backface_culling = true;
                    self.decay(0, e);
                }
                if self.until_next < 1070 && self.frame_count % 4 == 0 && rand01(&mut self.rand) < S::ratio(1, 2) { self.blink = 3; }
                // The camera circles at 0.022 rad a tick: 229.47 binang.
                self.defeated_angle = self.defeated_angle.wrapping_add(939_900);
                approach_w(&mut self.defeated_dist, W::units(150), S::ratio(1, 10), W::units(5));
                let angle = (self.defeated_angle >> 12) as i16;
                let dx = self.defeated_dist.mul_q15(sin(angle));
                let dz = self.defeated_dist.mul_q15(cos(angle));
                smooth_w(&mut self.sub_eye[0], self.pos[0] + dx, S::ratio(1, 5), W::units(50), W::centi(0, 10));
                smooth_w(&mut self.sub_eye[1], self.pos[1] + W::units(20), S::ratio(1, 5), W::units(50), W::centi(0, 10));
                smooth_w(&mut self.sub_eye[2], self.pos[2] + dz, S::ratio(1, 5), W::units(50), W::centi(0, 10));
                smooth_w(&mut self.sub_at[0], self.first_tail[0], S::ratio(1, 5), W::units(50), W::centi(0, 10));
                smooth_w(&mut self.sub_at[1], self.focus[1], S::ratio(1, 2), W::units(100), W::centi(0, 10));
                smooth_w(&mut self.sub_at[2], self.first_tail[2], S::ratio(1, 5), W::units(50), W::centi(0, 10));
                if self.timer == 80 { e.boss_music = 3; }
                if self.timer == 0 {
                    self.state = 2;
                    self.timer = 70;
                    self.decaying = 0;
                    self.sub_follow = S::ZERO;
                    e.spawn_heart = true;
                }
            }
            2 => {
                let f = self.sub_follow;
                smooth_w(&mut self.sub_eye[0], ctx.main_eye[0], S::ratio(1, 5), W::units(50) * f, W::centi(0, 10));
                smooth_w(&mut self.sub_eye[1], ctx.main_eye[1], S::ratio(1, 5), W::units(50) * f, W::centi(0, 10));
                smooth_w(&mut self.sub_eye[2], ctx.main_eye[2], S::ratio(1, 5), W::units(50) * f, W::centi(0, 10));
                smooth_w(&mut self.sub_at[0], ctx.main_at[0], S::ratio(1, 5), W::units(50) * f, W::centi(0, 10));
                smooth_w(&mut self.sub_at[1], ctx.main_at[1], S::ratio(1, 5), W::units(50) * f, W::centi(0, 10));
                smooth_w(&mut self.sub_at[2], ctx.main_at[2], S::ratio(1, 5), W::units(50) * f, W::centi(0, 10));
                smooth_s32(&mut self.sub_follow, S::ONE, S::ONE, S::ratio(2, 100), S::ZERO);
                if self.timer == 0 {
                    let mut child = ROOM_CENTER;
                    self.timer = 30;
                    self.state = 3;
                    for _ in 0..10000 {
                        let near_player = (child[0] - ctx.player[0]).abs() < W::units(100) && (child[1] - ctx.player[2]).abs() < W::units(100);
                        let near_self = (child[0] - self.pos[0]).abs() < W::units(150) && (child[1] - self.pos[2]).abs() < W::units(150);
                        if near_player || near_self {
                            child[0] = rand_centered(&mut self.rand, 400) + W::units(-150);
                            child[1] = rand_centered(&mut self.rand, 400) + W::units(-350);
                        } else {
                            break;
                        }
                    }
                    e.spawn_warp = Some(child);
                    e.set_clear = true;
                }
                self.decay(1, e);
            }
            3 => {
                self.decay(1, e);
                if self.timer == 0 {
                    // `Math_SmoothStepToF(&scale.y, 0, 1.0, 0.00075, 0.0)`: the scale in millionths falls by 750 a tick.
                    self.scale = (self.scale - 750).max(0);
                    if self.scale <= 1000 {
                        e.cam_stop = true;
                        self.sub_cam = false;
                        e.player_cs = 7;
                        self.killed = true;
                        e.dead = true;
                    }
                }
            }
            _ => {}
        }
        if self.sub_cam { e.cam = Some((self.sub_at, self.sub_eye)); }
        // The flash of the dying body: the environment adjusts up while it blinks, down otherwise, inside fixed limits.
        let (up, down) = if self.blink != 0 { self.blink -= 1; (true, false) } else { (false, true) };
        let _ = down;
        let step_a = if up { [40, 40, 80] } else { [-20, -20, -40] };
        let step_f = if up { [10, 10, 20] } else { [-5, -5, -10] };
        for k in 0..3 {
            self.adj_ambient[k] = (self.adj_ambient[k] + step_a[k]).clamp(0, 200);
            self.adj_fog[k] = (self.adj_fog[k] + step_f[k]).clamp(0, [70, 70, 140][k]);
        }
        Some(())
    }
    }
}

impl State {
    ovl! {
    /// `BossGoma_Update`. `None` only when the animation data does not fit.
    pub fn update(&mut self, bank: &Bank<'_>, ctx: &Context, col: Option<&crate::collision::Col<'_>>) -> Option<Events> {
        let mut e = Events::default();
        if self.killed { return Some(e); }
        let mut ctx = *ctx;
        // The actions see the wall the last background check touched.
        ctx.wall = self.wall;
        self.visual_state = VIS_DEFAULT;
        self.frame_count = self.frame_count.wrapping_add(1);
        if self.until_next != 0 { self.until_next -= 1; }
        if self.timer != 0 { self.timer -= 1; }
        if self.sfx_faint != 0 { self.sfx_faint -= 1; }
        self.eye_state = EYE_FOLLOW_BONUS;
        match self.action {
            Action::Encounter => self.encounter(bank, &ctx, &mut e)?,
            Action::Defeated => self.defeated(bank, &ctx, &mut e)?,
            Action::FloorAttackPosture => self.floor_attack_posture(bank, &ctx)?,
            Action::FloorPrepareAttack => self.floor_prepare_attack(bank, &mut e)?,
            Action::FloorAttack => self.floor_attack(bank, &ctx, &mut e)?,
            Action::FloorDamaged => self.floor_damaged(bank)?,
            Action::FloorLandStruckDown => self.floor_land_struck_down(bank, &mut e)?,
            Action::FloorLand => self.floor_land(bank)?,
            Action::FloorStunned => self.floor_stunned(bank, &ctx, &mut e)?,
            Action::FallJump => self.fall_jump(bank, &ctx, &mut e)?,
            Action::FallStruckDown => self.fall_struck_down(bank, &ctx, &mut e)?,
            Action::CeilingSpawnGohmas => self.ceiling_spawn_gohmas(bank, &mut e)?,
            Action::CeilingPrepareSpawnGohmas => self.ceiling_prepare_spawn(bank)?,
            Action::FloorIdle => self.floor_idle(bank)?,
            Action::CeilingIdle => self.ceiling_idle(bank)?,
            Action::FloorMain => self.floor_main(bank, &ctx, &mut e)?,
            Action::WallClimb => self.wall_climb(bank, &mut e)?,
            Action::CeilingMoveToCenter => self.ceiling_move_to_center(bank, &ctx, &mut e)?,
        }
        self.shape[1] = self.rot_y;
        let prev = self.pos;
        if !self.do_not_move { self.move_xz_gravity(); } else { self.do_not_move = false; }
        // The wall the next action sees is the one this check found.
        ctx.wall = self.background(col, prev);
        self.wall = ctx.wall;
        if let Some(yaw) = self.wall { self.wall_yaw = yaw; }
        self.update_eye(&ctx);
        self.update_main_env();
        self.update_eye_env();
        self.update_tail_scale();
        if self.disable_logic { return Some(e); }
        self.update_hit(bank, &ctx, &mut e)?;
        // AC and OC are always registered; AT unless it is stunned, damaged or walking backwards.
        self.ac = true;
        self.at = !matches!(self.action, Action::FloorStunned | Action::FloorDamaged) && (self.action != Action::FloorMain || self.timer == 0);
        Some(e)
    }
    }
}

/// `Rumble_Request` and `Rumble_Override` (z_rumble.c): the source strength less 255 for each 1000 units of `dist` (whole units), nothing
/// from 1000 units on or when none is left. Gohma's own overrides pass distance 0 (`Events::rumble`: 200 as she lands in the
/// encounter, 150 on frame 107 of her death, each for 20 frames, then less by 20 a frame); Actor_RequestQuakeAndRumble passes her
/// distance to Link with (255, 20, 150) for a quake of 5 or more and (180, 20, 100) below.
#[inline(always)]
pub fn rumble_at(dist: i32, source: u8) -> Option<u8> {
    let left = i32::from(source) - dist.max(0) * 255 / 1000;
    (dist < 1000 && left > 0).then_some(left as u8)
}
