//! Exact divisions of a wide numerator by a 32-bit divisor, built from the R3000's native `divu` and
//! no compiler-builtins call.
//!
//! The numerator is a `psx_math::Wide` (a `mult` product plus carry adds). `Wide` has no division
//! on purpose, so this module splits the magnitude into its two words and divides those with
//! 32-bit operations only. One shared copy per rounding rule, `#[inline(never)]`: the callers are
//! off the per-frame hot path and a second copy would cost resident code.

use psx_math::{Wide, WideU};

/// Magnitude of `num` as two words, and whether it was negative.
#[inline(always)]
fn magnitude(num: Wide) -> (bool, WideU) {
    let a = num.abs();
    (num.is_negative(), WideU::from_parts(a.high() as u32, a.low_u32()))
}

/// Low word of `magnitude / divisor`. `divisor != 0`. The high word of the quotient is dropped (so it
/// wraps like `as u32`).
///
/// One shared copy, and a small one: a numerator that fits 32 bits is one `divu`, and the rest runs a
/// 32-step shift-subtract on the low word after one `divu` for the high word. The SDK's two-digit
/// divider is faster but is 1 KB of resident code, and these callers are all off the hot path.
#[inline(never)]
fn quotient_low(magnitude: WideU, divisor: u32) -> u32 {
    let hi = magnitude.high();
    let mut lo = magnitude.low();
    if hi == 0 {
        return lo / divisor;
    }
    let mut remainder = hi % divisor;
    for _ in 0..32 {
        let carry = remainder >> 31;
        remainder = (remainder << 1) | (lo >> 31);
        lo <<= 1;
        if carry != 0 || remainder >= divisor {
            remainder = remainder.wrapping_sub(divisor);
            lo |= 1;
        }
    }
    lo
}

/// `num / 2^shift` truncated toward zero (the `i64 / (1 << shift)` a compiler turns into a bias and an
/// arithmetic shift), for `shift < 63`.
#[inline(always)]
pub fn div_pow2(num: Wide, shift: u32) -> Wide {
    if num.is_negative() {
        num.add_w(Wide::ONE.shl_by(shift).plus(-1)).sar(shift)
    } else {
        num.sar(shift)
    }
}

/// `(a * b / c) as i32` for 32-bit operands: the SDK's native form, no shared copy needed.
#[inline(always)]
pub fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    psx_math::int32::mul_div_i32(a, b, c)
}

/// `(num / i64::from(den)) as i32` for every input: truncation toward zero,
/// the quotient's low 32 bits where it does not fit. Panics on `den == 0`,
/// like the expression it replaces.
#[inline(never)]
pub fn div_wrap(num: Wide, den: i32) -> i32 {
    let (negative_num, mag) = magnitude(num);
    let negative = negative_num != (den < 0);
    let q = quotient_low(mag, den.unsigned_abs());
    if negative {
        q.wrapping_neg() as i32
    } else {
        q as i32
    }
}

/// `num / den` truncated toward zero, clamped to the `i32` range instead of
/// wrapping. `den == 0` gives 0.
#[inline(never)]
pub fn div_sat(num: Wide, den: i32) -> i32 {
    if den == 0 {
        return 0;
    }
    let (negative_num, mag) = magnitude(num);
    let negative = negative_num != (den < 0);
    let divisor = den.unsigned_abs();
    if mag.high() >= divisor {
        return if negative { -i32::MAX } else { i32::MAX };
    }
    let q = quotient_low(mag, divisor).min(i32::MAX as u32) as i32;
    if negative {
        -q
    } else {
        q
    }
}

/// Round half away from zero: `(num + den/2) / den` for `num >= 0` and
/// `-((-num + den/2) / den)` otherwise, for `den > 0`. The shape of every
/// "round to nearest" divide in the skeleton code.
#[inline(never)]
pub fn div_round(num: Wide, den: i32) -> i32 {
    debug_assert!(den > 0);
    let divisor = den as u32;
    let (negative, mag) = magnitude(num);
    let q = quotient_low(mag.add(WideU::of(divisor / 2)), divisor);
    if negative {
        q.wrapping_neg() as i32
    } else {
        q as i32
    }
}

