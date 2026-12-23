//! Link in the water as it is seen and heard: the splashes, ripples and bubbles `z_player.c` spawns (`func_8083CFA8`, `func_8083D6EC`), with
//! the sounds of entering, leaving, diving and coming up, and the body pitch of a dive (`unk_6C2`).
//!
//! The effects are `EffectSsGSplash`, `EffectSsGRipple` and `EffectSsBubble` with their own life, growth and fade; the root limb's pitch is
//! `Player_OverrideLimbDrawGameplayCommon`'s. All of it is in the Dive image (`scene_actors::dive`), so it is there in the rooms with water.
//! The state of the last tick is compared with this one's, so nothing here reaches into the Player's own code.
//!
//! Not matched: the soft sprites' shared
//! pool of 100, and `Audio_SetBaseFilter`'s muffled sounds under water.
use crate::collision::WaterBox;
use crate::player::Player;
use crate::{fixed, skeleton::{self, Pose}};
use psx_gte::math::{Mat3I16, Vec3I16};

const SPLASHES: usize = 4;
const RIPPLES: usize = 6;
const BUBBLES: usize = 12;
/// `NA_SE_EV_DIVE_INTO_WATER`, `NA_SE_EV_JUMP_OUT_WATER`, `NA_SE_PL_DIVE_BUBBLE`, `NA_SE_PL_FACE_UP`, `NA_SE_PL_SWIM`.
const SFX_INTO: u16 = 0x2889;
const SFX_OUT: u16 = 0x288A;
const SFX_DIVE: u16 = 0x0864;
const SFX_FACE_UP: u16 = 0x0863;
const SFX_SWIM: u16 = 0x0839;
/// `PLAYER_LIMB_WAIST` less one.
const WAIST: usize = 1;

/// `EffectSsGSplash`: a billboard of eight pictures.
#[derive(Clone, Copy)]
pub struct Splash {
    /// Ticks left, 0 is a free slot.
    life: u8,
    kind: u8,
    /// `rgScale`: 400 draws the picture at its size in units.
    pub scale: i16,
    pub pos: [i16; 3],
}

/// `EffectSsGRipple`: a ring that lies on the surface.
#[derive(Clone, Copy)]
pub struct Ripple {
    life: u8,
    pub alpha: u8,
    /// `rRadius`: 400 draws the picture at its size in units.
    pub radius: i16,
    max: i16,
    pub pos: [i16; 3],
}

/// `EffectSsBubble`.
#[derive(Clone, Copy)]
pub struct Bubble {
    /// `rScale`, hundredths; 0 is a free slot.
    pub scale: u8,
    pub picture: u8,
    vel: i16,
    origin: [i16; 2],
    /// Quarters of a unit; the height is Q8.
    pub x: i16,
    pub z: i16,
    pub y: i32,
}

struct State {
    splashes: [Splash; SPLASHES],
    ripples: [Ripple; RIPPLES],
    bubbles: [Bubble; BUBBLES],
    seed: u32,
    /// `unk_854`, Q8: the waist's way since the last ripple.
    moved: i32,
    /// `unk_A88`: the waist on the last tick, from Link's origin, hundredths of a unit, and that origin.
    waist: [i32; 3],
    origin: [i32; 3],
    /// The clip's frame on the last tick.
    frame: i32,
    /// `unk_6C2` once the dive is over and it runs back to 0.
    pitch: i16,
    /// The last tick: swimming, and the dive's stage (0 on the surface).
    swimming: bool,
    stage: u8,
    /// No tick since the room came in.
    fresh: bool,
}

const EMPTY: State = State {
    splashes: [Splash { life: 0, kind: 0, scale: 0, pos: [0; 3] }; SPLASHES],
    ripples: [Ripple { life: 0, alpha: 0, radius: 0, max: 0, pos: [0; 3] }; RIPPLES],
    bubbles: [Bubble { scale: 0, picture: 0, vel: 0, origin: [0; 2], x: 0, z: 0, y: 0 }; BUBBLES],
    seed: 0x5EED_0A7E,
    moved: 0,
    waist: [0; 3],
    origin: [0; 3],
    frame: 0,
    pitch: 0,
    swimming: false,
    stage: 0,
    fresh: true,
};
/// In the Dive image, not resident: each install reads it fresh from the disc, so nothing of the last room's water is left.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.rodata")]
static mut STATE: State = EMPTY;

