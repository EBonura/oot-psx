//! Object_Kankyo type 0 (z_object_kankyo.c, `ObjectKankyo_Fairies` and `ObjectKankyo_DrawFairies`): Kokiri Forest's dust motes and
//! the fairies that come to circle Link once he has stood still a while.
//!
//! Kokiri Forest places one with params 0 in rooms 0 and 1 of the default layer (and of the night layer, which has no list of its
//! own), and in its cutscene layers 4 to 7; `ObjectKankyo_Init` keeps the first (`sIsSpawned`) and the actor is roomless
//! (`actor.room = -1`), so once Link has been in room 0 or 1 the effects stay with him through the scene. It runs 64 effects:
//! 32 to 63 are the motes, which blink and drift round the camera ([`draw_motes`], stateless, also drawn by the new game's flight);
//! 0 to 31 stay invisible until Link has stood still for 256 frames, then gather round him as trailing fairies ([`tick`], [`draw_play`]).
//!
//! The motes' code is inlined into both images that draw them, the Prologue's flight and Villager; the fairies' tick and the
//! gameplay draw are Villager's, called just after the prop roots. The state is a resident static read through out-of-line accessors.

use crate::actors::ActorSystem;
use crate::player::Player;
use psx_gte::math::Mat3I16;

/// `ACTOR_OBJECT_KANKYO`.
pub(crate) const OBJECT_KANKYO: u16 = 0x0097;

/// Each axis' phase step a frame (binary angle) per effect group `(i >> 1) & 3` (`ObjectKankyo_Fairies` state 1), the random steps
/// at their mean: 0.008, 0.05/2, 0.015 rad; 0.01/2, 0.05/2, 0.005/2; 0.01/2, 0.4/2, 0.004/2; 0.01/2, 0.08/2, 0.05/2.
const RATE: [[i32; 3]; 4] = [[83, 261, 156], [52, 261, 26], [52, 2086, 21], [52, 417, 261]];

/// The wrap box round the point 80 units in front of the eye: 130 units each way across, 50 up and down.
const HALF: [i32; 3] = [130, 50, 130];
const _: () = assert!(HALF[0] == HALF[2]);

/// The motes' colours by the effect's parity: env (the halo) and prim (the core), `gDPSetEnvColor` / `gDPSetPrimColor`.
const COLOURS: [((u8, u8, u8), (u8, u8, u8)); 2] = [((250, 180, 0), (255, 255, 155)), ((0, 100, 255), (255, 255, 255))];

/// Draw one effect: the dust mote model (`gKokiriDustMoteModelDL`, a quad 64 units square, scaled by `size` thousandths and by
/// alpha / 50 below 50) at view-space projection `(x, y, z)`, as a soft additive halo of its env colour round a core of its prim
/// colour, both dimmed by its alpha. True when it went in. The quad's texture (`gSun1Tex` through `gKokiriDustMoteMaterialDL`) lights
/// only its middle: retail shows a mote whose quad spans 30 px each way (RAM VI 30438, mote 50, 22 units out; picture VI 30447) as a
/// bright dot of about 3 px with a soft halo to about 8 px, so the halo is drawn a third of the quad's half size and the core an eighth.
/// N64 clipping at the near plane (10 units) drops a mote closer than that.
#[inline(always)]
fn draw_effect(proj_h: i32, (x, y, z): (i16, i16, i32), size: i32, alpha: i32, odd: bool) -> bool {
    if z < 10 {
        return true;
    }
    let w = (proj_h * 32 * size * alpha.min(50) / (1000 * 50 * z.max(1))).max(1);
    let a = |c: (u8, u8, u8)| (((c.0 as i32 * alpha) >> 9) as u8, ((c.1 as i32 * alpha) >> 9) as u8, ((c.2 as i32 * alpha) >> 9) as u8);
    let (halo, core) = COLOURS[usize::from(odd)];
    crate::room::fx::push_glow(z, x, y, (w / 3).max(1) as i16, a(halo), true) && crate::room::fx::push_glow(z - 1, x, y, (w >> 3).max(1) as i16, a(core), false)
}

