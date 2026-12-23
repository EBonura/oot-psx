//! Which clip Link plays at a cutscene frame of the wake-up beat (`gLinkHouseIntroWakeUpCs`), and the three-frame morph into it. The
//! schedule and the 1.5 clip frames per cutscene frame are read from the retail trace (`retail-capture --trace`, the `link` lines:
//! `player.skelAnime.curFrame` and the animation pointer at every cutscene frame of the beat). Its own file so a host test can
//! include it (`tools/roll-check`).

/// The clips, by the number the schedule uses. `Wait1` and `Negaeri` are in Link's own skeleton bank (`ANIM_SLEEP`, `ANIM_WAKE`);
/// the others are in `link_opening.skm` (`okiagari`, `tatiagari`, `wait2`, `wait3`, in that order).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Clip {
    Wait1,
    Negaeri,
    Wait2,
    Okiagari,
    Wait3,
    Tatiagari,
}

/// `(frame the clip's counter starts from, clip)`. The retail animation pointer changes at cs 7 (wait1, curFrame 1.5), 202 (negaeri), 238
/// (wait2, once negaeri's 55 frames are played), 322 (okiagari), 559 (wait3, after 357 clip frames) and 582 (tatiagari); curFrame is
/// 1.5 on the first frame a clip is seen, so each clip counts from the frame before.
pub static SCHEDULE: [(u32, Clip); 6] = [
    (6, Clip::Wait1),
    (201, Clip::Negaeri),
    (238, Clip::Wait2),
    (321, Clip::Okiagari),
    (559, Clip::Wait3),
    (581, Clip::Tatiagari),
];

/// Clip frames per cutscene frame (30 Hz clips at 20 Hz): 1.5 in every segment of the trace (`pick` uses `since + since / 2`).

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    pub clip: Clip,
    /// Position in Q12 clip frames (not wrapped: the player wraps looping clips and clamps the others).
    pub q12: u32,
}

/// Position of the schedule at `t_q12` (cutscene frames, Q12): the segment's clip and how far into it.
pub fn pick(t_q12: u32) -> Pick {
    let mut seg = 0;
    let mut i = 0;
    while i < SCHEDULE.len() {
        if t_q12 >= SCHEDULE[i].0 << 12 {
            seg = i;
        }
        i += 1;
    }
    let (from, clip) = SCHEDULE[seg];
    let since = t_q12.saturating_sub(from << 12);
    Pick { clip, q12: since + (since >> 1) }
}

/// `(clip is in the opening bank, clip index in its bank, position in Q12 clip frames)` at `frame` + `frac` (Q12), clamped for the clips
/// that do not loop. Main-bank indices (Link's own skeleton bank) are `main_sleep` and `main_wake`.
pub fn select(frame: u32, frac: u32, main_sleep: usize, main_wake: usize) -> (bool, usize, u32) {
    let p = pick((frame << 12) | frac);
    if p.clip == Clip::Wait1 {
        (false, main_sleep, p.q12)
    } else if p.clip == Clip::Negaeri {
        (false, main_wake, if p.q12 > 54 << 12 { 54 << 12 } else { p.q12 })
    } else if p.clip == Clip::Okiagari {
        (true, 0, if p.q12 > 364 << 12 { 364 << 12 } else { p.q12 })
    } else if p.clip == Clip::Tatiagari {
        (true, 1, if p.q12 > 109 << 12 { 109 << 12 } else { p.q12 })
    } else if p.clip == Clip::Wait2 {
        (true, 2, p.q12)
    } else {
        (true, 3, p.q12)
    }
}
