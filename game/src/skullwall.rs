//! Original En_Sw (0x0095) with params 0, the Skullwalltula of the Deku Tree, in fixed point.
//!
//! The actions are `z_en_sw.c`: the idle roll on the wall (`func_80B0E5E0` with `func_80B0E430`), the fall of a killed one
//! (`func_80B0DB00`) and its burning (`func_80B0DC7C`), with `EnSw_Update`, the damage check (`func_80B0C9F0`) and the
//! collider registration (`func_80B0CBE8`). Lengths are Q8 ([`W`]), scalars Q12 ([`S`]), angles s16 binang, the actor scale
//! is held in millionths (0.02 is 20000). It uses the Skulltula's skeleton and clips (object_st).
//!
//! The lunge at Link (`func_80B0E728`, `E90C`, `E9BC`, `func_80B0DEA8`, `func_80B0E314`) starts only while Link climbs
//! (`PLAYER_STATE1_21`, `Context::climbing`) within 130 units, in front of the wall; it dashes at him (speed 8), stops, rolls back to
//! its home and creeps home. A dash stops on a touch of Link or on one of the four wall probes of `func_80B0DFFC` (one a frame), and
//! keeps to the wall through the snap along its back. The falling body casts a circle shadow and kicks up dust on each bounce and landing. The gold variants are `gold.rs`.
use psx_math::Wide;
use crate::{actors::Entry, collision::{self, Col}, fixed, dyna_owners::ActorOwner, nf::{self, S, W}, skel_anim::product_positive};

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_skullwall.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

pub const ACTOR_ID: u16 = 0x0095;
pub const MAX_PLACED: usize = 3;
/// `object_st_Anim_000304`, the only clip of the idle.
const SWING: u8 = 0;

// SkelAnime of the 90 value joint table (the Skulltula's skeleton), linked into this owner.
crate::skel_anim!(".overlay.oot_skullwall.text", 90);

/// The resident Skulltula skeleton and its packed clips.
impl Clips for crate::skeleton::Skm<'_> {
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_skullwall.text")] // only the Skullwall image calls it
    fn frames(&self, clip: u8) -> Option<i32> {
        if self.num_limbs != 29 { return None; }
        Some(i32::from(self.anims().get(usize::from(clip))?.frame_count))
    }
    fn joints(&self, clip: u8, frame: usize) -> Option<[i16; 90]> {
        self.frame(usize::from(clip), frame)?.try_into().ok()
    }
}

pub const SFX_DAMAGE: u16 = 0x386B;
pub const SFX_GROUND: u16 = 0x387B;
pub const SFX_DEAD: u16 = 0x3885;
pub const SFX_ROLL: u16 = 0x388C;
pub const SFX_DASH: u16 = 0x388D;
pub const SFX_LAUGH: u16 = 0x39F2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Action { Idle, Fall, Burn, Chase, Stop, Return }

/// PLAYER_STATE1_21 gives the spider a target. Waiting for the next step
/// sets PLAYER_STATE2_12 (func_8002DDF4), which also stops an ongoing dash.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Climb {
    #[default]
    Off,
    Moving,
    Still,
}

/// Everything the actor system computes before the actor's callback.
#[derive(Clone, Copy, Default)]
pub struct Context {
    /// Whether the camera is within 380 units of it (the roll sound is only played near).
    pub near: bool,
    /// Link's position (`player->actor.world.pos`) and whether he climbs (`PLAYER_STATE1_21`).
    pub player: [W; 3],
    pub climbing: Climb,
    /// `play->state.frames`, of which `func_80B0DFFC` takes the low two bits to pick the probe of the frame.
    pub frame: u8,
}

/// `EnSw_OverrideLimbDraw`'s points at limb 1, in the actor's model space at its scale 0.02 (whole units): the four probes
/// (`unk_454`, `unk_460`, `unk_46C`, `unk_478`: 1400 or -1400 across, -2600 or -1600 down, -800 or 0 into the wall) and the snap's
/// point behind it (`unk_484`, 600 into the wall). Limb 1's override runs before the limb's own transform, so these are the actor's
/// matrix alone: its position, `shape.rot` (Y, X, Z) and its scale.
const PROBES: [[i32; 3]; 4] = [[28, -52, -16], [28, -32, 0], [-28, -52, -16], [-28, -32, 0]];
const SNAP_BACK: i32 = 12;

/// What the tick asks the owner to do. Sound ids are the original `NA_SE_*` values.
#[derive(Clone, Copy, Default)]
pub struct Events {
    pub sounds: [u16; 3],
    pub sound_count: u8,
    pub finishing_blow: bool,
    /// `Item_DropCollectibleRandom(TABLE_3)` at the position, and the kill.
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
    pub pos: [W; 3],
    pub home: [W; 3],
    pub rot: [i16; 3],
    pub shape: [i16; 3],
    pub vel_y: S,
    gravity: S,
    roll_target: i16,
    /// `unk_388` pause, `unk_440` sound timer, `unk_390` touch cooldown, `unk_392` invulnerability, `unk_38A` bounces left,
    /// `unk_394` burn ticks.
    pause: i16,
    /// `unk_442`: the laugh timer of the lunge; `unk_448`: its target; `wallYaw`; `speed`; Link's body overlapped the sphere in the last frame's check (`OC1_HIT`, read and cleared by the next update).
    laugh: i16,
    target: [W; 3],
    wall_yaw: i16,
    speed: S,
    pub oc_touch: bool,
    sfx: i16,
    cooldown: i16,
    invuln: i16,
    bounces: i16,
    burn: i16,
    pub health: u8,
    pub attention: bool,
    pub anim: Anim,
    pub color_timer: u8,
    /// The colliders registered this tick (the one sphere: AT, AC, OC) and what the collision pass found.
    pub at: bool,
    pub ac: bool,
    pub pending_ac: bool,
    pub pending_at: bool,
    /// Floor under the falling body in scene units. No shadow while on the wall or over a void.
    floor: i16,
    pub killed: bool,
    seed: u32,
}

