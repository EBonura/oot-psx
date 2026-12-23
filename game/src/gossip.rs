//! The Gossip Stone's reactions to sword and slingshot hits (En_Gs, `z_en_gs.c`): the squash wobble of `func_80A4E910` and the clock text it ends
//! with (text 0x71B1, whose `MESSAGE_TIME` prints the save's time of day).
//!
//! A hit starts a wobble: `unk_1E8` = 0.5 and the counter `unk_200` = 0. Each following tick `func_80A4E754` calls
//! `Math_SmoothStepToF(&unk_1E8, 0, 0.8, 0.007, 0.001)` twice (once for its own return value before the `if`, once inside it: both
//! move the value) and sets the scale to `x = 1 + sin(2 pi * (k % 7) / 7) * a`, `y = 1 - sin(...) * a`, `z = 1` (`unk_1B4[0]`),
//! then counts `k` up. The first tick that leaves `a` at 0 is the last: the text opens (unless a cutscene runs) and the stone
//! can be talked to again (`unk_19C` 3 hides its talk offer while it wobbles).
//!
//! The state is one word (the stone's `anim_frame`): `a` in Q24 (0.5 is 1 << 23), the counter `k % 7` in bits 24..27 and the phase
//! in bits 28..30. A sword slash gives the clock, a seed only rocks the stone; the damage table's other entries (the Deku Stick, the
//! jump and spin attacks) are 0, a hard hit with no wobble.

/// The state word of a stone at rest.
pub const IDLE: i32 = 0;
/// `a` of a fresh hit: 0.5 in Q24.
const START_A: i32 = 1 << 23;
const A_MASK: i32 = (1 << 24) - 1;
const K_SHIFT: u32 = 24;
const PHASE_SHIFT: u32 = 28;
/// The wobble runs (`unk_19F` 1).
pub const WOBBLING: i32 = 1;
/// The wobble is over and the text is still to open (the talk Link can take it in).
pub const TEXT_PENDING: i32 = 2;
/// En_Gs reaction 14 (slingshot). The low two phase bits carry the last
/// rotation in eighth turns. A half turn leaves Rz * scale * Rz^-1 unchanged.
pub const SHOT: i32 = 4;
pub const SHOT_START: i32 = pack(SHOT | 3, 0, 5_033_165); // 0.3 Q24

/// `0.007` and `0.001` in Q24 (`Math_SmoothStepToF`'s step and minimum step), and the fraction 0.8 as 4 / 5.
const STEP: i32 = 117_441;
const MIN_STEP: i32 = 16_777;

/// `sin(2 pi * k / 7)` in Q12 for `k` 0..=6.
const SIN7_Q12: [i32; 7] = [0, 3202, 3993, 1777, -1777, -3993, -3202];

/// The `DMG_SLASH_KOKIRI | DMG_SLASH_MASTER | DMG_SLASH_GIANT` bits (`sDamageTable` entries 8, 9 and 10 are reaction 15).
pub const SLASH_FLAGS: u32 = 0x700;

/// The phase of a state word.
#[inline(always)]
pub const fn phase(state: i32) -> i32 {
    (state >> PHASE_SHIFT) & 7
}

/// `a` of a state word (Q24).
#[inline(always)]
pub const fn amplitude(state: i32) -> i32 {
    state & A_MASK
}

/// The counter of a state word (`unk_200 % 7`).
#[inline(always)]
pub const fn counter(state: i32) -> i32 {
    (state >> K_SHIFT) & 15
}

#[inline(always)]
const fn pack(phase: i32, k: i32, a: i32) -> i32 {
    phase << PHASE_SHIFT | k << K_SHIFT | a
}

/// `func_80A4E910`'s first call (`unk_19F` 0): the wobble starts at 0.5 with the counter at 0. The caller plays
/// `NA_SE_EN_STALKID_ATTACK`.
#[inline(always)]
pub const fn start() -> i32 {
    pack(WOBBLING, 0, START_A)
}

/// `Math_SmoothStepToF(&a, 0, 0.8, 0.007, 0.001)` on `a` in Q24 (target 0): the value after the call.
#[inline(always)]
const fn smooth_step(a: i32, step: i32) -> i32 {
    if a == 0 {
        return 0;
    }
    let size = a * 4 / 5;
    if size >= MIN_STEP {
        // The step is capped at 0.007; the value never passes the target here (0.8 of the distance is less than the distance).
        a - if size > step { step } else { size }
    } else {
        // `|stepSize| < minStep`: the value goes past the target by the minimum step and is clamped back to it.
        0
    }
}

