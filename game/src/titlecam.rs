//! Title-screen cutscene camera (OTCM v1) runtime.
//!
//! Plays back the OoT title intro camera -- the eye/at spline choreography that
//! flies across Hyrule Field -- plus the Epona player path. The blob is produced
//! by the `--titlecam` extractor (`tools/oot-extract/src/cutscene.rs`), parsed
//! from `gHyruleFieldTitleScreenCs` in `spot00_scene`.
//!
//! `no_std`, no heap, no float: the blob is borrowed zero-copy via the same
//! `include_bytes_aligned!` pattern as [`crate::prm`]; camera positions are
//! `i32`, fov is 20.12 fixed point, and everything interpolates with integer
//! math. The look-at view matrix is built with the GTE's 256-per-revolution
//! sin/cos table and the same N64->PS1 handedness fix as [`crate::camera`]
//! (negate rows 0 and 1 of `rotY(yaw) * rotX(pitch)`).
//!
//! ## Evaluation model
//!
//! Each segment ("shot") is an eye spline + an at spline of equal logical
//! length. A point's `frames` field is the number of frames to interpolate
//! *into* that point from its predecessor. Given a global cutscene `frame`:
//!
//! 1. Pick the active segment: the last one whose `start_frame <= frame`
//!    (overlapping shots replace earlier ones, matching `z_demo.c`).
//! 2. Convert to a segment-local frame `frame - start_frame`, walk the points
//!    accumulating `frames`, and linearly interpolate between the bracketing
//!    pair. The first point's `frames` is treated as 0 (you start *at* it).
//!
//! This is a deliberately simpler reading than OoT's cubic B-spline
//! (`z_cutscene_spline.c`); see the porting notes in the integration recipe.
//!
//! ## Usage (title loop sketch)
//!
//! ```ignore
//! let tc = titlecam::TitleCam::new(TITLECAM_BLOB);
//! let mut frame: u32 = 0;
//! loop {
//!     if let Some(tc) = &tc {
//!         let (eye, at, _fov) = tc.eval(frame);
//!         let (r, t) = titlecam::look_at(eye, at);
//!         scene::load_rotation(&r);
//!         scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
//!         // render the Hyrule Field room here with the loaded view matrix ...
//!         frame += 1;
//!         if frame >= tc.total_frames() { frame = 0; }   // loop the intro
//!     }
//! }
//! ```

#![allow(dead_code)]

use psx_math::Wide;
use psx_gte::math::Mat3I16;

use crate::fixed;

// ── OTCM v1 record sizes (must match the extractor) ─────────────────────────

const HEADER_SIZE: usize = 24;
const SEGDESC_SIZE: usize = 16;
const CAMPOINT_SIZE: usize = 16;
const PLAYERCUE_SIZE: usize = 32;
const ACTORCUE_SIZE: usize = 36;

/// One camera spline point (16 B in the blob).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CamPoint {
    pub x: i16,
    pub y: i16,
    pub z: i16,
    pub roll: i8,
    pub is_last: u8,
    pub frames: u16,
    pub _pad: u16,
    /// viewAngle * 4096 (20.12 fixed point).
    pub fov: i32,
}

/// One segment ("shot") descriptor (16 B in the blob).
#[repr(C)]
#[derive(Clone, Copy)]
struct SegDesc {
    eye_start: u16,
    eye_count: u16,
    at_start: u16,
    at_count: u16,
    start_frame: i32,
    end_frame: i32,
}

/// One Epona path cue (32 B in the blob).
#[repr(C)]
#[derive(Clone, Copy)]
struct PlayerCue {
    start_frame: i16,
    end_frame: i16,
    rot_y: i16,
    /// CS actor-cue id: 36 = move (chase endPos from current pos), 64 = warp+move
    /// (snap to startPos then chase), 65 = warp+rear (snap, stay put).
    id: u16,
    start_x: i32,
    start_y: i32,
    start_z: i32,
    end_x: i32,
    end_y: i32,
    end_z: i32,
}

#[derive(Clone,Copy)]
pub struct PlayerCommand {pub id:u16,pub start:u16,pub end:u16,pub yaw:i16,pub from:[i32;3],pub to:[i32;3]}

/// One preserved non-player actor cue. The current extractor writes channel 8,
/// used by Navi in the new-game intro scripts.
#[repr(C)]
#[derive(Clone, Copy)]
struct ActorCue {
    start_frame: i16,
    end_frame: i16,
    rot_y: i16,
    id: u16,
    channel: u16,
    _pad: u16,
    start_x: i32,
    start_y: i32,
    start_z: i32,
    end_x: i32,
    end_y: i32,
    end_z: i32,
}

// ── Faithful cubic B-spline camera (z_cutscene_spline.c + Camera_Demo1) ──────

/// Fixed-point unit for the spline's fractional frame `u` / `curFrame`: 4096 = 1.0
/// (Q12). OoT keeps `curFrame` as an `f32` in [0, 1); we keep it in Q12.
const ONE: i32 = 4096;
/// `curFrame`'s 1.0: Q16, so the per-frame advance keeps the N64's pace (see `spline_advance`).
const CUR_ONE: i32 = 1 << 16;

// ── Faithful field of view ───────────────────────────────────────────────────
//
// OoT's cutscene `viewAngle` is the *vertical* fov in degrees (`guPerspective`'s
// fovy). The PS1 GTE projects `screen = center + v.xy * H / v.z` with a screen
// half-height of 120, so the matching projection-plane distance is
// `H = 120 / tan(fovy/2)`. No FPU on the PS1, so this is a per-degree table.
pub const FOV_LO: i32 = 20;
const FOV_HI: i32 = 85;
pub const H_FOR_FOV: [u16; 66] = [
    681, 647, 617, 590, 565, 541, 520, 500, 481, 464, 448, //
    433, 418, 405, 393, 381, 369, 359, 349, 339, 330, 321, //
    313, 305, 297, 290, 283, 276, 270, 263, 257, 252, 246, //
    241, 236, 231, 226, 221, 216, 212, 208, 204, 200, 196, //
    192, 188, 185, 181, 178, 175, 171, 168, 165, 162, 159, //
    156, 154, 151, 148, 146, 143, 141, 138, 136, 133, 131, //
];

/// Map a spline fov (Q12 degrees -- the interpolated `viewAngle` * 4096) to the
/// GTE projection-plane distance `H`, so the PS1 vertical fov matches OoT's.
/// Clamped to the table's [20, 85]-degree range; feed to
/// `scene::set_projection_plane` each frame.
///
/// H is LINEARLY INTERPOLATED between the two bracketing integer-degree table
/// entries by the fractional degree. Snapping to whole degrees (`fov >> 12`) made
/// H jump ~3-4 units per degree, and since screen position scales with H, a fov
/// hovering on a degree boundary flipped the whole image up/down by a few pixels
/// every frame -- the title's "camera oscillating between two positions" bob.
pub fn proj_for_fov(fov_q12: i32) -> u16 {
    let f = fov_q12.clamp(FOV_LO << 12, FOV_HI << 12);
    let i = ((f >> 12) - FOV_LO) as usize;
    let frac = f & 0xFFF; // Q12 fractional degree
    let h0 = H_FOR_FOV[i] as i32;
    let h1 = *H_FOR_FOV.get(i + 1).unwrap_or(&H_FOR_FOV[i]) as i32;
    (h0 + ((h1 - h0) * frac >> 12)) as u16
}

/// Per-shot spline playback state (OoT's `Demo1ReadWriteData`: `keyframe` +
/// `curFrame`). Owned by the caller and stepped once per rendered frame by
/// [`TitleCam::step`]; reset automatically when the active shot changes (OoT's
/// `Camera_ResetAnim` on a new eye/at spline command).
///
/// `Copy` so the render loop can clone it and peek one cutscene frame ahead for
/// sub-frame camera interpolation (see [`TitleCam::eval_interp`]) without
/// disturbing the persistent, faithful playback state.
#[derive(Clone, Copy)]
pub struct SplineState {
    /// Current control-point index into the shot's point array (OoT `keyframe`).
    keyframe: i32,
    /// Fractional progress within the `[keyframe, keyframe+1]` span, Q16 (OoT
    /// `curFrame`, an `f32` in [0,1)).
    cur_frame: i32,
    /// Active OTCM shot/segment; a change triggers a reset (new spline command).
    shot: usize,
    /// False until the first [`TitleCam::step`] seeds `eye`/`at`.
    started: bool,
    /// Last evaluated eye/at world positions (held after the spline ends, as OoT
    /// holds the sub-camera once `Camera_Demo1` reaches `animState == 2`).
    pub eye: [i32; 3],
    pub at: [i32; 3],
    /// Last interpolated fov (Q12, viewAngle * 4096) and roll (OoT binang, the
    /// spline's `cameraRoll` * 256).
    pub fov: i32,
    pub roll: i32,
    /// Set once the spline has played out (func_800BB2B4 returned true).
    pub done: bool,
    /// Epona rider cue state. Position is in WORLD units, heading in OoT binang.
    /// [`TitleCam::step_epona`] recomputes it directly from the active player cue
    /// each cutscene frame, matching the title RAM captures.
    epona_pos: [i32; 3],
    epona_rot: i16,
    epona_action: u8,
    epona_started: bool,
    /// The horse's position in Q4 (world * 16): the integrated En_Horse chase.
    epona_q4: [i32; 3],
    /// `actor.speed != 0` this frame: drives the gallop animation clock.
    epona_moving: bool,
}

