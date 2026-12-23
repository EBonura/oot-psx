//! 2D sprite extraction: cook OoT IA8 textures into small tinted PS1 sprites
//! (OSPR) the runtime uploads as HUD / menu icons.
//!
//! Used for the gameplay heart (`gHeartFullTex`) and for file-select prompt
//! textures (e.g. `gFileSelPleaseSelectAFileENGTex`). All of these are N64 **IA8**
//! (4-bit intensity + 4-bit alpha per texel, 1 byte/texel). We bake a flat tint
//! per intensity level and turn the IA8 alpha into PS1 texture transparency
//! (index 0 = the transparent colour 0x0000).

use crate::rom::Rom;

/// `gHeartFullTex`: 16x16 IA8 in `parameter_static` at offset 0x400; drawn with
/// `HEARTS_PRIM_R/G/B = (255,70,50)` (`include/interface.h`).
const HEART_FULL_OFFSET: usize = 0x400;
const HEART_RGB: (u8, u8, u8) = (255, 70, 50);
/// `gMoonTex` byte offset within decompressed `gameplay_keep` (seg 4), and the
/// decomp prim tint (z_kankyo.c:1505). Offset verified from gMoonDL's G_SETTIMG
/// (0x040383A0) in the decompressed ROM.
const MOON_TEX_OFFSET: usize = 0x383A0;
const MOON_RGB: (u8, u8, u8) = (240, 255, 180);

/// `gFileSelPleaseSelectAFileENGTex`: 128x16 IA8 in `title_static`
/// (`assets/xml/textures/title_static.xml`). The prompt is white text.
const FILESEL_HEADER_OFFSET: usize = 0x2F700;
const FILESEL_HEADER_W: u16 = 128;
const FILESEL_HEADER_H: u16 = 16;
const WHITE: (u8, u8, u8) = (255, 255, 255);

/// Pack an intensity level (1..15) tinted by `tint` into ABGR1555, matching
/// `texture.rs` (`(b5 << 10) | (g5 << 5) | r5`, STP clear = opaque).
fn pack_tint(level: u16, tint: (u8, u8, u8)) -> u16 {
    let scale = |c: u8| (((c as u16 * level) / 15) >> 3).min(31);
    (scale(tint.2) << 10) | (scale(tint.1) << 5) | scale(tint.0)
}

/// Cook an IA8 texel block into an OSPR blob: a `w`x`h` 4-bit indexed sprite
/// (index 0 transparent where alpha is low, 1..15 = `tint` shades by intensity)
/// + a 16-entry ABGR1555 CLUT. `w` must be even (4-bit row packing).
fn ia8_to_ospr(ia8: &[u8], w: u16, h: u16, tint: (u8, u8, u8)) -> Vec<u8> {
    let n = w as usize * h as usize;
    let mut indices = vec![0u8; n];
    for (i, &byte) in ia8.iter().take(n).enumerate() {
        let intensity = byte >> 4;
        let alpha = byte & 0x0F;
        indices[i] = if alpha >= 8 { intensity.max(1) } else { 0 };
    }
    let mut clut = [0u16; 16];
    for k in 1..16u16 {
        clut[k as usize] = pack_tint(k, tint);
    }
    write_ospr(w, h, &indices, &clut)
}

/// Extract an IA8 texture from `dma_file` at `off` (`w`x`h`) and cook it tinted.
fn extract_ia8(
    rom: &Rom,
    dma_file: &str,
    off: usize,
    w: u16,
    h: u16,
    tint: (u8, u8, u8),
) -> Option<Vec<u8>> {
    let data = rom.file_by_name(dma_file).ok()?;
    let ia8 = data.get(off..off + w as usize * h as usize)?; // IA8 = 1 byte/texel
    Some(ia8_to_ospr(ia8, w, h, tint))
}

/// `gRupeeCounterIconTex`: 16x16 IA8 in `parameter_static` at 0x1F00, drawn
/// with prim colour (200, 255, 100) for the child wallet (z_parameter.c
/// Interface_Draw). `gCounterDigit0Tex`: ten 8x16 I8 glyphs from 0x3040 (128
/// bytes each), drawn white.
const RUPEE_ICON_OFFSET: usize = 0x1F00;
const RUPEE_ICON_RGB: (u8, u8, u8) = (200, 255, 100);
pub(crate) const COUNTER_DIGIT0_OFFSET: usize = 0x3040;

/// The rupee counter icon, tinted.
pub fn extract_rupee_icon(rom: &Rom) -> Option<Vec<u8>> {
    extract_ia8(rom, "parameter_static", RUPEE_ICON_OFFSET, 16, 16, RUPEE_ICON_RGB)
}

/// The ten counter digits side by side in one opaque 128x16 4-bit strip
/// (glyph `d` at u = 8 * d), white; I8 intensity 0 stays transparent.
pub fn extract_counter_digits(rom: &Rom) -> Option<Vec<u8>> {
    let data = rom.file_by_name("parameter_static").ok()?;
    let (dw, dh) = (128u16, 16u16);
    let mut indices = vec![0u8; dw as usize * dh as usize];
    for d in 0..10usize {
        let base = COUNTER_DIGIT0_OFFSET + d * 8 * 16;
        let glyph = data.get(base..base + 8 * 16)?;
        for y in 0..16usize {
            for x in 0..8usize {
                let i = glyph[y * 8 + x];
                indices[y * dw as usize + d * 8 + x] = if i == 0 { 0 } else { (i >> 4).max(1) };
            }
        }
    }
    let mut clut = [0u16; 16];
    for k in 1..16u16 {
        clut[k as usize] = pack_tint(k, WHITE);
    }
    Some(write_ospr(dw, dh, &indices, &clut))
}

/// The gameplay HUD heart (`gHeartFullTex`, red-tinted).
pub fn extract_heart(rom: &Rom) -> Option<Vec<u8>> {
    extract_ia8(
        rom,
        "parameter_static",
        HEART_FULL_OFFSET,
        16,
        16,
        HEART_RGB,
    )
}

/// Four original parameter_static health shapes, preserving the established
/// full-heart tint/quantization and shared CLUT. Existing full sprite is unchanged.
pub fn extract_heart_parts(rom:&Rom)->Option<Vec<u8>>{
    let mut out=b"HRT1".to_vec();
    for offset in [0,0x100,0x200,0x300]{
        let part=extract_ia8(rom,"parameter_static",offset,16,16,HEART_RGB)?;
        if part.len()!=176{return None;}out.extend_from_slice(&part);
    }
    Some(out)
}

/// The file-select header (`gFileSelPleaseSelectAFileENGTex`, white).
pub fn extract_filesel_header(rom: &Rom) -> Option<Vec<u8>> {
    extract_ia8(
        rom,
        "title_static",
        FILESEL_HEADER_OFFSET,
        FILESEL_HEADER_W,
        FILESEL_HEADER_H,
        WHITE,
    )
}

// ── File-select buttons / strip / cursor (real OoT ovl_file_choose assets) ───
//
// All in `title_static` (NTSC 1.2), offsets re-verified from title_static.xml.
// The FILE/Copy/Erase/Options buttons are IA16 (8b intensity + 8b alpha, 2B/texel)
// tinted blue; the controls strip is IA8 cyan; the selection highlight is I8
// (intensity-only) cyan, drawn additive. Non-pow2 sprites are padded to a pow2
// box (real texels top-left) so the runtime's texture window is valid.
const FILESEL_BLUE: (u8, u8, u8) = (100, 150, 255);
const FILESEL_CYAN: (u8, u8, u8) = (100, 255, 255);
const HIGHLIGHT_CYAN: (u8, u8, u8) = (155, 255, 255);

/// Cook an N64 IA16 block (`sw`x`sh`, 2 bytes/texel: intensity then alpha) into a
/// padded `dw`x`dh` 4-bit OSPR (real texels top-left, rest transparent), tinted.
fn ia16_to_ospr(data: &[u8], sw: u16, sh: u16, dw: u16, dh: u16, tint: (u8, u8, u8)) -> Vec<u8> {
    let mut indices = vec![0u8; dw as usize * dh as usize];
    for y in 0..sh as usize {
        for x in 0..sw as usize {
            let t = (y * sw as usize + x) * 2;
            if t + 1 < data.len() {
                let (i, a) = (data[t], data[t + 1]);
                indices[y * dw as usize + x] = if a >= 0x80 { (i >> 4).max(1) } else { 0 };
            }
        }
    }
    let mut clut = [0u16; 16];
    for k in 1..16u16 {
        clut[k as usize] = pack_tint(k, tint);
    }
    write_ospr(dw, dh, &indices, &clut)
}

