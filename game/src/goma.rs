//! Original En_Goma (Gohma Larva, `z_en_goma.c`) as Boss_Goma's children use it, in fixed point: the egg that falls from the tail, the
//! larva that hatches, chases Link and jumps at him, its hurt, stun, death and the debris of its shell. Lengths are Q8 ([`W`]),
//! scalars Q12 ([`S`]), angles s16 binang. The owner (`gohma_world.rs`) supplies the colliders' results and what the actor system
//! computes around the callback; this file is the callback.
//!
//! The eggs placed in the Deku Tree's rooms (params 6 to 9, [`Larva::placed`]) wait on the floor or the ceiling until Link comes near, drop
//! and hatch on landing. Not ported: `EnGoma_SetFloorRot`'s slope tilt (the lair's floor is flat).
#![allow(dead_code)]
//!
//! This file is compiled twice (main.rs): `goma` into the Gohma image (Boss_Goma's children, in the lair) and `goma_eggs` into the
//! Eggs image (the eggs Deku Tree room 7 places), each with its own copy of the larva, the brood and the helpers both share, so
//! neither image calls into the other. `goma_section!()` names the copy's link section and `goma_lair!()` whether the copy runs in
//! the lair (the doorway's block only stands there).
use crate::{
    collision::Col,
    nf::{self, S, W},
    skeleton::Skm,
};

/// The copy runs in Gohma's lair, where the doorway's block can stand (`Context::door`) and the larvae are Boss_Goma's children
/// (params < 3); the other copy holds only placed eggs (params 6 to 9).
const LAIR: bool = goma_lair!();

// Install the shared pose calculation only with the room's existing owner.
#[path = "egg_pose.rs"]
mod egg_pose;

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = goma_section!())]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

// SkelAnime of the larva's 72 value joint table (root translation and twenty-three limbs), linked into this owner.
crate::skel_anim!(goma_section!(), 72);

impl Clips for Skm<'_> {
    #[cfg_attr(target_arch = "mips", link_section = goma_section!())]
    #[inline(never)]
    #[optimize(size)]
    fn frames(&self, clip: u8) -> Option<i32> {
        if self.num_limbs != 23 { return None; }
        Some(i32::from(self.anims().get(usize::from(clip))?.frame_count))
    }
    #[cfg_attr(target_arch = "mips", link_section = goma_section!())]
    #[inline(never)]
    #[optimize(size)]
    fn joints(&self, clip: u8, frame: usize) -> Option<[i16; 72]> {
        self.frame(usize::from(clip), frame)?.try_into().ok()
    }
}

/// Clips of `data/actors/goma_larva.skm`, in the order of the cook (`Makefile`, `st`-style `--anim-off`).
pub const CLIP_LAND: u8 = 0;
pub const CLIP_DEAD_TWITCH: u8 = 1;
pub const CLIP_JUMP: u8 = 2;
pub const CLIP_DAMAGED: u8 = 3;
pub const CLIP_DEATH: u8 = 4;
pub const CLIP_PREPARE_JUMP: u8 = 5;
pub const CLIP_STAND: u8 = 6;
pub const CLIP_RUN: u8 = 7;


