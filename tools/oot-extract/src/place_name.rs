//! The place-name cards (`TitleCard_InitPlaceName`): each scene's `titleFile` (`g_pn_31`, 144 x 24 IA8, two languages) cut to the
//! English texture and kept as 4-bit contrast levels the guest draws in two passes (`game/src/place_name.rs`).
//!
//! The N64 blends the card with the frame by its own alpha, with the primitive's alpha fading it in and out. A PS1 cannot blend a
//! texel at an arbitrary alpha, so a texel keeps the one number that decides what it does to a mid-grey frame:
//! `v = round(A * (2 * I - 15) / 15)`, from -15 (opaque black, the card's outline) to +15 (opaque white). The guest adds the
//! positive levels and subtracts the negative ones. The 15 levels are [`LEVELS`]; index 0 is a texel with no effect.
//!
//! A card is `x0, y0, w, h` (u8: the trimmed box inside the 144 x 24 texture, `x0` and `w` multiples of 4 so the box is whole VRAM
//! halfwords) and `w * h / 2` bytes of 4-bit indices (low nibble first). It rides in the scene's own chunk (`scenes.rs` `scn_bytes`), which the
//! game reads on entering the scene anyway: no extra read and no resident bytes.
//!
//! A boss's name card (`TitleCard_InitBossName`) is cooked the same way from its own texture ([`boss_card`]: Gohma's 128 x 40) and
//! rides after the boss's bank in the bank's chunk.

use crate::rom::Rom;
use crate::scenes::{card_file, place_name_files, Scene};

/// The contrast each non-zero index stands for.
pub const LEVELS: [i8; 15] = [-15, -13, -11, -9, -7, -5, -3, -1, 3, 5, 7, 9, 11, 13, 15];
const WIDTH: usize = 144;
const HEIGHT: usize = 24;
/// The index of one IA8 texel (intensity high nibble, alpha low nibble).
pub fn index_of(texel: u8) -> u8 {
    let (i, a) = (i32::from(texel >> 4), i32::from(texel & 15));
    let p = a * (2 * i - 15);
    let v = if p >= 0 { (p + 7) / 15 } else { -((-p + 7) / 15) };
    let mut best = (v.abs(), 0u8); // no effect: index 0
    for (k, level) in LEVELS.iter().enumerate() {
        let d = (v - i32::from(*level)).abs();
        if d < best.0 {
            best = (d, k as u8 + 1);
        }
    }
    best.1
}

/// The card of a place-name file (`g_pn_31`).
pub fn card(rom: &Rom, name: &str) -> Result<Vec<u8>, String> {
    let file = rom.file_by_name(name)?;
    // OOT_NTSC: the English texture follows the Japanese one (`TitleCard_Draw`: textureLanguageOffset = width * height).
    let english = file.get(WIDTH * HEIGHT..2 * WIDTH * HEIGHT).ok_or_else(|| format!("{name}: {} bytes, a place name is two 144 x 24 IA8 textures", file.len()))?;
    card_of(name, english, WIDTH, HEIGHT)
}

/// Gohma's name card: `gGohmaTitleCardTex` (object_goma 0x19BA8, NTSC: two 128 x 40 IA8 textures, Japanese then English), as
/// `BossGoma_Encounter` hands it to `TitleCard_InitBossName(.., 160, 180, 128, 40)`.
pub fn boss_card(rom: &Rom) -> Result<Vec<u8>, String> {
    const AT: usize = 0x19BA8;
    const W: usize = 128;
    const H: usize = 40;
    let file = rom.file_by_name("object_goma")?;
    let english = file.get(AT + W * H..AT + 2 * W * H).ok_or_else(|| format!("object_goma: {} bytes, no title card at {AT:#x}", file.len()))?;
    card_of("gGohmaTitleCardTex", english, W, H)
}

