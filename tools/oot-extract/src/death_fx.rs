//! The pictures of three soft-sprite effects from `gameplay_keep`, cooked for the free VRAM cells beside the hit marks
//! (`game/src/vram_map.rs` `FX_A`, `FX_B`, `FX_ROW`):
//!
//! * `EffectSsDeadDb`'s flame strip, `gEffEnemyDeathFlame1Tex` .. `10Tex` (I8 32x64 each, back to back at 0x2D480, right before
//!   `gEffEnemyDeathFlameDL` 0x32480);
//! * `EffectSsDust`'s puffs, `gDust1Tex` .. `8Tex` (I8 32x32 each at 0x572E0, after `gUnusedUpsideDownZeldaTex`);
//! * `EffectSsHahen`'s default fragment, `gWitheredLeafTex` (RGBA16 16x16 at 0xC160, drawn by `gEffFragments1DL` 0xC0D0).
//!
//! The cells hold 4,032 bytes, so the flame and dust pictures are kept at half their size (each 2x2 block averaged, then 0..15 for
//! the hit marks' palettes, which read the texel as `k / 15`): flames 16x32, puffs 16x16 without their first row (it is empty).
//! The leaf stays whole, as 15-bit colour.
//!
//! Section (appended to the hit marks' blob, read by `room::fx::init_hit_marks`): `DFX1`, then three VRAM rectangles in row order:
//! * `FX_A` (16 x 64 halfwords): flames 0..7, four to a band of 32 rows;
//! * `FX_B` (32 x 15 halfwords): puffs 0..7 side by side, rows 1..15;
//! * `FX_ROW` (32 x 16 halfwords): the leaf (16 halfwords a row), then flames 8 and 9 turned a quarter (the stored column is the
//!   flame's row, the stored row its column: 32 x 16 texels each).

const FLAME: usize = 0x2D480;
const FLAME_DL: usize = 0x32480;
const DUST: usize = 0x572E0;
const LEAF: usize = 0xC160;
const FRAGMENTS_DL: usize = 0xC0D0;

/// Bytes of the section after its magic.
pub const SECTION: usize = 16 * 64 * 2 + 32 * 15 * 2 + 32 * 16 * 2;

/// The I8 picture `w` wide at `at`, halved: the 0..15 index of each 2x2 block's mean.
fn halve(keep: &[u8], at: usize, w: usize, h: usize) -> Option<Vec<u8>> {
    let src = keep.get(at..at + w * h)?;
    let mut out = vec![0u8; (w / 2) * (h / 2)];
    for y in 0..h / 2 {
        for x in 0..w / 2 {
            let i = |dx: usize, dy: usize| u32::from(src[(2 * y + dy) * w + 2 * x + dx]);
            let mean = (i(0, 0) + i(1, 0) + i(0, 1) + i(1, 1) + 2) / 4;
            out[y * (w / 2) + x] = ((mean * 15 + 127) / 255) as u8;
        }
    }
    Some(out)
}

/// Put the 4-bit `v` at texel `x` of a row of 4-bit bytes (low nibble first).
fn put4(row: &mut [u8], x: usize, v: u8) {
    row[x / 2] |= if x % 2 == 0 { v & 15 } else { (v & 15) << 4 };
}

