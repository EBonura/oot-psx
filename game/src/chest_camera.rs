//! Camera_Demo3 opening and CAM_ITEM_TYPE_9 presentation for the ordinary
//! child sword chest. Coordinates are Q8; camera parameters follow z_camera.

use crate::{
    collision::Col,
    fixed,
    followcam::{self, FollowCam, Geo},
    player, titlecam,
};
use psx_gte::math::Mat3I16;

pub struct ChestCamera {
    pub eye: [i32; 3],
    /// `camera->eyeNext`: the eye before `Camera_BGCheck` moves it one unit toward `at` (the original derives the
    /// next direction from this, not from the checked eye, so the unit never accumulates).
    eye_next: [i32; 3],
    /// `camera->dist` (KeepOn4 eases it toward the item distance on its own, unchecked).
    dist: i32,
    pub at: [i32; 3],
    initial: [i32; 3],
    yaw: i16,
    direction: i16,
    tick: u16,
    scale: i32,
    presenting: bool,
    pitch_target: i16,
    yaw_target: i16,
    pitch_step: i16,
    timer: u8, /* an item (CAM_ITEM_TYPE_9, 0), Navi's C-up talk (type 11, TURN_NAVI) or Link's death (type 12, TURN_DEATH), its yaw step, and the projection distance (Q8) */ turn: u8, yaw_step: i16, proj: i32,
}

/// CollisionCheck_LineOCCheck for item, fairy and game-over cameras.
pub trait EyeActors {
    fn meets(&self, at: [i32; 3], eye: [i32; 3]) -> bool;
}

#[cfg(test)]
impl<const N: usize> EyeActors for [crate::talk_math::Cylinder; N] {
    fn meets(&self, at: [i32; 3], eye: [i32; 3]) -> bool {
        self.iter().any(|&c| crate::talk_math::segment_meets_cylinder(crate::nf::w3(at), crate::nf::w3(eye), c))
    }
}

impl ChestCamera {
    /// Positive actor offers enter KeepOn4 directly. Seed from the actual
    /// active scene view; they do not run the chest Demo3 opening camera.
    pub fn actor_presentation(eye: [i32; 3], at: [i32; 3]) -> Self {
        Self {
            eye,
            eye_next: eye,
            dist: 0,
            at,
            initial: at,
            yaw: 0,
            direction: 1,
            tick: 0,
            scale: fixed::ONE,
            presenting: true,
            pitch_target: 0,
            yaw_target: 0,
            pitch_step: 0,
            timer: 0, turn: 0, yaw_step: 0, proj: PROJ_60,
        }
    }

    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    #[optimize(size)]
    pub fn new(
        position: [i32; 3],
        ground_y: i32,
        yaw: i16,
        frame: u32,
        col: Option<&Col>,
        camera: &FollowCam,
    ) -> Self {
        let initial = [position[0], ground_y * 256, position[2]];
        let mut direction: i16 = if frame & 1 != 0 { 1 } else { -1 };
        let angle = yaw.wrapping_sub(direction.wrapping_mul(0x3fff));
        let center = followcam::add_geo(
            initial,
            &Geo {
                r: 40 * 256,
                pitch: 0,
                yaw,
            },
        );
        let center = [center[0], initial[1] + 40 * 256, center[2]];
        let side = followcam::add_geo(
            center,
            &Geo {
                r: 75 * 256,
                pitch: 0,
                yaw: angle,
            },
        );
        let side = [side[0], initial[1] + 5 * 256, side[2]];
        if camera.item_eye_check(center, side, col).1 {
            direction = -direction;
        }
        let at = followcam::add_geo(
            initial,
            &Geo {
                r: followcam::geo_of(0, 40, 20).r,
                pitch: followcam::geo_of(0, 40, 20).pitch,
                yaw,
            },
        );
        let offset = Geo {
            r: 50 * 256,
            pitch: 0xee3au16 as i16,
            yaw: yaw.wrapping_add((0xd558u16 as i16).wrapping_mul(direction)),
        };
        Self {
            eye: followcam::add_geo(at, &offset),
            eye_next: followcam::add_geo(at, &offset),
            dist: 0,
            at,
            initial,
            yaw,
            direction,
            tick: 1,
            scale: fixed::ONE,
            presenting: false,
            pitch_target: 0,
            yaw_target: offset.yaw,
            pitch_step: 0,
            timer: 0, turn: 0, yaw_step: 0, proj: PROJ_60,
        }
    }

