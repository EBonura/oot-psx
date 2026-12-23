//! Title screen (TTL v1) runtime.
//!
//! Parses the title texture pack emitted by the `--ttl` extractor
//! (`tools/oot-extract/src/title.rs`; format in `docs/formats.md` and
//! `reference/psn00b-src/ttl.h`), uploads each tile to VRAM, and draws the
//! composed title image (shield logo + three text strips) as textured quads.
//!
//! `no_std`, no heap, no float: the blob is borrowed zero-copy via the same
//! `include_bytes_aligned!` pattern as `prm.rs`, the per-tile placement table
//! lives in `.bss`, and drawing is immediate-mode `psx_gpu` GP0 packets (no
//! ordering table -- the title is a flat 2D overlay shown *before* the room
//! loop starts, so there is nothing to depth-sort against).
//!
//! ## Usage (see the integration recipe for the full wiring)
//!
//! ```ignore
//! title::init(TITLE_BLOB);          // parse + upload once, after gpu::init
//! loop {
//!     let st = read_pad();
//!     fb.clear(0, 0, 0);
//!     title::draw(frame);           // logo, text, blinking "press start"
//!     gpu::draw_sync();
//!     gpu::vsync();
//!     fb.swap();
//!     if st.buttons.is_held(button::START) || st.buttons.is_held(button::CROSS) {
//!         break;                    // fall through to the room loop
//!     }
//!     frame = frame.wrapping_add(1);
//! }
//! ```
//!
//! ## VRAM layout (title-only; valid because the title is shown before any room
//! or actor texture is uploaded, so the whole texture region X 320..1023 is
//! free)
//!
//! ```text
//!   Framebuffers   X 0..319    Y 0..479   (untouched)
//!   Shield tpage   X 320..383  Y 0        (4-bit page, 128x128 tile at U0,V0)
//!   Text tpage     X 384..447  Y 0        (4-bit page; the three <=128x16
//!                                          strips stack vertically at V 0/16/32)
//!   CLUTs          X 0..       Y 496      (one 16-entry row slot per tile)
//! ```
//!
//! When the room loop takes over it calls `vram::upload`, which re-allocates
//! the texture region from X=320 -- overwriting the title tiles, which are no
//! longer needed. Nothing here persists into gameplay.

#![allow(dead_code)]

use psx_gpu::material::{BlendMode, TextureMaterial, TextureWindow};
use psx_gpu::{self as gpu};
use psx_vram::{Clut, TextureDepth, TexturePage, VramRect};

use crate::vram_map;

/// Display resolution the title is composed for (matches `main.rs`).
const SCREEN_W: i16 = 320;

/// Max tiles the runtime will place (the extractor emits 5).
const MAX_TILES: usize = 8;

/// Texture index order, matching the extractor / `ttl.h`.
const TEX_SHIELD_LOGO: usize = 0;
const TEX_THE_LEGEND_OF: usize = 1;
const TEX_OCARINA_OF_TIME: usize = 2;
const TEX_COPYRIGHT: usize = 3;
const TEX_TITLE_FLAME: usize = 4;
/// The bare mask field (64x64) for the fade-in bloom (see the extractor).
const TEX_TITLE_BLOOM: usize = 5;

// ── VRAM placement constants ────────────────────────────────────────────────

/// Shield logo gets its own 8-bit tpage on a free page PAST the field + actors
/// (field tiles end at X639, actors X448..639). At 8-bit the 160-texel logo is
/// 80 VRAM px wide (X640..719), clear of everything; a 256-entry CLUT goes to a
/// separate corner (see `init_at`). X320 would collide with the X384 text page.
const SHIELD_TPAGE_X: u16 = 640;
/// The bloom sits beside the flame field in the text page (u 192..255).
const BLOOM_U_OFF: u8 = 192;
/// The three text strips share a second 4-bit tpage, stacked vertically.
const TEXT_TPAGE_X: u16 = 384;
/// Both title tpages sit in the top page row.
const TPAGE_Y: u16 = 0;
/// CLUT band row (free while the title is up; room CLUTs also live at 496 but
/// are not uploaded until the room loads).
const CLUT_BASE_Y: u16 = 496;

// ── Resolved placement table (in .bss, no heap) ────────────────────────────

/// Resolved per-tile draw state, without retaining the upload source.
struct TitleState {
    num_tiles: usize,
    tiles: [Tile; MAX_TILES],
    ready: bool,
}

