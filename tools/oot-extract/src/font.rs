//! FNT writer: OoT's 16x16 I4 glyph textures cooked into a PS1 4-bit atlas.
//!
//! OoT draws every piece of on-screen text from 16x16 **I4** glyph cells (4
//! bits of antialiased intensity per texel, `FONT_CHAR_TEX_SIZE` = 128 bytes)
//! through a combiner whose colour is the PRIM colour and whose alpha is the
//! texel intensity (`z_message.c` `Message_DrawTextChar`, `z_en_mag.c`
//! `EnMag_DrawCharTexture`). Two glyph sources feed that path:
//!
//! * `nes_font_static`: the English message font, glyph = `codepoint - 0x20`
//!   (`Font_LoadChar`, `z_kanfont.c`). Textboxes, and our debug HUD.
//! * the **ordered font** (`Font_LoadOrderedFont`, `z_kanfont.c`): on NTSC it
//!   is built from message 0xFFFC of `jpn_message_data_static`, whose
//!   characters are DMA'd from the `kanji` file. `FILENAME_UPPERCASE('A')` is
//!   index 0xAB (`message.h`), i.e. the fullwidth Shift-JIS letters Ａ..Ｚ
//!   (0x8260..0x8279); `Kanji_OffsetFromShiftJIS` (`kanread.s`,
//!   `sNonKanjiIndices` row 0x826_) maps those to `kanji` glyphs 0x9C..0xB5.
//!   This is the bold gothic face the title screen's "PRESS START" and the
//!   file-select name entry use -- NOT the `nes_font_static` serif.
//!
//! Earlier FNT versions thresholded the I4 ramp to 1 bpp and squeezed the cell
//! to 8 px wide for `psx_font::BitmapFont`, which is what made "PRESS START"
//! thin and condensed (and turned 'O' into 'C'). v3 keeps the full 16x16 cell
//! and the 4-bit intensity: the runtime uploads it as a 4-bit texture whose
//! 16-entry CLUT is a grey ramp with the STP bit set, and emulates the N64's
//! `bg*(1-a) + prim*a` per texel with a subtractive pass followed by an
//! additive pass (`game/src/font.rs`).
//!
//! ## FNT v3 byte layout (little-endian)
//!
//! ```text
//!   Header (16 B):
//!     magic[4]        "FNT\x03"
//!     glyph_w         u8   16      texels per glyph cell, width
//!     glyph_h         u8   16      texels per glyph cell, height
//!     glyphs_per_row  u8   16      atlas glyphs per texel row (16*16 = 256 wide)
//!     num_rows        u8   8       atlas glyph rows (8*16 = 128 texel rows)
//!     nes_first       u8   0x20    first `nes_font_static` codepoint covered
//!     nes_count       u8   96      NES glyphs: atlas glyph 0..95
//!     title_first     u8   'A'     first ordered-font glyph covered
//!     title_count     u8   26      ordered-font glyphs: atlas glyph 96..121
//!     pad[4]
//!   Advances (128 B): u8 per NES glyph, the `sFontWidths` pen advance at 100%
//!     scale (z_message.c; read from the ROM's `code` file); unused = 0.
//!   Atlas: num_rows*16 texel rows of glyphs_per_row*16 texels at 4 bpp, PS1
//!     nibble order (low nibble = LEFT texel) -> 128 B per texel row, 16384 B.
//!     Glyph k occupies texels (16*(k%16), 16*(k/16)) .. +16.
//! ```
//!
//! FNT4 keeps that geometry and stores the original [A] cell in slot 122. FNT5 appends
//! the button and stick glyphs 0xA0..0xAA (see `EXTRA_FIRST`).
//! Header bytes 12/13 declare its slot and native advance; bytes 14/15 stay zero.
//!
//! FNT6 keeps FNT5's layout but stores every NES cell (the message glyphs, [A] and the
//! extra glyphs) as the 12x12 image the N64 puts on screen, in the cell's top-left
//! corner: English text is only ever drawn at `R_TEXT_CHAR_SCALE` 75%, where
//! `Message_DrawTextChar` steps `sCharTexScale` = 1365/1024 texels per pixel with the
//! RDP's three-point bilinear filter (`Gfx_SetupDL_39`: `G_TF_BILERP`). A PS1 quad
//! samples nearest texels, so drawing the 16 px cell at 12 px dropped every fourth
//! texel row and column (thin, uneven strokes); the runtime now draws the cooked
//! 12x12 cell 1:1. The ordered font's letters, drawn only by "PRESS START", are cooked
//! the same way to the 10x10 image of `EnMag_DrawCharTexture`'s 63% texrect.