/// The frame's camera (rotation, translation, projection) and whether Link draws behind the water's surface.
pub type View<'a> = (&'a Mat3I16, [i32; 3], u16, bool, &'a [WaterBox]);

/// The journeys' word: splashes spawned | ripples << 8 | bubbles << 16 | the pitch's top byte << 24.
#[no_mangle]
pub static mut OOT_WATER_FX: u32 = 0;

/// Out of line: the image's own data is reached by one whole address, not by fields off a shared upper half (overlay-compose refuses
/// those in an image that installs anywhere, and the compiler would see through a plain return).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
fn state() -> &'static mut State {
    // SAFETY: single-threaded; no reference outlives the root that takes it.
    unsafe { &mut *core::hint::black_box(core::ptr::addr_of_mut!(STATE)) }
}

/// `Rand_ZeroOne` as a fraction of 1 << 16.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
fn rand16(seed: &mut u32) -> i32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 16) as i32
}

#[inline(always)]
fn count(shift: u32) {
    // SAFETY: single-threaded.
    unsafe { OOT_WATER_FX = OOT_WATER_FX & !(0xFF << shift) | (OOT_WATER_FX + (1 << shift)) & (0xFF << shift) };
}

impl State {
    /// `EffectSsGSplash_Spawn`.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
    #[optimize(size)]
    fn splash(&mut self, pos: [i16; 3], kind: u8, scale: i16) {
        let mut at = 0;
        for i in 1..SPLASHES {
            if self.splashes[i].life < self.splashes[at].life {
                at = i;
            }
        }
        self.splashes[at] = Splash { life: 9, kind, scale, pos };
        count(0);
    }

    /// `EffectSsGRipple_Spawn`. Initial life above 21 delays drawing and growth.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
    #[optimize(size)]
    fn ripple(&mut self, pos: [i16; 3], radius: i16, max: i16, delay: u8) {
        let mut at = 0;
        for i in 1..RIPPLES {
            if self.ripples[i].life < self.ripples[at].life {
                at = i;
            }
        }
        self.ripples[at] = Ripple { life: 21 + delay, alpha: 255, radius, max, pos };
        count(8);
    }

    /// EnIshi_Fly, ROCK_SMALL. All three rings start at the splash point.
    #[inline(always)]
    fn rock(&mut self, pos: [i16; 3]) {
        self.splash(pos, 0, 350);
        self.ripple(pos, 150, 650, 0);
        self.ripple(pos, 400, 800, 4);
        self.ripple(pos, 500, 1100, 8);
    }

    /// `func_8083CFA8`: a splash at the waist on the surface when Link moves through it faster than 2 units a tick (`speed`, Q12) and
    /// it is within 80 units of his feet.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
    #[optimize(size)]
    fn break_surface(&mut self, link: &Player, speed: i32, scale: i32) -> bool {
        let depth = link.water_depth();
        if speed.abs() <= 2 * fixed::ONE || depth <= crate::player::swim::NO_WATER / 2 || depth >= 80 * 256 {
            return false;
        }
        let pos = self.over_waist(link, depth);
        self.splash(pos, u8::from(speed.abs() > 10 * fixed::ONE), scale as i16);
        true
    }

    #[inline(always)]
    fn over_waist(&self, link: &Player, depth: i32) -> [i16; 3] {
        let o = link.pos_units();
        [(o[0] + self.waist[0] / 100) as i16, ((link.pos[1] + depth) >> 8) as i16, (o[2] + self.waist[2] / 100) as i16]
    }

