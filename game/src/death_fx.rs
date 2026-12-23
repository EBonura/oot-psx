//! Three soft-sprite effects of the enemies' hits and deaths, as `EffectSs_UpdateAll` runs them (the life counts down, the effect
//! goes at -1, the velocity takes the acceleration, the position the velocity, then the effect's own update):
//!
//! * [`flame`]: `EffectSsDeadDb` (`z_eff_ss_dead_db.c`), the flame strip of a dying enemy, ten pictures over its life, both colours
//!   falling by 10 a tick, `NA_SE_EN_EXTINCT` on its second picture when asked;
//! * [`dust`]: `EffectSsDust` (`z_eff_ss_dust.c`, update mode 0), the puff of eight pictures that grows by its step, drifting by a
//!   random acceleration of +-0.2 a tick on x and z;
//! * [`fragment`]: `EffectSsHahen` (`z_eff_ss_hahen.c`) with the default display list (`gEffFragments1DL`, a withered leaf), a
//!   tumbling triangle that falls under its own acceleration and goes once it is below Link's floor after its first ten ticks.
//!
//! The spawn helpers are the callers' ones in `z_effect_soft_sprite_old_init.c` (`EffectSsDeadDb_Spawn`, `EffectSsDust_Spawn` and
//! its `func_800286CC` family, `EffectSsHahen_SpawnBurst`). Positions are Q8 units, angles s16 binang, no float. `room::fx` draws
//! them (`draw_death_fx`); the Player tick advances them ([`tick`], beside the hit marks).
//!
//! Not matched: `EffectSs_Spawn`'s priority table (a full pool replaces its oldest effect of the kind, the original keeps 100 slots
//! of every kind together), the sound's position (it plays where Link hears it).

/// `NA_SE_EN_EXTINCT`.
pub const SFX_EXTINCT: u16 = 0x3878;
/// The pools: a dying Skulltula keeps seven flames alive, a pruned Big Deku Baba bursts fifteen leaves and its dust five puffs.
const FLAMES: usize = 8;
const PUFFS: usize = 22; // two feet per tick, including life zero.
const LEAVES: usize = 24;

#[derive(Clone, Copy)]
pub struct Flame {
    /// -1 is a free slot.
    pub life: i8,
    /// `rReg11`: the life it started with.
    total: i8,
    pub pos: [i32; 3],
    /// `rScale` (100 = the strip at its size) and `rScaleStep`.
    pub scale: i16,
    step: i16,
    /// `rTextIdx`, 0..9.
    pub tex: u8,
    pub prim: [u8; 3],
    pub env: [u8; 3],
    sfx: bool,
    /// Velocity and acceleration of half a unit a tick upward (En_Sw's) instead of none.
    rise: bool,
}

#[derive(Clone, Copy)]
pub struct Puff {
    pub life: i8,
    /// `rLifespan`.
    span: i8,
    /// `rDrawFlags`.
    pub flags: u8,
    /// `rTexIndex`, 0..7.
    pub tex: u8,
    pub pos: [i32; 3],
    // Q8. All dust lives ten updates. Initial speed <= 5, initial
    // acceleration <= 4, thereafter <= 1 per axis (including Gohma).
    vel: [i16; 3],
    accel: [i16; 3],
    pub prim: [u8; 3],
    pub env: [u8; 3],
    /// `rScale` (400 = the puff at its size: the original draws it at `rScale * 0.0025`) and `rScaleStep`.
    pub scale: i16,
    step: i16,
}

#[derive(Clone, Copy)]
pub struct Leaf {
    pub life: i16,
    /// `rMinLife`: the fragment may go at Link's floor once its life is under this.
    min_life: i16,
    pub pos: [i32; 3],
    /// Q8 for leaves and Q11 for lift pieces.
    vel: [i32; 3],
    /// Vertical acceleration, in the same units as velocity.
    accel_y: i32,
    /// `rPitch` and `rYaw`, hundredths of a radian (the draw turns them into binang).
    pub pitch: i16,
    pub yaw: i16,
    /// Scale in thousandths for leaves or 1/256 for the platform mesh.
    pub scale: i16,
    /// Zero for Hahen, otherwise Kakera pitch increment. Fits in the old padding.
    spin: u8,
}