/// Resolved placement for one uploaded title tile.
#[derive(Clone, Copy)]
struct Tile {
    width: u16,
    height: u16,
    /// Opaque material with the CLUT + tpage + texture window baked in.
    material: TextureMaterial,
    /// Texel origin within the tpage (added to UVs; the window wraps here).
    u_off: u8,
    v_off: u8,
    valid: bool,
}

const EMPTY_TILE: Tile = Tile {
    width: 0,
    height: 0,
    material: TextureMaterial::new(0, 0),
    u_off: 0,
    v_off: 0,
    valid: false,
};

#[cfg_attr(target_arch = "mips", link_section = ".data.oot_boot_scratch")]
static mut STATE: TitleState = TitleState {
    num_tiles: 0,
    tiles: [EMPTY_TILE; MAX_TILES],
    ready: false,
};

// ── TTL v1 field readers (little-endian, see the module doc) ────────────────

const HEADER_SIZE: usize = 8;
const TEXDESC_SIZE: usize = 12;

use psx_asset::le::{read_u16 as u16_at, read_u32 as u32_at};

/// A borrowed TTL TexDesc.
struct TexDesc {
    width: u16,
    height: u16,
    format: u8,
    num_clut: u16, // 0 in the blob means 256; normalised here
    data_offset: usize,
}

/// Number of textures in the blob (0 if the magic/length is wrong).
fn num_textures(blob: &[u8]) -> usize {
    if blob.len() < HEADER_SIZE || &blob[0..4] != b"TTL\x01" {
        return 0;
    }
    u16_at(blob, 4) as usize
}

/// Read TexDesc `i`.
fn tex_desc(blob: &[u8], i: usize) -> Option<TexDesc> {
    let off = HEADER_SIZE + i * TEXDESC_SIZE;
    if off + TEXDESC_SIZE > blob.len() {
        return None;
    }
    let nc = blob[off + 5] as u16;
    Some(TexDesc {
        width: u16_at(blob, off),
        height: u16_at(blob, off + 2),
        format: blob[off + 4],
        num_clut: if nc == 0 { 256 } else { nc },
        data_offset: u32_at(blob, off + 8) as usize,
    })
}

/// Start of the contiguous pixel section (just past the TexDesc array).
fn pixel_section(blob: &[u8]) -> usize {
    HEADER_SIZE + num_textures(blob) * TEXDESC_SIZE
}

/// Packed-pixel byte length for a descriptor (4-bit: ceil(w*h/2); 8-bit: w*h).
fn pixel_len(td: &TexDesc) -> usize {
    let n = td.width as usize * td.height as usize;
    if td.format == 0 {
        (n + 1) / 2
    } else {
        n
    }
}

// ── Public API ──────────────────────────────────────────────────────────────

/// Parse the TTL blob and upload every tile to VRAM. Call once after
/// `gpu::init`, before the title `draw` loop. Safe to call with a bad/empty
/// blob -- `draw` then simply renders nothing.
pub fn init(blob: &'static [u8]) {
    init_at(blob, TPAGE_Y, CLUT_BASE_Y);
}

/// Like [`init`] but places the title tiles at a relocated VRAM base, so the
/// overlay can coexist with an already-uploaded room (the intro draws the logo
/// over Hyrule Field). `base_y` is the tpage row the tiles upload to;
/// `clut_base_y` the first CLUT row. Both must be picked clear of the room's
/// texture pages (Y 0..255) and CLUT band (Y 496..) -- e.g. `(256, 480)`, the
/// otherwise actor-only region, free while the title is up.
pub fn init_at(blob: &'static [u8], base_y: u16, clut_base_y: u16) {
    vram_map::title_begin(base_y);
    let n = num_textures(blob).min(MAX_TILES);
    unsafe {
        STATE.num_tiles = n;
        STATE.ready = n > 0;
        for t in &mut STATE.tiles {
            *t = EMPTY_TILE;
        }
    }
    if n == 0 {
        return;
    }

    // The shield owns an 8-bit page; the 4-bit text strips stack on a shared
    // page. Text-tile CLUTs (16 entries) step down one VRAM row each from
    // clut_base_y at X0; the shield's wide 256-entry CLUT parks at X256 on its
    // own row so it clears the text + actor/rider CLUTs (which start at X0).
    let mut text_clut_y = clut_base_y;
    for i in 0..n {
        let Some(td) = tex_desc(blob, i) else {
            continue;
        };
        // Text strips need a power-of-two texture window; the native shield and
        // baked 192x192 flame field draw window-less, so skip the gate for them.
        if i != TEX_SHIELD_LOGO
            && i != TEX_TITLE_FLAME
            && i != TEX_TITLE_BLOOM
            && (!window_ok(td.width) || !window_ok(td.height))
        {
            continue;
        }

        // Placement: shield -> its own page at V0; text strips -> shared page,
        // stacked by the running V cursor (kept across the text tiles).
        let (tpage_x, v_off) = placement(i);
        let u_off: u8 = if i == TEX_TITLE_BLOOM { BLOOM_U_OFF } else { 0 };
        let (clut_x, clut_y) = if i == TEX_SHIELD_LOGO {
            (256u16, clut_base_y + 4) // 256-wide CLUT, off in its own corner
        } else {
            let y = text_clut_y;
            text_clut_y += 1;
            (0u16, y)
        };

        let blend = if i == TEX_TITLE_FLAME || i == TEX_TITLE_BLOOM {
            BlendMode::Add
        } else {
            BlendMode::Opaque
        };
        if let Some(tile) = upload_tile(
            blob, &td, tpage_x, base_y, u_off, v_off, clut_x, clut_y, blend,
        ) {
            unsafe {
                STATE.tiles[i] = tile;
            }
        }
    }
}