    pub fn begin_presentation(&mut self) {
        self.eye_next = self.eye;
        self.presenting = true;
        self.tick = 0;
    }

    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    #[optimize(size)]
    pub fn update(&mut self, position: [i32; 3], col: Option<&Col>, camera: &FollowCam, actors: &impl EyeActors) {
        if self.presenting {
            self.presentation(position, col, camera, actors);
            return;
        }
        let previous = followcam::geo_between(self.at, self.eye);
        if self.tick == 1 {
            self.tick += 1;
            return;
        }
        // The133-frame child opening leaves Demo3 before its148-frame phase2.
        let t = (i32::from(self.tick) - 2).max(0) * fixed::ONE / 146;
        let z = 20 * 256 - fixed::mul(20 * 256, t);
        let sin = fixed::sin(self.yaw);
        let cos = fixed::cos(self.yaw);
        self.at = [
            self.initial[0] + fixed::mul(z, sin),
            self.initial[1] + 40 * 256,
            self.initial[2] + fixed::mul(z, cos),
        ];
        let target = Geo {
            r: 50 * 256 + fixed::mul(25 * 256, t),
            pitch: (i32::from(0xee3au16 as i16) + fixed::mul(-i32::from(0xee3au16 as i16), t))
                as i16,
            yaw: self.yaw.wrapping_add(
                ((i32::from(0xd558u16 as i16)
                    + fixed::mul(
                        i32::from((0x8008u16 as i16).wrapping_sub(0xd558u16 as i16)),
                        t,
                    )) as i16)
                    .wrapping_mul(self.direction),
            ),
        };
        self.scale -= fixed::ONE / 365;
        let offset = Geo {
            r: followcam::lerp_ceil(target.r, previous.r, self.scale, 2 * 256),
            pitch: followcam::lerp_ceil_s(target.pitch, previous.pitch, self.scale, 10),
            yaw: followcam::lerp_ceil_s(target.yaw, previous.yaw, self.scale, 10),
        };
        self.eye = followcam::add_geo(self.at, &offset);
        self.eye_next = self.eye;
        self.tick += 1;
    }

    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    #[optimize(size)]
    fn presentation(&mut self, position: [i32; 3], col: Option<&Col>, camera: &FollowCam, actors: &impl EyeActors) {
        // KeepOn4 has one lock/reload tick before its six-tick pitch transition.
        if self.tick == 0 {
            self.tick = 1;
            return;
        }
        let previous = geo_between_fine(self.at, self.eye_next);
        let mut target_at = position;
        target_at[1] += player::HEIGHT * 256 + match self.turn { 0 => 1434, TURN_NAVI => -2724, _ => -8602 }; // height*yNormal*0.1=5.6 (Navi's type 11: -0.19, -10.64; the death's type 12: -0.6, -33.6)
        if let Some(c) = col {
            if let Some((floor, _)) = c.camera_floor(
                position[0] >> 8,
                (position[1] >> 8) + player::HEIGHT,
                position[2] >> 8,
            ) {
                if floor * 256 > target_at[1] {
                    target_at[1] = (floor + 10) * 256;
                }
            }
        }
        let distance = match self.turn { 0 => 28 * 256, TURN_NAVI => NAVI_EYE_DIST, _ => DEATH_EYE_DIST };
        if self.tick == 1 {
            self.dist = previous.r;
            self.pitch_target = previous.pitch;
            self.yaw_target = previous.yaw;
            self.choose_eye(&previous, distance, target_at, camera, col, actors);
        }
        for axis in 0..3 {
            self.at[axis] = followcam::lerp_ceil(target_at[axis], self.at[axis], 2048, 51);
        } if self.turn != 0 { let ahead = i32::from(self.turn) * 256; self.at[0] += fixed::mul(ahead, fixed::sin(self.yaw)); self.at[2] += fixed::mul(ahead, fixed::cos(self.yaw)); } // atOffsetPlayerForwards: type 11's 10, type 12's 20
        if self.timer != 0 {
            self.pitch_target = self.pitch_target.wrapping_add(self.pitch_step); self.yaw_target = self.yaw_target.wrapping_add(self.yaw_step);
            self.timer -= 1;
        }
        let offset = Geo {
            r: followcam::lerp_ceil(distance, self.dist, 1024, 2 * 256),
            pitch: followcam::lerp_ceil_s(self.pitch_target, previous.pitch, 1024, 4),
            yaw: followcam::lerp_ceil_s(self.yaw_target, previous.yaw, 1024, 4),
        };
        #[cfg(feature = "chestdiag")]
        {
            let candidate = followcam::add_geo(self.at, &offset);
            let (checked, hit) = camera.item_eye_check(self.at, candidate, col);
            unsafe {
                crate::OOT_CAM_DIAG = [candidate[0], candidate[1], candidate[2], checked[0], checked[1], checked[2],
                    i32::from(hit), self.dist, offset.r, i32::from(offset.pitch), i32::from(offset.yaw), 0];
            }
        }
        self.dist = offset.r; if self.turn == TURN_DEATH { self.proj = followcam::lerp_ceil(PROJ_50, self.proj, 205, 5 * 256); } // fovTarget 50 at fovUpdateRate 0.05 (its last degree at once)
        self.eye_next = followcam::add_geo(self.at, &offset);
        self.eye = camera.item_eye_check(self.at, self.eye_next, col).0;
        self.tick = self.tick.saturating_add(1);
    }