const NO_FLAME: Flame = Flame { life: -1, total: 1, pos: [0; 3], scale: 0, step: 0, tex: 0, prim: [0; 3], env: [0; 3], sfx: false, rise: false };
const NO_PUFF: Puff =
    Puff { life: -1, span: 1, flags: 0, tex: 0, pos: [0; 3], vel: [0; 3], accel: [0; 3], prim: [0; 3], env: [0; 3], scale: 0, step: 0 };
const NO_LEAF: Leaf = Leaf { spin: 0, life: -1, min_life: 0, pos: [0; 3], vel: [0; 3], accel_y: 0, pitch: 0, yaw: 0, scale: 0 };

// Six particles share a whole-unit stick contact point and start time.
// Each web can have five bursts alive (ages 0..14, three ticks apart).
// ydan_room_3 places two walls and a floor, room 7 has two walls.
const WEB_BURSTS: usize = 5 * 3;

#[derive(Clone, Copy)]
struct WebFire {
    origin: [i16; 3],
    // Floor XZ, or horizontal and vertical in the wall's plane.
    velocity: [[i16; 2]; 6],
    yaw: i16,
    wall: bool,
    life: i8,
}
const NO_FIRE: WebFire = WebFire { yaw: 0, wall: false, origin: [0; 3], velocity: [[0; 2]; 6], life: -1 };

struct Pools {
    fire: [WebFire; WEB_BURSTS],
    flames: [Flame; FLAMES],
    puffs: [Puff; PUFFS],
    leaves: [Leaf; LEAVES],
    seed: u32,
    /// Effects spawned (wrapping), per kind, for the journeys.
    spawned: [u8; 3],
    // Occupies the padding after the three counters. Every producer wakes the pool.
    active: bool,
}

const EMPTY: Pools =
    Pools { fire: [NO_FIRE; WEB_BURSTS], flames: [NO_FLAME; FLAMES], puffs: [NO_PUFF; PUFFS], leaves: [NO_LEAF; LEAVES], seed: 0x3C6E_F372, spawned: [0; 3], active: false };
#[cfg(not(test))]
static mut POOLS: Pools = EMPTY;

#[cfg(not(test))]
fn pools() -> &'static mut Pools {
    // SAFETY: single-threaded; no reference outlives the call that takes it.
    unsafe { &mut *core::ptr::addr_of_mut!(POOLS) }
}

/// Host tests run on several threads at once, and the actors' tests spawn effects too: each thread has its own pools.
#[cfg(test)]
fn pools() -> &'static mut Pools {
    std::thread_local!(static POOLS: *mut Pools = Box::leak(Box::new(EMPTY)));
    // SAFETY: one thread's own pools; no reference outlives the call that takes it.
    POOLS.with(|p| unsafe { &mut **p })
}

/// `Rand_ZeroOne` as a fraction of 1 << 16.
fn rand16(p: &mut Pools) -> i32 {
    next16(&mut p.seed)
}

fn next16(seed: &mut u32) -> i32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 16) as i32
}

/// The slot for a new effect: a free one, else the one with the least life left.
#[inline(never)]
#[optimize(size)]
fn slot(lives: impl Iterator<Item = i32>) -> usize {
    let mut best = 0;
    let mut least = i32::MAX;
    for (i, life) in lives.enumerate() {
        if life < 0 {
            return i;
        }
        if life < least {
            least = life;
            best = i;
        }
    }
    best
}

/// `EffectSsDeadDb_Spawn` with no velocity or acceleration (every caller in the slice): a flame at `pos` (Q8), `scale` growing by
/// `step` a tick, the colours `prim` and `env`, `life` ticks (`arg14`), the extinction sound when `sfx`.
#[inline(never)]
#[optimize(size)]
pub fn flame(pos: [i32; 3], scale: i16, step: i16, prim: [u8; 3], env: [u8; 3], life: i8, sfx: bool, rise: bool) {
    let p = pools();
    let i = slot(p.flames.iter().map(|f| i32::from(f.life)));
    p.active = true;
    p.flames[i] = Flame { life, total: life.max(1), pos, scale, step, tex: 0, prim, env, sfx, rise };
    p.spawned[0] = p.spawned[0].wrapping_add(1);
}