crate::decomp_trig!(pub, ".overlay.oot_skullwall.text");
ovl! {
/// `Math_Vec3f_DistXYZ`.
pub fn distance(a: [W; 3], b: [W; 3]) -> W {
    let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}
}
ovl! {
/// The `EffectSsDeadDb_Spawn` of a burning one: about 10 units over it, rising.
pub fn burn_flame(pos: [W; 3]) {
    use crate::death_fx::{flame, spread};
    flame([pos[0].0 + spread(32), pos[1].0 + (10 << 8) + spread(6), pos[2].0 + spread(32)], 42, 0, [255; 3], [255, 0, 0], 9, true, true);
}
}
crate::decomp_smooth!(, ".overlay.oot_skullwall.text");
ovl! {
/// `Math_SmoothStepToF`.
fn smooth_f(value: &mut S, target: S, fraction: S, step: S, minimum: S) {
    if *value == target { return; }
    let mut amount = (target - *value) * fraction;
    if amount >= minimum || amount <= -minimum {
        if amount > step { amount = step; }
        if amount < -step { amount = -step; }
        *value += amount;
    } else {
        amount = if amount > S::ZERO { minimum } else { -minimum };
        *value += amount;
        if product_positive((target - *value).0, -amount.0) { *value = target; }
    }
}
}

