//! The talk camera: `Camera_KeepOn3` (z_camera.c), which `Player_UpdateCamAndSeqModes` selects as `CAM_MODE_TALK`
//! while Link talks to his focus actor (`Player_SetupTalk` makes the talk actor the focus). It frames Link and the
//! actor from beside them, eases there over the setting's timer and holds until the talk ends.
//!
//! The setting row is `sSetNormal0ModeTalkData` (the TALK mode of both NORMAL0 and DUNGEON0), read from the ROM by
//! `tools/oot-extract --camera-talk` into `data/camera/talk_keep3.bin`. The interface field of the camera rows drives
//! the letterbox and the HUD (`Camera_UpdateInterface`, `Letterbox_Update`, `Interface_UpdateHudAlphas`): see
//! [`Interface`].
//!
//! Fixed point as in `focus_camera`: lengths `W` (Q8), ratios and degrees `S` (Q12), angles binary.
//! `Camera_BGCheck` runs against the scene's static collision, the same mesh the follow camera's checks use.
use crate::collision::Col;
use crate::focus_camera::{Camera, ModeError, PlayerFrame};
use crate::focus_math::{self as math, Geo};
use crate::nf::{self, S, W};
pub use crate::talk_math::{segment_meets_cylinder, ButtonFade, Cylinder, Interface, LETTERBOX_LARGE, LETTERBOX_MEDIUM, LETTERBOX_NONE};

/// `sSetNormal0ModeTalkData`: twelve `CameraModeValue.val`s, little-endian `i16`, in the row's order (y offset, eye
/// distance, eye distance next, swing yaw initial and final, swing pitch initial and final, swing pitch adjust, fov,
/// at step scale, timer, interface field).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.rodata")]
static TALK_DATA: [u8; 24] = *include_bytes!("../../data/camera/talk_keep3.bin");

/// `sCamCheckAroundOffsetsYaw` / `sCamCheckAroundOffsetsPitch` (z_camera_data.inc.c): in `talk_math`, which the host checks build,
/// since the KeepOn4 of `chest_camera` (Navi's talk) walks them too.
pub(crate) use crate::talk_math::{AROUND_PITCH, AROUND_YAW};
//
//
//
//

/// `KEEPON3_FLAG_4`, `KEEPON3_FLAG_5`, `KEEPON3_FLAG_7` (the low byte of the interface field).
const FLAG_4: u16 = 1 << 4;
const FLAG_5: u16 = 1 << 5;
const FLAG_7: u16 = 1 << 7;

/// The KeepOn3 read-only data, `GET_NEXT_RO_DATA` / `GET_NEXT_SCALED_RO_DATA` of the row.
struct Data {
    y_offset: S,
    min_distance: W,
    max_distance: W,
    swing_yaw: [S; 2],
    swing_pitch: [S; 2],
    swing_pitch_adjust: S,
    fov: S,
    at_scale_max: S,
    timer: i16,
    interface: u16,
}

#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
fn talk_data() -> Data {
    let value = |k: usize| i32::from(i16::from_le_bytes([TALK_DATA[2 * k], TALK_DATA[2 * k + 1]]));
    let degrees = |k: usize| S::int(value(k));
    Data {
        y_offset: S::ratio(value(0), 100),
        min_distance: W::units(value(1)),
        max_distance: W::units(value(2)),
        swing_yaw: [degrees(3), degrees(4)],
        swing_pitch: [degrees(5), degrees(6)],
        swing_pitch_adjust: S::ratio(value(7), 100),
        fov: degrees(8),
        at_scale_max: S::ratio(value(9), 100),
        timer: value(10) as i16,
        interface: value(11) as u16,
    }
}

/// `Camera_BGCheck(camera, from, to)`: `Camera_BGCheckInfo`'s moved point, and whether a poly was met.
// Size over speed: once per talk eye candidate and once per eased frame (the camera image's window slack is small).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
fn background_check(col: Option<&Col>, from: [W; 3], to: [W; 3]) -> ([W; 3], bool) {
    let difference = nf::sub3(to, from);
    let distance = nf::length(difference).max(W::ratio(1, 100));
    // OLib_Vec3fDistNormalize(from, to), as Q8 of a unit vector.
    let toward_from = difference.map(|v| -(v / distance).to_w());
    let Some(col) = col else { return (to, false) };
    let mut geo = math::between(from, to);
    geo.r += W::units(8);
    let reach = math::add_geo(from, geo);
    let units = |p: [W; 3]| p.map(|v| v.trunc());
    let (landing, poly) = match col.camera_bg_line_test(units(from), units(reach)) {
        Some(hit) => (hit.pos.map(W::units), hit.poly),
        None => {
            let probe = units(to);
            match col.camera_floor(probe[0], probe[1] + 5, probe[2]) {
                Some((floor, poly)) if to[1] - W::units(floor) <= W::units(5) => ([to[0], W::units(floor + 1), to[2]], poly),
                _ => {
                    let moved = [to[0] + toward_from[0], to[1] + toward_from[1], to[2] + toward_from[2]];
                    return (moved, false);
                }
            }
        }
    };
    // The poly's unit normal (Q15) as one unit in Q8.
    let normal = col.normal(poly).map(|n| W(n >> 7));
    ([landing[0] + normal[0], landing[1] + normal[1], landing[2] + normal[2]], true)
}

