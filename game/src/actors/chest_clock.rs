//! En_Box's actor-owned opening clock. Link's root-motion/camera clock is
//! separate. All outputs are copied service requests; no audio/profile pointer
//! or borrowed skeleton survives an actor call.
use crate::{player::AnimPlayer, skeleton::Skm};
use crate::save::item_get::ChestAnimation;

#[derive(Clone, Copy, Default)]
pub struct Events {
    pub unlock_sound: bool,
    pub open_sound: bool,
    pub light_child_and_fanfare: bool,
    pub animation_finished: bool,
}

#[derive(Clone, Copy)]
pub struct Clock {
    pub animation: AnimPlayer,
    pub opening_sign: i16,
    /// Q12, `1.0 == 4096`.
    pub lid_factor: crate::nf::S,
}
impl Clock {
    pub const fn closed() -> Self {
        Self { animation: AnimPlayer::new(), opening_sign: 0, lid_factor: crate::nf::S::ONE }
    }
    /// Original child long/short clips are cooked as0/1. Caller validates the
    /// resource before accepting Player's request; missing clips fail closed.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn begin(&mut self, bank: &Skm, presentation: ChestAnimation, small: bool) -> Option<Events> {
        let clip = match presentation { ChestAnimation::Long => 0, ChestAnimation::Short => 1 };
        let animation = bank.anims().get(clip as usize)?;
        if animation.frame_count == 0 { return None; }
        self.animation.play_once_speed(bank, clip, 6144);
        self.opening_sign = if presentation == ChestAnimation::Long { 1 } else { -1 };
        Some(Events { light_child_and_fanfare: self.opening_sign > 0 && !small, ..Events::default() })
    }
    /// EnBox_Open advances once in CHEST category. After this call, the
    /// caller samples the actor joint table at animation.frame and invokes
    /// sample_lid only when animation_finished is false.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn update(&mut self) -> Events {
        // General SkelAnime_Once uses R_UPDATE_RATE/3 (=1), unlike Link's
        // R_UPDATE_RATE/2 (=1.5). Do not call AnimPlayer::update here: it would
        // advance this actor2.25 frames/tick and report completion one tick early.
        let finished = self.animation.frame == self.animation.end_frame;
        if !finished {
            self.animation.frame = (self.animation.frame + self.animation.play_speed).min(self.animation.end_frame);
        }
        let mut events = Events { animation_finished: finished, ..Events::default() };
        if finished {
            if self.opening_sign > 0 && self.opening_sign < 120 { self.opening_sign += 1; }
            else if self.opening_sign <= 0 && self.opening_sign > -120 { self.opening_sign -= 1; }
            else { self.lid_factor = (self.lid_factor - crate::nf::S::ratio(1, 20)).max(crate::nf::S::ZERO); }
        } else {
            let crossed = |frame: i32| self.animation.frame - self.animation.play_speed < frame * 4096
                && self.animation.frame >= frame * 4096;
            events.unlock_sound = crossed(30);
            events.open_sound = !events.unlock_sound && crossed(90);
        }
        events
    }
    /// ANIMMODE_ONCE has no ANIM_INTERP bit. Native actor joint tables use
    /// integer curFrame even though the clock advances by1.5 each tick.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn pose_frame_q12(&self) -> u32 { (self.animation.frame.max(0) as u32) & !4095 }
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn sample_native_lid(&mut self, model: &Skm) -> bool {
        let Some(frame) = model.frame(self.animation.anim as usize, (self.animation.frame.max(0) >> 12) as usize)
            else { return false; };
        let Some(angle) = frame.get(11) else { return false; }; // original jointTable[3].z
        self.sample_lid(*angle); true
    }
    /// Joint3.z from the actual newly updated chest pose; Link's pose is not
    /// an interchangeable source for this native lid/light envelope.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn sample_lid(&mut self, lid_joint_z: i16) {
        if lid_joint_z > 0 {
            // (0x7d00 - z) * 0.00006, in Q12, limited to 0..=1
            self.lid_factor = crate::nf::S(crate::wdiv::mul_div(0x7d00 - i32::from(lid_joint_z), 6 * 4096, 100_000).clamp(0, 4096));
        }
    }
}

#[cfg(test)]
mod native_clock_tests {
    use super::*;
    #[test]
    fn general_actor_once_uses_rate_one_and_completion_on_following_tick() {
        let mut clock = Clock::closed();
        clock.animation.end_frame = 3 * 4096;
        clock.animation.play_speed = 6144;
        clock.opening_sign = 1;
        assert!(!clock.update().animation_finished);
        assert_eq!(clock.animation.frame, 6144);
        assert_eq!(clock.pose_frame_q12(), 4096);
        assert!(!clock.update().animation_finished);
        assert_eq!(clock.animation.frame, 3 * 4096);
        assert_eq!(clock.opening_sign, 1);
        assert!(clock.update().animation_finished);
        assert_eq!(clock.opening_sign, 2);
    }
}