/// The card of one `width` x `height` IA8 texture: the trimmed box and its 4-bit levels.
fn card_of(name: &str, texture: &[u8], width: usize, height: usize) -> Result<Vec<u8>, String> {
    let idx: Vec<u8> = texture.iter().map(|t| index_of(*t)).collect();
    let (mut x0, mut x1, mut y0, mut y1) = (width, 0, height, 0);
    for y in 0..height {
        for x in 0..width {
            if idx[y * width + x] != 0 {
                (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
            }
        }
    }
    if x1 < x0 {
        return Err(format!("{name}: the card is empty"));
    }
    // Whole VRAM halfwords: four texels each.
    x0 -= x0 % 4;
    let w = (x1 + 1 - x0).next_multiple_of(4);
    if x0 + w > width {
        return Err(format!("{name}: the trimmed card does not fit {width} texels"));
    }
    let h = y1 + 1 - y0;
    let mut out = vec![x0 as u8, y0 as u8, w as u8, h as u8];
    for y in y0..y0 + h {
        for x in (x0..x0 + w).step_by(2) {
            out.push(idx[y * width + x] | idx[y * width + x + 1] << 4);
        }
    }
    Ok(out)
}

/// Cook the place-name card of every scene whose `scene_table.h` row has a title file (the others lose a stale card file).
pub fn write_cards(scenes: &[Scene], scene_table_h: &str, rom: &Rom, data: &str) -> Result<(), String> {
    let files = place_name_files(scenes, scene_table_h);
    for s in scenes {
        let path = format!("{data}/{}", card_file(s));
        match files.iter().find(|(id, _)| *id == s.id) {
            Some((_, name)) => std::fs::write(&path, card(rom, name)?).map_err(|e| format!("{path}: {e}"))?,
            None => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_white_and_black_are_the_extreme_levels_and_empty_texels_have_none() {
        assert_eq!(index_of(0xFF), 15);
        assert_eq!(index_of(0x0F), 1);
        assert_eq!(index_of(0x00), 0);
        assert_eq!(index_of(0xF0), 0);
        // I = 4, A = 15: v = -7 (the dark grey of the outline's inner edge).
        assert_eq!(LEVELS[usize::from(index_of(0x4F)) - 1], -7);
        // I = 8, A = 15: v = +1, below the smallest positive level.
        assert_eq!(index_of(0x8F), 0);
        assert_eq!(LEVELS[usize::from(index_of(0xFB)) - 1], 11);
    }

    #[test]
    fn the_real_cards_fit_a_scene_chunk_when_the_rom_is_present() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (rom, csv) = (root.join("rom/baserom.z64"), root.join("third_party/oot/baseroms/ntsc-1.2/segments.csv"));
        let Ok(rom) = Rom::load(&rom, &csv) else { return };
        for name in ["g_pn_31", "g_pn_19", "g_pn_06", "g_pn_27"] {
            let blob = card(&rom, name).unwrap();
            let (x0, w, h) = (usize::from(blob[0]), usize::from(blob[2]), usize::from(blob[3]));
            assert_eq!(blob.len(), 4 + w * h / 2, "{name}");
            assert!(x0 % 4 == 0 && x0 + w <= WIDTH && h <= HEIGHT && w % 4 == 0, "{name}");
            // A scene chunk holds a sector with the scene's spawns, light settings and fixed camera (spot00's are 752 bytes, spot04's 528).
            let others = match name { "g_pn_27" => 752, "g_pn_31" => 528, _ => 96 };
            assert!(blob.len() + others <= 2048, "{name}: {} bytes", blob.len());
        }
        let blob = boss_card(&rom).unwrap();
        let (x0, y0, w, h) = (usize::from(blob[0]), usize::from(blob[1]), usize::from(blob[2]), usize::from(blob[3]));
        assert_eq!(blob.len(), 4 + w * h / 2);
        // The guest's box for it is 128 x 40 texels (`game/src/place_name.rs` SLOTS).
        assert!(x0 % 4 == 0 && x0 + w <= 128 && y0 + h <= 40 && w % 4 == 0);
    }
}
