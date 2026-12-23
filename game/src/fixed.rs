//! Integer stand-ins for the float helpers OoT's gameplay code leans on
//! (`z_lib.c`, `sys_math_atan.c`, `sys_math3d.c`). No FPU on the PS1, so:
//!
//! * scalars that are `f32` in the decomp are **Q12** here (`1.0 == 4096`),
//!   which covers speeds (<= 8.5), lerp step scales, and trig;
//! * world positions the player/camera integrate are **Q8** (`1.0 == 256`),
//!   so a +-32767-unit scene still fits an `i32` with headroom;
//! * angles are OoT's s16 binang (65536 per revolution, 0 = +Z, 0x4000 = +X).
//!
//! `R_UPDATE_RATE` is 3 in the release game: every "per frame" step below is
//! one 20 Hz tick, exactly the rate `Player_Update` / `Camera_Update` run at.
//! The functions that OoT scales by `R_UPDATE_RATE * 0.5` (= 1.5) do so here
//! too, and say so.


use psx_math::Wide;
use crate::skeleton::sin16;
use crate::titlecam::atan2_s16 as atan2_raw;

/// Q12 one.
pub const ONE: i32 = 4096;

/// Whether stepping the 29-frame walk cycle by `step` (Q12 frames, from `before` to `after`, both already
/// wrapped into the cycle) carried it across a foot-down frame (3 or 17): the cue for a footstep sound.
/// Out of line: the walk cycles (the free run and the Z-target movements) live in code overlays whose
/// images fit their window with a few hundred bytes to spare.
#[inline(never)]
pub fn foot_down(before: i32, after: i32, step: i32) -> bool {
    let crossed = |point: i32| {
        if step >= 0 {
            if after >= before {
                before < point && point <= after
            } else {
                before < point || point <= after
            }
        } else if after <= before {
            after < point && point <= before
        } else {
            after < point || point <= before
        }
    };
    step != 0 && (crossed(3 * ONE) || crossed(17 * ONE))
}

/// `R_UPDATE_RATE * 0.5` in Q12 (1.5): the per-tick scale OoT applies to
/// animation and movement integration.
pub const UPDATE_SCALE: i32 = 6144;

/// Q12 sine of an s16 binang (`Math_SinS`). Out of line: a few calls a frame, inlined at 20 sites.
#[inline(never)]
pub fn sin(a: i16) -> i32 {
    sin16(a) as i32
}

/// Q12 cosine of an s16 binang (`Math_CosS`). Out of line, as [`sin`].
#[inline(never)]
pub fn cos(a: i16) -> i32 {
    sin(a.wrapping_add(0x4000))
}

/// `Math_Atan2S(x, y)`: the binang of the vector `(x, y)` measured from `x`'s
/// axis (so `Math_Atan2S(dz, dx)` is a world yaw with 0 = +Z, 0x4000 = +X --
/// exactly `Math_Vec3f_Yaw`). Arguments are plain integers; keep them within
/// +-65534 (shift bigger deltas down first, the angle is scale-free).
#[inline(never)] // a few calls a frame; inlined at four sites (1.2 KB)
pub fn atan2s(x: i32, y: i32) -> i16 {
    atan2_raw(y, x) as i16
}

/// `Math_Vec3f_Yaw` on integer deltas.
#[inline]
pub fn yaw_of(dx: i32, dz: i32) -> i16 {
    atan2s(dz, dx)
}

/// Integer square root, non-negative `i32`: the SDK's exact root (0 for v <= 0). The Newton function this replaced returned
/// -2^30 at i32::MAX (x + 1 wrapped); every other input is equal (checked over all 2^32 inputs).
///
/// Out of line: the SDK root was inlined at seventeen sites (one copy serves them all; the call costs a few cycles of the root's
/// hundred or so).
#[inline(never)]
pub fn isqrt(v: i32) -> i32 {
    isqrt_u32(v.max(0) as u32) as i32
}

/// [`isqrt`] for a `u32` (the SDK's `isqrt_u32`), out of line for the same reason.
#[inline(never)]
pub fn isqrt_u32(v: u32) -> u32 {
    psx_math::int32::isqrt_u32(v)
}