/// The point the effects drift round: 80 units in front of `eye` along the view's forward row (`r.m[2]`).
#[inline(always)]
fn centre(r: &Mat3I16, eye: [i32; 3]) -> [i32; 3] {
    let f = &r.m[2];
    [eye[0] + (f[0] as i32 * 80 >> 12), eye[1] + (f[1] as i32 * 80 >> 12), eye[2] + (f[2] as i32 * 80 >> 12)]
}

/// `skeleton::cos16` for a table built at compile time.
const fn cos_const(a: i16) -> i16 {
    let u = (a as u16).wrapping_add(0x4000);
    let s0 = psx_gte::transform::sin_1_3_12(u >> 8) as i32;
    let s1 = psx_gte::transform::sin_1_3_12((u >> 8).wrapping_add(1)) as i32;
    (s0 + ((s1 - s0) * (u & 0xFF) as i32) / 256) as i16
}

/// What a mote's index alone decides, hashed from it.
#[derive(Clone, Copy)]
pub(crate) struct Mote {
    /// Each axis' phase at frame 0 and its cosine (Q12).
    phase: [i16; 3],
    cos: [i16; 3],
    /// Each axis' `speed / rate` in units, and where it starts.
    amp: [i16; 3],
    start: [i16; 3],
    /// Where its `alphaTimer` cycle starts, of 32.
    blink: u8,
}

impl Mote {
    pub(crate) const fn of(i: u32) -> Self {
        const fn next(mut h: u32) -> u32 {
            h ^= h >> 15;
            h = h.wrapping_mul(0x2C1B_3C6D);
            h ^ h >> 12
        }
        let mut h = next(i.wrapping_mul(0x9E37_79B9));
        // targetSpeed 0.5..2.1 units a frame (Q8).
        let speed = 128 + (h % 410) as i32;
        let mut m = Mote { phase: [0; 3], cos: [0; 3], amp: [0; 3], start: [0; 3], blink: 0 };
        let mut k = 0;
        while k < 3 {
            h = next(h);
            m.phase[k] = h as i16;
            m.cos[k] = cos_const(m.phase[k]);
            // speed / w in units: 65536 / 2 pi = 10430 binary-angle steps a radian.
            m.amp[k] = (speed * 10430 / RATE[(i as usize >> 1) & 3][k] >> 8) as i16;
            h = next(h);
            m.start[k] = (h % 1024) as i16;
            k += 1;
        }
        m.blink = (next(h) & 31) as u8;
        m
    }
}

/// [`Mote::of`] effects 32 to 63 for gameplay's draw, which runs every frame.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.rodata")]
static MOTES: [Mote; 32] = {
    let mut motes = [Mote::of(32); 32];
    let mut i = 1;
    while i < 32 {
        motes[i] = Mote::of(32 + i as u32);
        i += 1;
    }
    motes
};

/// Effects 32 to 63, the dust motes (`ObjectKankyo_Fairies` state 1, `ObjectKankyo_DrawFairies`), at `frame` for the view `r`, `t`
/// with the eye at `eye` (units). They drift round the point 80 units in front of the eye and wrap to the far side of the box
/// ([`HALF`]) round it; each blinks with its `alphaTimer` (alpha up 20 a frame for 16 frames of its 32 frame cycle, down 20 for the
/// other 16), in pale yellow on orange (even) or white on blue (odd). Each axis moves by `speed * sin(dirPhase)` with the phase stepped
/// at its group's rate ([`RATE`]); the movement is evaluated in closed form at `frame` (`speed / w * (cos(p0) - cos(p0 + w * frame))`)
/// from a start, phase and speed hashed from the index (`mote`: [`Mote::of`], or a table of it), so it keeps no state. Returns how many went in, and how many on screen the
/// room's packet pool refused (`<< 16`).
#[inline(always)]
pub(crate) fn draw_motes<M: core::borrow::Borrow<Mote>>(r: &Mat3I16, t: [i32; 3], proj_h: i32, eye: [i32; 3], frame: u32,
    mote: impl Fn(u32) -> M) -> u32 {
    let centre = centre(r, eye);
    // The box's low corner.
    let low: [i32; 3] = core::array::from_fn(|k| centre[k] - HALF[k]);
    let mut drawn = 0;
    for i in 32u32..64 {
        let m = mote(i);
        let m = m.borrow();
        let rate = &RATE[(i as usize >> 1) & 3];
        let p: [i32; 3] = core::array::from_fn(#[inline(always)] |k| {
            let now = m.phase[k].wrapping_add((frame as i32).wrapping_mul(rate[k]) as i16);
            let d = m.start[k] as i32 + (m.amp[k] as i32 * (m.cos[k] as i32 - crate::skeleton::cos16(now) as i32) >> 12) - low[k];
            // The wrap is by a constant on each axis, so it needs no divide.
            low[k] + if k == 1 { d.rem_euclid(2 * HALF[1]) } else { d.rem_euclid(2 * HALF[0]) }
        });
        let ph = (m.blink as u32).wrapping_add(frame) & 31;
        let alpha = if ph < 16 { (35 + 20 * ph as i32).min(255) } else { (255 - 20 * (ph as i32 - 15)).max(15) };
        let Some(at) = crate::project_world_point_inline(r, t, proj_h, p) else { continue };
        // `effects[i].size` 0.1.
        drawn += if draw_effect(proj_h, at, 100, alpha, i & 1 != 0) { 1 } else { 1 << 16 };
    }
    drawn
}