impl State {
    ovl! {
    /// `EnSw_Init` for params 0 after the wall snap (`pos` is the placement moved onto the wall).
    pub fn new(owner: ActorOwner, entry: Entry, pos: [W; 3], wall_yaw: i16) -> Option<Self> {
        if owner.profile != ACTOR_ID || owner.generation == 0 || entry.id != ACTOR_ID || entry.params != 0 { return None; }
        let rot = [0, entry.rot_y, 0];
        Some(Self {
            owner, action: Action::Idle, pos, home: pos, rot, shape: rot, vel_y: S::ZERO, gravity: S::ZERO,
            roll_target: 0, pause: 0, laugh: 0, target: pos, wall_yaw, speed: S::ZERO, oc_touch: false, sfx: 0, cooldown: 0, invuln: 0, bounces: 0, burn: 0, health: 1, attention: true,
            anim: Anim::empty(), color_timer: 0, at: false, ac: false, pending_ac: false, pending_at: false, floor: i16::MIN,
            killed: false, seed: 0x1234_5678 ^ u32::from(entry.rot_y as u16) << 8 ^ u32::from(entry.pos_x as u16),
        })
    }
    }
    ovl! {
    /// The animation of the placed actor (`ENSW_ANIM_0`).
    pub fn start<C: Clips>(&mut self, c: &C) -> Option<()> {
        self.anim.change(c, SWING, S::ONE, S::ZERO, S::ZERO, true, 0)
    }
    }
    ovl! {
    /// `Rand_ZeroOne` as a Q12 fraction (the world's own generator: the original shares one among all actors).
    fn random(&mut self) -> i32 {
        self.seed = psx_fx::NrLcg::step(self.seed);
        ((self.seed >> 8) & 0xFFF) as i32
    }
    }
    ovl! {
    /// `func_80B0E430(this, 6.0, step, once)`: the leg animation speeds up to 6 (and stops during a pause), the roll turns toward its
    /// target by `step` (0x3E8 idle, 0xFA0 chasing); `once` holds it while the clip's last frame is passed; true once it is there.
    fn roll<C: Clips>(&mut self, c: &C, ctx: &Context, e: &mut Events, step: i16, once: bool) -> Option<bool> {
        let last = c.frames(SWING)? - 1;
        if self.pause != 0 { self.pause -= 1; }
        if self.pause != 0 {
            smooth_f(&mut self.anim.speed, S::ZERO, S::ratio(3, 5), S::int(1000), S::ratio(1, 100));
            return Some(false);
        }
        smooth_f(&mut self.anim.speed, S::int(6), S::ratio(3, 5), S::int(1000), S::ratio(1, 100));
        if once && S::int(last) < self.anim.frame + self.anim.speed { return Some(false); }
        if ctx.near {
            if self.sfx != 0 { self.sfx -= 1; }
            if self.sfx == 0 {
                e.sound(SFX_ROLL);
                self.sfx = 4;
            }
        } else {
            self.sfx = 0;
        }
        smooth(&mut self.shape[2], self.roll_target, 4, step, step);
        self.rot = self.shape;
        Some(self.shape[2] == self.roll_target)
    }
    }
    ovl! {
    /// `func_80B0C9F0`: a blade kills it (health 1), a touch of Link starts the cooldown of its attack collider.
    fn damage(&mut self, e: &mut Events) {
        if self.invuln == 0 && core::mem::take(&mut self.pending_ac) {
            self.invuln = 16;
            self.color_timer = 16;
            // Table 14: the Kokiri sword takes one point.
            self.health = self.health.saturating_sub(1);
            if self.health != 0 {
                e.sound(SFX_DAMAGE);
                return;
            }
            e.finishing_blow = true;
            self.attention = false;
            self.bounces = 2;
            self.gravity = S::int(-1);
            self.action = Action::Fall;
            e.sound(SFX_DEAD);
            return;
        }
        self.pending_ac = false;
        if self.cooldown == 0 && core::mem::take(&mut self.pending_at) { self.cooldown = 30; }
    }
    }
    ovl! {
    /// `EnSw_Update`.
    pub fn update<C: Clips>(&mut self, c: &C, ctx: &Context, col: Option<&Col<'_>>) -> Option<Events> {
        let mut e = Events::default();
        if self.killed { return Some(e); }
        // `OC1_HIT` of the last frame's check: only the dash reads it, and `CollisionCheck_SetOC` clears it as the update ends.
        let touched = core::mem::take(&mut self.oc_touch);
        if self.color_timer != 0 { self.color_timer -= 1; }
        self.anim.advance(c)?;
        self.damage(&mut e);
        match self.action {
            Action::Idle => {
                if self.roll(c, ctx, &mut e, 0x3E8, true)? {
                    // ((s16)(20000 * rand) + 0x2EE0) * (+1 or -1) + world.rot.z, then a pause of 10 to 39 ticks.
                    let turn = ((20000 * self.random()) >> 12) + 0x2EE0;
                    let turn = if self.random() >= 2048 { turn } else { -turn };
                    self.roll_target = turn.wrapping_add(i32::from(self.rot[2])) as i16;
                    self.pause = 10 + ((30 * self.random()) >> 12) as i16;
                }
                if self.laugh != 0 { self.laugh -= 1; }
                if self.laugh == 0 && self.can_attack(ctx, col) {
                    e.sound(SFX_LAUGH);
                    self.laugh = 20;
                    self.action = Action::Chase;
                }
            }
            Action::Chase => self.chase(c, ctx, col, touched, &mut e)?,
            Action::Stop => {
                // func_80B0E90C: slow to a halt, then home.
                self.advance(self.target, S::ZERO);
                if self.speed == S::ZERO { self.go_home(false); }
            }
            Action::Return => {
                // func_80B0E9BC: roll back onto the home heading, then creep there.
                if self.roll(c, ctx, &mut e, 0x3E8, false)? {
                    self.advance(self.target, S::int(2));
                    if distance(self.pos, self.target) <= W::units(4) { self.action = Action::Idle; }
                }
            }
            Action::Fall => {
                // Actor_MoveXZGravity, then the tumble and Actor_UpdateBgCheckInfo(wall 20 x 20, floor).
                self.vel_y += self.gravity;
                if self.vel_y < S::int(-20) { self.vel_y = S::int(-20); }
                let before = self.pos;
                self.pos[1] += (self.vel_y * S::ratio(3, 2)).to_w();
                self.shape[0] = self.shape[0].wrapping_add(0x1000);
                self.shape[2] = self.shape[2].wrapping_add(0x1000);
                if self.background(col, before) && self.vel_y < S::ZERO {
                    crate::death_fx::floor_ring([self.pos[0].0, self.pos[2].0], self.pos[1].0, 16, 12, 2, 120, 10, false);
                    if self.bounces == 0 {
                        self.action = Action::Burn;
                        self.burn = 10;
                    } else {
                        // (bounces * 8) * 0.5
                        self.vel_y = S::int(i32::from(self.bounces) * 4);
                        self.bounces -= 1;
                    }
                    e.sound(SFX_GROUND);
                }
            }
            Action::Burn => {
                if self.burn != 0 { self.burn -= 1; }
                if self.burn != 0 {
                    burn_flame(self.pos);
                    self.shape[0] = self.shape[0].wrapping_add(0x1000);
                    self.shape[2] = self.shape[2].wrapping_add(0x1000);
                } else {
                    e.drop = true;
                    e.kill = true;
                    self.killed = true;
                }
            }
        }
        // func_80B0CBE8 for params 0: the attack and body colliders come back after their timers.
        if self.cooldown != 0 { self.cooldown -= 1; }
        self.at = self.cooldown == 0 && self.health != 0;
        if self.invuln != 0 { self.invuln -= 1; }
        self.ac = self.invuln == 0 && self.health != 0;
        Some(e)
    }
    }
    ovl! {
    /// `func_80B0DE34`: the roll that turns its head to `target` on the wall.
    fn aim(&self, target: [W; 3]) -> i16 {
        let (dx, dz) = (target[0] - self.pos[0], target[2] - self.pos[2]);
        let yaw = fixed::yaw_of(dx.0 >> 4, dz.0 >> 4).wrapping_sub(self.wall_yaw);
        let across = (dx * dx + dz * dz).sqrt();
        let pitch = fixed::atan2s(across.0 >> 4, (self.pos[1] - target[1]).0 >> 4).wrapping_sub(0x4000);
        if yaw >= 0 { pitch.wrapping_neg() } else { pitch }
    }
    }
    ovl! {
    /// `func_80B0DEA8(.., 1)`: Link climbs, is within 130 units, within the roll's reach of its head and in sight.
    fn can_attack(&self, ctx: &Context, col: Option<&Col<'_>>) -> bool {
        if ctx.climbing != Climb::Moving { return false; }
        if (i32::from(self.aim(ctx.player)) - i32::from(self.shape[2])).abs() >= 0x1FC2 { return false; }
        if distance(self.pos, ctx.player) >= W::units(130) { return false; }
        let Some(col) = col else { return true };
        col.line_test(self.pos.map(W::trunc), ctx.player.map(W::trunc), collision::CHECK_WALL | collision::CHECK_ONE_FACE, collision::IGNORE_ENTITY).is_none()
    }
    }
    ovl! {
    /// `func_80B0E314`: the speed eases to `speed` and it moves that far toward `target`.
    fn advance(&mut self, target: [W; 3], speed: S) {
        smooth_f(&mut self.speed, speed, S::ratio(3, 10), S::int(100), S::ratio(1, 10));
        let to = [target[0] - self.pos[0], target[1] - self.pos[1], target[2] - self.pos[2]];
        let total = distance(self.pos, target);
        if total == W::ZERO { return; }
        let step = self.speed.to_w().0;
        for i in 0..3 { self.pos[i] += W(crate::wdiv::mul_div(to[i].0, step, total.0)); }
    }
    }
    ovl! {
    /// The turn toward home after a dash (`unk_442` `Rand_S16Offset(20, 10)` when a touch ended it, `unk_444` the roll, `unk_448` home).
    fn go_home(&mut self, touched: bool) {
        if touched { self.laugh = 20 + ((10 * self.random()) >> 12) as i16; }
        self.roll_target = self.aim(self.home);
        self.target = self.home;
        self.action = Action::Return;
    }
    }
    ovl! {
    /// One of [`PROBES`] where the last draw put it (`Matrix_MultVec3f` at limb 1), in Q8: rolled by `shape.rot.z`, then turned by its
    /// yaw (`shape.rot.x` is 0 on the wall). A dash changes neither before this tick's test, so the current pose is the drawn one.
    fn probe(&self, local: [i32; 3]) -> [i32; 3] {
        let (sr, cr) = (sin(self.shape[2]), cos(self.shape[2]));
        let (sy, cy) = (sin(self.shape[1]), cos(self.shape[1]));
        // Q15 to Q8 and back, each to nearest.
        let x = (local[0] * cr - local[1] * sr + (1 << 6)) >> 7;
        let y = (local[0] * sr + local[1] * cr + (1 << 6)) >> 7;
        let z = local[2] << 8;
        let q = |v: i32| (v + (1 << 14)) >> 15;
        let at = self.pos.map(|c| c.0);
        [at[0] + q(x * cy + z * sy), at[1] + y, at[2] + q(z * cy - x * sy)]
    }
    }
    ovl! {
    /// `BgCheck_EntityLineTest1` from it to `local` ([`State::probe`]) on walls facing it, as the original's float test sees it: the
    /// whole-unit test runs to a point a unit past the end (so it rounds no hit away) and finds the wall, then the Q8 line itself must
    /// cross that wall's plane; the crossing is the hit, in Q8. A whole-unit line alone leans up to a unit off walls on one side,
    /// which turned dashes back on flat walls.
    fn wall_line(&self, col: &Col<'_>, local: [i32; 3]) -> Option<([i32; 3], u16)> {
        let a = self.pos.map(|c| c.0);
        let b = self.probe(local);
        let whole = |v: i32| (v + 128) >> 8;
        let past = [0, 1, 2].map(|i| whole(b[i]) + (b[i] - a[i]).signum());
        let hit = col.line_test(a.map(whole), past, collision::CHECK_WALL | collision::CHECK_ONE_FACE, collision::IGNORE_ENTITY)?;
        let n = col.normal(hit.poly);
        let dist = Wide::mul(i32::from(col.polys()[usize::from(hit.poly)].dist) << 8, 32767);
        let side = |p: [i32; 3]| Wide::dot3(n, p).add_w(dist).sar(8).low();
        let (da, db) = (side(a), side(b));
        if da < 0 || db >= 0 { return None; }
        Some(([0, 1, 2].map(|i| a[i] + crate::wdiv::mul_div(b[i] - a[i], da, da - db)), hit.poly))
    }
    }
    ovl! {
    /// `func_80B0DFFC`: false when Link touched it, or when the frame's probe says the dash would leave the wall: on frames 0 and 2
    /// (of four) a line from it to a point ahead and into the wall finds no wall, on frames 1 and 3 one to a point ahead on its own
    /// plane finds one. Then it keeps to the wall ([`State::snap`]).
    fn keep_moving(&mut self, col: Option<&Col<'_>>, frame: u8, touched: bool) -> bool {
        let mut go = !touched;
        if !go { self.pending_ac = false; }
        if let Some(col) = col {
            if go {
                let k = usize::from(frame & 3);
                // Frames 0 and 2 stop without a wall, 1 and 3 with one.
                go = self.wall_line(col, PROBES[k]).is_some() == (k & 1 == 0);
            }
            self.snap(col, SNAP_BACK);
        }
        go
    }
    }
    ovl! {
    /// The end of `EnSw_Init` for params 0: `func_80B0DFFC` with the point 60 units behind it, then home is where it ends.
    pub fn settle(&mut self, col: Option<&Col<'_>>) {
        if let Some(col) = col { self.snap(col, 60); }
        self.home = self.pos;
        self.target = self.pos;
    }
    }
    ovl! {
    /// The snap of `func_80B0DFFC`: a line from it to the point `back` units behind it (60 at `EnSw_Init`, then the draw's 12), walls
    /// facing it only; it ends 6 units off the wall it finds, whose normal is its wall yaw.
    fn snap(&mut self, col: &Col<'_>, back: i32) {
        if let Some((hit, poly)) = self.wall_line(col, [0, 0, -back]) {
            let n = col.normal(poly);
            self.wall_yaw = fixed::yaw_of(n[0], n[2]);
            self.pos = hit.map(W);
            self.pos[0] += W::units(6).mul_q15(sin(self.rot[1]));
            self.pos[2] += W::units(6).mul_q15(cos(self.rot[1]));
        }
    }
    }
    ovl! {
    /// `func_80B0E728`: the dash at Link.
    fn chase<C: Clips>(&mut self, c: &C, ctx: &Context, col: Option<&Col<'_>>, touched: bool, e: &mut Events) -> Option<()> {
        if self.laugh != 0 {
            self.laugh -= 1;
            if self.laugh != 0 {
                if self.can_attack(ctx, col) {
                    self.target = ctx.player;
                    self.target[1] += W::units(30);
                    self.roll_target = self.aim(self.target);
                    self.roll(c, ctx, e, 0xFA0, false)?;
                } else {
                    self.action = Action::Idle;
                }
                return Some(());
            }
        }
        if !self.keep_moving(col, ctx.frame, touched) {
            self.go_home(true);
        } else {
            self.advance(self.target, S::int(8));
            if self.sfx != 0 { self.sfx -= 1; }
            if self.sfx == 0 {
                e.sound(SFX_DASH);
                self.sfx = 4;
            }
            if distance(self.pos, self.target) <= W::units(13) || ctx.climbing == Climb::Still { self.action = Action::Stop; }
        }
        Some(())
    }
    }
    ovl! {
    /// `Actor_UpdateBgCheckInfo(.., 20, 20, 0, WALL | FLOOR)` of the falling body: out of a wall, then onto the floor.
    fn background(&mut self, col: Option<&Col<'_>>, before: [W; 3]) -> bool {
        self.floor = i16::MIN;
        let Some(col) = col else { return false };
        if let Some((hit, _)) = col.sph_vs_wall(self.pos.map(W::trunc), before.map(W::trunc), 20, 20) {
            self.pos[0] = W::units(hit[0]);
            self.pos[2] = W::units(hit[2]);
        }
        let floor = col.entity_floor(self.pos[0].trunc(), (before[1] + W::units(50)).trunc(), self.pos[2].trunc());
        let Some((floor, _)) = floor else { return false };
        self.floor = floor as i16;
        if self.pos[1] > W::units(floor) { return false; }
        self.pos[1] = W::units(floor);
        true
    }
    }
    #[inline(always)]
    pub fn shadow_floor(&self) -> Option<i32> {
        (self.floor != i16::MIN).then_some(i32::from(self.floor))
    }
    /// The sphere of the one JntSph element: centre `(0, -300, 0)` of limb 2 at scale 0.02, radius 21 (whole units).
    pub fn sphere(&self) -> ([i16; 3], i16) {
        ([self.pos[0].trunc() as i16, (self.pos[1].trunc() - 6) as i16, self.pos[2].trunc() as i16], 21)
    }
    pub fn hittable(&self) -> bool { self.ac && !self.killed }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actors::Oact;