impl SplineState {
    pub const fn new() -> Self {
        SplineState {
            keyframe: 0,
            cur_frame: 0,
            shot: usize::MAX,
            started: false,
            eye: [0, 0, 0],
            at: [0, 0, 1],
            fov: 60 * ONE,
            roll: 0,
            done: false,
            epona_pos: [0, 0, 0],
            epona_rot: 0,
            epona_action: 0,
            epona_started: false,
            epona_q4: [0, 0, 0],
            epona_moving: false,
        }
    }

    /// A camera with one shot, part way through it: its key point and the fraction to the next, as [`Self::clock`] gave them.
    #[inline(always)]
    pub const fn at_point(keyframe: i32, cur_frame: i32) -> Self {
        let mut s = Self::new();
        s.keyframe = keyframe;
        s.cur_frame = cur_frame;
        s.shot = 0;
        s.started = true;
        s
    }

    #[inline(always)]
    pub fn clock(&self) -> (i32, i32) {
        (self.keyframe, self.cur_frame)
    }

    /// True while `EnHorse_CsMoveToPoint` has her galloping (speed 8).
    pub fn epona_moving(&self) -> bool {
        self.epona_moving
    }

    /// Epona's current world position (units) + heading (binang), or `None`
    /// before her first cue has been reached.
    pub fn epona(&self) -> Option<([i32; 3], i16)> {
        if self.epona_started {
            Some((self.epona_pos, self.epona_rot))
        } else {
            None
        }
    }
}

/// A borrowed, parsed view over an OTCM v1 blob. Holds no copies; every accessor
/// reinterprets a sub-slice of the original bytes (zero-copy, like [`crate::prm`]).
pub struct TitleCam<'a> {
    bytes: &'a [u8],
    num_segments: u16,
    num_eye_points: u16,
    num_at_points: u16,
    num_player_cues: u16,
    num_actor_cues: u16,
    total_frames: u32,
    /// Byte offset of the eye-point pool (at pool follows it).
    eye_pool_off: usize,
    at_pool_off: usize,
    cues_off: usize,
    actor_cues_off: usize,
}

impl<'a> TitleCam<'a> {
    /// Parse the header. Returns `None` on bad magic, short blob, or a base
    /// pointer that isn't 4-aligned (the zero-copy array reinterprets need it).
    #[optimize(size)]
    pub fn new(bytes: &'a [u8]) -> Option<TitleCam<'a>> {
        if bytes.len() < HEADER_SIZE {
            return None;
        }
        if bytes.as_ptr() as usize % 4 != 0 {
            return None;
        }
        if &bytes[0..4] != b"OTCM" {
            return None;
        }
        let version = u16_at(bytes, 4);
        if version != 1 {
            return None;
        }
        let num_segments = u16_at(bytes, 6);
        let num_eye_points = u16_at(bytes, 8);
        let num_at_points = u16_at(bytes, 10);
        let num_player_cues = u16_at(bytes, 12);
        let num_actor_cues = u16_at(bytes, 14);
        let total_frames = u32_at(bytes, 16);

        let seg_off = HEADER_SIZE;
        let eye_pool_off = seg_off + num_segments as usize * SEGDESC_SIZE;
        let at_pool_off = eye_pool_off + num_eye_points as usize * CAMPOINT_SIZE;
        let cues_off = at_pool_off + num_at_points as usize * CAMPOINT_SIZE;
        let actor_cues_off = cues_off + num_player_cues as usize * PLAYERCUE_SIZE;
        let end = actor_cues_off + num_actor_cues as usize * ACTORCUE_SIZE;
        if end > bytes.len() {
            return None;
        }

        Some(TitleCam {
            bytes,
            num_segments,
            num_eye_points,
            num_at_points,
            num_player_cues,
            num_actor_cues,
            total_frames,
            eye_pool_off,
            at_pool_off,
            cues_off,
            actor_cues_off,
        })
    }

    /// Length of the whole cutscene in frames (loop point).
    #[inline]
    pub fn total_frames(&self) -> u32 {
        self.total_frames
    }

    /// Start frame of the script's `CS_MISC_SET_CSFLAG_3` entry (header word at
    /// offset 20, low half), or 0 if the script has none / the blob predates
    /// the field. `En_Mag` starts its logo fade-in when this flag is set.
    #[inline]
    pub fn flag3_frame(&self) -> u32 {
        u16_at(self.bytes, 20) as u32
    }

    /// Start frame of the script's `CS_MISC_SET_CSFLAG_4` entry (offset 22), or
    /// 0 if none. `En_Mag` starts its logo fade-out when this flag is set.
    #[inline]
    pub fn flag4_frame(&self) -> u32 {
        u16_at(self.bytes, 22) as u32
    }

    /// The `SegDesc` array.
    #[inline]
    fn segments(&self) -> &'a [SegDesc] {
        // SAFETY: header offset is 4-aligned, base is 4-aligned, SegDesc is
        // repr(C) 16 B / align 4, and `new` validated the byte range.
        unsafe { reinterpret(self.bytes, HEADER_SIZE, self.num_segments as usize) }
    }

