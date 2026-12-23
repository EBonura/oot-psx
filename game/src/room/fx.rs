//! Cheap projected effects that sort into the room's ordering table: the actor
//! shadows (`ActorShadow_DrawCircle`, `ActorShadow_DrawFeet`) and Navi's glow
//! (`EnElf_Draw`).
//!
//! A child module of `room` so it can link its own packets into the frame's
//! ordering table (`ot_add`) without touching the room or skeleton paths.
//! Callers queue effects during the frame (no GTE use) and [`flush`] once after
//! the last skeleton is drawn, which loads the camera, projects each effect's
//! corners on the GTE and links two textured triangles per quad.
//!
//! The shadows use the ROM's own `gCircleShadowTex` and `gFootShadowTex`
//! (`oot-extract --shadow-textures`, alpha kept as a 4-bit index) on the same
//! footprint the display lists give them; the glow is a small procedural radial
//! profile. All 4-bit, uploaded under the HUD buttons in the font's texture page.
//! Shadows are drawn with the subtractive blend (an N64 shadow is black at
//! alpha), the glow additively.

use psx_gpu::material::{BlendMode, TextureMaterial, TexturedGouraudPacketMaterial};
use psx_gpu::prim::TriTexturedGouraud;
use psx_gte::math::{Mat3I16, Vec3I16, Vec3I32};
use psx_gte::scene;
use psx_vram::{Clut, TextureDepth, TexturePage, VramRect};

use crate::vram_map::{self, HUD, HUD_CLUTS, UIFONT};

use super::{ot_add, pack_color, pack_vertex, NEAR_Z, OT_LEN, OT_SHIFT, SOFT_PROJ_H};
use crate::fixed;

/// Const switches: an effect that costs more than its budget stays off.
pub const SHADOWS: bool = true;
pub const NAVI_GLOW: bool = true;

const PAGE_X: u16 = 960;
const PAGE_Y: u16 = 256;
/// Page rows 192..223 (below the HUD buttons / textbox, rows 128..191; rows 240..255
/// of this page are the CLUT band). The 64-row foot texture does not fit there: it
/// goes in the HUD page (X 960, Y 0) at rows 64..127, u 64..95, which the title's
/// moon (u 0..63) leaves free.
const TEX_V: u8 = 192;
const CIRCLE_U: u8 = 0;
const GLOW_U: u8 = 32;
const FOOT_U: u8 = 64;
/// Navi's halo (32x32) and wing (16x32) in the page rows 192..223 beside the shadow circle and the core glow (`init_navi`).
const HALO_U: u8 = 64;
const WING_U: u8 = 96;
const FOOT_V: u8 = 64;
const FOOT_PAGE_Y: u16 = 0;
/// CLUT slots in the last rows of the band (`hud.rs` lists the others).
const SHADOW_CLUT: (u16, u16) = (1008, 509);
const GLOW_CLUT: (u16, u16) = (1008, 508);

/// A 32x32 4-bit image from a radial profile `f(t)`, `t` = squared distance from
/// the centre in 1/256 of the radius squared (0 at the centre, 256 at the rim),
/// returning the 0..15 index. Texel pairs pack low nibble first.
fn radial_image(f: impl Fn(i32) -> i32) -> [u8; 512] {
    let mut out = [0u8; 512];
    let mut y = 0usize;
    while y < 32 {
        let mut x = 0usize;
        while x < 32 {
            let (dx, dy) = (2 * x as i32 - 31, 2 * y as i32 - 31);
            let t = (dx * dx + dy * dy) * 256 / (31 * 31);
            let k = f(t).clamp(0, 15) as u8;
            let n = y * 32 + x;
            out[n / 2] |= if n % 2 == 0 { k } else { k << 4 };
            x += 1;
        }
        y += 1;
    }
    out
}

/// A grey ramp CLUT, index k at `k / 15` of `max5` (0..31), STP set so the
/// blend applies; index 0 stays transparent.
fn ramp_clut(max5: u16) -> [u8; 32] {
    let mut out = [0u8; 32];
    let mut k = 1u16;
    while k < 16 {
        let g = k * max5 / 15;
        let c = 0x8000 | (g << 10) | (g << 5) | g;
        out[k as usize * 2] = c as u8;
        out[k as usize * 2 + 1] = (c >> 8) as u8;
        k += 1;
    }
    out
}

/// The shadow CLUT: index `k` is the texture alpha `k / 15`; the subtractive blend
/// takes `alpha * REF` off the floor. The N64 multiplies the floor by `1 - alpha`
/// (`SETUPDL_44`: `G_CC_MODULATEIA_PRIM`, `G_RM_ZB_OVL_SURF2`), so `REF` (of 255) is
/// the floor level the subtraction matches: Kokiri Forest's ground as the port draws
/// it at noon (about 46), whose retail shadow core keeps a fifth of the ground (the
/// fog part, see [`draw_shadow`]). STP set.
fn shadow_clut() -> [u8; 32] {
    const REF: u32 = 44;
    let mut out = [0u8; 32];
    let mut k = 1u32;
    while k < 16 {
        let g = (((k * 16 + 8) * REF * 31) / (255 * 255)) as u16;
        let c = 0x8000 | (g << 10) | (g << 5) | g;
        out[k as usize * 2] = c as u8;
        out[k as usize * 2 + 1] = (c >> 8) as u8;
        k += 1;
    }
    out
}

static mut SHADOW_WORDS: [u32; 4] = [0; 4];
static mut FOOT_WORDS: [u32; 4] = [0; 4];
static mut GLOW_WORDS: [u32; 4] = [0; 4];
/// Navi's wing quads for each animation frame: wing, corner (top-left, top-right, bottom-left, bottom-right), `[x, y, z]` in model
/// units (the fairy's own axes: y up, z forward). Ten frames; the cook is `navi_fx.rs`.
const NAVI_FRAMES: usize = crate::navi_cs::WING_FRAME.len();
/// sin and cos (Q12) of the 20 degrees the gameplay fairies' screen-space pass leans their pose (it has no view to turn them in).
const SIN_LEAN: i32 = 1401;
const COS_LEAN: i32 = 3849;
/// The gameplay fairies' axes for [`navi_quads`]: the model's x and y turned by the lean, its z dropped.
pub const NAVI_FLAT_AXES: [[i32; 3]; 2] = [[COS_LEAN, -SIN_LEAN, 0], [-SIN_LEAN, -COS_LEAN, 0]];
static mut NAVI_WINGS: crate::navi_cs::Wings = [[[[0; 3]; 4]; 2]; 6];
static mut NAVI_READY: bool = false;
/// The additive material the effect's textures draw with (immediate draws; the OT path uses [`GLOW_WORDS`]).
static mut NAVI_MATERIAL: TextureMaterial = TextureMaterial::new(0, 0);

/// Pixel data of OSPR image `n` (16-byte header, `w * h / 2` bytes of 4-bit
/// pixels, CLUT) in a blob of images back to back.
fn ospr_pixels(blob: &[u8], at: usize, w: usize, h: usize) -> Option<&[u8]> {
    if blob.get(at..at + 4)? != b"OSPR" {
        return None;
    }
    blob.get(at + 16..at + 16 + w * h / 2)
}

/// Upload the shadow textures from `shadow_blob` (the OSPR circle 32x32 then foot
/// 32x64) and the glow profile, the CLUTs, and prepack the packet words (once,
/// before gameplay).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub fn init(shadow_blob: &[u8]) {
    let circle_len = 16 + 32 * 32 / 2 + 32;
    if let (Some(c), Some(f)) = (
        ospr_pixels(shadow_blob, 0, 32, 32),
        ospr_pixels(shadow_blob, circle_len, 32, 64),
    ) {
        vram_map::put(UIFONT, VramRect::new(PAGE_X + CIRCLE_U as u16 / 4, PAGE_Y + TEX_V as u16, 8, 32), c);
        vram_map::put(HUD, VramRect::new(PAGE_X + FOOT_U as u16 / 4, FOOT_PAGE_Y + FOOT_V as u16, 8, 64), f);
    }
    // Glow: a peaked falloff, (1 - t)^2.
    let glow = radial_image(|t| {
        let r = (256 - t).max(0);
        (r * r * 15) >> 16
    });
    vram_map::put(UIFONT, VramRect::new(PAGE_X + GLOW_U as u16 / 4, PAGE_Y + TEX_V as u16, 8, 32), &glow);
    vram_map::put(HUD_CLUTS, VramRect::new(SHADOW_CLUT.0, SHADOW_CLUT.1, 16, 1), &shadow_clut());
    vram_map::put(HUD_CLUTS, VramRect::new(GLOW_CLUT.0, GLOW_CLUT.1, 16, 1), &ramp_clut(31));
    let words = |clut: (u16, u16), blend: BlendMode, page_y: u16| {
        let tpage = TexturePage::new(PAGE_X, page_y, TextureDepth::Bit4);
        let m = TextureMaterial::new(Clut::new(clut.0, clut.1).uv_word(), tpage.uv_word(0))
            .with_blend_mode(blend);
        let p = TexturedGouraudPacketMaterial::from_texture(m);
        [p.tex_window_word, p.color0_command_word, p.clut_high_word, p.tpage_high_word]
    };
    unsafe {
        SHADOW_WORDS = words(SHADOW_CLUT, BlendMode::Subtract, PAGE_Y);
        FOOT_WORDS = words(SHADOW_CLUT, BlendMode::Subtract, FOOT_PAGE_Y);
        GLOW_WORDS = words(GLOW_CLUT, BlendMode::Add, PAGE_Y);
    }
}

/// The hit marks' page: the pause's 4-bit column (X 896), its rows 160..207 under the item tiles (`vram_map::HIT_MARK`).
const HIT_PAGE: (u16, u16) = (896, 256);
/// The white strip's and the dust strip's first row in the page (`crate::hit_mark::Kind` order), each 24 rows of eight 24 x 24 pictures.
const HIT_V: [u8; 2] = [160, 184];
const HIT_SIDE: u8 = 24;
/// The burst's four 16 x 16 pictures in the page (`vram_map::FX_BURST`).
const BURST_AT: (u8, u8) = (128, 208);
const BURST_SIDE: u8 = 16;
/// The two fixed palettes below the strips: the texel squared, and four times the texel times one minus it.
const HIT_CLUTS: [(u16, u16); 2] = [(896, 464), (912, 464)];
/// The packet words of the two layers (`[squared, middle]`), set once the pictures are up.
static mut HIT_WORDS: [[u32; 4]; 2] = [[0; 4]; 2];
static mut HIT_READY: bool = false;