    /// What Link did since the last tick: the splashes and their sounds, the ripples round a swimmer and the bubbles he leaves.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
    #[optimize(size)]
    fn follow(&mut self, link: &Player, pose: &Pose) {
        let waist = pose.pos[WAIST];
        let origin = link.pos_units().map(|v| v * 100);
        let (was, now) = (self.waist, waist);
        self.waist = waist;
        let (swimming, stage, frame) = (link.is_swimming(), link.dive_stage(), link.anim.frame);
        let (was_swimming, was_stage, was_frame) = (self.swimming, self.stage, self.frame);
        let was_origin = self.origin;
        self.origin = origin;
        (self.swimming, self.stage, self.frame) = (swimming, stage, frame);
        if core::mem::replace(&mut self.fresh, false) {
            return;
        }
        use crate::sfx::play_if_held as play;
        let vy = link.vel_y;
        if swimming && !was_swimming {
            // func_8083D36C
            if self.break_surface(link, vy, 500) {
                play(SFX_INTO);
            }
        } else if was_swimming && !swimming && !link.climbs_out() {
            // func_8083D0A8, from func_8083D53C
            if self.break_surface(link, vy, 500) {
                play(SFX_OUT);
            }
        }
        // Player_Action_80845668: frame 30 of swimer_swim_15step_up.
        if link.climbs_out() && was_frame < 30 * fixed::ONE && frame >= 30 * fixed::ONE && self.break_surface(link, 10 * fixed::ONE, 500) {
            play(SFX_OUT);
        }
        if stage != was_stage {
            // func_8083D12C: into the dive, and out of it.
            if stage == crate::player::dive::STAGE_START {
                play(SFX_DIVE);
            } else if stage == crate::player::dive::STAGE_SURFACE && self.break_surface(link, vy, 500) {
                play(SFX_FACE_UP);
            }
        }
        // func_8084D530: the stroke's sound as the clip comes round.
        if stage == 0 && link.strokes() && frame < was_frame {
            play(SFX_SWIM);
        }
        // func_8083D6EC, in a water box only.
        let depth = link.water_depth();
        if depth <= 0 {
            return;
        }
        let surface = (link.pos[1] + depth) >> 8;
        if depth < 50 * 256 {
            let way: i32 = (0..3).map(|c| (origin[c] + now[c] - was_origin[c] - was[c]).abs()).sum();
            self.moved += way.min(400);
            if self.moved > 1500 {
                self.moved = 0;
                let at = link.pos_units();
                let (dx, dz) = (rand16(&mut self.seed) * 10 >> 16, rand16(&mut self.seed) * 10 >> 16);
                self.ripple([(at[0] + dx) as i16, surface as i16, (at[2] + dz) as i16], 100, 500, 0);
                if link.speed_xz > 4 * fixed::ONE && !swimming && surface * 100 < origin[1] + now[1] {
                    let scale = (link.speed_xz * 50 >> 12) + (depth * 5 >> 8);
                    self.break_surface(link, 20 * fixed::ONE, scale);
                }
            }
        }
        if depth > 40 * 256 {
            let bubbles = if vy > -fixed::ONE || link.on_ground { i32::from(rand16(&mut self.seed) < 65536 / 5) } else { -vy * 2 >> 12 };
            for _ in 0..bubbles {
                self.bubble(link.pos);
            }
        }
    }

    /// `EffectSsBubble_Spawn(pos, 20, 10, 20, 0.13)`.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
    #[optimize(size)]
    fn bubble(&mut self, at: [i32; 3]) {
        let seed = &mut self.seed;
        // SEGMENTED_TO_VIRTUAL evaluates the picture draw twice. Both
        // textures have the same segment, the second draw picks the offset.
        rand16(seed);
        let picture = u8::from(rand16(seed) >= 32768);
        let mut spread = |units: i32| ((rand16(seed) - 32768) * units) >> 8;
        let (x, y, z) = ((at[0] + spread(20)) >> 6, at[1] + 20 * 256 + spread(10), (at[2] + spread(20)) >> 6);
        let scale = (13 * 256 + 13 * (spread(1) + 128) / 2 >> 8) as u8;
        if let Some(slot) = self.bubbles.iter_mut().find(|b| b.scale == 0) {
            *slot = Bubble { scale, picture, vel: 0, origin: [x as i16, z as i16], x: x as i16, z: z as i16, y };
            count(16);
        }
    }