    /// The eye-point pool.
    #[inline]
    fn eye_points(&self) -> &'a [CamPoint] {
        unsafe { reinterpret(self.bytes, self.eye_pool_off, self.num_eye_points as usize) }
    }

    /// The at-point pool.
    #[inline]
    fn at_points(&self) -> &'a [CamPoint] {
        unsafe { reinterpret(self.bytes, self.at_pool_off, self.num_at_points as usize) }
    }

    /// The player-cue array.
    #[inline]
    fn player_cues(&self) -> &'a [PlayerCue] {
        unsafe { reinterpret(self.bytes, self.cues_off, self.num_player_cues as usize) }
    }

    /// The preserved actor-cue array (currently channel 8 / Navi).
    #[inline]
    fn actor_cues(&self) -> &'a [ActorCue] {
        unsafe {
            reinterpret(
                self.bytes,
                self.actor_cues_off,
                self.num_actor_cues as usize,
            )
        }
    }

    /// Camera_Demo1 mode from native commands5/6. Interpolation stays local;
    /// rotate both points by the player's WORLD yaw, then translate each tick.
    // Inlined into every caller, as `player_command`: the Deku Tree's mouth (Bg_Treemouth image) and the Camera owner's cutscene player both
    // turn player-relative shots.
    #[inline(always)]
    pub fn player_relative(&self, frame:u32)->bool {
        self.segments().get(self.active_segment(frame)).map_or(false,|seg|seg.end_frame<0)
    }
    #[inline(always)]
    // eye/at in and out in Q4 (world units * 16): cutting them to whole units here wobbled the look direction by up to a unit at
    // each end.
    pub fn world_camera(&self,frame:u32,eye:[i32;3],at:[i32;3],player:[i32;3],world_yaw:i16)->([i32;3],[i32;3]) {
        if !self.player_relative(frame) {return(eye,at);}
        let sn=fixed::sin(world_yaw);let cs=fixed::cos(world_yaw);
        let rotate=|p:[i32;3]| [(player[0]<<4)+Wide::mul(p[0],cs).mul_add(p[2],sn).shr_i32(12),
            (player[1]<<4)+p[1],(player[2]<<4)+Wide::mul(p[2],cs).mul_sub(p[0],sn).shr_i32(12)];
        (rotate(eye),rotate(at))
    }

    /// Index of the active segment for `frame`: the last segment whose
    /// `start_frame <= frame`. Falls back to 0 when `frame` precedes them all.
    fn active_segment(&self, frame: u32) -> usize {
        let segs = self.segments();
        let f = frame as i32;
        let mut active = 0usize;
        let mut i = 0usize;
        while i < segs.len() {
            if f >= segs[i].start_frame {
                active = i;
            } else {
                break;
            }
            i += 1;
        }
        active
    }

    /// Evaluate the camera for global `frame`: returns the interpolated
    /// `(eye, at, fov)` where eye/at are world-space `[x, y, z]` (i32) and fov
    /// is 20.12 fixed point (viewAngle * 4096). Loops are the caller's job
    /// (`frame % total_frames()`); out-of-range frames clamp to the spline ends.
    pub fn eval(&self, frame: u32) -> ([i32; 3], [i32; 3], i32) {
        let segs = self.segments();
        if segs.is_empty() {
            return ([0; 3], [0, 0, 0], 245760);
        }
        let si = self.active_segment(frame);
        let seg = segs[si];
        let local = (frame as i32 - seg.start_frame).max(0);

        let eye_pts = self.eye_points();
        let at_pts = self.at_points();

        let es = seg.eye_start as usize;
        let ec = seg.eye_count as usize;
        let ats = seg.at_start as usize;
        let atc = seg.at_count as usize;

        let (ex, ey, ez, fov) = eval_spline(&eye_pts[es..es + ec], local);
        let (ax, ay, az, _) = eval_spline(&at_pts[ats..ats + atc], local);

        ([ex, ey, ez], [ax, ay, az], fov)
    }

    /// Step the faithful cubic B-spline camera one rendered frame.
    ///
    /// Mirrors OoT's `Camera_Demo1` (z_camera.c) driving `func_800BB2B4`
    /// (z_cutscene_spline.c) for the eye and at splines: both share one
    /// `keyframe`/`curFrame`, the **eye** call advances them, then the **at**
    /// call advances them *again* (the eye is evaluated a half-step behind the
    /// at). `global_frame` selects the active shot (OoT switches eye/at spline
    /// commands as `csCtx->curFrame` crosses each command's `startFrame`, calling
    /// `Camera_ResetAnim`); a shot change resets `keyframe`/`curFrame` to 0.
    ///
    /// After [`SplineState::done`] is set the camera holds its last eye/at (as
    /// `Camera_Demo1` does once it reaches `animState == 2`), until the next shot
    /// begins. Writes the result into `s` (eye/at/fov/roll) and returns nothing;
    /// read `s.eye` / `s.at` (feed to [`look_at`]) and `s.done`.
    pub fn step(&self, s: &mut SplineState, global_frame: u32) {
        let segs = self.segments();
        if segs.is_empty() {
            return;
        }
        let shot = self.active_segment(global_frame);
        if !s.started || shot != s.shot {
            // New spline command -> Camera_ResetAnim: restart at keyframe 0.
            s.shot = shot;
            s.keyframe = 0;
            s.cur_frame = 0;
            s.done = false;
            s.started = true;
            // Seed eye/at from the shot's first control points so a degenerate
            // (sub-4-point) spline still has a sane pose to hold.
            let seg0 = segs[shot];
            // eye/at are stored at Q4 (world units * 16); see `bspline_basis`.
            if let Some(p) = self.eye_points().get(seg0.eye_start as usize) {
                s.eye = [(p.x as i32) << 4, (p.y as i32) << 4, (p.z as i32) << 4];
                s.fov = p.fov;
            }
            if let Some(p) = self.at_points().get(seg0.at_start as usize) {
                s.at = [(p.x as i32) << 4, (p.y as i32) << 4, (p.z as i32) << 4];
            }
        }
        if s.done {
            return;
        }

        let seg = segs[shot];
        let eye = self.eye_points();
        let at = self.at_points();
        let es = seg.eye_start as usize;
        let ec = seg.eye_count as usize;
        let ats = seg.at_start as usize;
        let atc = seg.at_count as usize;
        if es + ec > eye.len() || ats + atc > at.len() {
            return;
        }
        let eye_pts = &eye[es..es + ec];
        let at_pts = &at[ats..ats + atc];

        // Camera_Demo1: eye spline first (advances keyframe/curFrame), then the
        // at spline (advances again, sharing the same keyframe/curFrame).
        let mut roll = s.roll;
        let mut fov = s.fov;
        let d1 = spline_advance(
            eye_pts,
            &mut s.keyframe,
            &mut s.cur_frame,
            &mut s.eye,
            &mut roll,
            &mut fov,
        );
        let d2 = spline_advance(
            at_pts,
            &mut s.keyframe,
            &mut s.cur_frame,
            &mut s.at,
            &mut roll,
            &mut fov,
        );

        // camera->roll = newRoll * 256 (`bspline_basis` gives it as a binang); fov/roll come from the (second) at call.
        s.roll = roll;
        s.fov = fov;
        s.done = d1 || d2;
    }

    /// Sub-frame-interpolated camera + rider for smooth motion when the render
    /// rate is below the 20 fps cutscene clock (the title field is fill-bound at
    /// ~7-8 fps, so each render advances ~2-3 whole cutscene frames -- snapping to
    /// whole frames makes the camera lurch unevenly, the "oscillating" look).
    ///
    /// `spline` must already be stepped to integer `frame` (the floor). This peeks
    /// `frame + 1` on a COPY (no disturbance to the persistent state) and lerps
    /// eye/at/fov + Epona pos/heading by `frac_q12` (the sub-frame fraction, Q12 in
    /// [0,1)). Returns `(eye, at, fov, epona)` where `epona` is `(pos, heading)` or
    /// `None` before her first cue. At `frac==0`, a shot's last frame, or the loop
    /// wrap it returns the floor unchanged (no peek across the seam).
    #[optimize(size)]
    pub fn eval_interp(
        &self,
        spline: &SplineState,
        frame: u32,
        frac_q12: i32,
        loop_at: u32,
    ) -> ([i32; 3], [i32; 3], i32, Option<([i32; 3], i16)>) {
        let f_eye = spline.eye;
        let f_at = spline.at;
        let f_fov = spline.fov;
        let f_epona = spline.epona();
        // No interpolation at frac 0, the loop wrap, or across a shot cut (a cut is
        // instant in OoT -- blending it into a pan would be unfaithful).
        if frac_q12 <= 0
            || frame + 1 >= loop_at
            || self.active_segment(frame) != self.active_segment(frame + 1)
        {
            return (f_eye, f_at, f_fov, f_epona);
        }
        let mut look = *spline;
        self.step(&mut look, frame + 1);
        self.step_epona(&mut look, frame + 1);
        let l = |a: i32, b: i32| a + (((b - a) * frac_q12) >> 12);
        let l3 = |a: [i32; 3], b: [i32; 3]| [l(a[0], b[0]), l(a[1], b[1]), l(a[2], b[2])];
        let eye = l3(f_eye, look.eye);
        let at = l3(f_at, look.at);
        let fov = l(f_fov, look.fov);
        let epona = match (f_epona, look.epona()) {
            // Shortest-arc heading lerp (i16 wrap), tiny at a 1/3-frame step.
            (Some((fp, fr)), Some((cp, cr))) => {
                let dh = (cr.wrapping_sub(fr) as i32 * frac_q12) >> 12;
                Some((l3(fp, cp), fr.wrapping_add(dh as i16)))
            }
            (a, _) => a,
        };
        (eye, at, fov, epona)
    }

    /// DEBUG: the spline's internal (shot, keyframe, cur_frame) for telemetry.
    pub fn debug_state(s: &SplineState) -> (usize, i32, i32) {
        (s.shot, s.keyframe, s.cur_frame >> 4)
    }

    // Inlined into every caller: the resident nightmare also reads it, and a call from there into the treemouth overlay is not a declared export.
    #[inline(always)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
    pub fn player_command(&self,frame:u32)->Option<PlayerCommand> {
        self.player_cues().iter().rev().find(|cue|frame>cue.start_frame as u32&&frame<=cue.end_frame as u32)
            .map(|cue|PlayerCommand{id:cue.id,start:cue.start_frame as u16,end:cue.end_frame as u16,yaw:cue.rot_y,
                from:[cue.start_x,cue.start_y,cue.start_z],to:[cue.end_x,cue.end_y,cue.end_z]})
    }

    /// The cue `csCtx.actorCues[channel]` holds at `frame` (z_demo.c: `curFrame > startFrame && curFrame <= endFrame`, the later
    /// entry winning), whole, for actors that move by its start and end points themselves.
    #[inline(always)]
    pub fn actor_command(&self, channel: u16, frame: u32) -> Option<PlayerCommand> {
        self.actor_cues().iter().rev().find(|cue| cue.channel == channel && frame > cue.start_frame as u32 && frame <= cue.end_frame as u32)
            .map(|cue| PlayerCommand { id: cue.id, start: cue.start_frame as u16, end: cue.end_frame as u16, yaw: cue.rot_y,
                from: [cue.start_x, cue.start_y, cue.start_z], to: [cue.end_x, cue.end_y, cue.end_z] })
    }

    /// First player cue's start position (units) + heading (binang) -- the rider's
    /// spawn pose. Used by the Link's-House opening to seat Link at his bed (a
    /// static shot, not the title gallop).
    pub fn first_cue_pose(&self) -> Option<([i32; 3], i16)> {
        let c = self.player_cues().first()?;
        Some(([c.start_x, c.start_y, c.start_z], c.rot_y))
    }

    /// Last player cue's start position (units) and heading: where the script leaves Link when it stops.
    pub fn last_cue_pose(&self) -> Option<([i32; 3], i16)> {
        let c = self.player_cues().last()?;
        Some(([c.start_x, c.start_y, c.start_z], c.rot_y))
    }

    /// Evaluate one non-player actor cue channel at `frame`. Returns world
    /// position, heading and cue id. Later cues win on shared boundaries, matching
    /// the cutscene context's overwrite behavior. If the channel has already
    /// played at least one cue but no cue is currently active, hold the last cue's
    /// end pose so actors do not disappear after their scripted movement segment.
    /// Called only from the Prologue image, so it lives there (12-06 round 21).
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
    pub fn actor_cue(&self, channel: u16, frame: u32) -> Option<([i32; 3], i16, u16)> {
        self.actor_cue_window(channel, frame)
            .map(|(pos, yaw, id, _, _)| (pos, yaw, id))
    }

    /// `play->csCtx.actorCues[channel]->id` on cutscene frame `frame`: the last cue of the channel whose (start, end]
    /// holds the frame, as the cutscene runner leaves it for that frame's actor updates. No hold after the end.
    #[optimize(size)]
    pub fn actor_cue_id(&self, channel: u16, frame: u32) -> Option<u16> {
        let f = frame as i32;
        self.actor_cues()
            .iter()
            .filter(|c| c.channel == channel && (c.start_frame as i32) < f && f <= c.end_frame as i32)
            .last()
            .map(|c| c.id)
    }

    /// Like [`actor_cue`], but also returns the cue's start/end frames so callers
    /// can reset local animation phase on scripted cue transitions.
    #[optimize(size)]
    pub fn actor_cue_window(
        &self,
        channel: u16,
        frame: u32,
    ) -> Option<([i32; 3], i16, u16, u32, u32)> {
        let f = frame as i32;
        let mut held = None;
        for c in self.actor_cues().iter().rev() {
            if c.channel != channel {
                continue;
            }
            if f >= c.start_frame as i32 && f <= c.end_frame as i32 {
                let (pos, yaw, id) = eval_actor_cue(c, f);
                return Some((
                    pos,
                    yaw,
                    id,
                    c.start_frame.max(0) as u32,
                    c.end_frame.max(0) as u32,
                ));
            }
            if f > c.end_frame as i32 && held.is_none() {
                held = Some(c);
            }
        }
        held.map(|c| {
            let (pos, yaw, id) = eval_actor_cue(c, c.end_frame as i32);
            (
                pos,
                yaw,
                id,
                c.start_frame.max(0) as u32,
                c.end_frame.max(0) as u32,
            )
        })
    }

    /// Drive Epona exactly as `EnHorse_CutsceneUpdate` (z_en_horse.c) does for
    /// the title's player cues, once per cutscene frame IN ORDER (the state is
    /// the horse's own): the active cue is `curFrame > startFrame &&
    /// curFrame <= endFrame` (z_demo.c; the LATER command wins on a shared
    /// boundary). A change of cutscene ACTION (36 -> move, 64 -> warp+move, 65
    /// -> warp+rear) runs its init: the very first cue and both warp inits snap
    /// the horse to the cue's start pose (so the cs200 west->east cut still
    /// teleports). Then per frame `EnHorse_CsMoveToPoint` / `CsWarpMoveToPoint`:
    /// while the 3-D distance to the cue END exceeds 8, `Horse_RotateToPoint`
    /// slews the yaw toward it by at most 400 binang and `actor.speed = 8`, which
    /// `Actor_MoveXZGravity` applies as `speed * R_UPDATE_RATE * 0.5` = 12 units
    /// per update along the CURRENT yaw; within 8 units it snaps to the end and
    /// stops. The horse never lerps a cue -- it falls behind long ones: N64 RAM at
    /// cs329 has her at (3658, 6112), yaw 0x916F (facing the cue end), where the
    /// old lerp put her at (3597, 6015); this chase gives (3645, 6103). Y is left
    /// to the floor snap.
    #[optimize(size)]
    pub fn step_epona(&self, s: &mut SplineState, frame: u32) {
        let f = frame as i32;
        let Some(c) = self
            .player_cues()
            .iter()
            .rev()
            .find(|c| f > c.start_frame as i32 && f <= c.end_frame as i32)
        else {
            s.epona_moving = false;
            return;
        };
        let action: u8 = match c.id {
            36 => 1,
            64 => 4,
            65 => 5,
            _ => 0,
        };
        if action == 0 {
            s.epona_moving = false;
            return;
        }
        if s.epona_action != action {
            if s.epona_action == 0 || action == 4 || action == 5 {
                s.epona_q4 = [c.start_x << 4, c.start_y << 4, c.start_z << 4];
                s.epona_rot = c.rot_y;
            }
            s.epona_action = action;
        }
        s.epona_started = true;
        if action == 5 {
            // CsWarpRearing: `actor.speed = 0`, stays on the cue's start pose.
            s.epona_moving = false;
        } else {
            let dx = (c.end_x << 4) - s.epona_q4[0];
            let dy = (c.end_y << 4) - s.epona_q4[1];
            let dz = (c.end_z << 4) - s.epona_q4[2];
            let (ux, uy, uz) = (dx >> 4, dy >> 4, dz >> 4);
            let dist = fixed::isqrt((ux * ux + uy * uy + uz * uz).max(0));
            if dist > 8 {
                let target = fixed::yaw_of(dx, dz);
                let d = fixed::angle_diff(target, s.epona_rot) as i32;
                s.epona_rot = s.epona_rot.wrapping_add(d.clamp(-400, 400) as i16);
                // 12 units per update along the yaw, kept in Q4 so the Q12 sine
                // steps do not truncate away.
                s.epona_q4[0] += (12 * 16 * fixed::sin(s.epona_rot)) >> 12;
                s.epona_q4[2] += (12 * 16 * fixed::cos(s.epona_rot)) >> 12;
                s.epona_moving = true;
            } else {
                s.epona_q4 = [c.end_x << 4, c.end_y << 4, c.end_z << 4];
                s.epona_moving = false;
            }
        }
        s.epona_pos = [s.epona_q4[0] >> 4, s.epona_q4[1] >> 4, s.epona_q4[2] >> 4];
    }
}