/// What the talk camera needs from the frame: the focus actor's focus position, Link's frame, the scene collision
/// and the actors whose OC cylinders `CollisionCheck_LineOCCheck` meets (every one but the talk actor and Link).
pub struct Scene<'a, 'c> {
    pub target: [W; 3],
    pub player: PlayerFrame,
    pub col: Option<&'a Col<'c>>,
    pub occlusion: Occlusion<'a>,
    /// The talk actor's pool slot.
    pub exclude: Option<u8>,
}

/// Actor cylinders available for a single camera update. KeepOn3 omits its
/// talk target, while the KeepOn4 modes in this slice exclude only Link.
pub struct Occlusion<'a> {
    pub pool: &'a crate::actors::ActorSystem,
    pub room: u8,
    /// Mido has a separate controller and is not part of the room pool.
    pub mido: Option<&'a [i32; 3]>,
}

impl Occlusion<'_> {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn blocked(&self, player: [i32; 3], exclude: Option<u8>, a: [W; 3], b: [W; 3]) -> bool {
        self.mido.is_some_and(|pos| segment_meets_cylinder(a, b, Cylinder {
            position: pos.map(|v| v >> 8), radius: 36, height: 46, y_shift: 0,
        })) || self.pool.line_meets_oc(self.room, player, exclude, a, b)
    }
}

impl crate::chest_camera::EyeActors for Occlusion<'_> {
    #[inline(always)]
    fn meets(&self, at: [i32; 3], eye: [i32; 3]) -> bool {
        // KeepOn4 tests from directly over the player. The pool's range check uses XZ.
        self.blocked(at.map(|v| v >> 8), None, crate::nf::w3(at), crate::nf::w3(eye))
    }
}

/// `KeepOn3ReadWriteData` plus the mode's reload state.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Talk {
    /// The talk camera ran on the previous camera tick (a mode change reloads it, `RELOAD_PARAMS`).
    pub active: bool,
    anim_timer: i16,
    at_target: [W; 3],
    /// `eyeToAtTargetYaw/Pitch/R` kept as the whole step and the triangular divisor they were divided by.
    yaw_total: i16,
    pitch_total: i16,
    r_total: W,
    divisor: i16,
    /// Which eye direction the reload kept: 0 the first, `k + 1` after `sCamCheckAroundOffsets[k]` (for the journeys).
    candidate: u8,
    /// The talk actor (`Player_SetupTalk`'s focus actor), set when a talk opens.
    pub owner: Option<crate::dyna_owners::ActorOwner>,
}

impl Talk {
    pub const fn new() -> Self {
        Self {
            active: false,
            anim_timer: 0,
            at_target: [W::ZERO; 3],
            yaw_total: 0,
            pitch_total: 0,
            r_total: W::ZERO,
            divisor: 1,
            candidate: 0,
            owner: None,
        }
    }

