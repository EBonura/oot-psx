//! OoT's glyph textures on the PS1: textbox text, the title "PRESS START", and
//! the debug HUD all draw from one 4-bit atlas.
//!
//! The atlas arrives as an **FNT v3** blob (emitted by
//! `tools/oot-extract/src/font.rs`, gitignored, ROM-derived): OoT's 16x16 I4
//! glyph cells, kept at their full width and 4-bit intensity, for two glyph
//! sets -- `nes_font_static` (message text, glyph = codepoint - 0x20) and the
//! ordered font's uppercase A..Z (the `kanji` file's fullwidth letters that
//! `Font_LoadOrderedFont` builds for `En_Mag` / file-select names). The blob is
//! uploaded straight to VRAM. Header metrics and advances are copied to RAM;
//! atlas bytes may then retire with the frontend bank.
//!
//! ## How the N64 combiner is emulated
//!
//! OoT draws each glyph with colour = PRIM and alpha = TEXEL0 * PRIM_A
//! (`Message_DrawTextChar`, `EnMag_DrawCharTexture`), i.e. per texel
//! `out = bg * (1 - a) + prim * a` with `a = intensity * alpha`. The PS1 has no
//! per-texel alpha, only per-texel STP + four fixed blend modes, so each glyph
//! is drawn twice from a 16-entry grey ramp CLUT (entry i = 255*i/15, STP set):
//!
//! 1. `Subtract` pass, tint = alpha:        `bg - 255 * a`
//! 2. `Add` pass, tint = prim * alpha:      `+ prim * a`
//!
//! Exact where the glyph is solid (a = 1 -> `prim`) and where it is empty; the
//! antialiased rim over-darkens by `(255 - bg) * a`, invisible at 1 px. Both
//! passes scale with `alpha`, so text fades the way the N64's does.
//!
//! ## FNT v3 layout (must match the extractor)
//!
//! ```text
//!   Header (16 B): magic "FNT\x03", glyph_w, glyph_h, glyphs_per_row, num_rows,
//!                  nes_first, nes_count, title_first, title_count, pad[4]
//!   Advances (128 B): u8 per NES glyph, `sFontWidths` at 100% scale
//!   Atlas: num_rows*16 rows x glyphs_per_row*16 texels, 4 bpp (PS1 nibble order)
//! ```
//!
//! FNT4 adds the original A-button glyph in a previously unused cell; its
//! header supplies the slot and pen advance without changing atlas ownership.
//!
//! FNT6 (the only version accepted) stores the NES cells as the 12x12 image the
//! N64's bilinear 75% texrect shows and the ordered-font letters as the 10x10 image
//! of "PRESS START"'s 63% texrect; both are drawn texel for texel ([`NES_SPAN`],
//! [`TITLE_SPAN`]).
//!
//! ## VRAM slot
//!
//! ```text
//!   framebuffers   X   0..319   Y   0..479
//!   room textures  X 320..959   Y   0..255
//!   actors         X 320..895   Y 256..
//!   HUD sprites    X 960..1023  Y   0..255   (hud.rs, page Y=0)
//!   FONT atlas     X 960..1023  Y 256..383   <-- here (64 hw = 256 4-bit texels)
//!   FNT5 extras    X 992..1023  Y 448..479   (button and stick glyphs, 8 a row)
//!   FONT clut      X 960..975   Y 511        (16 entries, last CLUT-band row)
//! ```
//!
//! X=960 is page-aligned (15*64) and past every room/actor band; the title tiles
//! `title::init_at` relocates to Y=256 use pages X384 and X640, and hud.rs keeps
//! its CLUTs on rows 508..510, so the corner and the CLUT row are free.

use psx_gpu::material::{BlendMode, TextureMaterial, TextureWindow};
use psx_gpu::{self as gpu};
use psx_vram::{Clut, TextureDepth, TexturePage, VramRect};

use crate::vram_map;