/// A 16-entry palette of `f(k)` (0..31) for the texel `k`, STP set so it adds; entry 0 stays clear.
fn hit_clut(f: impl Fn(u16) -> u16) -> [u8; 32] {
    let mut out = [0u8; 32];
    let mut k = 1u16;
    while k < 16 {
        let g = f(k).min(31);
        let c = 0x8000 | (g << 10) | (g << 5) | g;
        out[k as usize * 2] = c as u8;
        out[k as usize * 2 + 1] = (c >> 8) as u8;
        k += 1;
    }
    out
}

/// Upload the hit marks' pictures from the cooked blob (`HMK1`: the white and the dust strip, 4-bit, 192 x 24 each) and their two
/// palettes. `Gfx_SetupDL_61Xlu` colours a texel `t` (0..1) as `env + (prim - env) t` at alpha `t`; added to the frame that is
/// `env (t - t^2) + prim t^2`, so the mark draws twice over one picture: palette `t^2` tinted `prim`, palette `4 (t - t^2)` tinted
/// `env / 4`.
#[optimize(size)]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub fn init_hit_marks(blob: &[u8]) {
    const STRIP: usize = 192 * 24 / 2;
    if blob.len() < 4 + 2 * STRIP || &blob[0..4] != b"HMK1" {
        return;
    }
    for kind in 0..2 {
        let rect = VramRect::new(HIT_PAGE.0, HIT_PAGE.1 + HIT_V[kind] as u16, 48, 24);
        vram_map::put(vram_map::HIT_MARK, rect, &blob[4 + kind * STRIP..4 + (kind + 1) * STRIP]);
    }
    let cluts = [hit_clut(|k| (31 * k * k + 112) / 225), hit_clut(|k| (124 * k * (15 - k) + 112) / 225)];
    let mut layer = 0;
    while layer < 2 {
        let (x, y) = HIT_CLUTS[layer];
        vram_map::put(vram_map::FX_B, VramRect::new(x, y, 16, 1), &cluts[layer]);
        let tpage = TexturePage::new(HIT_PAGE.0, HIT_PAGE.1, TextureDepth::Bit4);
        let p = TexturedGouraudPacketMaterial::from_texture(
            TextureMaterial::new(Clut::new(x, y).uv_word(), tpage.uv_word(0)).with_blend_mode(BlendMode::Add),
        );
        unsafe { HIT_WORDS[layer] = [p.tex_window_word, p.color0_command_word, p.clut_high_word, p.tpage_high_word] };
        layer += 1;
    }
    unsafe { HIT_READY = true };
    init_death_fx(&blob[4 + 2 * STRIP..]);
}

/// The death effects' pages: 4-bit at (896, 256) (`FX_A`, `FX_B`) and at (896, 0) (`FX_ROW`'s turned flames), 15-bit at (896, 0)
/// (`FX_ROW`'s leaf). Texel origins in them below.
const FX_PAGES: [(u16, u16); 2] = [(896, 256), (896, 0)];
/// Flames 0..7: u 192 + 16 (k % 4), v 160 + 32 (k / 4) in the first page; flames 8, 9 turned at u 64 + 32 (k - 8), v 240 in the second.
const FLAME_U: u8 = 192;
const FLAME_V: u8 = 160;
const TURNED_U: u8 = 64;
const ROW_V: u8 = 240;
/// Puffs 0..7 (their rows 1..15): u 16 k, v 209..223 in the first page.
const PUFF_V: u8 = 209;
/// The packet words: `[page][layer]` of the two added layers ([`init_hit_marks`]' palettes), and the leaf's opaque words.
static mut FX_WORDS: [[[u32; 4]; 2]; 2] = [[[0; 4]; 2]; 2];
/// The puffs' packet words for the layer that takes the frame down first (the glow's ramp, subtracted: see [`draw_death_fx`]).
static mut PUFF_COVER_WORDS: [u32; 4] = [0; 4];
static mut LEAF_WORDS: [u32; 4] = [0; 4];
static mut FX_READY: bool = false;

/// Upload the death effects' pictures (`DFX1` after the hit marks' strips: `death_fx.rs` in oot-extract) into their three cells and
/// set their packet words. Nothing without the section (the effects are then not drawn).
#[optimize(size)]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
fn init_death_fx(s: &[u8]) {
    const A: usize = 16 * 64 * 2;
    const B: usize = 32 * 15 * 2;
    if s.len() < 4 + A + B + 32 * 16 * 2 || &s[0..4] != b"DFX1" {
        return;
    }
    init_water(&s[4 + A + B + 32 * 16 * 2..]);
    vram_map::put(vram_map::FX_A, VramRect::new(944, 416, 16, 64), &s[4..4 + A]);
    vram_map::put(vram_map::FX_B, VramRect::new(896, 465, 32, 15), &s[4 + A..4 + A + B]);
    vram_map::put(vram_map::FX_ROW, VramRect::new(896, 240, 32, 16), &s[4 + A + B..4 + A + B + 1024]);
    let mut page = 0;
    while page < 2 {
        let tpage = TexturePage::new(FX_PAGES[page].0, FX_PAGES[page].1, TextureDepth::Bit4);
        let mut layer = 0;
        while layer < 2 {
            let (x, y) = HIT_CLUTS[layer];
            let p = TexturedGouraudPacketMaterial::from_texture(
                TextureMaterial::new(Clut::new(x, y).uv_word(), tpage.uv_word(0)).with_blend_mode(BlendMode::Add),
            );
            unsafe { FX_WORDS[page][layer] = [p.tex_window_word, p.color0_command_word, p.clut_high_word, p.tpage_high_word] };
            layer += 1;
        }
        page += 1;
    }
    let tpage = TexturePage::new(FX_PAGES[0].0, FX_PAGES[0].1, TextureDepth::Bit4);
    let c = TexturedGouraudPacketMaterial::from_texture(
        TextureMaterial::new(Clut::new(GLOW_CLUT.0, GLOW_CLUT.1).uv_word(), tpage.uv_word(0)).with_blend_mode(BlendMode::Subtract),
    );
    let tpage = TexturePage::new(FX_PAGES[1].0, FX_PAGES[1].1, TextureDepth::Bit15);
    let p = TexturedGouraudPacketMaterial::from_texture(TextureMaterial::new(0, tpage.uv_word(0)));
    unsafe {
        PUFF_COVER_WORDS = [c.tex_window_word, c.color0_command_word, c.clut_high_word, c.tpage_high_word];
        LEAF_WORDS = [p.tex_window_word, p.color0_command_word, p.clut_high_word, p.tpage_high_word];
        FX_READY = true;
    }
}

/// The water's pictures (`water_fx.rs` of the cook): the eight splashes, 32 x 32 each, and the ripple, 64 x 32, in the HUD page at rows the
/// file select's buttons had; the two bubbles, 16 x 14, beside the draw-done block with their palette under them.
const SPLASH_V: u8 = 168;
const RIPPLE_V: u8 = 96;
const BUBBLE_U: u8 = 192;
const BUBBLE_V: u8 = 240;
const BUBBLE_CLUT: (u16, u16) = (944, 255);
const WATER_MAGIC: &[u8; 4] = b"WFX1";
/// The packet words of the splashes and the ripple (added over the frame with the glow's grey ramp) and of the bubbles
/// (half over the frame where their palette says so).
const WATER_WORDS: [u32; 4] = packet_words(
    TextureMaterial::new(Clut::new(GLOW_CLUT.0, GLOW_CLUT.1).uv_word(), TexturePage::new(PAGE_X, FOOT_PAGE_Y, TextureDepth::Bit4).uv_word(0))
        .with_blend_mode(BlendMode::Add),
);
const BUBBLE_WORDS: [u32; 4] = packet_words(
    TextureMaterial::new(Clut::new(BUBBLE_CLUT.0, BUBBLE_CLUT.1).uv_word(), TexturePage::new(FX_PAGES[1].0, FX_PAGES[1].1, TextureDepth::Bit4).uv_word(0))
        .with_blend_mode(BlendMode::Average),
);

const fn packet_words(material: TextureMaterial) -> [u32; 4] {
    let p = TexturedGouraudPacketMaterial::from_texture(material);
    [p.tex_window_word, p.color0_command_word, p.clut_high_word, p.tpage_high_word]
}

/// Upload the water's pictures (the `WFX1` section at the end of the hit marks' blob).
#[optimize(size)]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
fn init_water(s: &[u8]) {
    const SPLASHES: usize = 128 * 64 / 2;
    const RIPPLE: usize = 64 * 32 / 2;
    const BUBBLES: usize = 32 * 14 / 2;
    if s.len() < 4 + SPLASHES + RIPPLE + BUBBLES || &s[0..4] != WATER_MAGIC {
        return;
    }
    let (splashes, rest) = s[4..].split_at(SPLASHES);
    let (ripple, bubbles) = rest.split_at(RIPPLE);
    vram_map::put(HUD, VramRect::new(PAGE_X, SPLASH_V as u16, 32, 64), splashes);
    vram_map::put(HUD, VramRect::new(PAGE_X, RIPPLE_V as u16, 16, 32), ripple);
    vram_map::put(vram_map::FX_WATER, VramRect::new(944, 240, 8, 14), &bubbles[..BUBBLES]);
    // Seven levels from `env` (150) to `prim` (255) blended half over the frame (the bubble's clear middle), eight opaque (its rim and
    // its lights); the first entry stays clear.
    let mut clut = [0u8; 32];
    for k in 1..16u16 {
        let (level, steps, blended) = if k < 8 { (k - 1, 6, 0x8000) } else { (k - 8, 7, 0) };
        let g = (150 + 105 * level / steps) >> 3;
        clut[2 * usize::from(k)..][..2].copy_from_slice(&(blended | g << 10 | g << 5 | g).to_le_bytes());
    }
    vram_map::put(vram_map::FX_WATER, VramRect::new(BUBBLE_CLUT.0, BUBBLE_CLUT.1, 16, 1), &clut);
    // The burst's pictures (`burst_fx.rs` in oot-extract). Without them its cell stays black, which adds nothing.
    let burst = &bubbles[BUBBLES..];
    let blank = [0u8; 512];
    let burst = if burst.len() >= 516 && &burst[0..4] == b"STN1" { &burst[4..516] } else { &blank[..] };
    vram_map::put(vram_map::FX_BURST, VramRect::new(928, 464, 16, 16), burst);
}

