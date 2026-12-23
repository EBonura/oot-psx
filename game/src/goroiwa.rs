//! En_Goroiwa (`z_en_goroiwa.c`): the rolling boulder as one integer state machine. `actors/world.rs` owns the one live
//! boulder and its draw.
//!
//! The boulder follows a scene path (`OPTH`, `tools/oot-extract` `path.rs`). Kokiri Forest's has `params 0xC02`: path 2, loop
//! mode 0 (one way, then back to the start), bit 10 set (the boulder falls and rolls with gravity, `EnGoroiwa_MoveAndFall`) and
//! `rot.z & 1` set (a hit makes it hop, wait six ticks and ignore Link for fifty). The path-following variant without gravity
//! (`EnGoroiwa_Move`, bit 10 clear) and the climbing and falling legs (`MoveUp`/`MoveDown`, which need bit 10 clear) are not
//! modelled: nothing in the forest uses them.
//!
//! Lengths are Q8 world units; the orientation is a Q14 matrix advanced by the roll each tick.

// Items the host tests (tools/player-check) use and the default build does not: see the note in actors.rs.
#![allow(dead_code)]

use crate::{fixed, skeleton::{rot_x16, rot_y16}};
use psx_gte::math::Mat3I16;

/// `sSpeeds[isInKokiri]`.
const SPEED: i32 = 2355; // 9.2
/// `Math_StepToF(&speed, ..., 0.3)`.
const ACCEL: i32 = 77;
/// `gravity -0.86`, `minVelocityY -15`.
const GRAVITY: i32 = 220;
const MIN_VEL_Y: i32 = -15 * 256;
/// The hit sphere: radius 58 around the boulder's centre, 59.5 above its feet (params bit 10).
const RADIUS: i32 = 58;
/// spot04_room_2 has the only En_Goroiwa along this route.
pub const KOKIRI_PARAMS: u16 = 0x0C02;
use crate::shield_collision::Body;

pub const ROLL: u8 = 0;
pub const FALL: u8 = 1;
pub const WAIT: u8 = 2;

#[inline(always)]
pub fn path_index(params: u16) -> usize { usize::from(params & 0xFF) }
#[inline(always)]
pub fn loop_mode(params: u16) -> u8 { (params >> 8) as u8 & 3 }
/// Bit 10: the boulder is lifted by `yOffset 595` and rolls with gravity.
#[inline(always)]
pub fn falls(params: u16) -> bool { params & 0x400 != 0 }

/// A scene path: the `OPTH` blob (`"OPTH"`, version u16, count u16, then `count` x, y, z i16 triples).
#[derive(Clone, Copy)]
pub struct Path<'a>(&'a [u8]);
impl<'a> Path<'a> {
    #[inline(always)]
    pub fn new(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() < 8 || &bytes[..4] != b"OPTH" { return None; }
        let path = Path(bytes);
        (path.count() >= 2 && bytes.len() >= 8 + path.count() as usize * 6).then_some(path)
    }
    #[inline(always)]
    pub fn count(&self) -> i32 { i32::from(u16::from_le_bytes([self.0[6], self.0[7]])) }
    /// Waypoint `index` (units). An index off either end wraps, where the original reads past the array.
    #[inline(always)]
    pub fn point(&self, index: i32) -> [i32; 3] {
        let at = 8 + index.rem_euclid(self.count()) as usize * 6;
        let at = at.min(self.0.len() - 6);
        let word = |i: usize| i32::from(i16::from_le_bytes([self.0[at + i * 2], self.0[at + i * 2 + 1]]));
        [word(0), word(1), word(2)]
    }
}

#[derive(Clone, Copy)]
pub struct Boulder {
    pub live: bool,
    pub pos: [i32; 3],
    pub vel_y: i32,
    pub speed: i32,
    pub heading: i16,
    pub current: i32,
    pub next: i32,
    pub direction: i32,
    pub action: u8,
    pub wait: i16,
    /// `collisionDisabledTimer`.
    pub quiet: i16,
    pub ground: bool,
    pub in_the_way: bool,
    /// `collider.base.atFlags & AT_HIT`, set at the end of a tick and read at the next.
    pub hit: bool,
    pub roll_speed: i32,
    /// How far it has rolled, a binang: the ball turns about its own side axis by this much (`EnGoroiwa_UpdateRotation` accumulates
    /// the same turn into a full orientation; here a turn of the path swings the ball to the new heading with its roll kept).
    pub roll: i16,
}

