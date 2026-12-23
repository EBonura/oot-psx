//! Child diving (`func_8083D12C`, `Player_Action_8084DC48`, `Player_Action_8084E1EC`): A while swimming sinks Link with
//! `swimer_swim_deep_start`, A held swims him down at 2 a tick to 120 under the surface (`D_80854784[0]`, no scale) or until he touches the
//! bottom, then he floats, turns and swims back up, and `swimer_swim_deep_end` brings him out of the dive once he is within 48 of the surface.
//!
//! The code is the Dive owner's (`scene_actors::dive`): its image is installed in the rooms whose bundle has the dive clips, which come with
//! that room's bundle as a bank of their own (`oot-extract --dive-bank`, [`DEEP_START`] and [`DEEP_END`]); the swim clips stay the universal
//! bank's. The whole dive is one [`Action::Swim`] with [`DIVING`] set in `av2` (the Player image's swim action leaves such a tick alone), so the
//! journeys still read the action number. Its state is packed into `av2`: the stage, the depth the ascent started at, `unk_6C2`.
//! `water_fx` draws the body pitch, the splashes and the bubbles and plays the sounds from what this leaves in `av2`.
use super::{swim, Action, Input, Player, ONE};
use crate::{fixed, skeleton::Skm};

/// `av2` bit of a dive tick (`PLAYER_STATE2_10`); the swim action leaves `av2` at 0 (wait), 1 (free) or 2 (targeting).
pub const DIVING: i32 = 1 << 30;
/// The pose's clip index of a dive bank clip: `anim` = `DIVE_CLIP | index` (main.rs poses from the dive bank).
pub const DIVE_CLIP: u8 = 0x80;
/// The dive bank's clips.
pub const DEEP_START: u8 = 0;
pub const DEEP_END: u8 = 1;
/// Stages: `av1` / `av2` of `Player_Action_8084DC48` (0/0 the start clip, 0/1 down, 1 floating, 2 up) and `Player_Action_8084E1EC` (the end clip).
const START: i32 = 0;
const DOWN: i32 = 1;
const FLOAT: i32 = 2;
const UP: i32 = 3;
const SURFACE: i32 = 4;
/// What [`Player::dive_stage`] says of the first and the last stage.
pub const STAGE_START: u8 = START as u8 + 1;
pub const STAGE_SURFACE: u8 = SURFACE as u8 + 1;
/// `D_80854784[CUR_UPG_VALUE(UPG_SCALE)]` with no scale: 120 units, Q8.
const MAX_DEPTH: i32 = 120 * 256;
/// The child's `ageProperties->unk_30` (48): the dive ends this close under the surface, Q8.
const END_DEPTH: i32 = 48 * 256;

/// The dive bank holds both clips.
#[inline(always)]
pub fn bank_valid(bank: &Skm) -> bool {
    bank.num_anims >= 2
}

#[inline(always)]
fn pack(stage: i32, depth: i32, pitch: i16) -> i32 {
    DIVING | stage << 24 | (depth & 0xFF) << 16 | i32::from(pitch as u16)
}

impl Player {
    /// A dive tick is running.
    #[inline(always)]
    pub fn diving(&self) -> bool {
        self.action == Action::Swim && self.av2 & DIVING != 0
    }

    /// The dive's stage from 1 ([`STAGE_START`] to [`STAGE_SURFACE`]), 0 when there is none.
    #[inline(always)]
    pub fn dive_stage(&self) -> u8 {
        if self.diving() { (self.av2 >> 24 & 0x3F) as u8 + 1 } else { 0 }
    }

    /// `unk_6C2` of the running dive.
    #[inline(always)]
    pub fn dive_pitch(&self) -> i16 {
        self.av2 as u16 as i16
    }

    /// `Player_UpdateInterface` in the water: 0 to dive, and while a dive goes down 1 to 3, the times 40 units it can still go.
    #[inline(always)]
    pub(super) fn dive_digit(&self) -> u8 {
        if matches!(self.dive_stage(), 0 | STAGE_SURFACE) {
            0
        } else {
            1 + ((MAX_DEPTH - self.water_depth) / (40 * 256)).clamp(0, 2) as u8
        }
    }

    /// `depthInWater`, Q8.
    #[inline(always)]
    pub fn water_depth(&self) -> i32 {
        self.water_depth
    }

    /// The swim stroke runs at the surface (`Player_Action_8084D84C`).
    #[inline(always)]
    pub fn strokes(&self) -> bool {
        self.action == Action::Swim && matches!(self.anim.anim, swim::SWIM..=swim::LEFT_SWIM) && !self.diving()
    }

