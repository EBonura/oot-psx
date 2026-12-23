//! Native child ledge climb (Kokiri Forest): Player_ProcessSceneCollision's
//! `ledgeClimbType` classification, Player_ActionHandler_12, the airborne catch
//! (func_8083A5C4) and Player_Action_80845668 / 8084BBE4 / 8084BDFC.
//!
//! Child age properties only. Numeric state stays in `Player`; this code is the
//! Player-action overlay's (`oot_player_action_ledge`), so every entry is one
//! synchronous call of the original action partition. 32-bit math throughout:
//! Q8 world positions split into whole and fractional units before the Q15
//! plane products.
use super::{Action, Input, Player, ANIM_IDLE, ANIM_JUMP, ANIM_LANDING_WAIT, LEDGE_BASE_ROOT, ONE};
use crate::{
    collision::{Col, Poly},
    dyna_owners::CollisionSet,
    fixed,
    skeleton::Skm,
};

/// Clip order of the late native ledge bank (`oot-extract --ledge-bank`).
const LEDGE_STEP100: u8 = 0;
const LEDGE_STEP150: u8 = 1;
const LEDGE_JUMP250: u8 = 2;
const LEDGE_HOLD: u8 = 3;
pub(super) const LEDGE_UP: u8 = 4;
const LEDGE_WAIT: u8 = 5;
/// The walk-off hang (`player.rs` try_walk_off_hang): `link_normal_fall`, `link_normal_fall_wait`, the climb up (`PLAYER_ANIMGROUP_fall_up`,
/// the variant in hand).
pub(super) const WALK_OFF_FALL: u8 = 94;
const WALK_OFF_WAIT: u8 = 95;
const WALK_OFF_UP: u8 = 96;
/// Vine and free-climb clips appended to the same bank (`player_climb.rs`).
pub const CLIMB_START: u8 = 6;
pub const CLIMB_UP_L: u8 = 7;
pub const CLIMB_END_AL: u8 = 9;
pub const CLIMB_END_AR: u8 = 10;
pub const CLIMB_END_BR: u8 = 11;
pub const CLIMB_END_BL: u8 = 12;
/// Free-climb walls (`WALL_FLAG_3`).
pub const FCLIMB_START: u8 = 13;
/// The descent from the top of a ladder (`clink_normal_climb_startB`, wall type 3): the last clip of the universal bank.
pub const CLIMB_START_B: u8 = 41;
pub const FCLIMB_HOLD_TO_UP: u8 = 14;
pub const FCLIMB_UP_L: u8 = 15;
pub const FCLIMB_SIDE_L: u8 = 17;
/// Block pushing and pulling (`player_push.rs`).
pub const PUSH_WAIT: u8 = 19;
pub const PUSH_WAIT_END: u8 = 20;
pub const PUSH_START: u8 = 21;
pub const PUSHING: u8 = 22;
pub const PUSH_END: u8 = 23;
pub const PULL_START: u8 = 24;
pub const PULLING: u8 = 25;
pub const PULL_END: u8 = 26;
/// `yDistToLedge` at which a wall counts as climbable (79 units), Q8.
const CLIMB_MIN_HEIGHT: i32 = 79 * 256;
/// `PLAYER_LEDGE_CLIMB_*` thresholds of the child (`ageProperties->unk_1C/18/14`), Q8.
const LEDGE_CLIMB_2_MIN: i32 = 27 * 256;
const LEDGE_CLIMB_3_MIN: i32 = 39 * 256;
const LEDGE_CLIMB_4_MIN: i32 = 47 * 256;

/// Which part of the ledge owner one call runs. Each is a point of the Player
/// tick, so no animation or collision view outlives the call.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// After the scene collision pass: `ledgeClimbType` / `yDistToLedge`.
    Classify,
    /// Player_ActionHandler_12 from a ground action.
    Enter,
    /// The catch inside the falling action.
    Catch,
    /// A running ledge or climb action.
    Run,
}