/// Draw the composed title image for this `frame`. Call every frame inside the
/// title loop (after clearing the framebuffer). Centres the shield near the top,
/// the two text strips below it, the copyright line near the bottom, and blinks
/// a "press start" prompt via tile visibility (the prompt reuses the copyright
/// strip's blink cadence -- a real font print is the room renderer's job).
// ── Logo composition (exact values from the decomp: ovl_En_Mag/z_en_mag.c) ───
// EnMag_DrawInner draws (NTSC, LOGO_X_SHIFT 0): the shield RGBA32 centred at
// (160,100) at 160x160; "THE LEGEND OF" (72x8) at (153,72); "OCARINA OF TIME"
// (96x8) at (151,126); the flame flare over the 3x3 grid (64,0)..(256,192),
// env settling to golden (255,255,0). We match those placements.
const SHIELD_W: i16 = 160;
const SHIELD_CX: i16 = 160;
const SHIELD_CY: i16 = 100;

/// `ACTOR_EN_MAG` (z_en_mag.c, `ACTORCAT_PROP`): the title logo, `EnMag_Update` fades and `EnMag_Draw` paints it on the screen
/// (its params and position are unused).
pub(crate) const EN_MAG: u16 = 0x0171;

/// The actors of the title that this module or `intro` draw, `(id, position, params)`: scene layer 7 of Hyrule Field's room 0 (the
/// title's `gHyruleFieldTitleScreenCs` layer) places `En_Mag` once. It also lists `Bg_Spot00_Hanebasi` (0x004A, params -1 at
/// (0, -10, 670)), which `BgSpot00Hanebasi_Init` leaves lowered here (an adult, EVENTCHKINF_80 set); the title's camera never sees
/// it: from the only shot that faces it (frames 620 to 919) a hill of about 250 units at z 5400 stands in the line to the gate
/// (the field's scene collision), and every other shot looks away or past its frustum. So the title does not draw it. The cook's
/// `the_field_nightmare_and_title_cast_match_the_game_tables_when_the_rom_is_present` test pins this to the ROM.
const TITLE_SCREEN_ACTORS: [(u16, [i16; 3], u16); 1] = [(EN_MAG, [-48, 1, 2317], 0x0000)];

/// Whether the title's layer places the logo actor (`EnMag_Init` runs only if the list spawns it).
#[inline(always)]
pub fn logo_placed() -> bool {
    TITLE_SCREEN_ACTORS.iter().any(|a| a.0 == EN_MAG)
}

/// The title manager actor's fade state, reduced to the fields this PSX overlay
/// can use. Values are N64 alpha units (0..255) except `effect_q8`, which is the
/// baked flame strength.
#[derive(Clone, Copy)]
pub struct IntroLogoAlphas {
    pub effect_alpha: i32,
    pub effect_lod: i32,
    pub effect_color: (u8, u8, u8),
    pub halo_color: (u8, u8, u8),
    pub main: u8,
    pub copyright: u8,
    pub prompt: u8,
}