/// Draw the water's effects ([`crate::water_fx`]), the camera in the GTE. White at an alpha over the frame is added light here, at the share
/// that matches over the Tree's pools (a frame level near 77 of 255). `under`: the bubbles draw before the surface, as Link does then.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
pub fn draw_water(splashes: &[crate::water_fx::Splash], ripples: &[crate::water_fx::Ripple], bubbles: &[crate::water_fx::Bubble], under: bool) {
    let h = unsafe { SOFT_PROJ_H };
    let grey = |alpha: i32| {
        let c = (alpha * 90 >> 8) as u8;
        (c, c, c)
    };
    // EffectSs_DrawGEffect: `gEffWaterSplashVtx`, x -15..16 and y 24 down to -15 (the picture's 40 rows) at `rgScale * 0.0025`.
    for s in splashes {
        let Some(picture) = s.picture() else { continue };
        let c = project(Vec3I16::new(s.pos[0], s.pos[1], s.pos[2]));
        let z = c.sz as i32;
        if z < NEAR_Z {
            continue;
        }
        let px = |n: i32| (n * i32::from(s.scale) * h / (400 * z)).clamp(-511, 511) as i16;
        let (l, r, t, b) = (c.sx - px(15), c.sx + px(16), c.sy - px(24), c.sy + px(15));
        let (u, v) = (32 * (picture & 3), SPLASH_V + 32 * (picture >> 2));
        push_water(otz(z), &WATER_WORDS, [(l, t), (r, t), (l, b), (r, b)], Block { u, v, w: 32, h: 32 }, grey(s.alpha()));
    }
    // EffectSsGRipple_DrawRipple: a flat square of 32 units a side of its centre at `rRadius * 0.0025`.
    for r in ripples.iter().filter(|r| r.live()) {
        let half = (i32::from(r.radius) * 32 / 400) as i16;
        let at = |x: i16, z: i16| project(Vec3I16::new(r.pos[0] + x, r.pos[1], r.pos[2] + z));
        // `gEffWaterRippleVtx`: the picture's first row is at z +32.
        let p = [at(-half, half), at(half, half), at(-half, -half), at(half, -half)];
        if p.iter().any(|p| (p.sz as i32) < NEAR_Z) {
            continue;
        }
        let z = p.iter().map(|p| p.sz as i32).sum::<i32>() / 4;
        push_water(otz(z), &WATER_WORDS, p.map(|p| (p.sx, p.sy)), Block { u: 0, v: RIPPLE_V, w: 64, h: 32 }, grey(i32::from(r.alpha)));
    }
    // `gEffBubbleDL`: a square of 16 texels at `rScale`, its clear first and last rows left out.
    for b in bubbles.iter().filter(|b| b.scale != 0) {
        let c = project(Vec3I16::new(b.x >> 2, (b.y >> 8) as i16, b.z >> 2));
        let z = c.sz as i32;
        if z < NEAR_Z {
            continue;
        }
        let px = |n: i32| (n * i32::from(b.scale) * h / (100 * z)).clamp(1, 511) as i16;
        let (w, t) = (px(BUBBLE_HALF), px(BUBBLE_HALF * 7 / 8));
        let slot = if under { super::WATER_OT + 1 + (otz(z) >> 5) } else { otz(z) };
        let block = Block { u: BUBBLE_U + 16 * b.picture, v: BUBBLE_V, w: 16, h: 14 };
        push_water(slot, &BUBBLE_WORDS, [(c.sx - w, c.sy - t), (c.sx + w, c.sy - t), (c.sx - w, c.sy + t), (c.sx + w, c.sy + t)], block, (128, 128, 128));
    }
}

/// Half the bubble's square, units at scale 1.
const BUBBLE_HALF: i32 = 8;

/// A quad of [`draw_water`]'s in slot `otz`, from the room's textured packet pool; dropped when it is full.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
fn push_water(otz: usize, words: &[u32; 4], p: [(i16, i16); 4], block: Block, rgb: (u8, u8, u8)) {
    let n = unsafe { super::PRIM_COUNT.tex };
    if n + 2 > super::MAX_TEX_PRIMS - unsafe { super::SKEL_COUNT.tex } {
        return;
    }
    let tris = quad_tris(words, p, block, rgb);
    unsafe {
        link_quad(otz, &mut (&mut *core::ptr::addr_of_mut!(super::PRIMS_TEX))[n..n + 2], tris);
        super::PRIM_COUNT.tex = n + 2;
    }
}

/// Upload Navi's effect images and wing table from the cooked blob (`NFX2`: the wing 16x32, the halo and the core 32x32, 4-bit, then the
/// wing corners of each frame): the core replaces the procedural glow, the halo and the wing take the cells beside it.
#[optimize(size)]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub fn init_navi(blob: &[u8]) {
    const WING: usize = 16 * 32 / 2;
    const GLOW: usize = 32 * 32 / 2;
    if blob.len() < 8 + WING + 2 * GLOW + NAVI_FRAMES * 4 * 4 * 6 || &blob[0..4] != b"NFX2" || blob[4] as usize != NAVI_FRAMES {
        return;
    }
    let (wing, halo, core) = (&blob[8..8 + WING], &blob[8 + WING..8 + WING + GLOW], &blob[8 + WING + GLOW..8 + WING + 2 * GLOW]);
    vram_map::put(UIFONT, VramRect::new(PAGE_X + HALO_U as u16 / 4, PAGE_Y + TEX_V as u16, 8, 32), halo);
    vram_map::put(UIFONT, VramRect::new(PAGE_X + GLOW_U as u16 / 4, PAGE_Y + TEX_V as u16, 8, 32), core);
    vram_map::put(UIFONT, VramRect::new(PAGE_X + WING_U as u16 / 4, PAGE_Y + TEX_V as u16, 4, 32), wing);
    let at = 8 + WING + 2 * GLOW;
    let sparkle = at + NAVI_FRAMES * 96;
    if let Some(image) = blob.get(sparkle..sparkle + 128) {
        // The free 16x16 I4 cell immediately to the right of the wings.
        vram_map::put(UIFONT, VramRect::new(PAGE_X + 28, PAGE_Y + TEX_V as u16, 4, 16), image);
        unsafe { SPARKLE_READY = true; }
    }

    // SAFETY: boot is single threaded. No draw can borrow the poses yet.
    unsafe {
        crate::navi_cs::load_wings(&mut *core::ptr::addr_of_mut!(NAVI_WINGS), &blob[at..]);
        NAVI_MATERIAL = TextureMaterial::new(Clut::new(GLOW_CLUT.0, GLOW_CLUT.1).uv_word(), TexturePage::new(PAGE_X, PAGE_Y, TextureDepth::Bit4).uv_word(0))
            .with_blend_mode(BlendMode::Add);
        NAVI_READY = true;
    }
}

/// Navi's quads, back to front (halo, the four wings, core), at screen centre `(cx, cy)`: `scale_q8` is pixels per world unit times 256,
/// `wing_q12` is the wing clip's frame in Q12 (the whole frame is drawn), `pulse_q12` the glow's own scale (limb 8 only,
/// `EnElf_OverrideLimbDraw`), `axes` (Q12) the screen x and screen y (down) of the
/// model's x, y and z axes (her facing and the view, [`navi_axes`]), `fade` (0..255) dims every colour. `emit(depth, corners, block, colour)` takes each quad; `depth` orders them
/// (the larger is farther). Inlined into each caller, as it always was in practice: with [`draw_navi_screen`] copied into the Prologue
/// and Nightmare images an outlined copy would land in resident code.
#[inline(always)]
fn navi_quads(cx: i16, cy: i16, scale_q8: i32, wing_q12: u32, pulse_q12: i32, axes: &[[i32; 3]; 2], fade: u8, inner: (u8, u8, u8), outer: (u8, u8, u8), mut emit: impl FnMut(i32, [(i16, i16); 4], Block, (u8, u8, u8))) {
    // Against the retail frames (the Deku Tree and the wake-up) her drawn size comes out seven tenths of what the world units give.
    let scale_q8 = scale_q8 * 7 / 10;
    let dim = #[inline(always)] |c: (u8, u8, u8), k: i32| {
        let f = |n: u8| ((n as i32 * k * fade as i32) / (2 * 255 * 255)).clamp(0, 255) as u8;
        (f(c.0), f(c.1), f(c.2))
    };
    // The body square of `EnElf`'s limb 8 is 15 world units across (500 model units a side of centre, scaled 0.015) and it blends the
    // big glow layer into the small one. Measured against the retail frames the bright core is about 6.5 units across and the soft halo
    // about 20 (a faint beige-lavender veil), so the two layers are drawn as separate quads: the small one over 9 units, the big over 22.
    let quad = |units: i32| {
        let h = ((units * scale_q8 >> 9) * pulse_q12 >> 12) as i16;
        let (l, r, t, b) = (cx - h, cx + h, cy - h, cy + h);
        [(l, t), (r, t), (l, b), (r, b)]
    };
    // Retail's halo reads beige-lavender, not the blue of the environment colour alone: halfway to a warm grey.
    // Retail's halo is a blue-lavender veil around a small pale-blue core.
    // Blue is halfway to full the same way (it was pinned at full, which turned a green prop target's halo cyan); the player's and
    // the villagers' halos keep the colours they had (their blue is already full).
    let warm = (((outer.0 as u16 + 150) / 2) as u8, ((outer.1 as u16 + 150) / 2) as u8, ((outer.2 as u16 + 255) / 2) as u8);
    emit(2, quad(20), Block { u: HALO_U, v: TEX_V, w: 32, h: 32 }, dim(warm, 100));
    // `gFairyAnim` as `SkelAnime_LoopFull` plays it: every frame in order (two beats, closed at 0 and 5, widest at 3 and 8), the last
    // wrapping to 0. The fairy's play speeds in cutscenes are 1 and 2 (`EnElf` cue actions), so `curFrame` stays whole and every N64
    // picture shows one of the clip's own poses, never a blend. `EnElf_Draw` draws the skeleton once a frame: one pose of the four
    // wings, no trail. The port's picture shows the pose the clip is on at the picture's time.
    navi_wing_pose(cx, cy, scale_q8, wing_q12, axes, dim((210, 210, 255), 215), &mut emit);
    emit(0, quad(12), Block { u: GLOW_U, v: TEX_V, w: 32, h: 32 }, dim((inner.0.min(215), inner.1.min(225), inner.2), 230));
}