/// Extract+cook an IA16 texture from `dma_file` at `off`, padded to `dw`x`dh`.
fn extract_ia16(
    rom: &Rom,
    dma: &str,
    off: usize,
    sw: u16,
    sh: u16,
    dw: u16,
    dh: u16,
    tint: (u8, u8, u8),
) -> Option<Vec<u8>> {
    let data = rom.file_by_name(dma).ok()?;
    let block = data.get(off..off + 2 * sw as usize * sh as usize)?;
    Some(ia16_to_ospr(block, sw, sh, dw, dh, tint))
}

/// Cook an N64 IA8 block (`sw`x`sh`) into a `dw`x`dh` 4-bit OSPR, nearest-
/// resampling (used to fit the 144-wide controls strip into a <=128 texture
/// window -- the PS1 texture window caps at 128).
fn ia8_to_ospr_scaled(
    data: &[u8],
    sw: u16,
    sh: u16,
    dw: u16,
    dh: u16,
    tint: (u8, u8, u8),
) -> Vec<u8> {
    let mut indices = vec![0u8; dw as usize * dh as usize];
    for y in 0..dh as usize {
        let sy = y * sh as usize / dh as usize;
        for x in 0..dw as usize {
            let sx = x * sw as usize / dw as usize;
            if let Some(&byte) = data.get(sy * sw as usize + sx) {
                let (i, a) = (byte >> 4, byte & 0x0F);
                indices[y * dw as usize + x] = if a >= 8 { i.max(1) } else { 0 };
            }
        }
    }
    let mut clut = [0u16; 16];
    for k in 1..16u16 {
        clut[k as usize] = pack_tint(k, tint);
    }
    write_ospr(dw, dh, &indices, &clut)
}

/// Cook an N64 I8 block (`sw`x`sh`, 1 byte/texel intensity, NO alpha) into a
/// padded `dw`x`dh` 4-bit OSPR. Index 0 only where intensity is 0 (keys out the
/// black background). The CLUT entries set the STP bit (0x8000) so the runtime's
/// semi-transparent (additive) primitive actually blends each texel -- on PS1,
/// semi-transparency is per-texel via the STP bit; without it a textured
/// primitive draws every non-zero texel opaque regardless of its blend mode.
fn i8_to_ospr(data: &[u8], sw: u16, sh: u16, dw: u16, dh: u16, tint: (u8, u8, u8)) -> Vec<u8> {
    let mut indices = vec![0u8; dw as usize * dh as usize];
    for y in 0..sh as usize {
        for x in 0..sw as usize {
            if let Some(&i) = data.get(y * sw as usize + x) {
                indices[y * dw as usize + x] = if i == 0 { 0 } else { (i >> 4).max(1) };
            }
        }
    }
    let mut clut = [0u16; 16];
    for k in 1..16u16 {
        clut[k as usize] = pack_tint(k, tint) | 0x8000; // STP=1 -> blends additively
    }
    write_ospr(dw, dh, &indices, &clut)
}

fn extract_ia8_scaled(
    rom: &Rom,
    dma: &str,
    off: usize,
    sw: u16,
    sh: u16,
    dw: u16,
    dh: u16,
    tint: (u8, u8, u8),
) -> Option<Vec<u8>> {
    let data = rom.file_by_name(dma).ok()?;
    let block = data.get(off..off + sw as usize * sh as usize)?;
    Some(ia8_to_ospr_scaled(block, sw, sh, dw, dh, tint))
}

fn extract_i8(
    rom: &Rom,
    dma: &str,
    off: usize,
    sw: u16,
    sh: u16,
    dw: u16,
    dh: u16,
    tint: (u8, u8, u8),
) -> Option<Vec<u8>> {
    let data = rom.file_by_name(dma).ok()?;
    let block = data.get(off..off + sw as usize * sh as usize)?;
    Some(i8_to_ospr(block, sw, sh, dw, dh, tint))
}

/// `gFileSelFile1/2/3ButtonENGTex` (IA16 64x16, blue) -- the three file buttons.
pub fn extract_filesel_file1(rom: &Rom) -> Option<Vec<u8>> {
    extract_ia16(rom, "title_static", 0x35780, 64, 16, 64, 16, FILESEL_BLUE)
}
pub fn extract_filesel_file2(rom: &Rom) -> Option<Vec<u8>> {
    extract_ia16(rom, "title_static", 0x35F80, 64, 16, 64, 16, FILESEL_BLUE)
}
pub fn extract_filesel_file3(rom: &Rom) -> Option<Vec<u8>> {
    extract_ia16(rom, "title_static", 0x36780, 64, 16, 64, 16, FILESEL_BLUE)
}
/// `gFileSelCopy/Erase/OptionsButtonENGTex` (IA16 64x16, blue).
pub fn extract_filesel_copy(rom: &Rom) -> Option<Vec<u8>> {
    extract_ia16(rom, "title_static", 0x34F80, 64, 16, 64, 16, FILESEL_BLUE)
}
pub fn extract_filesel_erase(rom: &Rom) -> Option<Vec<u8>> {
    extract_ia16(rom, "title_static", 0x37780, 64, 16, 64, 16, FILESEL_BLUE)
}
pub fn extract_filesel_options(rom: &Rom) -> Option<Vec<u8>> {
    extract_ia16(rom, "title_static", 0x37F80, 64, 16, 64, 16, FILESEL_BLUE)
}
/// `gFileSelControlsENGTex` (IA8 144x16, cyan) -- bottom controls strip,
/// downscaled to 128 wide (the PS1 texture window caps at 128; 256 would panic). The game draws it texel for pixel; its "A-" and
/// "B-" are the SDK's 12 px ink prompts of the buttons the port binds, in two columns (`controls_prompts`).
pub fn extract_filesel_controls(rom: &Rom) -> Option<Vec<u8>> {
    let mut blob = extract_ia8_scaled(rom, "title_static", 0x34080, 144, 16, 128, 16, FILESEL_CYAN)?;
    controls_prompts(&mut blob[16..16 + 128 * 16 / 2]);
    Some(blob)
}

/// The cooked strip reads "A-Decide (dot) B-Cancel" in one run of texels. It is laid out again in two columns, each a prompt, 3 clear
/// texels and its word, with the dot between them: the word's and the dot's source columns and where each goes.
pub const CONTROLS_MOVES: [(std::ops::Range<usize>, usize); 3] = [(27..62, 23), (62..69, 62), (82..116, 89)];
/// Each column's 12 px ink prompt: its left texel and the binding ("Decide" follows at 23, "Cancel" at 89).
pub const CONTROLS_PROMPTS: [(usize, u16); 2] = [(8, crate::pad_icons::bind::A), (74, crate::pad_icons::bind::B)];

/// Lay the strip out as `CONTROLS_MOVES` and `CONTROLS_PROMPTS` say (prompts on the text's rows 2 to 13).
pub fn controls_prompts(pixels: &mut [u8]) {
    let old: Vec<u8> = (0..128 * 16).map(|i| pixels[i / 2] >> (i % 2 * 4) & 15).collect();
    let mut idx = vec![0u8; 128 * 16];
    for (columns, to) in CONTROLS_MOVES {
        for y in 0..16 {
            idx[y * 128 + to..y * 128 + to + columns.len()].copy_from_slice(&old[y * 128 + columns.start..y * 128 + columns.end]);
        }
    }
    for (x, mask) in CONTROLS_PROMPTS {
        crate::pad_icons::paste(&mut idx, 128, mask, 12, crate::pad_icons::buttons::Style::Ink, x, 2);
    }
    for (i, b) in pixels.iter_mut().enumerate() {
        *b = idx[2 * i] | idx[2 * i + 1] << 4;
    }
}
/// `gFileSelBigButtonHighlightTex` (I8 72x24, cyan) -- the pulsing selection
/// highlight, padded to 128x32, drawn additive.
pub fn extract_filesel_highlight(rom: &Rom) -> Option<Vec<u8>> {
    extract_i8(
        rom,
        "title_static",
        0x29100,
        72,
        24,
        128,
        32,
        HIGHLIGHT_CYAN,
    )
}

/// The title-screen moon (`gMoonTex`, IA8 64x64 in gameplay_keep @ 0x383A0 --
/// verified via gMoonDL's G_SETTIMG). Tinted with the decomp prim colour
/// (z_kankyo.c:1505 gDPSetPrimColor 240,255,180). Drawn as a textured billboard
/// by the title (intro.rs), replacing the old flat disc.
pub fn extract_moon(rom: &Rom) -> Option<Vec<u8>> {
    extract_ia8(rom, "gameplay_keep", MOON_TEX_OFFSET, 64, 64, MOON_RGB)
}