/// What a tick tells the caller: the boulder struck Link (the position it struck from, units).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Out {
    pub struck: Option<[i32; 3]>,
    /// On the next PROP tick EnGoroiwa_Roll reads AT_HIT and knocks Link
    /// down along yawTowardsPlayer. It adds no damage to the first strike.
    pub shove: Option<i16>,
}

/// `Math_StepToF` (as `Math_StepToS` on the turn).
use crate::fixed::step_to;

impl Boulder {
    pub const NONE: Boulder = Boulder {
        live: false, pos: [0; 3], vel_y: 0, speed: 0, heading: 0, current: 0, next: 1, direction: 1, action: ROLL, wait: 0, quiet: 0,
        ground: false, in_the_way: false, hit: false, roll_speed: 4096, roll: 0,
    };

    /// `EnGoroiwa_Init`: at waypoint 0 facing waypoint 1, rolling.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn spawn(path: &Path<'_>) -> Self {
        let start = path.point(0);
        let mut boulder = Boulder { live: true, pos: start.map(|v| v * 256), ..Boulder::NONE };
        boulder.face_next(path);
        boulder
    }

    #[inline(always)]
    fn face_next(&mut self, path: &Path<'_>) {
        let to = path.point(self.next);
        self.heading = fixed::yaw_of(to[0] - self.pos[0] / 256, to[2] - self.pos[2] / 256);
    }

    /// `EnGoroiw_CheckEndOfPath` for one-way loops (modes 0 and 1): past either end the boulder starts over from the other.
    #[inline(always)]
    fn check_end(&mut self, path: &Path<'_>) {
        let end = path.count() - 1;
        if self.next < 0 {
            self.current = end;
            self.next = end - 1;
            self.direction = -1;
        } else if self.next > end {
            self.current = 0;
            self.next = 1;
            self.direction = 1;
        }
    }

    /// `EnGoroiwa_NextWaypoint`: a one-way boulder reaching either end of the path is set down on it exactly.
    #[inline(always)]
    fn next_waypoint(&mut self, path: &Path<'_>) {
        self.current = self.next;
        self.next += self.direction;
        self.check_end(path);
        if self.current == 0 || self.current == path.count() - 1 {
            self.pos = path.point(self.current).map(|v| v * 256);
        }
        self.face_next(path);
    }

    #[inline(always)]
    fn reverse(&mut self, path: &Path<'_>) {
        self.direction = -self.direction;
        self.current = self.next;
        self.next += self.direction;
        self.face_next(path);
    }

    /// `EnGoroiwa_MoveAndFall`: speed up, run toward the next waypoint along the heading, fall. True when it reached the waypoint.
    #[inline(always)]
    fn move_and_fall(&mut self, path: &Path<'_>) -> bool {
        step_to(&mut self.speed, SPEED, ACCEL);
        let vel_x = fixed::mul(self.speed, fixed::sin(self.heading));
        let vel_z = fixed::mul(self.speed, fixed::cos(self.heading));
        self.vel_y = (self.vel_y - GRAVITY).max(MIN_VEL_Y);
        let target = path.point(self.next).map(|v| v * 256);
        let x = step_to(&mut self.pos[0], target[0], vel_x.abs());
        let z = step_to(&mut self.pos[2], target[2], vel_z.abs());
        self.pos[1] += self.vel_y;
        x && z
    }

    /// `Actor_UpdateBgCheckInfo` with the floor, ground and `UPDBGCHECKINFO_FLAG_3` flags: the boulder stands on the floor and,
    /// once down, is pressed into it at 4 units a tick (so `bgCheckFlags & GROUND` holds while it rolls).
    #[inline(always)]
    fn settle(&mut self, floor: i32) {
        if floor * 256 >= self.pos[1] {
            self.pos[1] = floor * 256;
            if self.vel_y <= 0 {
                if self.ground { self.vel_y = -4 * 256; } else { self.ground = true; }
            }
        } else {
            self.ground = false;
        }
    }

    /// `EnGoroiwa_SetupMoveAndFallToGround`: the hop after a hit.
    #[inline(always)]
    fn hop(&mut self) {
        self.action = FALL;
        self.speed = self.speed * 15 / 100;
        self.vel_y = 5 * 256;
        self.roll_speed = 4096;
    }

    #[inline(always)]
    fn wait_for(&mut self, hit_mode: bool) {
        self.action = WAIT;
        self.speed = 0;
        self.wait = if hit_mode { 6 } else { 20 };
        self.roll_speed = 0;
    }

    /// `EnGoroiwa_UpdateRotation`: roll by the distance moved (`distance / 59.5` radians, 175.3 binangs a unit).
    #[inline(always)]
    fn roll(&mut self, moved: [i32; 3]) {
        let dist = fixed::isqrt(moved[0] * moved[0] + moved[1] * moved[1] + moved[2] * moved[2]);
        let angle = (dist * 175 / 256) * self.roll_speed / 4096;
        self.roll = self.roll.wrapping_add(angle as i16);
    }

    /// The orientation for the draw, a Q12 matrix: the heading, then the roll about the ball's own side axis.
    pub fn orientation(&self) -> Mat3I16 {
        rot_y16(self.heading).mul(&rot_x16(self.roll))
    }

    /// Math3D_SphVsCylOverlapCenterDist tests XZ and vertical overlap
    /// independently. Even a tangent at the cylinder rim registers.
    #[inline(always)]
    pub fn touches(&self, body: &Body) -> bool {
        let [x, y, z] = body.bottom;
        let dx = x - self.pos[0] / 256;
        let dz = z - self.pos[2] / 256;
        let reach = RADIUS + i32::from(body.radius);
        let cy = (self.pos[1] + 59 * 256 + 128) / 256;
        dx * dx + dz * dz <= reach * reach
            && y <= cy + RADIUS && y + i32::from(body.height) >= cy - RADIUS
    }

    /// One `EnGoroiwa_Update`. `link` is Link's position (units), `floor` the floor height under the boulder (units), `hit_mode`
    /// the placement's `rot.z & 1`. A tick with Link talking is skipped by the caller (`PLAYER_STATE1_TALKING` and the others).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn step(&mut self, path: &Path<'_>, params: u16, hit_mode: bool, link: [i32; 3], floor: i32, body: Option<&Body>) -> Out {
        let mut out = Out::default();
        let before = self.pos;
        if self.quiet > 0 { self.quiet -= 1; }
        let fall = falls(params);
        match self.action {
            ROLL => {
                if self.hit {
                    self.hit = false;
                    self.in_the_way = false;
                    let toward = fixed::yaw_of(link[0] - self.pos[0] / 256, link[2] - self.pos[2] / 256);
                    out.shove = Some(toward);
                    let diff = toward.wrapping_sub(self.heading);
                    if diff > -0x4000 && diff < 0x4000 {
                        self.in_the_way = true;
                        if fall || !hit_mode {
                            self.reverse(path);
                        }
                    }
                    if fall { self.hop(); } else { self.wait_for(hit_mode); }
                    if hit_mode { self.quiet = 50; }
                } else if self.move_and_fall(path) {
                    self.next_waypoint(path);
                    self.action = ROLL;
                    self.roll_speed = 4096;
                }
            }
            FALL => {
                self.move_and_fall(path);
                if self.ground && self.vel_y < 0 {
                    if self.in_the_way && hit_mode {
                        self.reverse(path);
                    }
                    self.wait_for(hit_mode);
                }
            }
            _ => {
                if self.wait > 0 {
                    self.wait -= 1;
                } else {
                    self.hit = false;
                    self.action = ROLL;
                    self.roll_speed = 4096;
                }
            }
        }
        self.settle(floor);
        self.roll(core::array::from_fn(|i| self.pos[i] - before[i]));

        // The only path in Kokiri Forest and all its possible Link positions
        // fit in signed 16-bit range with room to square both deltas. The
        // 70-unit contact envelope is inside the 300-unit registration range.
        if self.action == ROLL && self.quiet <= 0 && body.is_some_and(|b| self.touches(b)) {
            self.hit = true;
            out.struck = Some([self.pos[0] / 256, self.pos[1] / 256, self.pos[2] / 256]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kokiri Forest's path 2, as `oot-extract --path` writes it.
    const OPTH: [u8; 38] = [
        0x4f, 0x50, 0x54, 0x48, 0x01, 0x00, 0x05, 0x00, 0x09, 0xff, 0x78, 0x00, 0x4d, 0x07, 0x09, 0xff, 0x78, 0x00, 0x02, 0x06,
        0xc1, 0xfd, 0x78, 0x00, 0x02, 0x06, 0xc1, 0xfd, 0x78, 0x00, 0x4d, 0x07, 0x09, 0xff, 0x78, 0x00, 0x4d, 0x07,
    ];
    fn body(bottom: [i32;3]) -> Body {
        Body { bottom, height:60, radius:12, oc:true, immovable:false }
    }
    const PARAMS: u16 = KOKIRI_PARAMS;

    #[test]
    fn forest_uses_the_gravity_and_hit_mode_path() {
        let rows = &include_bytes!("../../data/scenes/spot04_room_2.oact")[8..];
        let mut rocks = rows.chunks_exact(16).filter(|r| r[..2] == 0x130_u16.to_le_bytes());
        let rock = rocks.next().unwrap();
        assert_eq!(rock[14..], PARAMS.to_le_bytes());
        assert_eq!(rock[12] & 1, 1);
        assert!(rocks.next().is_none());
    }
    const FAR: [i32; 3] = [5000, 0, 5000];

    fn path() -> Path<'static> { Path::new(&OPTH).unwrap() }

    #[test]
    fn params_and_path_decode() {
        assert_eq!((path_index(PARAMS), loop_mode(PARAMS), falls(PARAMS)), (2, 0, true));
        let p = path();
        assert_eq!(p.count(), 5);
        assert_eq!(p.point(0), [-247, 120, 1869]);
        assert_eq!(p.point(1), [-247, 120, 1538]);
        assert_eq!(p.point(2), [-575, 120, 1538]);
        assert_eq!(p.point(4), p.point(0));
        assert_eq!(p.point(5), p.point(0));
        assert_eq!(p.point(-1), p.point(4));
        assert!(Path::new(&OPTH[..10]).is_none());
    }

    #[test]
    fn it_faces_the_second_waypoint_and_runs_the_loop() {
        let p = path();
        let mut b = Boulder::spawn(&p);
        // The placement's rot.y is -32768: heading toward -z.
        assert_eq!(b.heading, i16::MIN);
        let mut seen = [false; 5];
        let mut leg_ticks = 0;
        for tick in 0..700 {
            b.step(&p, PARAMS, true, FAR, 120, Some(&body(FAR)));
            assert_eq!(b.pos[1], 120 * 256, "stays on the floor");
            seen[b.current as usize] = true;
            if b.current == 1 && leg_ticks == 0 { leg_ticks = tick; }
        }
        // The last waypoint is the first again: reaching it sends the boulder back to waypoint 0 at once.
        assert_eq!(seen, [true, true, true, true, false], "waypoints reached");
        // 331 units at up to 9.2 a tick after a 0.3 a tick run-up (31 ticks to full speed, 149 units): about fifty ticks.
        assert!((48..=52).contains(&leg_ticks), "first leg took {leg_ticks}");
        // Four legs of about 330 units make 1318: well over a loop in 700 ticks.
        assert!(b.pos[0] / 256 >= -575 && b.pos[0] / 256 <= -247);
    }

    #[test]
    fn it_turns_at_corners_along_the_axes() {
        let p = path();
        let mut b = Boulder::spawn(&p);
        let mut headings = Vec::new();
        for _ in 0..300 {
            b.step(&p, PARAMS, true, FAR, 120, Some(&body(FAR)));
            if headings.last() != Some(&b.heading) { headings.push(b.heading); }
        }
        // -z, then -x (0xC000), then +z, then -z of the next loop's first leg.
        assert_eq!(&headings[..3], &[i16::MIN, 0xC000u16 as i16, 0]);
    }

    #[test]
    fn a_hit_in_front_reverses_hops_waits_and_goes_quiet() {
        let p = path();
        let mut b = Boulder::spawn(&p);
        for _ in 0..10 { b.step(&p, PARAMS, true, FAR, 120, Some(&body(FAR))); }
        let heading = b.heading;
        // Link stands in the way, on the heading.
        let here = [b.pos[0] / 256, 120, b.pos[2] / 256 - 60];
        // No AC body while invincible. Overlap must not send the rock hopping.
        let mut immune = b;
        assert_eq!(immune.step(&p, PARAMS, true, here, 120, None).struck, None);
        assert!(!immune.hit);
        let out = b.step(&p, PARAMS, true, here, 120, Some(&body(here)));
        assert!(out.struck.is_some() && b.hit, "strikes once within the sphere");
        assert_eq!(out.shove, None);
        let force = fixed::yaw_of(here[0] - b.pos[0] / 256, here[2] - b.pos[2] / 256);
        let out = b.step(&p, PARAMS, true, here, 120, Some(&body(here)));
        assert_eq!(out.struck, None);
        assert_eq!(out.shove, Some(force));
        assert_eq!((b.action, b.quiet), (FALL, 50));
        assert_eq!(b.direction, -1, "turned back along the path");
        assert_ne!(b.heading, heading);
        // It hops, lands (pressed down), waits six ticks, rolls again.
        let mut waited = 0;
        for _ in 0..40 {
            assert_eq!(b.step(&p, PARAMS, true, FAR, 120, Some(&body(FAR))).shove, None);
            if b.action == WAIT { waited += 1; }
            if b.action == ROLL { break; }
        }
        assert_eq!(b.action, ROLL);
        assert!((6..=7).contains(&waited), "waited {waited} ticks");
    }

    #[test]
    fn ignores_link_while_quiet() {
        let p = path();
        let mut b = Boulder::spawn(&p);
        for _ in 0..10 { b.step(&p, PARAMS, true, FAR, 120, Some(&body(FAR))); }
        let here = [b.pos[0] / 256, 120, b.pos[2] / 256 - 60];
        b.step(&p, PARAMS, true, here, 120, Some(&body(here)));
        b.step(&p, PARAMS, true, here, 120, Some(&body(here)));
        // Standing on the boulder's path for the next 49 ticks: no second strike.
        let mut again = 0;
        for _ in 0..49 {
            let at = [b.pos[0] / 256, 120, b.pos[2] / 256];
            if b.step(&p, PARAMS, true, at, 120, Some(&body(at))).struck.is_some() { again += 1; }
        }
        assert_eq!(again, 0);
    }

    #[test]
    fn the_sphere_meets_link_where_the_numbers_say() {
        let mut b = Boulder::spawn(&path());
        b.pos = [0, 120 * 256, 0];
        // Link's centre line 70 away: radius 58 + 12.
        assert!(b.touches(&body([69, 120, 0])));
        assert!(!b.touches(&body([71, 120, 0])));
        assert!(b.touches(&body([70, 237, 0])));
        assert!(!b.touches(&body([70, 237, 1])));
        assert!(b.touches(&body([70, 61, 0])));
        assert!(!b.touches(&Body{height:59,..body([70,61,0])}));
        // Above the sphere: its top is 59 + 58 above the floor.
        assert!(!b.touches(&body([0, 120 + 118, 0])));
        assert!(b.touches(&body([0, 120 + 100, 0])));
        b.pos[1] += 128;
        assert!(b.touches(&body([0, 238, 0])));
        // Link's feet in the floor still touch from the side.
        assert!(b.touches(&body([60, 120 - 30, 0])));
    }

    #[test]
    fn rolling_turns_the_ball_by_the_distance_moved() {
        let p = path();
        let mut b = Boulder::spawn(&p);
        let before = b.pos;
        // Run the first leg (331 units): a turn of distance / 59.5 radians.
        while b.current == 0 {
            b.step(&p, PARAMS, true, FAR, 120, Some(&body(FAR)));
        }
        let moved = (before[2] - b.pos[2]) / 256;
        assert!((330..=332).contains(&moved), "ran {moved}");
        let turned = (moved * 65536) as f64 / (2.0 * core::f64::consts::PI * 59.5);
        assert!((f64::from(b.roll as u16) - turned).abs() < turned / 50.0, "rolled {} for {turned}", b.roll as u16);
        // A rotation: every row keeps its length (Q12).
        let m = b.orientation();
        for row in m.m {
            let len: i32 = row.iter().map(|v| i32::from(*v) * i32::from(*v)).sum();
            assert!((len - (4096 * 4096)).abs() < 4096 * 4096 / 100, "row {row:?}");
        }
    }
}