/// One of effects 0 to 31 (`ObjectKankyo` `effects[i]`), Q8 positions: `world` is `base + pos`.
#[derive(Clone, Copy)]
struct Fairy {
    world: [i32; 3],
    /// A leader's `base`: the centre of its circle, stepped toward Link.
    base: [i32; 3],
    /// A leader's `pos.y`.
    y: i32,
    dir: [i16; 3],
    /// `speed` and `targetSpeed`, Q8.
    speed: i16,
    target: i16,
    angle: i16,
    angle_vel: i16,
    /// A leader's `dirPhase.y` and its step `amplitude`, binary angle.
    phase: i16,
    amp: i16,
    alpha: u8,
    /// `size`, thousandths.
    size: u8,
    radius: u8,
    /// 1 drifting (invisible unless fading out), 2 trailing.
    state: u8,
}

const FAIRY: Fairy = Fairy { world: [0; 3], base: [0; 3], y: 0, dir: [0; 3], speed: 0, target: 0, angle: 0, angle_vel: 0, phase: 0, amp: 0,
    alpha: 0, size: 0, radius: 0, state: 0 };

/// Object_Kankyo's live state in Kokiri Forest. `words`, read by the journeys in gate builds: whether it is spawned, the motes drawn
/// in the last frame, the fairies trailing Link, the fairies drawn in the last frame, and the effects on screen in the last frame that
/// the room's packet pool had no room for.
#[repr(C)]
pub(crate) struct State {
    words: [u32; 5],
    /// Frames since it spawned (`alphaTimer`'s clock for the motes).
    frame: u32,
    /// `effects[i].timer`: frames Link has stood still (one clock for all, as they all reset together).
    timer: u16,
    /// `sTrailingFairies`: a fairy `i` leads when `i & mask` is 0.
    mask: u8,
    /// The effects are set up (`ObjectKankyo_Fairies` state 0, the frame after it spawns).
    ready: bool,
    random: u32,
    /// The last frame's eye (units) and forward row: where the drifting effects wrap.
    eye: [i32; 3],
    fwd: [i16; 3],
    fairies: [Fairy; 32],
}

/// All zero, so the static is in `.bss` and a reset clears it: [`tick`] sets the effects up on its first frame.
const NEW: State = State { words: [0; 5], frame: 0, timer: 0, mask: 0, ready: false, random: 0, eye: [0; 3], fwd: [0; 3],
    fairies: [FAIRY; 32] };

#[cfg_attr(feature = "gatelock", no_mangle)]
static mut OOT_KANKYO: State = NEW;

/// The state, out of line for the images that inline this module's code.
#[inline(never)]
fn state() -> &'static mut State {
    // SAFETY: single-threaded; each caller holds the one borrow for its own call. The address goes through `black_box` so the
    // call is kept (a constant result would be folded into the callers, which would then reach the static themselves).
    unsafe { &mut *core::hint::black_box(core::ptr::addr_of_mut!(OOT_KANKYO)) }
}

/// Whether the Deku Tree's ending plays Farore's part (scene layer 4 at `ENTR_KOKIRI_FOREST_0`): `ObjectKankyo_Fairies` raises no
/// effect there. Out of line: the ending is a resident static.
#[inline(never)]
fn farore_part() -> bool {
    unsafe { (*core::ptr::addr_of!(crate::ENDING)).as_ref().is_some_and(|e| e.layer == 4) }
}