/// OSPR v1: `magic("OSPR")`, `version u16`, `w u16`, `h u16`, `format u16`
/// (0 = 4-bit), `num_clut u16`, `pad u16` (16-byte header), then packed 4-bit
/// pixels (low nibble = left texel), then the CLUT (ABGR1555 LE). 4-aligned.
fn write_ospr(w: u16, h: u16, indices: &[u8], clut: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"OSPR");
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // format 0 = 4-bit indexed
    out.extend_from_slice(&(clut.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // pad -> 16-byte header
    for px in indices.chunks(2) {
        let lo = px[0] & 0x0F;
        let hi = px.get(1).copied().unwrap_or(0) & 0x0F;
        out.push((hi << 4) | lo);
    }
    for &c in clut {
        out.extend_from_slice(&c.to_le_bytes());
    }
    while out.len() % 4 != 0 {
        out.push(0);
    }
    out
}

// ── Gameplay HUD buttons, action labels and textbox backgrounds ─────────────
//
// `parameter_static` (button art) and `do_action_static` (action labels) offsets
// come from `assets/xml/textures/*.xml`. The button, label and arrow textures are
// grey-ramp sprites: the runtime colours them with the vertex colour the N64 sets
// as the primitive colour (A blue, B green, C yellow), so the cook is white.

/// `gNaviCUpENGTex`: IA4 32x8 in `parameter_static`.
const NAVI_CUP_OFFSET: usize = 0x2FC0;
/// English `gCheckDoActionENGTex` / `gSpeakDoActionENGTex`: IA4 48x16 in
/// `do_action_static`.
const DO_ACTION_CHECK_OFFSET: usize = 0x2D00;
const DO_ACTION_SPEAK_OFFSET: usize = 0x4200;
const DO_ACTION_ENTER_OFFSET: usize = 0x2E80;
const DO_ACTION_OPEN_OFFSET: usize = 0x3180;
/// English `gNextDoActionENGTex`.
const DO_ACTION_NEXT_OFFSET: usize = 0x4380;
/// English `gReturnDoActionENGTex` (`DO_ACTION_RETURN`, slot 3 of the English block: Check 0x2D00, Enter 0x2E80, Return 0x3000, Open 0x3180).
const DO_ACTION_RETURN_OFFSET: usize = 0x3000;
/// English `gGrabDoActionENGTex` (`DO_ACTION_GRAB`, slot 0x11: the label of a liftable actor) and `gThrowDoActionENGTex`
/// (`DO_ACTION_THROW`, slot 9: Link carries one).
const DO_ACTION_GRAB_OFFSET: usize = 0x4500;
const DO_ACTION_THROW_OFFSET: usize = 0x3900;
/// `gMessageContinueTriangleTex`: I4 16x16 in `message_static`.
const CONTINUE_TRIANGLE_OFFSET: usize = 0x4000;

/// One IA4 texel (4 bits: 3-bit intensity, 1-bit alpha) of `data`'s row-major
/// `w`-wide image, as a 4-bit PS1 index: 0 where alpha is clear, else 1..15 by
/// intensity.
fn ia4_texel(data: &[u8], w: usize, x: usize, y: usize) -> u8 {
    let n = y * w + x;
    let byte = data.get(n / 2).copied().unwrap_or(0);
    let nib = if n % 2 == 0 { byte >> 4 } else { byte & 0x0F };
    if nib & 1 == 0 {
        0
    } else {
        let i3 = (nib >> 1) as u32;
        ((i3 * 15 + 3) / 7).clamp(1, 15) as u8
    }
}

/// One IA8 texel (4-bit intensity, 4-bit alpha) as a 4-bit index.
fn ia8_texel(b: u8) -> u8 {
    if (b & 0x0F) >= 8 {
        (b >> 4).max(1)
    } else {
        0
    }
}

/// `gSelectionCursorTex` in gameplay_keep (NTSC 1.2): after `gGameplayKeepTex_CE60`, which its XML names by offset.
const SELECTION_CURSOR_OFFSET: usize = 0xD260;

/// English `gStopDoActionENGTex` (`DO_ACTION_STOP`, slot 0x12: B while the ocarina plays).
const DO_ACTION_STOP_OFFSET: usize = 0x4680;

/// Free play's B label (`Message_StartOcarina`: Interface_LoadActionLabelB(DO_ACTION_STOP)): "Stop", then "Throw" again, each 48x16
/// as the button atlas packs its rows (4-bit, low nibble first, 384 bytes). The Ocarina image puts "Stop" in the HUD page's "Throw"
/// cell while Link plays (nothing is thrown then) and "Throw" back at the put-away.
pub fn extract_ocarina_labels(rom: &Rom) -> Option<Vec<u8>> {
    let da = rom.file_by_name("do_action_static").ok()?;
    let mut out = Vec::with_capacity(768);
    for off in [DO_ACTION_STOP_OFFSET, DO_ACTION_THROW_OFFSET] {
        let tex = da.get(off..off + 48 * 16 / 2)?;
        for y in 0..16 {
            for x in (0..48).step_by(2) {
                out.push(ia4_texel(tex, 48, x, y) | ia4_texel(tex, 48, x + 1, y) << 4);
            }
        }
    }
    Some(out)
}

/// The HUD button atlas, a 128x96 white-ramp 4-bit OSPR (rows 64..95, which the game copies to the HUD page: (0,64) "Grab",
/// (0,80) "Throw", 48x16):
/// (0,0) to (63,31): the eight controller prompts (`pad_icons::HUD_TILES`, 16x16 each, the SDK's colour tiles and palette);
/// (0,32): the C-up "Navi" label (32x8); (0,48) "Check" and (48,48) "Speak"
/// do-action labels (48x16); (32,32) "Enter", (80,32) "Open"; (64,0) "Next", (64,16) "Return"; (96,48): the message continue triangle (16x16);
/// (112,0) the shop's prompt arrow (16x24), (48,64) its cursor.
/// After the atlas: its ramp (32 bytes), the label strip (`action_labels`), the prompts' palette (32 bytes).
pub fn extract_hud_buttons(rom: &Rom) -> Option<Vec<u8>> {
    let ps = rom.file_by_name("parameter_static").ok()?;
    let da = rom.file_by_name("do_action_static").ok()?;
    let ms = rom.file_by_name("message_static").ok()?;
    let (w, h) = (128usize, 96usize);
    let mut idx = vec![0u8; w * h];
    for (v, off) in [(64, DO_ACTION_GRAB_OFFSET), (80, DO_ACTION_THROW_OFFSET)] {
        let tex = da.get(off..off + 48 * 16 / 2)?;
        for y in 0..16 {
            for x in 0..48 {
                idx[(v + y) * w + x] = ia4_texel(tex, 48, x, y);
            }
        }
    }
    // The buttons: the SDK's 16 px colour tiles of the buttons the port binds (`pad_icons::HUD_TILES`), four a row from (0,0), where
    // the N64's button disc and its C arrow were. They draw with the module's palette, which follows the label strip.
    for (k, mask) in crate::pad_icons::HUD_TILES.into_iter().enumerate() {
        crate::pad_icons::paste(&mut idx, w, mask, 16, crate::pad_icons::buttons::Style::Colour, k % 4 * 16, k / 4 * 16);
    }
    let navi = ps.get(NAVI_CUP_OFFSET..NAVI_CUP_OFFSET + 32 * 8 / 2)?;
    for y in 0..8 {
        for x in 0..32 {
            idx[(32 + y) * w + x] = ia4_texel(navi, 32, x, y);
        }
    }
    for (k, &off) in [DO_ACTION_CHECK_OFFSET, DO_ACTION_SPEAK_OFFSET].iter().enumerate() {
        let tex = da.get(off..off + 48 * 16 / 2)?;
        for y in 0..16 {
            for x in 0..48 {
                idx[(48 + y) * w + k * 48 + x] = ia4_texel(tex, 48, x, y);
            }
        }
    }
    for (u, off) in [(32, DO_ACTION_ENTER_OFFSET), (80, DO_ACTION_OPEN_OFFSET)] {
        let tex = da.get(off..off + 48 * 16 / 2)?;
        for y in 0..16 {
            for x in 0..48 {
                idx[(32 + y) * w + u + x] = ia4_texel(tex, 48, x, y);
            }
        }
    }
    // (64,0): the "Next" label (48x16), where the C-down and C-right arrows were.
    {
        let tex = da.get(DO_ACTION_NEXT_OFFSET..DO_ACTION_NEXT_OFFSET + 48 * 16 / 2)?;
        for y in 0..16 {
            for x in 0..48 {
                idx[y * w + 64 + x] = ia4_texel(tex, 48, x, y);
            }
        }
    }
    // (64,16): the "Return" label (48x16), under "Next".
    {
        let tex = da.get(DO_ACTION_RETURN_OFFSET..DO_ACTION_RETURN_OFFSET + 48 * 16 / 2)?;
        for y in 0..16 {
            for x in 0..48 {
                idx[(16 + y) * w + 64 + x] = ia4_texel(tex, 48, x, y);
            }
        }
    }
    // The continue triangle: I4, so the intensity is the index (0 clear), cooked to the 12 x 12 image of
    // `Message_DrawTextboxIcon`'s 75% bilinear texrect (drawn texel for texel, `hud.rs`).
    let tri = &crate::font::n64_screen_cell(ms.get(CONTINUE_TRIANGLE_OFFSET..CONTINUE_TRIANGLE_OFFSET + 16 * 16 / 2)?);
    for y in 0..16 {
        for x in 0..16 {
            let n = y * 16 + x;
            let b = tri[n / 2];
            idx[(48 + y) * w + 96 + x] = if n % 2 == 0 { b >> 4 } else { b & 0x0F };
        }
    }
    // Font_LoadMessageBoxIcon(TEXTBOX_ICON_ARROW), original message_static0x4100, cooked as the triangle.
    let arrow = &crate::font::n64_screen_cell(ms.get(0x4100..0x4100 + 16 * 16 / 2)?);
    for y in 0..16 { for x in 0..16 {
        let n = y * 16 + x;
        let b = arrow[n / 2];
        idx[(48 + y) * w + 112 + x] = if n % 2 == 0 { b >> 4 } else { b & 0x0f };
    }}
    // The shop's pictures (EnOssan_DrawCursor, EnOssan_DrawStickDirectionPrompts), in gameplay_keep one after the other from
    // 0xD260: gSelectionCursorTex (IA4 16x16) beside "Grab" and "Throw", gArrowCursorTex (IA8
    // 16x24) right of "Next".
    let gk = rom.file_by_name("gameplay_keep").ok()?;
    let cursor = gk.get(SELECTION_CURSOR_OFFSET..SELECTION_CURSOR_OFFSET + 0x80)?;
    let arrow = gk.get(SELECTION_CURSOR_OFFSET + 0x180..SELECTION_CURSOR_OFFSET + 0x300)?;
    for n in 0..16 * 24 {
        let (x, y) = (n % 16, n / 16);
        idx[y * w + 112 + x] = ia8_texel(arrow[n]);
        if y < 16 {
            idx[(64 + y) * w + 48 + x] = ia4_texel(cursor, 16, x, y);
        }
    }
    // D-pad Down's prompt (the direct scheme's middle item), in the one 16 px cell nothing uses: beside "Throw".
    {
        let (x, y) = crate::pad_icons::HUD_DOWN_CELL;
        assert!((0..256).all(|i| idx[(y + i / 16) * w + x + i % 16] == 0), "the Down prompt's cell is in use");
        crate::pad_icons::paste(&mut idx, w, crate::pad_icons::HUD_DIRECT_TILES[1], 16, crate::pad_icons::buttons::Style::Colour, x, y);
    }
    let mut clut = [0u16; 16];
    for k in 1..16u16 {
        clut[k as usize] = pack_tint(k, WHITE);
    }
    let mut out = write_ospr(w as u16, h as u16, &idx, &clut);
    out.extend_from_slice(&action_labels(&da)?);
    out.extend(crate::pad_icons::hud_clut().into_iter().flat_map(u16::to_le_bytes));
    Some(out)
}

/// More `DO_ACTION_*` labels of the English block (`0x2B80`, 0x180 bytes each): the action, the cell's left edge in the strip, its row (0, 1), and
/// the columns of the 48 x 16 picture it keeps (`game/src/hud.rs` `LABEL_CELLS` has the same cells; the strip's rows are the picture's 2 to 14).
pub const LABEL_CELLS: [(usize, usize, usize, std::ops::Range<usize>); 10] = [
    (0x00, 37, 0, 11..38), // Attack
    (0x05, 64, 0, 13..35), // Jump
    (0x13, 0, 0, 6..43),   // Put Away
    (0x0B, 86, 0, 13..35), // Climb
    (0x0C, 24, 1, 14..34), // Drop
    (0x0D, 0, 1, 13..37),  // Down
    (0x07, 44, 1, 15..34), // Dive
    (0x15, 63, 1, 21..28), // 1
    (0x16, 70, 1, 20..28), // 2
    (0x17, 78, 1, 20..29), // 3
];
const LABEL_STRIP_W: usize = 112;
const LABEL_ROWS: usize = 13;

/// The strip of [`LABEL_CELLS`], 112 x 26 4-bit texels, low nibble first, as it goes to VRAM after the atlas.
fn action_labels(da: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0u8; LABEL_STRIP_W / 2 * 2 * LABEL_ROWS];
    for (action, left, row, columns) in LABEL_CELLS {
        let at = 0x2B80 + action * 0x180;
        let tex = da.get(at..at + 0x180)?;
        for y in 0..LABEL_ROWS {
            for x in columns.clone() {
                let u = left + x - columns.start;
                let v = ia4_texel(tex, 48, x, y + 2);
                out[(row * LABEL_ROWS + y) * LABEL_STRIP_W / 2 + u / 2] |= v << (4 * (u % 2));
            }
        }
    }
    Some(out)
}