/// One tick of a wobble (`func_80A4E910` with `unk_19F` 1): the next state and the scale `(x, y)` in Q12 (`z` is 1). The state's
/// phase turns to [`TEXT_PENDING`] on the tick `a` reaches 0.
#[inline(always)]
pub const fn tick(state: i32) -> (i32, i32, i32) {
    let shot = phase(state) >= SHOT;
    let step = if shot { 83_886 } else { STEP }; // 0.005 or 0.007
    let a = smooth_step(smooth_step(amplitude(state), step), step);
    let k = counter(state);
    // The sine in Q12 times `a` in Q24, back to Q12.
    let wave = (SIN7_Q12[k as usize] * (a >> 12)) >> 12;
    let next_k = if k == 6 { 0 } else { k + 1 };
    let next = if a == 0 {
        if shot { IDLE } else { pack(TEXT_PENDING, 0, 0) }
    } else {
        let mode = if shot { SHOT | ((phase(state) + 1) & 3) } else { WOBBLING };
        pack(mode, next_k, a)
    };
    (next, 4096 + wave, 4096 - wave)
}

/// The scale `(x, y)` in Q12 the draw applies (`unk_1B4[0]`) for a state: the one its last tick set (that tick used the counter
/// before it counted up), and 1 before the first tick (`func_80A4F77C` resets it) and once the wobble is over.
#[inline(always)]
pub const fn scale(state: i32) -> (i32, i32) {
    let a = amplitude(state);
    if a == 0 || state == SHOT_START || a == START_A {
        return (4096, 4096);
    }
    let k = counter(state);
    let wave = (SIN7_Q12[if k == 0 { 6 } else { (k - 1) as usize }] * (a >> 12)) >> 12;
    (4096 + wave, 4096 - wave)
}

/// The stone's reaction to a hit with `blade` (the sword's `dmgFlags`) while it rests: the state the hit starts, or `None` for a
/// hit with no reaction (the damage table's 0 entries). A hit while the stone wobbles or waits to talk changes nothing here.
#[inline(always)]
pub const fn on_hit(state: i32, blade: u32) -> Option<i32> {
    if phase(state) == 0 && blade & SLASH_FLAGS != 0 {
        Some(start())
    } else {
        None
    }
}

/// The time of day `MESSAGE_TIME` prints (`Message_Decode`): `hh:mm` from `dayTime` (`dayTime * (24 * 60 / 0x10000)` minutes: 45 / 2048
/// of it, exact in the original's floats), the hour from the minutes over 60 and the minute from `% 60`, two digits each.
#[inline(always)]
pub const fn clock_digits(day_time: u16) -> [u8; 5] {
    let minutes = (day_time as u32 * 45) >> 11;
    let (hour, minute) = (minutes / 60, minutes % 60);
    [b'0' + (hour / 10) as u8, b'0' + (hour % 10) as u8, b':', b'0' + (minute / 10) as u8, b'0' + (minute % 10) as u8]
}

/// The character at position `index` (0..5) of the clock text, the cook's `TOKEN_TIME` pair (`message_data.rs`): the font draws it.
/// The game's day time is fixed (`NEW_GAME_DAY_TIME`: no clock runs), so it is the one the scene entered with.
#[inline(always)]
pub fn clock_char(day_time: u16, index: u8) -> u8 {
    clock_digits(day_time).get(usize::from(index)).copied().unwrap_or(b' ')
}

/// The gate's view of the stones (feature `scenecheck`): hits that began a wobble, the phase, `a` (Q24) and the counter of the stone
/// that last changed, and the talks its wobble's end offered.
#[cfg(feature = "scenecheck")]
#[no_mangle]
pub static mut OOT_GOSSIP_STATE: [u32; 5] = [0; 5];

/// Record the gate words of a stone's state (feature `scenecheck`; nothing without it).
#[inline(always)]
pub fn note(_state: i32) {
    #[cfg(feature = "scenecheck")]
    // SAFETY: single-threaded writes of gate words.
    unsafe {
        OOT_GOSSIP_STATE[1] = phase(_state) as u32;
        OOT_GOSSIP_STATE[2] = amplitude(_state) as u32;
        OOT_GOSSIP_STATE[3] = counter(_state) as u32;
    }
}

