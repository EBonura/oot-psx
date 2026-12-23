//! Fixed-point stand-ins for the decomp's `f32`, in the two formats the rest of the port already
//! uses: world lengths and positions in Q8 (`1.0 == 256`, the format of `Player::pos` and the
//! follow camera) and dimensionless scalars in Q12 (`1.0 == 4096`, the format of `fixed::ONE`).
//!
//! The PS1 has no FPU and no 64-bit ALU, so none of this touches `f32` or a 64-bit divide. A
//! multiply is one `mult` and a shift (rounded to nearest, ties away from zero); a divide is one
//! shared `wdiv::div_nearest` call. Squared lengths do not fit 32 bits, so `W * W` is an [`Sq`] (a
//! Q16 `psx_math::Wide` built from `mult` and carry adds) that is compared, summed and rooted, never divided.
//!
//! Overflow is not checked on the guest (it would cost a branch per operation). The host
//! differential tests in `tools/fixed-check` run with overflow checks on, over the ranges the game
//! reaches, which is where a format that is too narrow shows up.
//!
//! Angles stay what the original keeps them: `s16` binary angles (65536 per turn). Where the
//! decomp works in degrees (the camera's swing and fov limits) the value is an [`S`].

use core::ops::{Add, AddAssign, Div, Mul, MulAssign, Neg, Sub, SubAssign};

use psx_math::{Wide, WideU};

/// `1.0` in [`S`].
pub const ONE12: i32 = 4096;

/// A world length or coordinate in Q8.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
#[repr(transparent)]
pub struct W(pub i32);

/// A dimensionless scalar (rate, ratio, cosine, degrees, speed in units per tick) in Q12.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
#[repr(transparent)]
pub struct S(pub i32);

/// A squared world length in Q16 (`1.0 unit^2 == 65536`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
#[repr(transparent)]
pub struct Sq(pub Wide);

/// `product >> shift` rounded to nearest, ties away from zero.
#[inline(always)]
fn round_shr(product: Wide, shift: u32) -> i32 {
    let half = 1i32 << (shift - 1);
    if !product.is_negative() {
        product.plus(half).shr_i32(shift)
    } else {
        product.negate().plus(half).shr_i32(shift).wrapping_neg()
    }
}

impl W {
    pub const ZERO: W = W(0);
    pub const MAX: W = W(i32::MAX);
    /// Whole units (`3` is `3.0`).
    #[inline(always)]
    pub const fn units(n: i32) -> W {
        W(n << 8)
    }
    /// `num / den` units, rounded to nearest, for constants such as `8.5` (`ratio(17, 2)`).
    pub const fn ratio(num: i32, den: i32) -> W {
        // Constants only: |num| * 512 stays inside i32 for every literal the port passes.
        let magnitude = ((if num < 0 { -num } else { num }) * 256 * 2 + den) / (2 * den);
        W(if num < 0 { -magnitude } else { magnitude })
    }
    /// A whole-unit coordinate plus a hundredths part (skeleton pose positions are in 1/100 unit),
    /// rounded to nearest.
    #[inline(always)]
    pub fn centi(units: i32, hundredths: i32) -> W {
        W(crate::wdiv::div_nearest(Wide::mul(units * 100 + hundredths, 256), 100))
    }
    #[inline(always)]
    pub fn abs(self) -> W {
        W(self.0.abs())
    }
    #[inline(always)]
    pub fn min(self, other: W) -> W {
        if other.0 < self.0 { other } else { self }
    }
    #[inline(always)]
    pub fn max(self, other: W) -> W {
        if other.0 > self.0 { other } else { self }
    }
    /// `value as i32` on the f32: the whole units, toward zero.
    #[inline(always)]
    pub fn trunc(self) -> i32 {
        self.0 / 256
    }
    /// `(value as i32) as i16`.
    #[inline(always)]
    pub fn s16(self) -> i16 {
        (self.0 / 256) as i16
    }
    /// `self * q15 / 32767`, rounded to nearest, for a [`sin_q15`] factor.
    #[inline(always)]
    pub fn mul_q15(self, q15: i32) -> W {
        W(crate::wdiv::div_nearest(Wide::mul(self.0, q15), 32767))
    }
    /// `self * numerator / denominator` for integers, no intermediate overflow.
    #[inline(always)]
    pub fn scale(self, numerator: i32, denominator: i32) -> W {
        W(crate::wdiv::div_nearest(Wide::mul(self.0, numerator), denominator))
    }
}

