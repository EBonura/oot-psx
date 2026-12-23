//! `EffectSsHitMark`'s pictures (`z_eff_ss_hitmark.c`): `gEffHitMark1Tex` .. `gEffHitMark16Tex` in `gameplay_keep`, the white mark's
//! eight (`EFFECT_HITMARK_WHITE`, `sTextures[0..8]`) then the dust mark's eight (`EFFECT_HITMARK_DUST`, `sTextures[8..16]`).
//!
//! Each is I4 32x24; `gEffHitMarkDL` samples texels 0..24 of both axes (`gEffHitMarkVtx`'s s and t run 0 to 768, 10.5 fixed point),
//! so the cook keeps the left 24 columns. The texel is both the blend weight between `env` and `prim` and the alpha
//! (`Gfx_SetupDL_61Xlu`: `PRIMITIVE, ENVIRONMENT, TEXEL0, ENVIRONMENT` / `PRIMITIVE, 0, TEXEL0, 0`).
//!
//! Blob: `HMK1`, then the white strip and the dust strip: each 24 rows of the kind's eight pictures side by side (192 texels, 96 bytes
//! a row), 4-bit, low nibble first, ready for one VRAM upload of 48 x 24 halfwords. The death effects' section follows (`death_fx.rs`), then
//! the water's (`water_fx.rs`) and the burst's (`burst_fx.rs`).

use crate::rom::Rom;

/// `gEffHitMark1Tex`: the 24 pictures sit back to back (0x180 bytes each) right before `gEffHitMarkDL` (0x21C10).
const TEX: usize = 0x1F810;
const TEX_BYTES: usize = 32 * 24 / 2;
const DL: usize = 0x21C10;
pub const SIDE: usize = 24;
pub const FRAMES: usize = 8;
const ROW_BYTES: usize = SIDE * FRAMES / 2;

/// The strips of the white and the dust pictures from `gameplay_keep`.
pub fn extract(rom: &Rom) -> Option<Vec<u8>> {
    let keep = rom.file_by_name("gameplay_keep").ok()?;
    let mut blob = cook(&keep)?;
    blob.extend_from_slice(&crate::death_fx::cook(&keep)?);
    blob.extend_from_slice(&crate::water_fx::cook(&keep)?);
    blob.extend_from_slice(&crate::burst_fx::cook(&keep)?);
    Some(blob)
}

pub fn cook(keep: &[u8]) -> Option<Vec<u8>> {
    // `gEffHitMarkDL` opens with `G_TEXTURE` (0xD7) and then sets its image to segment 8 (`G_SETTIMG` 0xFD, I4, 0x08000000), which
    // the effect points at one of the pictures before it.
    if keep.get(DL)? != &0xD7 || keep.get(DL + 8..DL + 16)? != [0xFD, 0x90, 0, 0, 8, 0, 0, 0] {
        return None;
    }
    let mut out = b"HMK1".to_vec();
    for kind in 0..2 {
        let mut strip = vec![0u8; ROW_BYTES * SIDE];
        for frame in 0..FRAMES {
            let tex = keep.get(TEX + (kind * FRAMES + frame) * TEX_BYTES..)?.get(..TEX_BYTES)?;
            for y in 0..SIDE {
                for x in 0..SIDE {
                    let b = tex[(y * 32 + x) / 2];
                    let v = if x % 2 == 0 { b >> 4 } else { b & 15 };
                    let at = frame * SIDE + x;
                    strip[y * ROW_BYTES + at / 2] |= if at % 2 == 0 { v } else { v << 4 };
                }
            }
        }
        out.extend_from_slice(&strip);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_keep_the_left_24_columns_and_swap_the_nibbles() {
        let mut keep = vec![0u8; DL + 16];
        keep[DL] = 0xD7;
        keep[DL + 8..DL + 16].copy_from_slice(&[0xFD, 0x90, 0, 0, 8, 0, 0, 0]);
        // White picture 2, row 3: texel 0 = 0xA, texel 1 = 0x5, texel 24 (cut) = 0xF. Dust picture 1, row 0, texel 23 = 0x7.
        let w2 = TEX + 1 * TEX_BYTES + 3 * 16;
        keep[w2] = 0xA5;
        keep[w2 + 12] = 0xF0;
        keep[TEX + 8 * TEX_BYTES + 11] = 0x07;
        let blob = cook(&keep).unwrap();
        assert_eq!(&blob[..4], b"HMK1");
        assert_eq!(blob.len(), 4 + 2 * ROW_BYTES * SIDE);
        let white = &blob[4..4 + ROW_BYTES * SIDE];
        // Picture 1 starts at texel 24 of the strip (byte 12 of the row): low nibble 0xA, high 0x5.
        assert_eq!(white[3 * ROW_BYTES + 12], 0x5A);
        assert!(white[3 * ROW_BYTES + 24..3 * ROW_BYTES + 36].iter().all(|&b| b == 0));
        let dust = &blob[4 + ROW_BYTES * SIDE..];
        assert_eq!(dust[11], 0x70);
    }
}