/// `message_static` textbox backgrounds, 128x64 each: `gDefaultMessageBackgroundTex`
/// (I4, black and blue boxes) at 0, `gSignMessageBackgroundTex` (IA4, wooden box)
/// at 0x1000. The blob is the two as OSPRs back to back (4-bit indices: the I4
/// intensity, or 0 / 1..15 for IA4; the runtime builds the CLUT per box type).
pub fn extract_hud_textbox(rom: &Rom) -> Option<Vec<u8>> {
    let ms = rom.file_by_name("message_static").ok()?;
    let (w, h) = (128usize, 64usize);
    let clut = [0u16; 16];
    let i4 = ms.get(0..w * h / 2)?;
    let mut black = vec![0u8; w * h];
    for n in 0..w * h {
        let b = i4[n / 2];
        black[n] = if n % 2 == 0 { b >> 4 } else { b & 0x0F };
    }
    let ia4 = ms.get(0x1000..0x1000 + w * h / 2)?;
    let mut wood = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            wood[y * w + x] = ia4_texel(ia4, w, x, y);
        }
    }
    let mut out = write_ospr(w as u16, h as u16, &black, &clut);
    out.extend_from_slice(&write_ospr(w as u16, h as u16, &wood, &clut));
    Some(out)
}

/// The ROM's actor shadow textures, from `gameplay_keep` (offsets walked from the
/// `gRupeeDL` anchor at 0x45150 through `assets/xml/objects/gameplay_keep.xml`, which
/// names the 32-byte `gGameplayKeepTex_46A40` at 0x46A40 on the way):
/// `gFootShadowDL` 0x4D6B0, `gFootShadowVtx` 0x4D710, `gFootShadowTex` 0x4D740
/// (IA16 32x64), `gCircleShadowDL` 0x4E740, `gCircleShadowVtx` 0x4E790,
/// `gCircleShadowTex` 0x4E7C0 (IA16 32x32). Each display list's G_SETTIMG must
/// point at its texture (checked). The textures are black with an alpha channel, so
/// the cook keeps `alpha >> 4` as a 4-bit index; the blob is the circle then the foot
/// as OSPRs (the runtime reads the pixels and builds its own CLUT).
pub fn extract_shadows(rom: &Rom) -> Option<Vec<u8>> {
    let gk = rom.file_by_name("gameplay_keep").ok()?;
    let word = |o: usize| u32::from_be_bytes([gk[o], gk[o + 1], gk[o + 2], gk[o + 3]]);
    // G_SETTIMG (0xFD70..): fmt IA, 16 bit, segment 4 address of the texture.
    if word(0x4E740) != 0xFD70_0000 || word(0x4E744) != 0x0400_0000 + 0x4E7C0 {
        return None;
    }
    if word(0x4D6B0 + 16) != 0xFD70_0000 || word(0x4D6B0 + 20) != 0x0400_0000 + 0x4D740 {
        return None;
    }
    let alpha = |off: usize, w: usize, h: usize| -> Option<Vec<u8>> {
        let t = gk.get(off..off + w * h * 2)?;
        Some((0..w * h).map(|n| t[n * 2 + 1] >> 4).collect())
    };
    let clut = [0u16; 16];
    let mut out = write_ospr(32, 32, &alpha(0x4E7C0, 32, 32)?, &clut);
    out.extend_from_slice(&write_ospr(32, 64, &alpha(0x4D740, 32, 64)?, &clut));
    Some(out)
}

// ── Item icons (icon_item_static) ───────────────────────────────────────────
//
// `gItemIconDekuStickTex`, `gItemIconDekuNutTex`, `gItemIconSlingshotTex` and `gItemIconOcarinaFairyTex`: RGBA32 32x32 in
// `icon_item_static` (`assets/xml/textures/icon_item_static.xml`). Each is quantised to a 15 colour palette
// (index 0 transparent) by median cut and written as one 32x32 OSPR; the blob is `ITM1` and the OSPRs in order.