/// `EffectSsDust_Spawn` (update mode 0): `flags` bit 2 shifts both colours by one random amount in -10..10.
#[inline(never)]
#[optimize(size)]
pub fn dust(pos: [i32; 3], vel: [i32; 3], accel: [i32; 3], prim: [u8; 3], env: [u8; 3], flags: u8, scale: i16, step: i16, life: i8) {
    let p = pools();
    let (mut prim, mut env) = (prim, env);
    if flags & 4 != 0 {
        // (s32)(Rand_ZeroOne() * 20 - 10), truncated toward zero.
        let off = (rand16(p) * 20 - 10 * 65536) / 65536;
        for c in 0..3 {
            prim[c] = (i32::from(prim[c]) + off) as u8;
            env[c] = (i32::from(env[c]) + off) as u8;
        }
    }
    debug_assert!(life <= 10 && vel.iter().all(|v| v.unsigned_abs() <= 1280) && accel.iter().all(|v| v.unsigned_abs() <= 1024));
    let vel = vel.map(|v| v as i16);
    let accel = accel.map(|v| v as i16);
    let i = slot(p.puffs.iter().map(|f| i32::from(f.life)));
    p.active = true;
    p.puffs[i] = Puff { life, span: life, flags, tex: 0, pos, vel, accel, prim, env, scale, step };
    p.spawned[1] = p.spawned[1].wrapping_add(1);
}

/// The dungeon and puzzle code run in different overlays. Inline the
/// common burst setup into each owner, keeping only values in the pool.
#[inline(always)]
fn web_burst(origin: [i16; 3], wall: Option<i16>, velocity: impl Fn([i32; 2]) -> [i16; 2]) {
    let p = pools();
    let i = slot(p.fire.iter().map(|g| i32::from(g.life)));
    let mut base = (rand16(p) * 0x2aaa) >> 16;
    p.active = true;
    let group = &mut p.fire[i];
    group.origin = origin;
    group.wall = wall.is_some();
    group.yaw = wall.unwrap_or(0);
    group.life = 14;
    for v in &mut group.velocity {
        // The signed base wraps each step. Truncate after adding the
        // fractional jitter, including when the sum crosses zero.
        let jitter = (next16(&mut p.seed) - 32768) * 0x1400;
        let sum = (i32::from(base as i16) << 15) + jitter;
        let angle = (sum / 32768) as i16;
        base += 0x2aaa;
        *v = velocity([crate::nf::sin_q15(angle), crate::nf::cos_q15(angle)]);
    }
    p.spawned[0] = p.spawned[0].wrapping_add(6);
}

/// BgYdanSp_BurnFloorWeb. Aim at a point on the rim. If that
/// point is within 84 units of the tip, use the opposite side.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
#[optimize(size)]
pub fn burn_floor_web(center: [i32; 3], home: [i32; 3]) {
    web_burst(home.map(|v| (v >> 8) as i16), None, |direction| {
        let mut dir = direction;
        // Q7 distances. The tip is within 70 units of the centre,
        // so the furthest target is 190 and all products fit i32.
        let distance = |[x, z]: [i32; 2]| {
            let dx = ((center[0] - home[0]) >> 1) + ((120 * x + 128) >> 8);
            let dz = ((center[2] - home[2]) >> 1) + ((120 * z + 128) >> 8);
            crate::fixed::isqrt(dx * dx + dz * dz)
        };
        let mut dist = distance(dir);
        if dist < 84 * 128 {
            dir = dir.map(|x| -x);
            dist = distance(dir);
        }
        dir.map(|x| (((x * dist) >> 3) * 7 / (120 * 2048)) as i16)
    });
}

/// BgYdanSp_BurnWallWeb. The target ring is 140 units above the
/// placement. Speed depends on the full 3D distance from ignition.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
pub fn burn_wall_web(at: [i32; 3], origin: [i16; 3], yaw: i16) {
    let sin = crate::nf::sin_q15(yaw);
    let cos = crate::nf::cos_q15(yaw);
    let [x, y, z] = origin.map(i32::from);
    let delta = [at[0] - x, at[1] + 140 - y, at[2] - z];
    // The stick plane test has no lower depth bound. Reduce precision
    // for distant tips before squaring. The room coordinates fit i16.
    let shift = if delta.iter().any(|v| v.abs() > 256) { 6 } else { 0 };
    web_burst(origin, Some(yaw), |mut dir| {
        let distance = |[u, v]: [i32; 2]| {
            let rim = |d: i32| (140 * d + 256) >> 9;
            let dx = ((delta[0] << 6) + rim((u * cos) >> 15)) >> shift;
            let dy = ((delta[1] << 6) + rim(v)) >> shift;
            let dz = ((delta[2] << 6) - rim((u * sin) >> 15)) >> shift;
            crate::fixed::isqrt(dx * dx + dy * dy + dz * dz) << shift
        };
        let mut dist = distance(dir);
        if dist < 91 * 64 {
            dir = dir.map(|x| -x);
            dist = distance(dir);
        }
        // Q15 direction times Q6 distance times 6.5 / 140, in Q8.
        dir.map(|x| (((x * dist.min(65535)) >> 4) * 13 / (140 * 1024)) as i16)
    });
}