impl S {
    pub const ZERO: S = S(0);
    pub const ONE: S = S(ONE12);
    /// `num / den`, rounded to nearest, for constants (`0.05` is `ratio(1, 20)`).
    pub const fn ratio(num: i32, den: i32) -> S {
        // Constants only: |num| * 8192 stays inside i32 for every literal the port passes.
        let magnitude = ((if num < 0 { -num } else { num }) * 4096 * 2 + den) / (2 * den);
        S(if num < 0 { -magnitude } else { magnitude })
    }
    #[inline(always)]
    pub const fn int(n: i32) -> S {
        S(n << 12)
    }
    #[inline(always)]
    pub fn abs(self) -> S {
        S(self.0.abs())
    }
    #[inline(always)]
    pub fn min(self, other: S) -> S {
        if other.0 < self.0 { other } else { self }
    }
    #[inline(always)]
    pub fn max(self, other: S) -> S {
        if other.0 > self.0 { other } else { self }
    }
    /// `value as i32` on the f32: toward zero.
    #[inline(always)]
    pub fn trunc(self) -> i32 {
        self.0 / 4096
    }
    /// `self * num / den`, truncated toward zero in Q12. A float `x * 0.4` that is later cast to an
    /// integer Q12 value is exactly this; rounding the constant to Q12 instead would bias it.
    #[inline(always)]
    pub fn mul_ratio(self, num: i32, den: i32) -> S {
        S(self.0 * num / den)
    }
    /// The same number as a length in Q8.
    #[inline(always)]
    pub fn to_w(self) -> W {
        W((self.0 + 8) >> 4)
    }
    /// An integer ratio `num / den` (either sign), rounded to nearest.
    #[inline(always)]
    pub fn of(num: i32, den: i32) -> S {
        S(crate::wdiv::div_nearest(Wide::mul(num, 4096), den))
    }
}

impl Sq {
    pub const ZERO: Sq = Sq(Wide::ZERO);
    pub const MAX: Sq = Sq(Wide::MAX);
    /// `n * n` for a constant length in whole units.
    pub const fn of_units(n: i32) -> Sq {
        Sq(Wide::mul(n, n).times(65536))
    }
    /// A squared length given directly in Q16 (`300 * 65536` is 300 square units).
    pub const fn from_q16(q16: i32) -> Sq {
        Sq(Wide::of(q16))
    }
    /// The square root as a length, rounded to nearest. Negative inputs give zero.
    #[inline(always)]
    pub fn sqrt(self) -> W {
        // isqrt(4 v) = floor(2 sqrt(v)); halving with +1 rounds to nearest.
        let v = if self.0.is_negative() { Wide::ZERO } else { self.0 };
        W(((isqrt64(WideU::from_parts(v.high() as u32, v.low_u32()).shl_by(2)) + 1) >> 1) as i32)
    }
}

/// `floor(sqrt(v))`, one shared copy.
#[inline(never)]
pub fn isqrt64(v: WideU) -> u32 {
    v.isqrt()
}

/// The same word read as unsigned (a squared length is never negative).
#[inline(always)]
pub fn unsigned(v: Wide) -> WideU {
    WideU::from_parts(v.high() as u32, v.low_u32())
}

macro_rules! lin_ops {
    ($t:ident) => {
        impl Add for $t {
            type Output = $t;
            #[inline(always)]
            fn add(self, o: $t) -> $t {
                $t(self.0 + o.0)
            }
        }
        impl Sub for $t {
            type Output = $t;
            #[inline(always)]
            fn sub(self, o: $t) -> $t {
                $t(self.0 - o.0)
            }
        }
        impl Neg for $t {
            type Output = $t;
            #[inline(always)]
            fn neg(self) -> $t {
                $t(-self.0)
            }
        }
        impl AddAssign for $t {
            #[inline(always)]
            fn add_assign(&mut self, o: $t) {
                self.0 = self.0 + o.0;
            }
        }
        impl SubAssign for $t {
            #[inline(always)]
            fn sub_assign(&mut self, o: $t) {
                self.0 = self.0 - o.0;
            }
        }
    };
}
lin_ops!(W);
lin_ops!(S);
lin_ops!(Sq);