/// File offsets of the icons the Deku slice uses, in blob order: stick, nut, slingshot, fairy ocarina (item id x 0x1000).
const ITEM_ICON_OFFSETS: [usize; 4] = [0x0, 0x1000, 0x6000, 0x7000];

/// The icon a message's `MESSAGE_ITEM_ICON` names (`Message_LoadItemIcon`) as a 32x32 OSPR: items below
/// `ITEM_MEDALLION_FOREST` (0x66) are the 32x32 `icon_item_static` ones (`GET_ITEM_ICON_VROM`), the rest the 24x24
/// `icon_item_24_static` quest icons (`GET_QUEST_ICON_VROM`), kept in the top left of the 32x32 texture.
pub fn message_item_icon(rom: &Rom, item: u8) -> Option<Vec<u8>> {
    const MEDALLION_FOREST: u8 = 0x66;
    let (file, size, index) = if item < MEDALLION_FOREST {
        ("icon_item_static", 32usize, item as usize)
    } else {
        ("icon_item_24_static", 24usize, (item - MEDALLION_FOREST) as usize)
    };
    let data = rom.file_by_name(file).ok()?;
    let bytes = size * size * 4;
    let icon = data.get(index * bytes..(index + 1) * bytes)?;
    let mut padded = vec![0u8; 32 * 32 * 4];
    for row in 0..size {
        padded[row * 128..row * 128 + size * 4].copy_from_slice(&icon[row * size * 4..(row + 1) * size * 4]);
    }
    let ospr = rgba32_to_ospr(&padded);
    (ospr.len() == 560).then_some(ospr)
}

/// One 32x32 RGBA32 icon as an OSPR: opaque texels (alpha >= 128) are quantised to 15 colours.
fn rgba32_to_ospr(data: &[u8]) -> Vec<u8> {
    let (indices, clut) = quantize_rgba32(data);
    write_ospr(32, 32, &indices, &clut)
}

/// RGBA32 texels as indices into 15 colours, 0 where they are not opaque.
fn quantize_rgba32(data: &[u8]) -> (Vec<u8>, [u16; 16]) {
    let texels: Vec<[u8; 4]> = data.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect();
    let mut opaque: Vec<[u8; 3]> = texels
        .iter()
        .filter(|t| t[3] >= 128)
        .map(|t| [t[0] & 0xF8, t[1] & 0xF8, t[2] & 0xF8])
        .collect();
    // Median cut: split the box with the widest channel range at its median until there are 15.
    let mut boxes: Vec<Vec<[u8; 3]>> = vec![std::mem::take(&mut opaque)];
    while boxes.len() < 15 {
        let widest = boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| b.len() > 1)
            .map(|(i, b)| {
                let range = |c: usize| {
                    let lo = b.iter().map(|p| p[c]).min().unwrap_or(0);
                    let hi = b.iter().map(|p| p[c]).max().unwrap_or(0);
                    (hi - lo) as u32
                };
                let (channel, spread) = (0..3).map(|c| (c, range(c))).max_by_key(|&(_, r)| r).unwrap_or((0, 0));
                (i, channel, spread)
            })
            .max_by_key(|&(_, _, spread)| spread);
        let Some((index, channel, spread)) = widest else { break };
        if spread == 0 {
            break;
        }
        let mut b = boxes.swap_remove(index);
        b.sort_by_key(|p| p[channel]);
        let upper = b.split_off(b.len() / 2);
        boxes.push(b);
        boxes.push(upper);
    }
    let mut palette: Vec<[u8; 3]> = boxes
        .iter()
        .filter(|b| !b.is_empty())
        .map(|b| {
            let n = b.len() as u32;
            [0, 1, 2].map(|c| (b.iter().map(|p| p[c] as u32).sum::<u32>() / n) as u8)
        })
        .collect();
    palette.sort();
    let mut clut = [0u16; 16];
    for (k, c) in palette.iter().enumerate() {
        // STP clear: opaque; the colour (0,0,0) would be transparent, so lift it by one step.
        let packed = ((c[2] as u16 >> 3) << 10) | ((c[1] as u16 >> 3) << 5) | (c[0] as u16 >> 3);
        clut[k + 1] = packed.max(0x0021);
    }
    let indices: Vec<u8> = texels
        .iter()
        .map(|t| {
            if t[3] < 128 {
                return 0;
            }
            let p = [t[0] & 0xF8, t[1] & 0xF8, t[2] & 0xF8];
            let dist = |c: &[u8; 3]| (0..3).map(|k| (c[k] as i32 - p[k] as i32).pow(2)).sum::<i32>();
            palette.iter().enumerate().min_by_key(|(_, c)| dist(c)).map_or(0, |(i, _)| i as u8 + 1)
        })
        .collect();
    (indices, clut)
}

/// The four C-button item icons (`ITM1` + four 560-byte OSPRs), then the ammo digit strip (one more 560-byte OSPR).
pub fn extract_item_icons(rom: &Rom) -> Option<Vec<u8>> {
    let data = rom.file_by_name("icon_item_static").ok()?;
    let mut out = b"ITM1".to_vec();
    for offset in ITEM_ICON_OFFSETS {
        let icon = rgba32_to_ospr(data.get(offset..offset + 32 * 32 * 4)?);
        if icon.len() != 560 {
            return None;
        }
        out.extend_from_slice(&icon);
    }
    // The ammo digits: gAmmoDigit0Tex, ten 8x8 IA8 glyphs at parameter_static 0x35C0, side by side in a 128x8 strip, white.
    let digits = rom.file_by_name("parameter_static").ok()?;
    let mut indices = vec![0u8; 128 * 8];
    for d in 0..10usize {
        let glyph = digits.get(0x35C0 + d * 64..0x35C0 + d * 64 + 64)?;
        for y in 0..8usize {
            for x in 0..8usize {
                let texel = glyph[y * 8 + x];
                indices[y * 128 + d * 8 + x] = if texel & 0x0F >= 8 { (texel >> 4).max(1) } else { 0 };
            }
        }
    }
    let mut clut = [0u16; 16];
    for k in 1..16u16 {
        clut[k as usize] = pack_tint(k, WHITE);
    }
    out.extend_from_slice(&write_ospr(128, 8, &indices, &clut));
    Some(out)
}

// ── File-select window (gFileSelWindow1Tex..20Tex) ──────────────────────────
/// The window's 20 IA16 tiles in `title_static`, row-major: five rows of 32, four columns 64, 64, 64, 48 wide
/// (z_file_choose.c FileSelect_SetWindowVtx lays the quads out the same way; gFileSelWindow1DL..3DL load the tiles).
const FILESEL_WINDOW_TILES: usize = 0xAC00;
pub const FILESEL_WINDOW_W: usize = 240;
pub const FILESEL_WINDOW_H: usize = 160;
const FILESEL_WINDOW_COLS: [usize; 4] = [64, 64, 64, 48];

/// The whole window as (intensity, alpha) pairs, 240 x 160 row-major.
fn filesel_window_ia(rom: &Rom) -> Option<Vec<(u8, u8)>> {
    let data = rom.file_by_name("title_static").ok()?;
    let mut out = vec![(0u8, 0u8); FILESEL_WINDOW_W * FILESEL_WINDOW_H];
    let mut off = FILESEL_WINDOW_TILES;
    for row in 0..5 {
        let mut x0 = 0;
        for &w in FILESEL_WINDOW_COLS.iter() {
            let tile = data.get(off..off + w * 32 * 2)?;
            for y in 0..32 {
                for x in 0..w {
                    let t = (y * w + x) * 2;
                    out[(row * 32 + y) * FILESEL_WINDOW_W + x0 + x] = (tile[t], tile[t + 1]);
                }
            }
            off += w * 32 * 2;
            x0 += w;
        }
    }
    Some(out)
}

/// Vertex columns of the window's alpha ramp: every 16 texels from 0 to 240.
const FILESEL_WINDOW_RAMP: usize = FILESEL_WINDOW_W / 16 + 1;

/// The warning labels the main menu shows beside Copy and Erase (z_file_choose.c sWarningLabels, English, IA8 128 x 16):
/// "No file to copy.", "No file to erase.", "There is no empty file.".
const FILESEL_WARNING_LABELS: [usize; 3] = [0x2AF00, 0x2B700, 0x2BF00];
pub const FILESEL_LABEL_W: usize = 128;
pub const FILESEL_LABEL_H: usize = 16;