/// BgYdanSp_FloorWebBreaking. The six Q8 offsets are the original radius
/// 60 sampled at multiples of 0x2AAA. Use the sagging web, not its home.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
#[optimize(size)]
pub fn break_web(at: [i32; 3]) {
    const RING: [(i16, i16); 6] = [
        (0, 15360), (13302, 7680), (13302, -7680),
        (0, -15360), (-13302, -7680), (-13302, 7680),
    ];
    for &(x, z) in &RING {
        let pos = [at[0] + i32::from(x), at[1] - 60 * 256, at[2] + i32::from(z)];
        dust(pos, [0; 3], [0; 3], [250; 3], [180; 3], 0, 1000, 10, 10);
    }
}

/// `sDustBrownPrim`, `sDustBrownEnv`.
const BROWN: ([u8; 3], [u8; 3]) = ([170, 130, 90], [100, 60, 20]);

/// `func_800286CC`: a still brown puff, lit, its colour shifted at random, ten ticks.
#[inline(never)]
#[optimize(size)]
pub fn brown(pos: [i32; 3], scale: i16, step: i16) {
    dust(pos, [0; 3], [0; 3], BROWN.0, BROWN.1, 5, scale, step, 10);
}

/// ObjLift_SpawnFragments, full-size variant. The 3x3 grid is world aligned
/// even though the platform itself is rotated. Store no room model pointers.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
pub fn break_lift(at: [i32; 3]) {
    let p = pools();
    for x in [1, 0, -1] {
        for z in [-1, 0, 1] {
            let pos = [at[0] + x * 3072, at[1], at[2] + z * 3072];
            let vel = [x * 19661, 6 * 2048 + ((rand16(p) * 10) >> 5), z * 19661];
            let spin = if rand16(p) < 32768 { 65 } else { 11 };
            let scale = 5 + ((rand16(p) * 5) >> 16) as i16;
            let pitch = ((rand16(p) * 32767) >> 16) as i16;
            let yaw = ((rand16(p) * 32767) >> 16) as i16;
            let i = slot(p.leaves.iter().map(|f| i32::from(f.life)));
            p.active = true;
            p.leaves[i] = Leaf { life: 50, min_life: 0, pos, vel, accel_y: 0, pitch, yaw, scale, spin };
        }
    }
    lift_dust(at);
}

/// ObjTsubo_AirBreak. Only Kokiri houses carry object_tsubo. The model
/// stays in the scene, never in one of the cross-frame effect records.
/// Kakera does not use Hahen's minimum life, so -1 distinguishes ceramic
/// pieces from Obj_Lift's wooden pieces even during a scene change.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_lift.text")]
#[optimize(size)]
pub fn break_pot(at: [i32; 3]) {
    let p = pools();
    p.active = true;
    let mut angle = 0i16;
    for _ in 0..15 {
        let x = crate::fixed::sin(angle);
        let z = crate::fixed::cos(angle);
        angle = angle.wrapping_add(0x4E20);
        let pos = [at[0] + (x >> 1), at[1] + 512 + ((rand16(p) * 5) >> 8), at[2] + (z >> 1)];
        let vel = [(x * 471) >> 9, 4096 + ((rand16(p) * 5) >> 5), (z * 471) >> 9];
        let spin = match rand16(p) { 0..=13107 => 155, 13108..=39321 => 65, _ => 11 };
        let scale = 15 + ((rand16(p) * 95) >> 16) as i16;
        let pitch = (rand16(p) >> 1) as i16;
        let yaw = (rand16(p) >> 1) as i16;
        let i = slot(p.leaves.iter().map(|f| i32::from(f.life)));
        p.leaves[i] = Leaf { life: 60, min_life: -1, pos, vel, accel_y: 0, pitch, yaw, scale, spin };
    }
    for _ in 0..5 {
        let pos = at.map(|x| x + spread(30));
        let scale = 20 + (rand16(pools()) >> 14) as i16;
        dust(pos, [0; 3], [0, 77, 0], BROWN.0, BROWN.1, 5, scale, 50, 10);
    }
}

