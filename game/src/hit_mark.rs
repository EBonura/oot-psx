//! `EffectSsHitMark` (`z_eff_ss_hitmark.c`) as `CollisionCheck_HitSolid` spawns it (`EffectSsHitMark_SpawnFixedScale`, scale 300) where a
//! blade strikes a hard collider: the white mark for the sword (`EFFECT_HITMARK_WHITE`, eight ticks), the dust mark for the Deku Stick
//! (`EFFECT_HITMARK_DUST`, sixteen). A blade in an enemy's flesh draws the white one too, and a blow on Link the red one. Each tick moves the mark one picture along its texture strip and its colours a step toward their
//! end values (`EffectSs_LerpInv`); `room::fx` draws the picture on a camera-facing quad at the hit point (`EffectSsHitMark_Draw`).
//!
//! [`Kind::Burst`] is another effect in the same pool: `EffectSsStone1` (`z_eff_ss_stone1.c`), where a seed or a Deku Nut strikes.
//!
//! Positions are whole units, no float. The state advances once per game tick ([`tick`]), as `EffectSs_UpdateAll` does: the life
//! counts down, the mark goes at -1, and the update runs while it lives.
//!
//! Not matched: the N64 blends the mark over the frame by its texel (`G_RM_ZB_CLD_SURF`); the PS1 adds it (`room::fx` splits the
//! `env`-to-`prim` blend into two added layers that sum to the colour times the texel).

/// `EFFECT_HITMARK_WHITE` and `EFFECT_HITMARK_DUST`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    White,
    Dust,
    Metal,
    /// `EFFECT_HITMARK_RED`: an attack that lands on Link (`COL_MATERIAL_HIT5`).
    Red,
    /// `EffectSsStone1`: a seed's or a nut's strike. Its last four pictures are specks with 3% of its light and are not kept.
    Burst,
}

/// `sDrawInfo` of `z_eff_ss_stone1.c` from its last entry, where the life starts: `prim` and `env` for each picture kept.
const BURST: [[[u8; 3]; 2]; 4] = [
    [[255, 255, 255], [0, 255, 255]],
    [[255, 255, 255], [0, 255, 0]],
    [[255, 255, 255], [255, 255, 0]],
    [[255, 255, 150], [255, 150, 0]],
];

/// `sColors` for the four types: the start `prim`, the start `env`, the end `prim`, the end `env`.
const COLORS: [[[u8; 3]; 4]; 4] = [
    [[255, 255, 255], [255, 255, 0], [255, 255, 255], [255, 0, 0]],
    [[255, 200, 100], [200, 150, 0], [150, 100, 0], [100, 50, 0]],
    [[255, 255, 255], [0, 255, 200], [255, 255, 255], [150, 0, 255]],
    [[255, 255, 255], [255, 0, 0], [255, 255, 0], [255, 0, 0]],
];
/// Marks alive at once: one blade bounces once per swing, so two is room enough.
const POOL: usize = 2;
/// `gEffHitMarkVtx`'s corners, x and y from -11 to 12 units, drawn at `rScale / 100` = 3 (`EffectSsHitMark_SpawnFixedScale`'s 300):
/// the quad's left/bottom and right/top edges from the hit point, in units.
pub const NEAR_EDGE: i32 = 11 * 3;
pub const FAR_EDGE: i32 = 12 * 3;
/// `gUnknownEffStoneVtx`'s, from -15 to 16 units at scale 3. From `BURST_FAR` units on the burst keeps its size on screen.
pub const BURST_EDGES: [i32; 2] = [15 * 3, 16 * 3];
pub const BURST_FAR: i32 = 1500;

#[derive(Clone, Copy)]
struct Mark {
    /// `life`: -1 is a free slot.
    life: i8,
    kind: Kind,
    pos: [i32; 3],
    /// `rTexIndex`: the picture of the strip.
    tex: u8,
    prim: [u8; 3],
    env: [u8; 3],
}

const FREE: Mark = Mark { life: -1, kind: Kind::White, pos: [0; 3], tex: 0, prim: [0; 3], env: [0; 3] };

static mut MARKS: [Mark; POOL] = [FREE; POOL];
/// Marks spawned (wrapping), for the journeys.
static mut SPAWNED: u8 = 0;

fn marks() -> &'static mut [Mark; POOL] {
    // SAFETY: single-threaded; no reference outlives the call that takes it.
    unsafe { &mut *core::ptr::addr_of_mut!(MARKS) }
}

