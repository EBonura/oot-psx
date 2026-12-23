//! FNT4's original A-button glyph occupies an unused atlas cell; FNT5 adds the button and stick glyphs after the atlas;
//! FNT6 keeps that layout with the NES cells cooked to their 12 x 12 screen image.

pub const BUTTON_A_TOKEN: u8 = 0x7f;
/// FNT5's extra glyphs (NES 0xA0..0xAA, the message tokens 0x01..0x0B): their advances, then a 128 x 32 4-bit block.
pub const EXTRA_COUNT: usize = 11;
pub const EXTRA_BLOCK: usize = 16 + 128 * 32 / 2;
const BASE_LEN: usize = 16 + 128 + 16 * 16 * 128 / 2;

/// The versioned glyph token maps to a declared cell and native pen advance.
pub fn button_a(blob: &[u8]) -> Option<(u8, u8)> {
    // FNT6 only: its NES cells are pre-filtered 12 x 12 screen cells (`font::NES_SPAN`); older atlases would draw cropped.
    let len = match blob.get(3)? { 6 => BASE_LEN + EXTRA_BLOCK, _ => return None };
    if blob.len() != len
        || blob.get(4..12)? != b"\x10\x10\x10\x08\x20\x60\x41\x1a"
        || blob.get(..3)? != b"FNT"
        || !(122..128).contains(&blob[12])
        || !(1..=16).contains(&blob[13])
        || blob[14..16] != [0, 0]
    {
        return None;
    }
    Some((blob[12], blob[13]))
}

/// Owned metrics survive frontend-bank retirement without retaining atlas RAM.
#[derive(Clone, Copy)]
pub struct Metrics {
    pub glyphs_per_row: u8,
    pub num_rows: u8,
    pub nes_first: u8,
    pub nes_count: u8,
    pub title_first: u8,
    pub title_count: u8,
    pub advances: [u8; 128],
    pub button_a: Option<(u8, u8)>,
    /// FNT5: the extra glyphs' advances.
    pub extra: Option<[u8; EXTRA_COUNT]>,
}

impl Metrics {
    pub fn parse(blob: &[u8]) -> Option<Self> {
        if blob.len() < 144
            || &blob[..4] != b"FNT\x06"
            || blob[4..6] != [16, 16]
            || blob[6] == 0
            || blob[6] > 16
            || blob[7] == 0
            || blob[7] > 16
            || blob[9] > 128
            || usize::from(blob[9]) + usize::from(blob[11])
                > usize::from(blob[6]) * usize::from(blob[7])
        {
            return None;
        }
        let atlas_bytes = usize::from(blob[6]) * usize::from(blob[7]) * 128;
        blob.get(144..144 + atlas_bytes)?;
        let button_a = Some(button_a(blob)?);
        Some(Self {
            glyphs_per_row: blob[6],
            num_rows: blob[7],
            nes_first: blob[8],
            nes_count: blob[9],
            title_first: blob[10],
            title_count: blob[11],
            advances: blob[16..144].try_into().ok()?,
            button_a,
            extra: blob.get(BASE_LEN..BASE_LEN + EXTRA_COUNT)?.try_into().ok(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_metrics_remain_valid_when_original_atlas_storage_is_reused() {
        let mut blob = vec![0; BASE_LEN + EXTRA_BLOCK];
        blob[..12].copy_from_slice(b"FNT\x06\x10\x10\x10\x08\x20\x60\x41\x1a");
        blob[12] = 122;
        blob[13] = 14;
        for i in 0..128 {
            blob[16 + i] = (i % 17) as u8;
        }
        let metrics = Metrics::parse(&blob).unwrap();
        blob.fill(0xa5);
        assert_eq!(metrics.button_a, Some((122, 14)));
        assert_eq!(metrics.glyphs_per_row, 16);
        assert_eq!(metrics.advances[95], 10);
        drop(blob);
        assert_eq!(metrics.nes_first, 0x20);
        assert_eq!(metrics.title_count, 26);
    }

    #[test]
    fn fnt6_carries_the_extra_glyph_advances_after_the_atlas() {
        let mut blob = vec![0; BASE_LEN + EXTRA_BLOCK];
        blob[..12].copy_from_slice(b"FNT\x06\x10\x10\x10\x08\x20\x60\x41\x1a");
        blob[12] = 122;
        blob[13] = 14;
        blob[BASE_LEN..BASE_LEN + EXTRA_COUNT].fill(14);
        let metrics = Metrics::parse(&blob).unwrap();
        assert_eq!(metrics.button_a, Some((122, 14)));
        assert_eq!(metrics.extra, Some([14; EXTRA_COUNT]));
        assert_eq!(button_a(&blob[..blob.len() - 1]), None);
        blob[3] = 5;
        assert_eq!(button_a(&blob), None);
        assert!(Metrics::parse(&blob).is_none());
    }

    #[test]
    fn version_and_slot_must_preserve_existing_atlas_ownership() {
        let mut blob = vec![0; BASE_LEN + EXTRA_BLOCK];
        blob[..12].copy_from_slice(b"FNT\x06\x10\x10\x10\x08\x20\x60\x41\x1a");
        blob[12] = 122;
        blob[13] = 14;
        assert_eq!(button_a(&blob), Some((122, 14)));
        for (offset, invalid) in [
            (3, 3),
            (6, 8),
            (7, 9),
            (12, 121),
            (12, 128),
            (13, 0),
            (13, 17),
            (14, 1),
        ] {
            let previous = blob[offset];
            blob[offset] = invalid;
            assert_eq!(button_a(&blob), None);
            blob[offset] = previous;
        }
        assert_eq!(button_a(&blob[..blob.len() - 1]), None);
    }
}

/// Physical cell for one part of a message glyph. The generic item key
/// uses three parts in HUD order (left, down, right) on one reveal tick.
/// The movement prompt uses the D-pad unless the items occupy it.
#[inline(always)]
pub fn prompt_cell(glyph: u8, part: u8, direct_offset: u8) -> u8 {
    match glyph {
        1 => (match part { 0 => 7, 1 => 6, _ => 8 }) + direct_offset,
        6..=8 => glyph + direct_offset,
        10 if direct_offset == 0 => 1,
        _ => glyph,
    }
}

#[test]
fn generic_prompt_tracks_all_three_individual_keys_and_frees_the_movement_cell() {
    for step in [0, 7] {
        assert_eq!([0, 1, 2].map(|i| prompt_cell(1, i, step)), [7, 6, 8].map(|key| prompt_cell(key, 0, step)));
        for j in [0, 2, 3, 4, 5, 9] {
            assert_eq!(prompt_cell(j, 0, step), j);
        }
    }
    assert_eq!(prompt_cell(10, 0, 0), 1);
    assert_eq!(prompt_cell(10, 0, 7), 10);
}