/// The section (with its magic) from `gameplay_keep`.
pub fn cook(keep: &[u8]) -> Option<Vec<u8>> {
    // `gEffEnemyDeathFlameDL` loads the billboard matrix (G_MTX 0xDA, segment 1), then sets segment 8 as its I8 image; the
    // fragment list opens with G_PIPESYNC, G_SETOTHERMODE_H and G_TEXTURE, then sets the leaf (segment 4, 0xC160) as RGBA16.
    if keep.get(FLAME_DL..FLAME_DL + 4)? != [0xDA, 0x38, 0, 1] || keep.get(FLAME_DL + 0x18..FLAME_DL + 0x20)? != [0xFD, 0x90, 0, 0, 8, 0, 0, 0] {
        return None;
    }
    if keep.get(FRAGMENTS_DL + 0x18..FRAGMENTS_DL + 0x20)? != [0xFD, 0x10, 0, 0, 4, 0, 0xC1, 0x60] {
        return None;
    }
    let flames: Vec<Vec<u8>> = (0..10).map(|f| halve(keep, FLAME + f * 32 * 64, 32, 64)).collect::<Option<_>>()?;
    let dust: Vec<Vec<u8>> = (0..8).map(|f| halve(keep, DUST + f * 32 * 32, 32, 32)).collect::<Option<_>>()?;
    let mut out = b"DFX1".to_vec();
    // FX_A: 64 texels (32 bytes) a row, 64 rows.
    let mut a = vec![0u8; 32 * 64];
    for (f, flame) in flames.iter().take(8).enumerate() {
        let (u0, v0) = ((f % 4) * 16, (f / 4) * 32);
        for y in 0..32 {
            for x in 0..16 {
                put4(&mut a[(v0 + y) * 32..(v0 + y + 1) * 32], u0 + x, flame[y * 16 + x]);
            }
        }
    }
    out.extend_from_slice(&a);
    // FX_B: 128 texels (64 bytes) a row, 15 rows.
    let mut b = vec![0u8; 64 * 15];
    for (f, puff) in dust.iter().enumerate() {
        for y in 1..16 {
            for x in 0..16 {
                put4(&mut b[(y - 1) * 64..y * 64], f * 16 + x, puff[y * 16 + x]);
            }
        }
    }
    out.extend_from_slice(&b);
    // FX_ROW: 64 bytes a row: 16 leaf halfwords, then 64 texels of the two turned flames.
    let leaf = keep.get(LEAF..LEAF + 16 * 16 * 2)?;
    for y in 0..16 {
        let mut row = vec![0u8; 64];
        for x in 0..16 {
            let n = u16::from_be_bytes([leaf[(y * 16 + x) * 2], leaf[(y * 16 + x) * 2 + 1]]);
            let (r, g, bl) = ((n >> 11) & 31, (n >> 6) & 31, (n >> 1) & 31);
            let c = if n & 1 == 0 { 0 } else { 0x8000 | bl << 10 | g << 5 | r };
            row[x * 2..x * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }
        for (k, flame) in flames[8..].iter().enumerate() {
            // Stored row y is the flame's column y; stored column r its row r.
            for r in 0..32 {
                put4(&mut row[32..], k * 32 + r, flame[r * 16 + y]);
            }
        }
        out.extend_from_slice(&row);
    }
    debug_assert_eq!(out.len(), 4 + SECTION);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keep() -> Vec<u8> {
        let mut keep = vec![0u8; DUST + 8 * 1024];
        keep[FLAME_DL..FLAME_DL + 4].copy_from_slice(&[0xDA, 0x38, 0, 1]);
        keep[FLAME_DL + 0x18..FLAME_DL + 0x20].copy_from_slice(&[0xFD, 0x90, 0, 0, 8, 0, 0, 0]);
        keep[FRAGMENTS_DL + 0x18..FRAGMENTS_DL + 0x20].copy_from_slice(&[0xFD, 0x10, 0, 0, 4, 0, 0xC1, 0x60]);
        keep
    }

    #[test]
    fn halves_places_and_turns() {
        let mut keep = keep();
        // Flame 5, texels (2..3, 4..5) all 255: half-size texel (1, 2) = 15, at FX_A u 16 + 1, v 32 + 2.
        for (x, y) in [(2, 4), (3, 4), (2, 5), (3, 5)] {
            keep[FLAME + 5 * 2048 + y * 32 + x] = 255;
        }
        // Flame 9, texels (6..7, 10..11) = 136 (index 8): half (3, 5), stored at row 3, texel 32 + 5.
        for (x, y) in [(6, 10), (7, 10), (6, 11), (7, 11)] {
            keep[FLAME + 9 * 2048 + y * 32 + x] = 136;
        }
        // Puff 2, texels (0..1, 2..3) = 255: half (0, 1), FX_B row 0, texel 32.
        for (x, y) in [(0, 2), (1, 2), (0, 3), (1, 3)] {
            keep[DUST + 2 * 1024 + y * 32 + x] = 255;
        }
        // Leaf texel (1, 0): opaque pure red.
        keep[LEAF + 2..LEAF + 4].copy_from_slice(&0xF801u16.to_be_bytes());
        let s = cook(&keep).unwrap();
        assert_eq!(&s[..4], b"DFX1");
        assert_eq!(s.len(), 4 + SECTION);
        let a = &s[4..4 + 2048];
        assert_eq!(a[34 * 32 + 8], 0xF0, "texel 17 of row 34 is the high nibble of byte 8");
        let b = &s[4 + 2048..4 + 2048 + 960];
        assert_eq!(b[16], 0x0F);
        let row = &s[4 + 2048 + 960..];
        assert_eq!(&row[2..4], &0x801Fu16.to_le_bytes());
        assert_eq!(row[3 * 64 + 32 + (32 + 5) / 2], 0x80, "texel 37 of row 3 is index 8 in the high nibble");
    }

    #[test]
    fn refuses_a_wrong_file() {
        let mut keep = keep();
        keep[FLAME_DL] = 0;
        assert!(cook(&keep).is_none());
    }
}
