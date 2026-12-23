//! Navi in the opening cutscenes (`EnElf` while `csCtx.actorCues[8]` is set, `z_en_elf.c`).
//!
//! Her target is the channel-8 cue's position; the actor adds a hover offset that depends on the cue's
//! action id (`func_80A0461C`: id 4 hovers like `func_80A01C38` case 9, id 3 case 6, id 1 case 10, anything
//! else case 0), chases the sum with a 0.2 gain and limited speed (`func_80A02C98`), or, for id 1, only chases
//! in height and sits on the target in x and z (`func_80A02EC0`). One call to [`NaviCs::tick`] is one 20 Hz
//! actor update; it keeps running while the cutscene clock waits on a text box. Positions are Q8 world units.
//!
//! Her wings and glow keep their own clocks, as `EnElf` does: `SkelAnime_Update` advances `gFairyAnim` by the hover case's
//! `playSpeed` on every update (`func_80A03AB0`; 2 for case 6, cue id 3, else 1) and `timer` counts updates
//! (`func_80A053F0`), which pulses the glow (`EnElf_OverrideLimbDraw`), with or without a cue and while a text box holds the
//! cutscene frame.

use crate::fixed;

const ONE: i32 = 256;

/// One hover case of `func_80A01C38`: radius and height of the offset, and how fast its two phases turn.
struct Hover {
    radius: i32,
    height: i32,
    xz_step: u16,
    y_step: u16,
}

/// The hover case an actor cue action id selects.
fn hover_for(id: u16) -> Hover {
    if id == 4 {
        Hover { radius: 10, height: 3, xz_step: 0x200, y_step: 0x1000 }
    } else if id == 3 {
        Hover { radius: 20, height: 60, xz_step: 0x800, y_step: 0x1000 }
    } else if id == 1 {
        Hover { radius: 0, height: 5, xz_step: 0, y_step: 0x400 }
    } else {
        Hover { radius: 20, height: 5, xz_step: 0x200, y_step: 0x400 }
    }
}

/// Navi's position and velocity (Q8) and the two phases of her hover (`unk_2AC` around, `unk_2AA` up and down).
pub struct NaviCs {
    pos: [i32; 3],
    vel: [i32; 3],
    xz_phase: u16,
    y_phase: u16,
    /// `timer`, the wing clip's frame (`skelAnime.curFrame`, whole frames: both speeds are whole) and its last step.
    timer: u32,
    wing: u32,
    step: u32,
    /// Her position before the last update (Q8), to draw her between updates.
    prev: [i32; 3],
}

/// The chase velocity toward `target`: a fifth of the distance, at most 20 units a tick.
fn chase(target: i32, pos: i32) -> i32 {
    ((target - pos) / 5).clamp(-20 * ONE, 20 * ONE)
}

/// One update of a fairy (Q8 position and velocity, her two hover phases) toward the cue `(position in world units, action id)`:
/// the script's fairies and play's Navi under a channel-8 cue ([`crate::navi::Navi::cue`]) share it.
#[inline(never)]
#[optimize(size)]
pub fn chase_cue(pos: &mut [i32; 3], vel: &mut [i32; 3], [xz_phase, y_phase]: [&mut u16; 2], (target, id): ([i32; 3], u16)) {
    let hover = hover_for(id);
    let offset = [
        fixed::sin(*xz_phase as i16) * hover.radius >> 4,
        fixed::sin(*y_phase as i16) * hover.height >> 4,
        fixed::cos(*xz_phase as i16) * hover.radius >> 4,
    ];
    *xz_phase = xz_phase.wrapping_add(hover.xz_step);
    *y_phase = y_phase.wrapping_add(hover.y_step);
    for axis in 0..3 {
        let goal = target[axis] * ONE + offset[axis];
        if axis != 1 && id == 1 {
            (vel[axis], pos[axis]) = (0, goal);
        } else {
            let step = if axis == 1 { 32 * ONE } else { ONE * 3 / 2 };
            // Math_StepToF.
            vel[axis] += (chase(goal, pos[axis]) - vel[axis]).clamp(-step, step);
            pos[axis] += vel[axis] * 3 / 2;
        }
    }
}

impl NaviCs {
    /// Navi at `start` (world units), the first cue's position.
    pub fn new(start: [i32; 3]) -> NaviCs {
        let pos = start.map(|v| v * ONE);
        NaviCs { pos, vel: [0; 3], xz_phase: 0, y_phase: 0, timer: 0, wing: 0, step: 1, prev: pos }
    }

    /// One update toward the cue `(position in world units, action id)`; no cue leaves her where she is.
    #[inline(always)]
    fn tick(&mut self, cue: Option<([i32; 3], u16)>) {
        let Some(cue) = cue else { return };
        chase_cue(&mut self.pos, &mut self.vel, [&mut self.xz_phase, &mut self.y_phase], cue);
    }

