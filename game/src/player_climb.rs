//! Native child wall climbing: vines (wall type 2, `WALL_FLAG_1`) and free-climb
//! walls (type 4, `WALL_FLAG_3`). The grab (`func_8083EC18`), the hand-over-hand
//! action (`Player_Action_8084BF1C`) and the vine's step-off
//! (`Player_Action_8084C5F8`).
//!
//! Like the ledge actions this is the Player-action overlay's code
//! (`oot_player_action`) and uses the late ledge bank, whose clips from
//! `CLIMB_START` on are the climb set. Link is placed by the animation's root
//! translation alone (`ANIM_FLAG_OVERRIDE_MOVEMENT`): ordinary integration and
//! scene collision are off while a climb action runs, and the action keeps
//! itself on the wall with one horizontal line probe per tick.
//!
//! A vine is climbed straight up and down and left at the top or foot; a
//! free-climb wall also takes sideways steps and is left over the top by the
//! ledge climb-up clip. Child age only. Not covered yet: a wall that is only
//! `WALL_FLAG_2`, and the footstep sounds.
//!
//! The wall may be a Dyna owner's (`BgCheck_EntitySphVsWall3` looks at every
//! bgId): a ladder an actor carries (`Bg_Ydan_Maruta` type 1's box, a pool box
//! with the ladder's wall type). Its polygon is then in that owner's COL, at
//! that owner's origin ([`ClimbWall`]); the floors at the foot and over the top
//! stay the scene's.
use super::ledge::{
    CLIMB_END_AL, CLIMB_END_AR, CLIMB_END_BL, CLIMB_END_BR, CLIMB_START, CLIMB_START_B, CLIMB_UP_L, FCLIMB_HOLD_TO_UP,
    FCLIMB_SIDE_L, FCLIMB_START, FCLIMB_UP_L, LEDGE_UP,
};
use super::{
    Action, Input, Player, ANIM_LANDING_WAIT, BGCHECK_Y_MIN, LEDGE_BASE_ROOT, ONE, STICK_DIR_FORWARD,
    WALL_CHECK_RADIUS,
};
use crate::{collision::Col, dyna_owners::CollisionSet, fixed, skeleton::Skm};
use psx_math::Wide;

/// `ageProperties->unk_4A`: animation root at the start of each climbing step
/// (vine left, vine right, free left, free right), so a step that follows
/// another carries no jump.
const STEP_START_ROOT: [[i32; 3]; 4] =
    [[-24, 3474, 862], [-24, 4977, 937], [8, 4694, 380], [9, 6122, 359]];
/// `unk_62`: the same roots at the end of the steps, for playing them backwards.
const STEP_END_ROOT: [[i32; 3]; 4] =
    [[-24, 4977, 937], [-24, 6495, 937], [9, 6122, 359], [9, 7693, 380]];
/// `unk_7A` / `unk_86`: roots at the start of a sideways step played forwards / backwards.
const SIDE_START_ROOT: [[i32; 3]; 2] = [[8, 4694, 380], [9, 6122, 359]];
const SIDE_END_ROOT: [[i32; 3]; 2] = [[-1592, 4694, 380], [-1591, 6122, 359]];
/// `unk_44`: root at the start of the foot-of-the-vine exit from a right step.
const FOOT_EXIT_ROOT: [i32; 3] = [-24, 3565, 876];
/// `unk_40`: height of the probe that looks for the top of the wall.
const TOP_PROBE_HEIGHT: i32 = 55;
/// The probe's reach into the wall.
const TOP_PROBE_REACH: i32 = 26;
/// Snap distance to the wall (`unk_3C`) and the probe line (`-20` .. `50`).
const WALL_HOLD: i32 = 12;
/// Within this height of the floor a downward step leaves the wall.
const FOOT_HEIGHT: i32 = 15 * 256;
/// A vine is grabbed within this lateral distance of its centre line, Q8.
const GRAB_WIDTH: i32 = 8 * 256;
/// Stick -> animation speed: `|stick| * 0.05` (`* 0.0325` sideways), between 1.0 and 3.35.
const SPEED_PER_STICK: i32 = 205;
const SPEED_PER_STICK_SIDE: i32 = 133;
const SPEED_MAX: i32 = 13722;