#[path = "font_glyph.rs"]
mod glyph;

const HEADER_SIZE: usize = 16;
const ADVANCE_BYTES: usize = 128;
/// Where the atlas rows start inside the blob.
const ATLAS_OFF: usize = HEADER_SIZE + ADVANCE_BYTES;

/// Glyph cell size in texels (`FONT_CHAR_TEX_WIDTH/HEIGHT`).
const CELL: u8 = 16;

/// VRAM tpage for the atlas (4bpp, top-right corner past every room/actor band).
const FONT_TPAGE: TexturePage = TexturePage::new(960, 256, TextureDepth::Bit4);
const FONT_TPAGE_X: u16 = 960;
const FONT_TPAGE_Y: u16 = 256;
/// The grey-ramp CLUT (16 entries) on the last CLUT-band row.
/// The font ramp's cell; other fixed CLUTs must stay off it (see `hud::FIXED_CLUT_CELLS`).
pub const CLUT_CELL: (u16, u16) = (960, 511);
const FONT_CLUT: Clut = Clut::new(CLUT_CELL.0, CLUT_CELL.1);

/// Where FNT5's extra glyphs sit in the font page: below Navi's glows (`room/fx.rs`, u 0..111) and the text box
/// backgrounds (`hud.rs`, rows 128..191), 8 cells to a row.
const EXTRA_U: u8 = 128;
const EXTRA_V: u8 = 192;

/// OoT's English textbox glyph scale, percent (`R_TEXT_CHAR_SCALE = 75` for
/// non-credits NES text, `z_message.c`): 16-texel cells drawn 12 px.
pub const TEXT_SCALE_PCT: i32 = 75;
/// UV span of FNT6's ordered-font cells: the 10 x 10 image of "PRESS START"'s 63% texrect (`EnMag_DrawCharTexture`).
const TITLE_SPAN: u8 = 10;
/// UV span of FNT6's NES cells: the extractor stores the 12 x 12 image `Message_DrawTextChar`'s bilinear texrect puts on
/// screen at 75%, so a 12 px quad over 12 texels samples each once (nearest sampling of the raw 16 x 16 cell dropped every
/// fourth texel row and column).
const NES_SPAN: u8 = 12;
/// The control stick's cell (code 0xAA, extra cell 10: the SDK's movement prompt of the left stick, `pad_font.rs`) for
/// `draw_font_cell`: the shop draws it beside its arrows while the stick is what moves the cursor.
pub(crate) const STICK_CELL: (u8, u8, u8) = (EXTRA_U + 2 * CELL, EXTRA_V + CELL, NES_SPAN);
/// `R_TEXT_DROP_SHADOW_OFFSET` (`z_construct.c`).
const TEXT_SHADOW_OFFSET: i16 = 1;

// Only copied metrics remain resident after the native atlas upload.
use glyph::Metrics as Font;

static mut FONT: Option<Font> = None;

/// The grey ramp CLUT: entry 0 transparent, entries 1..15 = 5-bit grey
/// `i * 31 / 15` with the STP bit so semi-transparent draws blend per texel.
#[cfg_attr(target_arch = "mips", link_section = ".data.oot_boot_scratch")]
static mut CLUT_BYTES: [u8; 32] = [0; 32];