fn eval_actor_cue(c: &ActorCue, frame: i32) -> ([i32; 3], i16, u16) {
    let dur = (c.end_frame as i32 - c.start_frame as i32).max(1);
    let t = (frame - c.start_frame as i32).clamp(0, dur);
    (
        [
            lerp_i32(c.start_x, c.end_x, t, dur),
            lerp_i32(c.start_y, c.end_y, t, dur),
            lerp_i32(c.start_z, c.end_z, t, dur),
        ],
        c.rot_y,
        c.id,
    )
}

/// Linearly interpolate a spline at segment-local `frame`. Each point's
/// `frames` is the number of frames to reach it from its predecessor; the first
/// point is the start (its `frames` is ignored). Returns `(x, y, z, fov)`
/// (fov in 20.12, also interpolated). Clamps before the first / after the last.
fn eval_spline(pts: &[CamPoint], frame: i32) -> (i32, i32, i32, i32) {
    if pts.is_empty() {
        return (0, 0, 0, 245760);
    }
    if pts.len() == 1 || frame <= 0 {
        let p = &pts[0];
        return (p.x as i32, p.y as i32, p.z as i32, p.fov);
    }

    // Walk the per-point durations, accumulating until we pass `frame`.
    let mut acc: i32 = 0;
    let mut k = 0usize;
    while k + 1 < pts.len() {
        let dur = pts[k + 1].frames as i32;
        // A zero-duration segment is a hold/teleport: skip past instantly.
        if dur > 0 && frame < acc + dur {
            // Interpolate between pts[k] and pts[k+1].
            let t = frame - acc;
            let a = &pts[k];
            let b = &pts[k + 1];
            return (
                lerp_i32(a.x as i32, b.x as i32, t, dur),
                lerp_i32(a.y as i32, b.y as i32, t, dur),
                lerp_i32(a.z as i32, b.z as i32, t, dur),
                lerp_i32(a.fov, b.fov, t, dur),
            );
        }
        acc += dur;
        k += 1;
    }

    // Past the end: clamp to the final point.
    let p = &pts[pts.len() - 1];
    (p.x as i32, p.y as i32, p.z as i32, p.fov)
}

/// Is control point `idx` a CS_CAM_STOP sentinel? Out-of-range counts as stop
/// (OoT relies on trailing stop points; our pools end at the `is_last` point).
#[inline]
fn is_stop(pts: &[CamPoint], idx: i32) -> bool {
    if idx < 0 || idx as usize >= pts.len() {
        return true;
    }
    pts[idx as usize].is_last != 0
}

/// Fetch control point `idx`, clamped into range (defensive; faithful playback
/// never reads a clamped index because the stop guard fires first).
#[inline]
fn point_at(pts: &[CamPoint], idx: i32) -> &CamPoint {
    let i = idx.clamp(0, pts.len() as i32 - 1) as usize;
    &pts[i]
}

/// Evaluate the uniform cubic B-spline at `u` (Q12, clamped to 1.0) over four
/// control points -- the fixed-point port of `func_800BB0A0` (z_cutscene_spline.c).
/// Returns `(pos[xyz], roll, fov)`; pos is Q4 (world units * 16), roll a binang, fov is Q12 (the
/// stored `viewAngle * 4096`). The four basis coeffs (also Q12) sum to 1.0.
fn bspline_basis(u: i32, p: [&CamPoint; 4]) -> ([i32; 3], i32, i32) {
    let u = u.clamp(0, ONE);
    let omu = ONE - u; //                       (1 - u)            Q12
    let omu2 = (omu * omu) >> 12; //             (1 - u)^2         Q12
    let omu3 = (omu2 * omu) >> 12; //            (1 - u)^3         Q12
    let u2 = (u * u) >> 12; //                   u^2               Q12
    let u3 = (u2 * u) >> 12; //                  u^3               Q12

    // coeff[0] = (1-u)^3 / 6
    // coeff[1] = u^3/2 - u^2 + 2/3
    // coeff[2] = -u^3/2 + u^2/2 + u/2 + 1/6
    // coeff[3] = u^3 / 6                         (2/3 -> 2731, 1/6 -> 683, in Q12)
    // The four weights must sum to exactly 1.0: each one truncated on its own summed to 4094..4096, so a held shot (four equal
    // points) came out at p * 4095/4096 one frame and p the next, a world unit or two at the slice's coordinates, and the whole
    // picture flicked between two poses. The largest weight takes the remainder.
    let c0 = omu3 / 6;
    let c2 = -(u3 / 2) + u2 / 2 + u / 2 + 683;
    let c3 = u3 / 6;
    let c1 = ONE - c0 - c2 - c3;
    let coeff = [c0, c1, c2, c3];

    // pos[k] = sum_i coeff[i] * point[i][k], in Q12 -> >>12. Pure i32 (32-bit
    // machine): coeff <= ~2731 and s16 coords give products <= 9e7 and a sum
    // <= 3.6e8, well within i32.
    let mix = |get: &dyn Fn(&CamPoint) -> i32, sh: i32| -> i32 {
        let mut acc: i32 = 0;
        let mut i = 0;
        while i < 4 {
            acc += coeff[i] * get(p[i]);
            i += 1;
        }
        acc >> sh
    };

    // Position kept at Q4 (>>8, world units * 16) instead of integer world units:
    // the eye->at look vector can be very short (~90 units in the opening shot), so
    // truncating eye/at to whole units dithered the at-point ~+-1 and swung the
    // view direction ~0.6 deg -> a ~4 px vertical bob ("camera oscillating between
    // two positions"). The extra 4 fractional bits track OoT's float curve; the
    // integer world position (>>4) is unchanged, so framing/parity is identical.
    let x = mix(&|q: &CamPoint| q.x as i32, 8);
    let y = mix(&|q: &CamPoint| q.y as i32, 8);
    let z = mix(&|q: &CamPoint| q.z as i32, 8);
    // Roll as a binang (`camera->roll = newRoll * 256`): mixed at Q8 so it turns smoothly instead of in 256-binang (1.4 degree) steps.
    let roll = mix(&|q: &CamPoint| q.roll as i32, 4);
    // fov is viewAngle*4096 (up to ~348160); a direct coeff*fov product would
    // overflow i32. Mix it at Q8 (>>4) and restore -- `proj_for_fov` only uses
    // the integer degree (fov >> 12), so the dropped low 4 bits never matter.
    let fov = mix(&|q: &CamPoint| q.fov >> 4, 12) << 4;
    ([x, y, z], roll, fov)
}

