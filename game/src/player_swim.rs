//! Child surface swimming: entering and leaving the water (`func_8083D36C`, `func_8083D53C`), the buoyancy
//! (`func_8084B000`), the stroke-driven speed (`func_8084AEEC`), `Player_Action_8084D610` (treading water) and
//! `Player_Action_8084D84C` (swimming; one `Action::Swim`, `av2` 0 / 1), and the swimmer's way out onto a ledge
//! (the water branch of `Player_ActionHandler_12`, `swim_15step_up` through the ledge-step action).
//!
//! This is the Player overlay's code (the Player-action overlay has no room left in its 64 KB window) and its clips are the universal clip bank's
//! (`CHUNK_CLIPS`, indices 33 to 40 below), resident for the whole scene: nothing is read from the disc when Link enters the water.
//! Manual dives use the separate dive overlay. Camera_UpdateWater holds the surface pivot through the descent and ascent.
use super::{Action, Input, Player, ONE};
use crate::{collision::Col, fixed, skeleton::Skm};

/// Camera_UpdateWater holds this view while PLAYER_STATE2_11 is set.
pub const CAM_SET_PIVOT_WATER_SURFACE: u16 = 0x24;

/// The swim clips in the universal clip bank (`oot-extract --clip-bank`, `player_ledge::bank_valid`): indices 33 to 40, after the 27 clips of the weapon variant and the 6 parked
/// empty-hand ones.
pub const SWIM_WAIT: u8 = 33;
pub const SWIM: u8 = 34;
pub const BACK_SWIM: u8 = 35;
pub const RIGHT_SWIM: u8 = 36;
pub const LEFT_SWIM: u8 = 37;
pub const LAND_TO_SWIM: u8 = 38;
pub const WAIT_TO_SWIM: u8 = 39;
pub const STEP_UP: u8 = 40;

/// `depthInWater` of a point that is in no water box (`BGCHECK_Y_MIN` minus the position), Q8.
pub const NO_WATER: i32 = i32::MIN / 2;
/// `ageProperties->unk_2C`: deeper than this (32 units) the child swims.
const SWIM_DEPTH: i32 = 32 * 256;
/// `unk_24`: shallower than this (22) a swimmer wades out.
const WADE_DEPTH: i32 = 22 * 256;
/// `unk_28`: the depth buoyancy settles at (29.6), Q8.
const FLOAT_DEPTH: i32 = 7578;
/// `unk_10` / `unk_14`: the highest ledge a swimmer climbs out onto (50), and the bound the handler checks first (47).
const LEDGE_OUT_MAX: i32 = 50 * 256;
const LEDGE_OUT_BOUND: i32 = 47 * 256;
/// The swim step-up's `yOffset` base: `60 * 11/17` units, Q8.
const STEP_UP_BASE: i32 = 60 * 11 * 256 / 17;
/// Swim speed cap (`R_RUN_SPEED_LIMIT / 100 * 0.8`), Q12.
const STROKE_SPEED_LIMIT: i32 = 44 * ONE / 10;

/// func_8084B158 uses fresh A or B, never a held button. Keep the minimum even on a downward dive.
#[inline(always)]
pub(super) fn stroke_rate(input: &Input, rate: i32) -> i32 {
    (if input.a_press || input.b_press { rate } else { rate >> 1 }).max(ONE)
}

impl Player {
    /// The bank has the swim clips (the universal clip bank of 42 clips).
    #[inline(always)]
    pub fn has_swim_clips(bank: &Skm) -> bool {
        bank.num_anims >= 41
    }

    /// `PLAYER_STATE1_27`: Link is swimming.
    #[inline]
    pub fn is_swimming(&self) -> bool {
        self.swimming
    }

    /// Swimming on the surface with `depth` (Q8) of water over the origin.
    #[cfg(test)]
    pub fn set_afloat(&mut self, depth: i32) {
        (self.action, self.swimming, self.on_ground, self.water_depth) = (Action::Swim, true, false, depth);
    }