/// Navi's four wings at the wing clip's frame `at` (Q12; the whole frame it is on), `scale_q8` and `axes` as [`navi_quads`] has them.
#[inline(always)]
fn navi_wing_pose(cx: i16, cy: i16, scale_q8: i32, at: u32, axes: &[[i32; 3]; 2], rgb: (u8, u8, u8), emit: &mut impl FnMut(i32, [(i16, i16); 4], Block, (u8, u8, u8))) {
    let slot = crate::navi_cs::WING_FRAME[(at >> 12) as usize % NAVI_FRAMES];
    let pose = unsafe { &NAVI_WINGS[usize::from(slot)] };
    let mut w = 0;
    while w < 4 {
        let mut p = [(0i16, 0i16); 4];
        let mut c = 0;
        while c < 4 {
            let m = crate::navi_cs::wing_corner(w, pose[w >> 1][c]);
            // The corner on screen (pixels from her centre, y down): the axes turn and project it (orthographic about her centre).
            let (x, y) = ((axes[0][0] * m[0] + axes[0][1] * m[1] + axes[0][2] * m[2]) >> 12, (axes[1][0] * m[0] + axes[1][1] * m[1] + axes[1][2] * m[2]) >> 12);
            // Model units are a hundredth of a world unit.
            p[c] = (cx + ((x * scale_q8) / 25600) as i16, cy + ((y * scale_q8) / 25600) as i16);
            c += 1;
        }
        emit(1, p, Block { u: WING_U, v: TEX_V, w: 16, h: 32 }, rgb);
        w += 1;
    }
}

/// The axes [`navi_quads`] turns her wings by: `Actor_Draw`'s matrix for `EnElf` (her yaw `shape.rot.y`, no pitch or roll: the
/// fairy only sets the yaw, from her velocity in `EnElf_UpdateLights`), then the view's rotation rows `view` (Q12; x right, y down).
/// `Matrix_RotateY` takes the model's x to `(cos, 0, -sin)` and its z to `(sin, 0, cos)` in the world.
#[inline(always)] // only the Prologue and Nightmare copies of `draw_navi_glow_world` call it
pub fn navi_axes(view: &[[i16; 3]; 3], yaw: i16) -> [[i32; 3]; 2] {
    let (s, c) = (crate::fixed::sin(yaw), crate::fixed::cos(yaw));
    let row = |r: &[i16; 3]| {
        let (a, b, z) = (r[0] as i32, r[1] as i32, r[2] as i32);
        [(a * c - z * s) >> 12, b, (a * s + z * c) >> 12]
    };
    [row(&view[0]), row(&view[1])]
}

/// A soft round glow of `radius` pixels at `(cx, cy)`, drawn straight away: the halo texture (Navi's wide glow layer) tinted `rgb` (0..255
/// at the centre), additive. The nightmare's torches use it for the light round their flames.
pub fn draw_halo(cx: i16, cy: i16, radius: i16, rgb: (u8, u8, u8)) {
    if !unsafe { NAVI_READY } || radius < 1 {
        return;
    }
    let half = |n: u8| n / 2;
    let (l, r, t, b) = (cx - radius, cx + radius, cy - radius, cy + radius);
    let (ua, ub, va, vb) = (HALO_U, HALO_U + 31, TEX_V, TEX_V + 31);
    psx_gpu::draw_quad_textured_gouraud_material([(l, t), (r, t), (l, b), (r, b)], [(ua, va), (ub, va), (ua, vb), (ub, vb)],
        [(half(rgb.0), half(rgb.1), half(rgb.2)); 4], unsafe { NAVI_MATERIAL });
}

/// Draw Navi at the screen position `(cx, cy)` straight away (the cutscenes, which draw after the room): see [`navi_quads`].
/// Inlined into its one caller's Prologue and Nightmare copies (`draw_navi_glow_world*`).
#[inline(always)]
pub fn draw_navi_screen(cx: i16, cy: i16, scale_q8: i32, wing_q12: u32, pulse_q12: i32, axes: &[[i32; 3]; 2], fade: u8, inner: (u8, u8, u8), outer: (u8, u8, u8)) {
    if !unsafe { NAVI_READY } {
        return;
    }
    let material = unsafe { NAVI_MATERIAL };
    navi_quads(cx, cy, scale_q8, wing_q12, pulse_q12, axes, fade, inner, outer, #[inline(always)] |_, p, b, rgb| {
        let (ua, ub, va, vb) = (b.u, b.u + b.w - 1, b.v, b.v + b.h - 1);
        psx_gpu::draw_quad_textured_gouraud_material(p, [(ua, va), (ub, va), (ua, vb), (ub, vb)], [rgb; 4], material);
    });
}

/// Packet arena: two triangles per quad, a few quads per frame. Reused from
/// [`flush`]; the previous frame's walk is finished by then (the loop presents
/// it before building the next).
const MAX_PRIMS: usize = 36 + FAIRY_GLOWS * 12;
const EMPTY: TriTexturedGouraud = TriTexturedGouraud {
    tag: 0,
    tex_window: 0,
    color0_cmd: 0,
    v0: 0,
    uv0_clut: 0,
    color1: 0,
    v1: 0,
    uv1_tpage: 0,
    color2: 0,
    v2: 0,
    uv2: 0,
};
static mut PRIMS: [TriTexturedGouraud; MAX_PRIMS] = [EMPTY; MAX_PRIMS];
static mut PRIM_COUNT: usize = 0;

/// A texture block in its page: top-left `(u, v)`, `w` by `h` texels.
#[derive(Clone, Copy)]
struct Block {
    u: u8,
    v: u8,
    w: u8,
    h: u8,
}

/// Link a quad (screen TL, TR, BL, BR) showing `block` into the OT at view depth `z`.
fn push_quad(z: i32, words: &[u32; 4], p: [(i16, i16); 4], block: Block, rgb: (u8, u8, u8)) {
    let n = unsafe { PRIM_COUNT };
    if n + 2 > MAX_PRIMS {
        return;
    }
    let tris = quad_tris(words, p, block, rgb);
    unsafe {
        link_quad(otz(z), &mut (&mut *core::ptr::addr_of_mut!(PRIMS))[n..n + 2], tris);
        PRIM_COUNT = n + 2;
    }
}

/// The ordering-table slot of view depth `z`, as the room sorts it.
#[inline(always)]
fn otz(z: i32) -> usize {
    let otz = (((z.max(0) as u32) * OT_LEN as u32) >> unsafe { OT_SHIFT }) as usize;
    otz.clamp(1, OT_LEN - 1)
}

/// Store a quad's two triangles in `dst` and link them into slot `otz`.
#[inline(always)]
unsafe fn link_quad(otz: usize, dst: &mut [TriTexturedGouraud], tris: [TriTexturedGouraud; 2]) {
    dst[0] = tris[0];
    unsafe { ot_add(otz, &mut dst[0], TriTexturedGouraud::WORDS) };
    dst[1] = tris[1];
    unsafe { ot_add(otz, &mut dst[1], TriTexturedGouraud::WORDS) };
}

/// A soft glow of half-width `half` pixels at screen `(x, y)` and view depth `z`, tinted `rgb` (128 = the texture as it is), added to
/// what is behind it: Object_Kankyo's motes and fairies (`ObjectKankyo_DrawFairies`, `gKokiriDustMoteModelDL` with the soft
/// `gSun1Tex`), drawn with Navi's halo image (`halo`) or her core (the procedural glow without her images). The two triangles come
/// from the room's textured packet pool, so they count against its budget (`MAX_TEX_PRIMS`) like the room's own; false once it is full.
#[inline(never)]
pub fn push_glow(z: i32, x: i16, y: i16, half: i16, rgb: (u8, u8, u8), halo: bool) -> bool {
    let n = unsafe { super::PRIM_COUNT.tex };
    if n + 2 > super::MAX_TEX_PRIMS - unsafe { super::SKEL_COUNT.tex } {
        return false;
    }
    let u = if halo && unsafe { NAVI_READY } { HALO_U } else { GLOW_U };
    let p = [(x - half, y - half), (x + half, y - half), (x - half, y + half), (x + half, y + half)];
    let tris = quad_tris(unsafe { &GLOW_WORDS }, p, Block { u, v: TEX_V, w: 32, h: 32 }, rgb);
    unsafe {
        link_quad(otz(z), &mut (&mut *core::ptr::addr_of_mut!(super::PRIMS_TEX))[n..n + 2], tris);
        super::PRIM_COUNT.tex = n + 2;
    }
    true
}

/// A soft glow quad with the corners `p` (screen TL, TR, BL, BR), as [`push_glow`] draws its square: the shield sparks' streaks.
fn push_glow_quad(z: i32, p: [(i16, i16); 4], rgb: (u8, u8, u8)) {
    push_pool_quad(z, unsafe { &GLOW_WORDS }, p, Block { u: GLOW_U, v: TEX_V, w: 32, h: 32 }, rgb);
}