/// Port of `ovl_En_Mag` fade timing. The title cutscene sets
/// `CS_MISC_SET_CSFLAG_3` at `flag3_frame` (230 in `gHyruleFieldTitleScreenCs`);
/// the actor flips to FADE_IN on that frame, but its first alpha tick happens on
/// the following update. Integer math mirrors the relevant decomp constants:
/// effectAlpha += 6.375, mainAlpha += 6, subAlpha += 2, copyrightAlpha += 6.
/// `CS_MISC_SET_CSFLAG_4` at `flag4_frame` (1270; 0 = never) flips DISPLAY ->
/// FADE_OUT the same way: effect/main/sub -= `fadeOutAlphaStep` (10) and
/// copyright -= `copyrightAlphaStep` (6) per update, clamped at 0.
#[inline(never)]
#[link_section = ".text.oot_boot"]
pub fn intro_logo_alphas(frame: u32, flag3_frame: u32, flag4_frame: u32) -> IntroLogoAlphas {
    let ticks = frame.saturating_sub(flag3_frame);

    let effect_alpha = if ticks == 0 {
        0
    } else if ticks <= 40 {
        ((ticks as i32 * 51) / 8).clamp(0, 255)
    } else {
        255
    };
    let prim = if ticks <= 40 {
        (
            ((ticks as i32 * 51) / 8).clamp(0, 255) as u8,
            (100 + (ticks as i32 * 31) / 8).clamp(0, 255) as u8,
            (170 + (ticks as i32 * 17) / 8).clamp(0, 255) as u8,
        )
    } else if ticks <= 80 {
        (
            255,
            255,
            (255 - ((ticks - 40) as i32 * 17) / 8).clamp(170, 255) as u8,
        )
    } else {
        (255, 255, 170)
    };
    // effectEnvColor: (0,100,0) += (6.375, 3.875, 0) for 40 ticks -> (255,255,0),
    // then green -= 3.875 for 40 ticks -> (255,100,0). The combiner lerps
    // env -> prim by the mask, so the glow's mean colour is their average.
    let env = if ticks <= 40 {
        (
            ((ticks as i32 * 51) / 8).clamp(0, 255) as u8,
            (100 + (ticks as i32 * 31) / 8).clamp(0, 255) as u8,
            0,
        )
    } else if ticks <= 80 {
        (255, (255 - ((ticks - 40) as i32 * 31) / 8).clamp(100, 255) as u8, 0)
    } else {
        (255, 100, 0)
    };
    // EnMag_DrawEffectTextures lerps `env + (prim - env) * mask`, so where the
    // mask is strong (the visible bloom / halo body) the colour is the PRIM
    // (cs240 golden: a blue-cyan blob, prim (0,100,170)); env only shows on the
    // faint rim. One PS1 tint per pass: use the prim (the (prim+env)/2 average
    // turned the whole fade-in bloom green).
    // The carved halo (mask weak, `that` small) sits near the env: the yellow
    // rim of the settled logo is env (255,255,0) under a white prim.
    let effect_color = prim;
    let halo_color = (
        ((3 * env.0 as u16 + prim.0 as u16) / 4) as u8,
        ((3 * env.1 as u16 + prim.1 as u16) / 4) as u8,
        ((3 * env.2 as u16 + prim.2 as u16) / 4) as u8,
    );
    let effect_lod = if ticks == 0 {
        0
    } else if ticks <= 40 {
        ((ticks as i32 * 8) / 10).clamp(0, 32)
    } else if ticks <= 80 {
        (32 + ((ticks - 40) as i32 * 24) / 10).clamp(32, 128)
    } else {
        128
    };
    let main = if ticks >= 26 {
        (((ticks - 25) as i32) * 6).clamp(0, 210)
    } else {
        0
    } as u8;
    let sub = if ticks >= 60 {
        (((ticks - 59) as i32) * 2).clamp(0, 255)
    } else {
        0
    };
    let copyright = if sub >= 200 && ticks >= 159 {
        (((ticks - 158) as i32) * 6).clamp(0, 255)
    } else {
        0
    } as u8;

    // MAG_STATE_FADE_OUT. Only the DISPLAY state polls flag 4 (`EnMag_Update`),
    // so the fade-out cannot start before the fade-in has settled (copyright at
    // 255, ~201 ticks after flag 3); the flag is sticky, so a cue that fired
    // earlier would take effect on that frame instead. The title script's cue
    // (1270) is long past it, so keying off the cue frame is exact there.
    let fading_out = flag4_frame != 0 && frame > flag4_frame && copyright == 255;
    let (effect_alpha, main, copyright) = if fading_out {
        let t = (frame - flag4_frame) as i32;
        (
            (effect_alpha - 10 * t).max(0),
            (main as i32 - 10 * t).max(0) as u8,
            (copyright as i32 - 6 * t).max(0) as u8,
        )
    } else {
        (effect_alpha, main, copyright)
    };

    IntroLogoAlphas {
        effect_alpha,
        effect_lod,
        effect_color,
        halo_color,
        main,
        copyright,
        prompt: if copyright >= 200 {
            title_text_alpha(frame)
        } else {
            0
        },
    }
}


