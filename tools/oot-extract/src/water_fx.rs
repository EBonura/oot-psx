//! The water's soft sprites (`z_eff_ss_g_splash.c`, `z_eff_ss_g_ripple.c`, `z_eff_ss_bubble.c`) from `gameplay_keep`: `gEffWaterSplash1Tex`
//! to `8Tex` (I8 32 x 40), `gEffWaterRippleTex` (I8 64 x 64) and the two bubbles (IA8 16 x 16).
//!
//! Section `WFX1`, after the death effects' in the hit marks' blob, each part 4-bit, low nibble first, as it goes to VRAM:
//! * the splashes, four to a row of 32 x 32 cells (their 40 rows over 32), 128 x 64;
//! * the ripple with its rows halved (it lies flat), 64 x 32;
//! * the bubbles side by side without their first and last rows, 32 x 14: 0 clear, 1..7 the intensity where the alpha is about a half,
//!   8..15 where it is nearly full (`room::fx::init_water` has the palette).

const SPLASH: usize = 0x25A90;
const SPLASH_DL: usize = 0x28290;
const RIPPLE: usize = 0x24950;
const RIPPLE_DL: usize = 0x25950;
const BUBBLE: usize = 0x5B2E0;
const BUBBLE_DL: usize = 0x1A600;

/// The section (with its magic) from `gameplay_keep`.
pub fn cook(keep: &[u8]) -> Option<Vec<u8>> {
    // Each list names its picture: segment 8 (I8) for the splashes, the ripple itself, segment 8 (IA8, loaded by halfwords) for the bubbles.
    let settimg = |dl: usize, at: usize, want: [u8; 8]| (keep.get(dl + at..dl + at + 8) == Some(&want[..])).then_some(());
    settimg(SPLASH_DL, 0x10, [0xFD, 0x90, 0, 0, 8, 0, 0, 0])?;
    settimg(RIPPLE_DL, 0x8, [0xFD, 0x90, 0, 0, 4, 0x02, 0x49, 0x50])?;
    settimg(BUBBLE_DL, 0x28, [0xFD, 0x70, 0, 0, 8, 0, 0, 0])?;
    let mut out = b"WFX1".to_vec();
    let mut splashes = vec![0u8; 128 * 64];
    for f in 0..8 {
        let tex = squash(keep.get(SPLASH + f * 32 * 40..)?.get(..32 * 40)?, 32, 40, 32);
        for (i, v) in tex.into_iter().enumerate() {
            splashes[(f / 4 * 32 + i / 32) * 128 + f % 4 * 32 + i % 32] = v;
        }
    }
    pack(&mut out, &splashes);
    pack(&mut out, &squash(keep.get(RIPPLE..RIPPLE + 64 * 64)?, 64, 64, 32));
    let mut bubbles = vec![0u8; 32 * 14];
    for f in 0..2 {
        let tex = keep.get(BUBBLE + f * 256..BUBBLE + f * 256 + 256)?;
        for y in 0..14 {
            for x in 0..16 {
                // `gEffBubbleVtx` runs s from right to left.
                let b = tex[(y + 1) * 16 + 15 - x];
                let (i, a) = (u32::from(b >> 4), b & 15);
                bubbles[y * 32 + f * 16 + x] = match a {
                    0..=2 => 0,
                    3..=9 => 1 + ((i * 6 + 7) / 15) as u8,
                    _ => 8 + ((i * 7 + 7) / 15) as u8,
                };
            }
        }
    }
    pack(&mut out, &bubbles);
    Some(out)
}

/// An I8 picture's rows averaged down to `to` rows, as 4-bit levels.
fn squash(tex: &[u8], w: usize, from: usize, to: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(w * to);
    for y in 0..to {
        for x in 0..w {
            // In units of 1 / (from * to) of the picture: the source rows this one covers, by how much of each.
            let (top, bottom) = (y * from, (y + 1) * from);
            let sum: usize = (top / to..bottom.div_ceil(to))
                .map(|r| (bottom.min((r + 1) * to) - top.max(r * to)) * usize::from(tex[r * w + x]))
                .sum();
            out.push(((sum * 15 + from * 255 / 2) / (from * 255)) as u8);
        }
    }
    out
}

fn pack(out: &mut Vec<u8>, levels: &[u8]) {
    out.extend(levels.chunks_exact(2).map(|p| p[0] | p[1] << 4));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squash_keeps_flat_levels_and_weighs_split_rows() {
        assert_eq!(squash(&[255; 5 * 2], 2, 5, 4), [15; 8]);
        // Five rows over four, the second one full: a fifth of the first row of the result, three fifths of the second.
        let tex = [0, 255, 0, 0, 0];
        assert_eq!(squash(&tex, 1, 5, 4), [3, 9, 0, 0]);
    }
}