pub struct Request<'a, 's> {
    pub stage: Stage,
    pub input: &'a Input,
    pub cam_yaw: i16,
    pub col: Option<&'a Col<'a>>,
    /// This tick's Dyna owners (the pool's boxes among them): a climbable wall of one of them (a ladder) is a climb's wall too.
    pub dynamic: Option<&'a CollisionSet<'a, 's, 'a>>,
    pub skm: &'a Skm<'a>,
    pub bank: Option<&'a Skm<'a>>,
    /// `Player_GetMovementSpeedAndYaw(Curved)` target speed is non-zero; supplied
    /// by the Player partition (the ledge partition may not call into it).
    pub stick_moves: bool,
}

/// The Player-action overlay root. Returns whether a ground action was taken.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
pub fn run(player: &mut Player, request: &Request<'_, '_>) -> bool {
    match request.stage {
        Stage::Classify => {
            if let Some(col) = request.col {
                player.classify_ledge(col, request.dynamic);
            }
            false
        }
        Stage::Enter => {
            // A climbable wall comes first (Player_ActionHandler_5 precedes _12).
            if let (Some(col), Some(bank)) = (request.col, request.bank) {
                if player.try_climb_start(col, request.dynamic, bank) {
                    return true;
                }
            }
            if let Some(bank) = request.bank {
                if player.try_push_start(request.input, bank) {
                    return true;
                }
            }
            player.try_ledge_action(request.input, request.col, request.dynamic, request.skm, request.bank)
        }
        Stage::Catch => {
            if let (Some(col), Some(bank)) = (request.col, request.bank) {
                // Jumping into a vine: a forward stick on a high wall grabs it.
                if !player.try_climb_start(col, request.dynamic, bank) {
                    player.try_ledge_catch(col, request.dynamic, bank);
                }
            }
            false
        }
        Stage::Run => {
            if player.is_climb_action() {
                player.action_climb(request.input, request.stick_moves, request.col, request.dynamic, request.skm, request.bank);
            } else if player.is_push_action() {
                player.action_push(request.input, request.cam_yaw, request.stick_moves, request.col, request.dynamic, request.skm, request.bank);
            } else {
                player.action_ledge(request.input, request.stick_moves, request.col, request.skm, request.bank);
            }
            false
        }
    }
}

/// The universal clip bank (`oot-extract --clip-bank`): the weapon variant's 27 clips, then the six empty-hand clips (hold, up, wait; pull start, pulling, pull end)
/// parked at 27..=32, the eight swim clips at 33..=40 (`player_swim.rs`), the ladder top's descent at 41 (`player_climb.rs`) the lift's six at 42..=47 (`lift.rs`) and the child sword moves at 48..=82 (`sword.rs`, `oot-extract`'s `sword_move_specs`) and the slope slide's eight at 83..=90 (`player_slope.rs`), then the chest kick at 91 (`actors/chest_motion.rs`), the sword's two rebound clips at 92, 93 (`sword.rs`) and the walk-off hang's four at 94..=97 (the climb's empty-hand variant parked at 97), then the stick's jump slash recovery at 98 and its two hand-over clips at 99, 100 (`held_items.rs`). The wait loop is 73 frames with a weapon in hand, 72 without. Checked once, at admission, before any variant swap.
const BANK_FRAMES: [u8; 101] = [28, 45, 10, 18, 38, 73, 30, 21, 21, 35, 36, 36, 35, 30, 30, 21, 21, 21, 21, 10, 11, 16, 31, 16, 16, 31, 16, 18, 38, 72, 16, 31, 16, 46, 29, 39, 34, 34, 27, 10, 66, 50,
    17, 55, 21, 9, 5, 7, 6, 19, 9, 15, 7, 18, 10, 19, 11, 34, 15, 13, 16, 17, 12, 10, 9, 20, 15, 7, 7, 8, 7, 8, 11,
    19, 15, 19, 32, 14, 12, 8, 8, 21, 21, 10, 10, 19, 19, 19, 19, 19, 19, 50, 11, 11, 37, 61, 86, 61, 19, 20, 20];