use crate::rom::Rom;

/// Decomp DMA file holding the NES (English) message font.
pub const FONT_DMA_FILE: &str = "nes_font_static";
/// Decomp DMA file holding the Shift-JIS glyph set the ordered font DMAs from.
pub const KANJI_DMA_FILE: &str = "kanji";
/// Decomp DMA file holding `sFontWidths` (code data).
const CODE_DMA_FILE: &str = "code";

/// Source glyph cell in the ROM (N64 I4, 2 texels per byte, high nibble = left).
const GLYPH_W: usize = 16;
const GLYPH_H: usize = 16;
/// `FONT_CHAR_TEX_SIZE`: 16*16 texels at 4 bpp.
const GLYPH_BYTES: usize = (GLYPH_W * GLYPH_H) / 2;

/// Atlas geometry: 16 glyphs per 256-texel row, 8 rows (128 glyph slots).
const GLYPHS_PER_ROW: usize = 16;
const NUM_ROWS: usize = 8;
const ROW_BYTES: usize = GLYPHS_PER_ROW * GLYPH_W / 2;

/// NES window: printable ASCII 0x20..0x7F, `nes_font_static` glyph = cp - 0x20.
const NES_FIRST: u8 = 0x20;
const NES_COUNT: usize = 96;
/// Ordered-font window: uppercase A..Z, `kanji` glyph 0x9C + (c - 'A').
const TITLE_FIRST: u8 = b'A';
const TITLE_COUNT: usize = 26;
/// Original NES byte 0x9F is [A]; its glyph index is byte minus space.
const BUTTON_A_GLYPH: usize = 0x9f - 0x20;
const BUTTON_A_SLOT: usize = NES_COUNT + TITLE_COUNT;
/// FNT5: the NES button and stick glyphs 0xA0..0xAA (B, C, L, R, Z, the four C arrows, the target triangle,
/// the stick; `nes_font_static` ends there, before 0xAB), after the atlas: their 11 advances, 5 zero bytes,
/// then a 128 x 32 texel 4-bit block holding them 8 to a row, which the runtime uploads below Navi's glows in the font page (rows 192..223, u 128..255).
const EXTRA_FIRST: usize = 0xA0 - 0x20;
const EXTRA_COUNT: usize = 11;
const EXTRA_PER_ROW: usize = 8;
const EXTRA_ROW_BYTES: usize = EXTRA_PER_ROW * GLYPH_W / 2;
const WIDTHS: usize = EXTRA_FIRST + EXTRA_COUNT;
/// `kanji` glyph index of fullwidth 'Ａ' (SJIS 0x8260): `sNonKanjiIndices`
/// entry for byte1 0x82, byte2 0x60 (`kanread.s`).
const KANJI_UPPER_A: usize = 0x9C;

/// Size of the advance table region (NES_COUNT rounded up to a 4-byte multiple).
const ADVANCE_BYTES: usize = 128;

/// `sCharTexScale` at `R_TEXT_CHAR_SCALE` 75: `(s32)(1024 / 0.75)` texel steps (s5.10) per pixel.
const NES_STEP: usize = 1365;
/// `sCharTexSize` at 75%: the on-screen cell, `(s32)(0.75 * 16)` px.
const NES_CELL: usize = 12;
/// "PRESS START" (`EnMag_DrawCharTexture`, `YREG(1)` = 63 from `EnMag_Init`): `YREG(0)` = `(s16)(1024 / 0.63)` texel
/// steps per pixel over a `YREG(2)` = `(s16)(16 * 0.63)` px cell.
const TITLE_STEP: usize = 1625;
const TITLE_CELL: usize = 10;

/// One N64 I4 cell (high nibble = left) as the RDP shows it in a `size`-px texrect stepping
/// `step` (s5.10) texels a pixel: per pixel the texel position `i * step` (no centre offset, `G_TX_CLAMP`),
/// filtered with the three-point bilerp (the triangle of the three nearest texels chosen
/// by `frac_s + frac_t < 1`), rounded back to 4 bits. Returned as a 16x16 I4 cell (same
/// byte order) whose top-left `size` x `size` holds the image and whose rest is empty.
pub fn n64_screen_cell(src: &[u8]) -> [u8; GLYPH_BYTES] {
    n64_texrect_cell(src, NES_STEP, NES_CELL)
}

/// [`n64_screen_cell`] at any texrect scale.
pub fn n64_texrect_cell(src: &[u8], step: usize, size: usize) -> [u8; GLYPH_BYTES] {
    n64_sampled_cell(src, step, 0, size)
}

