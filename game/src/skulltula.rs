//! Original En_St (0x0037), the Skulltula of the Deku Tree, in fixed point.
//!
//! The action functions are `z_en_st.c` (StartOnCeilingOrGround, WaitOnCeiling, MoveToGround, LandOnGround, WaitOnGround,
//! ReturnToCeiling, BounceAround, FinishBouncing, Die) with `EnSt_CheckColliders`, `EnSt_UpdateYaw`, `EnSt_Sway` and
//! `EnSt_UpdateCylinders`. Lengths are Q8 ([`W`]), scalars Q12 ([`S`]), angles s16 binang, the actor scale is held in
//! millionths (0.04 is 40000). The owner (`skulltula_world.rs`) supplies the per-tick [`Context`] and the collision
//! results (`pending`, `oc_hit`) and receives [`Events`].
//!
//! Not ported: the arrow death (Link has no arrows); the sword is the only weapon (damage flag 0x100).
#![allow(dead_code)]
use crate::{actors::Entry, collision::Col, dyna_owners::ActorOwner, nf::{self, S, W}, skel_anim::product_not_negative};

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_skulltula.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

pub const ACTOR_ID: u16 = 0x0037;
pub const MAX_PLACED: usize = 3;
/// The three clips: `object_st_Anim_000304`, `object_st_Anim_005B98`, `object_st_Anim_0055A8`.
const SWING: u8 = 0;
const LAND_CLIP: u8 = 2;

// SkelAnime of the 90 value joint table (root translation and twenty-nine limbs), linked into this owner.
crate::skel_anim!(".overlay.oot_skulltula.text", 90);

impl Clips for crate::skeleton::Skm<'_> {
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_skulltula.text")] // only the Skulltula image calls it
    fn frames(&self, clip: u8) -> Option<i32> {
        if self.num_limbs != 29 { return None; }
        Some(i32::from(self.anims().get(usize::from(clip))?.frame_count))
    }
    fn joints(&self, clip: u8, frame: usize) -> Option<[i16; 90]> {
        self.frame(usize::from(clip), frame)?.try_into().ok()
    }
}

pub const SFX_DOWN: u16 = 0x3868;
pub const SFX_UP: u16 = 0x3869;
pub const SFX_LAUGH: u16 = 0x386A;
pub const SFX_DAMAGE: u16 = 0x386B;
pub const SFX_GROUND: u16 = 0x387B;
pub const SFX_ROLL: u16 = 0x3884;
pub const SFX_DEAD: u16 = 0x3885;
/// `NA_SE_EN_GOMA_JR_FREEZE` (enemybank_table.h 0x389E, the Deku Baba's too): a nut froze it.
pub const SFX_FREEZE: u16 = 0x389E;
pub const SFX_WAVE: u16 = 0x39E0;
pub const SFX_DOWN_SET: u16 = 0x39E1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Action { Start, WaitCeiling, MoveToGround, Land, WaitGround, ReturnCeiling, Bounce, FinishBounce, Die }

/// The AC hit the sword registered on the cylinders: the shield-side cylinder (metal, no damage) or the back one.
#[derive(Clone, Copy, PartialEq, Eq)]
/// `Stun`: the body cylinder took a Deku Nut (`DamageTable_Get(2)` reaction 1).
pub enum Strike { None, Front, Back, Stun }

/// Everything the actor system computes before the actor's callback.
#[derive(Clone, Copy, Default)]
pub struct Context {
    /// `xzDistToPlayer` and Link's position.
    pub distance: W,
    pub player: [W; 3],
    /// `yawTowardsPlayer`.
    pub player_yaw: i16,
    /// `play->state.frames`.
    pub frames: u32,
}

