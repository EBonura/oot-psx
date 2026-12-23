//! SKM v4 material words. Payload colors use the GPU's R | G<<8 | B<<16 order.
//! Constant texture factors are already baked; only flat SHADE is dynamic.

pub const SHADED_FLAT: u32 = 1 << 24;
pub const KOKIRI_BLADE_LINEAR: u32 = 2 << 24;

pub fn kokiri_blade_linear(slot:u8) -> u32 { KOKIRI_BLADE_LINEAR | u32::from(slot) }

#[inline]
pub fn textured(slot: u8) -> u32 {
    slot as u32
}

#[inline]
pub fn shaded_flat(rgb: [u8; 3]) -> u32 {
    SHADED_FLAT | rgb[0] as u32 | ((rgb[1] as u32) << 8) | ((rgb[2] as u32) << 16)
}

/// Textured words reserve payload bits8..23. The only supported tagged word
/// is flat SHADE times the stored RGB; every other high-byte flag is invalid.
#[inline]
pub fn valid(word: u32, textures: usize) -> bool {
    match word >> 24 {
        0 => word & 0x00FF_FF00 == 0 && (word as usize) < textures,
        1 => true,
        2 => word & 0x00FF_FF00 == 0 && (word as u8 as usize) < textures,
        _ => false,
    }
}

/// Original textured packet rounding: halve SHADE before applying actor tint.
/// The common cache stays unchanged; rare flat faces recompute full SHADE.
#[inline]
pub fn packet_color(shade: u32, tint: (u8, u8, u8)) -> u32 {
    let channel = |s: u32, t: u8| (((s & 255) >> 1) * t as u32) >> 7;
    channel(shade, tint.0)
        | (channel(shade >> 8, tint.1) << 8)
        | (channel(shade >> 16, tint.2) << 16)
}

/// Apply the constant color to the full dynamic SHADE, then the actor tint.
/// Division by255 matches the existing cook-time intensity tint convention.
#[inline]
pub fn flat_color(shade: u32, material: u32, tint: (u8, u8, u8)) -> (u8, u8, u8) {
    let channel =
        |s: u32, c: u32, t: u8| (((s & 255) * (c & 255) / 255 * t as u32) >> 7).min(255) as u8;
    (
        channel(shade, material, tint.0),
        channel(shade >> 8, material >> 8, tint.1),
        channel(shade >> 16, material >> 16, tint.2),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_textured_channel_retains_original_rounding() {
        for shade in 0..=255u32 {
            for tint in 0..=255u8 {
                let input = shade | (shade << 8) | (shade << 16);
                let old = ((shade >> 1) * tint as u32) >> 7;
                assert_eq!(
                    packet_color(input, (tint, tint, tint)),
                    old | (old << 8) | (old << 16)
                );
            }
        }
    }

    #[test]
    fn flat_uses_full_odd_shade_and_preserves_channel_order() {
        assert_eq!(
            flat_color(0x00FF_017F, shaded_flat([17, 255, 1]), (128, 128, 128)),
            (8, 1, 1)
        );
        assert_eq!(
            flat_color(0x00FF_FFFF, shaded_flat([255; 3]), (255, 255, 255)),
            (255, 255, 255)
        );
        for shade in 0..=255u32 {
            for color in 0..=255u32 {
                assert_eq!(
                    flat_color(shade, shaded_flat([color as u8, 0, 0]), (128, 128, 128)).0,
                    (shade * color / 255) as u8
                );
            }
        }
    }

    #[test]
    fn tags_reserved_bits_and_slot_bounds_are_closed() {
        assert!(valid(textured(127), 128));
        assert!(!valid(textured(127), 127));
        assert!(!valid(0x0000_0100, 128));
        assert!(!valid(0x0001_0000, 128));
        assert!(valid(shaded_flat([255, 0, 17]), 0));
        assert!(valid(kokiri_blade_linear(127),128));
        assert!(!valid(kokiri_blade_linear(127),127));
        assert!(!valid(kokiri_blade_linear(0)|0x100,128));
        for tag in 3..=255u32 {
            assert!(!valid(tag << 24, 128));
        }
    }
}