/// A piece of a soft band: the glow's middle rows across it, from the edge `p[0]` to `p[2]` over to the edge `p[1]` to `p[3]`.
#[inline(always)]
pub(crate) fn push_glow_band(z: i32, p: [(i16, i16); 4], rgb: (u8, u8, u8)) {
    let uv = |u: u8, v: u8| u as u32 | ((v as u32) << 8);
    let (a, b, v) = (GLOW_U, GLOW_U + 31, TEX_V + 15);
    push_pool_uv(z, unsafe { &GLOW_WORDS }, p, [uv(a, v), uv(b, v), uv(a, v + 1), uv(b, v + 1)], rgb);
}

/// An evenly lit quad: the glow's middle texel all over it.
#[inline(always)]
pub(crate) fn push_flat_band(z: i32, p: [(i16, i16); 4], rgb: (u8, u8, u8)) {
    push_pool_uv(z, unsafe { &GLOW_WORDS }, p, [(GLOW_U + 15) as u32 | ((TEX_V + 15) as u32) << 8; 4], rgb);
}

/// A quad with the corners `p` (screen TL, TR, BL, BR) showing `block` with the packet words `words`, from the room's textured pool.
fn push_pool_quad(z: i32, words: &[u32; 4], p: [(i16, i16); 4], block: Block, rgb: (u8, u8, u8)) {
    let uv = |u: u8, v: u8| u as u32 | ((v as u32) << 8);
    let (ua, ub, va, vb) = (block.u, block.u + block.w - 1, block.v, block.v + block.h - 1);
    push_pool_uv(z, words, p, [uv(ua, va), uv(ub, va), uv(ua, vb), uv(ub, vb)], rgb);
}

/// [`push_pool_quad`] with the texel `uv` (u | v << 8) of each corner (a turned picture, a triangle as a quad with its last two
/// corners the same).
#[inline(never)]
fn push_pool_uv(z: i32, words: &[u32; 4], p: [(i16, i16); 4], uv: [u32; 4], rgb: (u8, u8, u8)) {
    let n = unsafe { super::PRIM_COUNT.tex };
    if n + 2 > super::MAX_TEX_PRIMS - unsafe { super::SKEL_COUNT.tex } {
        return;
    }
    let tris = uv_tris(words, p, uv, rgb);
    unsafe {
        link_quad(otz(z), &mut (&mut *core::ptr::addr_of_mut!(super::PRIMS_TEX))[n..n + 2], tris);
        super::PRIM_COUNT.tex = n + 2;
    }
}

/// The two textured triangles of a quad (screen TL, TR, BL, BR) showing `block`.
#[inline(always)]
fn quad_tris(words: &[u32; 4], p: [(i16, i16); 4], block: Block, rgb: (u8, u8, u8)) -> [TriTexturedGouraud; 2] {
    let uv = |u: u8, v: u8| u as u32 | ((v as u32) << 8);
    let (ua, ub, va, vb) = (block.u, block.u + block.w - 1, block.v, block.v + block.h - 1);
    uv_tris(words, p, [uv(ua, va), uv(ub, va), uv(ua, vb), uv(ub, vb)], rgb)
}

/// The two textured triangles of a quad (screen TL, TR, BL, BR) with the texel `uv` (u | v << 8) at each corner.
#[inline(always)]
fn uv_tris(words: &[u32; 4], p: [(i16, i16); 4], uv: [u32; 4], rgb: (u8, u8, u8)) -> [TriTexturedGouraud; 2] {
    let c = pack_color(rgb);
    let [uv_tl, uv_tr, uv_bl, uv_br] = uv;
    let tri = |a: usize, b: usize, d: usize, uvs: [u32; 3]| TriTexturedGouraud {
        tag: 0,
        tex_window: words[0],
        color0_cmd: words[1] | c,
        v0: pack_vertex(p[a].0, p[a].1),
        uv0_clut: uvs[0] | words[2],
        color1: c,
        v1: pack_vertex(p[b].0, p[b].1),
        uv1_tpage: uvs[1] | words[3],
        color2: c,
        v2: pack_vertex(p[d].0, p[d].1),
        uv2: uvs[2],
    };
    [tri(0, 1, 2, [uv_tl, uv_tr, uv_bl]), tri(1, 3, 2, [uv_tr, uv_br, uv_bl])]
}

// ── Shadow shapes ───────────────────────────────────────────────────────────
//
// Each display list draws one triangle that carries the texture over a model-space
// rectangle (the texture is clamped, so the triangle's extra area is clear). The
// rectangles below are that mapping solved from the three vertices of
// `gCircleShadowVtx` / `gFootShadowVtx` (positions and texture coordinates), in
// half model units: x from texel 0 to texel w, z from texel row 0 to row h.

/// `gCircleShadowTex`: u grows with x, v shrinks with z.
const CIRCLE: Block = Block { u: CIRCLE_U, v: TEX_V, w: 32, h: 32 };
const CIRCLE_X: (i32, i32) = (-112, 119);
const CIRCLE_Z: (i32, i32) = (121, -112);
/// `gFootShadowTex`: u grows with x, v grows with z; the toe points to -z.
const FOOT: Block = Block { u: FOOT_U, v: FOOT_V, w: 32, h: 64 };
const FOOT_X: (i32, i32) = (-23, 25);
const FOOT_Z: (i32, i32) = (-59, 12);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShadowKind {
    Circle,
    Foot,
}

/// A ground shadow of `kind` on the floor at `floor`, turned by `yaw`, scaled by
/// `scale_q8` (the matrix scale `ActorShadow_Draw` applies to the model rectangle:
/// 1.0 = 256) and along the model's z by `stretch_q8` more (`ActorShadow_DrawFoot`'s
/// `Matrix_Scale(x, 1, x * z)`; 256 for none), lying in the floor plane of unit
/// normal `normal` (Q15), at opacity `alpha` (0..=256).
#[derive(Clone, Copy)]
pub struct Shadow {
    pub kind: ShadowKind,
    pub floor: [i32; 3],
    pub normal: [i32; 3],
    pub yaw: i16,
    pub scale_q8: i32,
    pub stretch_q8: i32,
    pub alpha: i32,
}

// ── Actor helpers ───────────────────────────────────────────────────────────

/// `ActorShadow_Draw`'s fade: 256 at the floor, falling to `1 - h / 350` by
/// 150 units up (`h` is the actor's height over the floor).
fn height_fade(h: i32) -> i32 {
    256 - h.clamp(0, 150) * 256 / 350
}

/// `ActorShape_Init`'s shadowScale (18 for a Kokiri, 60 for child Link) times
/// the actor scale 0.01, in Q8, for a circle; and the same for the foot shadows.
const CIRCLE_SCALE_Q8: i32 = 18 * 256 / 100;
const FOOT_SCALE_Q8: i32 = 60 * 256 / 100;

/// A floor probe result: the floor height and its poly's unit normal (Q15).
type Floor = Option<(i32, [i32; 3])>;

/// The last few probes by position. A villager stands still, and the probe is
/// the dearest part of its shadow (about 11k cycles measured, a raycast over a
/// grid cell), so the result is kept per position. The collision mesh is
/// scene-wide and static, so it cannot go stale within a scene; a new scene
/// forgets every entry ([`forget_floors`]). Kokiri Forest draws more villagers
/// than four at once, so the slots cycle less often than once a frame.
const FLOOR_CACHE: usize = 16;
static mut FLOOR_KEYS: [[i32; 3]; FLOOR_CACHE] = [[i32::MIN; 3]; FLOOR_CACHE];
static mut FLOOR_VALS: [Floor; FLOOR_CACHE] = [None; FLOOR_CACHE];
static mut FLOOR_NEXT: usize = 0;

/// Forget every cached floor probe: the scene (and its collision mesh) changes.
pub fn forget_floors() {
    // SAFETY: single-threaded.
    unsafe {
        FLOOR_KEYS = [[i32::MIN; 3]; FLOOR_CACHE];
        FLOOR_NEXT = 0;
    }
}

/// Floor under `pos` and its unit normal (Q15): the collision probe the actor
/// would have made (`BgCheck_EntityRaycastDown5` from 50 units up).
fn floor_under(col: Option<&crate::collision::Col>, pos: [i32; 3]) -> Floor {
    let c = col?;
    unsafe {
        let mut i = 0;
        while i < FLOOR_CACHE {
            if FLOOR_KEYS[i] == pos {
                return FLOOR_VALS[i];
            }
            i += 1;
        }
    }
    let found = c
        .entity_floor(pos[0], pos[1] + 50, pos[2])
        .map(|(fy, poly)| (fy, c.normal(poly)));
    unsafe {
        FLOOR_KEYS[FLOOR_NEXT] = pos;
        FLOOR_VALS[FLOOR_NEXT] = found;
        FLOOR_NEXT = (FLOOR_NEXT + 1) % FLOOR_CACHE;
    }
    found
}

/// Queue the circle shadow of an NPC standing at `pos` (units), `shadowAlpha` 255.
pub fn queue_circle_shadow(col: Option<&crate::collision::Col>, pos: [i32; 3]) {
    queue_circle_shadow_shape(col, pos, 18, 255);
}

pub fn queue_circle_shadow_shape(col: Option<&crate::collision::Col>, pos: [i32; 3], radius: i32, alpha: i32) {
    // Circles keep the old six slots; the rest are for Link's per-light feet, so a
    // crowd costs no more floor probes than before.
    if !SHADOWS || unsafe { SHADOW_N } >= CIRCLE_SHADOWS {
        return;
    }
    let (fy, normal) = floor_under(col, pos).unwrap_or((pos[1], [0, 32767, 0]));
    let h = pos[1] - fy;
    if h < -50 || h >= 500 {
        return;
    }
    let fade = height_fade(h);
    queue_shadow(Shadow {
        kind: ShadowKind::Circle,
        floor: [pos[0], fy, pos[2]],
        normal,
        yaw: 0,
        scale_q8: (radius * 256 / 100) * fade / 256,
        stretch_q8: 256,
        alpha: fade * alpha.clamp(0, 255) / 255,
    });
}