/// Clip groups a scene's bank may hold as empty slots (`oot-extract`'s `BLOCK_CLIPS` .. `SLOPE_CLIPS`), the bits of [`bank_valid`]'s
/// `empty`: what the scene can never start. The push/pull clips (19..=26, the parked empty-hand pulls 30..=32).
pub const BANK_BLOCKS: u8 = 1;
/// The ledge climbs, the vine / ladder and the free climb (0..=18, the parked empty-hand holds 27..=29, the ladder top's descent 41).
pub const BANK_LEDGE_CLIMB: u8 = 2;
/// The swim clips (33..=40).
pub const BANK_SWIM: u8 = 4;
/// The steep-slope slide (83..=90).
pub const BANK_SLOPE: u8 = 8;
/// Lifting, carrying and throwing a rock or pot (42..=44); the tug at a bush (45..=47) is not in the group.
pub const BANK_CARRY: u8 = 16;
/// The short chest opening's kick (91).
pub const BANK_KICK: u8 = 32;
/// Gohma's lair (`oot-extract --clip-bank-lair`).
pub const BANK_LAIR: u8 = BANK_BLOCKS | BANK_LEDGE_CLIMB | BANK_SWIM | BANK_SLOPE;

#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn bank_valid(bank: &Skm, empty: u8) -> bool {
    let group = |i: usize| match i {
        19..=26 | 30..=32 => BANK_BLOCKS,
        0..=18 | 27..=29 | 41 => BANK_LEDGE_CLIMB,
        33..=40 => BANK_SWIM,
        83..=90 => BANK_SLOPE,
        42..=44 => BANK_CARRY,
        91 => BANK_KICK,
        _ => 0,
    };
    bank.num_limbs == 21
        && bank.num_anims == crate::sword::CLIP_BANK_ANIMS
        && bank.num_textures == 0
        && bank.anims().iter().zip(BANK_FRAMES.iter()).enumerate()
            .all(|(i, (a, n))| a.frame_count == u16::from(*n) || (a.frame_count == 0 && group(i) & empty != 0))
        && bank.limbs().iter().all(|l| l.num_verts == 0 && l.num_tris == 0)
}

impl Player {
    /// `func_8083C0E8` for a ledge action (the ordinary one belongs to the Player partition).
    #[inline(always)]
    pub(super) fn ledge_idle(&mut self, skm: &Skm) {
        self.setup_action(Action::Idle);
        self.anim.play_once(skm, ANIM_IDLE);
        self.yaw = self.shape_yaw;
    }

    /// `Math3D_UDistPlaneToPos`, Q8 (`|n . pos| / 32767 + dist`).
    #[inline(always)]
    pub(super) fn wall_distance_q8(p: &Poly, pos: [i32; 3]) -> i32 {
        let n = [p.nx as i32, p.ny as i32, p.nz as i32];
        let (mut whole, mut frac) = (0, 0);
        for i in 0..3 {
            whole += n[i] * (pos[i] >> 8);
            frac += n[i] * (pos[i] & 255);
        }
        let plane = (whole / 32767) * 256 + ((whole % 32767) * 256 + frac) / 32767;
        (plane + p.dist as i32 * 256).abs()
    }

