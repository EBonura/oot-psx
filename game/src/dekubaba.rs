//! Original En_Dekubaba (0x0055), the Deku Baba and the Big Deku Baba of the Deku Tree, in fixed point.
//!
//! The action functions are `z_en_dekubaba.c` (Wait, Grow, Retract, DecideLunge, Lunge, PrepareLunge,
//! PullBack, Recover, Hit, StunnedVertical, Sway, PrunedSomersault, ShrinkDie, DeadStickDrop) and
//! `EnDekubaba_UpdateDamage`. Lengths are Q8 ([`W`]), scalars Q12 ([`S`]), angles s16 binang, the actor
//! scale is held in millionths (0.01 is 10000) like `karebaba.rs`. SkelAnime frames are Q12 and its
//! morph weight a Q12 fraction; the sine is the libultra table (`nf::sin_q15`).
//!
//! This file knows nothing about the engine: the owner supplies the per-tick [`Context`] (distances and
//! yaws the actor system computes before the callback) and receives [`Events`] (sounds, drops, the
//! category move, the kill). The animation clips come through [`Clips`], the colliders are the seven
//! sphere records the world keeps current.
use crate::{actors::Entry, dyna_owners::ActorOwner, nf::{self, S, W}, skel_anim::{product_not_negative, product_positive}};
use psx_math::Wide;

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

/// `gDekuBabaFastChompAnim` (116 frames) and `gDekuBabaPauseChompAnim` (24 frames).
pub const FAST: u8 = 0;
pub const PAUSE: u8 = 1;
/// The actor id.
pub const ACTOR_ID: u16 = 0x0055;
pub const MAX_PLACED: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Action {
    Wait, Grow, Retract, DecideLunge, PrepareLunge, Lunge, PullBack, Recover, Hit,
    StunnedVertical, Sway, PrunedSomersault, ShrinkDie, DeadStickDrop,
}

// SkelAnime of the 24 value joint table (root translation and seven limbs), linked into this owner.
crate::skel_anim!(".overlay.oot_dungeon.text", 24);

// ---- the damage table (z_en_dekubaba.c sDekuBabaDamageTable / sBigDekuBabaDamageTable) ----

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Reaction { None = 0, Nut = 1, Fire = 2, Boomerang = 14, Sword = 15 }
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Damage { pub amount: u8, pub reaction: Reaction }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase { Other, PullBack, StunnedVertical, Hit }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Transition { Hit(u8), Sway, PrunedSomersault }
#[derive(Clone, Copy)]
pub struct Decision { pub health: u8, pub transition: Transition }

#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.rodata")]
static TABLE: [u8; 32] = [
    0x10, 0x02, 0x01, 0x02, 0xe2, 0x02, 0x02, 0x02,
    0xf1, 0xf2, 0xf4, 0x24, 0x02, 0x02, 0x02, 0x02,
    0x02, 0x24, 0x00, 0x00, 0x00, 0x00, 0xf1, 0xf4,
    0xf2, 0xf2, 0xf8, 0xf4, 0x00, 0x00, 0x04, 0x00,
];
ovl! {
/// The table entry of the highest damage-flag bit `index`. Child Link: the Master jump slash entry is 4.
pub fn lookup(index: u8, big: bool) -> Option<Damage> {
    let mut packed = *TABLE.get(usize::from(index))?;
    if index == 7 && big { packed = 0x10; }
    if index == 27 { packed = 0x04; }
    let reaction = match packed >> 4 {
        1 => Reaction::Nut, 2 => Reaction::Fire, 14 => Reaction::Boomerang, 15 => Reaction::Sword, _ => Reaction::None,
    };
    Some(Damage { amount: packed & 15, reaction })
}
}
ovl! {
/// `EnDekubaba_UpdateDamage` for an AC hit: what the damage does in `phase`.
pub fn accepted_hit(health: u8, phase: Phase, hard: bool, damage: Damage) -> Option<Decision> {
    if hard || (damage.amount == 0 && damage.reaction == Reaction::None) { return None; }
    let mut hp = i16::from(health) - i16::from(damage.amount);
    let transition = if phase != Phase::StunnedVertical {
        if damage.reaction == Reaction::Boomerang || damage.reaction == Reaction::Nut {
            if damage.reaction == Reaction::Boomerang { hp = i16::from(health); }
            Transition::Hit(2)
        } else if phase == Phase::PullBack {
            if hp <= 0 { hp = 1; }
            Transition::Hit(1)
        } else {
            Transition::Hit(0)
        }
    } else if damage.reaction == Reaction::Boomerang || damage.reaction == Reaction::Sword {
        if hp > 0 { Transition::Sway } else { Transition::PrunedSomersault }
    } else if damage.reaction != Reaction::Nut {
        Transition::Hit(0)
    } else {
        return None;
    };
    Some(Decision { health: hp.max(0) as u8, transition })
}
}
ovl! {
/// The damage of the AC hit the sword registered on the elements: the flags of each element give the table
/// index (their highest bit), damage sums over the elements and the last element's reaction wins
/// (CollisionCheck_ApplyDamageJntSph).
pub fn aggregate(flags: &[u32; 7], big: bool) -> Option<Damage> {
    let mut amount = 0u8;
    let mut reaction = Reaction::None;
    let mut hit = false;
    for &f in flags.iter().filter(|&&f| f != 0) {
        let damage = lookup((31 - f.leading_zeros()) as u8, big)?;
        hit = true;
        reaction = damage.reaction;
        amount = amount.wrapping_add(damage.amount);
    }
    hit.then_some(Damage { amount, reaction })
}
}