fn title_text_alpha(frame: u32) -> u8 {
    let phase = frame % 52;
    let timer = if phase <= 26 { phase } else { 52 - phase };
    (timer * 10).min(255) as u8
}

/// The shield is `EnMag_DrawImageRGBA32` with prim (255,255,255,mainAlpha):
/// the texture carries its colour, so this is a plain alpha scale (128 = 1.0).
fn main_alpha_tint(alpha: u8) -> (u8, u8, u8) {
    let v = ((alpha as i32 * 128) / 255).clamp(0, 128) as u8;
    (v, v, v)
}

/// `gTitleCopyright1998Tex` is drawn `G_CC_MODULATEIA_PRIM` with prim =
/// (a, a, a, a): white at full alpha.
fn copyright_tint(alpha: u8) -> (u8, u8, u8) {
    let v = ((alpha as i32 * 128) / 255).clamp(0, 128) as u8;
    (v, v, v)
}

/// The title-text strips (I8) use `(PRIM - ENV) * TEXEL + ENV` with prim
/// (200,200,150) / env (100,100,50), after a shadow pass at (+1,+1) with prim 0
/// / env (100,0,100) -- i.e. cream lettering over a dark purple offset copy.
const TEXT_PRIM: (u8, u8, u8) = (200, 200, 150);
const TEXT_SHADOW: (u8, u8, u8) = (100, 0, 100);

fn text_tint(alpha: u8, rgb: (u8, u8, u8)) -> (u8, u8, u8) {
    let s = |v: u8| ((v as i32 * alpha as i32 * 128) / (255 * 255)).clamp(0, 128) as u8;
    (s(rgb.0), s(rgb.1), s(rgb.2))
}

/// The flame field. `EnMag_DrawEffectTextures` combines the 3x3 I4 MASKS with
/// the scrolling I8 flame as `mask + (flame - prim) * primLodFrac` and blends
/// `env + (prim - env) * that` at alpha `that * effectAlpha` (CLD_SURF, so it is
/// an alpha blend of a near-white prim over the field). The mask alone drives
/// the fade-in bloom (lodFrac 0..32 over the first 40 ticks); once lodFrac
/// reaches 128 the flame texture carves the halo. Our single baked texture is
/// `mask * flame` (the carved look), drawn additively: prim * effectAlpha
/// modulation, doubled while lodFrac is low to stand in for the un-carved
/// bloom (the flame's mean intensity is ~1/2).
// Boot code: the title's draws run inside `intro::render_scene`, in the boot text.
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
fn effect_tint(alpha: i32, weight_q7: i32, color: (u8, u8, u8)) -> (u8, u8, u8) {
    let alpha = alpha.clamp(0, 255);
    let s = |v: u8| ((v as i32 * alpha * weight_q7) / (255 * 255)).clamp(0, 255) as u8;
    (s(color.0), s(color.1), s(color.2))
}

fn draw_title_flame(
    main_alpha: u8,
    effect_alpha: i32,
    effect_lod: i32,
    effect_color: (u8, u8, u8),
    halo_color: (u8, u8, u8),
) {
    if effect_alpha <= 0 || effect_lod <= 0 {
        return;
    }
    // Bloom (bare mask) fades out as primLodFrac climbs 0 -> 128 while the
    // flame-carved field fades in: `mask + (flame - prim) * lodFrac`.
    let lod = effect_lod.clamp(0, 128);
    if lod < 128 {
        if let Some(t) = tile(TEX_TITLE_BLOOM) {
            // The N64 alpha-blends the bloom UNDER the shield, so once the shield
            // is up only its rim (the env-coloured carved halo below) shows; our
            // additive bloom would shine through the shield, so fade it with the
            // shield's alpha.
            let w = (128 - lod) * 3 / 2 * (255 - main_alpha as i32) / 255;
            let tint = effect_tint(effect_alpha, w, effect_color);
            draw_tile_sub_tinted(t, 64, 0, 192, 192, 0, 0, 64, 64, tint);
        }
    }
    if let Some(t) = tile(TEX_TITLE_FLAME) {
        draw_tile_sub_tinted(
            t,
            64,
            0,
            192,
            192,
            0,
            0,
            192,
            192,
            effect_tint(effect_alpha, lod.max(16), halo_color),
        );
    }
}