    /// `EffectSs_UpdateAll` for the three kinds.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
    #[optimize(size)]
    fn age(&mut self, water: &[WaterBox], room: u8) {
        for i in 0..SPLASHES {
            let s = &mut self.splashes[i];
            if s.life == 0 {
                continue;
            }
            s.life -= 1;
            // EffectSsGSplash_Update: the tall splash throws a smaller one off its top.
            if s.kind == 1 && s.life == 6 {
                let (mut pos, scale) = (s.pos, s.scale);
                pos[1] += scale / 25;
                self.splash(pos, 2, scale / 2);
            }
        }
        for r in self.ripples.iter_mut().filter(|r| r.life > 0) {
            r.life -= 1;
            if r.life > 20 { continue; }
            // Math_SmoothStepToF(0.2, 30, 1) and (0.2, 15, 7) on whole numbers.
            let left = r.max - r.radius;
            r.radius += (left / 5).clamp(1, 30).min(left.max(0));
            r.alpha = r.alpha.saturating_sub((r.alpha.div_ceil(5)).clamp(7, 15));
        }
        for i in 0..BUBBLES {
            let b = &mut self.bubbles[i];
            if b.scale == 0 {
                continue;
            }
            // EffectSs_Update integrates the previous acceleration before
            // EffectSsBubble_Update queries the water at the bubble itself.
            b.y += i32::from(b.vel);
            let mut surface = None;
            for w in water {
                if w.covers::<2>(i32::from(b.x), i32::from(b.z), room) {
                    surface = Some(w.y_surface);
                    break;
                }
            }
            match surface {
                None => b.scale = 0,
                Some(y) if b.y > i32::from(y) << 8 => {
                    b.scale = 0;
                    let pos = [b.x >> 2, y, b.z >> 2];
                    self.ripple(pos, 0, 80, 0);
                }
                Some(_) => {
                    b.x = b.origin[0] + (rand16(&mut self.seed) * 3 >> 16) as i16 - 1;
                    b.vel += ((rand16(&mut self.seed) * 51 >> 16) - 15) as i16;
                    b.z = b.origin[1] + (rand16(&mut self.seed) * 3 >> 16) as i16 - 1;
                }
            }
        }
    }
}

/// `a` after `b` (`rot_math::mul`, once in the Dive image).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
fn turned(a: &Mat3I16, b: &Mat3I16) -> Mat3I16 {
    skeleton::rot_math::mul(a, b)
}

/// The dive's pitch on Link's pose (`Player_OverrideLimbDrawGameplayCommon`, the root limb: `Matrix_Translate` down by
/// `200 (1 - cos(unk_6C2))`, then `Matrix_RotateX(unk_6C2)`), in the actor's own frame: the whole pose turns about the root.
#[inline(always)]
pub fn pitch_pose(link: &Player, pose: &mut Pose) {
    let s = state();
    if link.dive_stage() != 0 {
        s.pitch = link.dive_pitch();
    } else {
        fixed::scaled_step_to_s(&mut s.pitch, 0, 400);
    }
    if s.pitch == 0 || !link.is_swimming() {
        s.pitch = 0;
        return;
    }
    let yaw = skeleton::rot_y16(link.shape_yaw);
    let back = skeleton::rot_y16(link.shape_yaw.wrapping_neg());
    let pitch = skeleton::rot_x16(s.pitch);
    let turn = turned(&turned(&yaw, &pitch), &back);
    let root = pose.pos[0];
    let drop = (i32::from(pitch.m[1][1]) - 4096) * 200 >> 12;
    for i in 0..usize::from(pose.num_limbs).min(pose.pos.len()) {
        let p = pose.pos[i];
        let off = turn.transform(Vec3I16::new((p[0] - root[0]) as i16, (p[1] - root[1]) as i16, (p[2] - root[2]) as i16));
        pose.pos[i] = [root[0] + off[0], root[1] + off[1] + drop, root[2] + off[2]];
        pose.rot[i] = turned(&turn, &pose.rot[i]);
    }
}