    /// The swing clip only (the dash never plays it).
    struct Still;
    impl Clips for Still {
        fn frames(&self, _: u8) -> Option<i32> { Some(13) }
        fn joints(&self, _: u8, _: usize) -> Option<[i16; 90]> { Some([0; 90]) }
    }

    fn data(name: &str) -> Vec<u8> {
        let dir = std::env::var("OOT_MIDO_DATA").expect("OOT_MIDO_DATA");
        std::fs::read(format!("{dir}/{name}")).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// The three zero-param Skullwalltulas of Inside the Deku Tree room 0, snapped to their walls as `World::fill` does.
    fn placed(col: &Col<'_>) -> Vec<State> {
        let oact = data("scenes/ydan_room_0.oact");
        let oact = Oact::new(&oact).unwrap();
        let mut out = Vec::new();
        for &entry in oact.entries().iter().filter(|e| e.id == ACTOR_ID && e.params == 0) {
            let owner = ActorOwner { profile: ACTOR_ID, slot: out.len() as u8, generation: 1 };
            let mut s = State::new(owner, entry, entry.pos().map(W::units), 0).unwrap();
            s.settle(Some(col));
            out.push(s);
        }
        out
    }

    #[test]
    fn dying_wall_crawler_shadows_the_floor_and_kicks_up_three_dust_rings() {
        let real = data("scenes/ydan_scene.col");
        let col = Col::new(&real).unwrap();
        let placements = placed(&col);
        assert_eq!(placements.len(), 3);
        for mut s in placements {
            assert_eq!(s.shadow_floor(), None);
            crate::death_fx::reset();
            s.pending_ac = true;
            let mut impacts = 0;
            for frame in 0..150 {
                let ctx = Context { near: true, player: [W::units(0); 3], climbing: Climb::Off, frame };
                let before = crate::death_fx::probe() >> 8 & 255;
                let events = s.update(&Still, &ctx, Some(&col)).unwrap();
                let after = crate::death_fx::probe() >> 8 & 255;
                if after != before {
                    impacts += 1;
                    assert_eq!(after - before, 13);
                    assert_eq!(s.shadow_floor(), Some(s.pos[1].trunc()));
                    assert_eq!(s.bounces, 2 - impacts.min(2));
                    for d in crate::death_fx::puffs().filter(|d| d.life == 10) {
                        assert_eq!(d.pos[1], s.pos[1].0);
                        assert_eq!((d.flags, d.scale), (4, 120));
                        let x = d.pos[0] - s.pos[0].0;
                        let z = d.pos[2] - s.pos[2].0;
                        assert!(((4096i32 - 6).pow(2)..=(4096i32 + 6).pow(2)).contains(&(x*x + z*z)));
                    }
                }
                if events.kill { break; }
                crate::death_fx::tick(s.pos[1].0);
                if after != before {
                    assert_eq!(crate::death_fx::puffs().filter(|d| d.life == 9 && d.scale == 130).count(), 13);
                }
            }
            assert!(s.killed);
            assert_eq!(impacts, 3);
        }
    }

    /// How a dash ended: the tick it left the chase, whether it turned for home short of the target (a probe or a touch), the probe
    /// of that tick and where it stopped.
    #[derive(Debug, PartialEq)]
    struct Dash { ticks: u32, turned_back: bool, probe: usize, at: [i32; 3] }

    /// A dash from `s` at `target` (`func_80B0E728` once the laugh is over: `unk_448` set, the roll aimed at it), from frame phase
    /// `phase`; `touch_at` is the tick Link touches it.
    fn dash(col: &Col<'_>, s: &State, target: [W; 3], phase: u8, touch_at: Option<u32>) -> Dash {
        let mut s = *s;
        s.target = target;
        s.roll_target = s.aim(target);
        s.shape[2] = s.roll_target;
        s.rot = s.shape;
        s.action = Action::Chase;
        s.laugh = 0;
        for tick in 0..200u32 {
            if touch_at == Some(tick) { s.oc_touch = true; }
            let ctx = Context { near: true, player: target, climbing: Climb::Moving, frame: phase.wrapping_add(tick as u8) };
            s.update(&Still, &ctx, Some(col)).unwrap();
            if s.action != Action::Chase {
                return Dash { ticks: tick, turned_back: s.action == Action::Return, probe: usize::from(ctx.frame & 3), at: s.pos.map(W::trunc) };
            }
        }
        panic!("the dash never ended");
    }

    /// A point `along` units across the wall and `up` units up, on the plane it hangs on.
    fn on_wall(s: &State, along: i32, up: i32) -> [W; 3] {
        let (sy, cy) = (nf::sin_q15(s.rot[1]), nf::cos_q15(s.rot[1]));
        let at = s.pos.map(W::trunc);
        [at[0] + ((along * cy) >> 15), at[1] + up, at[2] - ((along * sy) >> 15)].map(W::units)
    }

    fn walls(col: &Col<'_>) -> Vec<State> {
        let walls = placed(col);
        assert_eq!(walls.len(), 3);
        walls
    }

    /// The float original's verdict on a dash from wall `i` to `target` from `phase` (true: it reaches).
    fn original_reaches(col: &FloatCol, i: usize, target: [W; 3], phase: u8) -> bool {
        let e = entries()[i];
        FloatSw::new(col, e.pos(), e.rot_y).dash(col, target.map(|c| f64::from(c.0) / 256.0), phase)
    }

    /// Centre-line control: straight up or down their own face, nothing ahead of the probes changes, so the dash reaches its target
    /// (13 units short, `func_80B0E90C`) whichever frame of four it starts on, as the float original does.
    #[test]
    fn a_dash_down_the_middle_of_its_face_reaches_the_target_on_every_frame_phase() {
        let bytes = data("scenes/ydan_scene.col");
        let col = Col::new(&bytes).unwrap();
        let fcol = FloatCol::new(&bytes);
        let walls = walls(&col);
        for (i, along, up) in [(0, 0, -100), (1, 0, -100), (1, 0, 100), (2, 0, -100), (2, 0, 100)] {
            for phase in 0..4 {
                let target = on_wall(&walls[i], along, up);
                let d = dash(&col, &walls[i], target, phase, None);
                assert!(original_reaches(&fcol, i, target, phase), "the original, wall {i} to ({along}, {up}) phase {phase}");
                // Not turned back: it left the chase for the slow stop, which it only does within 13 units.
                assert!(!d.turned_back && d.ticks >= 11, "wall {i} to ({along}, {up}) phase {phase}: {d:?}");
            }
        }
    }

    /// Probes 1 and 3 (frames 1 and 3, on its own plane ahead of it): wall 1 dashing 100 units sideways runs into the next face of
    /// the trunk 45 degrees round, and so does wall 2 the other way. On every phase the plane probe finds that face and it turns for
    /// home short of it, as the float original does; the same dash down the face, the same length from the same start, reaches.
    #[test]
    fn a_dash_toward_an_inside_corner_stops_on_the_plane_probe() {
        let bytes = data("scenes/ydan_scene.col");
        let col = Col::new(&bytes).unwrap();
        let fcol = FloatCol::new(&bytes);
        let walls = walls(&col);
        for i in [1, 2] {
            let w = &walls[i];
            for phase in 0..4 {
                let target = on_wall(w, 100, 0);
                assert!(!original_reaches(&fcol, i, target, phase), "the original, wall {i} phase {phase}");
                let d = dash(&col, w, target, phase, None);
                assert!(d.turned_back && d.probe & 1 == 1, "wall {i} phase {phase}: {d:?}");
                let reached = dash(&col, w, on_wall(w, 0, -100), phase, None);
                assert!(!reached.turned_back, "control wall {i} phase {phase}: {reached:?}");
            }
        }
    }

    /// A touch while it is not dashing (its roll home, the slow stop, the idle) does not cancel the next dash: the original's
    /// `OC1_HIT` lasts one frame (`CollisionCheck_SetOC` resets it as each update ends, `Collider_ResetOCBase`).
    #[test]
    fn a_touch_while_it_is_not_dashing_does_not_cancel_the_next_dash() {
        let bytes = data("scenes/ydan_scene.col");
        let col = Col::new(&bytes).unwrap();
        let w = walls(&col)[1];
        for action in [Action::Idle, Action::Stop, Action::Return] {
            let mut s = w;
            s.action = action;
            s.oc_touch = true;
            let ctx = Context { near: true, player: s.home, climbing: Climb::Off, frame: 0 };
            s.update(&Still, &ctx, Some(&col)).unwrap();
            s.action = Action::Idle;
            for phase in 0..4 {
                let d = dash(&col, &s, on_wall(&s, 0, -100), phase, None);
                assert!(!d.turned_back, "{action:?} then phase {phase}: {d:?}");
            }
        }
    }

    #[test]
    fn a_stationary_climber_cancels_windup_and_brakes_a_live_dash() {
        let bytes = data("scenes/ydan_scene.col");
        let col = Col::new(&bytes).unwrap();
        let w = walls(&col)[1];
        let target = on_wall(&w, 0, -100);
        let mut s = w;
        s.target = target;
        s.shape[2] = s.aim(target);
        s.rot = s.shape;
        let mut ctx = Context { near: true, player: target, climbing: Climb::Moving, frame: 0 };
        assert!(s.can_attack(&ctx, Some(&col)));
        ctx.climbing = Climb::Still;
        assert!(!s.can_attack(&ctx, Some(&col)));
        s.action = Action::Chase;
        s.laugh = 10;
        s.update(&Still, &ctx, Some(&col)).unwrap();
        assert_eq!(s.action, Action::Idle);
        s.action = Action::Chase;
        s.laugh = 0;
        let mut dropped = s;
        s.update(&Still, &ctx, Some(&col)).unwrap();
        assert_eq!(s.action, Action::Stop);
        assert_ne!(s.pos, w.pos, "advance once before braking");
        ctx.climbing = Climb::Off;
        dropped.update(&Still, &ctx, Some(&col)).unwrap();
        assert_eq!(dropped.action, Action::Chase, "letting go does not freeze a live dash");
    }

    /// A touch of Link still ends it first, whatever the probe of that frame would say, and arms the 20 to 29 tick wait before the
    /// next laugh (`Rand_S16Offset(20, 10)`).
    #[test]
    fn a_touch_ends_a_dash_that_the_probes_let_through() {
        let bytes = data("scenes/ydan_scene.col");
        let col = Col::new(&bytes).unwrap();
        let w = &walls(&col)[1];
        for phase in 0..4 {
            let d = dash(&col, w, on_wall(w, 0, -100), phase, Some(3));
            assert!(d.turned_back && d.ticks == 3, "phase {phase}: {d:?}");
        }
    }

    /// A float model of the original's line test (`BgCheck_EntityLineTest1` on walls, one face: `CollisionPoly_LineVsPoly` with
    /// the plane in floats and the `Math3D_TriChkPointPara*` checks with their 1-unit tolerance), read straight from the blob.
    struct FloatCol { polys: Vec<([[f64; 3]; 3], [f64; 3], f64)>, edges: bool }

    impl FloatCol {
        fn new(b: &[u8]) -> FloatCol {
            let u = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
            let i = |o: usize| u(o) as i16 as f64;
            let (nv, np) = (u(4) as usize, u(6) as usize);
            let vert = |k: usize| [i(16 + 6 * k), i(18 + 6 * k), i(20 + 6 * k)];
            let po = 16 + ((nv * 6 + 3) & !3);
            let mut polys = Vec::new();
            for k in 0..np {
                let o = po + 16 * k;
                let (v0, v1, v2) = (u(o), u(o + 2), u(o + 4));
                let n = [i(o + 8), i(o + 10), i(o + 12)];
                // Walls only (the floor and ceiling classes are `ny > 0.5`, `ny < -0.8`), and not the polys entities ignore.
                if n[1] > 16383.0 || n[1] < -26214.0 || v0 & 0x4000 != 0 { continue; }
                let t = [vert((v0 & 0x1FFF) as usize), vert((v1 & 0x1FFF) as usize), vert(v2 as usize)];
                polys.push((t, n.map(|c| c / 32767.0), i(o + 14)));
            }
            FloatCol { polys, edges: true }
        }

        fn tri_2d(t: [[f64; 2]; 3], u: f64, v: f64, edges: bool) -> bool {
            let lo = |k: usize| t[0][k].min(t[1][k]).min(t[2][k]);
            let hi = |k: usize| t[0][k].max(t[1][k]).max(t[2][k]);
            if u < lo(0) - 1.0 || u > hi(0) + 1.0 || v < lo(1) - 1.0 || v > hi(1) + 1.0 { return false; }
            if t.iter().any(|p| (p[0] - u).powi(2) + (p[1] - v).powi(2) < 1.0) { return true; }
            let f = |p: [f64; 2], q: [f64; 2]| (p[0] - u) * (q[1] - v) - (p[1] - v) * (q[0] - u);
            let d = [f(t[0], t[1]), f(t[1], t[2]), f(t[2], t[0])];
            if d.iter().all(|&x| x <= 0.0) || d.iter().all(|&x| x >= 0.0) { return true; }
            if !edges { return false; }
            for (p, q) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
                let l = dx * dx + dy * dy;
                if l == 0.0 { continue; }
                let s = ((u - p[0]) * dx + (v - p[1]) * dy) / l;
                if (0.0..=1.0).contains(&s) && (p[0] + s * dx - u).powi(2) + (p[1] + s * dy - v).powi(2) < 1.0 { return true; }
            }
            false
        }

        /// The nearest wall hit on the segment and its poly's normal (unit floats).
        fn line(&self, a: [f64; 3], b: [f64; 3]) -> Option<([f64; 3], [f64; 3])> {
            let mut best = None;
            let mut cur = b;
            let mut best_d = f64::MAX;
            for (t, n, d) in &self.polys {
                if (0..3).any(|k| {
                    let lo = t[0][k].min(t[1][k]).min(t[2][k]);
                    let hi = t[0][k].max(t[1][k]).max(t[2][k]);
                    a[k].max(cur[k]) < lo - 1.0 || a[k].min(cur[k]) > hi + 1.0
                }) { continue; }
                let da = n[0] * a[0] + n[1] * a[1] + n[2] * a[2] + d;
                let db = n[0] * cur[0] + n[1] * cur[1] + n[2] * cur[2] + d;
                if (da >= 0.0 && db >= 0.0) || (da < 0.0 && db < 0.0) || (da < 0.0 && db > 0.0) || da == db { continue; }
                let r = da / (da - db);
                let h = [0, 1, 2].map(|k| a[k] + (cur[k] - a[k]) * r);
                let proj = |i: usize, j: usize| t.map(|p| [p[i], p[j]]);
                let inside = (n[0].abs() > 0.5 && Self::tri_2d(proj(1, 2), h[1], h[2], self.edges))
                    || (n[1].abs() > 0.5 && Self::tri_2d(proj(2, 0), h[2], h[0], self.edges))
                    || (n[2].abs() > 0.5 && Self::tri_2d(proj(0, 1), h[0], h[1], self.edges));
                if inside {
                    let q = (0..3).map(|k| (a[k] - h[k]).powi(2)).sum::<f64>();
                    if q < best_d { best_d = q; best = Some((h, *n)); cur = h; }
                }
            }
            best
        }
    }