/// The scene ends (`ObjectKankyo_Destroy`, and `sIsSpawned` with the overlay): the next scene spawns its own.
#[inline(always)]
pub(crate) fn reset() {
    // SAFETY: every field of `State` is valid all zero (`NEW`).
    unsafe { core::ptr::write_bytes(state() as *mut State, 0, 1) };
}

impl State {
    /// `Rand_ZeroOne() * n`, as an integer below `n`.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
    fn rand(&mut self, n: u32) -> u32 {
        let mut x = self.random;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.random = x;
        ((x >> 16) * n) >> 16
    }

    /// The drift centre of the last frame's view (Q8).
    #[inline(always)]
    fn centre_q8(&self) -> [i32; 3] {
        core::array::from_fn(|k| (self.eye[k] << 8) + ((self.fwd[k] as i32 * 80) >> 4))
    }
}

/// The sine of a binary angle, Q12, out of line for the fairies' frame.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
fn sin(a: i16) -> i32 {
    crate::skeleton::sin16(a) as i32
}

/// `Math_SmoothStepToF(v, target, 0.5, max, min)` in Q8.
#[inline(always)]
fn smooth_half(v: i32, target: i32, max: i32, min: i32) -> i32 {
    let d = target - v;
    let step = (d / 2).clamp(-max, max);
    if d.abs() <= min { target } else if step.abs() < min { v + min * d.signum() } else { v + step }
}

/// One frame of effects 0 to 31 (`ObjectKankyo_Fairies`) for the pool `props` and Link: spawns when the pool has a live Object_Kankyo
/// of params 0 (`ObjectKankyo_Init` case 0), then counts the frames he stands still (`velocity.x + y + z == -4`: on the ground, not
/// moving). After 256 the fairies set off: each picks a turn speed of 200 to 400 a frame either way, a radius of 15 to 65 and a wave
/// of 0.1 to 0.2 rad a frame, and one in every 2, 8 or 16 (`sTrailingFairies` 1, 7, 15 at 20%, 20%, 60%) leads; a leader's centre
/// steps toward a point 50 units over Link by up to 1 unit a frame, it circles that point and bobs, and its size grows to 0.25; each
/// other fairy takes the place the one before it had a frame earlier. Alpha climbs 1 a frame to 100. When Link moves, or after 1280
/// more frames, they scatter: speed 1.5, a new target speed, drifting as the motes do while their alpha falls 1 a frame.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[optimize(size)]
pub(crate) fn tick(props: &ActorSystem, player: &Player) {
    let s = state();
    if s.words[0] == 0 {
        if !props.alive_with(OBJECT_KANKYO, 0) {
            return;
        }
        s.words[0] = 1;
    }
    if farore_part() {
        return;
    }
    s.frame = s.frame.wrapping_add(1);
    let centre = s.centre_q8();
    if !s.ready {
        // State 0: round the drift centre, 80 units either way across, 30 up.
        s.ready = true;
        s.random = 0x2545_F491;
        for i in 0..32 {
            let offset = [s.rand(160) as i32 - 80, 30, s.rand(160) as i32 - 80];
            let target = 128 + s.rand(410) as i16;
            let dir = [s.rand(65536) as i16, s.rand(65536) as i16, s.rand(65536) as i16];
            let f = &mut s.fairies[i];
            f.world = core::array::from_fn(|k| centre[k] + (offset[k] << 8));
            f.target = target;
            f.dir = dir;
            f.size = 100;
            f.state = 1;
        }
    }
    let still = player.speed_xz == 0 && player.vel_y == -4 << 12;
    s.timer = if still { s.timer.saturating_add(1) } else { 0 };
    let trailing = s.fairies[0].state == 2;
    if trailing && (!still || s.timer > 1280) {
        s.timer = 0;
        for i in 0..32 {
            let target = 128 + s.rand(410) as i16;
            let f = &mut s.fairies[i];
            f.state = 1;
            f.speed = 384;
            f.target = target;
        }
    } else if !trailing && still && s.timer > 256 {
        s.timer = 0;
        let roll = s.rand(100);
        s.mask = if roll < 20 { 1 } else if roll < 40 { 7 } else { 15 };
        for i in 0..32 {
            let sign = if s.rand(2) == 0 { 1 } else { -1 };
            let angle_vel = sign * (200 + s.rand(200) as i16);
            let radius = 15 + s.rand(50) as u8;
            // (10..20) / 100 rad in binary angle.
            let amp = 1043 + s.rand(1043) as i16;
            let leads = i & s.mask as usize == 0;
            let f = &mut s.fairies[i];
            f.angle_vel = angle_vel;
            f.radius = radius;
            f.amp = amp;
            if leads {
                f.base = f.world;
                f.y = 0;
            }
            f.state = 2;
            f.target = 0;
        }
        return;
    }
    let goal = [player.pos[0], player.pos[1] + (50 << 8), player.pos[2]];
    let mut count = 0;
    // Last to first: a trailing fairy takes the place its leader had before this frame.
    for i in (0..32).rev() {
        let mask = s.mask as usize;
        let f = &mut s.fairies[i];
        if f.state == 2 {
            count += 1;
            f.alpha = (f.alpha + 1).min(100);
            if i & mask == 0 {
                f.size = (f.size + 1).min(250);
                f.base = core::array::from_fn(|k| smooth_half(f.base[k], goal[k], 256, 51));
                f.angle = f.angle.wrapping_add(f.angle_vel);
                f.y += sin(f.phase) >> 4;
                f.phase = f.phase.wrapping_add(f.amp);
                // `Math_SinS(angle - 0x8000)`, `Math_CosS(angle - 0x8000)`.
                let r = f.radius as i32;
                let (sx, cz) = (-sin(f.angle), -sin(f.angle.wrapping_add(0x4000)));
                f.world = [f.base[0] + (sx * r >> 4), f.base[1] + f.y, f.base[2] + (cz * r >> 4)];
            } else {
                f.size = f.size.saturating_sub(1).max(100);
                // `i` is above 0: effect 0 leads whatever the mask.
                s.fairies[i].world = s.fairies[i - 1].world;
            }
        } else {
            f.alpha = f.alpha.saturating_sub(1);
            f.size = f.size.saturating_sub(1).max(100);
            f.speed = smooth_half(f.speed as i32, f.target as i32, 51, 5) as i16;
            let rate = &RATE[(i >> 1) & 3];
            for k in 0..3 {
                f.world[k] += sin(f.dir[k]) * f.speed as i32 >> 12;
                f.dir[k] = f.dir[k].wrapping_add(rate[k] as i16);
                let half = HALF[k] << 8;
                let d = f.world[k] - centre[k];
                if d > half {
                    f.world[k] = centre[k] - half;
                } else if d < -half {
                    f.world[k] = centre[k] + half;
                }
            }
        }
    }
    s.words[2] = count;
}

