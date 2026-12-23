//! Exact fixed-point vertex colours for the room renderer.
type Rgb = (u8, u8, u8);

/// Halve the three byte lanes independently, stripping the GTE command byte.
#[inline(always)]
pub fn half_word(word: u32) -> u32 {
    (word >> 1) & 0x007F_7F7F
}

/// A shade times a prim colour, then halved: `((s * p) / 255) >> 1` per channel, the quotient without a division.
#[inline(always)]
pub fn prim_word(word: u32, prim: u32) -> u32 {
    let m = |shift: u32| {
        let v = (word >> shift & 255) * (prim >> shift & 255);
        (v + 1 + (v >> 8)) >> 9
    };
    m(0) | m(8) << 8 | m(16) << 16
}

#[inline]
pub fn tint(c: Rgb, t: u32) -> Rgb {
    (
        ((c.0 as u16 * (t as u8) as u16) >> 7) as u8,
        ((c.1 as u16 * ((t >> 8) as u8) as u16) >> 7) as u8,
        ((c.2 as u16 * ((t >> 16) as u8) as u16) >> 7) as u8,
    )
}

/// The white textured material dominates terrain. Skip the three products
/// for the normal model tint, retaining the pre-tint rounding for other tints.
#[inline]
pub fn white_shade(rgb: [u8; 3], t: u32) -> Rgb {
    let c = (rgb[0] >> 1, rgb[1] >> 1, rgb[2] >> 1);
    if t == 0x80_8080 {
        c
    } else {
        tint(c, t)
    }
}

/// One multiply per channel. The signed shift floors negative deltas, so
/// interpolating from bright to dark rounds exactly as the weighted sum.
#[inline]
pub fn fog_blend(c: Rgb, f: i32, target: Rgb) -> Rgb {
    let mix = |a: u8, b: u8| (a as i32 + (((b as i32 - a as i32) * f) >> 8)) as u8;
    (mix(c.0, target.0), mix(c.1, target.1), mix(c.2, target.2))
}

/// Per-channel saturating sum of the two GTE light passes. Carry-outs
/// become 0xff in their channel. Ignore the command byte in both words.
#[inline(always)]
pub fn add_lights(a: u32, b: u32) -> u32 {
    let (a, b) = (a & 0xffffff, b & 0xffffff);
    let sum = a + b;
    let carries = (sum ^ a ^ b) & 0x01010100;
    let saturated = carries - (carries >> 8);
    // Fill first as well as last: a 255 + carry would otherwise
    // borrow into the next channel when subtracting that carry.
    ((sum | saturated) - carries) | saturated
}

#[cfg(test)]
#[test]
fn saturating_light_sum_contains_each_channel_carry() {
    for a in 0..=255u32 {
        for b in 0..=255u32 {
            for k in [0u32,1,127,128,254,255] {
                let x = 0xff00_0000 | a | (k << 8) | (b << 16);
                let y = 0x3700_0000 | b | ((255-k) << 8) | (k << 16);
                let reference = (a+b).min(255) | 0xff00 | ((b+k).min(255)<<16);
                assert_eq!(add_lights(x,y),reference);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn prim_word_matches_the_division_for_every_pair() {
        for s in 0..=255u32 {
            for p in 0..=255u32 {
                let e = ((s * p) / 255) >> 1;
                assert_eq!(super::prim_word(0xFF00_0000 | s * 0x010101, p * 0x010101), e * 0x010101);
            }
        }
    }

    #[test]
    fn half_word_matches_every_rgb_and_ignores_the_command_byte() {
        for rgb in 0..=0x00ff_ffffu32 {
            let [r, g, b, _] = rgb.to_le_bytes();
            let expected = u32::from_le_bytes([r >> 1, g >> 1, b >> 1, 0]);
            assert_eq!(half_word(rgb), expected);
            assert_eq!(half_word(rgb | 0xff00_0000), expected);
        }
    }

    use super::*;

    #[test]
    fn fog_matches_weighted_sum_for_every_channel_pair_and_factor() {
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                for f in 0..=256 {
                    let expected =
                        |x: u8, y: u8| ((x as i32 * (256 - f) + y as i32 * f) >> 8) as u8;
                    assert_eq!(
                        fog_blend((a, b, a), f, (b, a, a)),
                        (expected(a, b), expected(b, a), a)
                    );
                }
            }
        }
    }

    #[test]
    fn neutral_tint_and_custom_tints_preserve_half_shade_rounding() {
        for a in 0..=255u8 {
            let rgb = [a, a.rotate_left(3), 255 - a];
            for t in 0..=255u32 {
                for packed in [t * 0x010101, t | (128 << 8) | ((255 - t) << 16)] {
                    let channel = |i: usize| {
                        (((rgb[i] >> 1) as u32 * ((packed >> (8 * i)) & 255)) >> 7) as u8
                    };
                    assert_eq!(
                        white_shade(rgb, packed),
                        (channel(0), channel(1), channel(2))
                    );
                }
            }
        }
    }
}