    /// One `Camera_KeepOn3` call. The first tick of the mode is `RELOAD_PARAMS`: the original locks the view on that
    /// frame and runs the reload in the same frame's second `Camera_Update` (`Play_Draw`'s `view.unk_124` path), so it
    /// moves nothing on screen; the following ticks ease `at` and the eye over the row's timer, then hold.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    pub fn update(&mut self, camera: &mut Camera, scene: &Scene<'_, '_>) -> Result<(), ModeError> {
        let data = talk_data();
        let reload = !self.active;
        self.active = true;
        let height = scene.player.height;
        // yNormal = 1.0 + CAM_YOFFSET_NORM - CAM_YOFFSET_NORM * (68.0 / playerHeight)
        let normal = S::ONE - S::ratio(1, 10) - (S::ratio(-1, 10) * (W::units(68) / height));
        let player_height = height + data.y_offset * height * normal;
        let next = math::between(camera.at, camera.eye_next);
        let position = scene.player.position;
        let head = [position[0], position[1] + player_height, position[2]];
        let mut toward_target = math::between(head, scene.target);
        if reload {
            let ratio = if data.max_distance < toward_target.r { S::ONE } else { toward_target.r / data.max_distance };
            self.anim_timer = data.timer;
            let step = (S::ONE - ratio) * toward_target.r / i32::from(data.timer);
            let lerp = |pair: [S; 2]| pair[0] + (pair[1] - pair[0]) * ratio;
            let mut adjust = Geo::default();
            // (s16)(-(pitch * swingPitchAdj)), truncated toward zero.
            let pitch_adjust = -((i32::from(toward_target.pitch) * data.swing_pitch_adjust.0) / 4096);
            adjust.pitch = math::camera_angle(lerp(data.swing_pitch)).wrapping_add(pitch_adjust as i16);
            let swing = math::camera_angle(lerp(data.swing_yaw));
            let side = toward_target.yaw.wrapping_sub(next.yaw) < 0;
            let behind = toward_target.yaw.wrapping_sub(0x7FFF);
            adjust.yaw = if data.interface & FLAG_4 != 0 {
                if side { toward_target.yaw.wrapping_add(swing) } else { toward_target.yaw.wrapping_sub(swing) }
            } else if data.interface & FLAG_5 != 0 {
                if side { behind.wrapping_sub(swing) } else { behind.wrapping_add(swing) }
            } else if i32::from(toward_target.yaw.wrapping_sub(next.yaw)).abs() < 0x3FFF {
                if side { toward_target.yaw.wrapping_add(swing) } else { toward_target.yaw.wrapping_sub(swing) }
            } else if side {
                behind.wrapping_sub(swing)
            } else {
                behind.wrapping_add(swing)
            };
            let previous = toward_target.r;
            toward_target.r = step * S::ratio(6, 10) + previous * S::ratio(4, 10);
            let (base_yaw, base_pitch) = (adjust.yaw, adjust.pitch);
            self.at_target = math::add_geo(head, toward_target);
            adjust.r = data.min_distance + previous * S::ratio(1, 2);
            let mut eye = math::add_geo(self.at_target, adjust);
            self.candidate = 0;
            if data.interface & FLAG_7 == 0 {
                for index in 0..AROUND_YAW.len() {
                    let blocked = scene.occlusion.blocked(scene.player.position.map(W::trunc), scene.exclude, self.at_target, eye)
                        || background_check(scene.col, self.at_target, eye).1;
                    if !blocked {
                        break;
                    }
                    adjust.yaw = base_yaw.wrapping_add(AROUND_YAW[index]);
                    adjust.pitch = base_pitch.wrapping_add(AROUND_PITCH[index]);
                    eye = math::add_geo(self.at_target, adjust);
                    self.candidate = index as u8 + 1;
                }
            }
            let timer = i32::from(self.anim_timer);
            self.divisor = (((timer + 1) * timer) >> 1) as i16;
            self.yaw_total = adjust.yaw.wrapping_sub(next.yaw);
            self.pitch_total = adjust.pitch.wrapping_sub(next.pitch);
            self.r_total = adjust.r - next.r;
            return Ok(());
        }
        if self.anim_timer != 0 {
            let timer = i32::from(self.anim_timer);
            for axis in 0..3 {
                camera.at[axis] += (self.at_target[axis] - camera.at[axis]) / timer;
            }
            let divisor = i32::from(self.divisor);
            let adjust = Geo {
                r: W((self.r_total.0 * timer) / divisor) + next.r + W::units(1),
                yaw: next.yaw.wrapping_add(((i32::from(self.yaw_total) * timer) / divisor) as i16),
                pitch: next.pitch.wrapping_add(((i32::from(self.pitch_total) * timer) / divisor) as i16),
            };
            camera.eye_next = math::add_geo(camera.at, adjust);
            camera.eye = camera.eye_next;
            camera.fov = nf::lerp_s(data.fov, camera.fov, S::ratio(1, 2), S::ONE);
            camera.roll = crate::focus_camera::lerp_angle(0, camera.roll, S::ratio(1, 2), 10);
            camera.at_lerp = crate::focus_camera::clamp_lerp(camera.at_lerp, data.at_scale_max);
            camera.eye = background_check(scene.col, camera.at, camera.eye).0;
            self.anim_timer -= 1;
        }
        Ok(())
    }
}

/// The focus or talk camera's fields the frame needs, for the gates and journeys.
#[inline(always)]
pub fn mode_word(talk: &Talk, interface: &Interface) -> i32 {
    i32::from(talk.active) | i32::from(talk.anim_timer) << 8 | i32::from(interface.letterbox) << 16 | if talk.active { i32::from(talk.candidate) << 24 } else { 0 }
}