    /// Link swims and the camera (Q8 height `eye_y`) is above the water surface: the submerged joints receive the stream tint.
    #[inline]
    pub fn draws_under_water(&self, eye_y: i32) -> bool {
        self.swimming && eye_y > self.pos[1] + self.water_depth
    }

    /// `Camera_UpdateWater` and the floor's `BgCamInfo`: the one setting the camera is asked for this tick. In a water box and below its
    /// surface the box's setting (NORMAL3) applies while Link is off the ground, and the setting from before comes back when he
    /// leaves; on the ground the floor poly's setting does, as before. `before` only follows the settings the camera has data for.
    #[inline]
    pub(super) fn camera_request(&mut self, col: &Col, wet: Option<(i32, u16)>) {
        let on_floor = self.ydist_to_floor.abs() < 2;
        self.cam_request = 0;
        match wet.filter(|&(_, setting)| setting != 0 && self.water_depth > 0) {
            Some((_, setting)) => {
                self.cam_in_water = true;
                if !matches!(self.dive_stage(), 0 | super::dive::STAGE_SURFACE) {
                    self.cam_request = CAM_SET_PIVOT_WATER_SURFACE;
                } else if !on_floor {
                    self.cam_request = setting;
                }
            }
            None if self.cam_in_water => {
                self.cam_in_water = false;
                self.cam_request = self.cam_before;
            }
            None => {
                if let Some(setting) = self.floor_poly.filter(|_| on_floor).and_then(|poly| col.bgcam_setting(poly)) {
                    self.cam_request = setting;
                    if matches!(setting, 1..=4 | 62 | 65) {
                        self.cam_before = setting;
                    }
                }
            }
        }
    }