pub mod sfx {
    pub const EGG1: u16 = 0x3814;
    pub const EGG2: u16 = 0x3815;
    pub const WALK: u16 = 0x3816;
    pub const CRY: u16 = 0x3817;
    pub const DAM1: u16 = 0x3818;
    pub const DAM2: u16 = 0x3819;
    pub const DEAD: u16 = 0x381A;
    pub const FREEZE: u16 = 0x381F;
    pub const LAND: u16 = 0x39E3;
    pub const LAND2: u16 = 0x39E4;
    pub const EXTINCT: u16 = 0x3878;
    /// The placed eggs' larvae (`params > 5`) use the small Gohma Larva's sounds (`NA_SE_EN_GOMA_JR_*`, `NA_SE_EN_GOMA_EGG1/2`) where Boss_Goma's
    /// children use `NA_SE_EN_GOMA_BJR_*`.
    pub fn placed(id: u16) -> u16 {
        match id {
            EGG1 => 0x3961,
            EGG2 => 0x3962,
            WALK => 0x395C,
            CRY => 0x395D,
            DAM1 => 0x395E,
            DAM2 => 0x395F,
            DEAD => 0x3960,
            FREEZE => 0x389E,
            LAND => 0x39E5,
            LAND2 => 0x39E6,
            other => other,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    EggFall,
    Egg,
    Hatch,
    Hurt,
    Die,
    Dead,
    PrepareJump,
    Land,
    Jump,
    Stand,
    Chase,
    Stunned,
    Flee,
}

/// What hit the AC cylinder since the last tick.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Strike {
    #[default]
    None,
    /// `CollisionCheck_GetSwordDamage` of the blade.
    Sword(u8),
    Nut,
    Shield,
}

#[derive(Clone, Copy, Default)]
pub struct Context {
    pub player: [W; 3],
    pub player_yaw: i16,
    pub strike: Strike,
    /// `ATELEM_HIT` of the attack cylinder.
    pub at_hit: bool,
    /// `player->meleeWeaponState != 0`: the AC cylinder grows to 35 by 35.
    pub melee: bool,
    /// The doorway's block is down.
    pub door: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Events {
    pub sounds: [u16; 3],
    pub sound_count: u8,
    /// `EnGoma_SpawnHatchDebris`: fifteen brown fragments.
    pub debris: bool,
    /// `EffectSsSibuki_SpawnBurst` at the focus.
    pub burst: bool,
    /// `parent->childrenGohmaState[params] = -1`.
    pub child_dead: bool,
    /// `Item_DropCollectibleRandom(TABLE_3)`.
    pub drop: bool,
    /// The actor killed itself.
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
pub struct Larva {
    pub act: Act,
    /// The child's index in Boss_Goma's `childrenGohmaState`.
    pub params: u8,
    /// `gomaType == ENGOMA_EGG`.
    pub egg: bool,
    pub pos: [W; 3],
    pub speed: S,
    pub vel_y: S,
    gravity: S,
    pub rot_y: i16,
    pub shape_y: i16,
    /// The actor scale in hundredths (1.0 is 0.01).
    pub scale: S,
    pub scale_y: S,
    pub anim: Anim,
    pub health: i8,
    hatch_state: u8,
    pub hurt_timer: i16,
    invincibility: i16,
    action_timer: i16,
    stun_timer: i16,
    egg_timer: i16,
    detect_timer: i16,
    pub egg_scale: S,
    pub egg_pitch: S,
    pub squish_angle: S,
    squish_accel: S,
    pub squish_amount: S,
    /// The egg's offset in model units (1500 is 15 world units).
    pub egg_y: S,
    pub eye_yaw: i16,
    pub eye_pitch: i16,
    pub eye_env: [S; 3],
    visual: u8,
    /// Actor_SetColorFilter. Negative for blue, positive for red.
    color_timer: i8,
    knock: [S; 2],
    pub ground: bool,
    pub floor: W,
    rand: u32,
    pub killed: bool,
    pub at_active: bool,
    pub ac_active: bool,
}

const TARGET_EYE: [[i32; 3]; 3] = [[255, 0, 50], [17, 255, 50], [0, 170, 50]];

impl Larva {
    ovl! {
    /// `EnGoma_Init` for a child of Boss_Goma (`params < 3`): an egg that falls from `pos` with a push along `yaw`.
    pub fn new(params: u8, pos: [W; 3], yaw: i16, seed: u32) -> Self {
        let mut rand = seed ^ (u32::from(params) << 16) ^ 0x9E37;
        let egg_timer = ((rand01(&mut rand).0 * 200) >> 12) as i16;
        let squish_angle = S(rand01(&mut rand).0 * 1000);
        Self {
            act: Act::EggFall,
            params,
            egg: true,
            pos,
            speed: S::ratio(3, 2),
            vel_y: S::ZERO,
            gravity: S::ZERO,
            rot_y: yaw,
            shape_y: yaw,
            scale: S::ONE,
            scale_y: S::ONE,
            anim: Anim::empty(),
            health: 2,
            hatch_state: 0,
            hurt_timer: 0,
            invincibility: 10,
            action_timer: 50,
            stun_timer: 0,
            egg_timer,
            detect_timer: 0,
            egg_scale: S::ONE,
            egg_pitch: S::ZERO,
            squish_angle,
            squish_accel: S::ZERO,
            squish_amount: S::ZERO,
            egg_y: S::int(1500),
            eye_yaw: 0,
            eye_pitch: 0,
            eye_env: [S::ZERO; 3],
            visual: 1,
            color_timer: 0,
            knock: [S::ZERO; 2],
            ground: false,
            floor: W::units(-32000),
            rand,
            killed: false,
            at_active: false,
            ac_active: false,
        }
    }
    }

    ovl! {
    /// `EnGoma_Init` for an egg of a room's actor list (params 6 to 9; 8 and 9 hang from the ceiling, `eggYOffset` -1500): it waits
    /// (`EnGoma_Egg`) until Link stands within 100 on x and z for ten ticks, then drops and hatches where it lands. `None` for other params.
    pub fn placed(params: u16, pos: [W; 3], yaw: i16, seed: u32) -> Option<Self> {
        if !(6..=9).contains(&params) { return None; }
        let mut egg = Self::new(params as u8, pos, yaw, seed);
        egg.act = Act::Egg;
        egg.speed = S::ZERO;
        egg.invincibility = 0;
        if params >= 8 { egg.egg_y = S::int(-1500); }
        Some(egg)
    }
    }

    ovl! {
    fn change(&mut self, c: &Skm<'_>, clip: u8, looping: bool, speed: S, morph: i32) -> Option<()> {
        let last = c.frames(clip)? - 1;
        self.anim.change(c, clip, speed, S::ZERO, S::int(last), looping, morph)
    }
    }

    ovl! {
    /// `Actor_WorldYawTowardActor` of Link.
    fn yaw_to(&self, ctx: &Context) -> i16 {
        yaw_of(ctx.player[0] - self.pos[0], ctx.player[2] - self.pos[2])
    }
    }

    ovl! {
    fn setup_flee(&mut self, c: &Skm<'_>, e: &mut Events) -> Option<()> {
        self.change(c, CLIP_RUN, true, S::int(2), -2)?;
        self.act = Act::Flee;
        self.action_timer = 20;
        e.sound(sfx::DAM2);
        Some(())
    }
    }
    ovl! {
    fn setup_hatch(&mut self, c: &Skm<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        self.change(c, CLIP_JUMP, false, S::ONE, 0)?;
        self.act = Act::Hatch;
        self.scale = S::ratio(1, 2);
        self.scale_y = S::ratio(1, 2);
        self.egg = false;
        self.action_timer = 5;
        self.shape_y = self.yaw_to(ctx);
        self.rot_y = self.shape_y;
        e.sound(sfx::EGG2);
        e.debris = true;
        self.egg_scale = S::ONE;
        self.speed = S::ZERO;
        Some(())
    }
    }
    ovl! {
    fn setup_hurt(&mut self, c: &Skm<'_>, ctx_yaw: i16, e: &mut Events) -> Option<()> {
        self.change(c, CLIP_DAMAGED, false, S::ONE, -2)?;
        self.act = Act::Hurt;
        self.action_timer = if self.health <= 0 { 5 } else { 10 };
        self.speed = S::int(20);
        self.rot_y = ctx_yaw.wrapping_add(i16::MIN);
        e.sound(sfx::DAM1);
        Some(())
    }
    }
    ovl! {
    fn setup_die(&mut self, c: &Skm<'_>, e: &mut Events) -> Option<()> {
        self.change(c, CLIP_DEATH, false, S::ONE, -2)?;
        self.act = Act::Die;
        self.action_timer = 30;
        e.sound(sfx::DEAD);
        self.invincibility = 100;
        Some(())
    }
    }
    ovl! {
    fn setup_dead(&mut self, c: &Skm<'_>) -> Option<()> {
        self.change(c, CLIP_DEAD_TWITCH, true, S::ONE, -2)?;
        self.act = Act::Dead;
        self.action_timer = 3;
        // `EffectSsKFire_Spawn(pos, scaleMax 40, type 0)` of the next update: the white and cyan flame a dead larva goes out in. It is
        // shown with the enemies' death flame pictures, which are loaded here, not the original's scrolling fire.
        crate::death_fx::flame([self.pos[0].0, self.pos[1].0 - 5 * 256, self.pos[2].0], 10, 1, [255; 3], [0, 255, 255], 36, false, false);
        Some(())
    }
    }
    ovl! {
    fn setup_stand(&mut self, c: &Skm<'_>) -> Option<()> {
        self.action_timer = rand_offset(&mut self.rand, 10, 30);
        self.change(c, CLIP_STAND, true, S::ONE, -5)?;
        self.act = Act::Stand;
        self.egg = false;
        Some(())
    }
    }
    ovl! {
    fn setup_chase(&mut self, c: &Skm<'_>) -> Option<()> {
        self.change(c, CLIP_RUN, true, S::ONE, -5)?;
        self.act = Act::Chase;
        self.action_timer = rand_offset(&mut self.rand, 70, 110);
        Some(())
    }
    }
    ovl! {
    fn setup_prepare_jump(&mut self, c: &Skm<'_>) -> Option<()> {
        self.change(c, CLIP_PREPARE_JUMP, false, S::ONE, -5)?;
        self.act = Act::PrepareJump;
        self.action_timer = 30;
        Some(())
    }
    }
    ovl! {
    fn setup_land(&mut self, c: &Skm<'_>) -> Option<()> {
        self.change(c, CLIP_LAND, false, S::ONE, 0)?;
        self.act = Act::Land;
        self.action_timer = 10;
        Some(())
    }
    }
    ovl! {
    fn setup_jump(&mut self, c: &Skm<'_>, e: &mut Events) -> Option<()> {
        self.change(c, CLIP_JUMP, false, S::ONE, 0)?;
        self.act = Act::Jump;
        self.vel_y = S::int(8);
        e.sound(sfx::CRY);
        Some(())
    }
    }
    ovl! {
    fn setup_stunned(&mut self, c: &Skm<'_>, e: &mut Events) -> Option<()> {
        self.act = Act::Stunned;
        self.stun_timer = 100;
        self.change(c, CLIP_STAND, true, S::ONE, -5)?;
        self.action_timer = ((rand01(&mut self.rand).0 * 15) >> 12) as i16 + 3;
        e.sound(sfx::FREEZE);
        Some(())
    }
    }

    ovl! {
    /// The action of this tick (`actionFunc`).
    fn act(&mut self, c: &Skm<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        match self.act {
            Act::Flee => {
                self.anim.advance(c)?;
                approach_s32(&mut self.speed, S::ratio(20, 3), S::ratio(1, 2), S::int(2));
                let away = self.yaw_to(ctx).wrapping_add(i16::MIN);
                approach_angle(&mut self.rot_y, away, 3, 2000);
                let heading = self.rot_y;
                approach_angle(&mut self.shape_y, heading, 2, 3000);
                if self.action_timer == 0 { self.setup_stand(c)?; }
            }
            Act::EggFall => self.egg_fall(c, ctx, e)?,
            // Only placed eggs wait (`Larva::placed`), and only the eggs' copy places them.
            Act::Egg => if !LAIR {
                self.squish_angle += S::ONE;
                approach_s32(&mut self.squish_amount, S::ratio(1, 10), S::ONE, S::ratio(5, 1000));
                let (dx, dz) = ((self.pos[0] - ctx.player[0]).abs(), (self.pos[2] - ctx.player[2]).abs());
                if dx < W::units(100) && dz < W::units(100) {
                    self.detect_timer += 1;
                    if self.detect_timer > 9 { self.act = Act::EggFall; }
                } else {
                    self.detect_timer = 0;
                }
                // Bits of shell (`EffectSsHahen_Spawn`, falling at 0.5, size 10 + 0..5) on one 16th tick in two.
                if self.egg_timer & 0xF == 0 && crate::death_fx::spread(2) < 0 {
                    for _ in 0..2 {
                        let at = [self.pos[0].0 + crate::death_fx::spread(30), self.pos[1].0 + 15 * 256 + crate::death_fx::spread(30),
                            self.pos[2].0 + crate::death_fx::spread(30)];
                        crate::death_fx::fragment(at, [0; 3], -128, 10 + ((crate::death_fx::spread(5) + 640) >> 8) as i16, 10);
                    }
                }
            }
            Act::Hatch => {
                self.anim.advance(c)?;
                if self.action_timer == 0 { self.setup_stand(c)?; }
            }
            Act::Hurt => {
                self.anim.advance(c)?;
                if self.ground { approach_zero(&mut self.speed, S::ONE, S::int(2)); }
                if self.action_timer == 0 {
                    if self.health <= 0 { self.setup_die(c, e)?; } else { self.setup_flee(c, e)?; }
                }
            }
            Act::Die => {
                self.anim.advance(c)?;
                if self.ground { approach_zero(&mut self.speed, S::ONE, S::int(2)); }
                if self.action_timer == 17 { e.sound(sfx::LAND); }
                if self.action_timer == 0 { self.setup_dead(c)?; }
            }
            Act::Dead => {
                self.anim.advance(c)?;
                approach_zero(&mut self.speed, S::ONE, S::int(2));
                if self.action_timer == 0
                    && smooth_s32(&mut self.scale_y, S::ZERO, S::ratio(1, 2), S::ratio(225, 1000), S(4)) <= S::ratio(1, 10) {
                    e.child_dead = true;
                    e.sound(sfx::EXTINCT);
                    e.drop = true;
                    e.kill = true;
                    self.killed = true;
                }
                self.visual = 2;
            }
            Act::PrepareJump => {
                self.anim.advance(c)?;
                approach_zero(&mut self.speed, S::ratio(1, 2), S::int(2));
                let to = self.yaw_to(ctx);
                approach_angle(&mut self.rot_y, to, 2, 4000);
                approach_angle(&mut self.shape_y, to, 2, 3000);
                if self.action_timer == 0 { self.setup_jump(c, e)?; }
                self.visual = 0;
            }
            Act::Land => {
                self.anim.advance(c)?;
                if self.ground { approach_zero(&mut self.speed, S::ONE, S::int(2)); }
                if self.action_timer == 0 { self.setup_stand(c)?; }
            }
            Act::Jump => {
                self.anim.advance(c)?;
                approach_s32(&mut self.speed, S::int(10), S::ratio(1, 2), S::int(5));
                if self.vel_y <= S::ZERO && self.ground {
                    self.setup_land(c)?;
                    e.sound(sfx::LAND2);
                }
                self.visual = 0;
            }
            Act::Stand => {
                self.anim.advance(c)?;
                approach_zero(&mut self.speed, S::ratio(1, 2), S::int(2));
                let to = self.yaw_to(ctx);
                approach_angle(&mut self.shape_y, to, 2, 3000);
                if self.action_timer == 0 { self.setup_chase(c)?; }
            }
            Act::Chase => {
                self.anim.advance(c)?;
                if self.anim.on_frame(1) || self.anim.on_frame(5) { e.sound(sfx::WALK); }
                approach_s32(&mut self.speed, S::ratio(10, 3), S::ratio(1, 2), S::int(2));
                let to = self.yaw_to(ctx);
                approach_angle(&mut self.rot_y, to, 3, 2000);
                let heading = self.rot_y;
                approach_angle(&mut self.shape_y, heading, 2, 3000);
                if self.ground { self.vel_y = S::ZERO; }
                let (dx, dz) = (ctx.player[0] - self.pos[0], ctx.player[2] - self.pos[2]);
                if dx * dx + dz * dz <= W::units(150) * W::units(150) { self.setup_prepare_jump(c)?; }
            }
            Act::Stunned => {
                self.color_timer = -2;
                self.visual = 2;
                if self.action_timer != 0 { self.anim.advance(c)?; }
                if self.ground {
                    self.vel_y = S::ZERO;
                    approach_zero(&mut self.speed, S::ratio(1, 2), S::int(2));
                }
                if self.stun_timer == 0 {
                    self.setup_stand(c)?;
                } else {
                    self.stun_timer -= 1;
                    if self.stun_timer < 30 {
                        let d = if self.stun_timer & 1 != 0 { W(384) } else { W(-384) };
                        self.pos[0] += d;
                        self.pos[2] += d;
                    }
                }
            }
        }
        Some(())
    }
    }

    ovl! {
    /// `EnGoma_EggFallToGround`: the egg drops, bounces twice and hatches.
    fn egg_fall(&mut self, c: &Skm<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        self.gravity = S::ratio(-13, 10);
        self.squish_accel += S::ratio(3, 100);
        self.squish_angle += S::ONE + self.squish_accel;
        approach_zero(&mut self.squish_amount, S::ONE, S::ratio(5, 1000));
        approach_s32(&mut self.egg_y, S::int(1500), S::ONE, S::int(150));
        // `params > 5` hatches at once; a boss child bounces first. Only the lair's copy has boss children (params < 3) and only
        // the eggs' copy has placed eggs (params 6 to 9), so the copy alone decides.
        if !LAIR {
            if self.ground {
                e.sound(sfx::EGG1);
                self.setup_hatch(c, ctx, e)?;
            }
        } else { match self.hatch_state {
            0 => {
                if self.ground {
                    e.sound(sfx::EGG1);
                    self.hatch_state = 1;
                    self.action_timer = 3;
                    approach_s32(&mut self.egg_scale, S::ratio(3, 2), S::ratio(1, 2), S::ONE);
                }
            }
            1 => {
                if self.action_timer == 0 {
                    self.hatch_state = 2;
                    self.action_timer = 3;
                    approach_s32(&mut self.egg_scale, S::ratio(3, 4), S::ratio(1, 2), S::ONE);
                    self.vel_y = S::int(5);
                    self.speed = S::int(2);
                } else {
                    approach_s32(&mut self.egg_scale, S::ratio(3, 2), S::ratio(1, 2), S::ONE);
                }
            }
            2 => {
                if self.action_timer == 0 {
                    self.hatch_state = 3;
                    self.action_timer = 80;
                } else {
                    approach_s32(&mut self.egg_scale, S::ratio(3, 4), S::ratio(1, 2), S::ONE);
                }
            }
            _ => {
                approach_s32(&mut self.egg_scale, S::ONE, S::ratio(1, 10), S::ratio(1, 10));
                if self.action_timer == 0 { self.setup_hatch(c, ctx, e)?; }
            }
        } }
        if self.ground { approach_zero(&mut self.speed, S::ratio(1, 5), S::ratio(5, 100)); }
        self.egg_pitch += self.speed * S::ratio(1, 10);
        self.shape_y = self.rot_y;
        Some(())
    }
    }

    ovl! {
    /// `Actor_UpdateBgCheckInfo` (wall height 50, radius 50, and the floor).
    fn background(&mut self, col: Option<&Col<'_>>, prev: [W; 3]) {
        self.ground = false;
        let Some(col) = col else { return };
        if let Some((hit, _)) = col.sph_vs_wall(self.pos.map(W::trunc), prev.map(W::trunc), 50, 50) {
            self.pos[0] = W::units(hit[0]);
            self.pos[2] = W::units(hit[2]);
        }
        let probe = (prev[1] + W::units(50)).trunc();
        if let Some((floor, _)) = col.entity_floor(self.pos[0].trunc(), probe, self.pos[2].trunc()) {
            self.floor = W::units(floor);
            if self.pos[1] <= self.floor {
                self.pos[1] = self.floor;
                self.ground = true;
            }
        } else {
            self.floor = W::units(-32000);
        }
    }
    }

    ovl! {
    /// `EnGoma_UpdateHit`.
    fn update_hit(&mut self, c: &Skm<'_>, ctx: &Context, e: &mut Events) -> Option<()> {
        if self.hurt_timer != 0 {
            self.hurt_timer -= 1;
            return Some(());
        }
        // EnGoma_UpdateHit handles AT_HIT before the incoming attack.
        // When only the larger AC cylinder hit the shield the leap rebounds.
        if self.act == Act::Jump && (ctx.at_hit || ctx.strike == Strike::Shield) {
            self.setup_land(c)?;
            self.vel_y = S::ZERO;
            if !ctx.at_hit {
                self.speed = S::int(-5);
                return Some(());
            }
            self.speed = S::ZERO;
        }
        if ctx.strike == Strike::None || self.health <= 0 { return Some(()); }
        if !self.egg {
            match ctx.strike {
                Strike::Shield => {
                    // Rotate (0, 0, 20) by Link's shape yaw, Q15 to Q12.
                    let push = |a| S((nf::sin_q15(a) * 5) >> 1);
                    self.knock = [push(ctx.player_yaw), push(ctx.player_yaw.wrapping_add(0x4000))];
                    self.invincibility = 5;
                }
                Strike::Nut => {
                    if self.act != Act::Stunned {
                        self.setup_stunned(c, e)?;
                        self.hurt_timer = 8;
                    }
                }
                Strike::Sword(damage) => {
                    if damage != 0 { e.burst = true; }
                    self.health -= damage.max(1) as i8;
                    let yaw = self.yaw_to(ctx);
                    self.setup_hurt(c, yaw, e)?;
                    self.color_timer = 5;
                    self.hurt_timer = 13;
                }
                Strike::None => {}
            }
        } else {
            // An egg dies where it lies.
            e.child_dead = true;
            e.debris = true;
            e.sound(sfx::EGG2);
            e.kill = true;
            self.killed = true;
        }
        Some(())
    }
    }

    ovl! {
    /// `EnGoma_UpdateEyeEnvColor` and `EnGoma_LookAtPlayer`.
    fn look(&mut self, ctx: &Context) {
        let target = TARGET_EYE[usize::from(self.visual.min(2))];
        for k in 0..3 { approach_s32(&mut self.eye_env[k], S::int(target[k]), S::ratio(1, 2), S::int(20)); }
        let yaw = yaw_of(ctx.player[0] - self.pos[0], ctx.player[2] - self.pos[2]).wrapping_sub(self.shape_y).clamp(-6000, 6000);
        let (dx, dz) = (ctx.player[0] - self.pos[0], ctx.player[2] - self.pos[2]);
        let to = crate::fixed::atan2s((dx * dx + dz * dz).sqrt().0 >> 4, (self.pos[1] - ctx.player[1]).0 >> 4);
        approach_angle(&mut self.eye_yaw, yaw, 3, 2000);
        approach_angle(&mut self.eye_pitch, to, 3, 2000);
    }
    }

    ovl! {
    /// `EnGoma_Update`.
    pub fn update(&mut self, c: &Skm<'_>, ctx: &Context, col: Option<&Col<'_>>) -> Option<Events> {
        let mut e = Events::default();
        if self.killed { return Some(e); }
        if self.action_timer != 0 { self.action_timer -= 1; }
        if self.invincibility != 0 { self.invincibility -= 1; }
        self.color_timer -= self.color_timer.signum();
        self.act(c, ctx, &mut e)?;
        // `Actor_MoveXZGravity` at the 20 Hz update rate (1.5), then the shield's push.
        let vx = S((self.speed.0 * (nf::sin_q15(self.rot_y) >> 3)) >> 12);
        let vz = S((self.speed.0 * (nf::cos_q15(self.rot_y) >> 3)) >> 12);
        self.vel_y += self.gravity;
        if self.vel_y < S::int(-20) { self.vel_y = S::int(-20); }
        let prev = self.pos;
        self.pos[0] += (vx * S::ratio(3, 2)).to_w() + self.knock[0].to_w();
        self.pos[1] += (self.vel_y * S::ratio(3, 2)).to_w();
        self.pos[2] += (vz * S::ratio(3, 2)).to_w() + self.knock[1].to_w();
        approach_zero(&mut self.knock[0], S::ONE, S::int(3));
        approach_zero(&mut self.knock[1], S::ONE, S::int(3));
        self.egg_timer = self.egg_timer.wrapping_add(1);
        smooth_s32(&mut self.scale, S::ONE, S::ratio(1, 2), S::ratio(75, 1000), S(1));
        smooth_s32(&mut self.scale_y, S::ONE, S::ratio(1, 2), S::ratio(75, 1000), S(1));
        self.update_hit(c, ctx, &mut e)?;
        self.background(col, prev);
        if LAIR && ctx.door { let _ = door_push(&mut self.pos, 50); }
        self.look(ctx);
        self.visual = 1;
        let active = self.invincibility == 0;
        self.at_active = active;
        self.ac_active = active;
        if !LAIR { for id in e.sounds[..usize::from(e.sound_count)].iter_mut() { *id = sfx::placed(*id); } }
        Some(e)
    }
    }
}

// The helpers the larva shares with Boss_Goma (`gohma.rs` reads these), one copy per image.
crate::decomp_yaw!(pub(crate), goma_section!());
crate::decomp_rand01!(pub(crate), goma_section!());
/// The doorway's block (`Door_Shutter` of style Gohma, at (164.72, 397.68) facing -0x705C): how far `pos` stands inside the
/// room and how far along the block, both in whole units, and the block's normal in Q15.
pub(crate) fn door_side(x: i32, z: i32) -> (i32, i32, [i32; 2]) {
    let n = [nf::sin_q15(-0x705C), nf::cos_q15(-0x705C)];
    let (dx, dz) = (x - 165, z - 398);
    ((dx * n[0] + dz * n[1]) >> 15, (dx * n[1] - dz * n[0]) >> 15, n)
}

ovl! {
/// The doorway's block as a wall for something of `radius`: `pos` is pushed back inside; the wall's yaw when it was.
pub(crate) fn door_push(pos: &mut [W; 3], radius: i32) -> Option<i16> {
    let (inside, along, n) = door_side(pos[0].trunc(), pos[2].trunc());
    if inside >= radius || along.abs() >= 90 || inside <= -60 { return None; }
    let push = radius - inside;
    pos[0] += W::units((n[0] * push) >> 15);
    pos[2] += W::units((n[1] * push) >> 15);
    Some(crate::fixed::atan2s(n[0] >> 3, n[1] >> 3))
}
}

ovl! {
/// `Math_ApproachF` on a scalar.
pub(crate) fn approach_s32(value: &mut S, target: S, fraction: S, step: S) {
    if *value != target {
        let mut amount = (target - *value) * fraction;
        if amount >= step { amount = step; } else if amount <= -step { amount = -step; }
        *value += amount;
    }
}
}

ovl! {
/// `Math_ApproachZeroF`.
pub(crate) fn approach_zero(value: &mut S, fraction: S, step: S) {
    approach_s32(value, S::ZERO, fraction, step)
}
}

ovl! {
/// `Math_ApproachS`: `value += clamp((target - value) / scale, +-step)`.
pub(crate) fn approach_angle(value: &mut i16, target: i16, scale: i16, step: i16) {
    let diff = target.wrapping_sub(*value) / scale;
    *value = if diff > step { value.wrapping_add(step) } else if diff < -step { value.wrapping_sub(step) } else { value.wrapping_add(diff) };
}
}

ovl! {
/// `Math_SmoothStepToF` on a scalar.
pub(crate) fn smooth_s32(value: &mut S, target: S, fraction: S, step: S, minimum: S) -> S {
    if *value != target {
        let amount = (target - *value) * fraction;
        if amount >= minimum || amount <= -minimum {
            let amount = if amount > step { step } else if amount < -step { -step } else { amount };
            *value += amount;
        } else if amount < minimum && amount >= S::ZERO {
            *value += minimum;
            if target < *value { *value = target; }
        } else {
            *value -= minimum;
            if *value < target { *value = target; }
        }
    }
    (target - *value).abs()
}
}

ovl! {
/// `Rand_S16Offset(base, range)`: `base + (s16)(Rand_ZeroOne() * range)`.
pub(crate) fn rand_offset(state: &mut u32, base: i16, range: i16) -> i16 {
    base + ((rand01(state).0 * i32::from(range)) >> 12) as i16
}
}

// The brood: Boss_Goma's three children in the lair, or the eggs a Deku Tree room places. Game-only (`goma_game!` keeps it out of
// the host checks, which drive the larva alone).
goma_game! {
use psx_gte::math::Mat3I16;
use crate::{
    actors::{ActorSystem, Oact},
    dyna_owners::ActorOwner,
    item_hits::{AcShape, ItemHits, DMG_DEKU_NUT},
    player::Player,
    player_hit::Hurt,
    prm::Prm,
    save::ActiveSceneFlags,
    shield_collision::{Frame, Hit as ShieldHit},
    shield_guard::Guard,
    skeleton::{rot_y16, Pose},
    sword_collision::{cylinder_hit_distance, cylinder_quad_hit, Quad},
};
const DEBRIS: usize = 15;
const SPRAYS: usize = 3;
/// Updates after which the last bubble of a burst is gone.
const SPRAY_END: i32 = 15;

/// Three En_Goma larvae (Boss_Goma's children, or the eggs a Deku Tree room places), their identities in the item hit table, what
/// struck each since the last tick, and the brown fragments of their shells.
pub struct Brood {
    pub larvae: [Option<Larva>; 3],
    pub(crate) owners: [ActorOwner; 3],
    /// Each larva's position and Link's (Q8) as its last update began: the attention search's distances (Actor_UpdateAll).
    pub(crate) cached: [([i32; 3], [i32; 3]); 3],
    pub(crate) strike: [Strike; 3],
    pub(crate) at_hit: [bool; 3],
    pub(crate) debris: [Option<Debris>; DEBRIS],
    /// The bursts of bubbles still in the air: a dying Gohma's are eight updates apart and live sixteen at most.
    pub(crate) sprays: [Spray; SPRAYS],
    /// Lair only. Bits 0..2 are injured children, bit 3 is Gohma.
    pub(crate) bursts: u8,
}

impl Brood {
    ovl! {
    /// An empty brood with the larvae's identities, built field by field where it lives (a `Brood` value is about 2 KB of stack).
    /// `at` must be valid for writes and word aligned (the callers' slabs are checked).
    pub(crate) fn init_at(at: *mut Brood, owners: [ActorOwner; 3]) {
        // SAFETY: the caller hands a writable, aligned place (above).
        unsafe {
            for k in 0..3 {
                core::ptr::addr_of_mut!((*at).larvae[k]).write(None);
                core::ptr::addr_of_mut!((*at).strike[k]).write(Strike::None);
                core::ptr::addr_of_mut!((*at).at_hit[k]).write(false);
                core::ptr::addr_of_mut!((*at).cached[k]).write(([0; 3], [0; 3]));
            }
            core::ptr::addr_of_mut!((*at).owners).write(owners);
            for k in 0..DEBRIS { core::ptr::addr_of_mut!((*at).debris[k]).write(None); }
            core::ptr::addr_of_mut!((*at).bursts).write(0);
            for k in 0..SPRAYS { core::ptr::addr_of_mut!((*at).sprays[k]).write(Spray { at: [0; 3], floor: 0, seed: 0, age: SPRAY_END }); }
        }
    }
    }
}

/// The placed eggs of a Deku Tree room (En_Goma params 6 to 9) and what their owner keeps around them. It lives in words the room kit
/// reserves (`Models::room_kit_reserve`), so it goes with the room.
pub struct Eggs {
    pub brood: Brood,
    rand: u32,
    room: u8,
    /// Hits of the item hit table taken, larvae hatched, eggs and larvae gone, drops: the journeys' view (`OOT_EGG_STATE`).
    taken: u8,
}

/// A literal so that tools/arena-pack-check.rs (run before the game compiles) reads it: the eggs' world on top of room 7's kit.
pub const EGGS_WORDS: usize = 500;
#[cfg(target_arch = "mips")]
const _: () = assert!(LAIR || EGGS_WORDS == (core::mem::size_of::<Eggs>() + 3) / 4, "EGGS_WORDS must be size_of::<Eggs>() in words");

/// `EnGoma` params 10 to 24: a fragment of a hatched shell.
#[derive(Clone, Copy)]
pub(crate) struct Debris {
    pos: [W; 3],
    speed: S,
    vel_y: S,
    yaw: i16,
    spin: i16,
    timer: i16,
    scale: S,
}

/// `EffectSsSibuki_SpawnBurst` of a wounded larva or Gohma: thirty bubbles from one point, five leaving an update, all to one side. A bubble's place, size and
/// life follow from its age, so a burst keeps its seed alone.
#[derive(Clone, Copy)]
pub(crate) struct Spray {
    at: [i16; 3],
    /// Link's floor (`player->actor.floorHeight`), which ends a bubble.
    floor: i16,
    seed: u32,
    age: i32,
}

/// What a tick of the brood asks of its owner: Boss_Goma's `childrenGohmaState` of the dead (bit per larva), the larvae that killed
/// themselves (bit per larva), and the last `Item_DropCollectibleRandom(TABLE_3)` of the tick (where).
#[derive(Clone, Copy, Default)]
pub(crate) struct BroodOut {
    pub(crate) child_dead: u8,
    pub(crate) killed: u8,
    pub(crate) drop: Option<[W; 3]>,
}

ovl! {
/// The larvae's hits of the item hit table (`EnGoma_UpdateHit`: a nut stuns, anything else takes `CollisionCheck_GetSwordDamage`, 0
/// for a seed, at least one point). Returns how many were taken.
pub(crate) fn brood_take_hits(brood: &mut Brood, hits: &mut ItemHits) -> u8 {
    let mut taken = 0;
    for i in 0..3 {
        if let Some(hit) = hits.take(brood.owners[i]) {
            taken += 1;
            if brood.strike[i] == Strike::None {
                brood.strike[i] = if hit.dmg & DMG_DEKU_NUT != 0 { Strike::Nut } else { Strike::Sword(0) };
            }
        }
    }
    taken
}
}
ovl! {
/// `CollisionCheck_SetAC` of the larvae's AC cylinders.
pub(crate) fn brood_register(brood: &Brood, hits: &mut ItemHits, melee: bool) {
    for i in 0..3 {
        let Some(larva) = brood.larvae[i].as_ref().filter(|l| l.ac_active && l.health > 0) else { continue };
        let (radius, height, shift) = larva_cylinder(melee);
        let centre = [larva.pos[0].trunc() as i16, (larva.pos[1].trunc() + shift) as i16, larva.pos[2].trunc() as i16];
        let _ = hits.register(AcShape { owner: brood.owners[i], element: 0, centre, radius: radius as i16, height: height as i16,
            accepts: 0xFFDF_FFFF });
    }
}
}
/// The AC cylinder of a larva: radius, height and shift (15 by 30 shifted by 10; 35 by 35 while Link's blade is out).
#[inline(always)]
fn larva_cylinder(melee: bool) -> (i32, i32, i32) {
    if melee { (35, 35, 0) } else { (15, 30, 10) }
}
ovl! {
/// `EnGoma_Init` of the fifteen fragments of a hatched shell.
pub(crate) fn spawn_debris(brood: &mut Brood, r: &mut u32, at: [W; 3]) {
    for i in 0..DEBRIS {
        let pos = [at[0] + jitter(r), at[1] + W::units(15) + jitter(r), at[2] + jitter(r)];
        let yaw = ((goma_rand(r).0 * 16) as u16) as i16;
        let piece = Debris {
            pos, speed: S::ratio(23, 10) * goma_rand(r) + S::ratio(3, 2), vel_y: S::int(5) * goma_rand(r) + S::int(5), yaw, spin: 0, timer: 30,
            scale: S::ONE + S::ratio(1, 2) * goma_rand(r),
        };
        brood.debris[i] = Some(piece);
    }
}
}
ovl! {
pub(crate) fn goma_rand(state: &mut u32) -> S { rand01(state) }
}
ovl! {
/// `Rand_CenteredFloat(10)`.
pub(crate) fn jitter(state: &mut u32) -> W { W::units(10) * (goma_rand(state) - S::ratio(1, 2)) }
}
#[inline(always)]
/// A burst of bubbles at `at`, in place of the oldest.
pub(crate) fn spray(brood: &mut Brood, rand: &mut u32, at: [W; 3], floor: W) {
    *rand = psx_fx::NrLcg::step(*rand);
    for k in (1..SPRAYS).rev() { brood.sprays[k] = brood.sprays[k - 1]; }
    if let Some(first) = brood.sprays.first_mut() { *first = Spray { at: at.map(|v| v.trunc() as i16), floor: floor.trunc() as i16, seed: *rand, age: 0 }; }
}
#[inline(always)]
/// `EffectSsSibuki_Update` and `_Draw`: after `i / 6 + 1` updates bubble `i` leaves at 2 to 4 units across the view and 7 to 9 up, falls
/// by 1 an update and shrinks by 3 of its 40 hundredths; it lives 10 to 14 updates. `gEffBubbleDL`'s 8 unit square, its faint
/// (alpha 100 of 255) white as added light. The way across is the view's at the draw, not at the moment it left.
fn draw_spray(spray: &Spray, camera: &Mat3I16, camera_t: [i32; 3]) {
    let plane = crate::room::proj_h();
    let side = if spray.seed & 1 != 0 { -1 } else { 1 };
    let mut seed = spray.seed;
    for i in 0..30 {
        seed = psx_fx::NrLcg::step(seed); let up = ((seed & 0x007f_ffff) >> 11) as i32;
        seed = psx_fx::NrLcg::step(seed); let bits = ((seed & 0x007f_ffff) >> 11) as i32;
        // The low three bits pick the life, the rest the way across.
        if spray.age > 10 + ((bits & 7) * 5 >> 3) { continue; }
        let n = (spray.age - i / 6 - 1).max(0);
        let across = side * n * (4096 + bits) >> 7; // Q4
        let rise = (n * (7 * 2048 + up) >> 11) - n * (n + 1) / 2;
        let at = [i32::from(spray.at[0]) + (across * i32::from(camera.m[0][0]) >> 16), i32::from(spray.at[1]) + rise,
            i32::from(spray.at[2]) + (across * i32::from(camera.m[0][2]) >> 16)];
        if at[1] <= i32::from(spray.floor) { continue; }
        let Some((x, y, z)) = crate::project_world_point(camera, camera_t, plane, at) else { continue };
        let half = ((40 - 3 * n) * 8 * plane / (100 * z)).max(1) as i16;
        crate::room::fx::push_glow(z, x, y, half, (24, 24, 24), false);
        #[cfg(feature = "bosspilot")]
        if LAIR {
            // SAFETY: recorded on the drawing thread only.
            unsafe { crate::gohma_warp::OOT_LAIR_SPRAY[2] += 1; }
        }
    }
}

/// Inline into Eggs in the Tree, Dive in Gohma's lair. Neither overlay
/// calls code from the other.
#[inline(always)]
pub(crate) fn draw_sprays(brood: &Brood, camera: &Mat3I16, camera_t: [i32; 3]) {
    for s in &brood.sprays {
        if s.age < SPRAY_END { draw_spray(s, camera, camera_t); }
    }
}
ovl! {
/// Each larva's update (`EnGoma_Update`) with what struck it, its sounds and its shell's fragments, then the fragments' flight
/// (`EnGoma_Debris`). `rand` is the owner's random state (the fragments' spread).
pub(crate) fn brood_tick(brood: &mut Brood, rand: &mut u32, col: Option<&Col<'_>>, link: &Player, skm: &Skm<'_>, melee: bool, door: bool) -> BroodOut {
    let player = nf::w3(link.pos);
    let mut out = BroodOut::default();
    for slot in brood.sprays.iter_mut() {
        if slot.age < SPRAY_END { slot.age += 1; }
    }
    for i in 0..3 {
        let Some(mut larva) = brood.larvae[i].take() else { continue };
        brood.cached[i] = (nf::raw3(larva.pos), nf::raw3(player));
        let ctx = Context { player, player_yaw: link.shape_yaw, strike: core::mem::take(&mut brood.strike[i]), at_hit: core::mem::take(&mut brood.at_hit[i]), melee, door };
        let Some(ev) = larva.update(skm, &ctx, col) else { continue };
        for &id in &ev.sounds[..usize::from(ev.sound_count)] { crate::enemy_sfx(id); }
        // EnGoma_SetupHurt: a fatal hit sets the five-tick hurt clock.
        if larva.act == Act::Hurt && larva.health <= 0 && larva.action_timer == 5 { crate::enemy_finish(); }
        if ev.debris { spawn_debris(brood, rand, larva.pos); }
        if ev.burst {
            if LAIR {
                brood.bursts |= 1 << i;
            } else {
                spray(brood, rand, [larva.pos[0], larva.pos[1] + W::units(20), larva.pos[2]], W::units(link.floor_y));
            }
        }
        if ev.child_dead { out.child_dead |= 1 << i; }
        if ev.drop { out.drop = Some(larva.pos); }
        if ev.kill { out.killed |= 1 << i; } else { brood.larvae[i] = Some(larva); }
    }
    for slot in brood.debris.iter_mut() {
        let Some(d) = slot else { continue };
        d.spin = d.spin.wrapping_add(2500);
        d.timer -= 1;
        d.vel_y = (d.vel_y + S::ratio(-13, 10)).max(S::int(-20));
        let vx = S((d.speed.0 * (nf::sin_q15(d.yaw) >> 3)) >> 12);
        let vz = S((d.speed.0 * (nf::cos_q15(d.yaw) >> 3)) >> 12);
        d.pos[0] += (vx * S::ratio(3, 2)).to_w();
        d.pos[1] += (d.vel_y * S::ratio(3, 2)).to_w();
        d.pos[2] += (vz * S::ratio(3, 2)).to_w();
        if d.timer <= 0 { *slot = None; }
    }
    out
}
}
ovl! {
/// `EnGoma_Draw` of a brood: the eggs, the larvae's skeletons and the fragments, with the texture slots of the larva, the egg and the
/// fragment (`slots`, in that order).
pub(crate) fn draw_brood(brood: &Brood, larva: Option<&Skm<'_>>, egg: Option<&Prm<'_>>, fragment: Option<&Prm<'_>>, slots: [&[crate::vram::TexSlot]; 3],
    pose: &mut Pose, camera: &Mat3I16, camera_t: [i32; 3]) {
    for l in brood.larvae.iter().flatten() {
        let at = [l.pos[0].trunc(), l.pos[1].trunc(), l.pos[2].trunc()];
        // `ActorShadow_DrawCircle` (`EnGoma_Init`: shadowScale 40 for the egg and the larva it hatches, at the actor scale).
        let floor = (l.floor > W::units(-32000)).then(|| l.floor.trunc());
        crate::room::fx::queue_circle_shadow_floor(at, floor, (40 * l.scale.0) >> 12, 255);
        if l.egg {
            let Some(egg) = egg else { continue };
            let (model, offset) = egg_pose::pose(l.shape_y, l.squish_angle.0, l.squish_amount.0, l.egg_scale.0, l.egg_y.0, l.egg_pitch.0);
            let center = [at[0] + offset[0], at[1] + offset[1], at[2] + offset[2]];
            crate::room::render_actor_rotated(egg, slots[1], camera, camera_t, center, &model);
        } else if let Some(model) = larva {
            let rotation = rot_y16(l.shape_y);
            if !pose.compute_joint_table(model, &l.anim.joints, &rotation) { continue; }
            pose.root_scale = 4096;
            let scale = l.scale.0.min(l.scale_y.0).max(1);
            let (n, d) = crate::skel_ratio::lowest(scale, 4096);
            crate::room::set_skel_scale_ratio(n, d);
            // Stun refreshes a two-tick blue filter (180) and damage sets red (255) for five ticks.
            // As for the other enemies, modulate the skeleton and leave the following actor neutral.
            let t = i32::from(l.color_timer);
            if t != 0 {
                let tint = if t < 0 {
                    let fade = (-t * 45) as u8;
                    (128 - fade, 128 - fade, 128 + fade)
                } else {
                    let fade = (t * 25) as u8;
                    (128 + fade, 128 - fade, 128 - fade)
                };
                crate::room::set_skel_tint(tint);
            }
            crate::room::render_skeleton(model, pose, slots[0], camera, camera_t, at);
            if t != 0 { crate::room::set_skel_tint((128, 128, 128)); }
            crate::room::set_skel_scale_ratio(1, 1);
        }
    }
    if !LAIR { draw_sprays(brood, camera, camera_t); }
    if let Some(fragment) = fragment {
        for d in brood.debris.iter().flatten() {
            let at = [d.pos[0].trunc(), d.pos[1].trunc(), d.pos[2].trunc()];
            crate::room::render_actor(fragment, slots[2], camera, camera_t, at, d.spin, (d.scale.0 * 41) >> 12);
        }
    }
}
}
ovl! {
/// The blade quads against the larvae's AC cylinders (the large one: the blade is out). Returns whether one struck.
pub(crate) fn brood_sword(brood: &mut Brood, quads: &[Option<Quad>; 2], damage: u8) -> bool {
    let mut struck = false;
    for i in 0..3 {
        let Some(larva) = brood.larvae[i].as_ref().filter(|l| l.ac_active && l.health > 0) else { continue };
        // The blade is out: the AC cylinder is the large one.
        let (radius, height, shift) = larva_cylinder(true);
        let base = [larva.pos[0].trunc(), larva.pos[1].trunc() + shift, larva.pos[2].trunc()];
        for quad in quads.iter().flatten() {
            if cylinder_hit_distance(quad, base, W::units(radius), W::units(height), nf::Sq::MAX).is_some() {
                brood.strike[i] = Strike::Sword(damage);
                struck = true;
                break;
            }
        }
    }
    struck
}
}
ovl! {
/// The larvae's attack and body cylinders (15 by 30, shifted 10) against Link: the push, the shield's bounce, the touch.
pub(crate) fn larva_contacts(brood: &mut Brood, frame: Frame, player: &mut Player, guard: &mut Guard, hurt: &mut Hurt) {
    for i in 0..3 {
        let Some(larva) = brood.larvae[i].as_ref() else { continue };
        if !larva.at_active { continue }
        let c = [larva.pos[0].trunc(), larva.pos[1].trunc(), larva.pos[2].trunc()];
        let origin = c;
        if let Some(body) = frame.body {
            if body.oc && !body.immovable {
                if let Some((overlap, distance)) = cylinder_overlap(&body, c, 15, 30, 10) {
                    let dx = W::units(body.bottom[0] - c[0]);
                    let dz = W::units(body.bottom[2] - c[2]);
                    let push = if distance >= W(2) {
                        [crate::wdiv::mul_div(dx.0, overlap.0, distance.0), crate::wdiv::mul_div(dz.0, overlap.0, distance.0)]
                    } else if overlap != W::ZERO { [-overlap.0, 0] } else { [-256, 0] };
                    player.queue_oc_displacement(push);
                }
            }
        }
        let at = [c[0], c[1] + 10, c[2]];
        if let Some(shield) = frame.shield {
            if let Some(point) = cylinder_quad_hit(&shield.vertices, at, W::units(15), W::units(30)) {
                guard.record_hit(ShieldHit::Bounce { shield_matrix_yaw: shield.matrix_yaw, point });
                // Player_UpdateShieldCollider registers both AC and AT.
                brood.at_hit[i] = true;
                // brood_tick already took this larva's previous hit. The next
                // sword pass can still replace this contact before the update.
                brood.strike[i] = Strike::Shield;
                continue;
            }
        }
        if frame.body_ac_enabled {
            if let Some(body) = frame.body {
                if cylinder_overlap(&body, c, 15, 30, 10).is_some() {
                    hurt.record_hit(origin, 8);
                    brood.at_hit[i] = true;
                }
            }
        }
    }
}
}
ovl! {
/// Whether Link's body cylinder and a cylinder overlap in the ground plane and in height: (overlap, distance).
pub(crate) fn cylinder_overlap(body: &crate::shield_collision::Body, c: [i32; 3], radius: i32, height: i32, shift: i32) -> Option<(W, W)> {
    if radius <= 0 || body.radius <= 0 { return None; }
    let dx = W::units(c[0] - body.bottom[0]);
    let dz = W::units(c[2] - body.bottom[2]);
    let distance = (dx * dx + dz * dz).sqrt();
    let overlap = W::units(radius + i32::from(body.radius)) - distance;
    let bottom = c[1] + shift;
    if overlap < W::ZERO || bottom + height < body.bottom[1] || bottom > body.bottom[1] + i32::from(body.height) { return None; }
    Some((overlap, distance))
}
}
ovl! {
pub(crate) fn egg_receipt_add(i: usize) { unsafe { crate::gohma_world::OOT_EGG_STATE[i] = crate::gohma_world::OOT_EGG_STATE[i].wrapping_add(1); } }
}
ovl! {
/// `EnGoma_Init` of every placed egg of the room (params 6 to 9; `Larva::placed`), each bound in the pool as an enemy, built where it
/// lives in `memory`. Nothing is published unless all of them fit.
pub(crate) fn eggs_init(slot: &mut Option<&'static mut Eggs>, memory: &'static mut [u32], pool: &mut ActorSystem, placements: &Oact<'_>, room: u8, seed: u32) {
    *slot = None;
    if memory.len() * 4 < core::mem::size_of::<Eggs>() || memory.as_ptr() as usize % 4 != 0 { return; }
    let ptr = memory.as_mut_ptr().cast::<Eggs>();
    let none = ActorOwner { profile: 0, slot: 0, generation: 0 };
    // SAFETY: the words are word aligned and large enough (checked above), owned by the room kit; `Eggs` holds no destructor.
    unsafe {
        Brood::init_at(core::ptr::addr_of_mut!((*ptr).brood), [none; 3]);
        core::ptr::addr_of_mut!((*ptr).rand).write(seed ^ 0x6060);
        core::ptr::addr_of_mut!((*ptr).room).write(room);
        core::ptr::addr_of_mut!((*ptr).taken).write(0);
    }
    // SAFETY: fully initialised above.
    let eggs = unsafe { &mut *ptr };
    let mut count = 0;
    for &entry in placements.entries().iter().filter(|e| e.id == crate::gohma_world::EGG_ACTOR_ID) {
        if count == 3 { break; }
        let pos = entry.pos().map(W::units);
        let Some(larva) = Larva::placed(entry.params, pos, entry.rot_y, eggs.rand ^ (count as u32) << 8) else { continue };
        let Some(owner) = pool.bind_native_enemy(entry, room) else { continue };
        eggs.brood.larvae[count] = Some(larva);
        eggs.brood.owners[count] = owner;
        count += 1;
    }
    unsafe { crate::gohma_world::OOT_EGG_STATE = [0; 8]; }
    eggs_publish(eggs);
    *slot = Some(eggs);
}
}
ovl! {
/// `EnGoma_Destroy` of the eggs and larvae still there at a room or scene change: their pool slots go.
pub(crate) fn eggs_destroy(slot: &mut Option<&'static mut Eggs>, pool: &mut ActorSystem) {
    if let Some(eggs) = slot.take() {
        for i in 0..3 {
            if eggs.brood.larvae[i].take().is_some() { let _ = pool.release_native_enemy_after_destroy(eggs.brood.owners[i]); }
        }
    }
}
}
ovl! {
/// One `EnGoma_Update` of every placed egg and larva and the actor system's work around it: the item hit table's last pass, the
/// kills (`Actor_Kill`, and Actor_UpdateAll's room clear once no enemy is left), the AC cylinders for the next pass and the drop.
pub(crate) fn eggs_tick(eggs: &mut Eggs, pool: &mut ActorSystem, col: Option<&Col<'_>>, link: &Player, model: &Skm<'_>, melee: bool, hits: &mut ItemHits,
    flags: &mut ActiveSceneFlags) -> crate::gohma_world::Out {
    let mut out = crate::gohma_world::Out::default();
    let taken = brood_take_hits(&mut eggs.brood, hits);
    eggs.taken = eggs.taken.wrapping_add(taken);
    eggs.rand = psx_fx::NrLcg::step(eggs.rand);
    let ticked = brood_tick(&mut eggs.brood, &mut eggs.rand, col, link, model, melee, false);
    for i in 0..3 {
        if ticked.killed >> i & 1 == 0 { continue; }
        let owner = eggs.brood.owners[i];
        if pool.kill_native_enemy(owner) { let _ = pool.release_native_enemy_after_destroy(owner); }
        egg_receipt_add(2);
    }
    if ticked.killed != 0 && pool.category_empty(5) { let _ = flags.set_temp_clear(eggs.room, true); }
    brood_register(&eggs.brood, hits, melee);
    if let Some(at) = ticked.drop {
        out.drop = Some((at.map(W::trunc), ((goma_rand(&mut eggs.rand).0 * 16) >> 12) as u8));
        egg_receipt_add(4);
    }
    eggs_publish(eggs);
    out
}
}
ovl! {
pub(crate) fn eggs_publish(eggs: &Eggs) {
    let shells = eggs.brood.larvae.iter().flatten().filter(|l| l.egg).count() as i32;
    let out = eggs.brood.larvae.iter().flatten().filter(|l| !l.egg).count() as i32;
    unsafe {
        crate::gohma_world::OOT_EGG_STATE[0] = shells;
        crate::gohma_world::OOT_EGG_STATE[1] = out;
        crate::gohma_world::OOT_EGG_STATE[3] = i32::from(eggs.taken);
        crate::gohma_world::OOT_EGG_STATE[7] = eggs.brood.larvae.iter().flatten().next().map_or(0, |l| l.pos[1].trunc());
    }
}
}

/// What the main loop asks of the placed eggs of a Deku Tree room (`main.rs` `construct_eggs` and the eggs' tick, sword, contact and draw passes).
pub enum EggsOp<'a, 'b> {
    /// Build the placed eggs of Deku Tree room `room` (En_Goma params 6 to 9 of `placements`, each bound in the pool) into `memory`.
    Init { slot: &'a mut Option<&'static mut Eggs>, memory: &'static mut [u32], pool: &'a mut ActorSystem, placements: &'a Oact<'b>,
        room: u8, seed: u32 },
    /// One tick of the eggs and their larvae (`model` the larva skeleton); `melee`: Link's blade is out.
    Tick { eggs: &'a mut Eggs, pool: &'a mut ActorSystem, col: Option<&'a Col<'b>>, link: &'a Player, model: &'a Skm<'b>, melee: bool,
        hits: &'a mut ItemHits, flags: &'a mut ActiveSceneFlags },
    /// The eggs, larvae and fragments with the texture slots of the larva, the egg and the fragment.
    Draw { eggs: &'a Eggs, pose: &'a mut Pose, camera: &'a Mat3I16, camera_t: [i32; 3], larva: Option<&'a Skm<'b>>, egg: Option<&'a Prm<'b>>,
        fragment: Option<&'a Prm<'b>>, slots: [&'a [crate::vram::TexSlot]; 3] },
    /// The blade quads of this tick against the larvae; `alive` when one struck.
    Sword { eggs: &'a mut Eggs, quads: &'a [Option<Quad>; 2] },
    Contacts { eggs: &'a mut Eggs, frame: Frame, player: &'a mut Player, guard: &'a mut Guard, hurt: &'a mut Hurt },
    Destroy { slot: &'a mut Option<&'static mut Eggs>, pool: &'a mut ActorSystem },
}

ovl! {
/// The Eggs owner's one root (`scene_actors/eggs.rs`).
pub fn eggs_run(op: EggsOp<'_, '_>) -> crate::gohma_world::Out {
    let mut out = crate::gohma_world::Out::default();
    match op {
        EggsOp::Init { slot, memory, pool, placements, room, seed } => eggs_init(slot, memory, pool, placements, room, seed),
        EggsOp::Tick { eggs, pool, col, link, model, melee, hits, flags } => out = eggs_tick(eggs, pool, col, link, model, melee, hits, flags),
        EggsOp::Draw { eggs, pose, camera, camera_t, larva, egg, fragment, slots } =>
            draw_brood(&eggs.brood, larva, egg, fragment, slots, pose, camera, camera_t),
        EggsOp::Sword { eggs, quads } => {
            out.alive = brood_sword(&mut eggs.brood, quads, crate::sword::sword_damage(ActorSystem::active_blade_flags()));
            if out.alive { egg_receipt_add(5); }
        }
        EggsOp::Contacts { eggs, frame, player, guard, hurt } => {
            larva_contacts(&mut eggs.brood, frame, player, guard, hurt);
            if eggs.brood.at_hit.iter().any(|&h| h) { egg_receipt_add(6); }
        }
        EggsOp::Destroy { slot, pool } => eggs_destroy(slot, pool),
    }
    out
}
}
}