/// The file-select window (`gFileSelWindow1Tex..20Tex`) and the warning labels drawn on it, cooked for the PS1. "OFSW", width
/// and height (u16), the alpha ramp (one byte per 16 texels, 16 bytes), three 16-entry CLUTs (subtractive, additive, labels),
/// the window's 4-bit texels, then the three labels' 4-bit texels, then the file select's sprites (the header and the
/// `--filesel-sprites` OSPRs: file 1..3, copy, erase, options, controls, highlight), each a u32 length and its bytes padded to 4.
///
/// The N64 draws it with `G_CC_MODULATEIA_PRIM` (colour = intensity x `windowColor` (100, 150, 255), alpha = texel alpha x
/// `windowAlpha`) and an XLU render mode. The texel alpha only depends on x (opaque at the left, clear from x 224 on), so the
/// guest takes it from the ramp through vertex colours and keeps the texture for the intensity: index 0 where the texel is clear,
/// else the intensity's top four bits. The first CLUT is white (the subtractive pass that takes the sky's share out), the second
/// the window colour by intensity (the additive pass); both set STP so every texel blends. The labels are white
/// (`gDPSetPrimColor` 255, 255, 255) and opaque where their alpha is set.
pub fn extract_filesel_window(rom: &Rom) -> Option<Vec<u8>> {
    let ia = filesel_window_ia(rom)?;
    let data = rom.file_by_name("title_static").ok()?;
    let mut labels = Vec::new();
    for &off in FILESEL_WARNING_LABELS.iter() {
        labels.extend_from_slice(data.get(off..off + FILESEL_LABEL_W * FILESEL_LABEL_H)?);
    }
    let mut out = cook_filesel_window(&ia, &labels);
    for sprite in [
        extract_filesel_header(rom)?,
        extract_filesel_file1(rom)?,
        extract_filesel_file2(rom)?,
        extract_filesel_file3(rom)?,
        extract_filesel_copy(rom)?,
        extract_filesel_erase(rom)?,
        extract_filesel_options(rom)?,
        extract_filesel_controls(rom)?,
        extract_filesel_highlight(rom)?,
    ] {
        out.extend_from_slice(&(sprite.len() as u32).to_le_bytes());
        out.extend_from_slice(&sprite);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    Some(out)
}

fn cook_filesel_window(ia: &[(u8, u8)], labels_ia8: &[u8]) -> Vec<u8> {
    let (w, h) = (FILESEL_WINDOW_W, FILESEL_WINDOW_H);
    let mut out = Vec::with_capacity(60 + w * h / 2);
    out.extend_from_slice(b"OFSW");
    out.extend_from_slice(&(w as u16).to_le_bytes());
    out.extend_from_slice(&(h as u16).to_le_bytes());
    // The ramp, sampled on the middle row (the left bevel's notch rows are clear texels, not a different ramp).
    for k in 0..FILESEL_WINDOW_RAMP - 1 {
        out.push(ia[(h / 2) * w + k * 16].1);
    }
    out.push(0);
    for k in 0..16u16 {
        let c: u16 = if k == 0 { 0 } else { 0xFFFF };
        out.extend_from_slice(&c.to_le_bytes());
    }
    for k in 0..16u16 {
        let c = if k == 0 { 0 } else { pack_tint(k, FILESEL_BLUE) | 0x8000 };
        out.extend_from_slice(&c.to_le_bytes());
    }
    for k in 0..16u16 {
        let c = if k == 0 { 0 } else { pack_tint(k, WHITE) };
        out.extend_from_slice(&c.to_le_bytes());
    }
    for px in ia.chunks(2) {
        let index = |t: (u8, u8)| if t.1 < 8 { 0 } else { (t.0 >> 4).max(1) };
        out.push(index(px[0]) | (index(px[1]) << 4));
    }
    for px in labels_ia8.chunks(2) {
        let index = |b: u8| if b & 0x0F < 8 { 0 } else { (b >> 4).max(1) };
        out.push(index(px[0]) | (index(px[1]) << 4));
    }
    out
}

#[cfg(test)]
mod filesel_window_tests {
    use super::*;

    #[test]
    fn the_window_ramp_falls_and_the_texels_follow_it() {
        // A synthetic window: intensity 0xF0 everywhere, alpha falling 255 -> 0 across x.
        let (w, h) = (FILESEL_WINDOW_W, FILESEL_WINDOW_H);
        let ia: Vec<(u8, u8)> = (0..w * h).map(|i| (0xF0, 255usize.saturating_sub((i % w) * 255 / 224) as u8)).collect();
        let labels = vec![0xFFu8; 3 * FILESEL_LABEL_W * FILESEL_LABEL_H];
        let blob = cook_filesel_window(&ia, &labels);
        assert_eq!(blob.len(), 8 + 16 + 96 + w * h / 2 + labels.len() / 2);
        assert_eq!(&blob[0..4], b"OFSW");
        assert_eq!(blob[8], 255);
        assert_eq!(blob[8 + 15], 0);
        assert!(blob[8..24].windows(2).all(|p| p[0] >= p[1]));
        // Texel (0, 0): index 15; texel 239 of a row: clear.
        let texels = &blob[120..];
        assert_eq!(texels[0] & 0x0F, 15);
        assert_eq!(texels[w / 2 - 1] >> 4, 0);
        // The additive CLUT carries STP on every visible entry, the subtractive one is white.
        assert_eq!(u16::from_le_bytes([blob[24 + 2], blob[24 + 3]]), 0xFFFF);
        assert!(u16::from_le_bytes([blob[56 + 30], blob[56 + 31]]) & 0x8000 != 0);
        // The labels: opaque white palette, every texel set.
        assert_eq!(u16::from_le_bytes([blob[88 + 30], blob[88 + 31]]) & 0x8000, 0);
        assert_eq!(*blob.last().unwrap(), 0xFF);
    }

    #[test]
    fn the_real_window_cooks_when_the_rom_is_present() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (rom, csv) = (root.join("rom/baserom.z64"), root.join("third_party/oot/baseroms/ntsc-1.2/segments.csv"));
        let Ok(rom) = Rom::load(&rom, &csv) else { return };
        let blob = extract_filesel_window(&rom).unwrap();
        let sprites_at = 120 + FILESEL_WINDOW_W * FILESEL_WINDOW_H / 2 + 3 * FILESEL_LABEL_W * FILESEL_LABEL_H / 2;
        // Each label has visible text.
        let labels = &blob[120 + FILESEL_WINDOW_W * FILESEL_WINDOW_H / 2..sprites_at];
        assert!(labels.chunks(FILESEL_LABEL_W * FILESEL_LABEL_H / 2).all(|l| l.iter().filter(|&&b| b != 0).count() > 50));
        // Nine OSPR sprites follow, each length-prefixed and 4-aligned, to the end of the blob.
        let mut p = sprites_at;
        for _ in 0..9 {
            let n = u32::from_le_bytes(blob[p..p + 4].try_into().unwrap()) as usize;
            assert_eq!(&blob[p + 4..p + 8], b"OSPR");
            p = (p + 4 + n + 3) & !3;
        }
        assert_eq!(p, blob.len());
        // Measured on the ROM: opaque at the left, clear from x 224 (the ramp's 15th sample).
        assert!(blob[8] >= 240 && blob[8 + 14] < 8 && blob[8 + 15] == 0);
        assert!(blob[8..24].windows(2).all(|p| p[0] >= p[1]));
    }
}


// ── File-select name entry and file confirmation (z_file_nameset.c, z_file_choose.c select mode) ──
//
// One chunk of VRAM uploads, records of (x, y, width in halfwords, height) followed by their bytes: "OFSN", the record count (u16),
// the English keyboard page (gCharPageEng, 65 filename codes, padded to 66 bytes), then the records. Everything lands in the 4-bit
// page at X 640 (the pause UI's band, free while the front end runs) and palettes on row 417 of the window's page; the guest
// (game/src/menu.rs) knows the same texel places.

/// gCharPageEng in ovl_file_choose (NTSC 1.2): 65 s16 filename codes, A..Z, a..z, 1..9 0 . - space.
const CHAR_PAGE_ENG_OFFSET: usize = 0xEED8;
pub const KEYBOARD_KEYS: usize = 65;
/// The Shift-JIS glyphs of the ordered font (Font_LoadOrderedFont: message 0xFFFC of jpn_message_data_static) the English page
/// uses, as `kanji` glyph indices (kanread.s sNonKanjiIndices): fullwidth digits 0x824F.. -> 0x92.., capitals 0x8260.. -> 0x9C..,
/// small letters 0x8281.. -> 0xB6.., the full stop 0x8144 -> 0x04, the minus 0x817C -> 0x3C, the space 0x8140 -> 0x00.
fn kanji_glyph(code: u8) -> Option<usize> {
    match code {
        0x00..=0x09 => Some(0x92 + usize::from(code)),
        0xAB..=0xC4 => Some(0x9C + usize::from(code - 0xAB)),
        0xC5..=0xDE => Some(0xB6 + usize::from(code - 0xC5)),
        0xDF => Some(0x00),
        0xE4 => Some(0x3C),
        0xEA => Some(0x04),
        _ => None,
    }
}