    fn bin(a: i16) -> f64 { f64::from(a) * core::f64::consts::PI / 32768.0 }

    /// A float model of the original's zero-param Skullwalltula on a dash: `EnSw_Init`'s snap, `func_80B0DE34`'s roll,
    /// `func_80B0DFFC` (the frame's probe, then the 12-unit snap) and `func_80B0E314` at speed 8 until within 13 units.
    struct FloatSw { pos: [f64; 3], yaw: i16, roll: f64, wall_yaw: f64, speed: f64 }

    impl FloatSw {
        fn new(col: &FloatCol, pos: [i32; 3], yaw: i16) -> FloatSw {
            let mut s = FloatSw { pos: pos.map(f64::from), yaw, roll: 0.0, wall_yaw: 0.0, speed: 0.0 };
            s.snap(col, 60.0);
            s
        }
        fn probe(&self, l: [f64; 3]) -> [f64; 3] {
            let (sr, cr, sy, cy) = (self.roll.sin(), self.roll.cos(), bin(self.yaw).sin(), bin(self.yaw).cos());
            let (x, y, z) = (l[0] * cr - l[1] * sr, l[0] * sr + l[1] * cr, l[2]);
            [self.pos[0] + x * cy + z * sy, self.pos[1] + y, self.pos[2] + z * cy - x * sy]
        }
        fn snap(&mut self, col: &FloatCol, back: f64) {
            if let Some((h, n)) = col.line(self.pos, self.probe([0.0, 0.0, -back])) {
                self.wall_yaw = n[0].atan2(n[2]);
                self.pos = [h[0] + 6.0 * bin(self.yaw).sin(), h[1], h[2] + 6.0 * bin(self.yaw).cos()];
            }
        }
        fn aim(&mut self, t: [f64; 3]) {
            let wrap = |r: f64| (r + core::f64::consts::PI).rem_euclid(2.0 * core::f64::consts::PI) - core::f64::consts::PI;
            let (dx, dz) = (t[0] - self.pos[0], t[2] - self.pos[2]);
            let yaw = wrap(dx.atan2(dz) - self.wall_yaw);
            let pitch = wrap((self.pos[1] - t[1]).atan2(dx.hypot(dz)) - core::f64::consts::FRAC_PI_2);
            self.roll = if yaw >= 0.0 { -pitch } else { pitch };
        }
        /// True when it reaches `t`, false when a probe turns it back.
        fn dash(&mut self, col: &FloatCol, t: [f64; 3], phase: u8) -> bool {
            self.aim(t);
            for tick in 0..200u32 {
                let k = usize::from(phase.wrapping_add(tick as u8) & 3);
                let hit = col.line(self.pos, self.probe(PROBES[k].map(f64::from))).is_some();
                let go = hit == (k & 1 == 0);
                self.snap(col, 12.0);
                if !go { return false; }
                let step = (8.0 - self.speed) * 0.3;
                if step.abs() >= 0.1 { self.speed += step.min(100.0); } else { self.speed = (self.speed + 0.1).min(8.0); }
                let d = [0, 1, 2].map(|i| t[i] - self.pos[i]);
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                for i in 0..3 { self.pos[i] += d[i] / len * self.speed; }
                if (0..3).map(|i| (t[i] - self.pos[i]).powi(2)).sum::<f64>().sqrt() <= 13.0 { return true; }
            }
            panic!("the float dash never ended");
        }
    }