/// The same 16x16 I4 cell drawn as a textured quad (the file select's keyboard, `FileSelect_DrawCharacter`: a 12-unit
/// vertex quad over texture coordinates 0..16): the RDP samples at the pixel centre, `(i + 1/2) * step - 1/2` texels, which
/// is [`n64_texrect_cell`]'s positions moved on by `step / 2 - 512` (s5.10). Measured against a retail name entry, letters
/// fit best between 1/6 and 1/3 of a texel on; the keyboard's own sub-pixel placement moves each letter within that.
pub fn n64_quad_cell(src: &[u8], step: usize, size: usize) -> [u8; GLYPH_BYTES] {
    n64_sampled_cell(src, step, step / 2 - 512, size)
}

fn n64_sampled_cell(src: &[u8], step: usize, start: usize, size: usize) -> [u8; GLYPH_BYTES] {
    let tex = |u: usize, v: usize| -> i32 {
        let (u, v) = (u.min(GLYPH_W - 1), v.min(GLYPH_H - 1));
        let b = src[v * GLYPH_W / 2 + u / 2];
        i32::from(if u % 2 == 0 { b >> 4 } else { b & 15 })
    };
    let mut out = [0u8; GLYPH_BYTES];
    for j in 0..size {
        let t = start + j * step;
        let (t0, ft) = (t >> 10, (t & 1023) as i32);
        for i in 0..size {
            let s = start + i * step;
            let (s0, fs) = (s >> 10, (s & 1023) as i32);
            let (t00, t10, t01, t11) = (tex(s0, t0), tex(s0 + 1, t0), tex(s0, t0 + 1), tex(s0 + 1, t0 + 1));
            let v = if fs + ft < 1024 {
                t00 * 1024 + fs * (t10 - t00) + ft * (t01 - t00)
            } else {
                t11 * 1024 + (1024 - fs) * (t01 - t11) + (1024 - ft) * (t10 - t11)
            };
            let v = ((v + 512) >> 10).clamp(0, 15) as u8;
            out[j * GLYPH_W / 2 + i / 2] |= if i % 2 == 0 { v << 4 } else { v };
        }
    }
    out
}

/// Extract both glyph sets, the native A button and the extra glyphs into an FNT6 blob. Returns `None` if a
/// ROM file is missing or too short.
pub fn extract_font(rom: &Rom) -> Option<Vec<u8>> {
    let nes = rom.file_by_name(FONT_DMA_FILE).ok()?;
    let kanji = rom.file_by_name(KANJI_DMA_FILE).ok()?;
    let code = rom.file_by_name(CODE_DMA_FILE).ok()?;
    if nes.len() < WIDTHS * GLYPH_BYTES || kanji.len() < (KANJI_UPPER_A + TITLE_COUNT) * GLYPH_BYTES {
        return None;
    }
    let widths = font_widths(&code)?;

    // ── atlas: glyph k at (16*(k%16), 16*(k/16)), nibble-swapped to PS1 order ──
    let mut atlas = vec![0u8; NUM_ROWS * GLYPH_H * ROW_BYTES];
    let mut blit = |k: usize, src: &[u8]| {
        let (gx, gy) = (k % GLYPHS_PER_ROW, k / GLYPHS_PER_ROW);
        for row in 0..GLYPH_H {
            let dst_row = (gy * GLYPH_H + row) * ROW_BYTES + gx * GLYPH_W / 2;
            for j in 0..GLYPH_W / 2 {
                let b = src[row * GLYPH_W / 2 + j];
                // N64 I4: high nibble = left texel. PS1 4bpp: low nibble = left.
                atlas[dst_row + j] = (b >> 4) | (b << 4);
            }
        }
    };
    for k in 0..NES_COUNT {
        blit(k, &n64_screen_cell(&nes[k * GLYPH_BYTES..(k + 1) * GLYPH_BYTES]));
    }
    for k in 0..TITLE_COUNT {
        let g = KANJI_UPPER_A + k;
        blit(NES_COUNT + k, &n64_texrect_cell(&kanji[g * GLYPH_BYTES..(g + 1) * GLYPH_BYTES], TITLE_STEP, TITLE_CELL));
    }
    blit(
        BUTTON_A_SLOT,
        &n64_screen_cell(&nes[BUTTON_A_GLYPH * GLYPH_BYTES..(BUTTON_A_GLYPH + 1) * GLYPH_BYTES]),
    );

    // ── assemble ──
    let mut out: Vec<u8> = Vec::with_capacity(16 + ADVANCE_BYTES + atlas.len());
    out.extend_from_slice(b"FNT\x06");
    out.push(GLYPH_W as u8);
    out.push(GLYPH_H as u8);
    out.push(GLYPHS_PER_ROW as u8);
    out.push(NUM_ROWS as u8);
    out.push(NES_FIRST);
    out.push(NES_COUNT as u8);
    out.push(TITLE_FIRST);
    out.push(TITLE_COUNT as u8);
    out.extend_from_slice(&[BUTTON_A_SLOT as u8, widths[BUTTON_A_GLYPH], 0, 0]);
    debug_assert_eq!(out.len(), 16, "FNT header must be 16 bytes");

    let mut adv = [0u8; ADVANCE_BYTES];
    adv[..NES_COUNT].copy_from_slice(&widths[..NES_COUNT]);
    out.extend_from_slice(&adv);
    out.extend_from_slice(&atlas);
    out.extend_from_slice(&widths[EXTRA_FIRST..WIDTHS]);
    out.extend_from_slice(&[0; 5]);
    let mut extra = vec![0u8; 2 * GLYPH_H * EXTRA_ROW_BYTES];
    for k in 0..EXTRA_COUNT {
        let src = &n64_screen_cell(&nes[(EXTRA_FIRST + k) * GLYPH_BYTES..(EXTRA_FIRST + k + 1) * GLYPH_BYTES]);
        let (gx, gy) = (k % EXTRA_PER_ROW, k / EXTRA_PER_ROW);
        for row in 0..GLYPH_H {
            let dst = (gy * GLYPH_H + row) * EXTRA_ROW_BYTES + gx * GLYPH_W / 2;
            for j in 0..GLYPH_W / 2 {
                let b = src[row * GLYPH_W / 2 + j];
                extra[dst + j] = (b >> 4) | (b << 4);
            }
        }
    }
    out.extend_from_slice(&extra);
    Some(out)
}