/// The flare + shield + the two title-text strips, composed at the decomp's
/// exact screen coordinates (En_Mag).
fn draw_composition_tinted(
    main_alpha: u8,
    effect_alpha: i32,
    effect_lod: i32,
    effect_color: (u8, u8, u8),
    halo_color: (u8, u8, u8),
) {
    let tint = main_alpha_tint(main_alpha);
    draw_title_flame(main_alpha, effect_alpha, effect_lod, effect_color, halo_color);
    if main_alpha == 0 {
        return;
    }
    // Shield: 160x160 centred at (160,100) -> top-left (80,20).
    // The shield is alpha-blended over the flame bloom (`mainAlpha` 6..210, so
    // even the settled logo lets 18% of the glow through). Below half alpha use
    // the GPU's 50/50 blend with the texture scaled by 2*alpha (bg/2 + shield *
    // alpha), above it draw opaque: the N64's centre at cs265 is the bloom seen
    // through a 24%-alpha shield, not a dark shield.
    if let Some(t) = tile(TEX_SHIELD_LOGO) {
        let (x, y) = (SHIELD_CX - SHIELD_W / 2, SHIELD_CY - SHIELD_W / 2);
        if main_alpha < 128 {
            let v = (main_alpha as i32 * 2 * 128 / 255).clamp(0, 128) as u8;
            let mut half = *t;
            half.material = t.material.with_blend_mode(BlendMode::Average);
            draw_tile_tinted(&half, x, y, SHIELD_W, SHIELD_W, (v, v, v));
        } else {
            draw_tile_tinted(t, x, y, SHIELD_W, SHIELD_W, tint);
        }
    }
    // "The Legend of" (72x8) at (153,72) and "Ocarina of Time" (96x8) at
    // (151,126): the purple shadow copy at (+1,+1) first, then the cream text.
    // The N64 alpha-blends them at mainAlpha (XLU_SURF); like the shield, below
    // half alpha use the 50/50 blend with the tint doubled (bg/2 + text*alpha)
    // instead of an opaque tile, which drew the fading strips as black letters.
    let (shadow, cream, half) = if main_alpha < 128 {
        let a2 = (main_alpha as u16 * 2).min(255) as u8;
        (text_tint(a2, TEXT_SHADOW), text_tint(a2, TEXT_PRIM), true)
    } else {
        (text_tint(main_alpha, TEXT_SHADOW), text_tint(main_alpha, TEXT_PRIM), false)
    };
    let faded = |t: &Tile| {
        let mut f = *t;
        if half {
            f.material = t.material.with_blend_mode(BlendMode::Average);
        }
        f
    };
    if let Some(t) = tile(TEX_THE_LEGEND_OF) {
        let t = faded(t);
        draw_tile_sub_tinted(&t, 154, 73, 72, 8, 0, 0, 72, 8, shadow);
        draw_tile_sub_tinted(&t, 153, 72, 72, 8, 0, 0, 72, 8, cream);
    }
    if let Some(t) = tile(TEX_OCARINA_OF_TIME) {
        let t = faded(t);
        draw_tile_sub_tinted(&t, 152, 127, 96, 8, 0, 0, 96, 8, shadow);
        draw_tile_sub_tinted(&t, 151, 126, 96, 8, 0, 0, 96, 8, cream);
    }
}

fn draw_composition() {
    draw_composition_tinted(210, 255, 128, (255, 255, 170), (255, 139, 42));
}

/// Full title screen: the logo composition plus a blinking copyright line.
pub fn draw(frame: u32) {
    if unsafe { !STATE.ready } {
        return;
    }
    draw_composition();
    // Copyright line: 128x16 at (94,198) -- the decomp's gTitleCopyright1998Tex
    // rect. Blink on a ~1s cadence for motion (the real one fades with alpha).
    if (frame / 30) % 2 == 0 {
        if let Some(t) = tile(TEX_COPYRIGHT) {
            draw_tile(t, 94, 198, 128, 16);
        }
    }
}