    /// Link climbs out of the water (`swimer_swim_15step_up`).
    #[inline(always)]
    pub fn climbs_out(&self) -> bool {
        self.action == Action::LedgeStep && self.ledge_bank_pose && self.anim.anim == swim::STEP_UP
    }

    /// `func_8084AEEC` on any value: the stroke (frames 10 to 20 of the clip) moves it toward `target`, otherwise it decays.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
    #[optimize(size)]
    fn stroke_step(frame: i32, v: &mut i32, target: i32) {
        let phase = frame - 10 * ONE;
        let limit = 44 * ONE / 10;
        if *v > limit {
            *v = limit;
        }
        let (up, aim) = if phase > 0 && phase < 10 * ONE { (fixed::mul(phase, 6 * ONE), target) } else { (0, 0) };
        let down = fixed::mul(v.abs(), ONE / 50) + ONE / 20;
        fixed::asym_step_to(v, fixed::mul(aim, 8 * ONE / 10), up, down);
    }

    /// `Player_GetMovementSpeedAndYaw` in `SPEED_MODE_LINEAR` without lock-on (the Player image's `speed_and_yaw`, which this image cannot call).
    #[inline(always)]
    fn linear_speed_and_yaw(&self, cam_yaw: i16) -> (i32, i16) {
        if self.stick_mag == 0 {
            return (0, self.shape_yaw);
        }
        let inf = fixed::clamp(fixed::sin(self.floor_pitch), 0, 6 * ONE / 10);
        let speed = fixed::mul((self.stick_mag << 12) * 8 / 10, 14 * ONE / 100) - 8 * fixed::mul(inf, inf);
        (fixed::clamp(speed, 0, self.speed_cap), self.stick_angle.wrapping_add(cam_yaw))
    }

    /// `func_8084B158`: the clip runs at 1.0 with A or B pressed, else at `0.5 * rate`, never under 1.0.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
    #[optimize(size)]
    fn stroke_clip(&mut self, input: &Input, rate: i32) {
        self.anim.play_speed = swim::stroke_rate(input, rate);
        self.anim.update();
    }

    /// `func_8084DBC4`: half the stick's speed along the ground, `vy` toward `target`, both on the stroke.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
    #[optimize(size)]
    fn dive_strokes(&mut self, cam_yaw: i16, target: i32) {
        let (speed, yaw) = self.linear_speed_and_yaw(cam_yaw);
        let frame = self.anim.frame;
        Self::stroke_step(frame, &mut self.speed_xz, speed / 2);
        Self::stroke_step(frame, &mut self.vel_y, target);
        fixed::scaled_step_to_s(&mut self.yaw, yaw, 1600);
    }