/// length * scalar -> length
impl Mul<S> for W {
    type Output = W;
    #[inline(always)]
    fn mul(self, s: S) -> W {
        W(round_shr(Wide::mul(self.0, s.0), 12))
    }
}
/// scalar * length -> length
impl Mul<W> for S {
    type Output = W;
    #[inline(always)]
    fn mul(self, w: W) -> W {
        w * self
    }
}
/// scalar * scalar -> scalar
impl Mul for S {
    type Output = S;
    #[inline(always)]
    fn mul(self, o: S) -> S {
        S(round_shr(Wide::mul(self.0, o.0), 12))
    }
}
impl MulAssign<S> for W {
    #[inline(always)]
    fn mul_assign(&mut self, s: S) {
        *self = *self * s;
    }
}
impl MulAssign<S> for S {
    #[inline(always)]
    fn mul_assign(&mut self, s: S) {
        *self = *self * s;
    }
}
/// length * length -> squared length
impl Mul for W {
    type Output = Sq;
    #[inline(always)]
    fn mul(self, o: W) -> Sq {
        Sq(Wide::mul(self.0, o.0))
    }
}
/// length / scalar -> length
impl Div<S> for W {
    type Output = W;
    #[inline(always)]
    fn div(self, s: S) -> W {
        W(crate::wdiv::div_nearest(Wide::mul(self.0, 4096), s.0))
    }
}
/// length / length -> scalar (a ratio)
impl Div for W {
    type Output = S;
    #[inline(always)]
    fn div(self, o: W) -> S {
        S(crate::wdiv::div_nearest(Wide::mul(self.0, 4096), o.0))
    }
}
/// scalar / scalar -> scalar
impl Div for S {
    type Output = S;
    #[inline(always)]
    fn div(self, o: S) -> S {
        S(crate::wdiv::div_nearest(Wide::mul(self.0, 4096), o.0))
    }
}
impl Mul<i32> for W {
    type Output = W;
    #[inline(always)]
    fn mul(self, n: i32) -> W {
        W(self.0 * n)
    }
}
impl Mul<i32> for S {
    type Output = S;
    #[inline(always)]
    fn mul(self, n: i32) -> S {
        S(self.0 * n)
    }
}
impl Div<i32> for W {
    type Output = W;
    #[inline(always)]
    fn div(self, n: i32) -> W {
        W(crate::wdiv::div_nearest(Wide::of(self.0), n))
    }
}
impl Div<i32> for S {
    type Output = S;
    #[inline(always)]
    fn div(self, n: i32) -> S {
        S(crate::wdiv::div_nearest(Wide::of(self.0), n))
    }
}

