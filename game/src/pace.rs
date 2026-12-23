//! Presentation pacing: which game time a picture should show.
//!
//! A frame is built, then shown some vblanks later, and how many varies with the scene (a
//! cutscene frame can take 3 to 16 vblanks). A loop that samples the game at the moment it starts
//! building shows every picture that many vblanks late, and a different amount each time: the
//! camera lurches. The fix is to sample the game at the time the picture will be on screen. That
//! time is not known until the frame is done, so it is predicted from how long the last few
//! frames took ([`Pacer`]). A cutscene turns it into a cutscene frame and a fraction
//! ([`CutClock`]), so its camera, cues and animations are evaluated between whole 20 Hz frames.
//!
//! Units are HBlanks of Timer 1 (263 a vblank, [`crate::frametime::clock`]).

use crate::frametime;

/// Last-N-intervals predictor of the next flip time.
pub struct Pacer {
    /// Clock units in one vblank.
    unit: u32,
    /// Clock reading at the last flip.
    last: u32,
    /// The last four flip-to-flip intervals.
    ivl: [u32; 4],
    k: usize,
    /// Last prediction, so an aging long interval cannot rewind the camera.
    predicted: u32,
}

impl Pacer {
    /// A pacer that assumes `start_vblanks` a frame until it has seen some.
    pub fn new(unit: u32, now: u32, start_vblanks: u32) -> Pacer {
        Pacer { unit, last: now, ivl: [start_vblanks * unit; 4], k: 0, predicted: now }
    }

    /// The picture built last went on screen at `now`.
    pub fn presented(&mut self, now: u32) {
        let d = now.wrapping_sub(self.last);
        if d != 0 && d <= 64 * self.unit {
            self.ivl[self.k & 3] = d;
            self.k += 1;
        }
        self.last = now;
    }

    /// Predicted clock reading at which the frame being built goes on screen.
    pub fn next(&mut self) -> u32 {
        let candidate = self.last.wrapping_add((self.ivl[0] + self.ivl[1] + self.ivl[2] + self.ivl[3]) / 4);
        // `last` keeps the wall clock. Clamping only the presentation estimate
        // prevents a short run after a long frame from moving the camera back;
        // once wall time catches up, normal cutscene speed resumes.
        if candidate.wrapping_sub(self.predicted) < (1 << 31) {
            self.predicted = candidate;
        }
        self.predicted
    }

    /// The last flip, for the caller's own reference.
    pub fn last(&self) -> u32 {
        self.last
    }
}

/// A cutscene's own clock: 20 Hz frames (3 vblanks) counted from the moment it started, read at
/// the predicted display time.
pub struct CutClock {
    pacer: Pacer,
    now: fn() -> u32,
    t0: u32,
    /// Clock units in one cutscene frame (three vblanks).
    per_frame: u32,
    /// `cutlock`: pictures presented so far, the cutscene frame the next one shows.
    #[cfg(feature = "cutlock")]
    shown: u32,
}

impl CutClock {
    /// A clock over Timer 1's HBlank counter, shared by the title and later cutscenes. This and the other two methods are
    /// inlined: only the Prologue and Nightmare images run a `CutClock`.
    #[inline(always)]
    pub fn hblank() -> CutClock {
        frametime::start_clock();
        let now = frametime::clock;
        let t = now();
        CutClock { pacer: Pacer::new(263, t, 3), now, t0: t, per_frame: 3 * 263, #[cfg(feature = "cutlock")] shown: 0 }
    }

    /// The cutscene time the frame under construction should show: whole cutscene frames and the
    /// fraction past them (Q12).
    #[inline(always)]
    pub fn time(&mut self) -> (u32, i32) {
        // `cutlock`: the next whole frame, as if every picture took exactly one cutscene frame.
        #[cfg(feature = "cutlock")]
        return (self.shown, 0);
        #[cfg(not(feature = "cutlock"))]
        {
            let e = self.pacer.next().wrapping_sub(self.t0);
            let f = e / self.per_frame;
            let rem = e - f * self.per_frame;
            (f, ((rem << 12) / self.per_frame) as i32)
        }
    }

    /// Call right after the picture was shown (`vbl::wait()` then `swap`).
    #[inline(always)]
    pub fn presented(&mut self) {
        #[cfg(feature = "cutlock")]
        {
            self.shown += 1;
            cutlock_hold();
        }
        let t = (self.now)();
        self.pacer.presented(t);
    }

}

/// `cutlock`: hold the picture just presented on screen for two whole fields (a flip still queued lands first), so a gate checkpoint
/// taken at the next pad poll sees that picture, finished, on every build. Out of line, in resident text: the cutscenes that call
/// [`CutClock::presented`] sit in overlays with no room to spare.
#[cfg(feature = "cutlock")]
#[inline(never)]
fn cutlock_hold() {
    let start = crate::vbl::count();
    while crate::vbl::count().wrapping_sub(start) < 3 {}
    psx_rt::present::wait_flip();
}

#[cfg(test)]
mod tests {
    use super::Pacer;

    #[test]
    fn old_long_interval_cannot_rewind_presentation() {
        let mut p = Pacer::new(1, 0, 3);
        for now in [16, 17, 18, 19] {
            p.presented(now);
        }
        assert_eq!(p.next(), 23); // last 19 + avg(16,1,1,1)
        p.presented(20); // replacing 16 with 1 drops the raw estimate to 21
        assert_eq!(p.next(), 23);
        for now in [21, 22, 23] {
            p.presented(now);
        }
        assert_eq!(p.next(), 24); // follows wall time again without drift
    }
}