/// Parse an FNT v3 blob and upload the atlas + CLUT to VRAM. Call once at boot
/// (after `gpu::init`), before any draw. Returns `false` (installing nothing)
/// on a bad magic / truncated blob -- callers keep running without text.
// Boot-bank code: the title and the gameplay init upload the font while the bank is live (`boot_bank`).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(all(target_arch = "mips", not(feature = "modeltest")), link_section = ".text.oot_boot")]
pub fn init(blob: &[u8]) -> bool {
    let Some(metrics) = Font::parse(blob) else {
        return false;
    };
    let glyphs_per_row = metrics.glyphs_per_row;
    let num_rows = metrics.num_rows;
    let row_texels = glyphs_per_row as u16 * CELL as u16; // 256
    let atlas_rows = num_rows as u16 * CELL as u16; // 128
    let atlas_len = row_texels as usize / 2 * atlas_rows as usize;
    let Some(atlas) = blob.get(ATLAS_OFF..ATLAS_OFF + atlas_len) else {
        return false;
    };
    if row_texels > 256 || atlas_rows > 256 || atlas.len() % 4 != 0 {
        return false;
    }

    // Atlas: `row_texels / 4` halfwords wide (4 texels per 16-bit VRAM word).
    vram_map::put(
        vram_map::UIFONT,
        VramRect::new(FONT_TPAGE_X, FONT_TPAGE_Y, row_texels / 4, atlas_rows),
        atlas,
    );
    // FNT5's button and stick glyphs: 8 to a row in the page's rows 192..223, u 128..255.
    if metrics.extra.is_some() {
        let at = ATLAS_OFF + atlas_len + 16;
        let Some(block) = blob.get(at..at + 128 * 32 / 2) else {
            return false;
        };
        vram_map::put(
            vram_map::UIFONT,
            VramRect::new(FONT_TPAGE_X + EXTRA_U as u16 / 4, FONT_TPAGE_Y + EXTRA_V as u16, 32, 32),
            block,
        );
    }

    // CLUT ramp.
    unsafe {
        for i in 1..16u16 {
            let g = i * 31 / 15;
            let e = 0x8000 | (g << 10) | (g << 5) | g;
            CLUT_BYTES[i as usize * 2] = e as u8;
            CLUT_BYTES[i as usize * 2 + 1] = (e >> 8) as u8;
        }
        CLUT_BYTES[0] = 0;
        CLUT_BYTES[1] = 0;
        vram_map::put(vram_map::HUD_CLUTS, VramRect::new(FONT_CLUT.x(), FONT_CLUT.y(), 16, 1), &CLUT_BYTES);
        FONT = Some(metrics);
    }
    true
}

/// `true` once [`init`] has uploaded the atlas.
#[inline]
pub fn ready() -> bool {
    unsafe { FONT.is_some() }
}

#[inline]
fn font() -> Option<&'static Font> {
    unsafe { FONT.as_ref() }
}

/// Atlas glyph slot of an ASCII codepoint in the NES set, if covered.
#[inline]
fn nes_glyph(f: &Font, c: u8) -> Option<u8> {
    if c == glyph::BUTTON_A_TOKEN {
        return f.button_a.map(|(slot, _)| slot);
    }
    let k = c.checked_sub(f.nes_first)?;
    (k < f.nes_count).then_some(k)
}

/// Atlas glyph slot of an uppercase letter in the ordered-font set, if covered.
#[inline]
fn title_glyph(f: &Font, c: u8) -> Option<u8> {
    let k = c.checked_sub(f.title_first)?;
    (k < f.title_count).then_some(f.nes_count + k)
}

/// `sFontWidths[c - ' ']`: the pen advance of a NES glyph at 100% scale.
#[inline]
fn nes_advance(f: &Font, c: u8) -> i32 {
    if c == glyph::BUTTON_A_TOKEN {
        return f.button_a.map_or(0, |(_, advance)| i32::from(advance));
    }
    match nes_glyph(f, c) {
        Some(k) => f.advances[k as usize] as i32,
        None => 0,
    }
}

fn material(page: TexturePage, blend: BlendMode) -> TextureMaterial {
    TextureMaterial::new(FONT_CLUT.uv_word(), page.uv_word(0))
        .with_texture_window(TextureWindow::NONE)
        .with_blend_mode(blend)
}