/// The wall a climb holds or is offered: a polygon of the scene's COL, or of a
/// Dyna owner's COL whose coordinates are relative to `origin` (units).
pub(super) struct ClimbWall<'c, 'd> {
    pub col: &'c Col<'d>,
    pub poly: u16,
    pub origin: [i32; 3],
}

impl ClimbWall<'_, '_> {
    /// A Q8 world position in the wall's own coordinates.
    #[inline(always)]
    pub fn local(&self, pos: [i32; 3]) -> [i32; 3] {
        core::array::from_fn(|i| pos[i] - (self.origin[i] << 8))
    }
}

/// Root translation of one frame of a bank clip.
#[inline(always)]
fn root_of(bank: &Skm, clip: u8, frame: usize) -> [i32; 3] {
    bank.frame(clip as usize, frame).map_or([0; 3], |a| [a[0] as i32, a[1] as i32, a[2] as i32])
}

/// The climbing step clip for an index into the root tables.
#[inline(always)]
fn step_clip(index: usize) -> u8 {
    if index < 2 {
        CLIMB_UP_L + index as u8
    } else {
        FCLIMB_UP_L + (index - 2) as u8
    }
}

/// Free-climb clips occupy indices 2 and 3, ordinary vine clips 0 and 1.
const FREE: u8 = 2;
/// PLAYER_STATE2_12 is set only when Link waits at the end of a step.
const STILL: u8 = 1;

impl Player {
    #[inline(always)]
    pub(crate) fn climb_still(&self) -> bool { self.climb_flags & STILL != 0 }