/// Intro overlay variant driven by OoT's `En_Mag` title actor fade-in/out. The
/// caller passes the cutscene frames where `CS_MISC_SET_CSFLAG_3` / `_4` fire.
pub fn draw_intro_logo(frame: u32, flag3_frame: u32, flag4_frame: u32) -> IntroLogoAlphas {
    let alphas = intro_logo_alphas(frame, flag3_frame, flag4_frame);
    if unsafe { !STATE.ready } {
        return alphas;
    }
    draw_composition_tinted(
        alphas.main,
        alphas.effect_alpha,
        alphas.effect_lod,
        alphas.effect_color,
        alphas.halo_color,
    );
    if alphas.copyright != 0 {
        if let Some(t) = tile(TEX_COPYRIGHT) {
            // MODULATEIA_PRIM at copyrightAlpha: below half alpha use the 50/50
            // blend with the tint doubled rather than an opaque, darkened tile.
            let a = alphas.copyright;
            if a < 128 {
                let mut half = *t;
                half.material = t.material.with_blend_mode(BlendMode::Average);
                let a2 = (a as u16 * 2).min(255) as u8;
                draw_tile_tinted(&half, 94, 198, 128, 16, copyright_tint(a2));
            } else {
                draw_tile_tinted(t, 94, 198, 128, 16, copyright_tint(a));
            }
        }
    }
    alphas
}

/// True once `init` parsed a non-empty blob and uploaded at least the header.
pub fn ready() -> bool {
    unsafe { STATE.ready }
}

// ── Placement / upload ──────────────────────────────────────────────────────

/// VRAM tpage X and V-origin for tile `i`. The shield (8-bit, 160 rows) owns
/// its page at V0; the 192-row flame field owns the text page from V0 (it used
/// to sit at V48 and its last 8 rows landed on the actor CLUT rows 488..495,
/// which drew as a dashed line under "PRESS START"); the three <=16-row text
/// strips go below the shield in that page's 4-bit view (V 160/176/192, X
/// 640..671), clear of everything.
fn placement(i: usize) -> (u16, u8) {
    if i == TEX_SHIELD_LOGO {
        (SHIELD_TPAGE_X, 0)
    } else if i == TEX_TITLE_FLAME {
        (TEXT_TPAGE_X, 0)
    } else if i == TEX_TITLE_BLOOM {
        (TEXT_TPAGE_X, 0)
    } else {
        let slot = (i - TEX_THE_LEGEND_OF) as u8;
        (SHIELD_TPAGE_X, 160 + slot * 16)
    }
}

/// Upload one tile's pixels + CLUT and resolve its material/placement.
fn upload_tile(
    blob: &[u8],
    td: &TexDesc,
    tpage_x: u16,
    base_y: u16,
    u_off: u8,
    v_off: u8,
    clut_x: u16,
    clut_y: u16,
    blend: BlendMode,
) -> Option<Tile> {
    let depth = if td.format == 0 {
        TextureDepth::Bit4
    } else {
        TextureDepth::Bit8
    };
    let tpage = TexturePage::new(tpage_x, base_y, depth);

    let data_base = pixel_section(blob);
    let pix_off = data_base + td.data_offset;
    let plen = pixel_len(td);
    let pixels = blob.get(pix_off..pix_off + plen)?;

    // --- pixels -> VRAM ---
    // VRAM rect width is in HALFWORDS. 4-bit packs 4 texels/halfword, 8-bit 2.
    let texels_per_hw = depth.texels_per_halfword();
    let hw_per_row = td.width / texels_per_hw;
    let vram_x = tpage_x + (u_off as u16) / texels_per_hw;
    let rect = VramRect::new(vram_x, base_y + v_off as u16, hw_per_row, td.height);
    // `upload_bytes` needs an exact 2*w*h byte count and a multiple of 4. The
    // extractor 4-pads each entry, so `plen` already satisfies that for the
    // tiles it emits; guard anyway so a malformed blob is skipped, not UB.
    if pixels.len() != (rect.pixel_count() as usize) * 2 || pixels.len() % 4 != 0 {
        return None;
    }
    vram_map::put(vram_map::title_tile(base_y, rect.x >= 640), rect, pixels);

    // --- CLUT (immediately after the pixel bytes, 2-byte aligned) ---
    let clut_off = pix_off + ((plen + 1) & !1);
    let entries = td.num_clut as usize; // 16 for the 4-bit tiles, 256 for the shield
    let clut_bytes = blob.get(clut_off..clut_off + entries * 2)?;
    let clut = Clut::new(clut_x, clut_y);
    // CLUT upload rect: `entries` halfwords on one row. entries*2 bytes is a
    // multiple of 4 for 16/256, so upload_bytes accepts it.
    if clut_bytes.len() % 4 != 0 {
        return None;
    }
    // Every visible entry gets the STP bit so the tile can also be drawn
    // semi-transparently (the shield's alpha fade-in); opaque draws ignore it
    // and entry 0 stays the transparent 0x0000.
    #[cfg_attr(target_arch = "mips", link_section = ".data.oot_boot_scratch")]
    static mut CLUT_STP: [u8; 512] = [0; 512];
    let stp = unsafe {
        let n = clut_bytes.len().min(512);
        CLUT_STP[..n].copy_from_slice(&clut_bytes[..n]);
        for e in CLUT_STP[..n].chunks_exact_mut(2) {
            if e[0] != 0 || e[1] != 0 {
                e[1] |= 0x80;
            }
        }
        &CLUT_STP[..n]
    };
    vram_map::put(vram_map::title_clut(base_y), VramRect::new(clut.x(), clut.y(), entries as u16, 1), stp);

    // --- material: opaque, per-tile wrap window over the tile's sub-rect ---
    // power_of_two_tile asserts dims <= 128; the native shield (160) is the sole
    // occupant of its page at (0,0), so it needs no window (point-sampled, UVs
    // address texels directly).
    let window = if window_ok(td.width) && window_ok(td.height) {
        TextureWindow::power_of_two_tile(u_off, v_off, td.width as u8, td.height as u8)
    } else {
        TextureWindow::NONE
    };
    let material = TextureMaterial::new(clut.uv_word(), tpage.uv_word(0))
        .with_texture_window(window)
        .with_blend_mode(blend);

    Some(Tile {
        width: td.width,
        height: td.height,
        material,
        u_off,
        v_off,
        valid: true,
    })
}