/// Texel places in the X 640 page (u, v, width, height) shared with game/src/menu.rs.
pub const NS_GLYPHS: (usize, usize) = (0, 0); // 16 per row, 16 x 16 each, 5 rows
pub const NS_INFO_BOX: (usize, usize, usize, usize) = (0, 80, 168, 56);
pub const NS_NAME_BOX: (usize, usize, usize, usize) = (0, 136, 108, 16);
pub const NS_OPEN_FILE: (usize, usize, usize, usize) = (112, 136, 128, 16);
pub const NS_YES: (usize, usize, usize, usize) = (0, 152, 64, 16);
pub const NS_QUIT: (usize, usize, usize, usize) = (64, 152, 64, 16);
pub const NS_END: (usize, usize, usize, usize) = (128, 152, 44, 16);
pub const NS_BACKSPACE: (usize, usize, usize, usize) = (176, 152, 28, 16);
pub const NS_NAME_LABEL: (usize, usize, usize, usize) = (0, 168, 56, 16);
pub const NS_CONNECTOR: (usize, usize, usize, usize) = (56, 168, 24, 16);
pub const NS_HEART: (usize, usize, usize, usize) = (80, 168, 16, 16);
pub const NS_EMERALD: (usize, usize, usize, usize) = (224, 168, 16, 16);
pub const NS_CHAR_HIGHLIGHT: (usize, usize, usize, usize) = (0, 184, 24, 24);
pub const NS_MEDIUM_HIGHLIGHT: (usize, usize, usize, usize) = (24, 184, 56, 24);
pub const NS_SMALL_HIGHLIGHT: (usize, usize, usize, usize) = (80, 184, 40, 24);
/// The copy and erase titles (`sTitleLabels`: gFileSelCopyWhichFileENGTex, CopyToWhichFile, AreYouSure, FileCopied, EraseWhichFile,
/// AreYouSure2), 128 x 16 each like `NS_OPEN_FILE`, in the page's free places: right of the heart, right of the small highlight, the rows below.
pub const NS_TITLES: [(usize, usize, usize, usize); 6] =
    [(96, 168, 128, 16), (120, 184, 128, 16), (0, 208, 128, 16), (128, 224, 128, 16), (128, 208, 128, 16), (0, 224, 128, 16)];
/// gFileSelFileEmptyENGTex, gFileSelFileInUseENGTex and gFileSelFileErasedENGTex, in the free places of the window's page (u 256 on): under
/// its three labels and right of them.
pub const NS_LABELS: [(usize, usize, usize, usize); 3] = [(256, 224, 128, 16), (384, 176, 128, 16), (384, 192, 128, 16)];
const NS_PAGE: (u16, u16) = (640, 256);
/// Palettes: window colour (opaque), heart (prim 255,70,50 over env 50,40,60), highlight (155,255,255, additive).
pub const NS_CLUT_BLUE: (u16, u16) = (704, 417);
pub const NS_CLUT_HEART: (u16, u16) = (720, 417);
pub const NS_CLUT_HIGHLIGHT: (u16, u16) = (736, 417);
pub const NS_CLUT_EMERALD: (u16, u16) = (752, 417);
/// The labels use the window chunk's white palette (`LABEL_CLUT` in menu.rs, 736,416).

/// A 4-bit image being assembled: `w` (a multiple of 4) x `h` indices.
struct Img {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Img {
    fn new(w: usize, h: usize) -> Self {
        Self { w, h, px: vec![0; w * h] }
    }
    fn packed(&self) -> Vec<u8> {
        self.px.chunks(2).map(|p| (p[0] & 0x0F) | (p[1] << 4)).collect()
    }
}

/// Indices of an IA16 block (intensity's top bits where alpha is set).
fn ia16_indices(data: &[u8], w: usize, h: usize) -> Vec<u8> {
    (0..w * h).map(|i| if data[2 * i + 1] >= 0x80 { (data[2 * i] >> 4).max(1) } else { 0 }).collect()
}
/// Indices of an IA8 block.
fn ia8_indices(data: &[u8], w: usize, h: usize) -> Vec<u8> {
    data[..w * h].iter().map(|&b| if b & 0x0F >= 8 { (b >> 4).max(1) } else { 0 }).collect()
}
/// Indices of an I8 block (0 where the intensity is 0).
fn i8_indices(data: &[u8], w: usize, h: usize) -> Vec<u8> {
    data[..w * h].iter().map(|&i| if i == 0 { 0 } else { (i >> 4).max(1) }).collect()
}

fn record(out: &mut Vec<u8>, x: u16, y: u16, w_texels: usize, h: usize, bytes: &[u8]) {
    out.extend_from_slice(&x.to_le_bytes());
    out.extend_from_slice(&y.to_le_bytes());
    out.extend_from_slice(&((w_texels / 4) as u16).to_le_bytes());
    out.extend_from_slice(&(h as u16).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn clut_record(out: &mut Vec<u8>, at: (u16, u16), clut: &[u16; 16]) {
    let bytes: Vec<u8> = clut.iter().flat_map(|c| c.to_le_bytes()).collect();
    out.extend_from_slice(&at.0.to_le_bytes());
    out.extend_from_slice(&at.1.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&bytes);
}

/// The name entry and file confirmation art, see the section comment.
pub fn extract_filesel_names(rom: &Rom) -> Option<Vec<u8>> {
    let title = rom.file_by_name("title_static").ok()?;
    let ovl = rom.file_by_name("ovl_file_choose").ok()?;
    let kanji = rom.file_by_name(crate::font::KANJI_DMA_FILE).ok()?;
    let param = rom.file_by_name("parameter_static").ok()?;
    let page: Vec<u8> = (0..KEYBOARD_KEYS)
        .map(|i| {
            let o = CHAR_PAGE_ENG_OFFSET + 2 * i;
            u16::from_be_bytes([ovl[o], ovl[o + 1]]) as u8
        })
        .collect();
    let at = |o: usize, n: usize| title.get(o..o + n);
    // (place, indices) for every image.
    let mut images: Vec<((usize, usize, usize, usize), Vec<u8>)> = Vec::new();
    let mut info = Img::new(168, 56);
    let mut x0 = 0;
    for (k, off) in [0x22D00usize, 0x23CC0, 0x24C80, 0x25C40, 0x26C00].iter().enumerate() {
        let w = if k == 4 { 24 } else { 36 };
        let part = ia16_indices(at(*off, w * 56 * 2)?, w, 56);
        for y in 0..56 {
            info.px[y * 168 + x0..y * 168 + x0 + w].copy_from_slice(&part[y * w..y * w + w]);
        }
        x0 += w;
    }
    images.push((NS_INFO_BOX, info.px));
    images.push((NS_NAME_BOX, ia16_indices(at(0x21F80, 108 * 16 * 2)?, 108, 16)));
    images.push((NS_OPEN_FILE, ia8_indices(at(0x2FF00, 128 * 16)?, 128, 16)));
    for (place, off) in NS_TITLES.into_iter().chain(NS_LABELS).zip([0x2D700usize, 0x2DF00, 0x2E700, 0x2EF00, 0x30700, 0x30F00, 0x2C700, 0x2CF00, 0x31700]) {
        images.push((place, ia8_indices(at(off, 128 * 16)?, 128, 16)));
    }
    images.push((NS_YES, ia16_indices(at(0x36F80, 64 * 16 * 2)?, 64, 16)));
    images.push((NS_QUIT, ia16_indices(at(0x38780, 64 * 16 * 2)?, 64, 16)));
    images.push((NS_END, ia16_indices(at(0x21680, 44 * 16 * 2)?, 44, 16)));
    images.push((NS_BACKSPACE, ia16_indices(at(0x21C00, 28 * 16 * 2)?, 28, 16)));
    images.push((NS_NAME_LABEL, ia8_indices(at(0x32700, 56 * 16)?, 56, 16)));
    images.push((NS_CONNECTOR, ia8_indices(at(0x2800, 24 * 16)?, 24, 16)));
    images.push((NS_HEART, ia8_indices(param.get(HEART_FULL_OFFSET..HEART_FULL_OFFSET + 256)?, 16, 16)));
    // gFileSelKokiriEmeraldTex.
    let (emerald, emerald_clut) = quantize_rgba32(at(0x2A300, 16 * 16 * 4)?);
    images.push((NS_EMERALD, emerald));
    images.push((NS_CHAR_HIGHLIGHT, i8_indices(at(0x297C0, 24 * 24)?, 24, 24)));
    images.push((NS_MEDIUM_HIGHLIGHT, i8_indices(at(0x29A00, 56 * 24)?, 56, 24)));
    images.push((NS_SMALL_HIGHLIGHT, i8_indices(at(0x29F40, 40 * 24)?, 40, 24)));

    let mut out = Vec::new();
    out.extend_from_slice(b"OFSN");
    let count_at = out.len();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&page);
    out.push(0);
    let mut records = 0u16;
    // The keyboard glyphs in page order, 16 to a row (index = intensity, the font's ramp), each cooked to the 12 x 12 image
    // the N64's bilinear 12-unit quad shows (`FileSelect_SetKeyboardVtx`), drawn texel for texel (`menu.rs`).
    let mut glyphs = Img::new(256, 80);
    for (k, &code) in page.iter().enumerate() {
        let g = kanji_glyph(code)?;
        let cell = &crate::font::n64_quad_cell(kanji.get(g * 128..g * 128 + 128)?, 1365, 12);
        let (gx, gy) = (16 * (k % 16), 16 * (k / 16));
        for y in 0..16 {
            for x in 0..16 {
                let b = cell[y * 8 + x / 2];
                glyphs.px[(gy + y) * 256 + gx + x] = if x % 2 == 0 { b >> 4 } else { b & 0x0F };
            }
        }
    }
    record(&mut out, NS_PAGE.0, NS_PAGE.1, glyphs.w, glyphs.h, &glyphs.packed());
    records += 1;
    for ((u, v, w, h), px) in images {
        let wp = (w + 3) & !3;
        let mut img = Img::new(wp, h);
        for y in 0..h {
            img.px[y * wp..y * wp + w].copy_from_slice(&px[y * w..y * w + w]);
        }
        debug_assert!(u % 4 == 0);
        record(&mut out, NS_PAGE.0 + (u / 4) as u16, NS_PAGE.1 + v as u16, wp, h, &img.packed());
        records += 1;
    }
    let mut blue = [0u16; 16];
    let mut heart = [0u16; 16];
    let mut cyan = [0u16; 16];
    for k in 1..16u16 {
        blue[k as usize] = pack_tint(k, FILESEL_BLUE);
        cyan[k as usize] = pack_tint(k, HIGHLIGHT_CYAN) | 0x8000;
        // PRIMITIVE, ENVIRONMENT, TEXEL0, ENVIRONMENT: env + (prim - env) * intensity.
        let lerp = |p: i32, e: i32| (e + (p - e) * i32::from(k) / 15) as u8;
        heart[k as usize] = pack_tint(15, (lerp(255, 50), lerp(70, 40), lerp(50, 60)));
    }
    for (at, clut) in [(NS_CLUT_BLUE, &blue), (NS_CLUT_HEART, &heart), (NS_CLUT_HIGHLIGHT, &cyan), (NS_CLUT_EMERALD, &emerald_clut)] {
        clut_record(&mut out, at, clut);
        records += 1;
    }
    out[count_at..count_at + 2].copy_from_slice(&records.to_le_bytes());
    Some(out)
}

#[cfg(test)]
mod filesel_names_tests {
    use super::*;

    #[test]
    fn the_name_entry_art_cooks_when_the_rom_is_present() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (rom, csv) = (root.join("rom/baserom.z64"), root.join("third_party/oot/baseroms/ntsc-1.2/segments.csv"));
        let Ok(rom) = Rom::load(&rom, &csv) else { return };
        let blob = extract_filesel_names(&rom).unwrap();
        assert_eq!(&blob[0..4], b"OFSN");
        // The English page: A..Z, a..z, 1..9, 0, '.', '-', space.
        let page = &blob[6..6 + KEYBOARD_KEYS];
        assert_eq!(page[0], 0xAB);
        assert_eq!(page[26], 0xC5);
        assert_eq!(&page[52..65], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 0, 0xEA, 0xE4, 0xDF]);
        // Walk the records: each fits the page and the pause UI's band.
        let count = usize::from(u16::from_le_bytes([blob[4], blob[5]]));
        let mut p = 6 + 66;
        for _ in 0..count {
            let r = |o: usize| usize::from(u16::from_le_bytes([blob[p + o], blob[p + o + 1]]));
            let (x, y, w, h) = (r(0), r(2), r(4), r(6));
            assert!((640..768).contains(&x) && x + w <= 768 && (256..496).contains(&y) && y + h <= 496, "{x},{y} {w}x{h}");
            p += 8 + 2 * w * h;
        }
        assert_eq!(p, blob.len());
        // Glyph 'A' has ink.
        assert!(blob[6 + 66 + 8..6 + 66 + 8 + 128 * 8].iter().any(|&b| b != 0));
    }
}