    /// One dive tick, before the Player tick (which integrates and collides; its swim action skips a [`DIVING`] tick). `dive` is the room's dive
    /// bank, `bank` the universal clip bank. Starts the dive on A when Link swims at the surface.
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn dive_tick(&mut self, input: &Input, cam_yaw: i16, dive: &Skm, bank: &Skm) {
        if !self.swimming || self.action != Action::Swim || !bank_valid(dive) || !Self::has_swim_clips(bank) {
            return;
        }
        if self.av2 & DIVING == 0 {
            // func_8083D12C from the swim actions, after their action handlers: a ledge Link can climb out onto takes A first.
            let climb_out = self.ledge_type >= 2 && self.ledge_height < 47 * 256 && self.water_depth < 50 * 256;
            if input.a_press && !climb_out {
                self.anim.play_once(dive, DEEP_START);
                self.anim.anim = DIVE_CLIP | DEEP_START;
                self.vel_y = 0;
                self.av2 = pack(START, 0, 0);
            }
            return;
        }
        let stage = self.av2 >> 24 & 0x3F;
        let depth = self.av2 >> 16 & 0xFF;
        let mut pitch = self.av2 as u16 as i16;
        // Player_UpdateCommon steps unk_6C2 back toward 0 every tick.
        fixed::scaled_step_to_s(&mut pitch, 0, 400);
        self.gravity = 0;
        self.shape_follows_yaw = true;
        let mut next = stage;
        let mut start_depth = depth;
        // func_8084B000 in the floating stage and in Player_Action_8084E1EC.
        if stage == FLOAT || stage == SURFACE {
            self.buoyancy();
        }
        match stage {
            START => {
                let before = self.anim.frame;
                let done = self.anim.update();
                if done || (self.anim.frame >= 22 * ONE && !input.a_held) {
                    // func_8083D330
                    self.anim.play_loop(bank, swim::SWIM);
                    pitch = 16000;
                    next = DOWN;
                } else if before < 20 * ONE && self.anim.frame >= 20 * ONE {
                    // LinkAnimation_OnFrame(20)
                    self.vel_y = -2 * ONE;
                }
                fixed::step_to(&mut self.speed_xz, 0, 8 * ONE);
            }
            DOWN => {
                let rate = self.vel_y;
                self.stroke_clip(input, rate);
                pitch = 16000;
                if input.a_held && !self.on_ground && self.water_depth < MAX_DEPTH {
                    self.dive_strokes(cam_yaw, -2 * ONE);
                } else {
                    next = FLOAT;
                    self.anim.play_loop(bank, swim::SWIM_WAIT);
                }
            }
            FLOAT => {
                self.anim.update();
                if pitch < 10000 {
                    next = UP;
                    start_depth = (self.water_depth >> 8).clamp(0, 255);
                    self.anim.play_loop(bank, swim::SWIM);
                }
            }
            UP => {
                if self.vel_y > 0 && self.water_depth < END_DEPTH {
                    // func_8083D12C's way out of the dive: Player_Action_8084E1EC with swimer_swim_deep_end.
                    self.anim.play_once(dive, DEEP_END);
                    self.anim.anim = DIVE_CLIP | DEEP_END;
                    next = SURFACE;
                } else {
                    let rise = (start_depth * ONE * 18 / 1000 + 4 * ONE).min(8 * ONE);
                    let rate = self.vel_y.abs();
                    self.stroke_clip(input, rate);
                    fixed::scaled_step_to_s(&mut pitch, -10000, 800);
                    self.dive_strokes(cam_yaw, rise);
                }
            }
            _ => {
                // Player_Action_8084E1EC
                let done = self.anim.update();
                let frame = self.anim.frame;
                Self::stroke_step(frame, &mut self.speed_xz, 0);
                if done {
                    // func_80838F18: back to treading water.
                    self.av2 = 0;
                    self.anim.play_loop(bank, swim::SWIM_WAIT);
                    return;
                }
            }
        }
        self.av2 = pack(next, start_depth, pitch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bank(var: &str) -> Vec<u8> {
        std::fs::read(std::env::var(var).expect(var)).expect("cooked bank")
    }

    #[test]
    fn the_lower_deku_pool_allows_surfacing_then_diving_after_the_web_drop() {
        let _counter = crate::water_fx::TEST_COUNTER.lock().unwrap();
        let data = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
        let scene = std::fs::read(data.join("scenes/ydan_scene.col")).unwrap();
        let col = crate::collision::Col::new(&scene).unwrap();
        let (body, dive, clips) = (bank("OOT_CRAWL_SKM"), bank("OOT_DIVE_BANK"), bank("OOT_CLIP_BANK"));
        let (body, dive, clips) = (Skm::new(&body).unwrap(), Skm::new(&dive).unwrap(), Skm::new(&clips).unwrap());
        let mut link = Player::new([-635, -1154, -18], 0);
        link.action = Action::Fall;
        link.water_room = 9;
        link.vel_y = crate::player::MIN_VEL_Y;
        link.on_ground = false;
        let tick = |link: &mut Player, press: bool, held: bool| {
            let input = Input { a_press: press, a_held: held, ..Input::default() };
            if link.is_swimming() { link.dive_tick(&input, 0, &dive, &clips); }
            let ledge = crate::player::LedgeTick { bank: Some(&clips), bank_free: false, in_hand: false, leased: false };
            link.update_tick_focus_background(&input, 0, Some(&col), &body, None, None, None, None, None, Some(ledge));
            if link.on_ground { link.end_air_move(); }
            let mut pose = crate::skeleton::Pose::new();
            crate::water_fx::pitch_pose(link, &mut pose);
            crate::water_fx::run(link, &pose, false, col.water_boxes());
            link.a_label
        };
        // SAFETY: the tests run one at a time.
        let spawned = |shift: u32| unsafe { crate::water_fx::OOT_WATER_FX >> shift & 0xFF };
        crate::water_fx::reset();
        crate::sfx::take_requests();
        let mut bottom = false;
        for _ in 0..120 {
            tick(&mut link, false, false);
            bottom |= link.pos_units()[1] == -1960;
        }
        assert!(bottom && link.is_swimming());
        let heard = crate::sfx::take_requests();
        assert_eq!(heard.iter().filter(|id| **id == 0x2889).count(), 1, "one splash sound going in: {heard:x?}");
        assert!(spawned(0) >= 2, "the tall splash throws a second one");
        assert!(spawned(16) > 4, "bubbles under water");
        assert!(spawned(8) >= 1, "ripples round the swimmer");
        assert_eq!(link.a_label, crate::player::label::DIVE);
        assert!(link.pos_units()[1] >= -1935, "pinned after the fall at {:?}", link.pos_units());
        let mut descended = false;
        let mut digits = Vec::new();
        for frame in 0..160 {
            let label = tick(&mut link, frame == 0, !descended);
            if digits.last() != Some(&label) { digits.push(label); }
            descended |= link.diving() && link.pos_units()[1] <= -1950;
        }
        assert!(descended && !link.diving());
        assert_eq!(digits, [18, 17, 15], "3 and 2 going down (released with 40 units left), then Dive again");
        let heard = crate::sfx::take_requests();
        assert_eq!(heard.iter().copied().filter(|id| matches!(id, 0x0864 | 0x0863)).collect::<Vec<_>>(), [0x0864, 0x0863], "{heard:x?}");
        assert!(link.pos_units()[1] >= -1935, "pinned after the dive at {:?}", link.pos_units());
    }

    #[test]
    fn the_grounded_sword_update_does_not_pin_a_swimmer_to_the_pool_floor() {
        let mut link = Player::new([-635, -1960, -18], 0);
        link.action = Action::Swim;
        link.swimming = true;
        link.on_ground = true;
        link.water_depth = 70 * 256;
        link.vel_y = 0;
        link.buoyancy();
        // The sword owner finishes the tick after the player computes buoyancy.
        link.end_air_move();
        assert_eq!(link.gravity, 0);
        assert!(link.vel_y + link.gravity > 0);
        link.swimming = false;
        link.action = Action::Idle;
        link.end_air_move();
        assert!(link.gravity < 0);
    }

    /// Link at the surface of a deep pool (floor 200 down) presses A and holds it: he sinks, swims down to 120 under the surface, floats,
    /// swims back up and leaves the dive within 48 of the surface, back to treading water.
    #[test]
    fn dive_down_to_120_and_back() {
        let (dive, clips) = (bank("OOT_DIVE_BANK"), bank("OOT_CLIP_BANK"));
        let (dive, clips) = (Skm::new(&dive).unwrap(), Skm::new(&clips).unwrap());
        let mut link = Player::new([0; 3], 0);
        let surface = 0i32;
        link.pos = [0, (surface - 30) * 256, 0];
        link.swimming = true;
        link.action = Action::Swim;
        link.av2 = 0;
        // The dive owner runs before the surface action. Square can accelerate a stroke without
        // starting a dive. Cross still enters the dive, even when both buttons are tapped together.
        let stroke = Input { b_press: true, ..Input::default() };
        link.dive_tick(&stroke, 0, &dive, &clips);
        assert!(!link.diving());
        let (mut deepest, mut ticks, mut dived) = (0i32, 0, false);
        for tick in 0..400 {
            link.water_depth = surface * 256 - link.pos[1];
            let input = Input { a_press: tick == 0, b_press: tick == 0, a_held: tick < 120, ..Input::default() };
            link.dive_tick(&input, 0, &dive, &clips);
            dived |= link.diving();
            // The Player tick's integration (Q12 velocity onto the Q8 position) and the pool's floor 200 down.
            link.pos[1] += link.vel_y >> 4;
            link.on_ground = link.pos[1] <= -200 * 256;
            if link.on_ground {
                link.pos[1] = -200 * 256;
            }
            deepest = deepest.max(link.water_depth);
            ticks = tick;
            if dived && !link.diving() {
                break;
            }
        }
        eprintln!("dive: {ticks} ticks, deepest {}", deepest / 256);
        assert!(dived, "A starts the dive");
        assert!(!link.diving(), "the dive ends (after {ticks} ticks)");
        assert_eq!(link.av2, 0);
        assert!(deepest >= 110 * 256 && deepest <= 125 * 256, "deepest {}", deepest / 256);
        assert!(link.water_depth < END_DEPTH + 8 * 256, "ends near the surface: {}", link.water_depth / 256);
    }

    /// func_8083D53C asks the action every update: Link standing on the bottom of room 5's pool, 115 units under the surface, with the
    /// swimming flag still set from the knockdown that threw him in (the run he got up into), goes back to treading water.
    #[test]
    fn deep_water_takes_a_run_on_the_bottom_back_to_the_tread() {
        let (body, clips) = (bank("OOT_CRAWL_SKM"), bank("OOT_CLIP_BANK"));
        let (body, clips) = (Skm::new(&body).unwrap(), Skm::new(&clips).unwrap());
        let mut link = Player::new([-1102, -1020, 1044], 0);
        link.swimming = true;
        link.action = Action::Run;
        link.on_ground = true;
        link.water_depth = 115 * 256;
        assert!(link.water_step(&body, Some(&clips)));
        assert!(link.action == Action::Swim && link.swimming);
        assert!(!link.water_step(&body, Some(&clips)), "already treading");
        // A talk keeps its action (Player_InBlockingCsMode skips the check).
        link.action = Action::Talk;
        assert!(!link.water_step(&body, Some(&clips)) && link.action == Action::Talk);
    }
}
