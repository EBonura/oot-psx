//! A skeleton draw's scale ratio for `room::set_skel_scale_ratio`. The renderer computes each limb matrix cell as
//! `(cell << SKEL_VSHIFT) * numerator` before its division by `scale * denominator` (`room::limb_xf_ratio`), and a close-up folds
//! the view by multiplying the numerator by up to 32 (`room::skel_fold_shift`, `SKEL_FOLD_SHIFT_MAX`). Gohma's draw passes her
//! scale in millionths (`Actor_SetScale(0.01)`, `BossGoma_Init`, as 10000 / 10000): once folded that product overflowed, and
//! every limb was drawn under a wrapped rotation, apart from the body. The Deku Babas, the Skulltulas and the wall Skulltula pass
//! theirs the same way. The ratio is handed over in lowest terms, which leaves every cell that did not overflow unchanged, and
//! under [`TERM_MAX`], so no fold can overflow a cell. Inlined into each caller, so every owner image carries its own copy.

/// `room::SKEL_VSHIFT`.
pub const VSHIFT: u32 = 2;
/// `room::SKEL_FOLD_SHIFT_MAX`.
pub const FOLD_MAX: u32 = 5;
/// Largest ratio term: a cell of up to 2^15, shifted by the vertex shift, times it at the largest fold stays inside an `i32`.
pub const TERM_MAX: i32 = i32::MAX >> (15 + VSHIFT + FOLD_MAX);

/// `numerator / denominator` in lowest terms, halved (both terms) while either is above [`TERM_MAX`].
#[inline(always)]
pub const fn lowest(numerator: i32, denominator: i32) -> (i32, i32) {
    let mut n = if numerator > 1 { numerator } else { 1 };
    let mut d = if denominator > 1 { denominator } else { 1 };
    let (mut a, mut b) = (n, d);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    n /= a;
    d /= a;
    while n > TERM_MAX || d > TERM_MAX {
        n = if n > 1 { n >> 1 } else { 1 };
        d = if d > 1 { d >> 1 } else { 1 };
    }
    (n, d)
}