    pub fn view(&self) -> (Mat3I16, [i32; 3], u16) {
        // Diagnostic builds hold the retail item camera (eye and at read from the N64 at the same moment).
        #[cfg(feature = "chestdiag")]
        let (eye, at) = if self.presenting { ([-60902, 55936, 559693], [-59392, 58266, 566016]) } else { (self.eye, self.at) };
        #[cfg(not(feature = "chestdiag"))]
        let (eye, at) = (self.eye, self.at);
        let (r, t) = titlecam::look_at(eye.map(|v| v >> 4), at.map(|v| v >> 4));
        (r, t, (self.proj >> 8) as u16)
    }
}

/// `followcam::geo_between` keeps whole units, which floors the eye height of a 10-unit offset to a pitch two
/// degrees off and holds the camera there: the item camera feeds its own offset back, so it measures in sixteenths.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
fn geo_between_fine(a: [i32; 3], b: [i32; 3]) -> Geo {
    let d = [(b[0] - a[0]) >> 4, (b[1] - a[1]) >> 4, (b[2] - a[2]) >> 4];
    let xz = fixed::hypot(d[0], d[2]);
    Geo {
        r: fixed::hypot(xz, d[1]) << 4,
        pitch: if xz == 0 && d[1] == 0 { 0 } else { fixed::atan2s(xz, d[1]) },
        yaw: if d[0] == 0 && d[2] == 0 { 0 } else { fixed::yaw_of(d[0], d[2]) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indefinitely_open_item_text_does_not_restart_camera_initialization() {
        let follow = FollowCam::new([0, 0, 0], 0);
        let mut camera = ChestCamera::new([0, 0, 0], 0, 0, 0, None, &follow);
        camera.begin_presentation();
        for _ in 0..100 {
            camera.update([0, 0, 0], None, &follow, &[]);
        }
        let initialized_pitch = camera.pitch_target;
        let initialized_yaw = camera.yaw_target;
        for _ in 0..70_000 {
            camera.update([0, 0, 0], None, &follow, &[]);
        }
        assert_eq!(camera.tick, u16::MAX);
        assert_eq!(camera.timer, 0);
        assert_eq!(camera.pitch_target, initialized_pitch);
        assert_eq!(camera.yaw_target, initialized_yaw);
    }
}

// Navi's C-up talk camera. Kept apart at the end of the file so no function above it moves (the profile is keyed by source line).
impl ChestCamera {
    /// `Player_SetTurnAroundCamera(play, CAM_ITEM_TYPE_11)` when Link talks to Navi: CAM_SET_TURN_AROUND, `Camera_KeepOn4` with the
    /// type 11 overrides, seeded from the view on screen; `link_yaw` is `playerPosRot.rot.y` (Link stands still while she talks).
    pub fn navi_talk(eye: [i32; 3], at: [i32; 3], link_yaw: i16) -> Self {
        let mut camera = Self::actor_presentation(eye, at);
        camera.turn = TURN_NAVI;
        camera.yaw = link_yaw;
        camera
    }

    /// `OnePointCutscene_Init(play, 9806, ...)` as Link dies (`func_80836448`): the same setting with the type 12 overrides, held
    /// until the game over menu takes the screen.
    pub fn death(eye: [i32; 3], at: [i32; 3], link_yaw: i16) -> Self {
        let mut camera = Self::navi_talk(eye, at, link_yaw);
        camera.turn = TURN_DEATH;
        camera
    }

    /// `sGameOverLightsIntensity` (`Environment_FadeInGameOverLights`): 2 more each tick of the death, to 254.
    pub fn death_light(&self) -> u8 {
        (self.tick * 2).min(254) as u8
    }
}

/// The projection distance at 60 and at 50 degrees, Q8.
const PROJ_60: i32 = titlecam::H_FOR_FOV[(60 - titlecam::FOV_LO) as usize] as i32 * 256;
const PROJ_50: i32 = titlecam::H_FOR_FOV[(50 - titlecam::FOV_LO) as usize] as i32 * 256;
/// [`ChestCamera::turn`], which is the type's `atOffsetPlayerForwards` too.
const TURN_NAVI: u8 = 10;
const TURN_DEATH: u8 = 20;
/// Navi's type 11 eye distance, 0.7 of playerHeight * yNormal (56): 39.2 units, Q8.
const NAVI_EYE_DIST: i32 = 10035;
/// The death's type 12: 1.6 of it, 89.6 units.
const DEATH_EYE_DIST: i32 = 22938;

impl ChestCamera {
    /// `Camera_KeepOn4`, `CAM_ITEM_TYPE_11`, its reload tick (the rest is `presentation` with the type's numbers: y offset -0.19,
    /// eye distance 0.7, `at` pushed 10 units ahead of Link, the yaw eased like the pitch): KEEPON4_FLAG_1 aims the eye 130 degrees
    /// from behind Link on the side the camera already is, pitch -10, and yaw and pitch step there over the six ticks (type 12: 120
    /// degrees, pitch -2, over 30 ticks). Type 9 starts from the approach yaw.
    /// Test the same wall and floor candidates as Camera_KeepOn4 before easing
    /// into the selected direction. A registered actor can block the eye before a wall does.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    #[optimize(size)]
    fn choose_eye(&mut self, previous: &Geo, distance: i32, at: [i32; 3], camera: &FollowCam, col: Option<&Col>, actors: &impl EyeActors) {
        use crate::talk_math::{AROUND_PITCH, AROUND_YAW};
        // CAM_DEG_TO_BINANG adds half before truncation even for negative angles.
        let (turn, pitch, ticks) = match self.turn {
            0 => (0i16, -3640i16, 6),
            TURN_NAVI => (23665, -1819, 6),
            _ => (21845, -363, 30),
        };
        self.timer = ticks as u8;
        let behind = self.yaw.wrapping_sub(0x7FFF);
        let yaw = if turn == 0 { previous.yaw }
            else if behind.wrapping_sub(previous.yaw) > 0 { behind.wrapping_add(turn) }
            else { behind.wrapping_sub(turn) };
        let mut angle = Geo { r: distance, pitch, yaw };
        // The final offset is (0, 0), the original fallback with all directions blocked.
        for i in 0..AROUND_YAW.len() {
            let eye = followcam::add_geo(at, &angle);
            if !actors.meets(at, eye) && !camera.item_eye_check(at, eye, col).1 { break; }
            angle.yaw = yaw.wrapping_add(AROUND_YAW[i]);
            angle.pitch = pitch.wrapping_add(AROUND_PITCH[i]);
        }
        self.yaw_step = angle.yaw.wrapping_sub(previous.yaw) / ticks;
        self.pitch_step = angle.pitch.wrapping_sub(previous.pitch) / ticks;
    }
}

#[cfg(test)]
mod navi_talk_tests {
    use super::*;

    #[test]
    fn a_cylinder_alone_can_redirect_the_eye() {
        let follow = FollowCam::new([0; 3], 0);
        let mut camera = ChestCamera::actor_presentation([0, 50 << 8, -50 << 8], [0, 50 << 8, 0]);
        let pillar = crate::talk_math::Cylinder { position: [0, 0, -20], radius: 3, height: 80, y_shift: 0 };
        for _ in 0..2 {
            camera.update([0; 3], None, &follow, &[pillar]);
        }
        assert_eq!(camera.yaw_step, 0x0aaa / 6);
    }

    #[test]
    fn keep_on_4_checks_alternate_eyes_at_the_kokiri_walls() {
        let bytes = std::fs::read(std::env::var("OOT_CRAWL_COL").unwrap()).unwrap();
        let col = Col::new(&bytes).unwrap();
        let degrees = |d: f32| (d * 182.04167 + 0.5) as i16;
        for (mode, height, radius, pitch, turn, ticks) in [
            (0, 1434, 7168, -20.0, 0.0, 6),
            (TURN_NAVI, -2724, 10035, -10.0, 130.0, 6),
            (TURN_DEATH, -8602, 22938, -2.0, 120.0, 30),
        ] {
            let mut cases = [0; 3];
            for x in (-1510..-1090).step_by(32) {
                for z in (40..440).step_by(40) {
                    let Some((y,_)) = col.camera_floor(x, 300, z) else { continue };
                    let position = [x,y,z].map(|p| p << 8);
                    let mut at = position;
                    at[1] += player::HEIGHT * 256 + height;
                    // A bridge or a sloped floor above the feet can raise the camera target.
                    if let Some((surface, _)) = col.camera_floor(x, y + player::HEIGHT, z) {
                        if surface * 256 > at[1] {
                            at[1] = (surface + 10) * 256;
                        }
                    }
                    for facing in (i16::MIN..i16::MAX).step_by(4096) {
                        let follow = FollowCam::new([x,y,z], facing);
                        let mut camera = match mode {
                            0 => ChestCamera::actor_presentation(follow.eye, follow.at),
                            TURN_NAVI => ChestCamera::navi_talk(follow.eye, follow.at, facing),
                            _ => ChestCamera::death(follow.eye, follow.at, facing),
                        };
                        let prev = geo_between_fine(camera.at, camera.eye_next);
                        let back = facing.wrapping_sub(0x7fff);
                        let yaw = if mode == 0 { prev.yaw } else if back.wrapping_sub(prev.yaw) > 0 {
                            back.wrapping_add(degrees(turn))
                        } else {
                            back.wrapping_sub(degrees(turn))
                        };
                        let mut index = 0;
                        let chosen = loop {
                            let (dy, dp) = if index == 0 { (0,0) } else {
                                (crate::talk_math::AROUND_YAW[index-1], crate::talk_math::AROUND_PITCH[index-1])
                            };
                            let candidate = Geo { r: radius, yaw: yaw.wrapping_add(dy), pitch: degrees(pitch).wrapping_add(dp) };
                            if index == 14 || !follow.item_eye_check(at, followcam::add_geo(at, &candidate), Some(&col)).1 {
                                break candidate;
                            }
                            index+=1;
                        };
                        cases[if index==0 { 0 } else if index==14 { 2 } else { 1 }]+=1;
                        camera.update(position, Some(&col), &follow, &[]);
                        camera.update(position, Some(&col), &follow, &[]);
                        assert_eq!(camera.yaw_step, chosen.yaw.wrapping_sub(prev.yaw)/ticks,
                            "mode {mode} near {x} {y} {z}, offset {index}");
                        assert_eq!(camera.pitch_step, chosen.pitch.wrapping_sub(prev.pitch)/ticks);
                    }
                }
            }
            eprintln!("KeepOn4 {mode} first, alternate, fallback {cases:?}");
            assert!(cases[0] > 0 && cases[1] > 0);
        }
    }

    #[test]
    fn the_turn_around_ends_in_front_of_link() {
        let follow = FollowCam::new([0, 0, 0], 0);
        // Link faces +z (yaw 0); the follow camera sits behind him.
        let mut camera = ChestCamera::navi_talk(follow.eye, follow.at, 0);
        for _ in 0..40 {
            camera.update([0, 0, 0], None, &follow, &[]);
        }
        let g = geo_between_fine(camera.at, camera.eye);
        // 130 degrees either way from behind (0x8000): 50 degrees off his face.
        let off_front = (g.yaw as i32).abs();
        assert!((off_front - 9102).abs() < 200, "yaw {}", g.yaw);
        assert!((g.r - 10035).abs() < 2 * 256, "distance {}", g.r);
        assert!((g.pitch as i32 + 1820).abs() < 100, "pitch {}", g.pitch);
    }

    #[test]
    fn the_death_camera_settles_beside_link() {
        let follow = FollowCam::new([0, 0, 0], 0);
        let mut camera = ChestCamera::death(follow.eye, follow.at, 0);
        for _ in 0..32 {
            camera.update([0, 0, 0], None, &follow, &[]);
        }
        assert_eq!(camera.timer, 0);
        assert_eq!(camera.death_light(), 64);
        for _ in 0..60 {
            camera.update([0, 0, 0], None, &follow, &[]);
        }
        let g = geo_between_fine(camera.at, camera.eye);
        // 120 degrees either way from behind: 60 off his face, 89.6 units away, at the height of his lying body.
        assert!(((g.yaw as i32).abs() - 10923).abs() < 200, "yaw {}", g.yaw);
        assert!((g.r - 22938).abs() < 3 * 256, "distance {}", g.r);
        assert!((g.pitch as i32 + 364).abs() < 100, "pitch {}", g.pitch);
        assert_eq!((camera.view().2, camera.proj), (titlecam::proj_for_fov(50 * fixed::ONE), PROJ_50));
        assert_eq!((PROJ_60 >> 8) as u16, titlecam::proj_for_fov(60 * fixed::ONE));
        assert_eq!(camera.death_light(), 184);
    }
}
