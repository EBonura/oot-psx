//! Projection validity for the saturated PS1 GTE screen lanes.
pub const BAD_XY: u32 = 0x8000_8000;

/// Each GTE SXY halfword is a sign-extended coordinate in -1024..=1023.
/// Reject the three edge values and SZ=0 before any packet sees the word.
#[inline(always)]
pub fn checked_xy(xy: u32, sz: u16) -> u32 {
    // The low 11 bits of {1023, -1024, -1023} are consecutive. The two
    // additions disagree at bit 11 just in that interval. A lane is at
    // most 2047 + 1025 so no carry can cross into its neighbour.
    let x = xy & 0x07ff_07ff;
    let bad = ((x + 0x0401_0401) ^ (x + 0x03fe_03fe)) & 0x0800_0800;
    // Toggle the sign of every rejected lane, or at least Y for zero Z.
    // Combining the flags before XOR keeps coincident failures marked.
    let behind = u32::from(sz).wrapping_sub(1) & 0x0800_0000;
    xy ^ ((bad | behind) << 4)
}

/// Adding 1024 leaves each usable coordinate in 2..=2047, including
/// the possible carry from negative X to Y. A flipped sign in either
/// halfword sets bit 15 after biasing. Empty entries use BAD_XY.
#[inline(always)]
pub fn any_bad(a: u32, b: u32, c: u32) -> bool {
    const BIAS: u32 = 0x0400_0400;
    const OUT: u32 = 0xF800_F800;
    (a.wrapping_add(BIAS) | b.wrapping_add(BIAS) | c.wrapping_add(BIAS)) & OUT != 0
}

#[cfg(test)]
#[test]
fn every_gte_screen_pair_matches_the_independent_axis_tests() {
    assert!(any_bad(0, BAD_XY, 0));
    for x in -1024i32..=1023 {
        for y in -1024i32..=1023 {
            let xy = (x as u16 as u32) | ((y as u32) << 16);
            let bad = x.abs() >= 1023 || y.abs() >= 1023;
            let word = checked_xy(xy, 1);
            assert_eq!(word, checked_xy(xy, u16::MAX));
            if !bad { assert_eq!(word, xy); }
            assert_eq!(any_bad(word, 0, 0), bad);
            assert_eq!(any_bad(0, word, 0), bad);
            assert_eq!(any_bad(0, 0, word), bad);
            assert!(any_bad(0, 0, checked_xy(xy, 0)));
        }
    }
}