/// Draw atlas glyph `k` at `(x, y)` scaled to `w x h` px in colour `rgb` at
/// `alpha` (0..255): the subtractive pass then the additive pass (module doc).
/// `du`: the texel span the quad covers ([`NES_SPAN`] or [`TITLE_SPAN`]).
#[inline(always)]
fn draw_glyph(f: &Font, k: u8, du: u8, x: i16, y: i16, w: i16, h: i16, rgb: (u8, u8, u8), alpha: u8) {
    draw_font_cell((k % f.glyphs_per_row) * CELL, (k / f.glyphs_per_row) * CELL, du, x, y, w, h, rgb, alpha);
}

/// The font page's 16 x 16 cell at `(u0, v0)`: an atlas glyph or one of FNT5's extra glyphs.
#[inline(never)]
pub(crate) fn draw_font_cell(u0: u8, v0: u8, du: u8, x: i16, y: i16, w: i16, h: i16, rgb: (u8, u8, u8), alpha: u8) {
    draw_cell(FONT_TPAGE, u0, v0, du, x, y, w, h, rgb, alpha);
}

/// Draw the I4 cell at `(u0, v0)` of a 4-bit `page` that holds glyphs the atlas's way (index = intensity), through the
/// atlas's ramp: the file select's keyboard (`menu.rs`) keeps the ordered font's glyphs in a page of its own. The quad's
/// UVs run `u0..u0 + du` over `w x h`: every caller's cells are cooked to their screen size (`du` 12 or 10), so each texel
/// lands on one pixel.
// Inlined into draw_glyph (resident, as before) and the file select's glyphs (title bank): no resident copy of its own.
#[inline(always)]
pub fn draw_cell(page: TexturePage, u0: u8, v0: u8, du: u8, x: i16, y: i16, w: i16, h: i16, rgb: (u8, u8, u8), alpha: u8) {
    if alpha == 0 {
        return;
    }
    let u1 = u0 + du;
    let v1 = v0 + du;
    // PSX quad fan order: TL, TR, BL, BR.
    let verts = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)];
    let uvs = [(u0, v0), (u1, v0), (u0, v1), (u1, v1)];

    // 1. bg - 255 * a: tint 0x80 = subtract the full texel intensity.
    let cut = ((alpha as i32 * 128) / 255) as u8;
    gpu::draw_quad_textured_gouraud_material(
        verts,
        uvs,
        [(cut, cut, cut); 4],
        material(page, BlendMode::Subtract),
    );
    // 2. + prim * a.
    if rgb != (0, 0, 0) {
        let s = |c: u8| ((c as i32 * alpha as i32 * 128) / (255 * 255)) as u8;
        let tint = (s(rgb.0), s(rgb.1), s(rgb.2));
        gpu::draw_quad_textured_gouraud_material(verts, uvs, [tint; 4], material(page, BlendMode::Add));
    }
}

/// Draw `s` in the NES font at OoT's textbox metrics: cells at
/// `scale_pct` of 16 px, the pen advancing `sFontWidths * scale` per glyph
/// (truncated, as `Message_DrawText` does). `(x, y)` is the first cell's
/// top-left. Colour `rgb`, alpha 0..255. Returns the pen X after the last glyph.
pub fn draw_nes_text(x: i16, y: i16, s: &str, scale_pct: i32, rgb: (u8, u8, u8), alpha: u8) -> i16 {
    walk_nes_text(x, y, s, scale_pct, rgb, alpha, true)
}