/// EffectSsKakera_Update for the platform's flags 0x20 and 0x40. Position
/// advances before drag. Gravity first applies on the second movement.
/// Z takes the sign of its own noisy speed but both drag terms from Y.
#[inline(never)]
#[optimize(size)]
fn tumble(l: &mut Leaf, noise: [i32; 3], floor: i32) {
    l.pitch = l.pitch.wrapping_add(i16::from(l.spin));
    l.yaw = l.yaw.wrapping_add(match l.spin { 155 => 31, 65 => 11, _ => 3 });
    // Q11 speeds keep the Z sign test stable. As elsewhere, the world
    // position stays Q8. Gravity is -1 per update after the first.
    l.vel[1] += l.accel_y;
    for k in 0..3 {
        l.pos[k] += (l.vel[k] + 4) >> 3;
    }
    let ceramic = l.min_life < 0;
    l.accel_y = if ceramic { -240 * 8 } else { -2048 };
    let drag = |v: i32, sign: i32| {
        let square = v * v;
        let sum = (v << 11) + if sign > 0 { square } else { -square };
        // Shift before multiplying so 16.125 squared fits in signed words.
        ((if ceramic { 10 } else { 15 }) * (sum >> 4) + (1 << 16)) >> 17
    };
    let [x, y, z] = core::array::from_fn(|k| l.vel[k] - noise[k]);
    l.vel[0] -= drag(x, x);
    l.vel[1] -= drag(y, y);
    l.vel[2] -= drag(y, z);
    if l.pos[1] <= floor - (600 << 8) {
        l.life = 0;
    }
}

/// Room 2's full-size Obj_Lift calls func_80033480 with amountMinusOne=12.
/// Scatter in a cube about the impact, including Y. The floor ring instead
/// fixes Y and pushes the dust sideways. Keep this caller in the Puzzles image.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
pub fn lift_dust(at: [i32; 3]) {
    for _ in 0..13 {
        let pos = at.map(|v| v + spread(120));
        let scale = 120 + ((rand16(pools()) * 24) >> 16) as i16;
        dust(pos, [0; 3], [0, 77, 0], BROWN.0, BROWN.1, 5, scale, 100, 10);
    }
}

/// `Actor_SpawnFloorDustRing(play, actor, at, radius, amount_minus_1, weight, scale, step, lit)`: `amount_minus_1 + 1` brown
/// puffs on a ring of `radius` units around `at` (Q8 x, z) on the floor `floor` (Q8), rising at 0.3 +- 0.1, drifting at random by up
/// to `weight / 2`.
#[inline(never)]
#[optimize(size)]
pub fn floor_ring(at: [i32; 2], floor: i32, radius: i32, amount_minus_1: u8, weight: i32, scale: i16, step: i16, lit: bool) {
    // angle = (Rand_ZeroOne() - 0.5) * 2 * 3.14 radians, as binang (6.28 rad = 65495).
    let mut angle = (spread(65495) >> 8) as i16;
    let rise = 77 + spread(1) / 5;
    let step_angle = (65495 / (i32::from(amount_minus_1) + 1)) as i16;
    let mut i = 0;
    while i <= amount_minus_1 {
        let pos = [at[0] + ((radius * 256 * crate::nf::sin_q15(angle)) >> 15), floor, at[1] + ((radius * 256 * crate::nf::cos_q15(angle)) >> 15)];
        let accel = [spread(weight), rise, spread(weight)];
        // func_8002865C and func_800286CC both tint the dust. Only the latter requests lighting.
        dust(pos, [0; 3], accel, BROWN.0, BROWN.1, 4 | u8::from(lit), scale, step, 10);
        angle = angle.wrapping_add(step_angle);
        i += 1;
    }
}