/// `num / den` rounded to nearest, ties away from zero, for any sign of either operand. The Q-format
/// quotient of the camera code, where a float divide rounded to nearest.
#[inline(never)]
pub fn div_nearest(num: Wide, den: i32) -> i32 {
    let (negative_num, mag) = magnitude(num);
    let negative = negative_num != (den < 0);
    let d = den.unsigned_abs();
    // floor((2 |num| + d) / (2 d)): the magnitude rounded half up, so the signed result is rounded
    // half away from zero.
    let q = quotient_low(mag.shl_by(1).add(WideU::of(d)), d * 2);
    if negative {
        q.wrapping_neg() as i32
    } else {
        q as i32
    }
}

/// `num / den` for a positive wide divisor, truncated toward zero, low 32
/// bits of the quotient. Exact when `den` fits `i32`; otherwise both operands
/// are shifted right until it does (a relative error below 2^-30 of the
/// quotient, for callers that only bucket or order by the result).
#[inline(never)]
pub fn div_fit(mut num: Wide, mut den: Wide) -> i32 {
    debug_assert!(den.is_positive());
    while den.to_i32().is_none() {
        den = den.sar(1);
        num = num.sar(1);
    }
    div_wrap(num, den.low())
}

/// [`div_round`] for a positive wide divisor, with [`div_fit`]'s scaling
/// when the divisor does not fit `i32`.
#[inline(never)]
pub fn div_round_fit(num: Wide, mut den: Wide) -> i32 {
    debug_assert!(den.is_positive());
    // Shift the magnitude, not the signed value, so rounding stays symmetric.
    let mut mag = num.abs();
    while den.to_i32().is_none() {
        den = den.sar(1);
        mag = mag.lshr(1);
    }
    let q = div_round(mag, den.low());
    if num.is_negative() {
        q.wrapping_neg()
    } else {
        q
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(n: i64) -> Wide {
        Wide::from_parts((n >> 32) as i32, n as u32)
    }

    fn next(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *seed >> 11 ^ *seed << 7
    }

    const EDGE_I64: [i64; 12] = [
        0, 1, -1, 2, -2, 0x7fff_ffff, -0x8000_0000, 0x1_0000_0000, -0x1_0000_0000,
        0x7fff_ffff_ffff_ffff, i64::MIN + 1, 0x1234_5678_9abc_def0,
    ];
    const EDGE_I32: [i32; 10] = [1, -1, 2, -2, 3, 32767, -32767, 0x7fff_ffff, i32::MIN, 409600];

    #[test]
    fn wrap_matches_wide_division() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for &n in &EDGE_I64 {
            for &d in &EDGE_I32 {
                assert_eq!(div_wrap(w(n), d), (n / i64::from(d)) as i32, "{n} / {d}");
            }
        }
        for i in 0..2_000_000u32 {
            let n = (next(&mut seed) as i64) >> (i % 61);
            let d = ((next(&mut seed) as i32) >> (i % 31)).max(i32::MIN + 1);
            if d == 0 {
                continue;
            }
            assert_eq!(div_wrap(w(n), d), (n / i64::from(d)) as i32, "{n} / {d}");
        }
    }

    #[test]
    fn sat_matches_the_shift_subtract_divider_it_replaces() {
        let mut seed = 0x51ed_2701_9a6b_cd13u64;
        let reference = |n: i64, d: i32| -> i32 {
            if d == 0 {
                return 0;
            }
            let q = n / i64::from(d);
            q.clamp(-i64::from(i32::MAX), i64::from(i32::MAX)) as i32
        };
        for &n in &EDGE_I64 {
            for &d in &EDGE_I32 {
                assert_eq!(div_sat(w(n), d), reference(n, d), "{n} / {d}");
            }
        }
        assert_eq!(div_sat(w(5), 0), 0);
        for i in 0..1_000_000u32 {
            let n = (next(&mut seed) as i64) >> (i % 61);
            let d = (next(&mut seed) as i32) >> (i % 31);
            assert_eq!(div_sat(w(n), d), reference(n, d), "{n} / {d}");
        }
    }

    #[test]
    fn round_matches_the_branching_form() {
        let mut seed = 0x0bad_5eed_1234_5678u64;
        let reference = |n: i64, d: i32| -> i32 {
            let d = i64::from(d);
            (if n >= 0 { (n + d / 2) / d } else { -((-n + d / 2) / d) }) as i32
        };
        for &n in &EDGE_I64 {
            for &d in EDGE_I32.iter().filter(|d| **d > 0) {
                if n.unsigned_abs() > (i64::MAX / 2) as u64 { continue; }
                assert_eq!(div_round(w(n), d), reference(n, d), "{n} / {d}");
            }
        }
        for i in 0..1_000_000u32 {
            let n = (next(&mut seed) as i64) >> (i % 62);
            let d = ((next(&mut seed) as i32) >> (i % 31)).max(1);
            assert_eq!(div_round(w(n), d), reference(n, d), "{n} / {d}");
        }
    }

    #[test]
    fn nearest_division_rounds_half_away_from_zero() {
        let mut seed = 0x2468_ace0_1357_9bdfu64;
        let reference = |n: i64, d: i32| -> i32 {
            let d = i64::from(d);
            let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
            let q = (2 * n.abs() + d) / (2 * d);
            (if n < 0 { -q } else { q }) as i32
        };
        for &n in &EDGE_I64 {
            for &d in &EDGE_I32 {
                if n.unsigned_abs() > (i64::MAX / 4) as u64 || d == i32::MIN { continue; }
                assert_eq!(div_nearest(w(n), d), reference(n, d), "{n} / {d}");
            }
        }
        assert_eq!(div_nearest(w(1), 2), 1);
        assert_eq!(div_nearest(w(-1), 2), -1);
        assert_eq!(div_nearest(w(3), 2), 2);
        assert_eq!(div_nearest(w(5), -2), -3);
        for i in 0..1_000_000u32 {
            let n = (next(&mut seed) as i64) >> (3 + i % 58);
            let d = ((next(&mut seed) as i32) >> (i % 31)).max(i32::MIN + 1);
            if d == 0 { continue; }
            assert_eq!(div_nearest(w(n), d), reference(n, d), "{n} / {d}");
        }
    }

    #[test]
    fn fit_forms_are_exact_while_the_divisor_fits() {
        let mut seed = 0x7f4a_7c15_9e37_79b9u64;
        for i in 0..1_000_000u32 {
            let n = (next(&mut seed) as i64) >> (i % 58);
            let d = i64::from(((next(&mut seed) as i32) >> (i % 31)).max(1));
            assert_eq!(div_fit(w(n), w(d)), (n / d) as i32, "{n} / {d}");
            let half = d / 2;
            let want = (if n >= 0 { (n + half) / d } else { -((-n + half) / d) }) as i32;
            if n.unsigned_abs() < (i64::MAX / 2) as u64 {
                assert_eq!(div_round_fit(w(n), w(d)), want, "{n} / {d}");
            }
        }
    }

    #[test]
    fn fit_forms_stay_close_for_a_wide_divisor() {
        let mut seed = 0x1234_5678_9abc_def1u64;
        for _ in 0..200_000u32 {
            let d = (next(&mut seed) >> 4) as i64 | (1 << 33);
            let n = d.wrapping_mul(((next(&mut seed) >> 40) as i64) - (1 << 22)) / 4096;
            let exact = n / d;
            let got = i64::from(div_fit(w(n), w(d)));
            assert!((got - exact).abs() <= 1 + exact.abs() / (1 << 20), "{n} / {d}: {got} vs {exact}");
        }
    }
}