/// [`draw_nes_text`]'s pen walk, drawing only when `draw` ([`message_width`] measures with it). Besides glyphs a message
/// line holds the cook's tokens (`message_data.rs`): colour changes, `MESSAGE_SHIFT` (`textPosX += n`), the item icon's
/// 32 px (`Message_DrawItemIcon`, drawn by the text box), the button and stick glyphs, the save's name in eight slots and
/// the clock (`MESSAGE_TIME`) in five places.
#[inline(never)]
#[cfg_attr(target_arch="mips",optimize(size))]
fn walk_nes_text(x: i16, y: i16, s: &str, scale_pct: i32, rgb: (u8, u8, u8), alpha: u8, draw: bool) -> i16 {
    use crate::message::{TOKEN_GLYPH_FIRST, TOKEN_GLYPH_LAST, TOKEN_ITEM_ICON, TOKEN_NAME, TOKEN_NAME_LAST, TOKEN_SHIFT, TOKEN_TIME, TOKEN_SKULL};
    let Some(f) = font() else {
        return x;
    };
    let size = ((16 * scale_pct) / 100) as i16;
    let mut pen = x as i32;
    let mut colour = rgb;
    let mut name: Option<([u8; 8], usize)> = None;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let mut c = bytes[i];
        i += 1;
        // 0x10..0x17: a colour change inside a message line (see the extractor's `decode_pages`); the shadow pass stays black.
        if (0x10..=0x17).contains(&c) {
            if rgb != (0, 0, 0) {
                const MSG_COLOURS: [(u8, u8, u8); 8] = [(0, 0, 0), (255, 60, 60), (70, 255, 80), (80, 90, 255), (100, 180, 255), (255, 150, 180), (225, 255, 50), (0, 0, 0)];
                colour = if c == 0x10 { rgb } else { MSG_COLOURS[(c - 0x10) as usize] };
            }
            continue;
        }
        if c == TOKEN_SHIFT {
            pen += i32::from(bytes.get(i).copied().unwrap_or(0));
            i += 1;
            continue;
        }
        if c == TOKEN_ITEM_ICON {
            pen += 32;
            continue;
        }
        if c == TOKEN_SKULL {
            c = crate::message::skull_digit(bytes.get(i).copied().unwrap_or(3));
            i += 1;
            if c == 0 { continue; }
        }
        if c == TOKEN_TIME {
            // `MESSAGE_TIME`: one character of "hh:mm" at the place the next byte names, then drawn as any glyph.
            c = crate::gossip::clock_char(crate::NEW_GAME_DAY_TIME, bytes.get(i).copied().unwrap_or(0));
            i += 1;
        }
        if (TOKEN_GLYPH_FIRST..=TOKEN_GLYPH_LAST).contains(&c) {
            let j = c - TOKEN_GLYPH_FIRST;
            if let Some(advances) = f.extra {
                // A generic item prompt stays one reveal tick. Its three keys use the
                // same cells as the individual prompts, in HUD order. Cell 1 now
                // holds the movement pad for schemes where it moves Link.
                let step = (i32::from(advances[j as usize]) * scale_pct) / 100;
                for part in 0..if j == 1 { 3 } else { 1 } {
                    if draw {
                        let slot = glyph::prompt_cell(j, part, crate::padtap::direct_cells());
                        draw_font_cell(EXTRA_U + (slot % 8) * CELL, EXTRA_V + (slot / 8) * CELL, NES_SPAN, pen as i16, y, size, size, colour, alpha);
                    }
                    pen += step;
                }
            }
            continue;
        }
        if (TOKEN_NAME..=TOKEN_NAME_LAST).contains(&c) {
            let (chars, len) = *name.get_or_insert_with(crate::message::player_name);
            let k = usize::from(c - TOKEN_NAME);
            if k >= len {
                continue;
            }
            c = chars[k];
        }
        if draw {
            if let Some(k) = nes_glyph(f, c) {
                draw_glyph(f, k, NES_SPAN, pen as i16, y, size, size, colour, alpha);
            }
        }
        pen += (nes_advance(f, c) * scale_pct) / 100;
    }
    pen as i16
}

/// The pen advance of `s` at the textbox scale: how far a line's text reaches.
pub fn message_width(s: &str) -> i16 {
    walk_nes_text(0, 0, s, TEXT_SCALE_PCT, (0, 0, 0), 0, false)
}