/// Gameplay's draw of Object_Kankyo (`ObjectKankyo_DrawFairies`) for the view `r`, `t`: the motes and the visible fairies into the
/// frame's ordering table, once it has spawned. Keeps the eye for the next [`tick`].
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[optimize(size)]
pub(crate) fn draw_play(r: &Mat3I16, t: [i32; 3]) {
    let s = state();
    if s.words[0] == 0 || farore_part() {
        s.words[1] = 0;
        s.words[3] = 0;
        s.words[4] = 0;
        return;
    }
    // The eye, `-R^T t`.
    s.eye = core::array::from_fn(|k| -((r.m[0][k] as i32 * t[0] + r.m[1][k] as i32 * t[1] + r.m[2][k] as i32 * t[2]) >> 12));
    s.fwd = r.m[2];
    let proj_h = crate::room::proj_h();
    let motes = draw_motes(r, t, proj_h, s.eye, s.frame, |i| &MOTES[(i & 31) as usize]);
    let mut drawn = 0;
    for (i, f) in s.fairies.iter().enumerate() {
        if f.alpha == 0 {
            continue;
        }
        let Some(at) = crate::project_world_point(r, t, proj_h, f.world.map(|v| v >> 8)) else { continue };
        drawn += if draw_effect(proj_h, at, f.size as i32, f.alpha as i32, i & 1 != 0) { 1 } else { 1 << 16 };
    }
    s.words[1] = motes & 0xFFFF;
    s.words[3] = drawn & 0xFFFF;
    s.words[4] = (motes >> 16) + (drawn >> 16);
}