/// `EffectSsHahen_SpawnBurst` with the default leaf: `count` fragments from `pos` (Q8), `burst` (Q8 units a tick) their speed,
/// `scale` + `Rand_S16Offset`'s `0..range` their size, `life` the ticks before Link's floor may end them.
#[inline(never)]
#[optimize(size)]
pub fn burst(pos: [i32; 3], burst: i32, scale: i16, range: i16, count: u8, life: i16) {
    let p = pools();
    let mut n = 0;
    while n < count {
        // velocity.x/z = (Rand_ZeroOne() - 0.5) * burst, velocity.y = (Rand_ZeroOne() * 0.5 + 0.5) * burst; accel.y = -0.07 * burst.
        let vx = ((rand16(p) - 32768) * burst) >> 16;
        let vz = ((rand16(p) - 32768) * burst) >> 16;
        let vy = ((rand16(p) / 2 + 32768) * burst) >> 16;
        let size = scale + ((rand16(p) * i32::from(range)) >> 16) as i16;
        leaf(p, pos, [vx, vy, vz], -(burst * 7) / 100, size, life);
        n += 1;
    }
}

/// `EffectSsHahen_Spawn` with the default leaf.
#[inline(never)]
#[optimize(size)]
pub fn fragment(pos: [i32; 3], vel: [i32; 3], accel_y: i32, scale: i16, life: i16) {
    leaf(pools(), pos, vel, accel_y, scale, life);
}

#[inline(never)]
#[optimize(size)]
fn leaf(p: &mut Pools, pos: [i32; 3], vel: [i32; 3], accel_y: i32, scale: i16, life: i16) {
    // rPitch = rYaw = Rand_ZeroOne() * 314.
    let pitch = ((rand16(p) * 314) >> 16) as i16;
    let yaw = ((rand16(p) * 314) >> 16) as i16;
    let i = slot(p.leaves.iter().map(|f| i32::from(f.life)));
    p.active = true;
    p.leaves[i] = Leaf { spin: 0, life: 200, min_life: 200 - life, pos, vel, accel_y, pitch, yaw, scale };
    p.spawned[2] = p.spawned[2].wrapping_add(1);
}

/// `(Rand_ZeroOne() - 0.5) * units` in Q8, from the effects' own sequence (the spawners' random placements).
#[inline(never)]
pub fn spread(units: i32) -> i32 {
    ((rand16(pools()) - 32768) * units) >> 8
}

/// One game tick of every effect; `floor` is Link's floor height (`player->actor.floorHeight`, Q8).
#[inline(never)]
#[optimize(size)]
pub fn tick(floor: i32) {
    let p = pools();
    if !p.active { return; }
    for group in &mut p.fire {
        if group.life >= 0 {
            group.life -= 1;
            // Picture one spans ages two and three. All six sounds
            // coincide at the same source on the non-positional mixer.
            if matches!(group.life, 11 | 12) { crate::sfx::play_id(SFX_EXTINCT); }
        }
    }
    for f in p.flames.iter_mut() {
        if f.life < 0 {
            continue;
        }
        f.life -= 1;
        if f.life < 0 {
            continue;
        }
        // (f32)((rReg11 - life) * 9) / rReg11, truncated.
        f.tex = (i32::from(f.total - f.life) * 9 / i32::from(f.total)) as u8;
        f.scale = f.scale.wrapping_add(f.step);
        if f.rise { f.pos[1] += (i32::from(f.total - f.life) + 1) << 7; }
        for c in 0..3 {
            f.prim[c] = f.prim[c].saturating_sub(10);
            f.env[c] = f.env[c].saturating_sub(10);
        }
        if f.sfx && f.tex == 1 {
            crate::sfx::play_id(SFX_EXTINCT);
        }
    }
    let mut k = 0;
    while k < PUFFS {
        let d = &mut p.puffs[k];
        k += 1;
        if d.life < 0 {
            continue;
        }
        d.life -= 1;
        if d.life < 0 {
            continue;
        }
        for c in 0..3 {
            d.vel[c] += d.accel[c];
            d.pos[c] += i32::from(d.vel[c]);
        }
        // accel.x/z = Rand_ZeroOne() * 0.4 - 0.2: Q8 0..102 - 51.
        let ax = ((rand16(p) * 102) >> 16) - 51;
        let az = ((rand16(p) * 102) >> 16) - 51;
        let d = &mut p.puffs[k - 1];
        d.accel[0] = ax as i16;
        d.accel[2] = az as i16;
        let (life, span) = (i32::from(d.life), i32::from(d.span));
        d.tex = if life <= span && life >= span - 7 {
            if span >= 5 { (span - life) as u8 } else { ((span - life) * (8 / span.max(1))) as u8 }
        } else {
            7
        };
        d.scale = d.scale.wrapping_add(d.step);
    }
    for l in p.leaves.iter_mut() {
        if l.life < 0 {
            continue;
        }
        l.life -= 1;
        if l.life < 0 {
            continue;
        }
        if l.spin != 0 {
            // rReg9=32 yields uniform noise in [-0.125, 0.125).
            let noise = core::array::from_fn(|_| (next16(&mut p.seed) >> 7) - 256);
            tumble(l, noise, floor);
            continue;
        }
        l.vel[1] += l.accel_y;
        for c in 0..3 {
            l.pos[c] += l.vel[c];
        }
        l.pitch = l.pitch.wrapping_add(55);
        l.yaw = l.yaw.wrapping_add(10);
        if l.pos[1] <= floor && l.life < l.min_life {
            l.life = 0;
        }
    }
    // SAFETY: single-threaded; the journeys read the word between frames.
    let word = pool_word(p);
    p.active = word >> 24 != 0;
    #[cfg(not(test))]
    unsafe { OOT_DEATH_FX = word; }
}

