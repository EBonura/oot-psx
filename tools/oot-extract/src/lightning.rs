//! The lightning bolt of `Environment_DrawLightning` (z_kankyo.c): gameplay_keep's `gEffLightning1Tex` to `gEffLightning8Tex`, the eight
//! frames `gEffLightningDL` draws one after the other, side by side in one 4-bit texture.

use crate::model::Ps1Texture;

/// `gEffLightning1Tex` in gameplay_keep; the seven others follow it. `gEffLightningDL` loads each as I4, 32 x 96.
const FRAMES_OFF: usize = 0x2A3D0;
const FRAMES: usize = 8;
const FRAME_BYTES: usize = 32 * 96 / 2;
/// A frame's cooked width: the bolt is 13 to 18 pixels wide on screen, so half the texels a row are kept (each the mean of two).
const WIDE: usize = 16;
const TALL: usize = 96;
/// The sheet's height: a texture window is a power of two, so the rows under the frames are empty.
const SHEET_TALL: usize = 128;
/// The sky behind the bolts in the nightmare, as retail shows it.
const SKY: [u32; 3] = [11, 26, 40];

/// The bolt's frames as one additive texture. The display list draws `lerp(env, prim, texel)` (cyan to white) at alpha
/// `texel * 128 / 255` over the sky; the GPU adds, so each entry is what that adds to [`SKY`].
pub fn cook(keep: &[u8]) -> Ps1Texture {
    let mut pixels = vec![0u8; FRAMES * WIDE * SHEET_TALL / 2];
    for frame in 0..FRAMES {
        let texels = &keep[FRAMES_OFF + frame * FRAME_BYTES..][..FRAME_BYTES];
        for (at, pair) in texels.iter().enumerate() {
            let level = (u32::from(pair >> 4) + u32::from(pair & 15) + 1) / 2;
            let i = at / WIDE * FRAMES * WIDE + frame * WIDE + at % WIDE;
            pixels[i / 2] |= (level as u8) << (i % 2 * 4);
        }
    }
    let clut = (0..16u32)
        .map(|level| {
            let color = [255 * level / 15, 255, 255];
            let mut entry = 0u16;
            for c in 0..3 {
                let added = color[c].saturating_sub(SKY[c]) * level * 128 / (15 * 255);
                entry |= ((added + 4) >> 3).min(31) as u16 * (1 << (5 * c));
            }
            if entry == 0 { 0 } else { entry | 0x8000 }
        })
        .collect();
    Ps1Texture { width: (FRAMES * WIDE) as u16, height: SHEET_TALL as u16, format: 0, wrap_s: 2, wrap_t: 2, pixels, clut, mips: Vec::new() }
}
