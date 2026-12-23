//! Pushing and pulling a block (`Player_ActionHandler_5`'s grab, `Player_Action_8084B78C`, `_8084B898`, `_8084B9E4`).
//!
//! Link takes hold of a wall poly whose surface has `WALL_FLAG_6` (a Dyna block's side faces carry wall type 7) when he
//! walks into it facing it, with A held. While he holds it the stick toward the block pushes (he walks at speed 2 and
//! asks the block to move at 2), the stick away pulls (he asks for -2 when there is room behind him and the block's
//! owner moves it and Link with it, [`Player::shove`]), and letting go of A or losing the wall ends it.
//!
//! The block's owner reads [`PushRequest`] from the tick's events; the Player never moves a Dyna actor itself. Same
//! Player-action overlay as the ledge and climb owners, and the Deku Tree's ledge bank (the push clips are its
//! last eight). Child age only. Not covered yet: slip sounds.
use super::ledge::{PULLING, PULL_END, PULL_START, PUSHING, PUSH_END, PUSH_START, PUSH_WAIT, PUSH_WAIT_END};
use super::{Action, Input, Player, ONE};
use crate::{collision::Col, dyna_owners::WallHit, fixed, skeleton::Skm};

/// What Link asks of the block he holds this tick (`func_8002DFA4(dynaPolyActor, speed, yaw)`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PushRequest {
    /// The block's wall poly (`None`: a static wall carrying the flag, which nothing moves).
    pub wall: Option<WallHit>,
    /// Link's world yaw (toward the block).
    pub yaw: i16,
    /// Q12 units a tick: +2.0 pushing, -2.0 pulling.
    pub speed: i32,
}

const SPEED: i32 = 2 * ONE;
/// The pull needs the floor 40 units behind Link within 20 units of his own, and no wall between.
const PULL_REACH: i32 = 40;
const PULL_STEP: i32 = 20;

