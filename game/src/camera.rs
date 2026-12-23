//! Free-fly camera. Produces the GTE view rotation + translation that maps N64
//! world space (right-handed, Y-up) into PS1 view space (X-right, Y-down,
//! Z-forward), and walks an eye position around the room from the pad.
//!
//! The N64->PS1 conversion is the proven psn00b trick: build the look matrix
//! `rotY(yaw) * rotX(pitch)`, then negate rows 0 and 1. Row 1's negation flips
//! Y-up to Y-down; row 0's negation keeps screen winding consistent. Row 2
//! (forward) is left untouched, so it doubles as the world-space look direction.
//!
//! Controls (port 1):
//!   Left stick   move (forward/back + strafe)   Right stick  look (yaw/pitch)
//!   D-pad U/D    move forward / back            D-pad L/R    turn
//!   Square/Circle strafe left / right           Triangle/Cross  look up / down
//!   R1/L1        rise / descend

// `looking_at` / `view` / `load` drive the gameplay + title cameras; the free-fly
// `update` path is kept as a debug camera (unused by the current build).
#![allow(dead_code)]

use psx_math::Wide;
use psx_gte::math::{Mat3I16, Vec3I32};
use psx_gte::scene;
use psx_pad::{button, PadState};

/// Digital turn step per frame (256 per revolution).
const TURN_D: i16 = 3;
/// Digital move step per frame, world units.
const MOVE_D: i32 = 64;
/// Analog turn at full stick deflection (per frame).
const TURN_MAX: i32 = 5;
/// Analog move at full stick deflection (per frame).
const MOVE_MAX: i32 = 96;
/// Stick deadzone (centred sticks read ~0 after `*_centered()`).
const DEADZONE: i16 = 18;
/// Pitch clamp (256/rev): ±48 ~= ±67 degrees, so the view never flips over.
const PITCH_LIMIT: i16 = 48;

pub struct Camera {
    /// Eye position in world space (whole units; `eye_q4 >> 4`).
    pub eye: [i32; 3],
    /// Eye position in Q4 (world * 16). The view translation is formed from
    /// this so the eye does not snap to whole world units as it moves: with
    /// H=180 a 1-unit eye step is ~1.5px at Link's depth, and truncating the
    /// orbiting eye made the whole frame shiver by that much frame to frame.
    pub eye_q4: [i32; 3],
    /// Yaw, 256 per revolution (free-wrapping).
    pub yaw: u16,
    /// Pitch, 256 per revolution, clamped to ±[`PITCH_LIMIT`].
    pub pitch: i16,
}

impl Camera {
    /// Place the eye `dist` behind `target` along the initial look direction.
    pub fn looking_at(target: [i32; 3], dist: i32, yaw: u16, pitch: i16) -> Self {
        let mut cam = Self {
            eye: target,
            eye_q4: [target[0] << 4, target[1] << 4, target[2] << 4],
            yaw,
            pitch,
        };
        let r = cam.render_rotation();
        // eye = target - forward * dist  (forward = row 2 of the view matrix),
        // kept in Q4: 4.12 * dist = Q12, >> 8 leaves Q4.
        cam.eye_q4 = [
            (target[0] << 4) - ((r.m[2][0] as i32 * dist) >> 8),
            (target[1] << 4) - ((r.m[2][1] as i32 * dist) >> 8),
            (target[2] << 4) - ((r.m[2][2] as i32 * dist) >> 8),
        ];
        cam.eye = [cam.eye_q4[0] >> 4, cam.eye_q4[1] >> 4, cam.eye_q4[2] >> 4];
        cam
    }

    /// View rotation matrix with the N64->PS1 handedness fix applied.
    ///
    /// The rows of this matrix are the camera axes, so it is the TRANSPOSE of
    /// the camera's world orientation. For a camera yawed then pitched about
    /// its own X axis the orientation is `Ry(yaw) * Rx(pitch)`; its transpose
    /// is `Rx(-pitch) * Ry(-yaw)`, i.e. the pitch matrix must be composed on
    /// the LEFT. The old `rotate_y(yaw) * rotate_x(pitch)` order pitched about
    /// the WORLD X axis instead, which rolled the horizon by up to the full
    /// pitch angle whenever the yaw was not 0/180 -- the "tilted camera" seen
    /// in Kokiri Forest, where the spawn faces roughly -X. With the corrected
    /// order the world up vector always projects to screen x = 0.
    fn render_rotation(&self) -> Mat3I16 {
        let look = Mat3I16::rotate_x(self.pitch as u16).mul(&Mat3I16::rotate_y(self.yaw));
        let mut r = look;
        let mut j = 0;
        while j < 3 {
            r.m[0][j] = -r.m[0][j];
            r.m[1][j] = -r.m[1][j];
            j += 1;
        }
        r
    }