    /// `Camera_Update`'s own floor check while an authored clip skips the scene collision (the crawlspace entry and exit, the vine):
    /// the camera casts down from above Link itself (BgCheck_EntityRaycastDown5) and asks for that floor's setting once he is within
    /// 2 units of it, so the crawlspace floor's camera takes over in the middle of the entry clip, not when it ends.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    pub(super) fn camera_floor_request(&mut self, col: &Col) {
        let cur = self.pos_units();
        self.cam_request = col.entity_floor(cur[0], cur[1] + 50, cur[2])
            .filter(|&(y, _)| (cur[1] - y).abs() < 2)
            .and_then(|(_, poly)| col.bgcam_setting(poly))
            .unwrap_or(0);
    }

    /// `func_8083D53C`: wade in deeper than 32 units and Link swims, out shallower than 22 and he stops. Runs once a tick
    /// after the scene collision pass (which measured the depth), with the swim bank leased.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub(super) fn water_step(&mut self, skm: &Skm, bank: Option<&Skm>) -> bool {
        // Player_Action_80845668 / 8084BDFC: the climb out of the water is not interrupted.
        if matches!(self.action, Action::LedgeStep | Action::LedgeClimb) {
            return false;
        }
        if self.water_depth > SWIM_DEPTH {
            let Some(bank) = bank.filter(|bank| Self::has_swim_clips(bank)) else {
                return false;
            };
            // func_8083D53C asks the action, not PLAYER_STATE1_27: deep water takes Link out of any action that is not a swim (a
            // knockdown that threw him in, the run he got up into on the bottom) every update. A talk or a cue keeps
            // its action (Player_InBlockingCsMode skips the check).
            if !matches!(self.action, Action::Swim | Action::Talk | Action::Cutscene) && !self.is_climb_action() {
                self.swimming = true;
                self.setup_action(Action::Swim);
                self.ledge_bank_pose = true;
                // wait2swim_wait from the ground, land2swim_wait from the air.
                self.anim.play_once(bank, if self.on_ground { WAIT_TO_SWIM } else { LAND_TO_SWIM });
                self.shape_follows_yaw = false;
                return true;
            }
        } else if self.swimming && self.water_depth < WADE_DEPTH {
            self.swimming = false;
            self.gravity = super::GRAVITY;
            self.setup_idle(skm);
        }
        false
    }

    /// `func_8084B000`: lift toward the float depth, sink back when too high, never faster than 5 units a tick.
    #[inline(always)]
    pub(super) fn buoyancy(&mut self) {
        let mut limit = -5 * ONE;
        let mut float_depth = FLOAT_DEPTH;
        if self.vel_y < 0 {
            float_depth += 256;
        }
        let push;
        if self.water_depth < float_depth {
            let braking = if self.vel_y <= 0 { 0 } else { self.vel_y / 2 };
            push = -ONE / 10 - braking;
        } else {
            limit = 2 * ONE;
            let braking = if self.vel_y >= 0 { 0 } else { -fixed::mul(self.vel_y, 3 * ONE / 10) };
            push = braking + ONE / 10;
        }
        self.vel_y += push;
        if fixed::mul(self.vel_y - limit, push) > 0 {
            self.vel_y = limit;
        }
        self.gravity = 0;
    }

    /// `func_8084AEEC`: the stroke (frames 10 to 20 of the clip) accelerates; outside it the speed decays.
    #[inline(always)]
    fn stroke_speed(&mut self, target: i32, yaw_target: i16) {
        let phase = self.anim.frame - 10 * ONE;
        self.speed_xz = self.speed_xz.min(STROKE_SPEED_LIMIT);
        let (up, aim) = if phase > 0 && phase < 10 * ONE { (fixed::mul(phase, 6 * ONE), target) } else { (0, 0) };
        let down = fixed::mul(self.speed_xz.abs(), ONE / 50) + ONE / 20;
        fixed::asym_step_to(&mut self.speed_xz, fixed::mul(aim, 8 * ONE / 10), up, down);
        fixed::scaled_step_to_s(&mut self.yaw, yaw_target, 1600);
    }

    /// `Player_Action_8084D610` and `Player_Action_8084D84C`.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub(super) fn action_swim(&mut self, input: &Input, cam_yaw: i16, col: Option<&Col>, skm: &Skm, bank: Option<&Skm>) {
        let Some(bank) = bank.filter(|bank| Self::has_swim_clips(bank)) else {
            // The bank left (scene change, pause): stand.
            self.swimming = false;
            self.gravity = super::GRAVITY;
            self.setup_idle(skm);
            return;
        };
        let moving = self.av2 != 0;
        if moving {
            // func_8084B158: the stroke runs at 1.0 with A or B pressed, else at least 0.5 of the speed.
            self.shape_follows_yaw = self.av2 == 1;
            let speed = stroke_rate(input, self.speed_xz);
            self.anim.play_speed = speed;
            self.anim.update();
        } else if self.anim.update() {
            self.anim.play_loop(bank, SWIM_WAIT);
        }
        self.buoyancy();
        if self.swim_ledge(input, col, bank) {
            return;
        }
        let (mut target, mut yaw_target, _) = self.speed_and_yaw(super::SpeedMode::Linear, cam_yaw);
        let turn = self.shape_yaw.wrapping_sub(yaw_target).unsigned_abs();
        let locked = self.swim_clip != 0;
        if target == 0 || (self.av2 == 1 && turn > 0x6000) {
            if moving {
                self.av2 = 0;
                self.anim.play_loop(bank, SWIM_WAIT);
            }
        } else if self.av2 == 2 && locked {
            // Player_Action_8084DAB4 keeps facing the target. Reverse only after braking.
            let mut clip = self.swim_clip;
            if self.yaw.wrapping_sub(yaw_target).unsigned_abs() > 0x6000 {
                clip = SWIM_WAIT;
                if fixed::step_to(&mut self.speed_xz, 0, ONE) {
                    self.yaw = yaw_target;
                } else {
                    target = 0;
                    yaw_target = self.yaw;
                }
            }
            if self.anim.anim != clip {
                self.anim.play_loop(bank, clip);
            }
        } else if !moving || locked != (self.av2 == 2) {
            if !moving && turn > 0x6000 && !fixed::step_to(&mut self.speed_xz, 0, ONE) {
                return;
            }
            // func_8084D574 and func_8084D5CC both start the forward loop.
            self.av2 = if locked { 2 } else { 1 };
            if !locked {
                self.shape_yaw = yaw_target;
                self.yaw = yaw_target;
            }
            self.anim.play_loop(bank, SWIM);
        }
        self.stroke_speed(target, yaw_target);
    }

    /// The water branch of `Player_ActionHandler_12`: a ledge no higher than 47 units above the swimmer's origin, climbed
    /// out onto after 6 ticks of pushing against it (or A) with the `swim_15step_up` clip.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    fn swim_ledge(&mut self, input: &Input, col: Option<&Col>, bank: &Skm) -> bool {
        if self.ledge_type < 2
            || self.ledge_height >= LEDGE_OUT_BOUND
            || self.ledge_height > LEDGE_OUT_MAX
            || self.water_depth >= 50 * 256
            || (self.ledge_delay < 6 && !input.a_press)
        {
            return false;
        }
        let (Some(col), Some(poly)) = (col, self.wall_poly) else {
            return false;
        };
        let normal = col.normal(poly);
        self.swimming = false;
        self.gravity = super::GRAVITY;
        self.setup_action(Action::LedgeStep);
        self.ledge_bank_pose = true;
        self.anim.play_once_speed(bank, STEP_UP, 13 * ONE / 10);
        self.ledge_y_offset = STEP_UP_BASE - self.ledge_height;
        let offset = self.ledge_wall_distance + 128;
        self.pos[0] -= Self::along_normal(offset, normal[0]);
        self.pos[1] += self.ledge_height;
        self.pos[2] -= Self::along_normal(offset, normal[2]);
        self.speed_xz = 0;
        self.shape_yaw = self.wall_yaw.wrapping_add(i16::MIN);
        self.yaw = self.shape_yaw;
        self.on_ground = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shore_step_keeps_the_shared_clip_and_splashes_once_with_either_sword_bank() {
        let _counter = crate::water_fx::TEST_COUNTER.lock().unwrap();
        with_pool(|col, body, clips| {
            for bank_free in [false, true] {
                let mut link = Player::new([1361, 0, -278], 0);
                link.action = Action::LedgeStep;
                link.on_ground = true;
                link.ledge_bank_pose = true;
                link.anim.play_once_speed(&clips, STEP_UP, 13 * ONE / 10);
                let tick = crate::player::LedgeTick { bank: Some(clips), bank_free, in_hand: false, leased: true };
                let pose = crate::skeleton::Pose::new();
                crate::water_fx::reset();
                crate::water_fx::run(&link, &pose, false, col.water_boxes());
                crate::sfx::take_requests();
                for frame in 0..40 {
                    link.update_with_ledge(&Input::default(), 0, Some(col), body, Some(tick));
                    crate::water_fx::run(&link, &pose, false, col.water_boxes());
                    if frame < 15 { assert!(link.climbs_out(), "bank_free={bank_free}, tick {frame}"); }
                }
                assert!(!link.climbs_out());
                let heard = crate::sfx::take_requests();
                assert_eq!(heard.iter().filter(|id| **id == 0x288A).count(), 1, "{heard:x?}");
            }
        });
    }

    #[test]
    fn stroke_tap_uses_a_fresh_button_and_never_reverses_the_dive_clip() {
        use psx_pad::{ButtonState, PadState};
        for button in [crate::bind::A, crate::bind::B] {
            let pad = PadState { buttons: ButtonState::from_bits(button), ..PadState::NONE };
            let press = Input::from_pad(&pad, &PadState::NONE);
            let held = Input::from_pad(&pad, &pad);
            assert_eq!(stroke_rate(&press, 3 * ONE), 3 * ONE);
            assert_eq!(stroke_rate(&held, 3 * ONE), 3 * ONE / 2);
            assert_eq!(stroke_rate(&press, -2 * ONE), ONE);
            assert_eq!(stroke_rate(&held, 0), ONE);
        }
    }

    fn with_pool(check: impl FnOnce(&Col, &Skm, &Skm)) {
        let data = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
        let load = |chunk, path| {
            let p = std::env::var_os("OOT_TEST_PAK")
                .map(|root| std::path::PathBuf::from(root).join(format!("room_{chunk}.psxc")))
                .unwrap_or_else(|| data.join(path));
            std::fs::read(p).unwrap()
        };
        let scene = load(6, "scenes/spot04_scene.col");
        let col = Col::new(&scene).unwrap();
        let body = std::fs::read(std::env::var("OOT_CRAWL_SKM").unwrap()).unwrap();
        let body = Skm::new(&body).unwrap();
        let bank = load(262, "actors/clips_no_blocks.skm");
        let mut parts = [None; 2];
        let clips = if std::env::var_os("OOT_TEST_PAK").is_some() {
            assert_eq!(crate::chunk_bundle::parts(&bank, &mut parts), Some(2));
            assert!(crate::player::dive::bank_valid(&Skm::new(parts[1].unwrap()).unwrap()));
            Skm::new(parts[0].unwrap()).unwrap()
        } else { Skm::new(&bank).unwrap() };
        check(&col, &body, &clips);
    }

    #[test]
    fn targeted_swimming_preserves_facing_brakes_and_releases() {
        use crate::player::focus::{tests, FocusTick};
        use crate::player_focus_bank::Model;
        with_pool(|col, body, clips| {
            let (_, bank) = tests::actual_banks();
            for (x, y, expected) in [(60, 0, RIGHT_SWIM), (-60, 0, LEFT_SWIM),
                                     (0, -60, BACK_SWIM), (0, 60, SWIM)] {
                let mut link = Player::new([368, 0, -320], 0);
                link.action = Action::Fall;
                link.on_ground = false;
                link.vel_y = super::super::MIN_VEL_Y;
                let tick = |p: &mut Player, stick_x, stick_y, lock: bool| {
                    let input = Input { stick_x, stick_y, ..Input::default() };
                    let ledge = crate::player::LedgeTick { bank: Some(clips), bank_free: false, in_hand: false, leased: false };
                    let focus = lock.then(|| FocusTick { bank: &bank, input: tests::parallel(Model::Free) });
                    p.update_tick_focus_background(&input, 0, Some(col), body, None, None, None, None, focus, Some(ledge));
                };
                for _ in 0..58 { tick(&mut link, 0, 0, false); }
                assert_eq!(link.anim.anim, SWIM_WAIT);
                for _ in 0..6 { tick(&mut link, x, y, true); }
                assert_eq!(link.anim.anim, expected, "stick ({x},{y})");
                assert_eq!(link.shape_yaw, 0);
                assert!(link.strokes());
                if expected == SWIM {
                    link.speed_xz = 3 * ONE;
                    tick(&mut link, 0, -60, true);
                    assert_eq!(link.anim.anim, SWIM_WAIT);
                    assert!(link.speed_xz <= 2 * ONE && link.speed_xz > 0);
                    assert_eq!(link.yaw, 0);
                }
                tick(&mut link, 60, 0, false);
                assert_eq!(link.shape_yaw, -0x4000);
                assert_eq!(link.anim.anim, SWIM);
            }
        });
    }

    #[test]
    fn forest_stream_supports_swimming_with_the_gameplay_clip_bank() {
        with_pool(|col, body, clips| {
            let mut link = Player::new([368, 0, -320], 0);
            link.action = Action::Fall;
            link.water_room = 0;
            link.on_ground = false;
            link.vel_y = super::super::MIN_VEL_Y;
            assert_eq!(col.water_surface(368, -320, 0).unwrap().0, -12);
            let (mut tread, mut stroke) = (false, false);
            for n in 0..110 {
                let input = Input { stick_x: if n > 58 { 60 } else { 0 }, ..Input::default() };
                let ledge = crate::player::LedgeTick { bank: Some(clips), bank_free: false, in_hand: false, leased: false };
                link.update_tick_focus_background(&input, 0, Some(col), body, None, None, None, None, None, Some(ledge));
                if link.on_ground { link.end_air_move(); }
                tread |= link.is_swimming() && link.anim.anim == SWIM_WAIT;
                stroke |= link.is_swimming() && link.anim.anim == SWIM;
            }
            assert!(tread && stroke, "both swim clips must play before reaching the bank");
            assert!(!link.is_swimming() && link.on_ground);
            assert!(link.pos_units()[0] < 150 && link.water_depth() <= 0);
        });
    }
}