/// Advance one spline (eye or at) one frame and evaluate it -- the fixed-point
/// port of `func_800BB2B4` (z_cutscene_spline.c). Updates `keyframe`/`cur_frame`
/// in place (shared between the eye and at calls, per `Camera_Demo1`), writes the
/// interpolated `pos`/`roll`/`fov`, and returns `true` when the spline has played
/// out (a CS_CAM_STOP is within reach of `keyframe`).
#[optimize(size)]
fn spline_advance(
    pts: &[CamPoint],
    keyframe: &mut i32,
    cur_frame: &mut i32,
    pos: &mut [i32; 3],
    roll: &mut i32,
    fov: &mut i32,
) -> bool {
    let key = *keyframe;
    // progress = curFrame, except a negative keyframe resets it to 0.
    let progress = if key < 0 { 0 } else { *cur_frame >> 4 };

    // If a stop sentinel is within the next three points, the spline is done.
    if is_stop(pts, key) || is_stop(pts, key + 1) || is_stop(pts, key + 2) {
        return true;
    }

    let p = [
        point_at(pts, key),
        point_at(pts, key + 1),
        point_at(pts, key + 2),
        point_at(pts, key + 3),
    ];
    let (xyz, r, f) = bspline_basis(progress, p);
    *pos = xyz;
    *roll = r;
    *fov = f;

    // Advance speed lerps 1/nextPointFrame between the next two points, in Q16 (`curFrame` is kept in Q16): in Q12, 4096 / 30
    // drops half a step of 136 every frame, and a long spline fell a frame or more behind the N64's keyframes.
    let nf1 = point_at(pts, key + 1).frames as i32;
    let nf2 = point_at(pts, key + 2).frames as i32;
    let speed1 = if nf1 != 0 { CUR_ONE / nf1 } else { 0 };
    let speed2 = if nf2 != 0 { CUR_ONE / nf2 } else { 0 };
    // advance = curFrame*(speed2 - speed1) + speed1 (uses the entry curFrame; Q12 * Q16 >> 12 stays under 2^31).
    let mut advance = (((*cur_frame >> 4) * (speed2 - speed1)) >> 12) + speed1;
    if advance < 0 {
        advance = 0;
    }
    *cur_frame += advance;
    if *cur_frame >= CUR_ONE {
        *keyframe += 1;
        let mut ret = false;
        if is_stop(pts, *keyframe + 3) {
            *keyframe = 0;
            ret = true;
        }
        *cur_frame -= CUR_ONE;
        return ret;
    }
    false
}

/// Integer lerp `a + (b - a) * t / dur`, with `dur > 0` assumed.
#[inline]
fn lerp_i32(a: i32, b: i32, t: i32, dur: i32) -> i32 {
    // Stay in i32: the `mipsel-sony-psx` target (R3000, no native 64-bit)
    // MISCOMPILES i64 division (`__divdi3`) -- verified on device, the i64 path
    // returned garbage (a NaN-pattern 0x7FE9A6FF) where the i32 path gives the
    // correct value. `(b - a) * t` fits comfortably in i32 for all cutscene
    // data: |b - a| <= ~65534 (i16 spline points) and t <= dur (a few hundred
    // frames), so the product stays well under 2^31.
    a + (b - a) * t / dur
}

// ── Look-at view matrix ─────────────────────────────────────────────────────

/// Build the GTE view rotation + translation for an `eye -> at` look direction,
/// with the N64->PS1 handedness fix (negate rows 0 and 1 of `rotY * rotX`), the
/// same convention [`crate::camera::Camera::view`] uses.
///
/// Returns `(rotation, translation)` where `translation = -R . eye`, ready for
/// `scene::load_rotation` / `scene::load_translation`. Yaw and pitch are derived
/// from the direction with an integer `atan2` in 256-per-revolution units (the
/// GTE sin/cos table's angle space), so no FPU is touched.
pub use crate::cam_roll::apply_roll;

pub fn look_at(eye: [i32; 3], at: [i32; 3]) -> (Mat3I16, [i32; 3]) {
    // Proper orthonormal look-at (world-up, no roll), in the renderer's
    // convention: row 2 is the +Z forward axis, rows 0/1 are screen right / down.
    //
    // This REPLACES the old `rotate_y(yaw) * rotate_x(pitch)` Euler build, which
    // was broken for any X-dominant look. That form's forward came out as
    // `(-sin yaw, cos(yaw)*sin pitch, cos(yaw)*cos pitch)` -- the pitch was scaled
    // by `cos(yaw)`, so when the camera looked along X (cos(yaw)~0, e.g. the title
    // opening looks due -X) the vertical aim collapsed and even INVERTED: at cs150
    // forward.y came out -0.05 (down) when eye->at is +0.12 (up), tilting the
    // camera down and lifting the ground ~56 px too high in frame. Proven against
    // the N64's own camera read from RAM (tools/n64ref/n64dump: cs150 eye/at/fov
    // EXACT, yet the ground projected far higher than the N64). Building the basis
    // straight from `normalize(at - eye)` makes the forward exact at any heading.
    //
    // eye/at are Q4 (world * 16). The DIRECTION keeps that sub-unit precision (so
    // the short opening look vector doesn't dither the at-point and bob the view);
    // the length uses the world-unit reduction (`>> 4`) to avoid i32 overflow on
    // long looks.
    let d = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]]; // Q4
    let dl = [d[0] >> 4, d[1] >> 4, d[2] >> 4]; // ~world units
    let flen = isqrt_i32(dl[0] * dl[0] + dl[1] * dl[1] + dl[2] * dl[2]).max(1);
    let unit = |x: i32| (x << 8) / flen; // Q4 / world -> 4.12
    let fwd = [unit(d[0]), unit(d[1]), unit(d[2])];
    // right = normalize(fwd x worldUp), worldUp=(0,1,0) -> (-fwd.z, 0, fwd.x).
    // For a +Z look this is screen-right = -X, matching the old look_from's negated
    // row 0 (so winding/handedness is unchanged). `build_view` uses the opposite
    // sign and would mirror X -- do NOT swap to it.
    let rlen = isqrt_i32(fwd[2] * fwd[2] + fwd[0] * fwd[0]).max(1);
    let right = [(-fwd[2] << 12) / rlen, 0, (fwd[0] << 12) / rlen];
    // screen-down row = fwd x right (Y-down screen).
    let down = [
        (fwd[1] * right[2] - fwd[2] * right[1]) >> 12,
        (fwd[2] * right[0] - fwd[0] * right[2]) >> 12,
        (fwd[0] * right[1] - fwd[1] * right[0]) >> 12,
    ];
    let r = Mat3I16 {
        m: [
            [right[0] as i16, right[1] as i16, right[2] as i16],
            [down[0] as i16, down[1] as i16, down[2] as i16],
            [fwd[0] as i16, fwd[1] as i16, fwd[2] as i16],
        ],
    };
    // Translation needs the eye in WORLD units (eye is Q4): t = -R * (eye >> 4).
    let ew = [eye[0] >> 4, eye[1] >> 4, eye[2] >> 4];
    let t = [
        -dot12(&r.m[0], &ew),
        -dot12(&r.m[1], &ew),
        -dot12(&r.m[2], &ew),
    ];
    (r, t)
}



/// The cutscene camera's view as `Camera_Demo1` leaves it after `s`'s last [`TitleCam::step`]: rotation, translation and
/// projection plane from its eye and at (turned about Link by `yaw` and moved to `player`, units, in a player-relative shot of
/// `frame`), roll and fov. Shared by the script players over live play (`cutscene::Play`) and the Deku Tree's mouth, so both
/// draw the same camera. Inlined into each player's own image (the Sword and Bg_Treemouth owners), none of it resident.
#[inline(always)]
pub fn cutscene_view(cam: &TitleCam, frame: u32, s: &SplineState, player: [i32; 3], yaw: i16) -> (Mat3I16, [i32; 3], u16) {
    let (eye, at) = cam.world_camera(frame, s.eye, s.at, player, yaw);
    let mut view = look_at_fine(eye, at);
    crate::cam_roll::apply_roll(&mut view, s.roll);
    let h = proj_for_fov(s.fov);
    #[cfg(any(feature = "gatelock", feature = "csview"))]
    unsafe {
        crate::OOT_CS_VIEW = [eye[0], eye[1], eye[2], at[0], at[1], at[2], frame as i32, crate::vbl::count() as i32];
    }
    (view.0, view.1, h)
}