/// Borrow a resolved tile if it uploaded successfully.
fn tile(i: usize) -> Option<&'static Tile> {
    let st = unsafe { &STATE };
    let t = st.tiles.get(i)?;
    if t.valid {
        Some(t)
    } else {
        None
    }
}

// ── Drawing ─────────────────────────────────────────────────────────────────

/// Draw a whole tile at `(x, y)` scaled to `(w, h)` screen pixels.
fn draw_tile(t: &Tile, x: i16, y: i16, w: i16, h: i16) {
    // Source UV spans the whole tile (its own sub-rect of the tpage).
    let uw = t.width.min(255) as u8;
    let uh = t.height.min(255) as u8;
    draw_tile_sub(t, x, y, w, h, 0, 0, uw, uh);
}

fn draw_tile_tinted(t: &Tile, x: i16, y: i16, w: i16, h: i16, tint: (u8, u8, u8)) {
    let uw = t.width.min(255) as u8;
    let uh = t.height.min(255) as u8;
    draw_tile_sub_tinted(t, x, y, w, h, 0, 0, uw, uh, tint);
}

/// Draw a sub-rectangle `(su, sv, sw, sh)` (in texels, relative to the tile's
/// origin) at screen `(x, y)` scaled to `(w, h)`. UVs are offset by the tile's
/// in-page origin; the material's texture window wraps within the tile.
fn draw_tile_sub(t: &Tile, x: i16, y: i16, w: i16, h: i16, su: u8, sv: u8, sw: u8, sh: u8) {
    draw_tile_sub_tinted(t, x, y, w, h, su, sv, sw, sh, (128, 128, 128));
}

#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
fn draw_tile_sub_tinted(
    t: &Tile,
    x: i16,
    y: i16,
    w: i16,
    h: i16,
    su: u8,
    sv: u8,
    sw: u8,
    sh: u8,
    tint: (u8, u8, u8),
) {
    let u0 = t.u_off.wrapping_add(su);
    let v0 = t.v_off.wrapping_add(sv);
    let u1 = u0.wrapping_add(sw.saturating_sub(1));
    let v1 = v0.wrapping_add(sh.saturating_sub(1));

    // PSX quad fan order: TL, TR, BL, BR.
    let verts = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)];
    let uvs = [(u0, v0), (u1, v0), (u0, v1), (u1, v1)];
    gpu::draw_quad_textured_gouraud_material(verts, uvs, [tint; 4], t.material);
}

// ── helpers ─────────────────────────────────────────────────────────────────

/// Power-of-two, 8..=128, 8-aligned -- the GP0(E2) texture-window range.
#[inline]
fn window_ok(d: u16) -> bool {
    d >= 8 && d <= 128 && d.is_power_of_two()
}