/// One textbox line exactly as `Message_DrawTextChar`: a black drop-shadow copy
/// at (+1, +1) then the text in `rgb`, both at `alpha`, at the NES scale. Two calls of [`draw_nes_text`]: inlined into every caller.
#[inline(always)]
pub fn draw_message_text(x: i16, y: i16, s: &str, rgb: (u8, u8, u8), alpha: u8) {
    draw_nes_text(
        x + TEXT_SHADOW_OFFSET,
        y + TEXT_SHADOW_OFFSET,
        s,
        TEXT_SCALE_PCT,
        (0, 0, 0),
        alpha,
    );
    draw_nes_text(x, y, s, TEXT_SCALE_PCT, rgb, alpha);
}

/// Draw uppercase `s` from the ordered font (the `kanji` fullwidth letters
/// `En_Mag` prints) with fixed metrics: each cell `cell_px` square, the pen
/// advancing `advance_px` per glyph (`EnMag_DrawCharTexture` + `YREG(8)`).
/// Characters outside A..Z advance without drawing. No shadow: the caller
/// draws its own offset pass, as the decomp does. Boot-bank code: its one caller is the title's PRESS START.
#[inline(never)]
#[cfg_attr(all(target_arch = "mips", not(feature = "modeltest")), link_section = ".text.oot_boot")]
pub fn draw_ordered_text(
    x: i16,
    y: i16,
    s: &str,
    cell_px: i16,
    advance_px: i16,
    rgb: (u8, u8, u8),
    alpha: u8,
) {
    let Some(f) = font() else {
        return;
    };
    let mut pen = x;
    for &c in s.as_bytes() {
        if let Some(k) = title_glyph(f, c) {
            draw_glyph(f, k, TITLE_SPAN, pen, y, cell_px, cell_px, rgb, alpha);
        }
        pen += advance_px;
    }
}

/// The title's Start prompt: the SDK's 12 px ink tile of the button `bind::START` names, baked by `pad_font.rs` into the extra
/// glyphs' spare cell 12, drawn texel for pixel through the text's own cell draw. Boot-bank code, as its one caller.
#[inline(never)]
#[cfg_attr(all(target_arch = "mips", not(feature = "modeltest")), link_section = ".text.oot_boot")]
pub fn draw_start_prompt(x: i16, y: i16, rgb: (u8, u8, u8), alpha: u8) {
    if font().is_some() {
        draw_font_cell(EXTRA_U + 4 * CELL, EXTRA_V + CELL, NES_SPAN, x, y, 12, 12, rgb, alpha);
    }
}

/// Debug-HUD text: `s` at `(x, y)` in the NES font at the textbox scale, no
/// shadow. `tint` keeps the old per-texel-multiplier convention (`0x80` =
/// unmodulated white, `(0xE0, 0x20, 0x20)` a red): it is mapped to the prim
/// colour, so `tint * 2` saturates at white.
#[allow(dead_code)] // only the debug-HUD feature builds call it
pub fn draw_text(x: i16, y: i16, s: &str, tint: (u8, u8, u8)) {
    let c = |v: u8| ((v as i32 * 255) / 128).min(255) as u8;
    draw_nes_text(x, y, s, TEXT_SCALE_PCT, (c(tint.0), c(tint.1), c(tint.2)), 255);
}

// ── tiny heap-free integer formatting for debug HUDs ────────────────────────
//
// `psx_font::hex::u16_hex` already covers hex `u16`s; these cover the *signed
// decimal* values a camera/position HUD wants (e.g. world X/Y/Z). Both return a
// fixed stack buffer whose `as_str()` feeds straight into `draw_text`.

/// A signed `i32` formatted as right-trimmed decimal, e.g. `"-1234"` (the SDK's `I32Dec`).
pub type DecI32 = psx_math::fmt::I32Dec;

/// Format `v` as signed decimal into a fixed stack buffer.
pub fn dec_i32(v: i32) -> DecI32 {
    psx_math::fmt::i32_dec_owned(v)
}