impl Player {
    /// The grab: Idle or Run into a block face (wall flag 6), facing it within 0x3000, on the ground, A held.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub(super) fn try_push_start(&mut self, input: &Input, bank: &Skm) -> bool {
        if !self.touch_push_wall
            || !self.wall_interact
            || !self.on_ground
            || !input.a_held
            || (self.background_wall.is_some() && (self.ledge_height < 39 * 256
                || (self.speed_xz != 0 && self.ledge_type >= 2 && self.ledge_delay >= 6)))
            || bank.num_anims < 27
            // A bank without the block clips (Kokiri Forest's, `gameplay_objects::admit_clip_bank`) has them as empty slots.
            || bank.anims().get(usize::from(PUSH_WAIT)).map_or(true, |clip| clip.frame_count == 0)
            || self.shape_yaw.wrapping_sub(self.wall_yaw.wrapping_add(i16::MIN)).unsigned_abs() >= 0x3000
        {
            return false;
        }
        self.push_wall = self.background_wall;
        self.start_push_hold(bank, PUSH_WAIT);
        true
    }

    /// `func_8083F72C`: the waiting pose, turned to the wall, not moving.
    #[inline(always)]
    fn start_push_hold(&mut self, bank: &Skm, clip: u8) {
        self.setup_action(Action::PushWait);
        self.ledge_bank_pose = true;
        self.anim.play_once(bank, clip);
        self.speed_xz = 0;
        self.shape_yaw = self.wall_yaw.wrapping_add(i16::MIN);
        self.yaw = self.shape_yaw;
    }

    /// `func_8083F9D0`: still holding the block he grabbed (A held, the wall in contact is the same actor's)? Otherwise he
    /// lets go.
    #[inline(always)]
    fn push_hold(&mut self, input: &Input, bank: &Skm) -> bool {
        let same = self.background_wall.map(|w| (w.handle, w.actor)) == self.push_wall.map(|w| (w.handle, w.actor));
        if self.wall_interact && input.a_held && same {
            return true;
        }
        self.setup_action(Action::PushEnd);
        self.ledge_bank_pose = true;
        self.anim.play_once(bank, PUSH_WAIT_END);
        self.speed_xz = 0;
        false
    }

    #[inline(always)]
    fn push_request_now(&mut self, speed: i32) {
        self.push_speed = speed;
    }

    /// `func_8083FFB8`: the linear stick speed along the facing: toward the block (+1), away (-1) or none.
    #[inline(always)]
    fn push_dir(&self, cam_yaw: i16) -> i8 {
        if self.stick_mag == 0 {
            return 0;
        }
        let inf = fixed::clamp(fixed::sin(self.floor_pitch), 0, (6 * ONE) / 10);
        let speed = fixed::mul((self.stick_mag << 12) * 8 / 10, (14 * ONE) / 100) - 8 * fixed::mul(inf, inf);
        let speed = fixed::clamp(speed, 0, self.speed_cap);
        let along = fixed::mul(speed, fixed::cos(self.stick_angle.wrapping_add(cam_yaw).wrapping_sub(self.shape_yaw)));
        (along > 0) as i8 - (along < 0) as i8
    }

    /// What Link asks of the block he holds this tick, for the block's owner (call it after the tick's update).
    pub fn push_request(&self) -> Option<PushRequest> {
        (self.push_speed != 0 && self.is_push_action()).then(|| PushRequest {
            wall: self.background_wall.or(self.push_wall),
            yaw: self.yaw,
            speed: self.push_speed,
        })
    }

    /// One tick of `PushWait`, `Push`, `Pull` or `PushEnd`.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub(super) fn action_push(
        &mut self,
        input: &Input,
        cam_yaw: i16,
        stick_moves: bool,
        col: Option<&Col>,
        dynamic: Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>,
        skm: &Skm,
        bank: Option<&Skm>,
    ) {
        let Some(bank) = bank else {
            self.ledge_idle(skm);
            return;
        };
        self.push_speed = 0;
        if self.action == Action::PushEnd {
            if self.anim.update() || (stick_moves && self.anim.frame >= self.anim.end_frame - 4 * ONE) {
                self.ledge_idle(skm);
            }
            return;
        }
        // func_8083F524 rechecks the owner after the block moves.
        if let Some(col) = col { self.hold_wall(col, dynamic); }
        let done = self.anim.update();
        // Player_Action_8084B898 / 8084B9E4: strain on frame 11 of
        // each start clip, never on the repeating shove or pull.
        if !done && matches!(self.anim.anim, PUSH_START | PULL_START) && self.anim_crossed(11) {
            super::movement_sound(0x6838);
        }
        self.speed_xz = 0;
        if self.action == Action::PushWait && !done {
            return;
        }
        if !self.push_hold(input, bank) {
            return;
        }
        let dir = self.push_dir(cam_yaw);
        match (self.action, dir) {
            (Action::PushWait, 1) | (Action::Pull, 1) => self.start_pushing(bank),
            (Action::PushWait, -1) | (Action::Push, -1) => self.start_pulling(bank),
            (Action::Push, 0) => self.start_push_hold(bank, PUSH_END),
            (Action::Pull, 0) => self.start_push_hold(bank, PULL_END),
            (Action::Push, _) => {
                if done && self.anim.anim == PUSH_START {
                    self.anim.play_loop(bank, PUSHING);
                }
                self.push_request_now(SPEED);
                self.speed_xz = SPEED;
            }
            (Action::Pull, _) => {
                if done && self.anim.anim == PULL_START {
                    self.anim.play_loop(bank, PULLING);
                }
                // Only while there is room behind Link: floor within 20 units and no wall in between.
                if col.map_or(true, |col| self.room_behind(col)) {
                    self.push_request_now(-SPEED);
                }
            }
            _ => {}
        }
    }

    #[inline(always)]
    fn start_pushing(&mut self, bank: &Skm) {
        self.setup_action(Action::Push);
        self.ledge_bank_pose = true;
        self.anim.play_once(bank, PUSH_START);
    }

    #[inline(always)]
    fn start_pulling(&mut self, bank: &Skm) {
        self.setup_action(Action::Pull);
        self.ledge_bank_pose = true;
        self.anim.play_once(bank, PULL_START);
    }

    /// The pull's clearance check: the floor 40 units behind Link at about his own height, and a clear line to it.
    #[inline(always)]
    fn room_behind(&self, col: &Col) -> bool {
        let cur = self.pos_units();
        let (sin, cos) = (fixed::sin(self.shape_yaw), fixed::cos(self.shape_yaw));
        let behind = [cur[0] - ((sin * PULL_REACH) >> 12), cur[2] - ((cos * PULL_REACH) >> 12)];
        // D_80854880 and func_8083973C keep the line at the ray origin.
        // Only the step check uses the floor returned by the downward ray.
        let y = cur[1] + 26;
        let Some((floor, _)) = col.entity_floor(behind[0], y, behind[1]) else {
            return false;
        };
        if (floor - cur[1]).abs() >= PULL_STEP {
            return false;
        }
        col.entity_wall_line_test([cur[0], y, cur[2]], [behind[0], y, behind[1]]).is_none()
    }
}