    /// One flat wall poly pair through `h` with the normal `n` (i16 units), 2000 units across: a `COL\x01` blob without a grid.
    fn flat_wall(h: [f64; 3], n: [i16; 3]) -> Vec<u8> {
        let (fx, fz) = (f64::from(n[0]), f64::from(n[2]));
        let m = fx.hypot(fz);
        let t = [fz / m, -fx / m];
        let v = [(-1000.0, -1000.0), (1000.0, -1000.0), (1000.0, 1000.0), (-1000.0, 1000.0)]
            .map(|(a, y): (f64, f64)| [(h[0] + t[0] * a).round() as i16, (h[1] + y).round() as i16, (h[2] + t[1] * a).round() as i16]);
        let dist = (-(fx * h[0] + fz * h[2]) / 32767.0).round() as i16;
        let mut b = Vec::new();
        b.extend_from_slice(b"COL\x01");
        for x in [4u16, 2, 0] { b.extend_from_slice(&x.to_le_bytes()); }
        for x in [-2000i16, 2000, 0] { b.extend_from_slice(&x.to_le_bytes()); }
        for p in v { for c in p { b.extend_from_slice(&c.to_le_bytes()); } }
        for tri in [[0u16, 1, 2], [0, 2, 3]] {
            for x in tri { b.extend_from_slice(&x.to_le_bytes()); }
            b.extend_from_slice(&0u16.to_le_bytes());
            for c in [n[0], 0, n[2], dist] { b.extend_from_slice(&c.to_le_bytes()); }
        }
        b
    }