    /// The wall of this tick's contact: the scene's polygon (`wall_poly`), or
    /// the Dyna owner's (`background_wall`) when its wall carries a climbing
    /// flag or a pushable side with a ledge on top.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    pub(super) fn climb_wall<'c, 'd>(
        &self,
        col: &'c Col<'d>,
        dynamic: Option<&'c CollisionSet<'c, '_, 'd>>,
    ) -> Option<ClimbWall<'c, 'd>> {
        if let Some(poly) = self.wall_poly {
            return Some(ClimbWall { col, poly, origin: [0; 3] });
        }
        let hit = self.background_wall?;
        let geometry = dynamic?.geometry_for(hit.handle, hit.actor)?;
        geometry.collision.surface(hit.poly).wall_flags().filter(|flags| flags & (14 | 64) != 0)?;
        Some(ClimbWall { col: geometry.collision, poly: hit.poly, origin: geometry.origin })
    }

    /// `func_8083EC18`: the wall poly must carry `WALL_FLAG_1` or `WALL_FLAG_3`
    /// and be taller than any ledge ([`Player::climb_ready`], set by the
    /// classifier), and Link must be moving into it. A vine is also grabbed only
    /// within 8 units of its centre line, on a 15-unit rung; a free-climb wall
    /// anywhere. On the ground the grab is automatic; in the air it needs a
    /// forward stick on a wall that rises 150 units or more.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub(super) fn try_climb_start(&mut self, col: &Col, dynamic: Option<&CollisionSet<'_, '_, '_>>, bank: &Skm) -> bool {
        // The Forest's bank has no climb clips.
        if !self.climb_ready || self.speed_xz <= 0 || bank.num_anims < 19 {
            return false;
        }
        if !self.on_ground
            && (self.ledge_height < 150 * 256 || self.stick_dirs[self.stick_idx] != STICK_DIR_FORWARD)
        {
            return false;
        }
        let Some(wall) = self.climb_wall(col, dynamic) else {
            return false;
        };
        let (col, poly) = (wall.col, wall.poly);
        let origin = wall.origin.map(|v| v << 8);
        let flags = col.surface(poly).wall_flags().unwrap_or(0);
        let free = flags & 8 != 0;
        // Wall type 3 (WALL_FLAG_2 only): the top of a ladder, left backwards (`climb_startB`, `av2 = -4`).
        let top = !free && flags & 6 == 4;
        if !free && !top && flags & 2 == 0 {
            return false;
        }
        let n = col.normal(poly);
        let clip;
        if free {
            // Stand one unit inside the wall-check radius, wherever along the wall.
            let distance = (WALL_CHECK_RADIUS - 1) * 256 - self.ledge_wall_distance;
            self.pos[0] += Self::along_normal(distance, n[0]);
            self.pos[2] += Self::along_normal(distance, n[2]);
            clip = if self.on_ground { FCLIMB_START } else { FCLIMB_HOLD_TO_UP };
        } else {
            let p = col.polys()[poly as usize];
            let vertices = col.vertices();
            let tri = [
                vertices[(p.v0 & 0x1fff) as usize],
                vertices[(p.v1 & 0x1fff) as usize],
                vertices[(p.v2 & 0x1fff) as usize],
            ];
            let (mut min_x, mut max_x, mut min_z, mut max_z, mut min_y) =
                (i32::MAX, i32::MIN, i32::MAX, i32::MIN, i32::MAX);
            for v in tri {
                min_x = min_x.min(v.x as i32);
                max_x = max_x.max(v.x as i32);
                min_z = min_z.min(v.z as i32);
                max_z = max_z.max(v.z as i32);
                min_y = min_y.min(v.y as i32);
            }
            // Centre of the poly's footprint, Q8.
            let cx = (min_x + max_x) * 128;
            let cz = (min_z + max_z) * 128;
            // Distance from the centre line along the wall (the cross product with the normal).
            let local = wall.local(self.pos);
            let side = crate::wdiv::div_wrap(
                Wide::mul(local[0] - cx, n[2]).mul_sub(local[2] - cz, n[0]),
                32767,
            );
            if side.abs() >= GRAB_WIDTH {
                return false;
            }
            // Rungs every 15 units from the vine's lowest point (not at the top of a ladder).
            if !top {
                let height = (local[1] - min_y * 256).max(0);
                let rung = 15 * 256;
                self.pos[1] += (height + rung / 2) / rung * rung - height;
            }
            let distance = self.ledge_wall_distance - if top { 0 } else { 256 };
            self.pos[0] = origin[0] + cx + Self::along_normal(distance, n[0]);
            self.pos[2] = origin[2] + cz + Self::along_normal(distance, n[2]);
            clip = if top { CLIMB_START_B } else { CLIMB_START };
        }
        self.prev_pos = self.pos;
        self.setup_action(Action::Climb);
        self.ledge_bank_pose = true;
        self.climb_flags = if free { FREE } else { 0 };
        self.shape_yaw = if top { self.wall_yaw } else { self.wall_yaw.wrapping_add(i16::MIN) };
        self.yaw = self.shape_yaw;
        self.speed_xz = 0;
        self.vel_y = 0;
        self.on_ground = false;
        self.ledge_type = 0;
        self.ledge_delay = 0;
        self.climb_ready = false;
        self.av2 = if top { -4 } else { -2 };
        // Animation movement resumes from the grab clip's own first pose.
        self.ledge_base_root = root_of(bank, clip, 0);
        self.anim.play_once(bank, clip);
        true
    }

    /// Shared wall probe at height 26 (func_8083F360). Vines use -20..50
    /// and a 12 unit hold. A pushable block uses 0..30 and 19 units. A line
    /// along his facing finds the wall, he turns toward it (800 per tick) and
    /// stands at the requested distance. Returns whether the wall still carries
    /// a climbing flag. The line is `Player_PosVsWallLineTest`'s, which tests
    /// the scene and every Dyna owner and keeps the closest hit.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub(super) fn hold_wall(&mut self, col: &Col, dynamic: Option<&CollisionSet<'_, '_, '_>>) -> bool {
        let cur = self.pos_units();
        let (sin, cos) = (fixed::sin(self.shape_yaw), fixed::cos(self.shape_yaw));
        let climbing = self.action == Action::Climb;
        let from = if climbing { -20 } else { 0 };
        let to = 30 - from;
        let y = cur[1] + 26;
        let a = [cur[0] + ((sin * from) >> 12), y, cur[2] + ((cos * from) >> 12)];
        let b = [cur[0] + ((sin * to) >> 12), y, cur[2] + ((cos * to) >> 12)];
        let scene = col.hold_wall_line_test(a, b).map(|hit| (hit.pos, hit.poly, col, None));
        let owner = dynamic.and_then(|set| {
            let hit = set.wall_line(a, b)?;
            Some((hit.position, hit.poly, set.geometry_for(hit.handle, hit.actor)?.collision, Some(hit)))
        });
        // The segment is 70 units long, so the squared distances fit 32 bits.
        let near = |p: [i32; 3]| (p[0] - a[0]).pow(2) + (p[1] - a[1]).pow(2) + (p[2] - a[2]).pow(2);
        let hit = match (scene, owner) {
            (Some(s), Some(o)) => Some(if near(o.0) < near(s.0) { o } else { s }),
            (s, o) => s.or(o),
        };
        let Some((pos, poly, col, owner)) = hit else {
            self.wall_interact = false;
            return false;
        };
        self.wall_interact = true;
        self.wall_poly = owner.is_none().then_some(poly);
        self.background_wall = owner;
        // Move only along the facing to hold the requested distance. The hit
        // is a whole-unit point, and snapping to it outright would let the
        // rounding walk Link sideways along a narrow vine.
        let reach = (((pos[0] << 8) - self.pos[0]) * sin + ((pos[2] << 8) - self.pos[2]) * cos) >> 12;
        let hold = if climbing { WALL_HOLD } else { WALL_CHECK_RADIUS + 5 };
        let step = reach - (hold << 8);
        self.pos[0] += (step >> 4) * sin >> 8;
        self.pos[2] += (step >> 4) * cos >> 8;
        let n = col.normal(poly);
        fixed::scaled_step_to_s(&mut self.shape_yaw, fixed::atan2s(-n[2], -n[0]), 800);
        self.yaw = self.shape_yaw;
        // WALL_FLAG_1 | WALL_FLAG_2 | WALL_FLAG_3.
        col.surface(poly).wall_flags().map_or(false, |flags| flags & 14 != 0)
    }

    /// `AnimTask_ActorMovement` for a climb clip: the root's change since the
    /// last sample, turned by the facing and scaled by the actor scale (0.01);
    /// vertical movement is not child-adjusted (`DISABLE_CHILD_ROOT_ADJUSTMENT`).
    #[inline(always)]
    fn apply_climb_root(&mut self, sample: Option<[i32; 3]>) {
        let Some(root) = sample else {
            return;
        };
        let base = self.ledge_base_root;
        let (dx, dy, dz) = (root[0] - base[0], root[1] - base[1], root[2] - base[2]);
        let (sin, cos) = (fixed::sin(self.shape_yaw), fixed::cos(self.shape_yaw));
        // (v * 256) / (4096 * 100) == v / 1600 for the horizontal pair.
        self.pos[0] += (dx * cos + dz * sin) / 1600;
        self.pos[2] += (dz * cos - dx * sin) / 1600;
        self.pos[1] += dy * 64 / 25;
        self.ledge_base_root = root;
    }

    /// Let go of the wall and drop (`func_8083FB7C`: the falling action in the
    /// landing pose, backing off the wall).
    #[inline(always)]
    fn climb_release(&mut self, skm: &Skm) {
        self.setup_action(Action::Fall);
        self.anim.play_loop(skm, ANIM_LANDING_WAIT);
        self.av2 = 1;
        self.vel_y = 0;
        self.speed_xz = -4 * ONE / 10;
    }

    /// The vine's step-off clip (`func_8083F070`): 4/3 speed, motion carried over.
    #[inline(always)]
    fn climb_exit(&mut self, bank: &Skm, clip: u8) {
        self.setup_action(Action::ClimbEnd);
        self.ledge_bank_pose = true;
        self.anim.play_once_speed(bank, clip, 4 * ONE / 3);
    }

    /// `Player_Action_8084BF1C` (`Action::Climb`) and `Player_Action_8084C5F8`
    /// (`Action::ClimbEnd`). `av2` is the original's `actionVar2`: negative
    /// while the grab clip plays, then 0 / 1 for the foot the next step leads with.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub(super) fn action_climb(
        &mut self,
        input: &Input,
        stick_moves: bool,
        col: Option<&Col>,
        dynamic: Option<&CollisionSet<'_, '_, '_>>,
        skm: &Skm,
        bank: Option<&Skm>,
    ) {
        self.climb_flags &= !STILL;
        let (Some(col), Some(bank)) = (col, bank) else {
            // The late bank or the collision left (scene change, pause): stand.
            self.ledge_idle(skm);
            return;
        };
        if self.action == Action::ClimbEnd {
            // Player_TryActionInterrupt(4.0): the last 4 frames yield to the stick.
            if self.anim.frame >= self.anim.end_frame - 4 * ONE && stick_moves {
                self.on_ground = true;
                self.ledge_idle(skm);
                return;
            }
            if self.anim.update() {
                self.on_ground = true;
                self.ledge_idle(skm);
                return;
            }
            let sample = self.animation_root(bank);
            self.apply_climb_root(sample);
            return;
        }

        self.fall_start_height = self.pos[1] >> 8;
        // A free-climb wall takes the stick's dominant axis; a vine only up and down.
        let (mut up, mut side) = (input.stick_y, 0);
        let mut per_stick = SPEED_PER_STICK;
        if self.climb_flags & FREE != 0 && up.abs() < input.stick_x.abs() {
            (up, side) = (0, input.stick_x);
            per_stick = SPEED_PER_STICK_SIDE;
        }
        let speed = up.abs().max(side.abs()) * per_stick;
        let speed = speed.clamp(ONE, SPEED_MAX);
        self.anim.play_speed = if self.anim.play_speed >= 0 { speed } else { -speed };
        if self.av2 >= 0 {
            // Actor_UpdateBgCheckInfo's floor, then the wall snap.
            let cur = self.pos_units();
            self.floor_y = col
                .entity_floor(cur[0], (self.prev_pos[1] >> 8) + 50, cur[2])
                .map_or(BGCHECK_Y_MIN, |floor| floor.0);
            // A floor reaching up to the feet puts Link on it, as in the ordinary pass.
            self.pos[1] = self.pos[1].max(self.floor_y * 256);
            let held = self.hold_wall(col, dynamic);
            // func_8083FBC0: A, or no climbable wall in front, lets go.
            if input.a_press || !held {
                self.climb_release(skm);
                return;
            }
        }
        let done = self.anim.update();
        if done {
            let index = usize::from(self.climb_flags & FREE) + (self.av2 & 1) as usize;
            if self.av2 < 0 {
                self.av2 = (-self.av2) & 1;
            } else if up > 0 {
                self.climb_step_up(col, dynamic, bank, index);
            } else if up < 0 {
                self.climb_step_down(bank, skm, index);
            } else if side != 0 {
                self.climb_step_side(bank, side > 0);
            } else {
                self.climb_flags |= STILL;
            }
        }
        // The movement task samples the frame loaded this tick, after the action has had its chance to restart the clip from a new
        // base (LinkAnimation_Change loads the new clip's frame and Player_AnimPlayOnce / prevTransl set its base before
        // AnimTask_ActorMovement runs). Sampled before the change, a reversed step's first tick took the old clip's last frame against the
        // new base: Link dipped about 30 units for one frame at every step down the ladder.
        // Over the top, climb_over_top has put Link on the edge for the ledge climb-up clip, whose root is the ledge action's to apply:
        // a climb root step against it pulled him 60 units down and off the edge, and he fell back to the foot of the wall.
        if self.action != Action::LedgeClimb {
            let sample = self.animation_root(bank);
            self.apply_climb_root(sample);
        }
    }

    /// Up: another step, or over the top once the floor above is in reach.
    #[inline(always)]
    fn climb_step_up(&mut self, col: &Col, dynamic: Option<&CollisionSet<'_, '_, '_>>, bank: &Skm, index: usize) {
        let cur = self.pos_units();
        let ahead = [
            cur[0] + ((fixed::sin(self.shape_yaw) * TOP_PROBE_REACH) >> 12),
            cur[1] + TOP_PROBE_HEIGHT,
            cur[2] + ((fixed::cos(self.shape_yaw) * TOP_PROBE_REACH) >> 12),
        ];
        let top = col.entity_floor(ahead[0], ahead[1], ahead[2]).filter(|&(y, _)| self.pos[1] < y * 256);
        match top {
            Some((y, _)) if self.climb_flags & FREE != 0 => self.climb_over_top(col, dynamic, bank, y),
            Some(_) => self.climb_exit(bank, if index & 1 == 0 { CLIMB_END_BR } else { CLIMB_END_BL }),
            None => {
                self.ledge_base_root = STEP_START_ROOT[index];
                self.anim.play_once(bank, step_clip(index));
                self.av2 ^= 1;
            }
        }
    }

    /// Down: a step played backwards, or off the wall at the foot.
    #[inline(always)]
    fn climb_step_down(&mut self, bank: &Skm, skm: &Skm, index: usize) {
        if self.pos[1] - self.floor_y * 256 < FOOT_HEIGHT {
            if self.climb_flags & FREE != 0 {
                self.climb_release(skm);
            } else {
                if index & 1 != 0 {
                    self.ledge_base_root = FOOT_EXIT_ROOT;
                }
                self.climb_exit(bank, if index & 1 == 0 { CLIMB_END_AL } else { CLIMB_END_AR });
            }
        } else {
            let step = index ^ 1;
            self.ledge_base_root = STEP_END_ROOT[step];
            self.anim.play_once_speed(bank, step_clip(step), -ONE);
            self.anim.frame = self.anim.length - ONE;
            self.anim.end_frame = 0;
            self.av2 ^= 1;
        }
    }

    /// Sideways on a free-climb wall: the foot's side clip, backwards to go left.
    #[inline(always)]
    fn climb_step_side(&mut self, bank: &Skm, right: bool) {
        let foot = (self.av2 & 1) as usize;
        let clip = FCLIMB_SIDE_L + foot as u8;
        if right {
            self.ledge_base_root = SIDE_START_ROOT[foot];
            self.anim.play_once(bank, clip);
        } else {
            self.ledge_base_root = SIDE_END_ROOT[foot];
            self.anim.play_once_speed(bank, clip, -ONE);
            self.anim.frame = self.anim.length - ONE;
            self.anim.end_frame = 0;
        }
    }

    /// Over the top of a free-climb wall: Link is put on the edge, a little
    /// into the wall, facing it, and the ledge climb-up clip takes him up
    /// (`func_8083A5C4` + `func_8083A9B8`).
    #[inline(always)]
    fn climb_over_top(&mut self, col: &Col, dynamic: Option<&CollisionSet<'_, '_, '_>>, bank: &Skm, top: i32) {
        let Some(wall) = self.climb_wall(col, dynamic) else {
            return;
        };
        let n = wall.col.normal(wall.poly);
        self.pos[1] = top * 256;
        self.pos[0] -= Self::along_normal((WALL_HOLD + 1) * 256, n[0]);
        self.pos[2] -= Self::along_normal((WALL_HOLD + 1) * 256, n[2]);
        self.setup_action(Action::LedgeClimb);
        self.ledge_bank_pose = true;
        self.ledge_base_root = LEDGE_BASE_ROOT;
        self.shape_yaw = fixed::atan2s(n[2], n[0]).wrapping_add(i16::MIN);
        self.yaw = self.shape_yaw;
        self.anim.play_once_speed(bank, LEDGE_UP, 13 * ONE / 10);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_finished_step_without_direction_hides_link_from_skullwalltulas() {
        let data = std::path::PathBuf::from(std::env::var_os("OOT_MIDO_DATA").unwrap());
        let scene = std::fs::read(data.join("scenes/ydan_scene.col")).unwrap();
        let body = std::fs::read(data.join("link.skm")).unwrap();
        let tree = std::fs::read(data.join("actors/clips_tree.skm")).unwrap();
        let col = Col::new(&scene).unwrap();
        let skm = Skm::new(&body).unwrap();
        let bank = Skm::new(&tree).unwrap();
        // Narrow vine in the Deku Tree lobby. Wait on a rung then move up.
        let mut link = Player::new([-232, 60, 202], -8192);
        link.setup_action(Action::Climb);
        link.anim.play_once(&bank, CLIMB_START);
        link.anim.frame = link.anim.end_frame;
        link.ledge_base_root = link.animation_root(&bank).unwrap();
        let tick = |link: &mut Player, stick_y| {
            link.action_climb(&Input { stick_y, ..Default::default() }, stick_y != 0, Some(&col), None, &skm, Some(&bank));
            assert_eq!(link.action, Action::Climb);
        };
        tick(&mut link, 0);
        assert!(link.climb_still());
        tick(&mut link, 70);
        assert!(!link.climb_still());
        tick(&mut link, 0);
        assert!(!link.climb_still(), "releasing the stick mid-step is too early");
        for _ in 0..40 { tick(&mut link, 0); }
        assert!(link.climb_still());
    }
}
