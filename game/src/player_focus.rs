//! Original Player focused numeric state. Target geometry is copied from an
//! admitted original angular producer; no Camera pointer/math crosses leases.
use psx_math::Wide;
use crate::{
    dyna_owners::ActorOwner,
    fixed,
    nf::{S, W},
    player_focus_bank::{FrameSource, Group, Model},
    skeleton::{LimbOverride, Pose, Skm},
};
#[derive(Clone, Copy)]
pub struct FocusTarget {
    pub owner: ActorOwner,
    pub focus: [W; 3],
}
#[derive(Clone, Copy)]
pub struct Angles {
    pub yaw: i16,
    pub pitch: i16,
}
#[derive(Clone, Copy)]
pub struct FocusInput {
    pub target: Option<FocusTarget>,
    pub friendly: bool,
    pub parallel: bool,
    pub parallel_yaw: i16,
    pub reticle_spin: u16,
    pub rotation_blocked: bool,
    pub model: Model,
}
impl FocusInput {
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    pub fn active(self) -> bool {
        self.target.is_some() || self.parallel
    }
}
pub struct FocusTick<'a> {
    pub input: FocusInput,
    pub bank: &'a Skm<'a>,
}
/// Original Player_ScaledStepBinangClamped, z_player3797. Constraint wrapping
/// precedes scaled step, then overflow clamp returns the discarded remainder.
#[inline(always)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
pub fn clamped_step(
    value: &mut i16,
    target: i16,
    step: i16,
    range: i16,
    mid: i16,
    mid_range: i16,
) -> i16 {
    let diff = mid.wrapping_sub(*value);
    let clipped = diff.clamp(-mid_range, mid_range);
    *value = value.wrapping_add(diff.wrapping_sub(clipped));
    fixed::scaled_step_to_s(value, target, step);
    let before = *value;
    *value = (*value).clamp(-range, range);
    before.wrapping_sub(*value)
}
#[inline(always)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
fn smooth(value: &mut i16, target: i16) {
    let diff = target.wrapping_sub(*value);
    let step = (diff / 4).clamp(-10000, 10000);
    *value = value.wrapping_add(step);
}
/// `Math_ScaledStepToS` once for the resident lean and decay (inlined it is a third of each).
#[inline(never)]
#[optimize(size)]
fn step_s(value: &mut i16, target: i16, step: i16) {
    fixed::scaled_step_to_s(value, target, step);
}
#[derive(Clone, Copy)]
pub struct Head {
    pub focus_yaw: i16,
    pub focus_pitch: i16,
    pub head: [i16; 3],
    pub upper: [i16; 3],
    /// The run leaned into its turn this tick ([`Head::lean`]): the next decay is the lean's, already done.
    pub lean: bool,
}
impl Head {
    pub const fn new() -> Self {
        Self {
            focus_yaw: 0,
            focus_pitch: 0,
            head: [0; 3],
            upper: [0; 3],
            lean: false,
        }
    }
    /// `func_8083DDC8` in the run (Player_Action_80842180), faster than 5 units a frame and not Z-targeting: the upper body pitches
    /// forward toward speed * 200 (step 900) with the head held back by half of it, and head and upper body roll into the turn
    /// toward -(yaw - shape yaw) * speed * 0.1 (steps 300 and 200), each within 4000. `speed_xz` is Q12. Resident: the Player image
    /// only calls it.
    #[inline(never)]
    #[optimize(size)]
    pub fn lean(&mut self, speed_xz: i32, turn: i16) {
        let pitch = (speed_xz * 200 / 4096).clamp(-4000, 4000) as i16;
        let roll = (-(i32::from(turn) * speed_xz / 40960)).clamp(-4000, 4000) as i16;
        step_s(&mut self.upper[0], pitch, 900);
        self.head[0] = -(self.upper[0] / 2);
        step_s(&mut self.head[2], roll, 300);
        step_s(&mut self.upper[2], roll, 200);
        self.lean = true;
    }
    /// `func_8083DC54`'s way back to rest. Resident (it left the PlayerAction image to make room for the lean's call).
    #[inline(never)]
    #[optimize(size)]
    fn decay(&mut self, shape_yaw: i16) {
        if core::mem::take(&mut self.lean) {
            return;
        }
        let zero = |value: &mut i16| {
            let step = (i32::from(*value).abs() / 10) as i16;
            step_s(value, 0, step.clamp(400, 4000));
        };
        let mut relative = self.focus_yaw.wrapping_sub(shape_yaw);
        zero(&mut relative);
        self.focus_yaw = shape_yaw.wrapping_add(relative);
        zero(&mut self.focus_pitch);
        for angle in &mut self.head {
            zero(angle);
        }
        for angle in &mut self.upper {
            zero(angle);
        }
    }
    /// func_8083DB98 +func_80836AB8. arg1 corresponds to original armed/aimed
    /// upper-body action, never guessed from target hostility alone.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn follow(&mut self, target: Angles, shape_yaw: i16, aimed: bool) -> i16 {
        smooth(&mut self.focus_yaw, target.yaw);
        smooth(&mut self.focus_pitch, target.pitch);
        if aimed {
            self.upper[0] = self.focus_pitch;
            return self.focus_yaw;
        }
        let remainder = clamped_step(
            &mut self.head[0],
            self.focus_pitch,
            600,
            10000,
            self.focus_pitch,
            0,
        );
        clamped_step(
            &mut self.upper[0],
            remainder,
            200,
            4000,
            self.head[0],
            10000,
        );
        let mut target_upper = self.focus_yaw.wrapping_sub(shape_yaw);
        clamped_step(&mut target_upper, 0, 200, 24000, self.upper[1], 8000);
        let yaw = self.focus_yaw.wrapping_sub(target_upper);
        clamped_step(
            &mut self.head[1],
            target_upper.wrapping_sub(self.upper[1]),
            200,
            8000,
            target_upper,
            8000,
        );
        clamped_step(
            &mut self.upper[1],
            target_upper,
            200,
            8000,
            self.head[1],
            8000,
        );
        yaw
    }
}
/// z_player_lib HEAD override and UPPER pre-Y/X/Z matrix, not additive Euler
/// replacement for the torso. All transforms use the same complete body pose.
#[cfg_attr(all(target_arch = "mips", not(feature = "moving-guard")), link_section = ".overlay.oot_player_action.text")]
#[cfg_attr(feature = "moving-guard", inline(never))]
pub fn consume_pose(
    model: &Skm,
    joints: &[i16; 66],
    head: &Head,
    root: &psx_gte::math::Mat3I16,
    pose: &mut Pose,
) -> bool {
    if model.num_limbs != 21 {
        return false;
    }
    let mut joints = *joints;
    let at = 33;
    joints[at] = joints[at].wrapping_add(head.head[2]);
    joints[at + 1] = joints[at + 1].wrapping_sub(head.head[1]);
    joints[at + 2] = joints[at + 2].wrapping_add(head.head[0]);
    let rotation = crate::skeleton::euler_yxz((head.upper[0], head.upper[1], head.upper[2]));
    pose.compute_joint_table_overrides(
        model,
        &joints,
        root,
        &[LimbOverride {
            limb: 9,
            rotation,
            translation: [0; 3],
        }],
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FocusAction {
    Idle,
    Turn,
    Release,
    Forward,
    SideSlow,
    Side,
    Back,
    BackBrake,
    BackBrakeEnd,
    AnchorBack,
    AnchorBrake,
}
#[derive(Clone, Copy)]
enum Source {
    Body(u8),
    Focus(u8),
}
pub struct State {
    pub active: bool,
    pub head_active: bool,
    pub(crate) was_hostile: bool,
    pub action: FocusAction,
    pub head: Head,
    source: Source,
    frame: S,
    speed: S,
    length: S,
    looping: bool,
    cycle: S,
    /// A foot came down in the last [`State::cycle`] step (read once with [`State::take_step`]).
    step: bool,
    blend: S,
    blend_target: S,
    back_blend: S,
    morph_weight: S,
    morph: [i16; 66],
    pub joints: [i16; 66],
    /// The upper action's clip frame (`upperSkelAnime.jointTable`) while an item change plays: [`Player::set_upper_clip`].
    upper: [i16; 66],
    /// 0 none; 1 `sUpperBodyLimbCopyMap` (joint 10 on); 2 the whole table (the standing wait clip, no speed).
    pub upper_live: u8,
}
impl State {
    // Stance selection never mutates the active lower animation.
    #[cfg(any(not(target_arch = "mips"), feature = "moving-guard"))]
    pub(crate) fn guard_stance(&self) -> (bool, bool) {
        let left = self.blend >= S::ratio(5,10);
        let idle_clip = matches!(self.source, Source::Body(super::ANIM_IDLE));
        (left, idle_clip)
    }
    pub const fn new() -> Self {
        Self {
            active: false,
            head_active: false,
            was_hostile: false,
            action: FocusAction::Idle,
            head: Head::new(),
            source: Source::Body(0),
            frame: S::int(0),
            speed: S::int(1),
            length: S::int(1),
            looping: false,
            cycle: S::int(0),
            step: false,
            blend: S::int(0),
            blend_target: S::int(0),
            back_blend: S::int(0),
            morph_weight: S::int(0),
            morph: [0; 66],
            joints: [0; 66],
            upper: [0; 66],
            upper_live: 0,
        }
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn sample(source: Source, frame: S, body: &Skm, focus: &Skm) -> Option<[i16; 66]> {
        let (bank, clip) = match source {
            Source::Body(n) => (body, n),
            Source::Focus(n) => (focus, n),
        };
        bank.frame(clip as usize, frame.trunc() as usize)?.try_into().ok()
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn source(group: Group, model: Model) -> Source {
        match crate::player_focus_bank::group(group, model) {
            FrameSource::BodyTurn => Source::Body(super::ANIM_TURN),
            FrameSource::Focus(n) => Source::Focus(n),
        }
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn change(
        &mut self,
        source: Source,
        speed: S,
        looping: bool,
        morph: bool,
        body: &Skm,
        focus: &Skm,
    ) -> Option<()> {
        let (bank, clip) = match source {
            Source::Body(n) => (body, n),
            Source::Focus(n) => (focus, n),
        };
        self.length = S::int(bank.anims().get(clip as usize)?.frame_count as i32);
        self.morph = self.joints;
        self.morph_weight = if morph { S::int(1) } else { S::int(0) };
        self.source = source;
        self.speed = speed;
        self.frame = S::int(0);
        self.looping = looping;
        self.load(body, focus)?;
        Some(())
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn interpolate(out: &mut [i16; 66], other: &[i16; 66], weight: S) {
        for i in 0..66 {
            out[i] = out[i].wrapping_add(((i32::from(other[i].wrapping_sub(out[i])) * weight.0) / 4096) as i16);
        }
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn load(&mut self, body: &Skm, focus: &Skm) -> Option<()> {
        self.joints = Self::sample(self.source, self.frame, body, focus)?;
        if self.morph_weight > S::int(0) {
            self.morph_weight = (self.morph_weight - S::ratio(25,100)).max(S::int(0));
            Self::interpolate(&mut self.joints, &self.morph, self.morph_weight);
        }
        Some(())
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn advance(&mut self, body: &Skm, focus: &Skm) -> Option<bool> {
        let end = self.length - S::int(1);
        let done = !self.looping && self.frame == end;
        if !done {
            self.frame += self.speed * S::ratio(15,10);
            if !self.looping && self.frame > end {
                self.frame = end;
            } else if self.frame >= self.length {
                self.frame -= self.length;
            } else if self.frame < S::int(0) {
                self.frame += self.length;
            }
        }
        self.load(body, focus)?;
        Some(done)
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn cycle(&mut self, speed: S) {
        let step = (speed * S::ratio(15,10)).clamp(-S::ratio(725,100), S::ratio(725,100));
        let before = self.cycle;
        self.cycle += step;
        if self.cycle < S::int(0) {
            self.cycle += S::int(29);
        } else if self.cycle >= S::int(29) {
            self.cycle -= S::int(29);
        }
        // The same foot-down frames as the free walk (3 and 17 of 29): the footstep sound.
        if crate::fixed::foot_down(before.0, self.cycle.0, step.0) {
            self.step = true;
        }
    }
    /// Whether a foot came down since the last call (clears the flag).
    pub fn take_step(&mut self) -> bool {
        core::mem::take(&mut self.step)
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn side_blend(&mut self, speed: S, yaw: i16, shape: i16) {
        if speed > S::int(0) {
            self.blend_target = if yaw.wrapping_sub(shape) < 0 {
                S::int(0)
            } else {
                S::int(1)
            };
        }
        step_float(&mut self.blend, self.blend_target, S::ratio(3,10));
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn wait(&mut self, input: FocusInput, body: &Skm, focus: &Skm, entry: bool) -> Option<()> {
        self.action = FocusAction::Idle;
        let hostile = input.target.is_some() && !input.friendly;
        let source = if hostile {
            Self::source(
                if entry {
                    Group::WaitToWaitR
                } else if self.blend < S::ratio(5,10) {
                    Group::WaitR
                } else {
                    Group::WaitL
                },
                input.model,
            )
        } else {
            Source::Body(super::ANIM_IDLE)
        };
        self.change(
            source,
            S::int(1),
            !entry && hostile,
            entry || !hostile,
            body,
            focus,
        )
    }
}
#[inline(always)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
fn step_float(value: &mut S, target: S, step: S) -> bool {
    if *value < target {
        *value = (*value + step).min(target);
    } else {
        *value = (*value - step).max(target);
    }
    *value == target
}
#[inline(always)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
fn asym(value: &mut S, target: S, increase: S, decrease: S) {
    let step = if *value < target { increase } else { decrease };
    step_float(value, target, step);
}
/// func_8083FC68 uses native squared angle thresholds, not quadrant guesses.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
pub fn hostile_direction(speed: S, yaw: i16, shape: i16) -> i8 {
    // t = |yaw - shape| / 32768. Both thresholds are compared exactly, as integers:
    //   speed > t^2 * 50 + 6      <=>  speed*2^30 > abs^2*50*4096 + 6*4096*2^30
    //   speed > (1 - t) * 10 + 6.8
    let abs = i32::from(yaw.wrapping_sub(shape)).abs();
    let q12 = speed.0;
    if Wide::of(q12).shl_by(18) > Wide::mul(abs, abs).times(50).add_w(Wide::of(6 * 4096).shl_by(18)) {
        1
    } else if Wide::mul(q12, 32768 * 5) > Wide::mul(32768 - abs, 10 * 4096 * 5).add_w(Wide::mul(34 * 4096, 32768)) {
        -1
    } else {
        0
    }
}
/// func_8083FD78 for ordinary free/one-hand focus. Armed aimed/bow/boomerang
/// strafe restriction remains explicit in input; those require their own clips.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
#[inline(never)]
pub fn direction(input: FocusInput, speed: S, yaw: i16, shape: i16) -> i8 {
    if input.target.is_some() {
        hostile_direction(speed, yaw, shape)
    } else {
        let diff = yaw.wrapping_sub(input.parallel_yaw);
        let absolute = i32::from(diff).abs() as u16;
        if speed != S::int(0) && absolute < 6000 {
            1
        } else if Wide::mul(speed.0, 32767) > Wide::mul(crate::nf::sin_q15((0x4000 - (absolute >> 1)) as i16), 200 * 4096) {
            -1
        } else {
            0
        }
    }
}

#[derive(Clone, Copy)]
pub enum LowerEligibility {
    Ground,
    Talk,
    Swim,
    Other,
}
#[derive(Clone, Copy)]
pub enum LowerTransition {
    Keep,
    SetupIdle,
    SetupRun,
    Swim(u8),
}
#[derive(Clone, Copy)]
pub struct Motion {
    pub speed_q12: i32,
    pub yaw: i16,
    pub shape_yaw: i16,
    pub shape_follows: bool,
    pub turn_rate: i16,
}
#[derive(Clone, Copy)]
pub struct Request {
    pub input: FocusInput,
    pub angles: Option<Angles>,
    pub eligibility: LowerEligibility,
    pub body_clip: u8,
    pub body_frame_q12: u32,
    pub stick_mag: i32,
    pub linear: (i32, i16, bool),
    pub curved: (i32, i16, bool),
    pub entry_decelerated_speed: i32,
}
#[derive(Clone, Copy)]
pub struct Outcome {
    pub handled: bool,
    pub transition: LowerTransition,
    pub lower_running: Option<bool>,
}
struct Context<'a> {
    focus: &'a mut State,
    request: Request,
    action: LowerEligibility,
    speed_xz: i32,
    yaw: i16,
    shape_yaw: i16,
    shape_follows_yaw: bool,
    turn_rate: i16,
    stick_mag: i32,
    transition: LowerTransition,
    lower_running: Option<bool>,
}
impl Context<'_> {
    #[inline(always)]
    fn setup_run(&mut self, _: &Skm) {
        self.transition = LowerTransition::SetupRun;
    }
    #[inline(always)]
    fn setup_idle(&mut self, _: &Skm) {
        self.transition = LowerTransition::SetupIdle;
        self.yaw = self.shape_yaw;
    }
    #[inline(always)]
    fn setup_run_facing(&mut self, yaw: i16, _: &Skm) {
        self.yaw = yaw;
        self.shape_yaw = yaw;
        self.transition = LowerTransition::SetupRun;
    }
    #[inline(always)]
    fn decelerate_to_zero(&mut self) {
        self.speed_xz = self.request.entry_decelerated_speed;
    }
    #[inline(always)]
    fn speed_and_yaw(&self, mode: super::SpeedMode, _: i16) -> (i32, i16, bool) {
        match mode {
            super::SpeedMode::Linear => self.request.linear,
            super::SpeedMode::Curved => self.request.curved,
        }
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    fn action(&mut self, tick: &FocusTick<'_>, body: &Skm, cam_input_yaw: i16) -> Option<bool> {
        let input = tick.input;
        let bank = tick.bank;
        if bank.num_limbs != 21 || bank.num_anims as usize != crate::player_focus_bank::CLIPS {
            return None;
        }
        let active=input.active();
        if !active || matches!(self.action,LowerEligibility::Other) {
            self.focus.head.decay(self.shape_yaw);
            self.focus.head_active = !active && self
                .focus
                .head
                .head
                .iter()
                .chain(self.focus.head.upper.iter())
                .any(|v| *v != 0);
            // Player_Action_808407CC only releases into idle/run if the
            // handler list did not already accept Talk, Sword or another action.
            if !self.focus.active || !matches!(self.action,LowerEligibility::Ground) {
                self.focus.active = false;
                return Some(false);
            }
            if self.focus.action != FocusAction::Release {
                if self.speed_xz != 0 {
                    self.focus.active = false;
                    self.setup_run(body);
                    return Some(false);
                }
                if !self.focus.was_hostile {
                    // Player_Action_808407CC with the friendly lock and Z both gone: Player_Action_Idle at once (no release clip).
                    self.focus.active = false;
                    self.setup_idle(body);
                    return Some(true);
                }
                self.focus.action = FocusAction::Release;
                let source = if self.focus.was_hostile {
                    State::source(
                        if self.focus.blend < S::ratio(5,10) {
                            Group::WaitRToWait
                        } else {
                            Group::WaitLToWait
                        },
                        input.model,
                    )
                } else {
                    Source::Body(super::ANIM_IDLE)
                };
                self.focus
                    .change(source, S::int(1), false, !self.focus.was_hostile, body, bank)?;
                return Some(true);
            }
            if self.focus.advance(body, bank)? {
                self.focus.active = false;
                self.setup_idle(body);
                return Some(false);
            }
            // The wait-to-wait clip plays under Player_Action_Idle, whose stick starts the run (func_8083C8DC).
            if self.request.curved.0 != 0 {
                self.focus.active = false;
                self.setup_run_facing(self.request.curved.1, body);
                return Some(true);
            }
            return Some(true);
        }
        let angles = self.request.angles;
        if let Some(target) = angles {
            let yaw = self.focus.head.follow(target, self.shape_yaw, false);
            // Player_Action_Talk: `this->yaw = this->actor.shape.rot.y = func_8083DB98(this, false)` while it has a focus actor.
            if matches!(self.action, LowerEligibility::Talk) {
                self.shape_yaw = yaw;
                self.yaw = yaw;
            }
        }

        self.focus.head_active = input.target.is_some();
        if matches!(self.action, LowerEligibility::Swim) {
            use super::swim::*;
            // func_8084D980 uses the same direction test as ground targeting.
            self.shape_yaw = angles.map_or(input.parallel_yaw, |target| target.yaw);
            let (speed, yaw, _) = self.request.linear;
            self.transition = LowerTransition::Swim(match direction(input, S(speed), yaw, self.shape_yaw) {
                1 => SWIM,
                -1 => BACK_SWIM,
                _ if self.shape_yaw.wrapping_sub(yaw) > 0 => RIGHT_SWIM,
                _ => LEFT_SWIM,
            });
        }
        if !matches!(self.action, LowerEligibility::Ground) {
            self.focus.active = false;
            return Some(false);
        }
        let hostile = input.target.is_some() && !input.friendly;
        let entering = !self.focus.active || self.focus.was_hostile != hostile;
        self.focus.was_hostile = hostile;
        if entering {
            self.focus.joints = State::sample(
                Source::Body(self.request.body_clip),
                S(self.request.body_frame_q12 as i32),
                body,
                bank,
            )?;
            self.focus.active = true;
            self.focus.wait(input, body, bank, true)?;
            self.yaw = self.shape_yaw;
            // SetupAction from Idle returns immediately; do not advance the
            // newly selected entry animation in that same gameplay update.
            self.shape_follows_yaw = false;
            self.decelerate_to_zero();
            if !input.rotation_blocked {
                if let Some(target) = angles.filter(|_| input.reticle_spin != 0) {
                    fixed::scaled_step_to_s(&mut self.shape_yaw, target.yaw, 4000);
                } else if input.parallel {
                    fixed::scaled_step_to_s(&mut self.shape_yaw, input.parallel_yaw, 4000);
                }
            }
            return Some(true);
        }
        let (target_speed, mut target_yaw, _) =
            self.speed_and_yaw(super::SpeedMode::Linear, cam_input_yaw);
        // Native GetMovement adds the actual copied camera input yaw only for non-neutral input.
        if self.stick_mag == 0 {
            target_yaw = if let Some(target) =
                angles.filter(|_| input.reticle_spin != 0 && !input.rotation_blocked)
            {
                target.yaw
            } else if input.parallel {
                input.parallel_yaw
            } else {
                self.shape_yaw
            };
        }
        let mut speed = S(self.speed_xz);
        let requested = S(target_speed);
        let class = direction(input, requested, target_yaw, self.shape_yaw);
        let friendly = input.friendly || input.parallel;
        if self.focus.action == FocusAction::SideSlow {
            let sign = if self.yaw.wrapping_sub(self.shape_yaw) >= 0 {
                S::int(1)
            } else {
                -S::int(1)
            };
            self.focus.speed = sign * speed * S::ratio(13,10);
        }
        let done = self.focus.advance(body, bank)?;
        // Player_Action_8084227C sets PLAYER_STATE2_5, the standing action that starts it does not.
        let running = self.focus.action == FocusAction::Forward;
        match self.focus.action {
            FocusAction::Idle => {
                step_float(&mut speed, S::int(0), S::int(8));
                if class > 0 {
                    self.focus.action = FocusAction::Forward;
                    self.focus.cycle = S::int(0);
                    self.focus.back_blend = S::int(0);
                    self.focus.morph = self.focus.joints;
                    self.setup_run_facing(target_yaw, body);
                } else if class < 0 {
                    self.yaw = target_yaw;
                    if friendly {
                        self.focus.action = FocusAction::Back;
                        self.focus.cycle = S::int(0);
                        self.focus.back_blend = S::int(0);
                    } else {
                        self.focus.action = FocusAction::AnchorBack;
                        self.focus.change(
                            Source::Focus(crate::player_focus_bank::ANCHOR_BACK_WALK),
                            S::ratio(22,10),
                            false,
                            true,
                            body,
                            bank,
                        )?;
                        speed = S::int(8);
                    }
                } else if requested > if friendly { S::ratio(49,10) } else { S::int(4) } {
                    self.focus.action = FocusAction::Side;
                    self.focus.cycle = S::int(0);
                    self.focus.change(
                        State::source(Group::SideWalkR, input.model),
                        S::int(1),
                        true,
                        true,
                        body,
                        bank,
                    )?;
                } else if friendly && requested != S::int(0) {
                    self.focus.action = FocusAction::SideSlow;
                    self.focus.change(
                        State::source(Group::SideWalk, input.model),
                        S::int(1),
                        true,
                        true,
                        body,
                        bank,
                    )?;
                } else if friendly {
                    if done {
                        self.focus.change(
                            Source::Body(super::ANIM_IDLE),
                            S::int(1),
                            false,
                            false,
                            body,
                            bank,
                        )?;
                    }
                    let angle = target_yaw.wrapping_sub(self.shape_yaw);
                    if i32::from(angle).abs() > 800 {
                        self.yaw = target_yaw;
                        self.turn_rate = 1200;
                        self.focus.action = FocusAction::Turn;
                        self.focus.change(
                            State::source(Group::Turn, input.model),
                            S::int(1),
                            true,
                            true,
                            body,
                            bank,
                        )?;
                    }
                } else {
                    if done {
                        self.focus.wait(input, body, bank, false)?;
                    }
                    self.focus.cycle(speed * S::ratio(3,10) + S::int(1));
                    self.focus.side_blend(requested, target_yaw, self.shape_yaw);
                    let a = State::sample(
                        State::source(Group::WaitR, input.model),
                        self.focus.cycle,
                        body,
                        bank,
                    )?;
                    let b = State::sample(
                        State::source(Group::WaitL, input.model),
                        self.focus.cycle,
                        body,
                        bank,
                    )?;
                    self.focus.joints = a;
                    State::interpolate(&mut self.focus.joints, &b, self.focus.blend);
                    let phase = self.focus.cycle.trunc() as u32;
                    if phase < 6 || (phase.wrapping_sub(14) < 6) {
                        step_float(&mut speed, S::int(0), S::ratio(15,10));
                    } else {
                        turn_speed(
                            &mut speed,
                            &mut self.yaw,
                            requested.mul_ratio(3, 10),
                            target_yaw,
                            S::int(2),
                            S::ratio(15,10),
                            S::ratio(15,10),
                        );
                    }
                }
            }
            FocusAction::Turn => {
                // Original ESS action deliberately preserves current speed.
                let (speed_target, yaw_target, _) =
                    self.speed_and_yaw(super::SpeedMode::Curved, cam_input_yaw);
                if speed_target != 0 {
                    self.setup_run_facing(yaw_target, body);
                    self.focus.action = FocusAction::Forward;
                    self.focus.cycle = S::int(0);
                    self.focus.back_blend = S::int(0);
                } else if fixed::scaled_step_to_s(&mut self.shape_yaw, target_yaw, self.turn_rate) {
                    self.focus.wait(input, body, bank, false)?;
                }
                self.yaw = self.shape_yaw;
            }
            FocusAction::Release => {
                self.focus.wait(input, body, bank, true)?;
            }
            FocusAction::Forward => {
                // Original targeted Action8084227C, full walk/run blend (41EE4)
                // and LINEAR control, not the ordinary curved Run callback.
                let difference = speed - S::ratio(37,10);
                let weight = if self.focus.back_blend < S::int(1) {
                    self.focus.back_blend = (self.focus.back_blend + S::ratio(15,10)).min(S::int(1));
                    self.focus.cycle(S::ratio(55,100));
                    S::int(0)
                } else {
                    let weight = (S::ratio(6,10) * difference).clamp(S::int(0), S::int(1));
                    self.focus.cycle(if weight < S::int(1) {
                        S::ratio(55,100) + S::ratio(27,100) * speed
                    } else {
                        S::ratio(12,10) + S::ratio(35,100) * difference
                    });
                    weight
                };
                let walk =
                    State::sample(Source::Body(super::ANIM_WALK), self.focus.cycle, body, bank)?;
                self.focus.joints = State::sample(
                    Source::Body(super::ANIM_RUN),
                    self.focus.cycle * (S::int(20) / S::int(29)),
                    body,
                    bank,
                )?;
                State::interpolate(&mut self.focus.joints, &walk, S::int(1) - weight);
                let reverse = i32::from(self.yaw.wrapping_sub(target_yaw)).abs() > 0x6000;
                if reverse {
                    step_float(&mut speed, S::int(0), S::int(8));
                }
                if !reverse || speed == S::int(0) {
                    if class <= 0 && requested != S::int(0) {
                        self.focus.wait(input, body, bank, false)?;
                    } else {
                        asym(&mut speed, requested, S::int(2), S::ratio(15,10));
                        fixed::scaled_step_to_s(&mut self.yaw, target_yaw, super::RUN_YAW_STEP);
                        if speed == S::int(0) && requested == S::int(0) {
                            self.focus.wait(input, body, bank, false)?;
                        }
                    }
                }
            }
            FocusAction::SideSlow => {
                let sign = if self.yaw.wrapping_sub(self.shape_yaw) >= 0 {
                    S::int(1)
                } else {
                    -S::int(1)
                };
                self.focus.speed = sign * speed * S::ratio(13,10);
                if class != 0 {
                    self.focus.wait(input, body, bank, false)?;
                } else if requested > S::ratio(49,10) {
                    self.focus.action = FocusAction::Side;
                    self.focus.cycle = S::int(0);
                } else if requested == S::int(0) && speed == S::int(0) {
                    self.focus.wait(input, body, bank, false)?;
                } else {
                    turn_speed(
                        &mut speed,
                        &mut self.yaw,
                        requested.mul_ratio(4, 10),
                        target_yaw,
                        S::ratio(15,10),
                        S::ratio(15,10),
                        S::ratio(15,10),
                    );
                }
            }
            FocusAction::Side => {
                self.focus.cycle(S::int(1) + S::ratio(3,10) * speed);
                self.focus.side_blend(requested, target_yaw, self.shape_yaw);
                let frame = self.focus.cycle * (S::int(16) / S::int(29));
                self.focus.joints = State::sample(
                    State::source(Group::SideWalkR, input.model),
                    frame,
                    body,
                    bank,
                )?;
                let other = State::sample(
                    State::source(Group::SideWalkL, input.model),
                    frame,
                    body,
                    bank,
                )?;
                State::interpolate(&mut self.focus.joints, &other, self.focus.blend);
                if class != 0 {
                    self.focus.wait(input, body, bank, false)?;
                } else if speed < S::ratio(36,10) && requested < S::int(4) {
                    if friendly {
                        self.focus.action = FocusAction::SideSlow;
                        self.focus.change(
                            State::source(Group::SideWalk, input.model),
                            S::int(1),
                            true,
                            true,
                            body,
                            bank,
                        )?;
                    } else {
                        self.focus.wait(input, body, bank, false)?;
                    }
                } else {
                    turn_speed(
                        &mut speed,
                        &mut self.yaw,
                        requested.mul_ratio(9, 10),
                        target_yaw,
                        S::int(2),
                        S::int(3),
                        S::int(3),
                    );
                }
            }
            FocusAction::Back => {
                let old = self.focus.back_blend;
                let blend = if old < S::int(1) {
                    self.focus.back_blend = (old + S::ratio(15,10)).min(S::int(1));
                    self.focus.cycle(S::ratio(55,100));
                    self.focus.back_blend
                } else {
                    let difference = speed - S::int(2);
                    let weight = (S::ratio(6,10) * difference).clamp(S::int(0), S::int(1));
                    self.focus.cycle(if weight < S::int(1) {
                        S::ratio(55,100) + S::ratio(27,100) * speed
                    } else {
                        S::ratio(12,10) + S::ratio(35,100) * difference
                    });
                    S::int(1) - weight
                };
                let walk = State::sample(
                    State::source(Group::BackWalk, input.model),
                    self.focus.cycle,
                    body,
                    bank,
                )?;
                if blend < S::int(1) {
                    self.focus.joints = State::sample(
                        Source::Focus(crate::player_focus_bank::NORMAL_BACK_RUN),
                        self.focus.cycle * (S::int(16) / S::int(29)),
                        body,
                        bank,
                    )?;
                    State::interpolate(&mut self.focus.joints, &walk, blend);
                } else {
                    self.focus.joints = walk;
                }
                if class < 0 {
                    asym(&mut speed, requested.mul_ratio(3, 2), S::ratio(15,10), S::int(2));
                    let yaw_step = (i32::from(target_yaw.wrapping_sub(self.yaw)) / 10) as i16;
                    fixed::scaled_step_to_s(&mut self.yaw, target_yaw, yaw_step);
                } else if speed > S::int(6) {
                    self.focus.action = FocusAction::BackBrake;
                    self.focus.change(
                        Source::Focus(crate::player_focus_bank::NORMAL_BACK_BRAKE),
                        S::int(1),
                        false,
                        true,
                        body,
                        bank,
                    )?;
                } else if requested != S::int(0) {
                    step_float(&mut speed, S::int(0), S::int(8));
                    if speed == S::int(0) {
                        self.focus.wait(input, body, bank, false)?;
                    }
                } else {
                    self.focus.wait(input, body, bank, false)?;
                }
            }
            FocusAction::BackBrake => {
                step_float(&mut speed, S::int(0), S::int(8));
                if speed == S::int(0) {
                    self.yaw = self.shape_yaw;
                    if class > 0 {
                        self.focus.action = FocusAction::Forward;
                        self.transition = LowerTransition::SetupRun;
                    } else if requested != S::int(0) || done {
                        self.focus.action = FocusAction::BackBrakeEnd;
                        self.focus.change(
                            Source::Focus(crate::player_focus_bank::NORMAL_BACK_BRAKE_END),
                            S::int(1),
                            false,
                            false,
                            body,
                            bank,
                        )?;
                    }
                }
            }
            FocusAction::BackBrakeEnd => {
                if done {
                    self.focus.wait(input, body, bank, false)?;
                }
            }
            FocusAction::AnchorBack => {
                if self.focus.morph_weight == S::int(0) && self.focus.frame > S::int(5) {
                    step_float(&mut speed, S::int(0), S::int(8));
                    if self.focus.frame > S::int(10) && class < 0 {
                        self.focus.change(
                            Source::Focus(crate::player_focus_bank::ANCHOR_BACK_WALK),
                            S::ratio(22,10),
                            false,
                            true,
                            body,
                            bank,
                        )?;
                        speed = S::int(8);
                        self.yaw = target_yaw;
                    } else if done {
                        self.focus.action = FocusAction::AnchorBrake;
                        self.focus.change(
                            Source::Focus(crate::player_focus_bank::ANCHOR_BACK_BRAKE),
                            S::int(2),
                            false,
                            false,
                            body,
                            bank,
                        )?;
                    }
                }
            }
            FocusAction::AnchorBrake => {
                step_float(&mut speed, S::int(0), S::int(8));
                if speed == S::int(0) && (requested != S::int(0) || done) {
                    self.focus.wait(input, body, bank, false)?;
                }
            }
        }
        self.speed_xz = speed.0;
        // Player_UpdateShapeYaw turns Link one way or the other: to his movement yaw while he runs, else to the lock.
        if !running && !input.rotation_blocked {
            if let Some(target) = angles.filter(|_| input.reticle_spin != 0) {
                fixed::scaled_step_to_s(&mut self.shape_yaw, target.yaw, 4000);
            } else if input.parallel {
                fixed::scaled_step_to_s(&mut self.shape_yaw, input.parallel_yaw, 4000);
            }
        }
        self.shape_follows_yaw = running;
        self.lower_running = Some(self.focus.action == FocusAction::Forward);
        Some(true)
    }
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn update(
    state: &mut State,
    motion: &mut Motion,
    request: Request,
    body: &Skm,
    bank: &Skm,
) -> Option<Outcome> {
    let mut c = Context {
        focus: state,
        request,
        action: request.eligibility,
        speed_xz: motion.speed_q12,
        yaw: motion.yaw,
        shape_yaw: motion.shape_yaw,
        shape_follows_yaw: motion.shape_follows,
        turn_rate: motion.turn_rate,
        stick_mag: request.stick_mag,
        transition: LowerTransition::Keep,
        lower_running: None,
    };
    let handled = c.action(
        &FocusTick {
            input: request.input,
            bank,
        },
        body,
        0,
    )?;
    *motion = Motion {
        speed_q12: c.speed_xz,
        yaw: c.yaw,
        shape_yaw: c.shape_yaw,
        shape_follows: c.shape_follows_yaw,
        turn_rate: c.turn_rate,
    };
    Some(Outcome {
        handled,
        transition: c.transition,
        lower_running: c.lower_running,
    })
}
/// The body clip's joints at a Q12 frame, between its frames as the plain draw has them (`SkelAnime_InterpFrameTable`): a head or a
/// lean laid over a running body must not cost the run its in-between frames.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
fn body_joints(model: &Skm, clip: u8, frame_q12: u32, out: &mut [i16; 66]) -> bool {
    crate::skeleton::interp_frame_table(model, clip as usize, frame_q12, out) == 66
}
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
pub fn pose(
    state: &State,
    model: &Skm,
    body_clip: u8,
    body_frame_q12: u32,
    root: &psx_gte::math::Mat3I16,
    pose: &mut Pose,
) -> bool {
    if !state.active && !state.head_active && state.upper_live == 0 {
        return false;
    }
    let mut joints = if state.active {
        state.joints
    } else {
        let mut j = [0i16; 66];
        if !body_joints(model, body_clip, body_frame_q12, &mut j) {
            return false;
        }
        j
    };
    if state.upper_live != 0 {
        // Player_UpdateUpperBody: AnimTaskQueue_AddCopy for the default wait clip at rest, else the copy by sUpperBodyLimbCopyMap.
        let first = if state.upper_live == 2 { 0 } else { 30 };
        joints[first..].copy_from_slice(&state.upper[first..]);
    }
    consume_pose(model, &joints, &state.head, root, pose)
}
impl super::Player {
    /// func_80836AB8 with a ranged weapon. Use the tracking pitch on the
    /// upper body instead of turning the head independently of the bow.
    #[inline(always)]
    pub(crate) fn aim_upper_body(&mut self) {
        let head = &mut self.focus.head;
        head.upper[0] = head.focus_pitch;
        head.upper[1] = head.focus_yaw.wrapping_sub(self.shape_yaw);
        head.head[0] = 0;
        head.head[1] = 0;
    }

    /// The item change's clip (`upperSkelAnime`) for this tick's pose: `clip` of the universal clip bank at a Q12 frame, or none.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    pub(crate) fn set_upper_clip(&mut self, clip: Option<(&Skm, u8, u32)>) {
        self.focus.upper_live = 0;
        if let Some((bank, clip, frame)) = clip {
            if body_joints(bank, clip, frame, &mut self.focus.upper) {
                // func_80833350: the default wait clip; with no speed the whole table is the upper action's.
                self.focus.upper_live = 1 + u8::from(self.anim.anim == super::ANIM_IDLE && self.speed_xz == 0);
            }
        }
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    pub fn focus_head_position(&self) -> [W; 3] {
        [
            W(self.pos[0]),
            self.body.draw_head_y() + W::units(3),
            W(self.pos[2]),
        ]
    }
    #[inline(always)]
    pub(crate) fn focus_state(&self) -> &State {
        &self.focus
    }
    #[cfg(test)]
    pub(crate) fn focus_state_mut(&mut self) -> &mut State {
        &mut self.focus
    }
    #[cfg(not(target_arch = "mips"))]
    pub fn focus_pose(&self, model: &Skm, root: &psx_gte::math::Mat3I16, pose: &mut Pose) -> bool {
        self::pose(
            &self.focus,
            model,
            self.anim.anim,
            self.anim.frame as u32,
            root,
            pose,
        )
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    pub(super) fn focus_action(
        &mut self,
        tick: &FocusTick<'_>,
        body: &Skm,
        cam_input_yaw: i16,
    ) -> Option<bool> {
        let eligibility = match self.action {
            super::Action::Idle | super::Action::Run | super::Action::TurnInPlace => {
                LowerEligibility::Ground
            }
            super::Action::Talk => LowerEligibility::Talk,
            super::Action::Swim if !self.diving() => LowerEligibility::Swim,
            _ => LowerEligibility::Other,
        };
        // Preserve the original unsupported-lower-action early return before
        // target geometry is evaluated. No invalid geometry fallback is used.
        let target = if matches!(eligibility, LowerEligibility::Other) {
            None
        } else {
            tick.input.target
        };
        let angles = if let Some(target) = target {
            let head = self.focus_head_position();
            let dx = target.focus[0] - head[0];
            let dz = target.focus[2] - head[2];
            let distance = (dx * dx + dz * dz).sqrt();
            Some(Angles {
                yaw: crate::attention_math::atan2_s(dz.0, dx.0),
                pitch: crate::attention_math::atan2_s(distance.0, (head[1] - target.focus[1]).0),
            })
        } else {
            None
        };
        let mut entry_speed = self.speed_xz;
        fixed::step_to(&mut entry_speed, 0, super::DECELERATE_RATE);
        let request = Request {
            input: tick.input,
            angles,
            eligibility,
            body_clip: self.anim.anim,
            body_frame_q12: self.anim.frame as u32,
            stick_mag: self.stick_mag,
            linear: self.speed_and_yaw(super::SpeedMode::Linear, cam_input_yaw),
            curved: self.speed_and_yaw(super::SpeedMode::Curved, cam_input_yaw),
            entry_decelerated_speed: entry_speed,
        };
        let mut motion = Motion {
            speed_q12: self.speed_xz,
            yaw: self.yaw,
            shape_yaw: self.shape_yaw,
            shape_follows: self.shape_follows_yaw,
            turn_rate: self.turn_rate,
        };
        #[cfg(target_arch = "mips")]
        let result = crate::scene_actors::calls::oot_player_action_call_update(
            &mut self.focus,
            &mut motion,
            request,
            body,
            tick.bank,
        )?;
        #[cfg(not(target_arch = "mips"))]
        let result = update(&mut self.focus, &mut motion, request, body, tick.bank)?;
        self.speed_xz = motion.speed_q12;
        self.yaw = motion.yaw;
        self.shape_yaw = motion.shape_yaw;
        self.shape_follows_yaw = motion.shape_follows;
        self.turn_rate = motion.turn_rate;
        match result.transition {
            LowerTransition::Keep => {}
            LowerTransition::Swim(clip) => self.swim_clip = clip,
            LowerTransition::SetupIdle => self.setup_idle(body),
            LowerTransition::SetupRun => self.setup_run(body),
        }
        if let Some(running) = result.lower_running {
            self.action = if running {
                super::Action::Run
            } else {
                super::Action::Idle
            };
        }
        Some(result.handled)
    }
}

#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
fn turn_speed(
    speed: &mut S,
    yaw: &mut i16,
    target: S,
    target_yaw: i16,
    accel: S,
    decel: S,
    brake: S,
) {
    let angle = target_yaw.wrapping_sub(*yaw);
    let absolute = i32::from(angle).abs();
    if absolute > 0x4000 {
        if step_float(speed, S::int(0), brake) {
            *yaw = target_yaw;
        }
    } else {
        asym(speed, target, accel, decel);
        fixed::scaled_step_to_s(yaw, target_yaw, (absolute / 10) as i16);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    #[test]
    fn hostile_motion_keeps_original_threshold_strictness() {
        assert_eq!(hostile_direction(S::int(6), 0, 0), 0);
        assert_eq!(hostile_direction(S::ratio(601,100), 0, 0), 1);
        // 6.8 is 27852.8 in Q12: 27852 is below the threshold, 27853 above it.
        assert_eq!(hostile_direction(S(27852), i16::MIN, 0), 0);
        assert_eq!(hostile_direction(S(27853), i16::MIN, 0), -1);
        assert_eq!(hostile_direction(S::int(6), 0x4000, 0), 0);
    }
    #[test]
    fn parallel_cardinal_inputs_select_original_actions() {
        let input = FocusInput {
            target: None,
            friendly: false,
            parallel: true,
            parallel_yaw: 0,
            reticle_spin: 0,
            rotation_blocked: false,
            model: Model::Free,
        };
        assert_eq!(direction(input, S::int(6), 0, 0), 1);
        assert_eq!(direction(input, S::int(6), 0x4000, 0), 0);
        assert_eq!(direction(input, S::int(6), i16::MIN, 0), -1);
    }
    #[test]
    fn head_constraint_precedes_scaled_step_then_returns_overflow() {
        let mut value = 32000;
        let overflow = clamped_step(&mut value, 20000, 100, 100, 0, 0);
        assert_eq!(value, 100);
        assert_eq!(overflow, 50);
        let mut wrapped = 32700;
        clamped_step(&mut wrapped, -32700, 0, 32767, -32700, 100);
        assert_eq!(wrapped, 32736); // wrapped constraint interval around -32700.
    }
    #[test]
    fn release_head_uses_native_approach_step() {
        let mut head = Head::new();
        head.head = [8000, -8000, 0];
        head.upper = [1000, 0, 0];
        head.decay(0);
        // func_8083DDC8 at 5.5 units a frame, turning 0x1000: pitch 1100 at once (step 900 * 1.5), the head back by half, the roll
        // toward -(0x1000 * 5.5 * 0.1) = -2252 by 450 (head) and 300 (upper body). The decay after a lean tick leaves it alone once.
        let mut run = Head::new();
        run.lean(22528, 0x1000);
        assert_eq!((run.upper, run.head), ([1100, 0, -300], [-550, 0, -450]));
        run.decay(0);
        assert_eq!((run.upper, run.head), ([1100, 0, -300], [-550, 0, -450]));
        for _ in 0..6 { run.lean(22528, 0x1000); }
        assert_eq!((run.upper[2], run.head[2]), (-2100, -2252));
        run.lean(22528, -0x7000);
        assert_eq!(run.head[2], -1802);
        run.decay(0);
        run.decay(0);
        assert!(run.upper[0] < 1100 && run.head[2] > -1802);
        assert_eq!(head.head, [6800, -6800, 0]);
        assert_eq!(head.upper, [400, 0, 0]);
    }
    #[repr(C, align(4))]
    struct Aligned<const N: usize>([u8; N]);
    static BODY_BANK: Aligned<{ include_bytes!("../../data/link.skm").len() }> =
        Aligned(*include_bytes!("../../data/link.skm"));
    static FOCUS_BANK: Aligned<{ include_bytes!("../../data/focus.skm").len() }> =
        Aligned(*include_bytes!("../../data/focus.skm"));
    pub(in crate::player) fn actual_banks() -> (Skm<'static>, Skm<'static>) {
        let body = Skm::new(&BODY_BANK.0).unwrap();
        let focus = Skm::new(&FOCUS_BANK.0).unwrap();
        assert!(crate::player_focus_bank::valid(&focus));
        (body, focus)
    }
    pub(in crate::player) fn parallel(model: Model) -> FocusInput {
        FocusInput {
            target: None,
            friendly: true,
            parallel: true,
            parallel_yaw: 0,
            reticle_spin: 0,
            rotation_blocked: false,
            model,
        }
    }
    #[test]
    fn locked_slingshot_tracks_focus_and_lowers_after_target_loss() {
        use crate::{c_items, held_items, scene_runtime::SceneId, save::SaveContext};
        use psx_pad::{PadState, ButtonState, button};
        let mut link = super::super::Player::new([0; 3], 0);
        link.on_ground = true;
        link.focus.active = true;
        link.focus.head_active = true;
        link.focus.head.focus_yaw = 3000;
        link.focus.head.focus_pitch = -1000;
        link.speed_xz = 4096;
        let mut held = held_items::HeldItems::new();
        held.scene = SceneId::Kokiri;
        let mut save = SaveContext::new_game();
        save.inventory.items[6] = c_items::SLINGSHOT;
        save.inventory.ammo[6] = 2;
        save.equipment.button_items[2] = c_items::SLINGSHOT;
        let pose = Pose::new();
        let mut prev = PadState::NONE;
        let mut step = |p: &mut super::super::Player, h: &mut held_items::HeldItems, bits| {
            let pad = PadState { buttons: ButtonState::from_bits(bits), ..PadState::NONE };
            held_items::tick(h, &pad, &prev.buttons, &mut save, p, &pose, true, None, &mut [0; 16]);
            prev = pad;
            save.inventory.ammo[6]
        };
        for _ in 0..20 {
            assert_eq!(step(&mut link, &mut held, button::CIRCLE), 2);
            assert!(held.aim.locked && !held.aim.first_person());
            assert_eq!(link.speed_xz, 4096);
            assert_eq!((held.aim.yaw, held.aim.pitch), (3000, 1000));
        }
        link.focus.head.focus_yaw = 4000;
        assert_eq!(step(&mut link, &mut held, 0), 1);
        assert_eq!(held.aim.yaw, 4000);
        assert_eq!(link.speed_xz, 0);
        link.focus.action = FocusAction::Release;
        assert_eq!(step(&mut link, &mut held, 0), 1);
        assert!(!held.aim.active && !held.aim.locked);
        step(&mut link, &mut held, button::CIRCLE);
        assert!(held.aim.first_person());
    }

    #[test]
    fn actual_model_entry_preserves_lower_action_and_frame_zero() {
        let (body, bank) = actual_banks();
        for model in [Model::Free, Model::OneHanded] {
            let mut p = super::super::Player::new([0; 3], 0);
            p.action = super::super::Action::TurnInPlace;
            let result = p.focus_action(
                &FocusTick {
                    input: parallel(model),
                    bank: &bank,
                },
                &body,
                0,
            );
            assert_eq!(result, Some(true));
            assert!(matches!(p.action, super::super::Action::TurnInPlace));
            assert!(p.focus.active);
            assert_eq!(p.focus.frame, S::int(0));
            assert!(p.focus.joints.iter().any(|&v| v != 0));
        }
    }
    #[test]
    fn actual_model_release_preserves_lower_until_native_completion() {
        let (body, bank) = actual_banks();
        for model in [Model::Free, Model::OneHanded] {
            let mut p = super::super::Player::new([0; 3], 0);
            p.action = super::super::Action::TurnInPlace;
            p.focus_action(
                &FocusTick {
                    input: parallel(model),
                    bank: &bank,
                },
                &body,
                0,
            )
            .unwrap();
            // Exercise the actual one-handed/free WaitRToWait animation bank.
            p.focus.was_hostile = true;
            let mut inactive = parallel(model);
            inactive.parallel = false;
            assert_eq!(
                p.focus_action(
                    &FocusTick {
                        input: inactive,
                        bank: &bank
                    },
                    &body,
                    0
                ),
                Some(true)
            );
            assert!(matches!(p.action, super::super::Action::TurnInPlace));
            assert_eq!(p.focus.frame, S::int(0));
            let mut completed = false;
            for _ in 0..64 {
                let handled = p
                    .focus_action(
                        &FocusTick {
                            input: inactive,
                            bank: &bank,
                        },
                        &body,
                        0,
                    )
                    .unwrap();
                if !handled {
                    completed = true;
                    break;
                }
                assert!(matches!(p.action, super::super::Action::TurnInPlace));
            }
            assert!(completed);
            assert!(!p.focus.active);
            assert!(matches!(p.action, super::super::Action::Idle));
            assert_eq!(p.anim.anim, super::super::ANIM_IDLE);
        }
    }
    /// Z released with no target: the original falls to Player_Action_Idle (friendly) or plays the release clip under it
    /// (hostile), and the stick starts the run either way.
    #[test]
    fn released_z_lets_the_stick_start_the_run() {
        let (body, bank) = actual_banks();
        for hostile in [false, true] {
            let mut p = super::super::Player::new([0; 3], 0);
            p.action = super::super::Action::Idle;
            let tick = |input| FocusTick { input, bank: &bank };
            p.focus_action(&tick(parallel(Model::Free)), &body, 0).unwrap();
            p.focus.was_hostile = hostile;
            let mut inactive = parallel(Model::Free);
            inactive.parallel = false;
            p.stick_mag = 70;
            for _ in 0..4 {
                p.focus_action(&tick(inactive), &body, 0).unwrap();
                if matches!(p.action, super::super::Action::Run) {
                    break;
                }
                // The friendly release hands over to the ordinary Idle (which starts the run itself).
                if !hostile && !p.focus.active {
                    assert!(matches!(p.action, super::super::Action::Idle));
                    break;
                }
            }
            assert!(!p.focus.active);
            assert!(matches!(
                p.action,
                super::super::Action::Idle | super::super::Action::Run
            ));
        }
    }
    #[test]
    fn actual_model_talk_preserves_body_animation_and_lower_action() {
        let (body, bank) = actual_banks();
        for model in [Model::Free, Model::OneHanded] {
            let mut p = super::super::Player::new([0; 3], 0);
            p.focus_action(
                &FocusTick {
                    input: parallel(model),
                    bank: &bank,
                },
                &body,
                0,
            )
            .unwrap();
            p.action = super::super::Action::Talk;
            let clip = p.anim.anim;
            let frame = p.anim.frame;
            assert_eq!(
                p.focus_action(
                    &FocusTick {
                        input: parallel(model),
                        bank: &bank
                    },
                    &body,
                    0
                ),
                Some(false)
            );
            assert!(matches!(p.action, super::super::Action::Talk));
            assert_eq!(p.anim.anim, clip);
            assert_eq!(p.anim.frame, frame);
            assert!(!p.focus.active);
        }
    }
}