/// [`look_at`] to the precision a cutscene camera needs: the look direction normalised from all of its Q4 bits (scaled to 14 bits
/// before the root, where `look_at` cuts it to whole units and roots that), and the translation `-R . eye` from the Q4 eye,
/// rounded (`look_at` drops the eye's fraction, which moves the whole picture by up to a unit and a half of eye motion in steps).
#[inline(always)]
pub fn look_at_fine(eye: [i32; 3], at: [i32; 3]) -> (Mat3I16, [i32; 3]) {
    let d = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
    let m = d[0].unsigned_abs().max(d[1].unsigned_abs()).max(d[2].unsigned_abs()).max(1);
    // Bring the largest component to 14 bits, so the squares sum under 2^31.
    let bits = 32 - m.leading_zeros() as i32;
    let ds = d.map(|v| if bits > 14 { v >> (bits - 14) } else { v << (14 - bits) });
    let flen = isqrt_i32(ds[0] * ds[0] + ds[1] * ds[1] + ds[2] * ds[2]).max(1);
    let fwd = ds.map(|v| (v << 12) / flen);
    let rlen = isqrt_i32(fwd[2] * fwd[2] + fwd[0] * fwd[0]).max(1);
    let right = [(-fwd[2] << 12) / rlen, 0, (fwd[0] << 12) / rlen];
    let down = [
        (fwd[1] * right[2] - fwd[2] * right[1] + 2048) >> 12,
        (fwd[2] * right[0] - fwd[0] * right[2] + 2048) >> 12,
        (fwd[0] * right[1] - fwd[1] * right[0] + 2048) >> 12,
    ];
    let r = Mat3I16 {
        m: [
            [right[0] as i16, right[1] as i16, right[2] as i16],
            [down[0] as i16, down[1] as i16, down[2] as i16],
            [fwd[0] as i16, fwd[1] as i16, fwd[2] as i16],
        ],
    };
    let whole = eye.map(|v| v >> 4);
    let frac = eye.map(|v| v & 15);
    let row = |k: usize| {
        let m = &r.m[k];
        let w = m[0] as i32 * whole[0] + m[1] as i32 * whole[1] + m[2] as i32 * whole[2];
        let f = m[0] as i32 * frac[0] + m[1] as i32 * frac[1] + m[2] as i32 * frac[2];
        -((w + ((f + 8) >> 4) + 2048) >> 12)
    };
    (r, [row(0), row(1), row(2)])
}

/// 4.12 dot product `(row . v) >> 12` (matches `camera::dot12`).
#[inline]
fn dot12(row: &[i16; 3], v: &[i32; 3]) -> i32 {
    ((row[0] as i32 * v[0]) + (row[1] as i32 * v[1]) + (row[2] as i32 * v[2])) >> 12
}

// ── Integer math helpers (no FPU, no std) ───────────────────────────────────

/// `atan2(y, x)` in full OoT binang (65536 per revolution), matching
/// `Math_Vec3f_Yaw`: 0 points along +x (the second arg), 0x4000 along +y (the
/// first arg). For an OoT heading from a movement delta, call `atan2_s16(dx, dz)`.
///
/// CORDIC-free: a fixed-point octant reduction plus a rational `atan`
/// approximation. The [`atan2_256`] wrapper gives the coarser 256/rev units.
pub fn atan2_s16(y: i32, x: i32) -> u16 {
    if x == 0 && y == 0 {
        return 0;
    }
    // Pure i32: args are bounded coordinate deltas (|.| <= ~65534), so the
    // magnitudes and every intermediate below stay within i32.
    let ax = x.unsigned_abs() as i32;
    let ay = y.unsigned_abs() as i32;

    // angle in [0, 32] for the first octant (0..45 degrees of 256/rev = 32).
    // Approximate atan(r)/(pi/4) with r*(C1 - C2*(r-1)) where r = min/max in
    // Q12. Coefficients tuned so the endpoints (r=0 ->0, r=1 ->32) are exact.
    let (num, den, swap) = if ay <= ax {
        (ay, ax, false)
    } else {
        (ax, ay, true)
    };
    let r = if den == 0 { 0 } else { (num << 12) / den }; // Q12 ratio in [0,1]
                                                          // a = r * (0.2447 + 0.0663*(1-r))  scaled to /(pi/4) then *32.
                                                          // Constants from the classic "atan2 approximation" (Rajan et al.), rescaled.
                                                          // atan(r) ~= (pi/4)*r - r*(r-1)*(0.2447 + 0.0663*r)  [radians]
                                                          // Divide by (pi/4) to get octant fraction, then *32 for our units.
    let r2 = (r * r) >> 12; // r^2 in Q12
                            // octant_frac (Q12) ~= r - (r2 - r)*(0.2447 + 0.0663*r)/(pi/4)
                            // (0.2447/(pi/4)) ~= 0.3116 -> 1276 in Q12 ; (0.0663/(pi/4)) ~= 0.0844 -> 346
    let c1 = 1276i32;
    let c2 = 346i32;
    let corr = ((r2 - r) * (c1 + ((c2 * r) >> 12))) >> 12;
    let frac_q12 = r - corr; // ~ octant fraction in Q12 (0..4096)
                             // Octant angle in full OoT binang (65536/rev): 45 deg = 8192.
    let mut a = ((frac_q12 * 8192) >> 12).clamp(0, 8192);
    if swap {
        a = 16384 - a; // reflect across the 45-degree line (quadrant = 16384)
    }
    // Map by quadrant of the original (x, y) signs into 0..65536.
    let full = match (x >= 0, y >= 0) {
        (true, true) => a,           // +x,+y  -> [0, 16384)
        (false, true) => 32768 - a,  // -x,+y  -> [16384, 32768)
        (false, false) => 32768 + a, // -x,-y  -> [32768, 49152)
        (true, false) => 65536 - a,  // +x,-y  -> [49152, 65536)
    };
    (full & 0xFFFF) as u16
}


// Integer square root of a non-negative `i32`: the SDK's exact root. The Newton function this replaced returned -2^30 at
// i32::MAX (x + 1 wrapped); every other input is equal (checked over all 2^32 inputs).
use crate::fixed::isqrt as isqrt_i32;

// ── Little-endian field readers ─────────────────────────────────────────────

use psx_asset::le::{read_u16 as u16_at, read_u32 as u32_at};

/// Reinterpret `n` elements of `T` starting at `off` in `b`.
///
/// SAFETY: caller guarantees `off + n * size_of::<T>()` is in bounds (validated
/// in [`TitleCam::new`]), the base pointer is 4-aligned, and `off` is aligned
/// for `T` (every OTCM array starts at a 4-aligned offset and each element type
/// has alignment <= 4).
#[inline]
unsafe fn reinterpret<T>(b: &[u8], off: usize, n: usize) -> &[T] {
    core::slice::from_raw_parts(b.as_ptr().add(off) as *const T, n)
}

#[cfg(test)]
mod shake_tests {
    //! Host replay of the cooked cutscene cameras against a float reading of the N64 math (`func_800BB2B4` / `func_800BB0A0` in
    //! f32, eye then at sharing one keyframe as `Camera_Demo1`), projected at fixed world points (the scripts' own at points).
    use super::*;