    /// Where to draw her, in world units, `frac` (Q12) of the way from her position before the last update to the one after it: her
    /// updates come at the cutscene's 20 Hz, the pictures at any rate, so each picture shows her where she was at its own time.
    #[inline]
    fn pos_at(&self, frac: i32) -> [i32; 3] {
        let frac = frac.clamp(0, 4096);
        [0, 1, 2].map(|i| (self.prev[i] + ((self.pos[i] - self.prev[i]) * frac >> 12)) >> 8)
    }

    /// One update toward the cue, shared by the opening and the Deku Tree ending.
    #[inline(always)]
    pub fn follow(&mut self, cue: Option<([i32; 3], u16)>) {
        self.tick(cue);
    }

    /// Her position in world units after the last update ([`NaviCs::follow`] leaves `prev` alone, so `pos_at(0)` would hold her
    /// where she started).
    #[inline(always)]
    pub fn units(&self) -> [i32; 3] {
        self.pos.map(|v| v >> 8)
    }
}

/// The channel-8 cue of a cutscene is Navi's: the cutscene calls these three, so each is compiled once.
impl NaviCs {
    /// Navi on the first cue of `script`, `lift` units above it (the actor spawns above where it is sent).
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
    pub fn start(script: Option<&crate::titlecam::TitleCam>, lift: i32) -> NaviCs {
        let at = script.and_then(|s| s.actor_cue(8, 0)).map_or([0; 3], |c| [c.0[0], c.0[1] + lift, c.0[2]]);
        NaviCs::new(at)
    }

    /// One 20 Hz update at cutscene frame `frame`.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
    pub fn update(&mut self, script: Option<&crate::titlecam::TitleCam>, frame: u32) {
        let cue = script.and_then(|s| s.actor_cue(8, frame)).map(|c| (c.0, c.2));
        self.prev = self.pos;
        self.timer = self.timer.wrapping_add(1);
        self.step = if cue.map_or(false, |c| c.1 == 3) { 2 } else { 1 };
        self.wing = self.wing.wrapping_add(self.step);
        self.tick(cue);
    }

    /// Her `(timer, wing frame)` in Q12, `tick_frac` (Q12) of the way through the last update, as [`NaviCs::pos_at`] places her: the
    /// clocks run on between updates, so the wings move by the same amount in every picture whatever the frame time.
    #[inline(always)]
    fn look(&self, tick_frac: i32) -> (u32, u32) {
        let back = 4096 - tick_frac.clamp(0, 4096) as u32;
        ((self.timer << 12).wrapping_sub(back), (self.wing << 12).wrapping_sub(self.step * back))
    }

    /// Where to draw her and her `(timer, wing frame, yaw)` (see [`NaviCs::look`]) at `frame`, `tick_frac` (Q12) past its update, or
    /// `None` while the script gives her no cue. The yaw is `shape.rot.y`, which `EnElf_UpdateLights` sets every update to the yaw of
    /// her velocity (`Math_Atan2S(velocity.z, velocity.x)`; 0 when she stands, as on a cue of action 1).
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
    pub fn draw_at(&self, script: &crate::titlecam::TitleCam, frame: u32, tick_frac: i32) -> Option<([i32; 3], (u32, u32, i16))> {
        let (timer, wing) = self.look(tick_frac);
        let yaw = fixed::yaw_of(self.vel[0], self.vel[2]);
        script.actor_cue(8, frame).map(|_| (self.pos_at(tick_frac), (timer, wing, yaw)))
    }
}

/// The cutscene frame of the flight after which the village's Kokiri fairies run: retail loads room 0 at frame 347 (its En_Ko
/// appear then) and each fairy's hover phase reads 3 ticks at frame 352 and 204 at frame 553 (RAM, `unk_2AC` / 0x200).
pub const KOKIRI_FAIRY_SPAWN: u32 = 349;

/// A Kokiri fairy (`FAIRY_KOKIRI`, `func_80A0353C`) `ticks` updates after it spawned: its offset (Q8 world units) from the point
/// 52 units over its owner, and its yaw. Every Kokiri fairy runs hover case 0 of `func_80A01C38` in lockstep, so one answer serves
/// them all. Each tick `func_80A02A20` takes the circle point (20 units round, 0x200 a tick; 5 up and down, 0x400 a tick), then
/// `func_80A02C98` steers toward it: velocity 0.2 of the gap (the 1.5 step and 20 clamps never bite at these speeds) and
/// `Actor_UpdatePos` moves 1.5 times the velocity, so the fairy trails the point by a fixed lag. Its yaw is its velocity's
/// (`unk_2BC`). The lag settles within 32 ticks, so those are replayed. Matches retail RAM within 0.1 unit and 0.3 degrees
/// over frames 523..573.
pub fn kokiri_hover(ticks: u32) -> ([i32; 3], i16) {
    let hover = hover_for(0);
    let point = |i: u32| {
        let (xz, y) = ((i as u16).wrapping_mul(hover.xz_step) as i16, (i as u16).wrapping_mul(hover.y_step) as i16);
        [fixed::sin(xz) * hover.radius >> 4, fixed::sin(y) * hover.height >> 4, fixed::cos(xz) * hover.radius >> 4]
    };
    let first = ticks.wrapping_sub(32);
    let (mut p, mut v) = (point(first), [0; 3]);
    for k in 0..32 {
        let t = point(first.wrapping_add(k));
        for a in 0..3 {
            v[a] = (t[a] - p[a]) / 5;
            p[a] += v[a] * 3 / 2;
        }
    }
    (p, fixed::yaw_of(v[0], v[2]))
}

