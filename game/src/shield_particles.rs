//! `EffectShieldParticle` (`z_eff_shield_particle.c`): the sparks of a blade or an arrow glancing off a shield or a wall
//! (`CollisionCheck_SpawnShieldParticles` for metal, `_SpawnShieldParticlesWood` for wood). Sixteen streaks fly from one point in random
//! directions, slow down, and shed their tails; the colour runs cyan, yellow, orange over eight ticks.
//!
//! Positions are Q8 units, no float. The state advances once per game tick ([`tick`]); [`streaks`] hands the drawing code each
//! streak's two ends and its colour (`room::fx` draws them as soft additive quads of the glow image).
//!
//! Metal contacts also publish the native blue light. The streaks still use additive
//! prim colour instead of blending each texel between env and prim.

use crate::fixed::{cos, sin};

/// The two inits are the same but for the light.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Metal,
    Wood,
}

const ELEMENTS: usize = 16;
/// `EffectShieldParticle`'s table holds three.
const POOL: usize = 3;
const DURATION: u8 = 8;
/// `deceleration` 2.1, `maxInitialSpeed` 35, `lengthCutoff` 30, in Q8.
const DECEL: i32 = 538;
const MAX_SPEED: i32 = 35 * 256;
const CUTOFF: i32 = 30 * 256;
/// `lightPoint` radius 300 (metal's halves each tick).
#[allow(dead_code)]
const LIGHT_RADIUS: i32 = 300;
/// `primColor` and `envColor`: start, mid, end (RGBA).
const PRIM: [[u8; 4]; 3] = [[0, 200, 255, 255], [255, 255, 128, 255], [255, 64, 0, 200]];
const ENV: [[u8; 4]; 3] = [[255, 255, 255, 255], [255, 255, 0, 255], [255, 0, 0, 255]];

#[derive(Clone, Copy)]
struct Element {
    speed: i32,
    end_x: i32,
    start_x: i32,
    end_dx: i32,
    start_dx: i32,
    yaw: u16,
    pitch: u16,
}

const ELEMENT: Element = Element { speed: 0, end_x: 0, start_x: 0, end_dx: 0, start_dx: 0, yaw: 0, pitch: 0 };

#[derive(Clone, Copy)]
struct Effect {
    live: bool,
    kind: Kind,
    timer: u8,
    pos: [i32; 3],
    elements: [Element; ELEMENTS],
}

const EFFECT: Effect = Effect { live: false, kind: Kind::Metal, timer: 0, pos: [0; 3], elements: [ELEMENT; ELEMENTS] };

static mut POOL_STATE: [Effect; POOL] = [EFFECT; POOL];
// Skip the pool on ordinary draws. All effects expire after DURATION + 1 ticks.
static mut METAL_TICKS: u8 = 0;
static mut SEED: u32 = 0x2545_F491;

/// `Rand_ZeroOne` as a 23-bit fraction (`1.0 == 1 << 23`).
fn zero_one() -> u32 {
    // SAFETY: single-threaded.
    let seed = unsafe { &mut *core::ptr::addr_of_mut!(SEED) };
    *seed = psx_fx::NrLcg::step(*seed);
    (*seed >> 8) & 0x007f_ffff
}

/// A full-turn s16 angle, `Rand_ZeroOne() * 65534`.
fn angle() -> u16 {
    ((zero_one() >> 7) * 65534 >> 16) as u16
}

/// `Math_StepToF(&value, 0.0f, step)`.
fn step_to_zero(value: i32, step: i32) -> i32 {
    if value > step {
        value - step
    } else if value < -step {
        value + step
    } else {
        0
    }
}

/// Start an effect at world `pos` (units): a streak count of sixteen, each with a random initial speed (half to all of the maximum)
/// and direction. Nothing happens when the three slots are busy (`Effect_Add` fails).
#[inline(never)]
pub fn spawn(pos: [i32; 3], kind: Kind) {
    // SAFETY: single-threaded.
    let pool = unsafe { &mut *core::ptr::addr_of_mut!(POOL_STATE) };
    let Some(effect) = pool.iter_mut().find(|effect| !effect.live) else { return };
    effect.live = true;
    effect.kind = kind;
    if kind == Kind::Metal { unsafe { METAL_TICKS = DURATION + 1; } }
    effect.timer = 0;
    effect.pos = pos;
    for element in &mut effect.elements {
        let speed = MAX_SPEED / 2 + ((zero_one() >> 8) as i32 * (MAX_SPEED / 2) >> 15);
        *element = Element { speed, end_dx: speed, yaw: angle(), pitch: angle(), ..ELEMENT };
    }
}