/// `ActorShadow_DrawCircle` for an actor that keeps its own floor probe (`floorHeight` of its `Actor_UpdateBgCheckInfo`; `None`
/// while it has no floor poly): `scale` is `shadowScale` times the actor scale over 0.01 (`radius` of
/// [`queue_circle_shadow_shape`]). The floor is taken as flat (the floor poly's tilt is not kept by these actors).
#[inline(always)] // its two callers are in the Eggs and Gohma images
pub fn queue_circle_shadow_floor(pos: [i32; 3], floor: Option<i32>, scale: i32, alpha: i32) {
    let Some(fy) = floor else { return };
    let h = pos[1] - fy;
    if !SHADOWS || unsafe { SHADOW_N } >= CIRCLE_SHADOWS || scale <= 0 || h < -50 || h >= 500 {
        return;
    }
    let fade = height_fade(h);
    queue_shadow(Shadow {
        kind: ShadowKind::Circle,
        floor: [pos[0], fy, pos[2]],
        normal: [0, 32767, 0],
        yaw: 0,
        scale_q8: (scale * 256 / 100) * fade / 256,
        stretch_q8: 256,
        alpha: fade * alpha.clamp(0, 255) / 255,
    });
}

/// The scene collision the enemy draws probe their shadow floor in (set by the frame loop before the enemy draws, cleared by
/// [`flush`]): the enemy overlays draw through call tables that do not carry the collision mesh.
static mut SHADOW_COL: *const crate::collision::Col<'static> = core::ptr::null();