/// `sqrt(a*a + b*b)` for |a|, |b| <= 32767 (pure i32).
#[inline]
pub fn hypot(a: i32, b: i32) -> i32 {
    isqrt(a * a + b * b)
}

/// Q12 multiply.
#[inline]
pub fn mul(a: i32, b: i32) -> i32 {
    Wide::mul(a, b).shr_i32(12)
}

/// Q12 divide (`a / b`), `b != 0`. Stays on the R3000's 32-bit divide when
/// `a << 12` fits; otherwise uses [`div_wide_i32`].
#[inline]
pub fn div(a: i32, b: i32) -> i32 {
    if a > -(1 << 19) && a < (1 << 19) {
        (a << 12) / b
    } else {
        div_wide_i32(Wide::of(a).shl_by(12), b)
    }
}

/// Wide numerator / 32-bit divisor, truncating toward zero, clamped to the
/// `i32` range; a zero divisor gives 0. Native `divu` through
/// [`crate::wdiv::div_sat`], no compiler-builtins call.
#[inline]
pub fn div_wide_i32(num: Wide, den: i32) -> i32 {
    crate::wdiv::div_sat(num, den)
}

/// `Math_StepToF`: step a Q12 value toward `target` by `step`, clamping at the
/// target. Returns true once the target is reached.
pub fn step_to(v: &mut i32, target: i32, step: i32) -> bool {
    if step != 0 {
        let s = if target < *v { -step } else { step };
        *v += s;
        if !Wide::mul(*v - target, s).is_negative() {
            *v = target;
            return true;
        }
    } else if target == *v {
        return true;
    }
    false
}

/// `Math_AsymStepToF`: like [`step_to`] with separate increase / decrease steps.
pub fn asym_step_to(v: &mut i32, target: i32, incr: i32, decr: i32) -> bool {
    let step = if target >= *v { incr } else { decr };
    step_to(v, target, step)
}

/// `Math_ScaledStepToS`: step an s16 angle toward `target` by `step *
/// R_UPDATE_RATE * 0.5` (the decomp scales this one by the update rate),
/// taking the short way round. Returns true once the target is reached.
pub fn scaled_step_to_s(v: &mut i16, target: i16, step: i16) -> bool {
    if step != 0 {
        let mut s = step as i32;
        if (v.wrapping_sub(target) as i16) > 0 {
            s = -s;
        }
        // (s16)(step * 1.5)
        *v = v.wrapping_add(((s * 3) / 2) as i16);
        if ((v.wrapping_sub(target) as i16) as i32 * s) >= 0 {
            *v = target;
            return true;
        }
    } else if target == *v {
        return true;
    }
    false
}

/// `Math_SmoothStepToS`: move an s16 angle by `(target - v) / scale` (s16 maths), held within `step`; a move smaller than `min_step`
/// becomes `min_step`, landing on the target when it would pass it.
// All callers use constant steps in the Forest and Player images. Keep the
// specialised arithmetic there instead of linking a generic resident divide.
#[inline(always)]
pub fn smooth_step_to_s(v: &mut i16, target: i16, scale: i16, step: i16, min_step: i16) {
    if *v == target {
        return;
    }
    let diff = target.wrapping_sub(*v);
    let size = diff / scale;
    if size > min_step || size < -min_step {
        *v = v.wrapping_add(size.clamp(-step, step));
    } else if diff >= 0 {
        *v = v.wrapping_add(min_step);
        if target.wrapping_sub(*v) <= 0 {
            *v = target;
        }
    } else {
        *v = v.wrapping_sub(min_step);
        if target.wrapping_sub(*v) >= 0 {
            *v = target;
        }
    }
}

/// Shortest signed s16 difference `a - b`.
#[inline]
pub fn angle_diff(a: i16, b: i16) -> i16 {
    a.wrapping_sub(b)
}

/// `CLAMP` on i32.
#[inline]
pub fn clamp(v: i32, lo: i32, hi: i32) -> i32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}
