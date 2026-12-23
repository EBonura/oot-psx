//! The Z-target backflip and side hops: `Player_ActionHandler_10` -> `func_8083BCD0` (A with the stick back or to a side), then
//! `Player_Action_8084411C` in the air and its landing branch (`D_80853D4C`'s end clip). Clips are the universal clip bank's
//! (`oot-extract`'s `sword_move_specs`, 66..=71); Link keeps facing the target while he travels along the stick's direction.
//! In the air the stick does not steer them (`PLAYER_STATE2_19` skips `func_8083DFE0`); a hostile lock-on pulls Link down at -1.2 and lands
//! him in the third clip of his row (`D_80853D4C[dir][2]`). The voice and the roll or skip sound are the caller's (`Events::sounds`).
use super::{Action, Player, ONE};
use crate::skeleton::Skm;

/// `D_80853D4C` for the stick directions 1 (left), 2 (back), 3 (right): the start clip; the landing clip follows it.
const BACKFLIP: u8 = 66;
const HOP_LEFT: u8 = 68;
const HOP_RIGHT: u8 = 70;
/// The hostile landings, in the same order as the starts.
const BACKFLIP_END_R: u8 = 78;
const HOP_LEFT_END_L: u8 = 79;
const HOP_RIGHT_END_R: u8 = 80;
/// The universal clip bank with the sword moves (`sword::CLIP_BANK_ANIMS`); a shorter bank has no hops.
const BANK_ANIMS: u8 = crate::sword::CLIP_BANK_ANIMS;

impl Player {
    /// `func_8083BCD0`: the launch. `dir` is `controlStickDirections` (1 left, 2 back, 3 right).
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub(super) fn start_hop(&mut self, dir: i8, bank: &Skm) -> bool {
        if bank.num_anims < BANK_ANIMS || !(1..=3).contains(&dir) {
            return false;
        }
        let clip = match dir { 1 => HOP_LEFT, 2 => BACKFLIP, _ => HOP_RIGHT };
        self.setup_action(Action::Hop);
        self.ledge_bank_pose = true;
        self.hop_end = clip + 1;
        self.hop_dir = dir;
        self.hop_fresh = true;
        // Player_AnimPlayOnceAdjusted: one frame a tick.
        self.anim.play_once_speed(bank, clip, 2731);
        let side = dir & 1 == 1;
        self.vel_y = if side { 35 * ONE / 10 } else { 58 * ONE / 10 };
        self.speed_xz = if side { 85 * ONE / 10 } else { 6 * ONE };
        self.yaw = self.shape_yaw.wrapping_add((i16::from(dir)).wrapping_shl(14));
        self.on_ground = false;
        true
    }

    /// `Player_Action_8084411C`: the flip in the air (no steering with STATE2_19), then the landing clip, then idle. The Sword image runs it
    /// after Link's tick (`scene_actors::sword`): the action of the next update, with this update's ground contact; not on the tick the
    /// hop starts (`func_8083BCD0` sets the action up, it runs from the next update).
    #[inline(always)]
    /// Returns the sounds the hop starts with on its first run (`func_8083BCD0`: his voice, and the roll of the backflip or the skip of a side hop).
    pub fn action_hop(&mut self, skm: &Skm, bank: Option<&Skm>) -> [u16; 2] {
        if self.action != Action::Hop { return [0; 2]; }
        if core::mem::take(&mut self.hop_fresh) {
            return [crate::sfx_ids::NA_SE_VO_LI_SWORD_N_KID, if self.hop_dir == 2 { crate::sfx_ids::NA_SE_PL_ROLL } else { crate::sfx_ids::NA_SE_PL_SKIP }];
        }
        let Some(bank) = bank else {
            self.ledge_bank_pose = false;
            self.idle_here(skm);
            return [0; 2];
        };
        if self.av2 == 0 {
            if self.hostile_lock && !self.on_ground {
                self.gravity = -(12 * ONE / 10);
            }
            self.anim.update();
            if self.on_ground {
                // func_80843E64: the speed is stepped to zero; the end clip plays once at full rate.
                crate::fixed::step_to(&mut self.speed_xz, 0, ONE);
                self.av2 = 1;
                self.end_air_move();
                let end = if self.hostile_lock { match self.hop_dir { 1 => HOP_LEFT_END_L, 2 => BACKFLIP_END_R, _ => HOP_RIGHT_END_R } } else { self.hop_end };
                self.anim.play_once(bank, end);
            }
        } else {
            crate::fixed::step_to(&mut self.speed_xz, 0, ONE);
            if self.anim.update() {
                self.ledge_bank_pose = false;
                self.idle_here(skm);
            }
        }
        [0; 2]
    }
}

impl Player {
    /// `func_8083BBA0`'s place in `Player_Action_8084411C`: Link is in the air of a side hop or a jump (not the backflip, actionVar1 2).
    #[inline(always)]
    pub fn can_air_slash(&self) -> bool {
        !self.on_ground && ((self.action == Action::Hop && self.hop_dir != 2) || self.action == Action::Fall)
    }
}