/// Whether any effect is alive (the effect pass draws nothing otherwise).
pub fn live() -> bool { pools().active }

/// The live effects, for the draw.
pub fn flames() -> impl Iterator<Item = Flame> {
    let p = pools();
    let fire = p.fire.iter().filter(|g| g.life >= 0).flat_map(|g| {
        let age = 14 - g.life as u8;
        let fade = age * 10;
        let origin = g.origin.map(|v| i32::from(v) << 8);
        let axis = if g.wall { [crate::nf::cos_q15(g.yaw), -crate::nf::sin_q15(g.yaw)] } else { [0; 2] };
        g.velocity.iter().map(move |&[u, v]| {
            let u = i32::from(u) * i32::from(age);
            let v = i32::from(v) * i32::from(age);
            let offset = if g.wall { [((u >> 2) * axis[0]) >> 13, v, ((u >> 2) * axis[1]) >> 13] } else { [u, 0, v] };
            let pos = [origin[0] + offset[0], origin[1] + offset[1], origin[2] + offset[2]];
            Flame { life: g.life, total: 14, pos, scale: 60 + 20 * i16::from(g.wall) + 6 * i16::from(age), step: 6,
                tex: age * 9 / 14, prim: [255 - fade, 255 - fade, 150 - fade], env: [255 - fade, 0, 0], sfx: true, rise: false }
        })
    });
    p.flames.iter().filter(|f| f.life >= 0).copied().chain(fire)
}
pub fn puffs() -> impl Iterator<Item = &'static Puff> {
    pools().puffs.iter().filter(|f| f.life >= 0)
}
pub fn leaves() -> impl Iterator<Item = &'static Leaf> {
    pools().leaves.iter().filter(|f| f.life >= 0 && f.spin == 0)
}
pub fn lift_fragments() -> impl Iterator<Item = &'static Leaf> {
    pools().leaves.iter().filter(|f| f.life >= 0 && f.spin != 0 && f.min_life == 0)
}
pub fn pot_fragments() -> impl Iterator<Item = &'static Leaf> {
    pools().leaves.iter().filter(|l| l.life >= 0 && l.spin != 0 && l.min_life < 0)
}

/// Hundredths of a radian (`rPitch * 0.01f`) as binang: 65536 / (2 pi) / 100 = 104.3 a unit.
pub fn binang(hundredths: i16) -> i16 {
    (i32::from(hundredths) * 10430 / 100) as i16
}

/// The journeys' word ([`OOT_DEATH_FX`], after every tick): flames spawned | puffs spawned << 8 | leaves spawned << 16 | live effects << 24.
pub fn probe() -> u32 { pool_word(pools()) }

fn pool_word(p: &Pools) -> u32 {
    let live = 6 * p.fire.iter().filter(|g| g.life >= 0).count()
        + p.flames.iter().filter(|f| f.life >= 0).count()
        + p.puffs.iter().filter(|f| f.life >= 0).count()
        + p.leaves.iter().filter(|f| f.life >= 0).count();
    u32::from(p.spawned[0]) | u32::from(p.spawned[1]) << 8 | u32::from(p.spawned[2]) << 16 | (live.min(255) as u32) << 24
}