/// Count one more hit that began a wobble, or one more talk the wobble's end offered (`which` 0 or 4; feature `scenecheck`).
#[inline(always)]
pub fn count(_which: usize) {
    #[cfg(feature = "scenecheck")]
    // SAFETY: single-threaded writes of gate words.
    unsafe {
        OOT_GOSSIP_STATE[_which] += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Math_SmoothStepToF(pValue, 0, 0.8, 0.007, 0.001)` written out from z_lib.c in single precision.
    fn reference_step(value: &mut f32, step: f32) {
        let (target, fraction, min_step) = (0.0f32, 0.8f32, 0.001f32);
        if *value != target {
            let mut size = (target - *value) * fraction;
            if size >= min_step || size <= -min_step {
                if size > step {
                    size = step;
                }
                if size < -step {
                    size = -step;
                }
                *value += size;
            } else {
                if size < min_step {
                    *value += min_step;
                    size = min_step;
                    if target < *value {
                        *value = target;
                    }
                }
                if size > -min_step {
                    *value += -min_step;
                    if *value < target {
                        *value = target;
                    }
                }
            }
        }
    }

    /// The wobble of `func_80A4E910` in single precision: per tick the scale `(x, y)` and `a`, until the tick `a` is 0 (included).
    fn reference_wobble() -> Vec<(f32, f32, f32)> {
        let (mut a, mut k) = (0.5f32, 0u32);
        let mut out = Vec::new();
        loop {
            reference_step(&mut a, 0.007);
            reference_step(&mut a, 0.007);
            let wave = (2.0 * std::f64::consts::PI * f64::from(k % 7) / 7.0).sin() as f32 * a;
            out.push((1.0 + wave, 1.0 - wave, a));
            k += 1;
            if a == 0.0 {
                return out;
            }
        }
    }

    #[test]
    fn seed_hits_the_cylinder_once_and_cannot_transfer_to_a_new_stone() {
        use crate::item_hits::{Attack, ItemHits, DMG_SLINGSHOT};
        let owner = crate::actor_owner::ActorOwner { profile: 0x1B9, slot: 0, generation: 7 };
        for (x, y, dmg, connects) in [(32, 23, DMG_SLINGSHOT, false), (0, 60, DMG_SLINGSHOT, false),
                                       (0, 23, 1, false), (0, 23, DMG_SLINGSHOT, true)] {
            let mut hits = ItemHits::new();
            assert!(!hits.forest_prop(owner, [0; 3], false));
            assert!(hits.stage_at(Attack { from: [x, y, -80], to: [x, y, 80],
                radius: 4, height: 0, dmg, damage: 1, tag: 0 }));
            hits.end_tick();
            assert_eq!(hits.attack_result(0), connects.then_some(owner));
            assert!(!hits.forest_prop(crate::actor_owner::ActorOwner { generation: 8, ..owner }, [0; 3], false));
            assert_eq!(hits.forest_prop(owner, [0; 3], false), connects);
            assert_eq!(hits.take(owner), None);
        }
    }

    #[test]
    fn slingshot_cycles_the_axis_and_settles_without_clock_text() {
        let mut a = 0.3f32;
        let mut state = SHOT_START;
        assert_eq!(scale(state), (4096, 4096));
        for index in 0..40 {
            reference_step(&mut a, 0.005);
            reference_step(&mut a, 0.005);
            state = tick(state).0;
            assert!((amplitude(state) as f32 / 16_777_216.0 - a).abs() < 1e-5);
            if a == 0.0 {
                assert_eq!(state, IDLE);
                return;
            }
            assert_eq!(phase(state), SHOT + index % 4);
            let wave = (std::f32::consts::TAU * (index % 7) as f32 / 7.0).sin() * a;
            assert!((scale(state).0 as f32 - (1.0 + wave) * 4096.0).abs() < 3.0);
        }
        panic!("Gossip Stone did not settle");
    }

    #[test]
    fn the_wobble_follows_the_single_precision_reference_tick_for_tick() {
        let reference = reference_wobble();
        let mut state = start();
        assert_eq!((phase(state), amplitude(state), counter(state)), (WOBBLING, 1 << 23, 0));
        for (index, (x, y, a)) in reference.iter().enumerate() {
            let (next, sx, sy) = tick(state);
            if phase(next) == WOBBLING {
                assert_eq!(scale(next), (sx, sy), "tick {index}: the draw reads the tick's scale back from the state");
            }
            let tolerance = 3.0 / 4096.0;
            assert!((f64::from(sx) / 4096.0 - f64::from(*x)).abs() < f64::from(tolerance), "tick {index}: x {sx} vs {x}");
            assert!((f64::from(sy) / 4096.0 - f64::from(*y)).abs() < f64::from(tolerance), "tick {index}: y {sy} vs {y}");
            assert!((f64::from(amplitude(next)) / 16_777_216.0 - f64::from(*a)).abs() < 1e-5, "tick {index}: a");
            assert_eq!(phase(next), if index + 1 == reference.len() { TEXT_PENDING } else { WOBBLING }, "tick {index}");
            state = next;
        }
        assert_eq!((phase(state), amplitude(state)), (TEXT_PENDING, 0));
        // 0.5 falls by 0.014 a tick (two steps of 0.007) while 0.8 of it is over 0.007: about 36 ticks, then the tail.
        assert!((35..=38).contains(&reference.len()), "{} ticks", reference.len());
    }

    #[test]
    fn the_squash_swings_about_one_and_conserves_the_sum() {
        let mut state = start();
        let mut widest = 0;
        loop {
            let (next, x, y) = tick(state);
            assert_eq!(x + y, 8192, "x grows as y shrinks");
            widest = widest.max((x - 4096).abs());
            state = next;
            if phase(state) != WOBBLING {
                break;
            }
        }
        // The first ticks swing about 0.5 * sin(2 pi / 7) at most: 0.49 * 0.97 or so, never beyond a.
        assert!(widest > 1500 && widest < 2048, "{widest}");
        assert_eq!(tick(state).1, 4096, "a settled stone is its own size");
    }

    #[test]
    fn only_a_slash_on_a_resting_stone_starts_a_wobble() {
        assert_eq!(on_hit(IDLE, 1 << 8), Some(start()));
        assert_eq!(on_hit(IDLE, 1 << 9), Some(start()));
        assert_eq!(on_hit(IDLE, 1 << 10), Some(start()));
        // The Deku Stick (1 << 1), the Kokiri jump slash (1 << 25) and the spin attacks (22..=24) have no reaction.
        assert_eq!(on_hit(IDLE, 1 << 1), None);
        assert_eq!(on_hit(IDLE, 1 << 25), None);
        assert_eq!(on_hit(IDLE, 1 << 22), None);
        assert_eq!(on_hit(start(), 1 << 8), None);
        assert_eq!(on_hit(pack(TEXT_PENDING, 0, 0), 1 << 8), None);
    }

    #[test]
    fn the_clock_text_prints_hours_and_minutes_as_the_original_does() {
        // CLOCK_TIME(10, 0) is 27307 (`(10 * 60) / 1440 * 0x10000 + 0.5`), the new save's time; the port keeps 12:00 (32768).
        assert_eq!(&clock_digits(27_307), b"10:00");
        assert_eq!(&clock_digits(0), b"00:00");
        assert_eq!(&clock_digits(65_535), b"23:59");
        // CLOCK_TIME(6, 30) = 17749 rounds down to 06:29 (389.99 minutes truncate), as the original's `s16` cast does; 12:00 is 32768.
        assert_eq!(&clock_digits(17_749), b"06:29");
        assert_eq!(&clock_digits(32_768), b"12:00");
        // Every time against the original's floating point: `(s16)(dayTime * (24 * 60 / 0x10000))`, hours from `/ 60`.
        for day_time in 0..=u16::MAX {
            let minutes_f = f32::from(day_time) * (24.0 * 60.0 / 65536.0);
            let hour = (minutes_f / 60.0) as i32;
            let minute = (minutes_f as i16 as i32) % 60;
            let want = [b'0' + (hour / 10) as u8, b'0' + (hour % 10) as u8, b':', b'0' + (minute / 10) as u8, b'0' + (minute % 10) as u8];
            assert_eq!(clock_digits(day_time), want, "dayTime {day_time}");
        }
        assert_eq!(clock_char(27_307, 2), b':');
        assert_eq!(clock_char(27_307, 9), b' ');
    }
}