// ---- state ----

#[derive(Clone, Copy)]
pub struct Sphere { pub center: [i16; 3], pub radius: i16, pub ac: bool, pub oc: bool }

/// Everything the actor system computes before the actor's callback.
#[derive(Clone, Copy, Default)]
pub struct Context {
    /// `xzDistToPlayer` (from the actor position), `Math_Vec3f_DistXZ(&home, &player)` and `yDistToPlayer`.
    pub distance: W,
    pub home_distance: W,
    pub y_distance: W,
    /// `Math_Vec3f_Yaw(&home, &player)` and `yawTowardsPlayer`.
    pub home_yaw: i16,
    pub player_yaw: i16,
    /// The previous background check: `BGCHECKFLAG_GROUND_TOUCH`, `BGCHECKFLAG_WALL`; `Actor_HasParent`.
    pub ground_touch: bool,
    pub wall: bool,
    pub parent: bool,
}

/// What the tick asks the owner to do. Sound ids are the original `NA_SE_*` values (enemy bank).
#[derive(Clone, Copy, Default)]
pub struct Events {
    pub sounds: [u16; 3],
    pub sound_count: u8,
    pub finishing_blow: bool,
    /// `Actor_ChangeCategory(ACTORCAT_MISC)`.
    pub to_misc: bool,
    /// `Actor_OfferGetItemNearby(GI_DEKU_STICKS_1)` this tick.
    pub offer_stick: bool,
    /// Deku Nuts dropped at the position of the head this tick (`Item_DropCollectible(ITEM00_NUTS)`).
    pub nuts: u8,
    pub kill: bool,
}
pub const SFX_GROW: u16 = 0x39E2;
pub const SFX_DEKU_MOUTH: u16 = 0x385C;
pub const SFX_DEKU_ATTACK: u16 = 0x385D;
pub const SFX_DEKU_DAMAGE: u16 = 0x385E;
pub const SFX_DEKU_DEAD: u16 = 0x385F;
pub const SFX_JR_MOUTH: u16 = 0x3860;
pub const SFX_JR_ATTACK: u16 = 0x3861;
pub const SFX_JR_DEAD: u16 = 0x3862;
pub const SFX_SCRAPE: u16 = 0x3863;
pub const SFX_GROUND: u16 = 0x387B;
pub const SFX_FREEZE: u16 = 0x389E;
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
    /// 1.0 or 2.5, and the same in millionths of the base 0.01 scale.
    pub size: S,
    size_m: i32,
    pub home: [W; 3],
    pub pos: [W; 3],
    pub focus: [W; 3],
    /// The placement yaw (`home.rot.y`) and the actor's `shape.rot` (x is the head pitch).
    pub home_yaw: i16,
    pub yaw: i16,
    pub pitch: i16,
    pub roll: i16,
    pub stem: [i16; 3],
    /// Actor scale in millionths.
    pub scale: i32,
    pub timer: i16,
    sway: i16,
    pub health: u8,
    /// `colMaterial == COL_MATERIAL_HARD` and the collider's `AC_ON`.
    pub hard: bool,
    pub ac_on: bool,
    pub speed: S,
    pub velocity_y: S,
    pub move_yaw: i16,
    pub anim: Anim,
    pub spheres: [Sphere; 7],
    /// `ACTOR_FLAG_ATTENTION_ENABLED | HOSTILE`, and whether update/draw culling is disabled (pruned head).
    pub attention: bool,
    pub color_timer: u8,
    pub color_blue: bool,
    /// The collider's `AT_HIT` flag from the last registration, and the AC flags per element (0 none).
    pub at_hit: bool,
    pub pending: [u32; 7],
    pub killed: bool,
}

// The overlay is size-bound (see docs/deku-tree-enemies.md): the small fixed-point primitives are out-of-line
// functions shared by every call site instead of being expanded at each of them.
crate::decomp_trig!(pub, ".overlay.oot_dungeon.text");
/// `length * Q15` and `length * scalar`, out of line.
pub trait Fx {
    fn q15(self, v: i32) -> W;
    fn by(self, s: S) -> W;
}
impl Fx for W {
    ovl! {
    fn q15(self, v: i32) -> W { self.mul_q15(v) }
    }
    ovl! {
    fn by(self, s: S) -> W { self * s }
    }
}

