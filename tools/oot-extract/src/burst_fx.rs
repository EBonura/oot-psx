//! `EffectSsStone1`'s pictures (`z_eff_ss_stone1.c`) from `gameplay_keep`: `gUnknownEffStone1Tex` to `4Tex`, IA8 32 x 32, back to back
//! with four more before `gUnknownEffStoneDL`. Those last four hold 3% of the light, in specks that half size rounds to almost nothing.
//!
//! Section `STN1`, last in the hit marks' blob: the four at half size (the intensity of each 2 x 2 block averaged), side by side,
//! 64 x 16, 4-bit, low nibble first, for the free cell beside the dust puffs (`game/src/vram_map.rs` `FX_BURST`).

const DL: usize = 0x2A330;
const TEX: usize = DL - 8 * 32 * 32;

/// The section (with its magic) from `gameplay_keep`.
pub fn cook(keep: &[u8]) -> Option<Vec<u8>> {
    // The list opens with the billboard matrix and G_TEXTURE, then sets segment 8 as its picture (IA8, loaded by halfwords).
    if keep.get(DL..DL + 4)? != [0xDA, 0x38, 0, 1] || keep.get(DL + 16..DL + 24)? != [0xFD, 0x70, 0, 0, 8, 0, 0, 0] {
        return None;
    }
    let mut out = b"STN1".to_vec();
    for y in 0..16 {
        for byte in 0..32 {
            let level = |x: usize| {
                let (frame, x) = (x / 16, x % 16);
                let at = |dx: usize, dy: usize| u32::from(keep[TEX + frame * 1024 + (2 * y + dy) * 32 + 2 * x + dx] >> 4);
                ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8
            };
            out.push(level(2 * byte) | level(2 * byte + 1) << 4);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_four_pictures_side_by_side() {
        let mut keep = vec![0u8; DL + 24];
        assert_eq!(cook(&keep), None);
        keep[DL..DL + 4].copy_from_slice(&[0xDA, 0x38, 0, 1]);
        keep[DL + 16..DL + 24].copy_from_slice(&[0xFD, 0x70, 0, 0, 8, 0, 0, 0]);
        // Picture 2, texels (6..7, 10..11): intensity 12, alpha 3. Half size: texel (3, 5), the strip's 32 + 3.
        for at in [10 * 32 + 6, 10 * 32 + 7, 11 * 32 + 6, 11 * 32 + 7] {
            keep[TEX + 2 * 1024 + at] = 0xC3;
        }
        let out = cook(&keep).unwrap();
        assert_eq!((out.len(), &out[..4]), (4 + 512, &b"STN1"[..]));
        let lit: Vec<_> = out[4..].iter().enumerate().filter(|(_, &b)| b != 0).collect();
        assert_eq!(lit, [(5 * 32 + 17, &0xC0)]);
    }
}