/// What the tick asks the owner to do. Sound ids are the original `NA_SE_*` values.
#[derive(Clone, Copy, Default)]
pub struct Events {
    pub sounds: [u16; 4],
    pub sound_count: u8,
    pub finishing_blow: bool,
    /// `play->damagePlayer(play, -8)`: Link was touched.
    pub hit_player: bool,
    /// `Item_DropCollectibleRandom(TABLE_14)` at the position, and the kill.
    pub drop: bool,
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
pub struct State {
    pub owner: ActorOwner,
    pub action: Action,
    pub big: bool,
    /// Actor scale in millionths, the collider scale (1.0 or 1.4) and `32 * scale`.
    pub scale: i32,
    cs: S,
    floor_offset: W,
    pub home: [W; 3],
    pub pos: [W; 3],
    prev: [W; 3],
    ceiling: [W; 3],
    /// `world.rot` and `shape.rot`, and `shape.yOffset`.
    pub rot: [i16; 3],
    pub shape: [i16; 3],
    pub y_offset: W,
    initial_yaw: i16,
    pub vel: [S; 3],
    speed: S,
    gravity: S,
    floor: W,
    ground: bool,
    pub health: u8,
    pub attention: bool,
    sfx: i16,
    anim_frames: i16,
    sway: i16,
    set_target: i16,
    rot_away: i16,
    rot_towards: i16,
    take_spin: i16,
    pub stun: i16,
    invuln: i16,
    gave_spin: i16,
    finish_death: i16,
    death: i16,
    abs_prev_sway: i16,
    play_sway: bool,
    bounces: i16,
    death_yaw: i16,
    sway_angle: i16,
    pub anim: Anim,
    pub color_timer: u8,
    /// EnSt_SetTeethColor changes only red. Green and blue stay zero.
    pub teeth_red: u8,
    pub focus: [W; 3],
    /// The colliders registered this tick: the body and sword cylinder (and which side it is), and the three OC ones.
    pub ac: bool,
    pub front: bool,
    pub oc: bool,
    /// What the collision pass found, consumed by the next update.
    pub pending: Strike,
    /// What the pending back strike takes off (`DamageTable_Get(2)` for its flags: the Kokiri slash 1, the stick and the jump slash 2).
    pub pending_damage: u8,
    pub oc_hit: bool,
    pub killed: bool,
}

crate::decomp_trig!(, ".overlay.oot_skulltula.text");
crate::decomp_smooth!(, ".overlay.oot_skulltula.text");
ovl! {
/// `Math_SmoothStepToF` with a zero minimum step: `value += clamp((target - value) * fraction, +-step)`.
fn smooth_f(value: &mut S, target: S, fraction: S, step: S) {
    let mut amount = (target - *value) * fraction;
    if amount > step { amount = step; }
    if amount < -step { amount = -step; }
    *value += amount;
}
}
crate::decomp_yaw!(, ".overlay.oot_skulltula.text");

/// `(clip, speed, looping, morph frames)` of `sAnimationInfo` entries 0, 1, 2, 3, 4 and 5 (6 and 7 are unused).
const ANIMS: [(u8, i32, bool, i32); 6] =
    [(0, 1, true, 0), (1, 1, false, -8), (0, 4, false, -8), (0, 1, true, -8), (2, 1, false, -8), (0, 8, true, -8)];

/// EnSt_SetTeethColor(…, 8) divides by truncated 0.6 * 8. Both the
/// minimum and maximum step are 63 so a five-tick ramp reaches 255.
#[inline(always)]
fn approach_teeth(red: u8, action: Action, frame: u32) -> u8 {
    if action == Action::WaitGround && frame & 0x10 != 0 {
        red.saturating_add(63)
    } else {
        red.saturating_sub(63)
    }
}

impl State {
    ovl! {
    /// `EnSt_Init` (params 1 is the big one, scale 1.4) and its `SetupAction(StartOnCeilingOrGround)`; `ceiling` is
    /// `EnSt_CheckCeilingPos`.
    pub fn new(owner: ActorOwner, entry: Entry, ceiling: [W; 3]) -> Option<Self> {
        if owner.profile != ACTOR_ID || owner.generation == 0 || entry.id != ACTOR_ID || entry.params > 2 { return None; }
        let big = entry.params == 1;
        let home = entry.pos().map(W::units);
        let rot = [entry.rot_x, entry.rot_y, entry.rot_z];
        Some(Self {
            owner, action: Action::Start, big,
            scale: if big { 56000 } else { 40000 },
            cs: if big { S(5734) } else { S::ONE },
            floor_offset: if big { W(11469) } else { W::units(32) },
            home, pos: home, prev: home, ceiling, rot, shape: rot, y_offset: W::ZERO, initial_yaw: entry.rot_y,
            vel: [S::ZERO; 3], speed: S::ZERO, gravity: S::ZERO, floor: W::ZERO, ground: false, health: 2, attention: true,
            sfx: 0, anim_frames: 0, sway: 0, set_target: 0, rot_away: 0, rot_towards: 0, take_spin: 0, stun: 0, invuln: 0,
            gave_spin: 0, finish_death: 0, death: 0, abs_prev_sway: 0, play_sway: false, bounces: 0, death_yaw: 0,
            sway_angle: 0, anim: Anim::empty(), color_timer: 0, teeth_red: 0, focus: home,
            ac: false, front: false, oc: false, pending: Strike::None, pending_damage: 1, oc_hit: false, killed: false,
        })
    }
    }
    ovl! {
    /// The animation of the placed actor (`ENST_ANIM_0`).
    pub fn start<C: Clips>(&mut self, c: &C) -> Option<()> { self.change(c, 0) }
    }
    ovl! {
    /// `Animation_ChangeByInfo` entry `n`.
    fn change<C: Clips>(&mut self, c: &C, n: usize) -> Option<()> {
        let (clip, speed, looping, morph) = ANIMS[n];
        let last = c.frames(clip)? - 1;
        self.anim.change(c, clip, S::int(speed), S::ZERO, S::int(if looping { 0 } else { last }), looping, morph)
    }
    }
    ovl! {
    /// `skelAnime.animLength` of a clip, the frame count.
    fn length<C: Clips>(c: &C, clip: u8) -> Option<i16> { Some(c.frames(clip)? as i16) }
    }
    ovl! {
    /// `Actor_UpdatePos`: position by velocity at the 20 Hz update rate (1.5).
    fn advance_position(&mut self) {
        for axis in 0..3 { self.pos[axis] += (self.vel[axis] * S::ratio(3, 2)).to_w(); }
    }
    }
    ovl! {
    /// `Actor_UpdateVelocityXZGravity`.
    fn update_velocity(&mut self) {
        self.vel[0] = S(self.speed.0 * sin(self.rot[1]) >> 15);
        self.vel[2] = S(self.speed.0 * cos(self.rot[1]) >> 15);
        self.vel[1] += self.gravity;
        if self.vel[1] < S::int(-20) { self.vel[1] = S::int(-20); }
    }
    }
    ovl! {
    /// `Actor_UpdateBgCheckInfo` with the floor flag: the floor under the previous position, the snap onto it and the
    /// ground flag (`func_8002E2AC`).
    fn background(&mut self, col: Option<&Col<'_>>) {
        let probe = (self.prev[1] + W::units(50)).trunc();
        let hit = col.and_then(|col| col.entity_floor(self.pos[0].trunc(), probe, self.pos[2].trunc()));
        let Some((floor, _)) = hit else {
            self.floor = W::units(-32000);
            self.ground = false;
            return;
        };
        self.floor = W::units(floor);
        let diff = self.floor - self.pos[1];
        if diff >= W::ZERO {
            self.pos[1] = self.floor;
            if self.vel[1] <= S::ZERO {
                if self.ground { self.vel[1] = S::ZERO; }
                self.ground = true;
            }
        } else if self.ground && diff < W::units(-11) {
            self.ground = false;
        }
    }
    }
    ovl! {
    /// `EnSt_IsCloseToPlayer`.
    fn near(&self, ctx: &Context) -> bool {
        if self.take_spin != 0 || ctx.distance > W::units(160) { return false; }
        let above = self.pos[1] - ctx.player[1];
        above >= W::ZERO && above <= W::units(400) && ctx.player[1] >= self.floor
    }
    }
    ovl! {
    /// `EnSt_Bob`.
    fn bob(&mut self, ctx: &Context) {
        let target = if ctx.frames & 8 != 0 { S::ratio(-1, 2) } else { S::ratio(1, 2) };
        smooth_f(&mut self.vel[1], target, S::ratio(2, 5), S::int(1000));
    }
    }
    ovl! {
    /// `EnSt_SetReturnToCeilingAnimation`.
    fn setup_return<C: Clips>(&mut self, c: &C, e: &mut Events) -> Option<()> {
        e.sound(SFX_UP);
        self.change(c, 2)
    }
    }
    /// The updates since it landed while `EnSt_SpawnBlastEffect`'s shockwave is up (`Land` counts its sound timer up from 0).
    #[inline(always)]
    pub fn blast(&self) -> Option<i32> {
        (self.action == Action::Land && self.sfx <= 8).then(|| i32::from(self.sfx))
    }
    /// The pieces of the trail behind its spin after it struck Link (`EnSt_AddBlurVertex`, one a drawn update from the first of the 30).
    #[inline(always)]
    pub fn trail(&self) -> i32 {
        if self.gave_spin >= 2 && self.sway == 0 { i32::from(30 - self.gave_spin).clamp(0, 5) } else { 0 }
    }
    ovl! {
    /// `EnSt_SetLandAnimation`.
    fn setup_land<C: Clips>(&mut self, c: &C) -> Option<()> {
        self.pos[1] = self.floor + self.floor_offset;
        self.change(c, 4)?;
        self.sfx = 0;
        self.anim_frames = Self::length(c, LAND_CLIP)?;
        Some(())
    }
    }
    ovl! {
    /// `EnSt_SetDropAnimAndVel`.
    fn setup_drop<C: Clips>(&mut self, c: &C) -> Option<()> {
        if self.take_spin == 0 {
            self.change(c, 4)?;
            self.anim_frames = Self::length(c, LAND_CLIP)?;
        }
        self.sfx = 0;
        self.vel[1] = S::int(-10);
        Some(())
    }
    }
    ovl! {
    /// `EnSt_IsCloseToGround` and `EnSt_IsCloseToInitialPos`: the position two ticks ahead.
    fn ahead(&self) -> W { self.pos[1] + (self.vel[1] * S::int(2)).to_w() }
    }
    ovl! {
    /// The animation timers shared by the waiting and landing actions (the order differs between them).
    fn count_down<C: Clips>(&mut self, c: &C, spin_first: bool) -> Option<()> {
        for pass in 0..2 {
            if (pass == 0) == spin_first {
                if self.take_spin != 0 {
                    self.take_spin -= 1;
                    if self.take_spin == 0 { self.change(c, 3)?; }
                }
            } else if self.anim_frames != 0 {
                self.anim_frames -= 1;
                if self.anim_frames == 0 { self.change(c, 3)?; }
            }
        }
        Some(())
    }
    }
    ovl! {
    /// `EnSt_CheckColliders`: what the registered colliders found last tick. True when the Skulltula was killed.
    fn check<C: Clips>(&mut self, c: &C, e: &mut Events) -> Option<bool> {
        match core::mem::replace(&mut self.pending, Strike::None) {
            Strike::Front => {
                // The shield side: no damage, the Skulltula sways.
                self.invuln = 8;
                self.play_sway = false;
                self.sway = 60;
                return Some(false);
            }
            Strike::Back => {
                self.invuln = 8;
                self.sway = 0;
                self.stun = 0;
                self.gave_spin = 1;
                self.change(c, 3)?;
                self.take_spin = Self::length(c, SWING)?;
                self.color_timer = self.take_spin as u8;
                // Table 2: the Kokiri sword takes one point, the Deku Stick and the Kokiri jump slash two, the Master jump flag eight.
                self.health = self.health.saturating_sub(self.pending_damage);
                if self.health != 0 {
                    e.sound(SFX_DAMAGE);
                    return Some(false);
                }
                e.finishing_blow = true;
                self.attention = false;
                self.bounces = 3;
                self.death = 20;
                self.gravity = S::int(-1);
                e.sound(SFX_DEAD);
                self.action = Action::Bounce;
                return Some(true);
            }
            Strike::Stun => {
                // `EnSt_CheckHitBackside`, damage reaction 1: frozen for 120 updates under a blue filter, no damage.
                self.invuln = 8;
                if self.stun == 0 {
                    e.sound(SFX_FREEZE);
                    self.stun = 120;
                    self.color_timer = 120;
                }
                return Some(false);
            }
            Strike::None => {}
        }
        if self.stun == 0 && self.take_spin == 0 && core::mem::take(&mut self.oc_hit) {
            // `EnSt_CheckHitPlayer`.
            if self.sway == 0 { e.sound(SFX_ROLL); }
            self.gave_spin = 30;
            e.hit_player = true;
        }
        Some(false)
    }
    }
    ovl! {
    /// `EnSt_UpdateYaw`: the shake before a turn and the turn away from and back to Link.
    fn update_yaw(&mut self, ctx: &Context, e: &mut Events) {
        if self.stun != 0 {
            if self.stun < 30 { self.shake(self.stun); }
            return;
        }
        if self.sway != 0 || self.death != 0 || self.finish_death != 0 { return; }
        if self.take_spin != 0 || self.gave_spin != 0 {
            self.shape[1] = self.shape[1].wrapping_add(0x2000);
            return;
        }
        let waiting = self.action == Action::WaitGround;
        if !waiting {
            self.rot_away = 30;
            self.rot_towards = 0;
        }
        let mut flip = 0u16;
        if self.rot_away != 0 {
            self.rot_away -= 1;
            if self.rot_away == 0 {
                e.sound(SFX_ROLL);
                self.rot_towards = 30;
            }
        } else if self.rot_towards != 0 {
            self.rot_towards -= 1;
            if self.rot_towards == 0 {
                e.sound(SFX_ROLL);
                self.rot_away = 30;
            }
            flip = 0x8000;
        }
        let mut rot = self.shape;
        let target = (if waiting { ctx.player_yaw } else { self.initial_yaw }) ^ flip as i16;
        if i32::from(rot[1].wrapping_sub(target)).abs() <= 0x4000 {
            smooth(&mut rot[1], target, 4, 0x2000, 1);
        } else {
            rot[1] = rot[1].wrapping_add(0x2000);
        }
        self.shape = rot;
        self.rot = rot;
        // The shaking animation.
        if flip == 0 && self.rot_away < 10 {
            self.shake(self.rot_away);
        } else if flip != 0 && self.rot_towards < 10 {
            self.shake(self.rot_towards);
        }
    }
    }
    ovl! {
    fn shake(&mut self, timer: i16) {
        self.shape[1] = self.shape[1].wrapping_add(if timer % 2 != 0 { 0x800 } else { -0x800 });
    }
    }
    ovl! {
    /// `EnSt_Sway`: the pendulum after a hit on the shield side, around the point on the ceiling.
    fn sway_tick(&mut self, e: &mut Events) {
        self.sway_angle = self.sway_angle.wrapping_add(0xA28);
        self.sway -= 1;
        if self.sway == 0 { self.sway_angle = 0; }
        // sin(angle) * (timer * 7/15 * 65536/360), an s16.
        let rot = crate::wdiv::mul_div(sin(self.sway_angle), i32::from(self.sway) * 5437, 1 << 21) as i16;
        let magnitude = rot.wrapping_abs();
        if self.abs_prev_sway >= magnitude && !self.play_sway {
            e.sound(SFX_WAVE);
            self.play_sway = true;
        }
        if self.abs_prev_sway < magnitude { self.play_sway = false; }
        self.abs_prev_sway = magnitude;
        self.shape[2] = rot.wrapping_mul(2).wrapping_neg();
        // The offset (sin * -200, cos * -200) turned about Y by the world yaw.
        let along = W::units(-200).mul_q15(sin(rot));
        self.pos[0] = self.ceiling[0] + along.mul_q15(cos(self.rot[1]));
        self.pos[2] = self.ceiling[2] - along.mul_q15(sin(self.rot[1]));
    }
    }
    ovl! {
    /// `EnSt_IsDoneBouncing`.
    fn bounced(&mut self, e: &mut Events) -> bool {
        if self.vel[1] > S::ZERO || self.bounces == 0 || !self.ground { return false; }
        e.sound(SFX_GROUND);
        self.spawn_dust();
        // 6 / (4 - bounces)
        self.vel[1] = S::of(6, 4 - i32::from(self.bounces));
        self.bounces -= 1;
        if self.bounces != 0 { return false; }
        self.vel[1] = S::ZERO;
        true
    }
    }
    ovl! {
    /// `EnSt_SpawnDust(this, play, 10)`: eleven puffs (`i` runs 10..=0) on a 22 unit ring at the floor, the ring's start at random.
    fn spawn_dust(&self) {
        let mut yaw = (crate::death_fx::spread(65536) >> 8) as i16;
        let mut i = 0;
        while i <= 10 {
            // dustAccel = ((Rand_ZeroOne() - 0.5) * 4, 0.3, (Rand_ZeroOne() - 0.5) * 4).
            let accel = [crate::death_fx::spread(4), 77, crate::death_fx::spread(4)];
            let pos = [self.pos[0].0 + ((22 * 256 * sin(yaw)) >> 15), self.floor.0, self.pos[2].0 + ((22 * 256 * cos(yaw)) >> 15)];
            crate::death_fx::dust(pos, [0; 3], accel, [170, 130, 90], [100, 60, 20], 0, 120, 40, 10);
            yaw = yaw.wrapping_add(6553);
            i += 1;
        }
    }
    }
    ovl! {
    /// `EnSt_SpawnDeadEffect`: a flame at a random point around the body, 10 units up.
    fn dead_effect(&self) {
        let pos = [
            self.pos[0].0 + crate::death_fx::spread(60),
            self.pos[1].0 + 10 * 256 + crate::death_fx::spread(45),
            self.pos[2].0 + crate::death_fx::spread(60),
        ];
        crate::death_fx::flame(pos, 100, 0, [255, 255, 255], [255, 0, 0], 9, true, false);
    }
    }
    ovl! {
    /// The action function of the tick.
    fn act<C: Clips>(&mut self, c: &C, ctx: &Context, e: &mut Events) -> Option<()> {
        match self.action {
            Action::Start => {
                if self.ahead() - self.floor <= self.floor_offset {
                    self.setup_land(c)?;
                    self.action = Action::Land;
                } else {
                    self.rot_away = 60;
                    self.action = Action::WaitCeiling;
                }
                return self.act(c, ctx, e);
            }
            Action::WaitCeiling => {
                if self.near(ctx) {
                    self.setup_drop(c)?;
                    self.action = Action::MoveToGround;
                } else {
                    self.bob(ctx);
                }
            }
            Action::MoveToGround => {
                if self.take_spin != 0 {
                    self.take_spin -= 1;
                    if self.take_spin == 0 { self.change(c, 5)?; }
                }
                if !self.near(ctx) {
                    self.setup_return(c, e)?;
                    self.action = Action::ReturnCeiling;
                } else if self.ahead() - self.floor <= self.floor_offset {
                    self.setup_land(c)?;
                    self.action = Action::Land;
                } else {
                    if self.sfx != 0 { self.sfx -= 1; }
                    if self.sfx == 0 {
                        e.sound(SFX_DOWN);
                        self.sfx = 3;
                    }
                }
            }
            Action::Land => {
                self.count_down(c, false)?;
                self.sfx += 1;
                if self.sfx == 14 { e.sound(SFX_DOWN_SET); }
                if self.floor + self.floor_offset < self.pos[1] {
                    self.sfx = 0;
                    self.action = Action::WaitGround;
                } else {
                    smooth_f(&mut self.vel[1], S::int(2), S::ratio(3, 10), S::ONE);
                }
            }
            Action::WaitGround => {
                self.count_down(c, true)?;
                if !self.near(ctx) {
                    self.setup_return(c, e)?;
                    self.action = Action::ReturnCeiling;
                    return Some(());
                }
                if self.sfx != 0 { self.sfx -= 1; }
                if self.sfx == 0 {
                    e.sound(SFX_LAUGH);
                    self.sfx = 64;
                }
                self.bob(ctx);
            }
            Action::ReturnCeiling => {
                // animPctDone is taken before the animation may restart: the velocity below uses it.
                let last = c.frames(SWING)? - 1;
                let frame = self.anim.frame;
                if frame == S::int(last) { self.setup_return(c, e)?; }
                if self.near(ctx) {
                    self.setup_drop(c)?;
                    self.action = Action::MoveToGround;
                } else if self.ahead() >= self.home[1] {
                    self.change(c, 3)?;
                    self.action = Action::WaitCeiling;
                } else {
                    // 4 * (frame / last)
                    self.vel[1] = S(4 * frame.0 / last);
                }
            }
            Action::Bounce => {
                self.color_timer = self.death as u8;
                self.update_velocity();
                self.rot[0] = self.rot[0].wrapping_add(0x800);
                self.rot[2] = self.rot[2].wrapping_sub(0x800);
                self.shape = self.rot;
                if self.bounced(e) {
                    self.y_offset = W::units(400);
                    self.speed = S::ONE;
                    self.gravity = S::int(-2);
                    self.action = Action::FinishBounce;
                } else {
                    self.y_offset += (W::units(400) - self.y_offset) * S::ratio(2, 5);
                }
            }
            Action::FinishBounce => {
                if self.death != 0 { self.death -= 1; }
                if self.death == 0 {
                    self.vel = [S::ZERO; 3];
                    self.finish_death = 8;
                    self.action = Action::Die;
                    return Some(());
                }
                if self.set_target != 0 { self.set_target -= 1; }
                if self.set_target == 0 {
                    self.death_yaw = yaw_of(self.home[0] - self.pos[0], self.home[2] - self.pos[2]);
                    self.set_target = 8;
                }
                smooth(&mut self.rot[0], 0x3FFC, 4, 0x2710, 1);
                smooth(&mut self.rot[2], 0, 4, 0x2710, 1);
                smooth(&mut self.rot[1], self.death_yaw, 0xA, 0x2710, 1);
                self.shape = self.rot;
                self.update_velocity();
                self.bounces = 2;
                self.bounced(e);
            }
            Action::Die => {
                if self.finish_death != 0 { self.finish_death -= 1; }
                if self.finish_death != 0 { self.dead_effect(); }
                if self.finish_death == 0 {
                    e.drop = true;
                    e.kill = true;
                    self.killed = true;
                }
            }
        }
        Some(())
    }
    }
    ovl! {
    /// `EnSt_Update`. `None` only when the animation data does not fit.
    pub fn update<C: Clips>(&mut self, c: &C, ctx: &Context, col: Option<&Col<'_>>) -> Option<Events> {
        let mut e = Events::default();
        if self.killed { return Some(e); }
        self.prev = self.pos;
        if self.color_timer != 0 { self.color_timer -= 1; }
        if !self.check(c, &mut e)? {
            if self.stun == 0 { self.anim.advance(c)?; }
            if self.sway == 0 && self.stun == 0 { self.advance_position(); }
            // A Skulltula hanging on the ceiling with Link out of reach reads no floor (near() answers by distance first),
            // so the ray down is cast only once Link is within 160 units.
            if !(self.action == Action::WaitCeiling && self.stun == 0 && self.sway == 0 && ctx.distance > W::units(160)) {
                self.background(col);
            }
            if self.stun == 0 && self.sway == 0 {
                self.act(c, ctx, &mut e)?;
            } else if self.stun != 0 {
                self.stun -= 1;
            } else {
                self.sway_tick(&mut e);
            }
            self.update_yaw(ctx, &mut e);
            self.teeth_red = approach_teeth(self.teeth_red, self.action, ctx.frames);
            // EnSt_UpdateCylinders: the colliders of the next collision pass.
            self.ac = false;
            self.oc = false;
            if self.health != 0 || self.action == Action::FinishBounce {
                if self.gave_spin != 0 { self.gave_spin -= 1; }
                self.oc = self.gave_spin == 0;
                if self.invuln != 0 { self.invuln -= 1; }
                if self.take_spin != 0 { self.take_spin -= 1; }
                if self.invuln == 0 && self.take_spin == 0 {
                    self.ac = true;
                    self.front = i32::from(ctx.player_yaw.wrapping_sub(self.shape[1])).abs() < 0x3FFC;
                }
            }
            self.focus = self.pos;
        }
        Some(e)
    }
    }
    /// The AC cylinder of the sword (radius, height, base above the position, in whole units): 32 x 50 x -24, scaled.
    pub fn ac_cylinder(&self) -> (i32, i32, i32) {
        if self.big { (44, 70, -33) } else { (32, 50, -24) }
    }
    /// The OC cylinders: their radius, height and shift, and the lateral offset of the outer two (40, scaled).
    pub fn oc_cylinder(&self) -> (i32, i32, i32, i32) {
        if self.big { (28, 84, -42, 56) } else { (20, 60, -30, 40) }
    }
    /// The position of the OC cylinder `i` (0 to 2): offsets (+40, 0, -40) about the position, turned by the initial yaw.
    pub fn oc_position(&self, i: usize) -> [i32; 3] {
        let offset = W::units(self.oc_cylinder().3) * (1 - i as i32);
        [(self.pos[0] + offset.mul_q15(cos(self.initial_yaw))).trunc(), self.pos[1].trunc(),
            (self.pos[2] - offset.mul_q15(sin(self.initial_yaw))).trunc()]
    }
    /// The floor under the position, as found by the last background check.
    pub fn floor(&self) -> W { self.floor }
    /// `EnSt_CheckCeilingPos`: the ceiling point above the placement (zero when there is none).
    pub fn ceiling(&self) -> [W; 3] { self.ceiling }
    /// Whether the sword can hit it: the AC collider is registered.
    pub fn hittable(&self) -> bool { self.ac && !self.killed }
}

#[cfg(test)]
#[test]
fn teeth_follow_the_shared_frame_bit_only_on_the_ground() {
    let mut red = 0;
    for (tick, expected) in [0, 63, 126, 189, 252, 255, 255].into_iter().enumerate() {
        red = approach_teeth(red, Action::WaitGround, tick as u32 + 15);
        assert_eq!(red, expected);
    }
    assert_eq!(approach_teeth(red, Action::ReturnCeiling, 23), 192);
    for expected in [192, 129, 66, 3, 0, 0] {
        red = approach_teeth(red, Action::WaitGround, 32);
        assert_eq!(red, expected);
    }
}

#[cfg(test)]
#[test]
fn the_environment_material_only_uses_the_first_twelve_vertices_of_limb_four() {
    let root = std::env::var_os("OOT_MIDO_DATA").map(std::path::PathBuf::from).unwrap_or_else(|| {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
    });
    let data = std::fs::read(root.join("actors/skulltula.skm")).unwrap();
    let model = crate::skeleton::Skm::new(&data).unwrap();
    // object_st DL 0x1a40, TEXEL0 * SHADE then COMBINED * ENVIRONMENT.
    // At 0x1b20 cycle two changes to PRIMITIVE for the rest of the limb.
    let triangles = model.triangles(3);
    assert_eq!(triangles.len(), 34);
    let mut seen = 0u16;
    for (i, tri) in triangles.iter().enumerate() {
        for v in [tri.v0, tri.v1, tri.v2] {
            if i < 8 {
                assert_eq!(tri.tex_id, 0);
                assert!(v < 12);
                seen |= 1 << v;
            } else {
                assert!(v >= 12);
            }
        }
    }
    assert_eq!(seen, 0xfff);
}