    /// The view rotation + translation (`T = -R·eye`) this camera feeds the GTE.
    /// Exposed so other passes (e.g. skeletal models) can compose onto it.
    pub fn view(&self) -> (Mat3I16, [i32; 3]) {
        let r = self.render_rotation();
        // T = -R . eye, rounded from the Q4 eye (4.12 * Q4 = Q16).
        let t = [
            -dot_q4(&r.m[0], &self.eye_q4),
            -dot_q4(&r.m[1], &self.eye_q4),
            -dot_q4(&r.m[2], &self.eye_q4),
        ];
        (r, t)
    }

    /// Apply one frame of pad input (analog sticks if present, else digital).
    pub fn update(&mut self, state: &PadState) {
        let pad = state.buttons;

        // ── look ──
        if state.mode.has_sticks() {
            let (rx, ry) = state.sticks.right_centered();
            self.yaw = self.yaw.wrapping_add_signed(turn_from_stick(rx));
            self.adjust_pitch(-pitch_from_stick(ry)); // stick up = look up
        }
        if pad.is_held(button::LEFT) {
            self.yaw = self.yaw.wrapping_add_signed(-TURN_D);
        }
        if pad.is_held(button::RIGHT) {
            self.yaw = self.yaw.wrapping_add_signed(TURN_D);
        }
        if pad.is_held(button::TRIANGLE) {
            self.adjust_pitch(-TURN_D);
        }
        if pad.is_held(button::CROSS) {
            self.adjust_pitch(TURN_D);
        }

        // ── move (on the horizontal plane: yaw drives motion, pitch only the
        // view, so forward never dives into the floor) ──
        let r = self.render_rotation();
        let fwd = [r.m[2][0] as i32, 0, r.m[2][2] as i32];
        let right = [-r.m[0][0] as i32, 0, -r.m[0][2] as i32];

        if state.mode.has_sticks() {
            let (lx, ly) = state.sticks.left_centered();
            self.translate(fwd, move_from_stick(-ly)); // stick up = forward
            self.translate(right, move_from_stick(lx));
        }
        if pad.is_held(button::UP) {
            self.translate(fwd, MOVE_D);
        }
        if pad.is_held(button::DOWN) {
            self.translate(fwd, -MOVE_D);
        }
        if pad.is_held(button::SQUARE) {
            self.translate(right, -MOVE_D);
        }
        if pad.is_held(button::CIRCLE) {
            self.translate(right, MOVE_D);
        }

        // ── vertical ──
        if pad.is_held(button::R1) {
            self.translate([0, 1 << 12, 0], MOVE_D);
        }
        if pad.is_held(button::L1) {
            self.translate([0, 1 << 12, 0], -MOVE_D);
        }
    }

    #[inline]
    fn adjust_pitch(&mut self, delta: i16) {
        self.pitch = (self.pitch + delta).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    #[inline]
    fn translate(&mut self, dir: [i32; 3], speed: i32) {
        if speed == 0 {
            return;
        }
        self.eye_q4[0] += (dir[0] * speed) >> 8;
        self.eye_q4[1] += (dir[1] * speed) >> 8;
        self.eye_q4[2] += (dir[2] * speed) >> 8;
        self.eye = [self.eye_q4[0] >> 4, self.eye_q4[1] >> 4, self.eye_q4[2] >> 4];
    }

    /// Load this camera's rotation + translation into the GTE. Call once per
    /// frame before projecting room geometry.
    pub fn load(&self) {
        let (r, t) = self.view();
        scene::load_rotation(&r);
        scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
    }
}

/// 4.12 row . Q4 vector, rounded to whole units (`(row . v + 2^15) >> 16`).
/// i64 products: a far eye (|v| ~ 10000 * 16) times 4096 overflows i32.
#[inline]
fn dot_q4(row: &[i16; 3], v: &[i32; 3]) -> i32 {
    Wide::mul(row[0] as i32, v[0]).mul_add(row[1] as i32, v[1]).mul_add(row[2] as i32, v[2]).plus(1 << 15).shr_i32(16)
}

/// Stick deflection (-128..127) -> per-frame yaw delta, with deadzone.
#[inline]
fn turn_from_stick(v: i16) -> i16 {
    if v.abs() < DEADZONE {
        0
    } else {
        ((v as i32 * TURN_MAX) / 128) as i16
    }
}

/// Stick deflection -> per-frame pitch delta.
#[inline]
fn pitch_from_stick(v: i16) -> i16 {
    if v.abs() < DEADZONE {
        0
    } else {
        ((v as i32 * TURN_MAX) / 128) as i16
    }
}

/// Stick deflection -> per-frame translation speed.
#[inline]
fn move_from_stick(v: i16) -> i32 {
    if v.abs() < DEADZONE {
        0
    } else {
        (v as i32 * MOVE_MAX) / 128
    }
}