/// `a . b` of two vectors of lengths, as a squared-length quantity.
#[inline(always)]
pub fn dot(a: [W; 3], b: [W; 3]) -> Sq {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline(always)]
pub fn sub3(a: [W; 3], b: [W; 3]) -> [W; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `|v|` of a vector of lengths.
#[inline(always)]
pub fn length(v: [W; 3]) -> W {
    dot(v, v).sqrt()
}

/// A world coordinate built from a skeleton limb: the actor origin in Q8, the limb position in
/// 1/100 unit, and a rotated offset (`sum r * offset`, Q12 times 1/100 unit). The original adds
/// them as `origin + (position + offset / 4096) / 100`.
#[inline(always)]
pub fn from_limb(origin_q8: i32, position_centi: i32, rotated_offset: i32) -> W {
    W(origin_q8 + crate::wdiv::div_nearest(Wide::mul(position_centi, 4096).plus(rotated_offset).times(256), 4096 * 100))
}

/// A limb position of the player's pose (hundredths of a unit) as a world position in Q8, from the player's own Q8 position.
#[inline(always)]
pub fn from_link_hand(origin_q8: i32, position_centi: i32) -> i32 {
    from_limb(origin_q8, position_centi, 0).0
}

/// A finite `f32`, given as its bit pattern, as a rounded Q16 value; `None` for NaN, infinities and
/// anything outside +-32768. Integer arithmetic only, for cooked data that stores `f32`.
#[optimize(size)]
pub fn q16_from_f32_bits(bits: u32) -> Option<i32> {
    let exponent = ((bits >> 23) & 0xff) as i32;
    if exponent == 0xff {
        return None;
    }
    if exponent == 0 {
        return Some(0);
    }
    let mantissa = Wide::of(((bits & 0x7f_ffff) | 0x80_0000) as i32);
    // value = mantissa * 2^(exponent - 150); in Q16 that is mantissa * 2^(exponent - 134).
    let shift = exponent - 134;
    let magnitude = if shift >= 0 {
        if shift >= 32 {
            return None;
        }
        mantissa.shl_by(shift as u32)
    } else if -shift >= 40 {
        Wide::ZERO
    } else {
        mantissa.add_w(Wide::ONE.shl_by((-shift - 1) as u32)).sar((-shift) as u32)
    };
    let magnitude = magnitude.to_i32()?;
    Some(if bits >> 31 != 0 { -magnitude } else { magnitude })
}

/// The view-space position of a Q8 world point: `translation + (rotation . position) / 4096`, with the
/// whole-unit translation and the Q12 rotation rows of the gameplay projector.
#[inline(always)]
pub fn view_of(position: [W; 3], rotation: [[i16; 3]; 3], translation: [i32; 3]) -> [W; 3] {
    core::array::from_fn(|row| {
        let dot = Wide::mul(i32::from(rotation[row][0]), position[0].0)
            .mul_add(i32::from(rotation[row][1]), position[1].0)
            .mul_add(i32::from(rotation[row][2]), position[2].0);
        W::units(translation[row]) + W(dot.plus(2048).shr_i32(12))
    })
}

/// `(view.x * plane / z + 160, view.y * plane / z + 120)` for a view-space point, with `z` at least one
/// unit, each coordinate truncated toward zero like the float expression and then wrapped to `i16`.
#[inline(always)]
pub fn project_screen(view: [W; 3], plane: u16) -> [i16; 2] {
    let z = view[2].max(W::units(1)).0;
    let plane = i32::from(plane);
    [
        crate::wdiv::div_wrap(Wide::mul(view[0].0, plane).mul_add(160, z), z) as i16,
        crate::wdiv::div_wrap(Wide::mul(view[1].0, plane).mul_add(120, z), z) as i16,
    ]
}

/// Shared actor focus projection for targeting and NPC talk. Keep one resident
/// copy across overlays. Each caller applies its own screen bounds.
#[inline(never)]
pub fn actor_screen_q8(focus: [i32; 3], rotation: &[[i16; 3]; 3], translation: &[i32; 3], plane: u16) -> [i16; 2] {
    project_screen(view_of(w3(focus), *rotation, *translation), plane)
}

/// `Actor_CullingVolumeTest` against the gameplay projector (`guPerspectiveF` near 10, far 12800), for a
/// view-space point: whether a sphere of radius `scale` at `view` is inside the volume, `distance` deep
/// and `downward` below. Each test is `value * (1 / w) < 1` with `w = max(z, 1)`, i.e. `value < w`.
#[inline(always)]
pub fn in_culling_volume(view: [W; 3], plane: u16, distance: W, scale: W, downward: W) -> bool {
    let plane = i32::from(plane);
    let x = W(crate::wdiv::mul_div(view[0].0, plane, 160));
    let y = W(-crate::wdiv::mul_div(view[1].0, plane, 120));
    let z = W(crate::wdiv::mul_div(view[2].0, 12810, 12790)) - W(5124);
    if z > -scale && z < distance + scale {
        let w = view[2].max(W::units(1));
        x.abs() - scale < w && y + downward > -w && y - scale < w
    } else {
        false
    }
}

/// A raw Q8 `[i32; 3]` as lengths.
#[inline(always)]
pub fn w3(v: [i32; 3]) -> [W; 3] {
    [W(v[0]), W(v[1]), W(v[2])]
}

/// Lengths as a raw Q8 `[i32; 3]`.
#[inline(always)]
pub fn raw3(v: [W; 3]) -> [i32; 3] {
    [v[0].0, v[1].0, v[2].0]
}

/// `Math_SinS` as a Q15 value (`1.0 == 32767`): the libultra table without the final float scale.
#[inline(always)]
pub fn sin_q15(angle: i16) -> i32 {
    i32::from(crate::karebaba::native::sin_raw(angle))
}

/// `Math_CosS` as a Q15 value.
#[inline(always)]
pub fn cos_q15(angle: i16) -> i32 {
    sin_q15(angle.wrapping_add(0x4000))
}

/// `Math_SinS` as a scalar.
#[inline(always)]
pub fn sin_s(angle: i16) -> S {
    S(crate::wdiv::div_nearest(Wide::mul(sin_q15(angle), 4096), 32767))
}

/// `Math_CosS` as a scalar.
#[inline(always)]
pub fn cos_s(angle: i16) -> S {
    sin_s(angle.wrapping_add(0x4000))
}

/// `tan` of a binang as a scalar (`sin / cos`); saturates where the cosine vanishes.
#[inline(always)]
pub fn tan_s(angle: i16) -> S {
    let c = cos_q15(angle);
    if c == 0 {
        return S(if sin_q15(angle) >= 0 { i32::MAX } else { i32::MIN });
    }
    S(crate::wdiv::div_nearest(Wide::mul(sin_q15(angle), 4096), c))
}

/// `CAM_DEG_TO_BINANG`: `(s16)(degrees * 182.04167 + 0.5)`, truncated toward zero after the add.
#[inline(always)]
pub fn deg_to_binang(deg: S) -> i16 {
    // 182.04167 is 65535 / 360; the 0.5 is 737280 / 1474560.
    crate::wdiv::div_wrap(Wide::mul(deg.0, 65535).plus(737_280), 1_474_560) as i16
}

/// `CAM_BINANG_TO_DEG`: `binang * (360.0001525 / 65535)`.
#[inline(always)]
pub fn binang_to_deg(angle: i16) -> S {
    S(crate::wdiv::div_nearest(Wide::mul(i32::from(angle), 1_474_560_625), 65_535_000))
}

/// `atan2` in `s16` binary angles, measured the way `Math_Atan2S(x, y)` does (0 along `+x`, `0x4000`
/// along `+y`). A minimax odd polynomial on the smaller-over-larger ratio, accurate to under one
/// binang; the original camera code used a float continued fraction for the same quantity.
/// `|x|, |y| < 2^30`.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
pub fn atan2_binang(x: i32, y: i32) -> i16 {
    if x == 0 && y == 0 {
        return 0;
    }
    let (ax, ay) = (x.unsigned_abs(), y.unsigned_abs());
    let (small, large, swapped) = if ay <= ax { (ay, ax, false) } else { (ax, ay, true) };
    // r in Q15, 0..=32768.
    let r = crate::wdiv::div_nearest(Wide::mul(small as i32, 32768), large as i32);
    let r2 = (r * r + 16384) >> 15;
    // atan(r) / (2 pi) * 65536, Horner in Q15 with the coefficients scaled by 65536 / (2 pi).
    // atan(x) ~ x (a1 + x^2 (a3 + x^2 (a5 + x^2 (a7 + x^2 a9)))), |error| < 1e-5 rad on [0, 1].
    // Each step is (acc * r2 + 16384) >> 15 on a product that can pass 32 bits.
    let step = |acc: i32, coefficient: i32| Wide::mul(acc, r2).plus(16384).shr_i32(15) + coefficient;
    let acc = step(step(step(step(A9, A7), A5), A3), A1);
    // acc is atan(r) / r in Q15 (radians); angle = r * acc, then to binang.
    let rad_q15 = Wide::mul(acc, r).plus(16384).shr_i32(15);
    // binang = rad * 65536 / (2 pi) = rad_q15 * 10430.378 / 32768 = rad_q15 * 333772 / 2^20.
    let mut a = Wide::mul(rad_q15, 333_772).plus(1 << 19).shr_i32(20);
    if swapped {
        a = 0x4000 - a;
    }
    let full = match (x >= 0, y >= 0) {
        (true, true) => a,
        (false, true) => 0x8000 - a,
        (false, false) => 0x8000 + a,
        (true, false) => 0x10000 - a,
    };
    full as i16
}
// Coefficients of the odd polynomial, Q15 (a1 = 0.9998660, a3 = -0.3302995, a5 = 0.1801410,
// a7 = -0.0851330, a9 = 0.0208351).
const A1: i32 = 32764;
const A3: i32 = -10823;
const A5: i32 = 5903;
const A7: i32 = -2790;
const A9: i32 = 683;

/// `Camera_LERPCeilF` and the camera's other linear steps: `current + (target - current) * scale`,
/// or `target` once the gap is under `minimum`.
#[inline(always)]
pub fn lerp_w(target: W, current: W, scale: S, minimum: W) -> W {
    let diff = target - current;
    if diff.abs() >= minimum {
        current + diff * scale
    } else {
        target
    }
}

/// [`lerp_w`] for scalars.
#[inline(always)]
pub fn lerp_s(target: S, current: S, scale: S, minimum: S) -> S {
    let diff = target - current;
    if diff.abs() >= minimum {
        current + diff * scale
    } else {
        target
    }
}

/// `OLib_ClampMaxDist`-style symmetric clamp: `value` limited to `[-maximum, maximum]`.
#[inline(always)]
pub fn clamp_signed(value: S, maximum: S) -> S {
    if value.abs() <= maximum {
        value
    } else if value.0 >= 0 {
        maximum
    } else {
        -maximum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_matches_the_float_expression() {
        let mut seed = 99u64;
        let mut next = |lo: f64, hi: f64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            lo + ((seed >> 33) as f64 / (1u64 << 31) as f64) * (hi - lo)
        };
        let mut off = 0;
        let trials = 200_000;
        for _ in 0..trials {
            let rotation: [[i16; 3]; 3] = core::array::from_fn(|_| core::array::from_fn(|_| next(-4096.0, 4096.0) as i16));
            let translation = [next(-3000.0, 3000.0) as i32, next(-3000.0, 3000.0) as i32, next(0.0, 4000.0) as i32];
            let position = [next(-3000.0, 3000.0) as f32, next(-300.0, 600.0) as f32, next(-3000.0, 3000.0) as f32];
            let position = position.map(|v| (v * 256.0).round() / 256.0);
            let plane = next(120.0, 320.0) as u16;
            let focus = position.map(|v| (v * 256.0) as i32);
            let got = actor_screen_q8(focus, &rotation, &translation, plane);
            assert_eq!(got, project_screen(view_of(w3(focus), rotation, translation), plane));
            // The float expression the integer evaluation replaced.
            let v: [f32; 3] = core::array::from_fn(|row| {
                translation[row] as f32 + (rotation[row][0] as f32 * position[0] + rotation[row][1] as f32 * position[1] + rotation[row][2] as f32 * position[2]) * (1.0 / 4096.0)
            });
            let inverse = if v[2] < 1.0 { 1.0 } else { 1.0 / v[2] };
            let want = [((v[0] * plane as f32 * inverse + 160.0) as i32) as i16, ((v[1] * plane as f32 * inverse + 120.0) as i32) as i16];
            if (i32::from(got[0]) - i32::from(want[0])).abs() > 1 || (i32::from(got[1]) - i32::from(want[1])).abs() > 1 {
                off += 1;
            }
        }
        // Only where the point is within a Q8 step of the eye plane can the two disagree by more than a pixel.
        assert!(off < trials / 500, "{off} of {trials} differ by more than a pixel");
    }

    #[test]
    fn culling_volume_and_limb_points_match_the_float_expressions() {
        let mut seed = 5u64;
        let mut next = |lo: f64, hi: f64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            lo + ((seed >> 33) as f64 / (1u64 << 31) as f64) * (hi - lo)
        };
        let (mut off, trials) = (0, 200_000);
        for _ in 0..trials {
            let rotation: [[i16; 3]; 3] = core::array::from_fn(|_| core::array::from_fn(|_| next(-4096.0, 4096.0) as i16));
            let translation = [next(-1500.0, 1500.0) as i32, next(-1500.0, 1500.0) as i32, next(-200.0, 1500.0) as i32];
            let position = [next(-1500.0, 1500.0) as f32, next(-300.0, 600.0) as f32, next(-1500.0, 1500.0) as f32].map(|v| (v * 256.0).round() / 256.0);
            let plane = next(120.0, 320.0) as u16;
            let (distance, scale, downward) = (next(100.0, 1200.0) as f32, next(5.0, 400.0) as f32, next(0.0, 800.0) as f32);
            let got = in_culling_volume(view_of(position.map(|v| W((v * 256.0) as i32)), rotation, translation), plane, W::units(distance as i32), W::units(scale as i32), W::units(downward as i32));
            // z_actor.c Actor_CullingVolumeTest as float.
            let view: [f32; 3] = core::array::from_fn(|row| translation[row] as f32
                + (rotation[row][0] as f32 * position[0] + rotation[row][1] as f32 * position[1] + rotation[row][2] as f32 * position[2]) * (1.0 / 4096.0));
            let projected = [view[0] * (plane as f32 / 160.0), -view[1] * (plane as f32 / 120.0), view[2] * (12810.0 / 12790.0) - (256000.0 / 12790.0)];
            let (distance, scale, downward) = (distance.trunc(), scale.trunc(), downward.trunc());
            let want = if projected[2] > -scale && projected[2] < distance + scale {
                let inv_w = if view[2] < 1.0 { 1.0 } else { 1.0 / view[2] };
                (projected[0].abs() - scale) * inv_w < 1.0 && (projected[1] + downward) * inv_w > -1.0 && (projected[1] - scale) * inv_w < 1.0
            } else {
                false
            };
            if got != want {
                off += 1;
            }
        }
        assert!(off < trials / 200, "{off} of {trials} culling decisions differ");
        // A skeleton limb point: origin + (position + rotated / 4096) / 100, in Q8.
        for (origin, pos, rotated) in [(5 * 256, 1234, 44_000_000), (-300 * 256, -8000, -12_345_678), (0, 0, 0), (123_456, 99, 4096 * 100)] {
            let want = origin as f64 + (f64::from(pos) + f64::from(rotated) / 4096.0) / 100.0 * 256.0;
            assert!((f64::from(from_limb(origin, pos, rotated).0) - want).abs() <= 0.51, "{origin} {pos} {rotated}");
        }
    }

    #[test]
    fn f32_bits_convert_to_q16() {
        for v in [0.0f32, 1.0, -1.0, 0.5, 3.14159, -100.25, 1234.5678, 0.00001, 32767.0, -32767.9, 1e-30] {
            let want = (f64::from(v) * 65536.0).round() as i64;
            assert_eq!(i64::from(q16_from_f32_bits(v.to_bits()).unwrap()), want, "{v}");
        }
        assert_eq!(q16_from_f32_bits(f32::NAN.to_bits()), None);
        assert_eq!(q16_from_f32_bits(f32::INFINITY.to_bits()), None);
        assert_eq!(q16_from_f32_bits(40000.0f32.to_bits()), None);
    }

    #[test]
    fn constants_round_to_nearest() {
        assert_eq!(S::ratio(1, 20), S(205));
        assert_eq!(S::ratio(11, 10), S(4506));
        assert_eq!(S::ratio(-1, 10), S(-410));
        assert_eq!(W::ratio(17, 2), W(2176));
        assert_eq!(W::ratio(1, 3), W(85));
        assert_eq!(W::centi(20, 25), W(5184));
    }

    #[test]
    fn products_and_quotients() {
        assert_eq!(W::units(10) * S::ratio(1, 2), W::units(5));
        assert_eq!(S::ONE * S::ONE, S::ONE);
        assert_eq!((W::units(3) * W::units(4)).0.low(), 12 * 65536);
        assert_eq!(W::units(10) / S::int(2), W::units(5));
        assert_eq!(W::units(1) / W::units(4), S::ratio(1, 4));
        assert_eq!(Sq::of_units(5).sqrt(), W::units(5));
        assert_eq!(length([W::units(3), W::units(0), W::units(4)]), W::units(5));
        // Rounding is to nearest, ties away from zero, in both signs.
        assert_eq!(W(3) * S::ratio(1, 2), W(2));
        assert_eq!(W(-3) * S::ratio(1, 2), W(-2));
    }
}