    fn load(path: &str) -> (Vec<u32>, usize) {
        let b = std::fs::read(path).unwrap_or_else(|_| panic!("{path}"));
        let mut w = vec![0u32; (b.len() + 3) / 4];
        unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), w.as_mut_ptr().cast::<u8>(), b.len()) };
        (w, b.len())
    }
    fn bytes(w: &[u32], len: usize) -> &[u8] {
        unsafe { core::slice::from_raw_parts(w.as_ptr().cast(), len) }
    }

    /// `func_800BB2B4` (with `func_800BB0A0`) in f32: position, roll, fov.
    fn ref_advance(pts: &[CamPoint], key: &mut i32, cur: &mut f32, out: &mut ([f32; 3], f32, f32)) -> bool {
        let stop = |i: i32| i < 0 || i as usize >= pts.len() || pts[i as usize].is_last != 0;
        let k = *key;
        let u = if k < 0 { 0.0 } else { *cur };
        if stop(k) || stop(k + 1) || stop(k + 2) {
            return true;
        }
        let u = u.min(1.0);
        let c = [(1.0 - u) * (1.0 - u) * (1.0 - u) / 6.0, u * u * u / 2.0 - u * u + 2.0 / 3.0, -u * u * u / 2.0 + u * u / 2.0 + u / 2.0 + 1.0 / 6.0, u * u * u / 6.0];
        let p = |i: usize| &pts[(k as usize) + i];
        let mix = |g: &dyn Fn(&CamPoint) -> f32| (0..4).map(|i| c[i] * g(p(i))).sum::<f32>();
        *out = ([mix(&|q| q.x as f32), mix(&|q| q.y as f32), mix(&|q| q.z as f32)], mix(&|q| q.roll as f32), mix(&|q| q.fov as f32 / 4096.0));
        let nf = |i: i32| pts[(i as usize).min(pts.len() - 1)].frames as f32;
        let s1 = if nf(k + 1) != 0.0 { 1.0 / nf(k + 1) } else { 0.0 };
        let s2 = if nf(k + 2) != 0.0 { 1.0 / nf(k + 2) } else { 0.0 };
        *cur += (*cur * (s2 - s1) + s1).max(0.0);
        if *cur >= 1.0 {
            *key += 1;
            let mut ret = false;
            if stop(*key + 3) {
                *key = 0;
                ret = true;
            }
            *cur -= 1.0;
            return ret;
        }
        false
    }

    /// A view in floats: rows right, down, forward, the translation and the projection plane.
    type FView = ([[f64; 3]; 3], [f64; 3], f64);

    fn ref_view(eye: [f64; 3], at: [f64; 3], roll_binang: f64, fov_deg: f64) -> FView {
        let d = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let f = [d[0] / l, d[1] / l, d[2] / l];
        let rl = (f[0] * f[0] + f[2] * f[2]).sqrt();
        let r = [-f[2] / rl, 0.0, f[0] / rl];
        let dn = [f[1] * r[2] - f[2] * r[1], f[2] * r[0] - f[0] * r[2], f[0] * r[1] - f[1] * r[0]];
        let a = -roll_binang * core::f64::consts::PI / 32768.0;
        let (c, s) = (a.cos(), a.sin());
        let m = [[0, 1, 2].map(|k| r[k] * c + dn[k] * s), [0, 1, 2].map(|k| dn[k] * c - r[k] * s), f];
        let t = [0, 1, 2].map(|i| -(m[i][0] * eye[0] + m[i][1] * eye[1] + m[i][2] * eye[2]));
        (m, t, 120.0 / (fov_deg.clamp(20.0, 85.0) * core::f64::consts::PI / 360.0).tan())
    }

    fn project(v: &FView, p: [f64; 3]) -> Option<(f64, f64)> {
        let q = [0, 1, 2].map(|i| v.0[i][0] * p[0] + v.0[i][1] * p[1] + v.0[i][2] * p[2] + v.1[i]);
        if q[2] < 100.0 {
            return None;
        }
        let (x, y) = (v.2 * q[0] / q[2], v.2 * q[1] / q[2]);
        (x.abs() < 200.0 && y.abs() < 160.0).then_some((x, y))
    }

    fn int_view(v: (Mat3I16, [i32; 3], u16)) -> FView {
        (v.0.m.map(|row| row.map(|e| e as f64 / 4096.0)), v.1.map(|e| e as f64), v.2 as f64)
    }

    /// The reference camera per 20 Hz frame (eye, at, roll binang, fov degrees) and the port's [`SplineState`] after each step.
    fn run(cam: &TitleCam) -> (Vec<([f64; 3], [f64; 3], f64, f64, usize)>, Vec<SplineState>) {
        let segs = cam.segments();
        let mut s = SplineState::new();
        let (mut shot, mut key, mut cur, mut done) = (usize::MAX, 0, 0.0f32, false);
        let (mut eye, mut at) = (([0.0f32; 3], 0.0f32, 60.0f32), ([0.0f32; 3], 0.0f32, 60.0f32));
        let (mut rv, mut pv) = (Vec::new(), Vec::new());
        for frame in 0..cam.total_frames() {
            cam.step(&mut s, frame);
            let now = cam.active_segment(frame);
            let seg = segs[now];
            if now != shot {
                let (e0, a0) = (cam.eye_points()[seg.eye_start as usize], cam.at_points()[seg.at_start as usize]);
                (shot, key, cur, done) = (now, 0, 0.0, false);
                eye = ([e0.x as f32, e0.y as f32, e0.z as f32], 0.0, e0.fov as f32 / 4096.0);
                at = ([a0.x as f32, a0.y as f32, a0.z as f32], 0.0, e0.fov as f32 / 4096.0);
            }
            if !done {
                let ep = &cam.eye_points()[seg.eye_start as usize..(seg.eye_start + seg.eye_count) as usize];
                let ap = &cam.at_points()[seg.at_start as usize..(seg.at_start + seg.at_count) as usize];
                done = ref_advance(ep, &mut key, &mut cur, &mut eye) || ref_advance(ap, &mut key, &mut cur, &mut at);
            }
            let f = |v: [f32; 3]| v.map(|e| e as f64);
            rv.push((f(eye.0), f(at.0), at.1 as f64 * 256.0, at.2 as f64, now));
            pv.push(s);
        }
        (rv, pv)
    }

    fn probes(cam: &TitleCam) -> Vec<[f64; 3]> {
        cam.at_points().iter().map(|p| [p.x as f64, p.y as f64, p.z as f64]).collect()
    }

    /// The largest second difference over the probes of `(drawn - reference)` at three consecutive samples of one shot: 0 for an
    /// offset or a smooth drift, the size of the flick for a picture that jumps off the path and back.
    fn flick(probes: &[[f64; 3]], d: [&Drawn; 3], r: [&FView; 3]) -> f64 {
        let mut worst = 0.0f64;
        'probe: for p in probes {
            let mut e = [(0.0, 0.0); 3];
            for i in 0..3 {
                let (Some(a), Some(b)) = (project(r[i], *p), d[i](*p)) else { continue 'probe };
                e[i] = (b.0 - a.0, b.1 - a.1);
            }
            worst = worst.max((e[2].0 - 2.0 * e[1].0 + e[0].0).hypot(e[2].1 - 2.0 * e[1].1 + e[0].1));
        }
        worst
    }

    /// Per 20 Hz frame: the port's flick off the reference (pixels), the reference's own largest probe step, and whether both
    /// cameras held still over the three frames.
    pub(super) fn replay(cam: &TitleCam) -> Vec<(u32, f64, f64, bool)> {
        replay_with(cam, &|f, s| int_view(cutscene_view(cam, f, s, [0; 3], 0)))
    }

    /// [`replay`] with the drawn view built by `view` from the frame and the port's spline state.
    pub(super) fn replay_with(cam: &TitleCam, view: &dyn Fn(u32, &SplineState) -> FView) -> Vec<(u32, f64, f64, bool)> {
        replay_drawn(cam, &|f, s| {
            let v = view(f, s);
            Box::new(move |p| project(&v, p))
        })
    }

    /// A frame's drawn screen position of a probe.
    type Drawn = Box<dyn Fn([f64; 3]) -> Option<(f64, f64)>>;

    /// [`replay`] with the drawn picture of each frame given as a projection of the probes.
    pub(super) fn replay_drawn(cam: &TitleCam, drawn: &dyn Fn(u32, &SplineState) -> Drawn) -> Vec<(u32, f64, f64, bool)> {
        let (rv, pv) = run(cam);
        let pr = probes(cam);
        let rviews: Vec<FView> = rv.iter().map(|r| ref_view(r.0, r.1, r.2, r.3)).collect();
        let dproj: Vec<Drawn> = (0..pv.len()).map(|f| drawn(f as u32, &pv[f])).collect();
        let mut out = Vec::new();
        for f in 2..rv.len() {
            if rv[f].4 != rv[f - 2].4 {
                continue;
            }
            let fl = flick(&pr, [&dproj[f - 2], &dproj[f - 1], &dproj[f]], [&rviews[f - 2], &rviews[f - 1], &rviews[f]]);
            let step = pr.iter().filter_map(|p| Some((project(&rviews[f], *p)?, project(&rviews[f - 1], *p)?))).map(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1)).fold(0.0, f64::max);
            let still = |a: &SplineState, b: &SplineState| a.eye == b.eye && a.at == b.at && a.fov == b.fov && a.roll == b.roll;
            let held = step < 1e-6 && still(&pv[f], &pv[f - 1]) && still(&pv[f - 1], &pv[f - 2]);
            out.push((f as u32, fl, step, held));
        }
        out
    }

    pub(super) fn scripts() -> Vec<(String, Vec<u32>, usize)> {
        let root = std::env::var("OOT_MIDO_DATA").expect("cooked data");
        let mut v = Vec::new();
        for n in ["spot10_cs4", "spot04_cs4", "spot04_cs5", "spot04_cs6", "spot04_saria_greeting", "spot04_navi_opening", "link_home_wakeup",
            "link_home_sleep", "spot00_intro_nightmare"] {
            let (w, len) = load(&format!("{root}/scenes/{n}.otcm"));
            v.push((n.to_string(), w, len));
        }
        // The Deku Tree mouth's four scripts (TMB1 parts 1 to 4).
        let (w, len) = load(&format!("{root}/actors/deku_tree_mouth.tmb"));
        let b = bytes(&w, len);
        let mut cursor = 60usize;
        for i in 0..5 {
            let n = u32::from_le_bytes(b[4 + i * 4..8 + i * 4].try_into().unwrap()) as usize;
            if i >= 1 {
                let mut pw = vec![0u32; (n + 3) / 4];
                unsafe { core::ptr::copy_nonoverlapping(b[cursor..].as_ptr(), pw.as_mut_ptr().cast::<u8>(), n) };
                v.push((format!("deku_tree_mouth part {i}"), pw, n));
            }
            cursor = (cursor + n + 3) & !3;
        }
        v
    }

    fn stats(v: impl Iterator<Item = f64> + Clone) -> (f64, f64, usize) {
        let n = v.clone().count().max(1);
        (v.clone().fold(0.0, f64::max), v.clone().sum::<f64>() / n as f64, v.filter(|x| *x >= 1.0).count())
    }

    /// Every cooked script at 20 Hz: a held shot (the reference does not move) holds still, and the drawn camera keeps to the N64
    /// path but for the GTE's whole-unit translation (a shot that moved flicked by up to ten pixels from its weights alone).
    /// `SHAKE_DUMP=<name>` prints the per-frame table.
    #[test]
    fn cutscene_cameras_hold_the_path() {
        // The harnesses that borrow this file without the cooked data (hintnuts-check, gohma-check) skip it; player-check's
        // run-tests.sh sets it.
        if std::env::var("OOT_MIDO_DATA").is_err() {
            return;
        }
        for (name, w, len) in scripts() {
            let cam = TitleCam::new(bytes(&w, len)).unwrap();
            let rows = replay(&cam);
            let n = rows.len().max(1) as f64;
            let max = rows.iter().map(|r| r.1).fold(0.0, f64::max);
            let mean = rows.iter().map(|r| r.1).sum::<f64>() / n;
            let held = rows.iter().filter(|r| r.3).map(|r| r.1).fold(0.0, f64::max);
            let big = rows.iter().filter(|r| r.1 >= 1.0).count();
            println!("{name:24} frames {:5} flick max {max:5.2} mean {mean:5.3} px, frames >= 1 px {big:4}, held shots {held:4.2} px", rows.len());
            if std::env::var("SHAKE_DUMP").map_or(false, |d| name.contains(&d)) {
                for r in &rows {
                    println!("  tick {:4} flick {:5.2} ref step {:6.2}", r.0, r.1, r.2);
                }
            }
            assert!(held < 0.5 && mean < 0.5, "{name}: the camera shakes off the N64 path");
        }
    }
    /// Where the residue comes from: the drawn camera with one part at a time made exact (`SHAKE_PARTS=1`).
    #[test]
    fn cutscene_camera_residue_parts() {
        if std::env::var("OOT_MIDO_DATA").is_err() || std::env::var("SHAKE_PARTS").is_err() {
            return;
        }
        for (name, w, len) in scripts() {
            let cam = TitleCam::new(bytes(&w, len)).unwrap();
            // The Q4 eye with the drawn rotation, the translation exact.
            let exact_t = |f: u32, s: &SplineState| {
                let v = cutscene_view(cam_ref(&cam), f, s, [0; 3], 0);
                let mut fv = int_view(v);
                let e = s.eye.map(|x| x as f64 / 16.0);
                fv.1 = [0, 1, 2].map(|i| -(fv.0[i][0] * e[0] + fv.0[i][1] * e[1] + fv.0[i][2] * e[2]));
                fv
            };
            // Translation rounded to 1/2^k unit.
            let fine_t = |k: i32| move |f: u32, s: &SplineState| {
                let mut fv = exact_t(f, s);
                let q = (1 << k) as f64;
                fv.1 = fv.1.map(|t| (t * q).round() / q);
                fv
            };
            // `look_at` and the roll: the prologue's cameras (nightmare, Navi's opening, title, house) before they took `look_at_fine`.
            let prologue = |_f: u32, s: &SplineState| {
                let mut v = look_at(s.eye, s.at);
                crate::cam_roll::apply_roll(&mut v, s.roll);
                int_view((v.0, v.1, proj_for_fov(s.fov)))
            };
            let st = |rows: Vec<(u32, f64, f64, bool)>| {
                let n = rows.len().max(1) as f64;
                (rows.iter().map(|r| r.1).fold(0.0, f64::max), rows.iter().map(|r| r.1).sum::<f64>() / n, rows.iter().filter(|r| r.1 >= 1.0).count())
            };
            let a = st(replay(&cam));
            let p = st(replay_with(&cam, &prologue));
            if std::env::var("SHAKE_PARTS").map_or(false, |d| name.contains(&d)) {
                for r in replay_with(&cam, &exact_t).iter().filter(|r| r.1 >= 1.0) {
                    println!("  exact tick {:4} flick {:5.2} ref step {:6.2} shot {}", r.0, r.1, r.2, cam.active_segment(r.0));
                }
            }
            let e = st(replay_with(&cam, &exact_t));
            // The GTE's integers: view position (R.p >> 12) + t, the screen h X / Z in whole pixels; then the renderer's fine move.
            let camr = &cam;
            // fold: the view space 2^fold times finer (rotation and translation scaled, the translation from its Q4 remainder).
            let gte_fold = |fine: bool, fold: u32| move |f: u32, s: &SplineState| -> Drawn {
                let v = cutscene_view(camr, f, s, [0; 3], 0);
                let rem = Some(view_frac_q4(&v.0, v.1, s.eye)).filter(|_| fine);
                let tf: [i32; 3] = core::array::from_fn(|k| (v.1[k] << fold) + rem.map_or(0, |r| (r[k] + if fold >= 4 { 0 } else { 1 << (3 - fold) }) >> (4 - fold.min(4))));
                Box::new(move |p: [f64; 3]| {
                    let p = p.map(|c| c as i32);
                    let q: [i32; 3] = core::array::from_fn(|k| ((((v.0.m[k][0] as i64 * p[0] as i64 + v.0.m[k][1] as i64 * p[1] as i64 + v.0.m[k][2] as i64 * p[2] as i64) << fold) >> 12) as i32) + tf[k]);
                    if q[2] < 100 << fold {
                        return None;
                    }
                    let n = ((v.2 as i64) << 16) / q[2] as i64;
                    let (x, y) = ((n * q[0] as i64 >> 16) as i32, (n * q[1] as i64 >> 16) as i32);
                    ((x.abs() < 200) && (y.abs() < 160)).then_some((x as f64, y as f64))
                })
            };
            let gte = |fine: bool| move |f: u32, s: &SplineState| -> Drawn {
                let v = cutscene_view(camr, f, s, [0; 3], 0);
                let rem = Some(view_frac_q4(&v.0, v.1, s.eye)).filter(|_| fine);
                Box::new(move |p: [f64; 3]| {
                    let p = p.map(|c| c as i32);
                    let q: [i32; 3] = core::array::from_fn(|k| ((v.0.m[k][0] as i32 * p[0] + v.0.m[k][1] as i32 * p[1] + v.0.m[k][2] as i32 * p[2]) >> 12) + v.1[k]);
                    if q[2] < 100 {
                        return None;
                    }
                    let n = ((v.2 as i32) << 16) / q[2];
                    let (mut x, mut y) = ((n as i64 * q[0] as i64 >> 16) as i32, (n as i64 * q[1] as i64 >> 16) as i32);
                    if let Some(r) = rem {
                        let (dx, dy) = fine_offset(v.2 as i32, x, y, q[2], r);
                        (x, y) = (x + dx, y + dy);
                    }
                    ((x.abs() < 200) && (y.abs() < 160)).then_some((x as f64, y as f64))
                })
            };
            let st2 = |rows: Vec<(u32, f64, f64, bool)>| (rows.iter().map(|r| r.1).sum::<f64>() / rows.len().max(1) as f64, rows.iter().filter(|r| r.1 >= 2.0).count(), rows.iter().filter(|r| r.1 >= 4.0).count());
            let gn = st2(replay_drawn(&cam, &gte(false)));
            let gf = st2(replay_drawn(&cam, &gte(true)));
            let f2 = st2(replay_drawn(&cam, &gte_fold(true, 2)));
            let f3 = st2(replay_drawn(&cam, &gte_fold(true, 3)));
            let f4 = st2(replay_drawn(&cam, &gte_fold(true, 4)));
            // Exact view (float), whole pixels: the floor any PS1 picture keeps.
            let ideal = st2(replay_drawn(&cam, &|f: u32, s: &SplineState| -> Drawn {
                let v = exact_t(f, s);
                Box::new(move |p| project(&v, p).map(|(x, y)| (x.floor(), y.floor())))
            }));
            println!("{name:24} GTE px (mean, >=2, >=4): now {:5.3} {:4} {:4} | t fine {:5.3} {:4} {:4} | fold4 {:5.3} {:4} {:4} | fold8 {:5.3} {:4} {:4} | fold16 {:5.3} {:4} {:4} | exact view {:5.3} {:4} {:4}",
                gn.0, gn.1, gn.2, gf.0, gf.1, gf.2, f2.0, f2.1, f2.2, f3.0, f3.1, f3.2, f4.0, f4.1, f4.2, ideal.0, ideal.1, ideal.2);
            let h = st(replay_with(&cam, &fine_t(1)));
            let q = st(replay_with(&cam, &fine_t(2)));
            let o = st(replay_with(&cam, &fine_t(3)));
            println!("{name:24} look_at {:6.2} {:5.3} {:4} | now {:6.2} {:5.3} {:4} | t/2 {:5.2} {:5.3} {:4} | t/4 {:5.2} {:5.3} {:4} | t/8 {:5.2} {:5.3} {:4} | exact {:5.2} {:5.3} {:4}",
                p.0, p.1, p.2, a.0, a.1, a.2, h.0, h.1, h.2, q.0, q.1, q.2, o.0, o.1, o.2, e.0, e.1, e.2);
        }
    }
    fn cam_ref<'a, 'b>(c: &'b TitleCam<'a>) -> &'b TitleCam<'a> { c }

    /// What the GTE's whole-unit translation `t` leaves out of the view `r` from the Q4 `eye`: `-R . eye` in 1/16 unit, rounded, less
    /// `16 t`. A few sixteenths either way for `look_at_fine`'s rounded translation (more after a roll turned it).
    fn view_frac_q4(r: &Mat3I16, t: [i32; 3], eye: [i32; 3]) -> [i32; 3] {
        let whole = eye.map(|v| v >> 4);
        let frac = eye.map(|v| v & 15);
        let row = |k: usize| {
            let m = &r.m[k];
            // (R . whole) is Q12 world (Q4 << 8), under 2^31 for |whole| < 32768; (R . frac) is Q12 of Q4.
            let w = m[0] as i32 * whole[0] + m[1] as i32 * whole[1] + m[2] as i32 * whole[2];
            let f = m[0] as i32 * frac[0] + m[1] as i32 * frac[1] + m[2] as i32 * frac[2];
            -(((w + 128) >> 8) + ((f + 2048) >> 12)) - (t[k] << 4)
        };
        [row(0), row(1), row(2)]
    }

    /// The screen move (whole pixels) that takes a vertex the GTE projected under the whole-unit translation to where the full
    /// translation puts it: `h (X + fx/16) / (Z + fz/16) - h X / Z`, to first order `(h fx - x fz) / 16 Z`, with `x`, `y` the vertex's
    /// screen position from the centre, `z` its depth (>= 1) and `f` the remainder ([`view_frac_q4`]). Zero, with no divide, when
    /// under half a pixel (the far scenery of most shots).
    fn fine_offset(h: i32, x: i32, y: i32, z: i32, f: [i32; 3]) -> (i32, i32) {
        let nx = h * f[0] - x * f[2];
        let ny = h * f[1] - y * f[2];
        let half = z << 3;
        if nx.abs() < half && ny.abs() < half {
            return (0, 0);
        }
        let round = |n: i32| (n + if n < 0 { -half } else { half }) / (half << 1);
        (round(nx), round(ny))
    }
}