/// `Math_ScaledStepToS`.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
fn step(value: &mut i16, target: i16, amount: i16) -> bool {
    crate::fixed::scaled_step_to_s(value, target, amount)
}
ovl! {
/// `Math_ApproachS`.
fn approach(value: &mut i16, target: i16, scale: i16, amount: i16) {
    let diff = target.wrapping_sub(*value) / scale;
    *value = value.wrapping_add(diff.clamp(-amount, amount));
}
}
ovl! {
/// `Math_SmoothStepToS` (returns the difference it started from).
fn smooth(value: &mut i16, target: i16, scale: i16, amount: i16, minimum: i16) -> i16 {
    let diff = target.wrapping_sub(*value);
    if *value != target {
        let size = diff / scale;
        if size > minimum || size < -minimum {
            *value = value.wrapping_add(size.clamp(-amount, amount));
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
ovl! {
/// `Math_StepToF` on a length.
fn step_w(value: &mut W, target: W, amount: W) -> bool {
    let mut amount = amount;
    if amount != W::ZERO {
        if target < *value { amount = -amount; }
        *value += amount;
        if product_not_negative((*value - target).0, amount.0) {
            *value = target;
            return true;
        }
    } else if *value == target {
        return true;
    }
    false
}
}

impl State {
    ovl! {
    /// `EnDekubaba_Init` (params 0 small, 1 big) followed by its `SetupWait`.
    pub fn new(owner: ActorOwner, entry: Entry) -> Option<Self> {
        if owner.profile != ACTOR_ID || owner.generation == 0 || entry.id != ACTOR_ID || entry.params > 1 { return None; }
        let big = entry.params == 1;
        let (size, size_m) = if big { (S(10240), 25000) } else { (S::ONE, 10000) };
        let home = entry.pos().map(W::units);
        let mut state = Self {
            owner, action: Action::Wait, big, size, size_m, home, pos: home, focus: home,
            home_yaw: entry.rot_y, yaw: entry.rot_y, pitch: 0, roll: 0, stem: [0; 3], scale: 0, timer: 0, sway: 0,
            health: if big { 4 } else { 2 }, hard: true, ac_on: true, speed: S::ZERO, velocity_y: S::ZERO,
            move_yaw: entry.rot_y, anim: Anim::empty(),
            spheres: core::array::from_fn(|i| Sphere { center: [0; 3],
                radius: ((if i == 0 { 15 } else { 8 }) * if big { 5 } else { 2 }) as i16 / 2, ac: i == 0, oc: i < 2 }),
            attention: true, color_timer: 0, color_blue: false, at_hit: false, pending: [0; 7], killed: false,
        };
        state.setup_wait();
        state.timer = 0;
        Some(state)
    }
    }
    ovl! {
    /// The animation of the placed actor (frame 0 of the fast chomp, looping), once a model is known.
    pub fn start<C: Clips>(&mut self, c: &C) -> Option<()> {
        self.anim.change(c, FAST, S::ONE, S::ZERO, S::int(115), true, 0)
    }
    }
    ovl! {
    fn setup_wait(&mut self) {
        self.action = Action::Wait;
        self.pitch = -0x4000;
        self.stem = [self.pitch; 3];
        self.pos = [self.home[0], self.home[1] + W::units(14).by(self.size), self.home[2]];
        self.scale = self.size_m / 2;
        self.hard = true;
        self.timer = 45;
        let center = [self.pos[0].trunc() as i16, (self.pos[1].trunc() as i16).wrapping_sub(7), self.pos[2].trunc() as i16];
        for sphere in &mut self.spheres[1..] { sphere.center = center; }
    }
    }
    ovl! {
    fn setup_grow<C: Clips>(&mut self, c: &C, e: &mut Events) -> Option<()> {
        self.anim.change(c, FAST, S::of(115, 15), S::ZERO, S::int(115), false, 0)?;
        self.timer = 15;
        for sphere in &mut self.spheres[2..] { sphere.oc = true; }
        self.hard = false;
        self.action = Action::Grow;
        e.sound(SFX_GROW);
        Some(())
    }
    }
    ovl! {
    fn setup_retract<C: Clips>(&mut self, c: &C) -> Option<()> {
        self.anim.change(c, FAST, S::ratio(-3, 2), S::int(115), S::ZERO, false, -3)?;
        self.timer = 15;
        for sphere in &mut self.spheres[2..] { sphere.oc = false; }
        self.action = Action::Retract;
        Some(())
    }
    }
    ovl! {
    fn setup_decide<C: Clips>(&mut self, c: &C) -> Option<()> {
        self.timer = 230;
        self.anim.change(c, FAST, S::ONE, S::ZERO, S::int(115), true, -3)?;
        self.action = Action::DecideLunge;
        Some(())
    }
    }
    ovl! {
    fn setup_prepare(&mut self) {
        self.timer = 8;
        self.anim.speed = S::ZERO;
        self.action = Action::PrepareLunge;
    }
    }
    ovl! {
    fn setup_lunge<C: Clips>(&mut self, c: &C) -> Option<()> {
        self.anim.change(c, PAUSE, S::ONE, S::ZERO, S::int(23), false, 0)?;
        self.timer = 0;
        self.action = Action::Lunge;
        Some(())
    }
    }
    ovl! {
    fn setup_pull_back<C: Clips>(&mut self, c: &C) -> Option<()> {
        self.anim.change(c, PAUSE, S::ONE, S::int(15), S::int(23), false, -3)?;
        self.timer = 0;
        self.action = Action::PullBack;
        Some(())
    }
    }
    ovl! {
    fn setup_recover(&mut self) {
        self.timer = 9;
        self.ac_on = true;
        self.anim.speed = -S::ONE;
        self.action = Action::Recover;
    }
    }
    ovl! {
    fn setup_hit<C: Clips>(&mut self, c: &C, kind: u8) -> Option<()> {
        self.anim.change(c, PAUSE, S::ONE, S::ZERO, S::int(23), false, -5)?;
        self.timer = i16::from(kind);
        self.ac_on = false;
        self.scale = self.size_m;
        self.color_blue = kind == 2;
        self.color_timer = if kind == 2 { 62 } else { 42 };
        self.action = Action::Hit;
        Some(())
    }
    }
    ovl! {
    fn setup_pruned(&mut self) {
        self.timer = 0;
        self.anim.speed = S::ZERO;
        self.velocity_y = S::int(4);
        self.move_yaw = self.yaw.wrapping_add(i16::MIN);
        self.ac_on = false;
        self.speed = self.size * S::int(3);
        self.action = Action::PrunedSomersault;
    }
    }
    ovl! {
    fn setup_shrink<C: Clips>(&mut self, c: &C) -> Option<()> {
        self.anim.change(c, FAST, S::ratio(-3, 2), S::int(115), S::ZERO, false, -3)?;
        self.ac_on = false;
        self.action = Action::ShrinkDie;
        Some(())
    }
    }
    ovl! {
    fn setup_stunned<C: Clips>(&mut self, c: &C) -> Option<()> {
        for sphere in &mut self.spheres[1..] { sphere.ac = true; }
        if self.timer == 1 {
            self.anim.change(c, FAST, S::int(4), S::ZERO, S::int(115), true, -3)?;
            self.timer = 40;
        } else {
            self.anim.change(c, FAST, S::ZERO, S::ZERO, S::int(115), true, -3)?;
            self.timer = 60;
        }
        self.pos = [self.home[0], self.home[1] + W::units(60).by(self.size), self.home[2]];
        self.action = Action::StunnedVertical;
        Some(())
    }
    }
    ovl! {
    fn setup_sway(&mut self) {
        self.sway = -0x6000;
        self.stem[2] = -0x5000;
        self.stem[1] = -0x4800;
        for sphere in &mut self.spheres[1..] { sphere.ac = false; }
        self.color_blue = false;
        self.color_timer = 35;
        self.ac_on = false;
        self.action = Action::Sway;
    }
    }
    ovl! {
    fn setup_stick_drop(&mut self, e: &mut Events) {
        self.scale = 30000;
        self.pitch = self.pitch.wrapping_sub(0x4000);
        self.velocity_y = S::ZERO;
        self.timer = 200;
        self.action = Action::DeadStickDrop;
        e.to_misc = true;
    }
    }

    ovl! {
    /// The `AC_ON` / damage part of `EnDekubaba_Update` for one registered sword hit.
    fn apply_damage<C: Clips>(&mut self, c: &C, d: Decision, e: &mut Events) -> Option<()> {
        match d.transition {
            Transition::Hit(kind) => self.setup_hit(c, kind)?,
            Transition::Sway => self.setup_sway(),
            Transition::PrunedSomersault => self.setup_pruned(),
        }
        self.health = d.health;
        if self.health != 0 {
            e.sound(if self.timer == 2 { SFX_FREEZE } else { SFX_DEKU_DAMAGE });
        } else {
            e.finishing_blow = true;
            e.sound(if self.big { SFX_DEKU_DEAD } else { SFX_JR_DEAD });
        }
        Some(())
    }
    }
    ovl! {
    fn phase(&self) -> Phase {
        match self.action {
            Action::PullBack => Phase::PullBack,
            Action::StunnedVertical => Phase::StunnedVertical,
            Action::Hit => Phase::Hit,
            _ => Phase::Other,
        }
    }
    }
    ovl! {
    /// `EnDekubaba_UpdateHeadPosition`.
    fn head_position(&mut self) {
        let horizontal = W::units(20).q15(cos(self.stem[0]) + cos(self.stem[1]) + cos(self.stem[2])).by(self.size);
        let vertical = W::units(20).q15(sin(self.stem[0]) + sin(self.stem[1]) + sin(self.stem[2])).by(self.size);
        self.pos = [self.home[0] + horizontal.q15(sin(self.yaw)), self.home[1] - vertical,
            self.home[2] + horizontal.q15(cos(self.yaw))];
    }
    }
    ovl! {
    /// The head's place while growing or retracting: `vertical` above home and `horizontal` along the yaw.
    fn move_head(&mut self, horizontal: W, vertical: W) {
        let h = horizontal.by(self.size);
        self.pos = [self.home[0] + h.q15(sin(self.yaw)), self.home[1] + vertical.by(self.size),
            self.home[2] + h.q15(cos(self.yaw))];
    }
    }
    ovl! {
    /// The stem pose of Grow / Retract by head pitch band; returns the horizontal distance of the head.
    fn stem_pose(&mut self, vertical: W, growing: bool) -> W {
        let (a0, a1, a2, a3): (i16, i16, i16, i16);
        if self.pitch < -0x38E3 {
            return W::ZERO;
        } else if self.pitch < -0x238E {
            step(&mut self.stem[0], if growing { -0x5555 } else { -0x4000 }, if growing { 0x38E } else { 0x555 });
            return W::units(20).q15(cos(self.stem[0]));
        } else if self.pitch < -0xE38 {
            (a0, a1, a2, a3) = (if growing { -0xAAA } else { -0x5555 }, if growing { -0x5555 } else { -0x4000 },
                if growing { -0x5555 } else { -0x4000 }, 0);
        } else {
            (a0, a1, a2, a3) = (if growing { -0xAAA } else { -0x5555 }, if growing { -0x31C7 } else { -0x5555 },
                if growing { -0x5555 } else { -0x4000 }, 1);
        }
        let (r0, r1, r2) = if growing { (0x38E, if a3 == 0 { 0x38E } else { 0x222 }, 0x222) }
            else { (0x555, if a3 == 0 { 0x555 } else { 0x333 }, 0x333) };
        step(&mut self.stem[0], a0, r0);
        step(&mut self.stem[1], a1, r1);
        step(&mut self.stem[2], a2, r2);
        // 20 (cos0 + cos1) + (v - 20 (-sin0 - sin1)) cos2 / -sin2
        let base = W::units(20).q15(cos(self.stem[0]) + cos(self.stem[1]));
        let lift = vertical + W::units(20).q15(sin(self.stem[0]) + sin(self.stem[1]));
        // A Baba that waited long enough to lunge retracts with this link swinging through level: no angle gives the height there.
        let level = sin(self.stem[2]);
        if level == 0 { return base; }
        base + lift.scale(cos(self.stem[2]), -level)
    }
    }

    ovl! {
    /// `EnDekubaba_Update`: the damage, then the action. The colliders and the movement of the pruned head are
    /// the owner's (see `dekubaba_world.rs`). `None` only when the animation data does not fit.
    pub fn update<C: Clips>(&mut self, c: &C, ctx: Context) -> Option<Events> {
        let mut e = Events::default();
        if self.killed { return Some(e); }
        if core::mem::take(&mut self.at_hit) { self.setup_recover(); }
        // EnDekubaba_UpdateDamage
        let pending = core::mem::replace(&mut self.pending, [0; 7]);
        if pending.iter().any(|&f| f != 0) {
            let hit = aggregate(&pending, self.big)?;
            if let Some(d) = accepted_hit(self.health, self.phase(), self.hard, hit) {
                self.apply_damage(c, d, &mut e)?;
            }
        }
        let size = self.size;
        match self.action {
            Action::Wait => {
                if self.timer != 0 { self.timer -= 1; }
                self.pos = [self.home[0], self.home[1] + W::units(14).by(size), self.home[2]];
                if self.timer == 0 && ctx.distance < W::units(200).by(size) && ctx.y_distance.abs() < W::units(30).by(size) {
                    self.setup_grow(c, &mut e)?;
                }
            }
            Action::Grow => {
                if self.timer != 0 { self.timer -= 1; }
                self.anim.advance(c)?;
                let t = i32::from(self.timer);
                self.scale = self.size_m * (30 - t) / 30;
                step(&mut self.pitch, 0x1800, 0x800);
                // sinf(min((15 - t) / 15, 0.7) * pi) * 32 + 14
                let angle = ((15 - t) * 32768 / 15).min(22937) as i16;
                let vertical = W::units(32).q15(sin(angle)) + W::units(14);
                let horizontal = self.stem_pose(vertical, true);
                if self.timer < 10 { approach(&mut self.yaw, ctx.home_yaw, 2, 0xE38); }
                self.move_head(horizontal, vertical);
                self.leaves(self.home, 1);
                if self.timer == 0 {
                    if ctx.home_distance < W::units(240).by(size) { self.setup_prepare(); } else { self.setup_retract(c)?; }
                }
            }
            Action::Retract => {
                if self.timer != 0 { self.timer -= 1; }
                self.anim.advance(c)?;
                let t = i32::from(self.timer);
                self.scale = self.size_m * (15 + t) / 30;
                step(&mut self.pitch, -0x4000, 0x300);
                // sinf(min(t * 0.033, 0.7) * pi) * 32 + 14
                let angle = (t * 1081).min(22937) as i16;
                let vertical = W::units(32).q15(sin(angle)) + W::units(14);
                let horizontal = self.stem_pose(vertical, false);
                self.move_head(horizontal, vertical);
                self.leaves(self.home, 1);
                if self.timer == 0 { self.setup_wait(); }
            }
            Action::DecideLunge => {
                self.anim.advance(c)?;
                if self.anim.on_frame(0) || self.anim.on_frame(12) { e.sound(self.mouth_sound()); }
                if self.timer != 0 { self.timer -= 1; }
                approach(&mut self.yaw, ctx.home_yaw, 2, (self.timer % 5) * 0x222);
                if self.timer < 10 {
                    self.stem[0] = self.stem[0].wrapping_add(0x16C);
                    self.stem[1] = self.stem[1].wrapping_add(0x16C);
                    self.stem[2] = self.stem[2].wrapping_add(0xB6);
                    self.pitch = self.pitch.wrapping_add(0x222);
                } else if self.timer < 20 {
                    self.stem[0] = self.stem[0].wrapping_sub(0x16C);
                    self.stem[1] = self.stem[1].wrapping_add(0x111);
                    self.pitch = self.pitch.wrapping_add(0x16C);
                } else if self.timer < 30 {
                    self.stem[1] = self.stem[1].wrapping_sub(0x111);
                    self.pitch = self.pitch.wrapping_sub(0xB6);
                } else {
                    self.stem[1] = self.stem[1].wrapping_sub(0xB6);
                    self.stem[2] = self.stem[2].wrapping_add(0xB6);
                    self.pitch = self.pitch.wrapping_sub(0x16C);
                }
                self.head_position();
                if W::units(240).by(size) < ctx.home_distance {
                    self.setup_retract(c)?;
                } else if self.timer == 0 || ctx.distance < W::units(80).by(size) {
                    self.setup_prepare();
                }
            }
            Action::PrepareLunge => {
                if self.timer != 0 { self.timer -= 1; }
                smooth(&mut self.pitch, 0x1800, 2, 0xE38, 0x71C);
                approach(&mut self.yaw, ctx.home_yaw, 2, 0xE38);
                step(&mut self.stem[0], 0xAAA, 0x444);
                step(&mut self.stem[1], -0x4718, 0x888);
                step(&mut self.stem[2], -0x6AA4, 0x888);
                if self.timer == 0 { self.setup_lunge(c)?; }
                self.head_position();
            }
            Action::Lunge => {
                self.anim.advance(c)?;
                if self.timer == 0 {
                    if self.anim.on_frame(1) { e.sound(if self.big { SFX_DEKU_ATTACK } else { SFX_JR_ATTACK }); }
                    step(&mut self.pitch, 0, 0x222);
                    let frame10 = (self.anim.frame.0 * 10 / 4096) as i16;
                    let a = step(&mut self.stem[0], -0xE38, frame10 + 0x38E);
                    let b = step(&mut self.stem[1], -0xE38, frame10 + 0x71C);
                    let d = step(&mut self.stem[2], -0xE38, frame10 + 0xE38);
                    if a && b && d {
                        self.anim.change(c, FAST, S::int(4), S::ZERO, S::int(115), true, 0)?;
                        // func_8002829C: a green puff thrown along the head's yaw.
                        let v = 5 * 256;
                        crate::death_fx::dust(self.pos.map(|w| w.0), [(v * sin(self.yaw)) >> 15, 0, (v * cos(self.yaw)) >> 15], [0; 3],
                            [105, 255, 105], [150, 250, 150], 0, 1, ((100 * self.size.0) >> 12) as i16, 10);
                        self.timer = 1;
                        self.ac_on = true;
                    }
                } else if self.timer > 10 {
                    self.setup_pull_back(c)?;
                } else {
                    self.timer += 1;
                    if self.timer >= 4 && i32::from(ctx.player_yaw.wrapping_sub(self.yaw)).abs() >= 0x16C {
                        approach(&mut self.yaw, ctx.player_yaw, 0xF, 0x71C);
                    }
                    if self.anim.on_frame(0) || self.anim.on_frame(12) { e.sound(self.mouth_sound()); }
                }
                self.head_position();
            }
            Action::PullBack => {
                self.anim.advance(c)?;
                match self.timer {
                    0 => {
                        step(&mut self.pitch, -0x93E, 0x38E);
                        step(&mut self.stem[0], -0x888, 0x16C);
                        step(&mut self.stem[1], -0x888, 0x16C);
                        if step(&mut self.stem[2], -0x888, 0x16C) {
                            let (dx, dz) = ((30 * 256 * sin(self.yaw)) >> 15, (30 * 256 * cos(self.yaw)) >> 15);
                            let (dx, dz) = ((dx * self.size.0) >> 12, (dz * self.size.0) >> 12);
                            for i in 0..3 { self.puff([self.home[0].0 + i * dx, self.home[1].0, self.home[2].0 + i * dz], 500, 50, true); }
                            self.timer = 1;
                        }
                    }
                    11 => {
                        step(&mut self.pitch, -0x93E, 0x200);
                        step(&mut self.stem[0], -0xAAA, 0x200);
                        step(&mut self.stem[2], -0x5C71, 0x200);
                        if step(&mut self.stem[1], 0x238C, 0x200) { self.timer = 12; }
                    }
                    18 => {
                        step(&mut self.pitch, 0x2AA8, 0xAAA);
                        if step(&mut self.stem[0], 0x1554, 0x5B0) { self.timer = 25; }
                        step(&mut self.stem[1], -0x38E3, 0xAAA);
                        step(&mut self.stem[2], -0x5C71, 0x2D8);
                    }
                    25 => {
                        step(&mut self.pitch, -0x5550, 0xAAA);
                        if step(&mut self.stem[0], -0x6388, 0x93E) { self.timer = 26; }
                        step(&mut self.stem[1], -0x3FFC, 0x4FA);
                        step(&mut self.stem[2], -0x238C, 0x444);
                    }
                    26 => {
                        step(&mut self.pitch, 0x1800, 0x93E);
                        if step(&mut self.stem[0], -0x1555, 0x71C) { self.timer = 27; }
                        step(&mut self.stem[1], -0x38E3, 0x2D8);
                        step(&mut self.stem[2], -0x5C71, 0x5B0);
                    }
                    27.. => {
                        self.timer += 1;
                        if self.timer > 30 {
                            if ctx.distance < W::units(80).by(size) { self.setup_prepare(); } else { self.setup_decide(c)?; }
                        }
                    }
                    _ => {
                        self.timer += 1;
                        if self.timer == 10 { e.sound(SFX_SCRAPE); }
                        if self.timer >= 12 { step(&mut self.stem[2], -0x5C71, 0x88); }
                    }
                }
                self.head_position();
            }
            Action::Recover => {
                self.anim.advance(c)?;
                if self.timer > 8 {
                    let a = smooth(&mut self.pitch, 0x1800, 1, 0x11C6, 0x71C);
                    let b = smooth(&mut self.stem[0], -0x1555, 1, 0xAAA, 0x71C);
                    let d = smooth(&mut self.stem[1], -0x38E3, 1, 0xE38, 0x71C);
                    let f = smooth(&mut self.stem[2], -0x5C71, 1, 0x11C6, 0x71C);
                    if (a | b | d | f) == 0 { self.timer = 8; }
                } else {
                    if self.timer != 0 { self.timer -= 1; }
                    if self.timer == 0 { self.setup_decide(c)?; }
                }
                self.head_position();
            }
            Action::Hit => {
                self.anim.advance(c)?;
                let a = step(&mut self.pitch, -0x4000, 0xE38);
                let b = step(&mut self.stem[0], -0x4000, 0xE38);
                let d = step(&mut self.stem[1], -0x4000, 0xE38);
                let f = step(&mut self.stem[2], -0x4000, 0xE38);
                if a && b && d && f {
                    if self.health == 0 {
                        self.setup_shrink(c)?;
                    } else {
                        self.ac_on = true;
                        if self.timer == 0 {
                            if ctx.distance < W::units(80).by(size) { self.setup_prepare(); } else { self.setup_recover(); }
                        } else {
                            self.setup_stunned(c)?;
                        }
                    }
                }
                self.head_position();
            }
            Action::StunnedVertical => {
                self.anim.advance(c)?;
                if self.timer != 0 { self.timer -= 1; }
                if self.timer == 0 {
                    for sphere in &mut self.spheres[1..] { sphere.ac = false; }
                    if ctx.distance < W::units(80).by(size) { self.setup_prepare(); } else { self.setup_recover(); }
                }
            }
            Action::Sway => {
                self.anim.advance(c)?;
                let angles = self.stem;
                step(&mut self.pitch, angles[0], 0x71C);
                step(&mut self.stem[0], angles[1], 0x71C);
                step(&mut self.stem[1], angles[2], 0x71C);
                if step(&mut self.stem[2], self.sway, 0x71C) {
                    // -0x4000 - (target + 0x4000) * 0.8
                    self.sway = (-16384 - (i32::from(self.sway.wrapping_add(0x4000)) * 4) / 5) as i16;
                }
                if i32::from(self.sway.wrapping_add(0x4000)).abs() < 0x100 {
                    self.ac_on = true;
                    if ctx.distance < W::units(80).by(size) { self.setup_prepare(); } else { self.setup_recover(); }
                }
                self.head_position();
            }
            Action::PrunedSomersault => {
                self.speed = (self.speed - self.size * S::ratio(1, 10)).max(S::ZERO);
                if self.timer == 0 {
                    step(&mut self.pitch, 0x4800, 0x71C);
                    step(&mut self.stem[0], 0x4800, 0x71C);
                    step(&mut self.stem[1], 0x4800, 0x71C);
                    self.leaves(self.pos, 1);
                    if self.scale > 5000 && (ctx.ground_touch || ctx.wall) {
                        self.leaves(self.pos, 15);
                        self.scale = 0;
                        self.speed = S::ZERO;
                        self.attention = false;
                    }
                    if ctx.ground_touch {
                        e.sound(SFX_GROUND);
                        self.timer = 1;
                    }
                } else if self.timer == 1 {
                    // Four puffs back along the stem, one at the root.
                    let (sp, cp) = (sin(self.pitch), cos(self.pitch));
                    let dy = (20 * 256 * sp) >> 15;
                    let dx = -(((20 * 256 * cp) >> 15) * sin(self.yaw)) >> 15;
                    let dz = -(((20 * 256 * cp) >> 15) * cos(self.yaw)) >> 15;
                    for i in 0..4 { self.puff([self.pos[0].0 + i * dx, self.pos[1].0 + i * dy, self.pos[2].0 + i * dz], 500, 50, false); }
                    self.puff(self.home.map(|w| w.0), 500, 100, true);
                    self.setup_stick_drop(&mut e);
                }
            }
            Action::ShrinkDie => {
                let rise = self.size_w(5);
                step_w(&mut self.pos[1], self.home[1], rise);
                // Math_StepToF(&scale.x, size * 0.1 * 0.01, size * 0.1 * 0.01)
                let unit = self.size_m / 10;
                let mut s = self.scale;
                if s != unit {
                    let amount = if unit < s { -unit } else { unit };
                    s += amount;
                    if product_not_negative(s - unit, amount) { s = unit; }
                }
                let reached = s == unit;
                self.scale = s;
                if reached {
                    self.puff(self.home.map(|w| w.0), 500, 100, true);
                    e.nuts = if self.big { 3 } else { 1 };
                    e.kill = true;
                }
                self.roll = self.roll.wrapping_add(0x1C70);
                self.leaves(self.home, 1);
            }
            Action::DeadStickDrop => {
                if self.timer != 0 { self.timer -= 1; }
                if ctx.parent || self.timer == 0 {
                    e.kill = true;
                } else {
                    e.offer_stick = true;
                }
            }
        }
        if e.kill { self.killed = true; }
        Some(e)
    }
    }
    ovl! {
    fn mouth_sound(&self) -> u16 { if self.big { SFX_DEKU_MOUTH } else { SFX_JR_MOUTH } }
    }
    ovl! {
    /// The actor scale unit (0.01 times the size) in millionths.
    pub fn size_unit(&self) -> i32 { self.size_m }
    }
    ovl! {
    /// `n * size` as a length.
    fn size_w(&self, n: i32) -> W { W::units(n) * self.size }
    }
    ovl! {
    /// `Actor_MoveXZGravity` while pruned (after the action; R_UPDATE_RATE 3 scales the displacement by 1.5).
    pub fn move_pruned(&mut self) {
        if self.action != Action::PrunedSomersault { return; }
        // gravity -0.8, terminal -20
        self.velocity_y = (self.velocity_y - S::ratio(4, 5)).max(S::int(-20));
        let step = (self.speed * S::ratio(3, 2)).to_w();
        self.pos[0] += step.q15(sin(self.move_yaw));
        self.pos[1] += (self.velocity_y * S::ratio(3, 2)).to_w();
        self.pos[2] += step.q15(cos(self.move_yaw));
    }
    }
    ovl! {
    /// `EffectSsHahen_SpawnBurst(play, at, size * 3, 0, size * 12, size * 5, count, HAHEN_OBJECT_DEFAULT, 10, NULL)`.
    fn leaves(&self, at: [W; 3], count: u8) {
        let s = self.size.0;
        crate::death_fx::burst(at.map(|w| w.0), (3 * 256 * s) >> 12, ((12 * s) >> 12) as i16, ((5 * s) >> 12) as i16, count, 10);
    }
    }
    ovl! {
    /// `func_800286CC(play, at, zero, zero, scale * size, step * size)` (the brown puff); `sized` false keeps the numbers as given.
    fn puff(&self, at: [i32; 3], scale: i32, step: i32, sized: bool) {
        let s = if sized { self.size.0 } else { 4096 };
        crate::death_fx::brown(at, ((scale * s) >> 12) as i16, ((step * s) >> 12) as i16);
    }
    }
    ovl! {
    /// Whether the head can be hit by a sword right now (`AC_ON` and a live actor).
    pub fn hittable(&self) -> bool { self.ac_on && !self.killed && self.action != Action::DeadStickDrop }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From about 7 s of waiting to lunge the lowest link rises through level; each retraction after that swings it back through.
    #[test]
    fn a_stem_link_at_level_does_not_stop_the_game() {
        let entry = Entry { id: ACTOR_ID, pos_x: 0, pos_y: 0, pos_z: 0, rot_x: 0, rot_y: 0, rot_z: 0, params: 0 };
        let mut baba = State::new(ActorOwner { profile: ACTOR_ID, slot: 0, generation: 1 }, entry).unwrap();
        for low in -1300..1300 {
            baba.pitch = 0x1800;
            baba.stem = [-0x5555, -0x5555, low];
            let out = baba.stem_pose(W::units(30), false);
            if sin(baba.stem[2]) == 0 {
                assert_eq!(out, W::units(20).q15(cos(baba.stem[0]) + cos(baba.stem[1])));
            }
        }
    }
}