    /// Port against float original over a target grid: Link `out` units off the wall (12 is `climb_hold_wall`'s hang, 15 a
    /// little further), 80 across and 100 up or down at most, every frame phase. Returns (port turns where the original
    /// reaches, port reaches where the original turns, cases).
    fn disagreements(col: &Col<'_>, fcol: &FloatCol, entry: Entry, out: f64) -> (Vec<String>, Vec<String>, usize) {
        let owner = ActorOwner { profile: ACTOR_ID, slot: 0, generation: 1 };
        let mut port = State::new(owner, entry, entry.pos().map(W::units), 0).unwrap();
        port.settle(Some(col));
        let yaw = entry.rot_y;
        let start = FloatSw::new(fcol, entry.pos(), yaw);
        let n = [start.wall_yaw.sin(), start.wall_yaw.cos()];
        // The wall under it: 6 units behind where the original settles.
        let wall = [start.pos[0] - 6.0 * bin(yaw).sin(), start.pos[2] - 6.0 * bin(yaw).cos()];
        let (mut early, mut late, mut cases) = (Vec::new(), Vec::new(), 0);
        for along in (-80..=80).step_by(20) {
            for up in (-100..=100).step_by(20) {
                let r = f64::from(along).hypot(f64::from(up));
                if !(40.0..130.0).contains(&r) { continue; }
                let t = [wall[0] + f64::from(along) * n[1] + out * n[0], start.pos[1] + f64::from(up), wall[1] - f64::from(along) * n[0] + out * n[1]];
                for phase in 0..4 {
                    cases += 1;
                    let orig = FloatSw { ..start }.dash(fcol, t, phase);
                    let target = t.map(|c| W((c * 256.0).round() as i32));
                    let d = dash(col, &port, target, phase, None);
                    let ported = !d.turned_back;
                    let line = format!("across {along} up {up} phase {phase}: port {d:?}");
                    if orig && !ported { early.push(line); } else if !orig && ported { late.push(line); }
                }
            }
        }
        (early, late, cases)
    }