/// One tick of the water's effects after the Player tick, and their draw with the camera in the GTE.
#[inline(always)]
pub fn run(link: &Player, pose: &Pose, under: bool, water: &[WaterBox]) {
    let s = state();
    s.follow(link, pose);
    #[cfg(target_arch = "mips")]
    if let Some(pos) = crate::lift::take_rock_splash() {
        s.rock(pos);
        crate::sfx::play_if_held(0x28C5); // NA_SE_EV_DIVE_INTO_WATER_L
    }
    s.age(water, link.water_room);
    #[cfg(target_arch = "mips")]
    crate::room::fx::draw_water(&s.splashes, &s.ripples, &s.bubbles, under);
    #[cfg(not(target_arch = "mips"))]
    let _ = under;
}

impl Splash {
    /// The picture, 1 to 7 (`rgTexIdx` after the update), none once it is over.
    pub fn picture(&self) -> Option<u8> {
        (self.life > 0).then(|| (9 - self.life).min(7))
    }
    /// `rgPrimColorA`: 255 for the tall splash, 200 for the others.
    pub fn alpha(&self) -> i32 {
        if self.kind == 1 { 255 } else { 200 }
    }
}

impl Ripple {
    pub fn live(&self) -> bool {
        self.life > 0 && self.life <= 20
    }
}

/// Host cases can run in parallel. Even a local State writes the hardware
/// test counter, which the full pool test resets and reads.
#[cfg(test)]
pub(crate) static TEST_COUNTER: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub fn reset() {
    *state() = EMPTY;
    // SAFETY: single-threaded.
    unsafe { OOT_WATER_FX = 0 };
}

#[cfg(test)]
mod tests {
    use super::*;

    const POOL: WaterBox = WaterBox {
        x_min: -10, z_min: -10, x_length: 20, z_length: 20, y_surface: -905, props: 5,
    };

    #[test]
    fn thrown_stone_makes_one_splash_and_three_staggered_rings() {
        let _counter = TEST_COUNTER.lock().unwrap();
        let mut state = EMPTY;
        let pos = [1, -905, 2];
        state.rock(pos);
        assert_eq!((state.splashes[0].pos, state.splashes[0].scale), (pos, 350));
        for tick in 0..30 {
            state.age(&[POOL], 0);
            let visible = state.ripples.iter().filter(|r| r.live()).count();
            let expected = [0,4,8].into_iter().filter(|&start| (start..start + 20).contains(&tick)).count();
            assert_eq!(visible, expected, "tick {tick}");
            if tick < 8 { assert_eq!((state.ripples[2].radius, state.ripples[2].alpha), (500, 255)); }
        }
    }

    #[test]
    fn bubble_outside_an_enabled_pool_disappears_without_a_ripple() {
        let _counter = TEST_COUNTER.lock().unwrap();
        for (x, z, props) in [(-40, 0, 5), (40, 0, 5), (0, -40, 5), (0, 40, 5), (0, 0, 9), (0, 0, 0x45)] {
            let mut s = EMPTY;
            s.bubbles[0].scale = 13;
            s.bubbles[0].x = x;
            s.bubbles[0].z = z;
            s.age(&[WaterBox { props, ..POOL }], 5);
            assert_eq!(s.bubbles[0].scale, 0);
            assert!(!s.ripples.iter().any(Ripple::live));
            assert_eq!(s.seed, EMPTY.seed);
        }
    }

    #[test]
    fn bubble_tracks_the_switch_lowering_the_pool_at_its_own_position() {
        let _counter = TEST_COUNTER.lock().unwrap();
        let mut s = EMPTY;
        let b = &mut s.bubbles[0];
        b.scale = 13;
        b.x = -39;
        b.origin = [-36, 4];
        b.y = -905 * 256;
        // The surface itself is still underwater. The first acceleration
        // selected at this tick only moves the bubble on the next one.
        s.age(&[POOL], 5);
        assert_eq!(s.bubbles[0].scale, 13);
        assert_eq!(s.bubbles[0].y, -905 * 256);
        let (x, z) = (s.bubbles[0].x, s.bubbles[0].z);
        s.age(&[WaterBox { props: 9, ..POOL }, WaterBox { props: 0x3f, y_surface: -906, ..POOL }], 5);
        assert_eq!(s.bubbles[0].scale, 0);
        assert_eq!(s.ripples[0].pos, [x >> 2, -906, z >> 2]);
        assert_eq!(s.ripples[0].max, 80);
    }
}