/// `EffectSsHitMark_Init`: a mark of `kind` at `pos` (units). With every slot taken the oldest one (least life) gives way, as
/// `EffectSs_Spawn` takes the lowest-priority slot.
#[inline(never)]
#[optimize(size)]
pub fn spawn(pos: [i32; 3], kind: Kind) {
    let pool = marks();
    let mut slot = 0;
    let mut i = 1;
    while i < POOL {
        if pool[i].life < pool[slot].life {
            slot = i;
        }
        i += 1;
    }
    unsafe { SPAWNED = SPAWNED.wrapping_add(1) };
    if kind == Kind::Burst {
        // Spawned after the pass that ages the marks: its first picture is this tick's.
        pool[slot] = Mark { life: 3, kind, pos, tex: 0, prim: BURST[0][0], env: BURST[0][1] };
        return;
    }
    let colors = &COLORS[kind as usize];
    pool[slot] = Mark { life: if kind == Kind::Dust { 16 } else { 8 }, kind, pos, tex: 0, prim: colors[0], env: colors[1] };
}

/// The mark of a blow that throws Link along `yaw`, his feet at `pos`. The attack's contact on his cylinder is not kept: the mark goes
/// at his middle, on the attacker's side by the cylinder's radius. Resident: the Player image has no room for it.
#[inline(never)]
#[optimize(size)]
pub fn spawn_hurt(pos: [i32; 3], yaw: i16) {
    let out = |v: i32| 12 * v >> 12;
    spawn([pos[0] - out(crate::fixed::sin(yaw)), pos[1] + 30, pos[2] - out(crate::fixed::cos(yaw))], Kind::Red);
}

/// `EffectSs_LerpInv(a, b, weight)`: `a + (b - a) / weight`, the quotient truncated toward zero.
fn lerp_inv(a: u8, b: u8, weight: i32) -> u8 {
    if weight == 0 { b } else { (i32::from(a) + (i32::from(b) - i32::from(a)) / weight) as u8 }
}

/// One game tick of every mark (`EffectSs_UpdateAll`, then `EffectSsHitMark_Update`).
pub fn tick() {
    for mark in marks().iter_mut() {
        if mark.life < 0 {
            continue;
        }
        mark.life -= 1;
        if mark.life < 0 {
            continue;
        }
        let life = i32::from(mark.life);
        if mark.kind == Kind::Burst {
            mark.tex = (3 - life) as u8;
            [mark.prim, mark.env] = BURST[usize::from(mark.tex) & 3];
            continue;
        }
        mark.tex = if mark.kind == Kind::Dust { ((15 - life) / 2) as u8 } else { (7 - life) as u8 };
        if mark.tex != 0 {
            let end = &COLORS[mark.kind as usize];
            for c in 0..3 {
                mark.prim[c] = lerp_inv(mark.prim[c], end[2][c], life + 1);
                mark.env[c] = lerp_inv(mark.env[c], end[3][c], life + 1);
            }
        }
    }
}

/// Whether any mark is alive (the effect pass draws nothing otherwise).
pub fn live() -> bool {
    marks().iter().any(|mark| mark.life >= 0)
}

/// Each live mark's position, kind, picture (`rTexIndex`, 0..7 of its kind's eight) and its `prim` and `env` colours.
pub fn each(mut draw: impl FnMut([i32; 3], Kind, u8, [u8; 3], [u8; 3])) {
    for mark in marks().iter() {
        if mark.life >= 0 {
            draw(mark.pos, mark.kind, mark.tex, mark.prim, mark.env);
        }
    }
}

/// The journeys' word (`OOT_WALL_PROBE[7]`): live marks | the newest one's picture << 8 | its kind << 16 | marks spawned << 24.
pub fn probe() -> u32 {
    let pool = marks();
    let live = pool.iter().filter(|mark| mark.life >= 0).count() as u32;
    let newest = pool.iter().filter(|mark| mark.life >= 0).max_by_key(|mark| mark.life);
    live | newest.map_or(0, |mark| u32::from(mark.tex) << 8 | (mark.kind as u32) << 16) | u32::from(unsafe { SPAWNED }) << 24
}

/// Clear every mark (host tests).
pub fn reset() {
    *marks() = [FREE; POOL];
    unsafe { SPAWNED = 0 };
}