pub fn set_shadow_col(col: Option<&crate::collision::Col>) {
    // SAFETY: single-threaded; the pointer is only read before `flush` clears it, inside the frame that owns `col`.
    unsafe { SHADOW_COL = col.map_or(core::ptr::null(), |c| c as *const crate::collision::Col as *const crate::collision::Col<'static>) };
}

/// `ActorShadow_DrawCircle` of an enemy at `pos` with `shadowScale` times its scale over 0.01 in `scale`: the floor is probed like
/// [`queue_circle_shadow_shape`]'s, and nothing is queued without a collision mesh or a floor (`floorPoly` NULL).
pub fn queue_actor_shadow(pos: [i32; 3], scale: i32, alpha: i32) {
    // SAFETY: see `set_shadow_col`.
    let col = unsafe { SHADOW_COL.as_ref() };
    if col.is_none() || scale <= 0 || floor_under(col, pos).is_none() {
        return;
    }
    queue_circle_shadow_shape(col, pos, scale, alpha);
}

/// Link's shadows (`ActorShadow_DrawFeet`). Raised more than 20 units: the circle
/// at a third of the size, fading in with height. Under 200: per foot, one
/// foot-shaped blob for each light of his list that shines from above
/// (`room::shadow_lights`: the point lights in reach, then the two env lights),
/// turned to `atan2(dir.x, dir.z)`, stretched the lower the light, and faded by the
/// light's strength (`colour sum * dir.y * 0.00005`, at most 1); the env lights
/// count only what the point lights leave (`- 8 *` their sum), so a near point light
/// takes over from the sun. `floor` is his own floor probe (`floorHeight`,
/// `floorPoly`); `feet` the two feet's world x, z.
pub fn queue_link_shadow(
    col: Option<&crate::collision::Col>,
    pos: [i32; 3],
    floor: Option<(i32, u16)>,
    feet: [[i32; 2]; 2],
) {
    if !SHADOWS {
        return;
    }
    let Some((fy, poly)) = floor else { return };
    let normal = col.map_or([0, 32767, 0], |c| c.normal(poly));
    let h = pos[1] - fy;
    if h > 20 {
        // `actor.shape.shadowScale * 0.3` is the Kokiri's 18, alpha ramps in.
        let fade = height_fade(h);
        queue_shadow(Shadow {
            kind: ShadowKind::Circle,
            floor: [pos[0], fy, pos[2]],
            normal,
            yaw: 0,
            scale_q8: CIRCLE_SCALE_Q8 * fade / 256,
            stretch_q8: 256,
            alpha: fade * ((h - 20) * 5).min(256) / 256,
        });
    }
    if h >= 200 {
        return;
    }
    // Per foot: `1 - dist / 30` of the alpha and `1 - dist / 70` of the size, the
    // distance clamped to 30 (here the actor's height over the floor).
    let d = h.clamp(0, 30);
    let alpha = 256 - d * 256 / 30;
    // shadowScaleZ (Q8) and shadowScaleX.
    let scale_z = 256 - d * 256 / 70;
    let scale = FOOT_SCALE_Q8 * scale_z / 256;
    let ny = normal[1].max(8192);
    let mut lights = [([0; 3], 0); super::SHADOW_POINT_LIGHTS + 2];
    let (points, n) = super::shadow_lights(pos, &mut lights);
    for f in feet {
        // The floor plane through Link's floor point, at the foot.
        let (dx, dz) = (f[0] - pos[0], f[1] - pos[2]);
        let dy = -((normal[0] * dx + normal[2] * dz) / ny);
        let mut point_sum = 0;
        for (i, &(dir, colour)) in lights[..n].iter().enumerate() {
            if dir[1] <= 0 {
                continue;
            }
            let mut weight = colour * dir[1];
            if i < points {
                point_sum += weight;
            } else {
                weight -= point_sum * 8;
            }
            if weight <= 0 {
                continue;
            }
            // ActorShadow_DrawFoot: alpha * min(1, weight * 0.00005); z stretched by max(1, scaleZ * (4.5 - dir.y * 0.035)).
            queue_shadow(Shadow {
                kind: ShadowKind::Foot,
                floor: [f[0], fy + dy, f[1]],
                normal,
                yaw: fixed::yaw_of(dir[0], dir[2]),
                scale_q8: scale,
                stretch_q8: (scale_z * (4500 - dir[1] * 35) / 1000).max(256),
                alpha: alpha * weight.min(20_000) / 20_000,
            });
        }
    }
}

/// A camera-facing glow: `pos` world units, halo and core radii (units), the
/// colours of each, the pulse scale (Q12).
#[derive(Clone, Copy)]
pub struct Glow {
    pub pos: [i32; 3],
    pub halo_r: i32,
    pub core_r: i32,
    pub halo: (u8, u8, u8),
    pub core: (u8, u8, u8),
    pub pulse_q12: i32,
    /// The animation frame of the wings.
    pub frame: u32,
}

/// Queue Navi at `pos` (units): `inner` (the N64 primitive colour) in the core,
/// `outer` (its environment colour) in the halo, both 0..255; `pulse_q12` is the
/// size scale. The GPU's neutral colour is 128, so they are halved.
pub fn queue_navi(pos: [i32; 3], pulse_q12: i32, inner: (u8, u8, u8), outer: (u8, u8, u8), frame: u32) {
    let half = |c: (u8, u8, u8)| (c.0 / 2, c.1 / 2, c.2 / 2);
    queue_glow(Glow {
        pos,
        halo_r: NAVI_HALO_R,
        core_r: NAVI_CORE_R,
        halo: half(outer),
        core: half(inner),
        pulse_q12,
        frame,
    });
}

/// Queue a Kokiri's fairy (`En_Elf` `FAIRY_KOKIRI`, the same `EnElf_Draw` as Navi's) at `pos` (units) for this frame's [`flush`],
/// colours and `frame` (its wings' pose) as [`queue_navi`]; dropped when [`FAIRY_GLOWS`] are queued already.
pub fn queue_fairy(pos: [i32; 3], pulse_q12: i32, inner: (u8, u8, u8), outer: (u8, u8, u8), frame: u32) {
    let half = |c: (u8, u8, u8)| (c.0 / 2, c.1 / 2, c.2 / 2);
    if let Some(slot) = unsafe { (*core::ptr::addr_of_mut!(FAIRY_QUEUE)).iter_mut().find(|slot| slot.is_none()) } {
        *slot = Some(Glow { pos, halo_r: NAVI_HALO_R, core_r: NAVI_CORE_R, halo: half(outer), core: half(inner), pulse_q12, frame });
    }
}

/// Navi's glow radii (units): the halo behind the white core.
const NAVI_HALO_R: i32 = 14;
const NAVI_CORE_R: i32 = 6;

// ── Queued effects ──────────────────────────────────────────────────────────

/// Link's foot shadows per light, Gohma and her three larvae, and the enemies of a Deku Tree room. Circles take at most
/// `CIRCLE_SHADOWS` of the slots, the rest are for Link's per-light feet.
const MAX_SHADOWS: usize = 14;
const CIRCLE_SHADOWS: usize = 10;
static mut SHADOW_QUEUE: [Option<Shadow>; MAX_SHADOWS] = [None; MAX_SHADOWS];
static mut SHADOW_N: usize = 0;
static mut GLOW_QUEUE: Option<Glow> = None;
/// The villagers' fairies drawn in a frame (the nearest to the camera, `ActorSystem::queue_fairy_glows`); each is six quads.
pub const FAIRY_GLOWS: usize = 4;
static mut FAIRY_QUEUE: [Option<Glow>; FAIRY_GLOWS] = [None; FAIRY_GLOWS];
/// The fairies are drawn by the next [`flush`] (set each frame by the scene that has them; the queue itself lasts from tick to tick).
static mut FAIRIES_SHOWN: bool = false;

/// Empty the fairy queue (the tick that fills it again).
pub fn clear_fairies() {
    unsafe { *core::ptr::addr_of_mut!(FAIRY_QUEUE) = [None; FAIRY_GLOWS] };
}

/// Draw the queued fairies in this frame's [`flush`].
pub fn show_fairies() {
    unsafe { FAIRIES_SHOWN = true };
}

/// Queue a shadow for this frame's [`flush`].
pub fn queue_shadow(s: Shadow) {
    if !SHADOWS {
        return;
    }
    unsafe {
        if SHADOW_N < MAX_SHADOWS {
            SHADOW_QUEUE[SHADOW_N] = Some(s);
            SHADOW_N += 1;
        }
    }
}

/// Queue Navi's glow for this frame's [`flush`].
pub fn queue_glow(g: Glow) {
    if NAVI_GLOW {
        unsafe { GLOW_QUEUE = Some(g) };
    }
}

/// Project and link everything queued, then clear the queues. Loads the
/// camera into the GTE (the skeleton passes leave their own matrices there).
#[inline(never)]
#[optimize(size)]
pub fn flush(cam_r: &Mat3I16, cam_t: [i32; 3], cam_h: u16, healers:&[Option<Glow>;crate::collectible::healing::COUNT]) {
    unsafe { PRIM_COUNT = 0 };
    #[cfg(all(feature = "gatelock", feature = "forestwalk"))]
    if option_env!("OOT_FOREST_HEAL").is_some() { unsafe { OOT_GLINTS[0] = 0; OOT_GLINTS[1] = 0; } }
    let (nshadow, glow) = unsafe { (SHADOW_N, GLOW_QUEUE.take()) };
    unsafe { SHADOW_N = 0; SHADOW_COL = core::ptr::null() };
    if nshadow == 0 && glow.is_none() && unsafe { crate::navi::GLINTS.live == 0 } && healers.iter().all(Option::is_none) && !crate::shield_particles::live() && !crate::hit_mark::live() && !crate::death_fx::live() {
        return;
    }
    scene::load_rotation(cam_r);
    scene::load_translation(Vec3I32::new(cam_t[0], cam_t[1], cam_t[2]));
    scene::set_projection_plane(cam_h);
    let mut i = 0;
    while i < nshadow {
        if let Some(s) = unsafe { SHADOW_QUEUE[i] } {
            draw_shadow(&s);
        }
        i += 1;
    }
    if let Some(g) = glow {
        draw_glow(&g);
    }
    for g in healers.iter().flatten() { draw_glow(g); }
    draw_fairies();
    draw_trail(unsafe { &*core::ptr::addr_of!(crate::navi::TRAIL) });
    draw_sparks();
    draw_hit_marks();
    if crate::death_fx::live() { draw_death_fx(cam_r); }
    // Pickup glitter uses only remaining room packets, after combat.
    let glints = unsafe { &*core::ptr::addr_of!(crate::navi::GLINTS) };
    if glints.live != 0 { draw_trail(&glints.sparks); }
}

/// The death effects ([`crate::death_fx`]), the camera in the GTE: each flame and puff a billboard showing its picture as the hit
/// marks do (two added layers: `prim` over the squared palette, `env` over the middle one), each leaf its tumbling triangle.
/// A puff first takes `prim t` off the frame, so that puffs over each other end at their own colour as the original's blend does
/// (`frame (1 - t) + env (t - t^2) + prim t^2`): the sum is that blend where the frame is black or already the puff's colour.
/// `EffectSsDust_Draw`'s flag 1 lights both colours, the picture's normal being its own up (`gEffDustVtx`: 0, 127, 0).
/// Out of line like [`draw_hit_marks`].
#[inline(never)]
#[optimize(size)]
fn draw_death_fx(cam_r: &Mat3I16) {
    if !unsafe { FX_READY } {
        return;
    }
    let h = unsafe { SOFT_PROJ_H };
    let words = unsafe { &*core::ptr::addr_of!(FX_WORDS) };
    let at = |pos: [i32; 3]| project(Vec3I16::new((pos[0] >> 8) as i16, (pos[1] >> 8) as i16, (pos[2] >> 8) as i16));
    let uv = |u: u8, v: u8| u as u32 | ((v as u32) << 8);
    let layers = |z: i32, page: usize, p: [(i16, i16); 4], uvs: [u32; 4], prim: [u8; 3], env: [u8; 3]| {
        push_pool_uv(z, &words[page][1], p, uvs, (env[0] >> 3, env[1] >> 3, env[2] >> 3));
        push_pool_uv(z, &words[page][0], p, uvs, (prim[0] >> 1, prim[1] >> 1, prim[2] >> 1));
    };
    // `gEffEnemyDeathFlameVtx`: x -15..16, y -31..32 at `rScale / 100`, texel row 0 at the top. Pixels of `n` model units.
    for f in crate::death_fx::flames() {
        let c = at(f.pos);
        let z = c.sz as i32;
        if z < NEAR_Z {
            continue;
        }
        let px = |n: i32| (n * i32::from(f.scale) * h / (100 * z)).clamp(-511, 511) as i16;
        let p = [(c.sx - px(15), c.sy - px(32)), (c.sx + px(16), c.sy - px(32)), (c.sx - px(15), c.sy + px(31)), (c.sx + px(16), c.sy + px(31))];
        let k = f.tex.min(9);
        let (page, uvs) = if k < 8 {
            let (u, v) = (FLAME_U + 16 * (k % 4), FLAME_V + 32 * (k / 4));
            (0, [uv(u, v), uv(u + 15, v), uv(u, v + 31), uv(u + 15, v + 31)])
        } else {
            // Turned: the flame's row is the stored column, its column the stored row.
            let u = TURNED_U + 32 * (k - 8);
            (1, [uv(u, ROW_V), uv(u, ROW_V + 15), uv(u + 31, ROW_V), uv(u + 31, ROW_V + 15)])
        };
        layers(z, page, p, uvs, f.prim, f.env);
    }
    // `gEffDustVtx`: x and y -19..20 at `rScale * 0.0025`, texel row 0 at the bottom; the kept rows 1..15 start 2.5 units up.
    let cover = unsafe { &*core::ptr::addr_of!(PUFF_COVER_WORDS) };
    // The camera's y axis points down the screen.
    let light = super::light_of(cam_r.m[1].map(|v| -i32::from(v)));
    for d in crate::death_fx::puffs() {
        let c = at(d.pos);
        let z = c.sz as i32;
        if z < NEAR_Z {
            continue;
        }
        let px = |tenths: i32| (tenths * i32::from(d.scale) * h / (4000 * z)).clamp(-511, 511) as i16;
        let p = [(c.sx - px(190), c.sy - px(200)), (c.sx + px(200), c.sy - px(200)), (c.sx - px(190), c.sy + px(166)), (c.sx + px(200), c.sy + px(166))];
        let u = 16 * d.tex.min(7);
        let lit = |c: [u8; 3]| if d.flags & 1 == 0 { c } else { core::array::from_fn(|i| ((u32::from(c[i]) * u32::from(light[i])) >> 8) as u8) };
        let (prim, env) = (lit(d.prim), lit(d.env));
        let uvs = [uv(u, PUFF_V + 14), uv(u + 15, PUFF_V + 14), uv(u, PUFF_V), uv(u + 15, PUFF_V)];
        layers(z, 0, p, uvs, prim, env);
        // Linked last, drawn first.
        push_pool_uv(z, cover, p, uvs, (prim[0] >> 1, prim[1] >> 1, prim[2] >> 1));
    }
    // `gEffFragments1Vtx`: (346, 0, 200), (0, 0, -400), (-346, 0, 200) at `rScale / 1000`, turned by `rPitch` about x, then `rYaw`
    // about y; texels clamped to the leaf (s, t: (19.1, 16), (8, -3.2), (-3.1, 16)).
    let leaf = unsafe { &*core::ptr::addr_of!(LEAF_WORDS) };
    for l in crate::death_fx::leaves() {
        let (sp, cp) = (fixed::sin(crate::death_fx::binang(l.pitch)), fixed::cos(crate::death_fx::binang(l.pitch)));
        let (sy, cy) = (fixed::sin(crate::death_fx::binang(l.yaw)), fixed::cos(crate::death_fx::binang(l.yaw)));
        let s = i32::from(l.scale);
        let corner = |x: i32, mz: i32| {
            // Q8 offsets: model units times the scale (thousandths), RotX then RotY (Q12).
            let (x, mz) = (x * s * 256 / 1000, mz * s * 256 / 1000);
            let (y1, z1) = (-(mz * sp) >> 12, (mz * cp) >> 12);
            let (x2, z2) = ((x * cy + z1 * sy) >> 12, (z1 * cy - x * sy) >> 12);
            at([l.pos[0] + x2, l.pos[1] + y1, l.pos[2] + z2])
        };
        let (a, b, d) = (corner(346, 200), corner(0, -400), corner(-346, 200));
        let z = (a.sz as i32 + b.sz as i32 + d.sz as i32) / 3;
        if (a.sz.min(b.sz).min(d.sz) as i32) < NEAR_Z {
            continue;
        }
        let p = [(a.sx, a.sy), (b.sx, b.sy), (d.sx, d.sy), (d.sx, d.sy)];
        push_pool_uv(z, leaf, p, [uv(15, ROW_V + 15), uv(8, ROW_V), uv(0, ROW_V + 15), uv(0, ROW_V + 15)], (128, 128, 128));
    }
}

/// The hit marks ([`crate::hit_mark`]), the camera in the GTE: `EffectSsHitMark_Draw`'s billboard, `gEffHitMarkVtx` at scale 3 around
/// the hit point (y up: its top edge is the picture's first row), showing the mark's picture twice ([`init_hit_marks`]: the `prim` and
/// the `env` layer). Out of line like [`draw_sparks`].
#[inline(never)]
#[optimize(size)]
fn draw_hit_marks() {
    if !unsafe { HIT_READY } {
        return;
    }
    let h = unsafe { SOFT_PROJ_H };
    crate::hit_mark::each(|pos, kind, tex, prim, env| {
        let p = project(Vec3I16::new(pos[0] as i16, pos[1] as i16, pos[2] as i16));
        let z = p.sz as i32;
        if z < NEAR_Z {
            return;
        }
        let (near, far, at, u, v, side) = if kind == crate::hit_mark::Kind::Burst {
            let [near, far] = crate::hit_mark::BURST_EDGES;
            (near, far, z.min(crate::hit_mark::BURST_FAR), BURST_AT.0 + tex * BURST_SIDE, BURST_AT.1, BURST_SIDE)
        } else {
            (crate::hit_mark::NEAR_EDGE, crate::hit_mark::FAR_EDGE, z, tex * HIT_SIDE, HIT_V[usize::from(kind == crate::hit_mark::Kind::Dust)], HIT_SIDE)
        };
        let near = (near * h / at).clamp(1, 511) as i16;
        let far = (far * h / at).clamp(1, 511) as i16;
        let (l, r, t, b) = (p.sx - near, p.sx + far, p.sy - far, p.sy + near);
        let quad = [(l, t), (r, t), (l, b), (r, b)];
        let block = Block { u, v, w: side, h: side };
        // The GPU's neutral tint is 128: `prim` halved is the colour itself; `env` over 8 is a quarter of it.
        let words = unsafe { &*core::ptr::addr_of!(HIT_WORDS) };
        push_pool_quad(z, &words[1], quad, block, (env[0] >> 3, env[1] >> 3, env[2] >> 3));
        push_pool_quad(z, &words[0], quad, block, (prim[0] >> 1, prim[1] >> 1, prim[2] >> 1));
    });
}

/// The shield sparks ([`crate::shield_particles`]), the camera in the GTE: each streak a soft additive quad of the glow image from its
/// tail to its head, `STREAK_WIDTH` world units thick (the original's 64 unit quad at scale 0.02). Out of line like [`draw_fairies`].
#[inline(never)]
#[optimize(size)]
fn draw_sparks() {
    /// 1.28 units, Q8.
    const STREAK_WIDTH: i32 = 328;
    let h = unsafe { SOFT_PROJ_H };
    crate::shield_particles::streaks(|tail, head, rgb| {
        let at = |p: [i32; 3]| project(Vec3I16::new(p[0] as i16, p[1] as i16, p[2] as i16));
        let (a, b) = (at(tail), at(head));
        let z = (a.sz as i32).min(b.sz as i32);
        if z < NEAR_Z {
            return;
        }
        let (dx, dy) = ((b.sx - a.sx) as i32, (b.sy - a.sy) as i32);
        // The streak's length on screen, within a quarter: |d| ~ max + min / 2.
        let (ax, ay) = (dx.abs(), dy.abs());
        let len = (ax.max(ay) + ax.min(ay) / 2).max(1);
        let half = (STREAK_WIDTH * h / (2 * 256 * z.max(1))).max(1);
        // The edge's normal, `half` long; a streak end-on stays a round dot.
        let (nx, ny) = if ax.max(ay) == 0 { (half, 0) } else { (-dy * half / len, dx * half / len) };
        let corner = |p: &scene::Projected, sign: i32| ((p.sx as i32 + sign * nx) as i16, (p.sy as i32 + sign * ny) as i16);
        push_glow_quad(z, [corner(&a, 1), corner(&b, 1), corner(&a, -1), corner(&b, -1)], rgb);
    });
}

static mut SPARKLE_READY: bool = false;

/// Last frame's accepted fairy and pickup quads and cumulative packet refusals.
#[cfg(all(feature = "gatelock", feature = "forestwalk"))]
#[no_mangle]
pub static mut OOT_GLINTS: [u32; 3] = [0; 3];

/// The ROM's gEffSparklesVtx is a 28-unit square, scaled by 1000/10000.
/// Rotate the billboard in its own plane and use the existing additive CLUT.
#[inline(never)]
#[optimize(size)]
fn draw_trail(sparks: &[crate::navi::Spark]) {
    // SAFETY: the update pass finished before the camera was loaded.
    if !unsafe { SPARKLE_READY } { return; }
    for spark in sparks {
        if spark.remaining == 0 { continue; }
        let [x,y,z] = spark.pos.map(|v| (v >> 8) as i16);
        let point = project(Vec3I16::new(x,y,z));
        let depth = i32::from(point.sz);
        if depth < NEAR_Z { continue; }
        let radius = unsafe { SOFT_PROJ_H } * 14 / depth;
        let axis = |v: i32| (((v * radius) / 10 + 2048) >> 12) as i16;
        let a = axis(fixed::cos(spark.yaw) - fixed::sin(spark.yaw));
        let b = axis(fixed::sin(spark.yaw) + fixed::cos(spark.yaw));
        if a == 0 && b == 0 { continue; }
        let (x,y) = (point.sx, point.sy);
        let quad = [(x-b,y-a),(x+a,y-b),(x-a,y+b),(x+b,y+a)];
        let alpha = 200 + (55 * u32::from(spark.remaining-1) >> if spark.life == 32 { 5 } else { 4 });
        let [r,g,b] = spark.color.map(|c| (u32::from(c)*alpha >> 9) as u8);
        #[cfg(all(feature = "gatelock", feature = "forestwalk"))]
        let before = unsafe { super::PRIM_COUNT.tex };
        push_pool_quad(depth, unsafe { &GLOW_WORDS }, quad, Block {u:112,v:TEX_V,w:16,h:16}, (r,g,b));
        #[cfg(all(feature = "gatelock", feature = "forestwalk"))]
        if option_env!("OOT_FOREST_HEAL").is_some() && sparks.len() != 17 {
            unsafe {
                let kind = if before == super::PRIM_COUNT.tex { 2 } else { usize::from(spark.color[2] == 127) };
                OOT_GLINTS[kind] += 1;
            }
        }
    }
}

/// The queued fairies, when this frame shows them ([`show_fairies`]); the camera is in the GTE. Out of line, so the images that
/// inline [`flush`] carry only the call.
#[inline(never)]
fn draw_fairies() {
    if unsafe { core::mem::replace(&mut *core::ptr::addr_of_mut!(FAIRIES_SHOWN), false) } {
        for g in unsafe { (*core::ptr::addr_of!(FAIRY_QUEUE)).iter().flatten() } {
            draw_glow(g);
        }
    }
}

/// Project an effect's point, the camera in the GTE. Nearer than H/2 RTPS's divide saturates and pulls the point toward the
/// screen centre (a cutscene's long lens put the farewell's shadows across Saria's hands), and past 1023 pixels SXY saturates:
/// such a point is projected from view space, as the room's vertices are. Out of line: one copy for the four effects.
#[inline(never)]
fn project(v: Vec3I16) -> scene::Projected {
    let mut p = scene::project_vertex(v);
    if !super::gte_usable(&p) && p.sz as i32 >= NEAR_Z {
        let w = scene::transform_vertex(v);
        let (x, y) = super::project_view([w.x, w.y, w.z]);
        p.sx = x.clamp(-1024, 1023) as i16;
        p.sy = y.clamp(-1024, 1023) as i16;
    }
    p
}

fn draw_shadow(s: &Shadow) {
    let (block, xs, zs, words) = match s.kind {
        ShadowKind::Circle => (CIRCLE, CIRCLE_X, CIRCLE_Z, unsafe { &SHADOW_WORDS }),
        ShadowKind::Foot => (FOOT, FOOT_X, FOOT_Z, unsafe { &FOOT_WORDS }),
    };
    let (sy, cy) = (fixed::sin(s.yaw), fixed::cos(s.yaw));
    let ny = s.normal[1].max(8192);
    // Model (x right, z forward, half units) -> world offset: scale, then the
    // Q12 rotation about Y.
    let corner = |mx: i32, mz: i32| {
        let (lx, lz) = ((mx * s.scale_q8) >> 9, (((mz * s.scale_q8) >> 9) * s.stretch_q8) >> 8);
        let (dx, dz) = ((lx * cy + lz * sy) >> 12, (lz * cy - lx * sy) >> 12);
        // Stay on the floor plane (`n . d = 0`), one unit up so it clears it.
        let dy = -((s.normal[0] * dx + s.normal[2] * dz) / ny) + 1;
        project(Vec3I16::new((s.floor[0] + dx) as i16, (s.floor[1] + dy) as i16, (s.floor[2] + dz) as i16))
    };
    let p = [corner(xs.0, zs.0), corner(xs.1, zs.0), corner(xs.0, zs.1), corner(xs.1, zs.1)];
    let mut zmin = i32::MAX;
    let mut k = 0;
    while k < 4 {
        let z = p[k].sz as i32;
        if z < NEAR_Z {
            return;
        }
        zmin = zmin.min(z);
        k += 1;
    }
    // `G_RM_FOG_SHADE_A` blends the black shadow colour toward the fog colour by the
    // fog factor before it covers the floor, so the core keeps `fog * f` of light: the
    // subtraction is scaled by `1 - f` (the fog colour stands in for the floor's).
    let a = (s.alpha.clamp(0, 256) * (256 - super::fog_f(zmin)) / 512) as u8;
    push_quad(
        zmin - 1,
        words,
        [(p[0].sx, p[0].sy), (p[1].sx, p[1].sy), (p[2].sx, p[2].sy), (p[3].sx, p[3].sy)],
        block,
        (a, a, a),
    );
}

fn draw_glow(g: &Glow) {
    let c = project(Vec3I16::new(g.pos[0] as i16, g.pos[1] as i16, g.pos[2] as i16));
    let z = c.sz as i32;
    if z < NEAR_Z {
        return;
    }
    let h = unsafe { SOFT_PROJ_H };
    // Pixels per world unit, Q8, with the glow's pulse (`EnElf` scales her body by 1 +- 10% with her timer).
    let scale_q8 = ((h * 256 / z) * g.pulse_q12) >> 12;
    if !unsafe { NAVI_READY } {
        // No effect images (a build without them): the procedural glow alone.
        let layer = |r_units: i32, rgb: (u8, u8, u8), dz: i32| {
            let r = ((r_units * g.pulse_q12 >> 12) * h / z) as i16;
            if r < 1 {
                return;
            }
            let (x0, y0, x1, y1) = (c.sx - r, c.sy - r, c.sx + r, c.sy + r);
            push_quad(z + dz, unsafe { &GLOW_WORDS }, [(x0, y0), (x1, y0), (x0, y1), (x1, y1)], Block { u: GLOW_U, v: TEX_V, w: 32, h: 32 }, rgb);
        };
        layer(g.halo_r, g.halo, 1);
        layer(g.core_r, g.core, 0);
        return;
    }
    let (halo, core) = (g.halo, g.core);
    navi_quads(c.sx, c.sy, scale_q8, g.frame << 12, 4096, &NAVI_FLAT_AXES, 255, (core.0 * 2, core.1 * 2, core.2 * 2), (halo.0 * 2, halo.1 * 2, halo.2 * 2), |dz, p, b, rgb| {
        push_quad(z + dz, unsafe { &GLOW_WORDS }, p, b, rgb);
    });
}