/// `EffectShieldParticle_Update` for every live effect: one game tick.
#[inline(never)]
pub fn tick() {
    unsafe { METAL_TICKS = METAL_TICKS.saturating_sub(1); }
    // SAFETY: single-threaded.
    for effect in unsafe { &mut *core::ptr::addr_of_mut!(POOL_STATE) }.iter_mut().filter(|effect| effect.live) {
        for e in &mut effect.elements {
            e.end_dx = step_to_zero(e.end_dx, DECEL);
            if e.start_dx > 0 {
                e.start_dx = step_to_zero(e.start_dx, DECEL);
            }
            e.end_x += e.end_dx;
            e.start_x += e.start_dx;
            if e.start_dx == 0 && CUTOFF < e.end_x - e.start_x {
                e.start_dx = e.speed;
            }
        }
        effect.timer += 1;
        effect.live = effect.timer <= DURATION;
    }
}

/// The colour `timer` ticks in: `prim` and `env` (RGBA), from start to mid over the first half of the duration and mid to end over the
/// second.
pub fn color(timer: u8) -> ([u8; 4], [u8; 4]) {
    let half = DURATION / 2;
    let (from, to, num) = if timer < half { (0, 1, timer) } else { (1, 2, (timer - half).min(half)) };
    let mix = |table: &[[u8; 4]; 3]| {
        core::array::from_fn(|i| {
            (i32::from(table[from][i]) + (i32::from(table[to][i]) - i32::from(table[from][i])) * i32::from(num) / i32::from(half)) as u8
        })
    };
    (mix(&PRIM), mix(&ENV))
}

/// Whether any effect is live.
pub fn live() -> bool {
    count() != 0
}

/// Live effects.
pub fn count() -> u8 {
    // SAFETY: single-threaded.
    unsafe { (*core::ptr::addr_of!(POOL_STATE)).iter().filter(|effect| effect.live).count() as u8 }
}

/// The greatest timer among the live effects (0 with none).
pub fn newest_timer() -> u8 {
    // SAFETY: single-threaded.
    unsafe { (*core::ptr::addr_of!(POOL_STATE)).iter().filter(|effect| effect.live).map(|effect| effect.timer).max().unwrap_or(0) }
}

/// Numeric samples only. No reference to a pool entry crosses the update.
#[inline(never)]
#[optimize(size)]
fn point(index: usize) -> Option<([i32; 3], i32, (u8, u8, u8))> {
    // SAFETY: the game owns the effect pool on one thread.
    let effect = unsafe { (*core::ptr::addr_of!(POOL_STATE)).get(index)? };
    (effect.live && effect.kind == Kind::Metal)
        .then(|| (effect.pos, LIGHT_RADIUS >> effect.timer, (0, 128, 255)))
}

#[inline(always)]
pub fn lights() -> impl Iterator<Item = ([i32; 3], i32, (u8, u8, u8))> {
    (0..if unsafe { METAL_TICKS } == 0 { 0 } else { POOL }).filter_map(point)
}

#[cfg(test)]
pub fn light_radius(index: usize) -> i32 {
    point(index).map_or(0, |(_, radius, _)| radius)
}

/// Each live streak as its two ends in world units (tail, head) and its colour: `prim` dimmed by its alpha, 128 being the glow image
/// as it is.
pub fn streaks(mut draw: impl FnMut([i32; 3], [i32; 3], (u8, u8, u8))) {
    // SAFETY: single-threaded.
    for effect in unsafe { &*core::ptr::addr_of!(POOL_STATE) }.iter().filter(|effect| effect.live) {
        let (prim, _) = color(effect.timer);
        let dim = |c: u8| (i32::from(c) * i32::from(prim[3]) >> 9) as u8;
        let rgb = (dim(prim[0]), dim(prim[1]), dim(prim[2]));
        for e in &effect.elements {
            // `Matrix_RotateY(yaw)`, `Matrix_RotateZ(pitch)`, then along x.
            let (yaw, pitch) = (e.yaw as i16, e.pitch as i16);
            let (flat, up) = (cos(pitch), sin(pitch));
            let dir = [flat * cos(yaw) >> 12, up, -(flat * sin(yaw) >> 12)];
            let at = |dist: i32| core::array::from_fn(|axis| effect.pos[axis] + (dir[axis] * dist >> 20));
            draw(at(e.start_x), at(e.end_x), rgb);
        }
    }
}

#[cfg(test)]
pub(crate) fn clear() {
    // SAFETY: single-threaded.
    unsafe { *core::ptr::addr_of_mut!(POOL_STATE) = [EFFECT; POOL]; METAL_TICKS = 0; };
}

/// One element's state: `(speed, end_x, start_x, end_dx, start_dx)`.
#[cfg(test)]
pub(crate) fn element(effect: usize, index: usize) -> (i32, i32, i32, i32, i32) {
    let e = unsafe { (*core::ptr::addr_of!(POOL_STATE))[effect].elements[index] };
    (e.speed, e.end_x, e.start_x, e.end_dx, e.start_dx)
}
