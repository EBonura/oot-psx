//! Enemy_StartFinishingBlow and the unpaused clock in Play_Update.
//! This timer belongs to the scene. Multiple kills restart it, never add time.
#[repr(transparent)]
#[derive(Default)]
pub struct Timer(u8);

impl Timer {
    pub const OFF: Self = Self(0);

    #[inline(always)]
    pub fn start(&mut self) { self.0 = 5; }

    /// The first tick after a kill runs normally. The following four consume
    /// input and advance gameplayFrames, but skip actor and collision updates.
    /// A guard rebound can request one clear frozen tick only when idle.
    #[inline(always)]
    pub fn advance(&mut self, guard: bool) -> bool {
        if self.0 == 0 { return guard; }
        self.0 -= 1;
        self.0 < 4
    }

    #[inline(always)]
    pub fn pulse(&self) -> bool { matches!(self.0, 3 | 1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_live_step_then_four_held_steps_with_two_pulses() {
        let mut timer = Timer::OFF;
        timer.start();
        assert!(!timer.pulse());
        for (freeze, flash) in [(false,false),(true,true),(true,false),(true,true),(true,false),(false,false)] {
            assert_eq!(timer.advance(false), freeze);
            assert_eq!(timer.pulse(), flash);
        }
    }

    #[test]
    fn simultaneous_finishes_and_guard_contacts_do_not_stack() {
        let mut timer = Timer::OFF;
        assert!(timer.advance(true));
        assert!(!timer.pulse());
        assert!(!timer.advance(false));
        timer.start();
        timer.start();
        assert!(!timer.advance(true));
        assert_eq!((0..6).filter(|_| timer.advance(false)).count(), 4);
        assert!(!timer.pulse());
    }
}