// The decomp math helpers the actor overlays share. Each overlay links its own copy into its own `.overlay.<owner>.text`
// section (an overlay cannot call another overlay's code), so these are macros over the section, not functions: the bodies
// are written once here and each owner expands them with its section name and the visibility its callers need.

/// `sin` and `cos` of an angle in the decomp's s16 units, as Q15, linked into `$section`.
#[macro_export]
macro_rules! decomp_trig {
    ($vis:vis, $section:expr) => {
        #[cfg_attr(target_arch = "mips", link_section = $section)]
        #[inline(never)]
        #[optimize(size)]
        $vis fn sin(a: i16) -> i32 { $crate::nf::sin_q15(a) }
        #[cfg_attr(target_arch = "mips", link_section = $section)]
        #[inline(never)]
        #[optimize(size)]
        $vis fn cos(a: i16) -> i32 { sin(a.wrapping_add(0x4000)) }
    };
}

/// `Math_Vec3f_Yaw` on Q8 deltas (the original halves both until they fit its 65000 pre-shift), linked into `$section`.
#[macro_export]
macro_rules! decomp_yaw {
    ($vis:vis, $section:expr) => {
        /// `Math_Vec3f_Yaw` on Q8 deltas.
        #[cfg_attr(target_arch = "mips", link_section = $section)]
        #[inline(never)]
        #[optimize(size)]
        $vis fn yaw_of(dx: $crate::nf::W, dz: $crate::nf::W) -> i16 {
            let (mut x, mut z) = (dx.0, dz.0);
            while x.abs() > 65000 || z.abs() > 65000 {
                x >>= 1;
                z >>= 1;
            }
            $crate::fixed::yaw_of(x, z)
        }
    };
}