#[cfg(test)]
mod pad_icon_tests {
    use super::*;
    use crate::pad_icons::{self, buttons::Style};

    fn texel(pixels: &[u8], width: usize, x: usize, y: usize) -> u8 {
        pixels[(y * width + x) / 2] >> ((y * width + x) % 2 * 4) & 15
    }

    /// The strip's two prompts are the module's 12 px ink tiles of the bound buttons, the words and the dot are the cooked texels
    /// moved whole, nothing overlaps and the rest is clear.
    #[test]
    fn the_controls_strip_holds_the_modules_tiles() {
        let before: Vec<u8> = (0..128 * 16 / 2).map(|i| (i % 251) as u8 | 0x11).collect();
        let mut after = before.clone();
        controls_prompts(&mut after);
        let mut owner = [0u8; 128];
        for (columns, to) in CONTROLS_MOVES {
            for x in to..to + columns.len() {
                owner[x] += 1;
            }
        }
        for (x0, _) in CONTROLS_PROMPTS {
            for x in x0..x0 + 12 {
                owner[x] += 1;
            }
        }
        assert!(owner.iter().all(|&n| n <= 1));
        for y in 0..16 {
            for x in 0..128 {
                let want = if let Some((columns, to)) = CONTROLS_MOVES.iter().find(|(c, to)| (*to..*to + c.len()).contains(&x)) {
                    texel(&before, 128, columns.start + x - to, y)
                } else if let Some((x0, mask)) = CONTROLS_PROMPTS.iter().find(|(x0, _)| (*x0..*x0 + 12).contains(&x)) {
                    if (2..14).contains(&y) { pad_icons::tile(*mask, 12, Style::Ink)[(y - 2) * 12 + x - x0] } else { 0 }
                } else {
                    0
                };
                assert_eq!(texel(&after, 128, x, y), want, "texel {x},{y}");
            }
        }
    }

    /// With the ROM: the atlas' eight cells are the module's 16 px colour tiles in `HUD_TILES` order, the blob ends with the module's
    /// palette, and the cooked strip's prompts are in place.
    #[test]
    fn the_cooked_hud_atlas_holds_the_modules_tiles_when_the_rom_is_present() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let or = |var: &str, rel: &str| std::env::var_os(var).map(std::path::PathBuf::from).unwrap_or_else(|| root.join(rel));
        let (rom, csv) = (or("OOT_ROM", "rom/baserom.z64"), or("OOT_SEGMENTS", "third_party/oot/baseroms/ntsc-1.2/segments.csv"));
        let Ok(rom) = Rom::load(&rom, &csv) else {
            eprintln!("atlas test skipped: no ROM");
            return;
        };
        let blob = extract_hud_buttons(&rom).unwrap();
        assert_eq!(blob.len(), 16 + 128 * 96 / 2 + 32 + 56 * 26 + 32);
        for (k, mask) in pad_icons::HUD_TILES.into_iter().enumerate() {
            let tile = pad_icons::tile(mask, 16, Style::Colour);
            for i in 0..256 {
                assert_eq!(texel(&blob[16..], 128, k % 4 * 16 + i % 16, k / 4 * 16 + i / 16), tile[i], "tile {k} texel {i}");
            }
        }
        let down = pad_icons::tile(pad_icons::HUD_DIRECT_TILES[1], 16, Style::Colour);
        for i in 0..256 {
            assert_eq!(texel(&blob[16..], 128, pad_icons::HUD_DOWN_CELL.0 + i % 16, pad_icons::HUD_DOWN_CELL.1 + i / 16), down[i], "Down texel {i}");
        }
        let clut: Vec<u8> = pad_icons::hud_clut().into_iter().flat_map(u16::to_le_bytes).collect();
        assert_eq!(blob[blob.len() - 32..], clut[..]);
        let strip = extract_filesel_controls(&rom).unwrap();
        for (x, mask) in CONTROLS_PROMPTS {
            let tile = pad_icons::tile(mask, 12, Style::Ink);
            for i in 0..144 {
                assert_eq!(texel(&strip[16..], 128, x + i % 12, 2 + i / 12), tile[i]);
            }
        }
        // The cooked strip's texels end at column 115 (the last move's end): nothing of it is left out.
        let raw = extract_ia8_scaled(&rom, "title_static", 0x34080, 144, 16, 128, 16, FILESEL_CYAN).unwrap();
        for y in 0..16 {
            for x in (0..14).chain(116..128) {
                assert_eq!(texel(&raw[16..], 128, x, y), 0);
            }
        }
    }
}