    fn entries() -> Vec<Entry> {
        let oact = data("scenes/ydan_room_0.oact");
        let oact = Oact::new(&oact).unwrap();
        oact.entries().iter().copied().filter(|e| e.id == ACTOR_ID && e.params == 0).collect()
    }

    /// On one flat wall plane (through where each of the three settles, with its wall's normal) nothing can stop a dash but the
    /// target: the original reaches every target, and the port must agree on every one, with Link hanging 12 or 15 units off it.
    #[test]
    fn on_a_flat_wall_every_dash_agrees_with_the_float_original() {
        let real = data("scenes/ydan_scene.col");
        let freal = FloatCol::new(&real);
        let mut failures = Vec::new();
        for entry in entries() {
            let pos = entry.pos().map(f64::from);
            let yaw = bin(entry.rot_y);
            let (h, n) = freal.line(pos, [pos[0] - 60.0 * yaw.sin(), pos[1], pos[2] - 60.0 * yaw.cos()]).unwrap();
            let n = [(n[0] * 32767.0).round() as i16, 0, (n[2] * 32767.0).round() as i16];
            let blob = flat_wall([h[0], pos[1], h[2]], n);
            let mut words = vec![0u32; blob.len().div_ceil(4)];
            // SAFETY: plain bytes into an aligned buffer of at least their length.
            let bytes = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), blob.len()) };
            bytes.copy_from_slice(&blob);
            let col = Col::new_dynamic(bytes).unwrap();
            let fcol = FloatCol::new(bytes);
            for out in [12.0, 15.0, 17.0] {
                let (early, late, cases) = disagreements(&col, &fcol, entry, out);
                if !early.is_empty() || !late.is_empty() {
                    failures.push(format!("{:?} out {out}: {} of {cases} turn early, {} reach late; {:?}", entry.pos(), early.len(), late.len(), early.iter().chain(&late).take(4).collect::<Vec<_>>()));
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// The flat-wall agreement on walls at 45 degrees (each settle turned to the nearest odd multiple of 0x2000, its wall as far
    /// behind it as the real one): there both axes of the whole-unit probe line move, and a unit added per axis can cancel out.
    #[test]
    fn on_a_45_degree_flat_wall_every_dash_agrees_with_the_float_original() {
        let real = data("scenes/ydan_scene.col");
        let freal = FloatCol::new(&real);
        let mut failures = Vec::new();
        for entry in entries() {
            let pos = entry.pos().map(f64::from);
            let real_yaw = bin(entry.rot_y);
            let (h, _) = freal.line(pos, [pos[0] - 60.0 * real_yaw.sin(), pos[1], pos[2] - 60.0 * real_yaw.cos()]).unwrap();
            let back = (h[0] - pos[0]).hypot(h[2] - pos[2]);
            let rot_y = ((i32::from(entry.rot_y) + 0x1000).div_euclid(0x4000) * 0x4000 + 0x2000) as i16;
            let entry = Entry { rot_y, ..entry };
            let yaw = bin(rot_y);
            let n = [(yaw.sin() * 32767.0).round() as i16, 0, (yaw.cos() * 32767.0).round() as i16];
            let blob = flat_wall([pos[0] - back * yaw.sin(), pos[1], pos[2] - back * yaw.cos()], n);
            let mut words = vec![0u32; blob.len().div_ceil(4)];
            // SAFETY: plain bytes into an aligned buffer of at least their length.
            let bytes = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), blob.len()) };
            bytes.copy_from_slice(&blob);
            let col = Col::new_dynamic(bytes).unwrap();
            let fcol = FloatCol::new(bytes);
            for out in [12.0, 15.0, 17.0] {
                let (early, late, cases) = disagreements(&col, &fcol, entry, out);
                if !early.is_empty() || !late.is_empty() {
                    failures.push(format!("{:?} yaw {rot_y:#x} out {out}: {} of {cases} turn early, {} reach late; {:?}", entry.pos(), early.len(), late.len(), early.iter().chain(&late).take(4).collect::<Vec<_>>()));
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// The same grid on the real mesh of room 0, as a report (`--ignored`): corners and face ends make the two disagree where a
    /// probe line grazes an edge, so the counts are printed in both directions, not asserted.
    #[test]
    #[ignore]
    fn on_the_real_mesh_report_the_disagreements_with_the_float_original() {
        let real = data("scenes/ydan_scene.col");
        let col = Col::new(&real).unwrap();
        let mut fcol = FloatCol::new(&real);
        fcol.edges = std::env::var("SW_NO_EDGES").is_err();
        for entry in entries() {
            for out in [12.0, 15.0] {
                let (early, late, cases) = disagreements(&col, &fcol, entry, out);
                println!("{:?} out {out}: {cases} cases, port turns where the original reaches {}, port reaches where it turns {}", entry.pos(), early.len(), late.len());
                for l in early.iter().take(3) { println!("  early {l}"); }
                for l in late.iter().take(3) { println!("  late {l}"); }
            }
        }
    }

}