/// `Rand_ZeroOne` as a Q12 scalar over the caller's LCG state, linked into `$section`.
#[macro_export]
macro_rules! decomp_rand01 {
    ($vis:vis, $section:expr) => {
        /// `Rand_ZeroOne` as a Q12 scalar.
        #[cfg_attr(target_arch = "mips", link_section = $section)]
        #[inline(never)]
        #[optimize(size)]
        $vis fn rand01(state: &mut u32) -> $crate::nf::S {
            *state = psx_fx::NrLcg::step(*state);
            $crate::nf::S(((*state & 0x007f_ffff) >> 11) as i32)
        }
    };
}

/// `Math_SmoothStepToS` without the difference it started from, linked into `$section`.
#[macro_export]
macro_rules! decomp_smooth {
    ($vis:vis, $section:expr) => {
        /// `Math_SmoothStepToS` (the difference it started from is not needed here).
        #[cfg_attr(target_arch = "mips", link_section = $section)]
        #[inline(never)]
        #[optimize(size)]
        $vis fn smooth(value: &mut i16, target: i16, scale: i16, amount: i16, minimum: i16) {
            let diff = target.wrapping_sub(*value);
            if *value != target {
                let size = diff / scale;
                if size > minimum || size < -minimum {
                    *value = value.wrapping_add(size.clamp(-amount, amount));
                } else if diff >= 0 {
                    *value = value.wrapping_add(minimum);
                    if target.wrapping_sub(*value) <= 0 { *value = target; }
                } else {
                    *value = value.wrapping_sub(minimum);
                    if target.wrapping_sub(*value) >= 0 { *value = target; }
                }
            }
        }
    };
}