    /// Move `value` (Q8) back from the wall: `value * n / 32767`.
    #[inline(always)]
    pub(super) fn along_normal(value: i32, n: i32) -> i32 {
        value * n / 32767
    }

    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    fn classify_ledge(&mut self, col: &Col, dynamic: Option<&CollisionSet<'_, '_, '_>>) {
        let mut kind = 0;
        let mut climbable = false;
        // A translated push block owns both its side and the floor on top.
        let facing = self.wall_interact
            && self.shape_yaw.wrapping_sub(self.wall_yaw.wrapping_add(i16::MIN)).unsigned_abs() < 0x3000;
        if let Some(wall) = self.climb_wall(col, dynamic).filter(|_| facing) {
            let (wall_col, poly) = (wall.col, wall.poly);
            let p = &wall_col.polys()[poly as usize];
            if (p.ny as i32).abs() < 600 {
                let distance = Self::wall_distance_q8(p, wall.local(self.pos));
                self.ledge_wall_distance = distance;
                let offset = distance + 10 * 256;
                let probe = [
                    (self.pos[0] - Self::along_normal(offset, p.nx as i32)) >> 8,
                    (self.pos[1] >> 8) + 71,
                    (self.pos[2] - Self::along_normal(offset, p.nz as i32)) >> 8,
                ];
                let (floor_col, origin) = if self.touch_push_wall {
                    (wall_col, wall.origin)
                } else {
                    (col, [0; 3])
                };
                let [x, y, z] = origin;
                let found = floor_col.entity_floor(probe[0] - x, probe[1] - y, probe[2] - z)
                    .map(|(height, poly)| (height + y, poly));
                if found.is_none() {
                    // BGCHECK_Y_MIN: nothing behind the wall, so no ledge to reach.
                    self.ledge_height = 400 * 256;
                }
                if let Some((y, floor)) = found {
                    let height = y * 256 - self.pos[1];
                    let cur = self.pos_units();
                    let upper_wall = col
                        .entity_wall_line_test(
                            [cur[0], y + 5, cur[2]],
                            [
                                cur[0] + ((fixed::sin(self.shape_yaw) * 24) >> 12),
                                y + 5,
                                cur[2] + ((fixed::cos(self.shape_yaw) * 24) >> 12),
                            ],
                        )
                        .map_or(false, |hit| {
                            let n = col.normal(hit.poly);
                            self.wall_yaw.wrapping_sub(fixed::atan2s(n[2], n[0])).unsigned_abs()
                                < 0x4000
                                && col
                                    .surface(hit.poly)
                                    .wall_flags()
                                    .map_or(true, |flags| flags & 2 == 0)
                        });
                    self.ledge_height = height;
                    if height < 18 * 256
                        || col.entity_ceiling(cur, (height >> 8) + 20).is_some()
                        || upper_wall
                    {
                        // LEDGE_DIST_MAX: far above every climb threshold.
                        self.ledge_height = 400 * 256;
                    } else if wall_col.surface(poly).wall_flags().map_or(false, |flags| flags & 1 == 0) {
                        if height < LEDGE_CLIMB_2_MIN {
                            kind = 1;
                        } else if floor_col.normal(floor)[1].abs() > 0x6D60 {
                            kind = if height >= LEDGE_CLIMB_4_MIN {
                                4
                            } else if height >= LEDGE_CLIMB_3_MIN {
                                3
                            } else {
                                2
                            };
                        }
                    }
                }
                // WALL_FLAG_1 (vines), WALL_FLAG_2 (the top of a ladder) and WALL_FLAG_3 (free climbing): climbable where the wall rises past any ledge.
                climbable = self.ledge_height >= CLIMB_MIN_HEIGHT
                    && wall_col.surface(poly).wall_flags().map_or(false, |flags| flags & 14 != 0);
            }
        }
        self.climb_ready = climbable;
        if kind == self.ledge_type {
            if self.speed_xz != 0 && self.ledge_delay < 100 {
                self.ledge_delay += 1;
            }
        } else {
            self.ledge_type = kind;
            self.ledge_delay = 0;
        }
    }