/// Locate `sFontWidths` (`z_message.c`, 144 big-endian f32 pen advances, one
/// per `nes_font_static` glyph) inside the `code` file and return the first
/// [`NES_COUNT`] entries as integer pixels. The table is found by its opening
/// signature (the widths of ' ' '!' '"' '#' '$' '%' '&' '\'' = 8 8 6 9 9 14 12
/// 3); the values themselves come from the ROM.
fn font_widths(code: &[u8]) -> Option<[u8; WIDTHS]> {
    const SIG: [f32; 8] = [8.0, 8.0, 6.0, 9.0, 9.0, 14.0, 12.0, 3.0];
    let mut sig = Vec::with_capacity(32);
    for v in SIG {
        sig.extend_from_slice(&v.to_be_bytes());
    }
    let start = code.windows(sig.len()).position(|w| w == sig.as_slice())?;
    if start + WIDTHS * 4 > code.len() {
        return None;
    }
    let mut out = [0u8; WIDTHS];
    for (k, o) in out.iter_mut().enumerate() {
        let off = start + k * 4;
        let v = f32::from_be_bytes([code[off], code[off + 1], code[off + 2], code[off + 3]]);
        if !(0.0..=16.0).contains(&v) || v.fract() != 0.0 {
            return None; // not the table we expect
        }
        *o = v as u8;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_cell_is_the_12px_bilerp_image_in_the_top_left() {
        // A solid cell stays solid over 12 x 12 and leaves the rest of the 16 x 16 cell empty.
        let cell = n64_screen_cell(&[0xff; GLYPH_BYTES]);
        for v in 0..GLYPH_H {
            for u in 0..GLYPH_W {
                let b = cell[v * GLYPH_W / 2 + u / 2];
                let t = if u % 2 == 0 { b >> 4 } else { b & 15 };
                assert_eq!(t, if u < NES_CELL && v < NES_CELL { 15 } else { 0 }, "({u},{v})");
            }
        }
        // One lit texel at (2, 0): pixel 1 samples s = 1 + 341/1024 (a third of the way to it), pixel 2 s = 2 + 682/1024
        // (two thirds past it), pixel 0 and 3 miss it: 15 * 341/1024 and 15 * 342/1024 both round to 5.
        let mut src = [0u8; GLYPH_BYTES];
        src[1] = 0xf0;
        let cell = n64_screen_cell(&src);
        assert_eq!((cell[0] >> 4, cell[0] & 15, cell[1] >> 4, cell[1] & 15), (0, 5, 5, 0));
    }
}