/// [`probe`] after the last tick (the journeys read it, as they read `OOT_SKULLTULA_STATE`).
#[no_mangle]
pub static mut OOT_DEATH_FX: u32 = 0;

/// Clear every effect (host tests, a scene change).
pub fn reset() {
    let p = pools();
    p.fire = [NO_FIRE; WEB_BURSTS];
    p.flames = [NO_FLAME; FLAMES];
    p.puffs = [NO_PUFF; PUFFS];
    p.leaves = [NO_LEAF; LEAVES];
    p.spawned = [0; 3];
    p.active = false;
    // SAFETY: single-threaded scene reset. No later tick is required to clear stale counts.
    #[cfg(not(test))]
    unsafe { OOT_DEATH_FX = 0; }
}

/// Player_PostLimbDrawGameplay and func_8084269C. Child contact is
/// (200, 200, 0) in foot model space. The original jitters the left puff
/// at floor height but uses the actual right foot after drawing three
/// more random values. Positions passed to the effect pool are Q8.
#[cfg_attr(target_arch="mips", link_section=".overlay.oot_sword.text")]
#[inline(never)]
#[optimize(size)]
pub fn foot_pair(origin: [i32; 3], floor: i32, pose: &crate::skeleton::Pose, feet: [usize; 2]) {
    for (k, i) in feet.into_iter().enumerate() {
        let mut pos = origin;
        for axis in 0..3 {
            let row = pose.rot[i].m[axis];
            pos[axis] += (pose.pos[i][axis] * 64) / 25 + ((i32::from(row[0]) + i32::from(row[1])) >> 3);
            let offset = (rand16(pools()) * if axis == 1 { 5 } else { 7 }) >> 8;
            if k == 0 {
                if axis == 1 { pos[axis] = floor << 8; }
                pos[axis] += offset;
            }
        }
        brown(pos, 50, 30);
    }
}

#[test]
fn dust_left_puff_follows_the_floor_and_right_puff_follows_the_child_foot() {
    reset();
    let mut pose = crate::skeleton::Pose::new();
    pose.pos[5] = [100, 200, 300];
    pose.rot[5].m = [[0, 4096, 0], [-4096, 0, 0], [0, 0, 4096]];
    let origin = [256, 512, -256];
    foot_pair(origin, 19, &pose, [8, 5]);
    let mut effects = puffs();
    let left = effects.next().unwrap();
    let right = effects.next().unwrap();
    assert!((19*256..24*256).contains(&left.pos[1]));
    assert_eq!(right.pos, [1024, 512, 512]);
    for d in [left, right] {
        assert_eq!((d.life, d.flags, d.scale, d.step), (10, 5, 50, 30));
    }
    assert!(effects.next().is_none());
}

#[test]
fn dust_pool_tracks_last_live_tick_and_restarts_after_idle() {
    reset();
    assert!(!live());
    for _ in 0..3 {
        tick(0);
        assert!(!live());
        brown([0; 3], 50, 30);
        for _ in 0..10 {
            assert!(live());
            tick(0);
        }
        assert!(live());
        tick(0);
        assert!(!live());
        assert_eq!(probe() >> 24, 0);
    }
    assert_eq!(probe(), 3 << 8);
    reset();
    assert_eq!(probe(), 0);
}

#[test]
fn ceramic_impact() {
    reset();
    break_pot([0; 3]);
    assert_eq!(pot_fragments().count(), 15);
    assert_eq!(puffs().count(), 5);
    assert_eq!(lift_fragments().count() + leaves().count(), 0);
    let lead = *pot_fragments().next().unwrap();
    assert_eq!(lead.pos[2], 8 * 256);
    assert_eq!(lead.vel[2], 471 * 8);
    tick(0);
    assert_eq!(pot_fragments().next().unwrap().pos[2], 8 * 256 + 471);
    assert!(pot_fragments().all(|l| l.accel_y == -1920 && (15..110).contains(&l.scale)));
    for _ in 0..60 { tick(0); }
    assert_eq!(pot_fragments().count() + puffs().count(), 0);
    reset();
}