    /// Player_ActionHandler_12: a small ledge is hopped after 3 stable ticks;
    /// higher ones wait 6 ticks or a fresh A, then pick the exact action clip.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn try_ledge_action(
        &mut self,
        input: &Input,
        col: Option<&Col>,
        dynamic: Option<&CollisionSet<'_, '_, '_>>,
        skm: &Skm,
        bank: Option<&Skm>,
    ) -> bool {
        if self.ledge_type == 0
            || !self.on_ground
            || !matches!(self.action, Action::Idle | Action::TurnInPlace | Action::Run)
        {
            return false;
        }
        if self.ledge_type == 1 {
            if self.ledge_delay < 3 {
                return false;
            }
            // func_808389E8: yDistToLedge * 0.08 + 5.5.
            self.setup_action(Action::Fall);
            self.anim.play_once(skm, ANIM_JUMP);
            self.vel_y = self.ledge_height * 128 / 100 + 55 * ONE / 10;
            self.speed_xz = 25 * ONE / 10;
            self.on_ground = false;
            return true;
        }
        // Player_ActionHandler_12 requires both the delay and a fresh A on a push block.
        if self.touch_push_wall && self.background_wall.is_some() {
            if self.ledge_delay < 6 || !input.a_press {
                return false;
            }
        } else if self.ledge_delay < 6 && !input.a_press {
            return false;
        }
        let (Some(wall), Some(bank)) = (col.and_then(|c| self.climb_wall(c, dynamic)), bank) else {
            return false;
        };
        let normal = wall.col.normal(wall.poly);
        self.ledge_bank_pose = true;
        if self.ledge_height >= LEDGE_CLIMB_4_MIN {
            self.setup_action(Action::LedgeJump);
            self.ledge_bank_pose = true;
            self.speed_xz = ONE;
            self.anim.play_once_speed(bank, LEDGE_JUMP250, 13 * ONE / 10);
        } else {
            self.setup_action(Action::LedgeStep);
            self.ledge_bank_pose = true;
            let tall = self.ledge_height >= LEDGE_CLIMB_3_MIN;
            self.anim.play_once_speed(
                bank,
                if tall { LEDGE_STEP150 } else { LEDGE_STEP100 },
                13 * ONE / 10,
            );
            // yOffset -= (yDistToLedge - 59|41 * 11/17) * 100, in world Q8.
            let correction = (if tall { 59 } else { 41 }) * 11 * 256 / 17;
            self.ledge_y_offset = correction - self.ledge_height;
            let offset = self.ledge_wall_distance + 128;
            self.pos[0] -= Self::along_normal(offset, normal[0]);
            self.pos[1] += self.ledge_height;
            self.pos[2] -= Self::along_normal(offset, normal[2]);
            self.speed_xz = 0;
        }
        self.shape_yaw = self.wall_yaw.wrapping_add(i16::MIN);
        self.yaw = self.shape_yaw;
        self.on_ground = true;
        true
    }

    /// Airborne catch (Player_Action_8084411C) and func_8083A5C4: the origin
    /// moves to the ledge and the authored hanging root places the body below.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn try_ledge_catch(&mut self, col: &Col, dynamic: Option<&CollisionSet<'_, '_, '_>>, bank: &Skm) {
        if !self.wall_interact
            || self.speed_xz <= 0
            || self.ledge_type < 2
            || self.ledge_height >= 150 * 256
            || self.pos[1] - self.floor_y * 256 + self.ledge_height <= 70 * 11 * 256 / 17
        {
            return;
        }
        let Some(wall) = self.climb_wall(col, dynamic) else {
            return;
        };
        let n = wall.col.normal(wall.poly);
        self.pos[1] += self.ledge_height;
        let offset = self.ledge_wall_distance + 256;
        self.pos[0] -= Self::along_normal(offset, n[0]);
        self.pos[2] -= Self::along_normal(offset, n[2]);
        self.setup_action(Action::LedgeHang);
        self.ledge_bank_pose = true;
        self.speed_xz = 0;
        self.anim.play_once(bank, LEDGE_HOLD);
        super::movement_sound(0x6823); // The midair catch has no walk-off slip.
        self.ledge_base_root = LEDGE_BASE_ROOT;
        // func_8083A5C4 faces the wall normal; the catcher adds 0x8000.
        self.shape_yaw = self.wall_yaw.wrapping_add(i16::MIN);
        self.yaw = self.shape_yaw;
    }

    /// Player_ApplyAnimMovementScaledByAge: child XZ 0.64, actor scale 0.01.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn apply_ledge_root(&mut self, bank: &Skm, include_y: bool) {
        let Some(root) = self.animation_root(bank) else {
            return;
        };
        let dx = root[0] - self.ledge_base_root[0];
        let dz = root[2] - self.ledge_base_root[2];
        let sin = fixed::sin(self.shape_yaw);
        let cos = fixed::cos(self.shape_yaw);
        // (v * 256 * 64) / (4096 * 10000) == v / 2500.
        self.pos[0] += (dx * cos + dz * sin) / 2500;
        self.pos[2] += (dz * cos - dx * sin) / 2500;
        if include_y {
            self.pos[1] += (root[1] - self.ledge_base_root[1]) * 11 * 256 / 1700;
        }
        self.ledge_base_root = root;
    }

    /// `shape.feetFloorFlag`: a foot of the hanging pose rests on the floor.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    fn ledge_feet_on_floor(&self, col: &Col, bank: &Skm) -> bool {
        if !self.on_ground {
            return false;
        }
        let mut pose = crate::skeleton::Pose::new();
        pose.root_scale = 2621;
        if !pose.compute_q12(
            bank,
            self.anim.anim as usize,
            (self.anim.frame.max(0) as u32) & !4095,
            &crate::skeleton::rot_y16(self.shape_yaw),
        ) {
            return false;
        }
        // Player_PostLimbDrawGameplay: child feet local [200, 200, 0]. The
        // renderer's limb indices are native indices minus 1 (right 5, left 8).
        for limb in [5, 8] {
            let r = &pose.rot[limb].m;
            let foot = core::array::from_fn::<_, 3, _>(|axis| {
                self.pos[axis]
                    + ((pose.pos[limb][axis] + ((r[axis][0] as i32 * 200 + r[axis][1] as i32 * 200) >> 12))
                        * 256)
                        / 100
            });
            if let Some((floor, _)) = col.entity_floor(foot[0] >> 8, (foot[1] >> 8) + 50, foot[2] >> 8) {
                let distance = foot[1] - floor * 256;
                if (-256..=0).contains(&distance) {
                    return true;
                }
            }
        }
        false
    }

    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    fn action_ledge(
        &mut self,
        input: &Input,
        stick_moves: bool,
        col: Option<&Col>,
        skm: &Skm,
        bank: Option<&Skm>,
    ) {
        let Some(bank) = bank else {
            // The late bank left (scene change, pause): resume as idle.
            self.ledge_idle(skm);
            return;
        };
        let old_frame = self.anim.frame;
        let feet_on_floor = self.action == Action::LedgeHang
            && col.map_or(false, |col| self.ledge_feet_on_floor(col, bank));
        let finished = !self.anim.looping && old_frame == self.anim.end_frame;
        self.anim.update();
        match self.action {
            Action::LedgeStep => {
                self.shape_follows_yaw = true;
                // Player_TryActionInterrupt(4.0): the last 4 frames yield to input.
                let interrupt = self.anim.frame >= self.anim.end_frame - 4 * ONE;
                if finished
                    || (interrupt && stick_moves)
                {
                    self.ledge_idle(skm);
                    return;
                }
                if self.anim.anim == LEDGE_STEP100 || self.anim.frame > 5 * ONE {
                    // Math_StepToF(yOffset, 0, 150) * actor scale 0.01.
                    fixed::step_to(&mut self.ledge_y_offset, 0, 384);
                }
            }
            Action::LedgeJump => {
                self.speed_xz = ONE;
                if old_frame < 8 * ONE && self.anim.frame >= 8 * ONE {
                    // min(yDistToLedge, 71) * 0.072 + 1 (child).
                    let launch = self.ledge_height.min(71 * 256) * 1152 / 1000 + ONE;
                    self.setup_action(Action::Fall);
                    self.ledge_bank_pose = true;
                    self.vel_y = launch;
                    self.on_ground = false;
                    self.av2 = -1;
                }
            }
            Action::LedgeHang => {
                // Player_Action_8084BBE4: actionVar1 turns -1 on frame 1 of the jump hold, 1 on frame 11 of the walk-off's fall, which
                // then hangs in its own loop and climbs with fall_up.
                let walk_off = self.anim.anim == WALK_OFF_FALL;
                let mark = if walk_off { 11 * ONE } else { ONE };
                if finished {
                    self.anim.play_loop(bank, if self.av2 > 0 { WALK_OFF_WAIT } else { LEDGE_WAIT });
                } else if self.av2 == 0 && old_frame < mark && self.anim.frame >= mark {
                    self.av2 = if walk_off { 1 } else { -1 };
                }
                fixed::scaled_step_to_s(&mut self.shape_yaw, self.yaw, 0x800);
                if self.av2 != 0 {
                    // controlStickSpinAngles >= 0: the stick is at magnitude 55.
                    if self.stick_mag >= 55 {
                        let up = if self.av2 > 0 { WALK_OFF_UP } else { LEDGE_UP };
                        self.setup_action(Action::LedgeClimb);
                        self.ledge_bank_pose = true;
                        self.anim.play_once_speed(bank, up, 13 * ONE / 10);
                    } else if input.a_held || feet_on_floor {
                        let speed = if self.av2 > 0 { 8 * ONE / 10 } else { -8 * ONE / 10 };
                        self.apply_ledge_root(bank, true);
                        self.setup_action(Action::Fall);
                        self.anim.play_loop(skm, ANIM_LANDING_WAIT);
                        self.speed_xz = speed;
                        self.av2 = 1;
                    }
                }
            }
            Action::LedgeClimb => {
                // Player_Action_8084BDFC uses end-relative crossings. A fast tick can skip a whole frame.
                let crossed = |before| {
                    let at = self.anim.end_frame - before * ONE;
                    old_frame < at && self.anim.frame >= at
                };
                if crossed(6) {
                    let floor = self.floor_poly.zip(col).map_or(0, |(p, c)| c.surface(p).sfx_offset() as u16);
                    super::movement_sound(super::SFX_LAND + floor);
                } else if crossed(34) {
                    super::movement_sound(0x0831); // NA_SE_PL_CLIMB_CLIFF
                    super::movement_sound(0x6824); // NA_SE_VO_LI_CLIMB_END
                }
                if finished {
                    self.apply_ledge_root(bank, false);
                    self.ledge_idle(skm);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[test]
fn airborne_audio_climb_cues_use_both_native_clip_lengths() {
    let data = std::path::PathBuf::from(std::env::var_os("OOT_MIDO_DATA").unwrap());
    let body = std::fs::read(data.join("link.skm")).unwrap();
    let tree = std::fs::read(data.join("actors/clips_tree.skm")).unwrap();
    let skm = Skm::new(&body).unwrap();
    let bank = Skm::new(&tree).unwrap();
    for clip in [LEDGE_UP, WALK_OFF_UP] {
        let mut p = Player::new([0, 0, 0], 0);
        p.setup_action(Action::LedgeClimb);
        p.anim.play_once_speed(&bank, clip, 13 * ONE / 10);
        assert!(p.anim.end_frame > 34 * ONE);
        super::MOVEMENT_CUES.with(|c| c.borrow_mut().clear());
        for _ in 0..128 {
            if p.anim.frame == p.anim.end_frame { break; }
            p.action_ledge(&Input::default(), false, None, &skm, Some(&bank));
        }
        super::MOVEMENT_CUES.with(|c| assert_eq!(c.take(), [0x0831, 0x6824, 0x0820]));
    }
}