/// Navi's yaw in [`idle_hover`] at `frame`: the way the hover circle carries her (its tangent), as `EnElf_UpdateLights` turns her to
/// her velocity.
pub fn idle_hover_yaw(frame: u32) -> i16 {
    let xz = (frame as u16).wrapping_mul(hover_for(0).xz_step) as i16;
    fixed::yaw_of(fixed::cos(xz), -fixed::sin(xz))
}

/// Navi over `at` (world units) with no cue of her own, `frame` updates after she appeared: hover case 0 of `func_80A01C38`
/// (`func_80A02A20`: a 20-unit circle turning 0x200 a tick, a 5-unit bob turning 0x400), as she idles over Link's head in a
/// cutscene that gives her no channel-8 cue (`func_80A0461C`). The chase that trails the point is left out: at these speeds
/// she stays within a few units of it.
#[inline(always)]
pub fn idle_hover(at: [i32; 3], frame: u32) -> [i32; 3] {
    let hover = hover_for(0);
    let (xz, y) = ((frame as u16).wrapping_mul(hover.xz_step) as i16, (frame as u16).wrapping_mul(hover.y_step) as i16);
    [
        at[0] + (fixed::sin(xz) * hover.radius >> 12),
        at[1] + (fixed::sin(y) * hover.height >> 12),
        at[2] + (fixed::cos(xz) * hover.radius >> 12),
    ]
}

#[cfg(test)]
mod motion_tests {
    use super::*;

    #[test]
    fn cutscene_cue_one_snaps_only_xz_and_releases_from_rest() {
        let mut n = NaviCs::new([0; 3]);
        n.follow(Some(([500, -200, -500], 3)));
        assert_eq!(n.vel, [384, -5120, -384]);
        assert_eq!(n.pos, [576, -7680, -576]);
        n.follow(None);
        assert_eq!(n.pos, [576, -7680, -576]);
        n.follow(Some(([250, 100, -150], 1)));
        // Step at most 32 units vertically from a velocity of -20.
        assert_eq!(n.vel, [0, 12 * ONE, 0]);
        assert_eq!(n.pos, [250 * ONE, -12 * ONE, -150 * ONE]);
        n.follow(Some(([-100, 100, 100], 4)));
        assert_eq!(n.vel, [-384, 20 * ONE, 384]);
    }
}

/// gFairyAnim has ten frames, six unique poses and two mirrored wing pairs.
/// Keep the NFX2 disc layout and reconstruct every original corner at draw.
pub const WING_FRAME: [u8; 10] = [0, 1, 2, 3, 2, 0, 4, 2, 5, 2];
pub type Wings = [[[[i16; 3]; 4]; 2]; 6];

#[inline(always)]
pub fn load_wings(poses: &mut Wings, data: &[u8]) {
    for (frame, &slot) in WING_FRAME.iter().enumerate() {
        for pair in 0..2 {
            // SAFETY: NFX2 has four 24-byte wings per frame. Copy the
            // unaligned bytes into aligned i16s on the little-endian PS1.
            let src = &data[96 * frame + 48 * pair..][..24];
            let dst = &mut poses[slot as usize][pair];
            unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), dst.as_mut_ptr().cast(), 24) };
        }
    }
}

#[inline(always)]
pub fn wing_corner(wing: usize, [x, y, z]: [i16; 3]) -> [i32; 3] {
    let x = i32::from(x);
    [if wing & 1 != 0 { -x } else { x }, i32::from(y), i32::from(z)]
}

#[test]
fn all_ten_fairy_frames_keep_every_original_corner() {
    let bytes = include_bytes!("../../data/actors/navi_fx.nfx");
    assert_eq!(&bytes[..8], b"NFX2\x0a\0\x04\0");
    let data = &bytes[1288..];
    assert!(data.len() == 96 * WING_FRAME.len() || data.len() == 96 * WING_FRAME.len() + 128);
    let mut poses: Wings = [[[[0; 3]; 4]; 2]; 6];
    load_wings(&mut poses, data);
    for (f, &slot) in WING_FRAME.iter().enumerate() {
        for wing in 0..4 {
            for corner in 0..4 {
                let offset = 96 * f + 24 * wing + 6 * corner;
                let want = [0, 2, 4].map(|i| i32::from(i16::from_le_bytes([data[offset + i], data[offset + i + 1]])));
                assert_eq!(wing_corner(wing, poses[slot as usize][wing >> 1][corner]), want);
            }
        }
    }
}
