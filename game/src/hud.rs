//! 2D HUD / menu sprites: Link's heart life meter, the A / B / C buttons, the
//! message textbox background and the file-select header.
//!
//! Uploads extracted OSPR sprites (4-bit red/white-tinted icons; see
//! `tools/oot-extract/src/hud.rs`) into a free VRAM corner and draws them as
//! textured quads. The heart meter is faithful to OoT's `z_lifemeter.c` (size,
//! position and the beating heart; child Link's 3 starting hearts, `z_sram.c`
//! `healthCapacity 0x30`). The header
//! is the real `gFileSelPleaseSelectAFileENGTex` prompt.
//!
//! Both sprites share one VRAM texture page. PS1 texture pages may only sit at
//! Y=0 or Y=256 (the tpage Y is a single bit), so the two icons live in the Y=0
//! page at different in-page V offsets (the heart at v=0, the header at v=32),
//! addressed by their texture windows -- the same offset model `title.rs` uses.


use psx_gpu::material::{BlendMode, TextureMaterial, TextureWindow};
use psx_gpu::{self as gpu};
use psx_vram::{Clut, TextureDepth, TexturePage, VramRect};

use crate::vram_map;
use crate::c_items::CItem;

// Free VRAM corner: room textures end at X 960 (five 128-px pages from 320), so
// X 960..1023 is free at every Y. Both sprites use the X 960 page at tpage Y=0;
// the font atlas is the X 960 page at Y=256.
const PAGE_X: u16 = 960;
const PAGE_Y: u16 = 0;
/// Heart in-page V offset (top of the page); header below it.
const HEART_V: u8 = 0;
const HEADER_V: u8 = 32;
const HEART_CLUT_X: u16 = 992;
const HEART_CLUT_Y: u16 = 0;
/// The header's 16-entry CLUT cell. It must not be the font's (960, 511): the font ramp has STP set so its glyph
/// passes blend, and the header's ramp has none, so sharing the cell drew every glyph pass opaque.
const HEADER_CLUT_X: u16 = 992;
const HEADER_CLUT_Y: u16 = 510;
/// Title moon (64x64) -- title-only, so it shares the X 960 page below the heart/
/// header rows (Y 64..127), clear of the font atlas at Y 256. Its own 16-entry CLUT.
const MOON_V: u8 = 64;
const MOON_CLUT_X: u16 = 992;
const MOON_CLUT_Y: u16 = 2;


// ── HUD layout (z_lifemeter.c Health_DrawMeter) ──
// Hearts are centred at (30 + 10 * i, 26); ten to a row, then 10 px down. A full
// heart is a 16x16 texture drawn at 0.68 scale (half length 8 * 0.68); the one
// heart at `heartIndex == fullHeartCount` is a quad of half length
// 8 * (1 - 0.32 * pulse) instead, with pulse = oscillator / 10.
const HEART_CX: i32 = 30;
const HEART_CY: i32 = 26;
const HEART_STEP: i32 = 10;
const HEARTS_PER_ROW: i32 = 10;
/// Half length of a resting heart and of the beating one, in Q8 pixels
/// (8 * 0.68 and 8).
const HEART_HALF_Q8: i32 = 1393;
const BEAT_HALF_Q8: i32 = 2048;
/// Shrink per oscillator step (8 * 0.032 px), Q8.
const BEAT_SHRINK_Q8: i32 = 66;
/// The beating quad is centred half a pixel above the row (`94.5` in the
/// decomp's centred overlay space is y = 25.5).
const BEAT_CY_Q8: i32 = 25 * 256 + 128;

#[derive(Clone, Copy)]
struct Sprite {
    material: TextureMaterial,
    w: u8,
    h: u8,
    u_off: u8,
    v_off: u8,
    valid: bool,
}

const EMPTY: Sprite = Sprite {
    material: TextureMaterial::new(0, 0),
    w: 0,
    h: 0,
    u_off: 0,
    v_off: 0,
    valid: false,
};

static mut HEART: Sprite = EMPTY;
static mut HEART_PARTS:[Sprite;4]=[EMPTY;4];
static mut RUPEE_ICON: Sprite = EMPTY;
static mut DIGITS: Sprite = EMPTY;
// Rupee counter sprites live in the HUD page (X 960, free of room textures):
// the icon at u 16..31 on the heart's rows 0..15, the 128-wide digit strip on
// rows 16..31. The strip's u 128..255 maps to VRAM X 992..1023, which is the
// column the sprite CLUTs sit in (heart row 0, moon 2, rupee 4, digits 6), so
// it must not share rows 0..7 with them.
const RUPEE_ICON_U: u8 = 16;
const RUPEE_ICON_V: u8 = 0;
const DIGITS_U: u8 = 128;
const DIGITS_V: u8 = 16;
const RUPEE_CLUT_X: u16 = 992;
const RUPEE_CLUT_Y: u16 = 4;
const DIGITS_CLUT_X: u16 = 992;
const DIGITS_CLUT_Y: u16 = 6;
/// z_parameter.c Interface_Draw: the rupee icon at (26, 206) 16x16, the count
/// digits 8x16 from x = 42 stepping 8, on y = 206; the child wallet shows two
/// digits (`rupeeDigitsFirst[0] = 1`, `rupeeDigitsCount[0] = 2`).
const RUPEE_ICON_X: i16 = 26;
const RUPEE_Y: i16 = 206;
const RUPEE_DIGITS_X: i16 = 42;
static mut HEADER: Sprite = EMPTY;
static mut MOON: Sprite = EMPTY;

/// Parse an OSPR blob and upload it into the X 960 / Y 0 texture page at in-page
/// offset `(0, v_off)`, with the CLUT at `(clut_x, clut_y)`. 4-bit (4 texels per
/// VRAM halfword); follows the `title.rs` texture-window offset model.
fn upload_sprite(blob: &[u8], v_off: u8, clut_x: u16, clut_y: u16) -> Sprite {
    upload_sprite_at(blob, 0, v_off, clut_x, clut_y, 0, 0, BlendMode::Opaque)
}

/// General sprite upload: place the OSPR's (power-of-two) bitmap at in-page texel
/// offset `(u_off, v_off)` in the X 960 page, CLUT at `(clut_x, clut_y)`, with the
/// given blend mode. `draw_w/draw_h` override the drawn size (0 = use the OSPR's
/// own dims) -- used for padded sprites where the real art is smaller than the
/// power-of-two texture window (controls 144 in a 256 window, highlight 72x24 in
/// 128x32).
#[optimize(size)]
fn upload_sprite_at(
    blob: &[u8],
    u_off: u8,
    v_off: u8,
    clut_x: u16,
    clut_y: u16,
    draw_w: u8,
    draw_h: u8,
    blend: BlendMode,
) -> Sprite {
    if blob.len() < 16 || &blob[0..4] != b"OSPR" {
        return EMPTY;
    }
    let u16_at = |o: usize| psx_math::le::read_u16(blob, o);
    let w = u16_at(6); // power-of-two texture-window width
    let h = u16_at(8);
    let num_clut = u16_at(12) as usize;
    if w == 0 || h == 0 || !w.is_power_of_two() || !h.is_power_of_two() {
        return EMPTY;
    }

    let pix_off = 16;
    let pix_len = (w as usize * h as usize) / 2; // 4-bit
    let Some(pixels) = blob.get(pix_off..pix_off + pix_len) else {
        return EMPTY;
    };
    let Some(clut_bytes) = blob.get(pix_off + pix_len..pix_off + pix_len + num_clut * 2) else {
        return EMPTY;
    };

    let tpage = TexturePage::new(PAGE_X, PAGE_Y, TextureDepth::Bit4);
    vram_map::put(
        vram_map::HUD,
        VramRect::new(PAGE_X + u_off as u16 / 4, PAGE_Y + v_off as u16, w / 4, h),
        pixels,
    );
    let clut = Clut::new(clut_x, clut_y);
    vram_map::put(
        if clut_y >= 507 { vram_map::HUD_CLUTS } else { vram_map::HUD },
        VramRect::new(clut_x, clut_y, num_clut as u16, 1),
        clut_bytes,
    );

    let window = TextureWindow::power_of_two_tile(u_off, v_off, w as u8, h as u8);
    let material = TextureMaterial::new(clut.uv_word(), tpage.uv_word(0))
        .with_texture_window(window)
        .with_blend_mode(blend);
    let dw = if draw_w == 0 { w as u8 } else { draw_w };
    let dh = if draw_h == 0 { h as u8 } else { draw_h };
    Sprite {
        material,
        w: dw,
        h: dh,
        u_off,
        v_off,
        valid: true,
    }
}

// ── File-select sprites (ovl_file_choose) ──────────────────────────────────
// Buttons stack at u=0 in the X 960 page below the moon (v128+, 16 tall each);
// the wide selection highlight sits at u=128 (clear of the 64-wide buttons);
// the 128-wide controls strip gets its own row. CLUTs go in the X>=960 corner of
// the LATE rows of the room CLUT band (Y 508..510): the room CLUT allocator fills
// row-major from Y496 and never reaches these rows (the font safely sits at
// 960,511), so they stay free even with the field scene resident under the menu.
pub const FS_FILE1: usize = 0;
pub const FS_COPY: usize = 3;
pub const FS_ERASE: usize = 4;
pub const FS_OPTIONS: usize = 5;
pub const FS_CONTROLS: usize = 6;
pub const FS_HIGHLIGHT: usize = 7;
// (u_off, v_off, clut_x, clut_y, draw_w, draw_h, additive)
const FS_LAYOUT: [(u8, u8, u16, u16, u8, u8, bool); 8] = [
    (0, 128, 960, 508, 0, 0, false),    // file1
    (0, 144, 976, 508, 0, 0, false),    // file2
    (0, 160, 992, 508, 0, 0, false),    // file3
    (0, 176, 960, 509, 0, 0, false),    // copy
    (0, 192, 976, 509, 0, 0, false),    // erase
    (0, 208, 992, 509, 0, 0, false),    // options
    (0, 224, 960, 510, 0, 0, false),    // controls (144 art downscaled to a 128 window)
    (128, 128, 976, 510, 72, 24, true), // highlight (72x24 art in 128x32, additive)
];
static mut FILESEL: [Sprite; 8] = [EMPTY; 8];

/// Upload all 8 file-select sprites (call once before the menu). `blobs` order
/// matches `FS_*`: file1, file2, file3, copy, erase, options, controls, highlight.
pub fn init_filesel(blobs: &[&[u8]; 8]) {
    for (i, b) in blobs.iter().enumerate() {
        let (u, v, cx, cy, dw, dh, add) = FS_LAYOUT[i];
        let blend = if add {
            BlendMode::Add
        } else {
            BlendMode::Opaque
        };
        unsafe { FILESEL[i] = upload_sprite_at(b, u, v, cx, cy, dw, dh, blend) };
    }
}

/// Draw file-select sprite `i` (FS_*) at `(x, y)`, scaled to `w`x`h`.
pub fn draw_filesel(i: usize, x: i16, y: i16, w: i16, h: i16) {
    let s = unsafe { FILESEL[i] };
    if s.valid {
        draw(&s, x, y, w, h);
    }
}

/// Native drawn width/height of file-select sprite `i` (for 1:1 placement).
pub fn filesel_size(i: usize) -> (i16, i16) {
    let s = unsafe { FILESEL[i] };
    (s.w as i16, s.h as i16)
}

/// Draw file-select sprite `i` at `(x,y)` scaled to `w`x`h`, modulating the texel
/// by `tint` (output = texel * tint / 128; (128,128,128) = unmodulated). Used to
/// pulse the additive selection highlight.
// Only the file select draws it: inlined into its title-bank code, nothing resident.
#[inline(always)]
pub fn draw_filesel_modulated(i: usize, x: i16, y: i16, w: i16, h: i16, tint: (u8, u8, u8)) {
    let s = unsafe { FILESEL[i] };
    if !s.valid {
        return;
    }
    let u0 = s.u_off;
    let v0 = s.v_off;
    let u1 = u0.wrapping_add(s.w.saturating_sub(1));
    let v1 = v0.wrapping_add(s.h.saturating_sub(1));
    let verts = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)];
    let uvs = [(u0, v0), (u1, v0), (u0, v1), (u1, v1)];
    gpu::draw_quad_textured_gouraud_material(verts, uvs, [tint; 4], s.material);
}

/// Upload the heart sprite (call once at gameplay start).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub fn init(blob: &[u8]) {
    unsafe { HEART = upload_sprite(blob, HEART_V, HEART_CLUT_X, HEART_CLUT_Y) };
}

/// Upload original partial shapes into free HUD texels32..95 on row0;
/// rupee occupies16..31, full heart0..15, CLUT physicalX992 is unchanged.
#[optimize(size)]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")] // boot bank: boot_assets::gameplay_init
pub fn init_health_parts(blob:&[u8],full:&[u8])->bool{
    let Some(parts)=crate::health_meter::parts(blob)else{return false;};
    if full.len()!=176||parts.iter().any(|part|part[144..176]!=full[144..176]){return false;}
    unsafe{for i in 0..4{HEART_PARTS[i]=upload_sprite_at(parts[i],32+i as u8*16,0,HEART_CLUT_X,HEART_CLUT_Y,0,0,BlendMode::Opaque);}
        HEART_PARTS.iter().all(|part|part.valid)}
}

/// Upload the rupee counter icon + digit strip (call once before gameplay).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub fn init_rupee(icon: &[u8], digits: &[u8]) {
    unsafe {
        RUPEE_ICON = upload_sprite_at(icon, RUPEE_ICON_U, RUPEE_ICON_V, RUPEE_CLUT_X, RUPEE_CLUT_Y, 0, 0, BlendMode::Opaque);
        DIGITS = upload_sprite_at(digits, DIGITS_U, DIGITS_V, DIGITS_CLUT_X, DIGITS_CLUT_Y, 0, 0, BlendMode::Opaque);
    }
}

/// Rows above this hold everything [`draw_health`] and [`draw_buttons`] draw (two rows of hearts end by row 45, the
/// C-down button and its ammo digits by row 60).
pub const TOP_HUD_BOTTOM: i16 = 64;

/// The screen rectangle [`draw_rupees`] draws in: x0, y0, x1, y1 (exclusive).
pub const RUPEES_RECT: (i16, i16, i16, i16) = (RUPEE_ICON_X, RUPEE_Y, RUPEE_DIGITS_X + 16, RUPEE_Y + 16);

/// The screen rectangle the text box [`draw_textbox`] would darken (its cross's outline: x0, y0, x1, y1, exclusive), if
/// it darkens.
pub fn textbox_darken_bounds(kind: u8, x: i16, y: i16, age: u32) -> Option<(i16, i16, i16, i16)> {
    textbox_darken(kind, x, y, age)?;
    let g = box_geometry(x, y, age);
    Some((g.x0, g.ya, g.xe, g.yb))
}

/// Draw the rupee counter (child wallet: two digits). Inlined into the HUD image's two call sites: drawing the minimap
/// after it once moved the counter out of line into resident text (952 B).
#[inline(always)]
pub fn draw_rupees(count: u16) {
    let icon = unsafe { RUPEE_ICON };
    let digits = unsafe { DIGITS };
    if !icon.valid || !digits.valid {
        return;
    }
    draw(&icon, RUPEE_ICON_X, RUPEE_Y, 16, 16);
    let n = count.min(99);
    let glyphs = [(n / 10) as u8, (n % 10) as u8];
    // z_parameter.c Interface_Draw: the digits' primitive colour is green with a full wallet (99 for the child's), white otherwise and grey at zero.
    let rgb: (u16, u16, u16) = if n == 99 { (120, 255, 0) } else if n != 0 { (255, 255, 255) } else { (100, 100, 100) };
    let t = ((rgb.0 * 128 / 255) as u8, (rgb.1 * 128 / 255) as u8, (rgb.2 * 128 / 255) as u8);
    for (i, g) in glyphs.iter().enumerate() {
        let x = RUPEE_DIGITS_X + 8 * i as i16;
        let u0 = digits.u_off.wrapping_add(*g * 8);
        let v0 = digits.v_off;
        let (u1, v1) = (u0.wrapping_add(7), v0.wrapping_add(15));
        gpu::draw_quad_textured_gouraud_material([(x, RUPEE_Y), (x + 8, RUPEE_Y), (x, RUPEE_Y + 16), (x + 8, RUPEE_Y + 16)],
            [(u0, v0), (u1, v0), (u0, v1), (u1, v1)], [t; 4], digits.material);
    }
}

/// Upload the file-select header sprite (call once before the menu).
pub fn init_menu_header(blob: &[u8]) {
    unsafe { HEADER = upload_sprite(blob, HEADER_V, HEADER_CLUT_X, HEADER_CLUT_Y) };
}

/// Upload the title moon sprite (call once before the title fly-through).
pub fn init_moon(blob: &[u8]) {
    unsafe { MOON = upload_sprite(blob, MOON_V, MOON_CLUT_X, MOON_CLUT_Y) };
    // The N64 draws the moon semi-transparent (prim alpha from the sun height).
    // PS1 semi-transparency is per texel via the CLUT's STP bit, so re-upload
    // the 16-entry CLUT with STP set on every visible shade (entry 0 stays the
    // transparent rim).
    if blob.len() >= 16 + 64 * 64 / 2 + 32 {
        let mut clut = [0u8; 32];
        clut.copy_from_slice(&blob[16 + 64 * 64 / 2..16 + 64 * 64 / 2 + 32]);
        for k in 1..16 {
            clut[k * 2 + 1] |= 0x80;
        }
        vram_map::put(vram_map::HUD, VramRect::new(MOON_CLUT_X, MOON_CLUT_Y, 16, 1), &clut);
    }
}

/// Draw the moon 50/50 blended over the sky (`BlendMode::Average`, the PS1's
/// fixed semi-transparency), modulated by `tint` (128 = neutral).
pub fn draw_moon_sprite_blended(x: i16, y: i16, w: i16, h: i16, tint: (u8, u8, u8)) {
    let s = unsafe { MOON };
    if !s.valid {
        return;
    }
    let u0 = s.u_off;
    let v0 = s.v_off;
    let u1 = u0.wrapping_add(s.w.saturating_sub(1));
    let v1 = v0.wrapping_add(s.h.saturating_sub(1));
    let verts = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)];
    let uvs = [(u0, v0), (u1, v0), (u0, v1), (u1, v1)];
    let mat = s.material.with_blend_mode(BlendMode::Average);
    gpu::draw_quad_textured_gouraud_material(verts, uvs, [tint; 4], mat);
}

/// `Health_UpdateBeatingHeart`'s oscillator at game tick `tick`: it counts up
/// from 0 to 10 and back down to 0, one step per tick (period 20).
pub fn beat_oscillator(tick: u32) -> i32 {
    let t = (tick % 20) as i32;
    if t <= 10 {
        t
    } else {
        20 - t
    }
}

/// Actual saved health/capacity selects the original native empty/partial glyph. Inlined into the HUD image and the pause
/// image (`draw_paused`): an outlined copy would be resident.
#[inline(always)]
pub fn draw_health(health:u16,capacity:u16,osc:i32){
    let health=health.min(capacity);let hearts=(capacity/16).min(20)as u8;
    let s = unsafe { HEART };
    if !s.valid {
        return;
    }
    let beating = crate::health_meter::beating(health);
    let mut i = 0i32;
    while i < hearts as i32 {
        let row = i / HEARTS_PER_ROW;
        let col = i % HEARTS_PER_ROW;
        let cx = (HEART_CX + HEART_STEP * col) * 256;
        let (cy, half) = if i == beating {
            (BEAT_CY_Q8 + row * HEART_STEP * 256, BEAT_HALF_Q8 - BEAT_SHRINK_Q8 * osc)
        } else {
            ((HEART_CY + row * HEART_STEP) * 256, HEART_HALF_Q8)
        };
        let x0 = ((cx - half + 128) >> 8) as i16;
        let x1 = ((cx + half + 128) >> 8) as i16;
        let y0 = ((cy - half + 128) >> 8) as i16;
        let y1 = ((cy + half + 128) >> 8) as i16;
        let kind=crate::health_meter::glyph(i,health);
        let sprite=unsafe{if kind==4{HEART}else{HEART_PARTS[kind]}};
        if sprite.valid{let u=sprite.u_off;let v=sprite.v_off;
            gpu::draw_quad_textured_material([(x0,y0),(x1,y0),(x0,y1),(x1,y1)],[(u,v),(u+15,v),(u,v+15),(u+15,v+15)],sprite.material);}
        i += 1;
    }
}

/// Draw the file-select header at `(x, y)` scaled to `w`x`h`. No-op if unloaded.
// Only the file select draws it: inlined into its title-bank code, nothing resident.
#[inline(always)]
pub fn draw_menu_header(x: i16, y: i16, w: i16, h: i16) {
    let s = unsafe { HEADER };
    if s.valid {
        draw(&s, x, y, w, h);
    }
}

fn draw(s: &Sprite, x: i16, y: i16, w: i16, h: i16) {
    let u0 = s.u_off;
    let v0 = s.v_off;
    let u1 = u0.wrapping_add(s.w.saturating_sub(1));
    let v1 = v0.wrapping_add(s.h.saturating_sub(1));
    let verts = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)];
    let uvs = [(u0, v0), (u1, v0), (u0, v1), (u1, v1)];
    gpu::draw_quad_textured_material(verts, uvs, s.material);
}

// ── A / B / C buttons and the A-button action label (z_parameter.c) ─────────
//
// One 128x96 grey-ramp atlas (OSPR from `--hud-buttons`) in the free rows of
// the font's texture page (X 960, Y 256: the font atlas takes page rows 0..127,
// the CLUT band starts at Y 496): page rows 128..223, u 0..127. Each button is
// tinted with the N64's primitive colour through the vertex colour.

/// Page (X 960, Y 256) rows used by the button atlas and the textbox.
const UI_PAGE_X: u16 = 960;
const UI_PAGE_Y: u16 = 256;
const BTN_V: u8 = 128;
/// CLUT slots in the last rows of the CLUT band, clear of the font (960,511) and
/// the file-select CLUTs (960..1007, 508..510): the labels' ramp, the controller prompts' palette (the SDK's, STP on its
/// drawn entries for a disabled button's blend), textbox black (STP), textbox wood. (992, 507) is free.
const BTN_CLUT: (u16, u16) = (976, 511);
const PAD_CLUT: (u16, u16) = (992, 511);
const BOX_CLUT_BLACK: (u16, u16) = (1008, 511);
const BOX_CLUT_WOOD: (u16, u16) = (1008, 510);

/// The fixed 16-entry CLUT cells outside the file-select layout (`FS_LAYOUT` is checked with them below). No two
/// share a cell: two palettes in one cell overwrite each other (the header's STP-less ramp once replaced the
/// font's, and the text drew opaque).
const FIXED_CLUT_CELLS: [(u16, u16); 16] = [
    crate::font::CLUT_CELL,
    (HEART_CLUT_X, HEART_CLUT_Y),
    (MOON_CLUT_X, MOON_CLUT_Y),
    (RUPEE_CLUT_X, RUPEE_CLUT_Y),
    (DIGITS_CLUT_X, DIGITS_CLUT_Y),
    (HEADER_CLUT_X, HEADER_CLUT_Y),
    BTN_CLUT,
    PAD_CLUT,
    BOX_CLUT_BLACK,
    BOX_CLUT_WOOD,
    (1008, 508), // reserved: the file-select band's last cell
    ITEM_CLUTS[0],
    ITEM_CLUTS[1],
    ITEM_CLUTS[2],
    ITEM_CLUTS[3],
    AMMO_CLUT,
];
const fn fixed_clut_cell(i: usize) -> (u16, u16) {
    if i < FIXED_CLUT_CELLS.len() {
        FIXED_CLUT_CELLS[i]
    } else {
        let e = FS_LAYOUT[i - FIXED_CLUT_CELLS.len()];
        (e.2, e.3)
    }
}
const _: () = {
    let n = FIXED_CLUT_CELLS.len() + FS_LAYOUT.len();
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n {
            let (a, b) = (fixed_clut_cell(i), fixed_clut_cell(j));
            assert!(a.0 != b.0 || a.1 != b.1, "two fixed CLUTs share a VRAM cell");
            j += 1;
        }
        i += 1;
    }
};

#[derive(Clone, Copy)]
struct Buttons {
    opaque: TextureMaterial,
    /// The controller prompts (the SDK's colour tiles in the atlas' first two rows, see [`draw_pad`]), and at half
    /// transparency for a disabled button (the N64's alpha 70).
    pad: TextureMaterial,
    pad_dim: TextureMaterial,
    /// "Grab" and "Throw" in the HUD page (`LABELS_V`).
    labels: TextureMaterial,
    valid: bool,
}
/// HUD page (X 960, Y 0) rows of the "Grab" and "Throw" labels (48x16 each, u 0).
const LABELS_V: u16 = 64;
/// The C-button item icons and the ammo digit strip: one static, one base address.
struct ItemHud {
    icons: [Sprite; ITEM_ICONS],
    ammo: Sprite,
}
static mut ITEM_HUD: ItemHud = ItemHud { icons: [EMPTY; ITEM_ICONS], ammo: EMPTY };
static mut BUTTONS: Buttons = Buttons {
    opaque: TextureMaterial::new(0, 0),
    pad: TextureMaterial::new(0, 0),
    pad_dim: TextureMaterial::new(0, 0),
    labels: TextureMaterial::new(0, 0),
    valid: false,
};

/// A 16-entry grey ramp: index 0 transparent, 1..15 white at k/15 (as the cook's
/// `pack_tint` with a white tint).
fn grey_ramp() -> [u8; 32] {
    let mut out = [0u8; 32];
    for k in 1..16u16 {
        let g = k * 31 / 15;
        let c = (g << 10) | (g << 5) | g;
        out[k as usize * 2] = c as u8;
        out[k as usize * 2 + 1] = (c >> 8) as u8;
    }
    out
}

/// Upload the button atlas (call once before gameplay).
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub fn init_buttons(blob: &[u8]) {
    if blob.len() < 16 + 128 * 96 / 2 || &blob[0..4] != b"OSPR" {
        return;
    }
    vram_map::put(
        vram_map::UIFONT,
        VramRect::new(UI_PAGE_X, UI_PAGE_Y + BTN_V as u16, 32, 64),
        &blob[16..16 + 128 * 64 / 2],
    );
    // "Grab" and "Throw" (atlas rows 64..95, u 0..47): the font page's rows below the buttons hold the shadow and Navi's glows
    // (`room/fx.rs`), so they go to the HUD page's rows 64..95, u 0..63, which only the title's moon uses.
    for row in 0..32usize {
        let at = 16 + (64 + row) * 64;
        vram_map::put(vram_map::HUD, VramRect::new(PAGE_X, LABELS_V + row as u16, 16, 1), &blob[at..at + 32]);
    }
    const ATLAS: usize = 16 + 128 * 96 / 2 + 32;
    if let Some(strip) = blob.get(ATLAS..ATLAS + 56 * 26) {
        vram_map::put(vram_map::PAUSE_HI, LABEL_STRIP, strip);
    }
    vram_map::put(vram_map::HUD_CLUTS, VramRect::new(BTN_CLUT.0, BTN_CLUT.1, 16, 1), &grey_ramp());
    // The prompts' palette follows the strip (`oot-extract` `pad_icons::hud_clut`).
    if let Some(clut) = blob.get(ATLAS + 56 * 26..ATLAS + 56 * 26 + 32) {
        vram_map::put(vram_map::HUD_CLUTS, VramRect::new(PAD_CLUT.0, PAD_CLUT.1, 16, 1), clut);
    }
    let tpage = TexturePage::new(UI_PAGE_X, UI_PAGE_Y, TextureDepth::Bit4);
    let mat = |clut: (u16, u16)| TextureMaterial::new(Clut::new(clut.0, clut.1).uv_word(), tpage.uv_word(0));
    unsafe {
        BUTTONS = Buttons {
            opaque: mat(BTN_CLUT),
            pad: mat(PAD_CLUT),
            pad_dim: mat(PAD_CLUT).with_blend_mode(BlendMode::Average),
            labels: TextureMaterial::new(Clut::new(BTN_CLUT.0, BTN_CLUT.1).uv_word(), TexturePage::new(PAGE_X, PAGE_Y, TextureDepth::Bit4).uv_word(0)),
            valid: true,
        };
    }
}

// ── C-button item icons and ammo counts (z_parameter.c Interface_DrawItemIconTexture / DrawAmmoCount) ──
//
// Four 32x32 icons (stick, nut, slingshot, fairy ocarina) and the ammo digit strip, one `ITM1` blob streamed from the disc, sit in the
// HUD page where the file-select highlight and buttons end: icons at u 128, 160, 192, 224 on v 160, the 128x8 digit strip at
// (128, 200). Their palettes take the free cells of the fixed band's row 507, (1008, 509) and (1008, 2) beside the moon's.
const ITEM_ICONS: usize = 4;
const ITEM_ICON_U: u8 = 128;
const ITEM_ICON_V: u8 = 160;
const ITEM_CLUTS: [(u16, u16); ITEM_ICONS] = [(960, 507), (976, 507), (1008, 507), (1008, 2)];
const AMMO_U: u8 = 128;
const AMMO_V: u8 = 200;
const AMMO_CLUT: (u16, u16) = (1008, 509);

/// Upload the item icons and the ammo digits (once, with the HUD).
#[optimize(size)]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub fn init_item_icons(blob: &[u8]) {
    if blob.get(..4) != Some(b"ITM1") || blob.len() < 4 + (ITEM_ICONS + 1) * 560 {
        return;
    }
    unsafe {
        for k in 0..ITEM_ICONS {
            let (cx, cy) = ITEM_CLUTS[k];
            ITEM_HUD.icons[k] = upload_sprite_at(&blob[4 + k * 560..], ITEM_ICON_U + 32 * k as u8, ITEM_ICON_V, cx, cy, 0, 0, BlendMode::Opaque);
        }
        ITEM_HUD.ammo = upload_sprite_at(&blob[4 + ITEM_ICONS * 560..], AMMO_U, AMMO_V, AMMO_CLUT.0, AMMO_CLUT.1, 0, 0, BlendMode::Opaque);
    }
}

/// Icon `k` (0 stick, 1 nut, 2 slingshot, 3 fairy ocarina) at `(x, y)`, `size` px square, modulated by `tint` (128 = as stored).
#[inline(always)]
pub fn draw_item_icon(k: usize, x: i16, y: i16, size: i16, tint: (u8, u8, u8)) {
    let Some((corners, uvs, material)) = item_icon(k, x, y, size) else { return };
    gpu::draw_quad_textured_gouraud_material(corners, uvs, [tint; 4], material);
}

/// Icon `k`'s quad at `(x, y)`, `size` px square (screen corners, texels, material), for a caller that places it itself (the
/// pause box's pages). `None` when the icon is not in VRAM.
#[inline(always)]
pub fn item_icon(k: usize, x: i16, y: i16, size: i16) -> Option<([(i16, i16); 4], [(u8, u8); 4], TextureMaterial)> {
    let s = unsafe { ITEM_HUD.icons.get(k).copied() }?;
    if !s.valid {
        return None;
    }
    let (u0, v0) = (s.u_off, s.v_off);
    let (u1, v1) = (u0 + s.w - 1, v0 + s.h - 1);
    Some(([(x, y), (x + size, y), (x, y + size), (x + size, y + size)], [(u0, v0), (u1, v0), (u0, v1), (u1, v1)], s.material))
}

// ── The text box's item icon (z_message.c Message_LoadItemIcon / Message_DrawItemIcon) ──
//
// The N64 DMAs the icon a message names into the text box segment; here the page carries it (a 32x32 OSPR, a quest icon's
// 24x24 in its top left) and it goes to the HUD page at u 224..255, v 96..127, below the upper lobby map and right of
// the chest/boss tile. Its palette is at (1008, 4), on the heart palettes' rows. Uploaded when another item's icon shows.
const MSG_ICON_U: u8 = 224;
const MSG_ICON_V: u8 = 96;
const MSG_ICON_CLUT: (u16, u16) = (1008, 4);
/// The item whose icon is in VRAM (plus one; 0 none) and its sprite.
static mut MSG_ICON: (u16, Sprite) = (0, EMPTY);

/// Draw item `item`'s message icon `size` px square at `(x, y)`, uploading it first if it is not the one in VRAM.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
pub fn draw_message_icon(item: u8, ospr: &[u8], x: i16, y: i16, size: i16) {
    // SAFETY: single-threaded HUD state.
    let s = unsafe {
        if MSG_ICON.0 != u16::from(item) + 1 {
            let (cx, cy) = MSG_ICON_CLUT;
            MSG_ICON = (u16::from(item) + 1, upload_sprite_at(ospr, MSG_ICON_U, MSG_ICON_V, cx, cy, 0, 0, BlendMode::Opaque));
        }
        MSG_ICON.1
    };
    if !s.valid {
        return;
    }
    let (u0, v0) = (s.u_off, s.v_off);
    let (u1, v1) = (u0 + size as u8 - 1, v0 + size as u8 - 1);
    gpu::draw_quad_textured_material(
        [(x, y), (x + size, y), (x, y + size), (x + size, y + size)],
        [(u0, v0), (u1, v0), (u0, v1), (u1, v1)],
        s.material,
    );
}

/// One C button's icon (24 px at the button's corner) and its ammo count below it: two 8x8 digits at x + 1 and x + 7, y + 17,
/// green when the pack is full, grey when it is empty.
#[inline(always)]
fn draw_c_item(item: &CItem, x: i16, y: i16) {
    draw_item_icon(usize::from(item.icon - 1), x, y, 24, (128, 128, 128));
    let digits = unsafe { ITEM_HUD.ammo };
    if !digits.valid || item.ammo == crate::c_items::NO_COUNT {
        return;
    }
    let tint = if item.ammo == 0 {
        (50, 50, 50)
    } else if item.full {
        (60, 128, 0)
    } else {
        (128, 128, 128)
    };
    for (glyph, dx) in [(item.ammo / 10, 1), (item.ammo % 10, 7)] {
        if dx == 1 && glyph == 0 {
            continue;
        }
        let u0 = digits.u_off + glyph * 8;
        let v0 = digits.v_off;
        gpu::draw_quad_textured_gouraud_material(
            [(x + dx, y + 17), (x + dx + 8, y + 17), (x + dx, y + 25), (x + dx + 8, y + 25)],
            [(u0, v0), (u0 + 7, v0), (u0, v0 + 7), (u0 + 7, v0 + 7)],
            [tint; 4],
            digits.material,
        );
    }
}

/// The controller prompts in the atlas, in `oot-extract`'s `pad_icons::HUD_TILES` order: the PS1 button the port binds to each N64
/// input (`game/bindings.rs`), as the SDK's 16 px colour tile.
#[derive(Clone, Copy)]
struct Pad(u8);
impl Pad {
    const A: Pad = Pad(0);
    const B: Pad = Pad(1);
    /// C-left, then C-down and C-right.
    const C_LEFT: Pad = Pad(2);
    const C_UP: Pad = Pad(5);
    const START: Pad = Pad(6);
    const STICK_LEFT: Pad = Pad(7);
    /// The tile of the one button `mask` names, in `HUD_TILES` order: D-pad Down is tile 8, in the atlas' cell (48,80) on the HUD page;
    /// D-pad Right, tile 9, is D-pad Left's cell drawn mirrored (`oot-extract` checks the SDK's two tiles are mirror images).
    const fn of(mask: u16) -> Pad {
        use crate::bind;
        const TILES: [u16; 10] = [bind::A, bind::B, bind::C_LEFT, bind::C_DOWN, bind::C_RIGHT, bind::C_UP, bind::START, bind::STICK_LEFT, bind::STICK_DOWN, bind::STICK_RIGHT];
        let mut k = 0;
        while k < TILES.len() {
            if TILES[k] == mask {
                return Pad(k as u8);
            }
            k += 1;
        }
        panic!("no HUD tile for this button")
    }
}
/// The three C items' prompts under each scheme (`bind::physical`): a digital pad's item buttons, then the D-pad's Left, Down
/// and Right of a pad with sticks.
const SLOT_PADS: [[Pad; 3]; 2] = {
    use crate::bind::{physical, C_DOWN, C_LEFT, C_RIGHT};
    [
        [Pad::of(physical(C_LEFT, false)), Pad::of(physical(C_DOWN, false)), Pad::of(physical(C_RIGHT, false))],
        [Pad::of(physical(C_LEFT, true)), Pad::of(physical(C_DOWN, true)), Pad::of(physical(C_RIGHT, true))],
    ]
};

/// Draw a prompt texel for pixel with its top left corner at `(x, y)`; `dim` is a disabled button (half transparent). In the HUD
/// image; the pause image has its own copy (`paused_pad`).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
fn draw_pad(pad: Pad, dim: bool, at: (i16, i16)) {
    pad_quad(pad, dim, at);
}
#[inline(always)]
fn pad_quad(pad: Pad, dim: bool, (x, y): (i16, i16)) {
    let b = unsafe { &*core::ptr::addr_of!(BUTTONS) };
    let mut mat = if dim { b.pad_dim } else { b.pad };
    let (u0, u1, v0) = match pad.0 {
        8 => {
            mat = if dim { DOWN_PAD.with_blend_mode(BlendMode::Average) } else { DOWN_PAD };
            (48, 64, DOWN_PAD_V)
        }
        9 => (63, 47, BTN_V + 16),
        k => ((k & 3) << 4, ((k & 3) << 4) + 16, BTN_V + ((k >> 2) << 4)),
    };
    gpu::draw_quad_textured_gouraud_material(
        [(x, y), (x + 16, y), (x, y + 16), (x + 16, y + 16)],
        [(u0, v0), (u1, v0), (u0, v0 + 16), (u1, v0 + 16)],
        [(128, 128, 128); 4],
        mat,
    );
}
/// D-pad Down's tile: the atlas' cell (48,80), which `init_buttons` copies to the HUD page beside "Throw" (the font page
/// has no 16 px cell left); it draws with the prompts' palette on that page.
const DOWN_PAD_V: u8 = (LABELS_V + 16) as u8;
const DOWN_PAD: TextureMaterial =
    TextureMaterial::new(Clut::new(PAD_CLUT.0, PAD_CLUT.1).uv_word(), TexturePage::new(PAGE_X, PAGE_Y, TextureDepth::Bit4).uv_word(0));

/// Draw the atlas rectangle `(u, v, w, h)` (page texels; `v` counted from the
/// atlas top) into screen `(x0, y0)..(x1, y1)`, modulated by the primitive
/// colour `rgb` (0..255, the N64 value; the GPU's neutral is 128). Inlined into the HUD and pause images.
#[inline(always)]
fn draw_atlas((u, v, w, h): (u8, u8, u8, u8), (x0, y0, x1, y1): (i16, i16, i16, i16), rgb: (u8, u8, u8)) {
    let mat = unsafe { BUTTONS.opaque };
    let (u0, v0) = (u, BTN_V + v);
    let (u1, v1) = (u0 + w - 1, v0 + h - 1);
    let t = (
        (rgb.0 as u16 * 128 / 255) as u8,
        (rgb.1 as u16 * 128 / 255) as u8,
        (rgb.2 as u16 * 128 / 255) as u8,
    );
    gpu::draw_quad_textured_gouraud_material(
        [(x0, y0), (x1, y0), (x0, y1), (x1, y1)],
        [(u0, v0), (u1, v0), (u0, v1), (u1, v1)],
        [t; 4],
        mat,
    );
}

/// What the A button's label says (the `DO_ACTION_*` the player sets).
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ActionLabel {
    None,
    Check,
    Speak,
    Enter,
    Open,
    Next,
    Return,
    /// `DO_ACTION_GRAB`: a liftable actor offered itself (`Actor_OfferCarry`; `game/src/lift.rs`).
    Grab,
    /// `DO_ACTION_THROW`: Link carries an actor and stands on the ground.
    Throw,
    Attack,
    Jump,
    PutAway,
    Climb,
    Drop,
    Down,
    /// `DO_ACTION_DIVE`, then `DO_ACTION_1` to `_3`: how much further a dive can go, in 40 units.
    Dive,
    One,
    Two,
    Three,
}

/// The labels from [`ActionLabel::Attack`] on, in the strip under the pause's names (`vram_map::PAUSE_HI`, 112 x 26 texels at u 144, v 176): the
/// cell's left edge, its row of 13 texels, its width and the first of the 48 columns it keeps (`oot-extract`'s `LABEL_CELLS`).
const LABEL_CELLS: [[u8; 4]; 10] = [
    [37, 0, 27, 11],
    [64, 0, 22, 13],
    [0, 0, 37, 6],
    [86, 0, 22, 13],
    [24, 1, 20, 14],
    [0, 1, 24, 13],
    [44, 1, 19, 15],
    [63, 1, 7, 21],
    [70, 1, 8, 20],
    [78, 1, 9, 20],
];
const LABEL_STRIP: VramRect = VramRect::new(932, 176, 28, 26);
const LABEL_ROWS: u8 = 13;
/// Its page, with the buttons' grey ramp.
const LABEL_STRIP_MATERIAL: TextureMaterial =
    TextureMaterial::new(Clut::new(BTN_CLUT.0, BTN_CLUT.1).uv_word(), TexturePage::new(896, 0, TextureDepth::Bit4).uv_word(0));

// The N64's cluster (z_construct.c / z_parameter.c: B at (160,17), A beside it, the C buttons staggered around (249,34)) is laid
// out again for prompts that are pictures of the pad's own buttons. One definition, shared with `pause_ui`:
// - the item row: four 24 px slots on one line, B (the sword) then C-left, C-down, C-right, 34 px apart; each slot's 16 px
//   prompt (`draw_pad`) overlaps the slot's bottom right corner by 8 px each way. The ammo count is at the slot's lower left
//   (columns 1..14, rows 17..24), one clear column from the prompt (columns 16..31, rows 16..31). An empty slot shows its prompt
//   alone, at the same place. The row ends at x 302, inside the title-safe area.
// - the action group on a second line: A's prompt under the last slot's prompt (x 286 to 301, inside the safe area's 304),
//   in the same place with or without a label; the label to its left (the widest word, 41 px, ends 2 px from the prompt and
//   starts at x 243). Navi's group (C-up's prompt, "Navi") is left of the label's rectangle on that line, ending at x 226.
// - the pause's hint row (`PAUSE_COLUMNS`) in the band under the page, beside the nameplate: the top band is then the hearts
//   (two rows of ten end at x 125) and the slots, as in play.
pub const SLOT_X: [i16; 4] = [168, 202, 236, 270];
pub const SLOT_Y: i16 = 18;
/// A slot's prompt, from the slot's corner.
const SLOT_PAD: i16 = 16;
const fn slot_pad(k: usize) -> (i16, i16) {
    (SLOT_X[k] + SLOT_PAD, SLOT_Y + SLOT_PAD)
}
const B_PAD: (i16, i16) = slot_pad(0);
/// The action group's line.
const A_PAD: (i16, i16) = (SLOT_X[3] + SLOT_PAD, 56);
/// The pause's hint row, shared with `pause_ui` (which draws "Save" and "Decide"): Start, B and A in three columns centred on
/// x 77, 247 and 283, each prompt at y 190 over its 48 x 16 label at y 207 ("Return", "Save", "Decide", texel for pixel; the
/// words are 29, 20 and 29 px wide). The page ends at y 190 and the nameplate spans x 96 to 224, y 197 to 220; the rupee
/// counter ends at x 58 and the brightness row starts at y 225.
pub const PAUSE_COLUMNS: [i16; 3] = [77, 247, 283];
pub const PAUSE_PAD_Y: i16 = 190;
pub const PAUSE_LABEL_Y: i16 = 207;
/// The label rectangle `[x, y, w, h]` of pause column `k`.
pub const fn pause_label(k: usize) -> [i16; 4] {
    [PAUSE_COLUMNS[k] - 24, PAUSE_LABEL_Y, 48, 16]
}
/// C button `k`'s (0 left, 1 down, 2 right) slot corner and its prompt with its place.
#[inline(always)]
fn c_slot(k: usize) -> ((i16, i16), Pad, (i16, i16)) {
    let direct = crate::padtap::direct();
    let x = SLOT_X[0] + 34 * (k as i16 + 1);
    let y = SLOT_Y + if direct && k == 1 { DIRECT_DIP } else { 0 };
    ((x, y), SLOT_PADS[usize::from(direct)][k], (x + SLOT_PAD, y + SLOT_PAD))
}
/// Under the direct scheme the three item slots stand as their D-pad directions do: Left and Right on the row's line, Down
/// between them and this much lower. Its prompt then ends at y 55, above the action label's ink.
const DIRECT_DIP: i16 = 6;
const _: () = assert!(SLOT_X[1] == SLOT_X[0] + 34 && SLOT_X[2] == SLOT_X[0] + 68 && SLOT_X[3] == SLOT_X[0] + 102);
/// The A label: a 48x16 texture on a 48x16-unit quad at z -35, about 53x18 px, left of the prompt (a word is centred in it).
const A_LABEL: (i16, i16, i16, i16) = (237, 55, 290, 73);

/// Navi's group, left of the action group on its line: C-up's prompt, then the "Navi" label (32x8).
const C_UP_PAD: (i16, i16) = (176, 56);
const C_UP_LABEL: (i16, i16, i16, i16) = (194, 60, 226, 68);

/// Draw the right-hand button cluster of the gameplay HUD (`Interface_DrawItemButtons`, `Interface_DrawActionButton`): each
/// button is the controller prompt of the PS1 button it is bound to (`draw_pad`), A with its action label, the C buttons with
/// their items; a disabled button (the decomp's alpha 70) is half transparent, its item darkened; and, while `navi_cue` is on,
/// the C-up prompt with Navi's label (`naviCalling`, blinking every 10 ticks).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_hud.text")]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn draw_buttons(label: ActionLabel, navi_cue: bool, c_items: &[CItem; 3], interface: &crate::talk_camera::Interface, enabled: u8) {
    use crate::talk_camera::ButtonFade;
    if !unsafe { BUTTONS.valid } {
        return;
    }
    // Interface_RaiseButtonAlphas: an enabled button at 255, a disabled one at 70; the talk row's HUD (A, hearts and magic) dims
    // B and the C buttons out and the Normal row raises them again.
    match interface.button(enabled & 1 != 0) {
        ButtonFade::Hidden => {}
        fade => draw_pad(Pad::B, !(fade == ButtonFade::Shown && enabled & 1 != 0), B_PAD),
    }
    for k in 0..3 {
        let live = enabled & (2 << k) != 0;
        let fade = interface.button(live);
        if fade == ButtonFade::Hidden {
            continue;
        }
        let dim = !(fade == ButtonFade::Shown && live);
        let (at, pad, pad_at) = c_slot(k);
        if c_items[k].icon != 0 {
            if !dim {
                draw_c_item(&c_items[k], at.0, at.1);
            } else if fade == ButtonFade::Shown {
                // A disabled button's item at alpha 70: its icon darkened to 70/255 (no ammo digits).
                draw_item_icon(usize::from(c_items[k].icon - 1), at.0, at.1, 24, (35, 35, 35));
            }
        }
        draw_pad(pad, dim, pad_at);
    }
    if navi_cue {
        draw_pad(Pad::C_UP, false, C_UP_PAD);
        draw_atlas((0, 32, 32, 8), C_UP_LABEL, (255, 255, 255));
    }
    // SAFETY: single-threaded; the shop image writes it before the HUD draws.
    let shop = unsafe { &*core::ptr::addr_of!(crate::shop_assets::OVERLAY) };
    let decide = shop.decide && label == ActionLabel::Next;
    draw_action_button(if decide { ActionLabel::None } else { label });
    if decide {
        // DO_ACTION_DECIDE, in the pause's art.
        let Some((x, y)) = crate::pause_asset::location(crate::pause_asset::FURNITURE_PARTS) else { return };
        let (u, v, w, h) = crate::pause_asset::Furniture::Decide.rect();
        let (u, v) = (u + ((x % 64) * 4) as u8, v + (y % 256) as u8);
        let clut = crate::pause_asset::FURNITURE_CLUT;
        let material = TextureMaterial::new(Clut::new(clut.0, clut.1).uv_word(), TexturePage::new(x / 64 * 64, y / 256 * 256, TextureDepth::Bit4).uv_word(0));
        shop_quad(material, (u, v, u + w - 1, v + h - 1), A_LABEL, (255, 255, 255));
    }
    if shop.prompts != 0 { draw_shop(shop); }
}

/// The textured rectangle `(u0, v0, u1, v1)` (u0 > u1: mirrored) at `(x0, y0, x1, y1)`.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
fn shop_quad(material: TextureMaterial, (u0, v0, u1, v1): (u8, u8, u8, u8), (x0, y0, x1, y1): (i16, i16, i16, i16), rgb: (u8, u8, u8)) {
    let t = ((u16::from(rgb.0) * 128 / 255) as u8, (u16::from(rgb.1) * 128 / 255) as u8, (u16::from(rgb.2) * 128 / 255) as u8);
    gpu::draw_quad_textured_gouraud_material([(x0, y0), (x1, y0), (x0, y1), (x1, y1)], [(u0, v0), (u1, v0), (u0, v1), (u1, v1)], [t; 4], material);
}

/// EnOssan_DrawCursor and EnOssan_DrawStickDirectionPrompts with EnOssan_UpdateCursorAnim's and
/// EnOssan_UpdateStickDirectionPromptAnim's values: the cursor's and the arrows' colours swing over 20 updates each way, the stick
/// moves 8 px out in 10 and starts again.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
#[cfg_attr(target_arch = "mips", optimize(size))]
fn draw_shop(shop: &crate::shop_assets::Overlay) {
    let b = unsafe { BUTTONS };
    let t = (shop.ticks % 40) as i16;
    let swing = if t < 20 { t } else { 40 - t };
    if let Some((x, y)) = shop.cursor {
        // gSelectionCursorTex is one corner, mirrored both ways at 1.5 times its size.
        let rgb = (0, (80 - 4 * swing) as u8, 255);
        for (u0, u1, x0) in [(48, 63, x - 24), (63, 48, x)] {
            for (v0, v1, y0) in [(64, 79, y - 24), (79, 64, y)] {
                shop_quad(b.labels, (u0, v0, u1, v1), (x0, y0, x0 + 24, y0 + 24), rgb);
            }
        }
    }
    let shade = (255 - 155 * swing / 20) as u8;
    let arrow = (shade, shade, (5 * swing) as u8);
    let out = 8 * (shop.ticks % 11) as i16 / 10;
    if shop.prompts & 1 != 0 {
        shop_quad(b.opaque, (127, BTN_V, 112, BTN_V + 23), (25, 79, 41, 103), arrow);
        shop_move(false, 41 - out);
    }
    if shop.prompts & 2 != 0 {
        shop_quad(b.opaque, (112, BTN_V, 127, BTN_V + 23), (282, 79, 298, 103), arrow);
        shop_move(true, 266 + out);
    }
}

/// The shop's prompt of what moves its cursor, beside an arrow: on a digital pad the D-pad's Left or Right (`Pad` tiles 7
/// and 9: Right is Left mirrored), under the direct scheme the left stick, which alone moves then: the SDK's movement prompt
/// in the text page's cell (`font::STICK_CELL`, 12 px ink, centred in the tile's place).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
#[cfg_attr(target_arch = "mips", optimize(size))]
fn shop_move(right: bool, x: i16) {
    if crate::padtap::direct() {
        let (u, v, span) = crate::font::STICK_CELL;
        crate::font::draw_font_cell(u, v, span, x + 2, 85, 12, 12, (255, 255, 255), 255);
    } else {
        draw_pad(Pad(Pad::STICK_LEFT.0 + 2 * right as u8), false, (x, 83));
    }
}

/// The HUD over the pause menu (z_parameter.c Interface_Draw while paused; Interface_Update runs too, so the heart beats at `osc`):
/// the hearts, the rupee counter, the prompts of B, the C buttons (with their items) and A, and the Start prompt reading
/// "Return" (R_START_LABEL_X/Y, the do_action_static label at 100%). `enabled` is the page's gPageSwitchNextButtonStatus: bit 0 B,
/// bit 1 the C buttons, bit 2 A; a disabled button is half transparent (the N64's alpha 70). The pause draws B's "Save" and A's
/// "Decide" from its own art (`pause_asset::Furniture`).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn draw_paused(health: u16, capacity: u16, osc: i32, rupees: u16, c_items: &[CItem; 3], enabled: u8) {
    draw_health(health, capacity, osc);
    draw_rupees(rupees);
    if !unsafe { BUTTONS.valid } {
        return;
    }
    paused_pad(Pad::B, enabled & 1 == 0, (PAUSE_COLUMNS[1] - 8, PAUSE_PAD_Y));
    let dim = enabled & 2 == 0;
    for k in 0..3 {
        let (at, pad, pad_at) = c_slot(k);
        if c_items[k].icon != 0 {
            if !dim {
                draw_c_item(&c_items[k], at.0, at.1);
            } else {
                draw_item_icon(usize::from(c_items[k].icon - 1), at.0, at.1, 24, (35, 35, 35));
            }
        }
        paused_pad(pad, dim, pad_at);
    }
    paused_pad(Pad::A, enabled & 4 == 0, (PAUSE_COLUMNS[2] - 8, PAUSE_PAD_Y));
    paused_pad(Pad::START, false, (PAUSE_COLUMNS[0] - 8, PAUSE_PAD_Y));
    let [x, y, w, h] = pause_label(0);
    draw_atlas((64, 16, 49, 17), (x, y, x + w, y + h), (255, 255, 255));
}

/// `c_items::view` once in the HUD image, and once in the pause image.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn c_view(button_items: &[u8; 4], ammo: &[i8; 16], upgrades: u32, c: usize) -> CItem {
    crate::c_items::view(button_items, ammo, upgrades, c)
}
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn paused_c_view(button_items: &[u8; 4], ammo: &[i8; 16], upgrades: u32, c: usize) -> CItem {
    crate::c_items::view(button_items, ammo, upgrades, c)
}

/// `draw_pad` once in the pause image, for `draw_paused`'s six prompts.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
fn paused_pad(pad: Pad, dim: bool, at: (i16, i16)) {
    pad_quad(pad, dim, at);
}

/// Free play keeps the Stop action and shows five pitch-ordered PS1 note prompts. B reads "Stop" (DO_ACTION_STOP at
/// R_B_LABEL_X/Y 148, 22 and 109%: a 48x16 rectangle over 44x15 texels). A, the C buttons, the hearts, the rupees and the minimap
/// are gone (the N64 fades them out over 8 ticks; here they go at once). The label is in "Throw"'s HUD page cell while Link plays
/// (`scene_actors::ocarina`). B's prompt is in the action prompt's place, the word (20 px, from the cell's column 6) ends 4 px
/// left of it. In the HUD image.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
pub fn draw_ocarina_stop(note: u8) {
    if !unsafe { BUTTONS.valid } {
        return;
    }
    // Leave the middle of the screen clear for Link's hands. Only a
    // sounding note lifts, so holding the raising button lights nothing.
    const fn keys(direct: bool) -> [Pad; 5] {
        let mut row = [Pad::A; 5];
        let mut i = 0;
        while i < row.len() {
            row[i] = Pad::of(crate::bind::physical(crate::bind::OCARINA_KEYS[i], direct));
            i += 1;
        }
        row
    }
    const NOTES: [[Pad; 5]; 2] = [keys(false), keys(true)];
    let row = &NOTES[usize::from(crate::padtap::direct())];
    for (i, &button) in row.iter().enumerate() {
        let selected = i == usize::from(note);
        draw_pad(button, note < 5 && !selected, (104 + i as i16 * 24, if selected { 196 } else { 202 }));
    }
    draw_pad(Pad::B, false, A_PAD);
    let v0 = OCARINA_STOP_V as u8;
    gpu::draw_quad_textured_gouraud_material([(246, 56), (294, 56), (246, 72), (294, 72)], [(0, v0), (44, v0), (0, v0 + 15), (44, v0 + 15)],
        [(128, 128, 128); 4], unsafe { BUTTONS.labels });
}
/// The HUD page cell (u 0, 48x16) free play puts "Stop" in: "Throw"'s, which nothing reads while Link plays.
pub const OCARINA_STOP_V: u16 = LABELS_V + 16;

/// Native item presentation keeps the A button and hearts visible.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_hud.text")]
pub fn draw_action_button(label: ActionLabel) {
    if !unsafe { BUTTONS.valid } { return; }
    draw_pad(Pad::A, false, A_PAD);
    // The label's 48x16 cell in the atlas, u and v in 16-texel steps, three bits a label in the enum's order (Check (0,48), Speak (48,48),
    // Enter (32,32), Open (80,32), Next (64,0), Return (64,16)): no jump table, no table in resident data.
    const U: u32 = 3 << 3 | 2 << 6 | 5 << 9 | 4 << 12 | 4 << 15;
    const V: u32 = 3 | 3 << 3 | 2 << 6 | 2 << 9 | 1 << 15;
    if label as u32 >= ActionLabel::Attack as u32 {
        let [left, row, w, first] = LABEL_CELLS[label as usize - ActionLabel::Attack as usize];
        let (u0, v0) = (144 + left, LABEL_STRIP.y as u8 + row * LABEL_ROWS);
        let (u1, v1) = (u0 + w - 1, v0 + LABEL_ROWS - 1);
        // The 48 x 16 quad's share of the cell: 53 by 18 pixels, the cell's rows from the third.
        let (x0, y0) = (A_LABEL.0 + first as i16 * 53 / 48, A_LABEL.1 + 2);
        let (x1, y1) = (x0 + w as i16 * 53 / 48, A_LABEL.1 + 17);
        gpu::draw_quad_textured_gouraud_material([(x0, y0), (x1, y0), (x0, y1), (x1, y1)], [(u0, v0), (u1, v0), (u0, v1), (u1, v1)],
            [(128, 128, 128); 4], LABEL_STRIP_MATERIAL);
    } else if label as u32 >= ActionLabel::Grab as u32 {
        // Grab and Throw, from the HUD page (`init_buttons`).
        let v0 = LABELS_V as u8 + 16 * (label as u8 - ActionLabel::Grab as u8);
        let (x0, y0, x1, y1) = A_LABEL;
        gpu::draw_quad_textured_gouraud_material([(x0, y0), (x1, y0), (x0, y1), (x1, y1)], [(0, v0), (47, v0), (0, v0 + 15), (47, v0 + 15)],
            [(128, 128, 128); 4], unsafe { BUTTONS.labels });
    } else if label != ActionLabel::None {
        let at = (label as u32 - 1) * 3;
        draw_atlas(((((U >> at) & 7) << 4) as u8, (((V >> at) & 7) << 4) as u8, 48, 16), A_LABEL, (255, 255, 255));
    }
}

/// The message box's continue triangle (`Message_DrawTextboxIcon`): 12 px (a 16x16
/// glyph at the 75% text scale, cooked to that size) at `(x, y)`, flashing between the two icon colours
/// (0,80,200) and (50,130,255) every 12 ticks (the N64 steps toward each in turn).
pub fn draw_continue_triangle(x: i16, y: i16, tick: u32) {
    if !unsafe { BUTTONS.valid } {
        return;
    }
    let t = (tick % 24) as i32;
    let phase = if t < 12 { t } else { 24 - t };
    let mix = |a: i32, b: i32| (a + (b - a) * phase / 12) as u8;
    let rgb = (mix(0, 50), mix(80, 130), mix(200, 255));
    // The cooked cell holds the 12 x 12 screen image: UVs u..u + 12 over 12 px sample each texel once (draw_atlas's
    // span is w - 1).
    draw_atlas((96, 48, 13, 13), (x, y, x + 12, y + 12), rgb);
}

/// Original TEXTBOX_ICON_ARROW, in an unused16x16 HUD cell. Same native
/// Message_DrawTextboxIcon colour animation and75% size as the continue icon.
pub fn draw_choice_arrow(x: i16, y: i16, tick: u32) {
    if !unsafe { BUTTONS.valid } { return; }
    let t = (tick % 24) as i32;
    let phase = if t < 12 { t } else { 24 - t };
    let mix = |a: i32, b: i32| (a + (b - a) * phase / 12) as u8;
    draw_atlas((112, 48, 13, 13), (x, y, x + 12, y + 12),
        (mix(0, 50), mix(80, 130), mix(200, 255)));
}

// ── Textbox background (z_message.c Message_DrawTextBox) ────────────────────
//
// The N64 draws one 256x64 rectangle from a 128x64 background texture, mirrored
// in X, tinted by the box type's colour at alpha 170 (black / blue) or 230
// (wooden). The two backgrounds (`--hud-textbox`) share the X 960..1023 page's
// rows 128..191 right of the buttons (u 128..255) and are swapped on demand.
const BOX_U: u8 = 128;
/// Two independently compressed 128x32 strips per background.
static mut TEXTBOX_BLOB: &[&[u8]] = &[];
static mut TEXTBOX_CUR: u8 = u8::MAX;

/// Keep the textbox backgrounds for [`draw_textbox`].
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub fn init_textbox(blob: &'static [&'static [u8]]) {
    unsafe {
        TEXTBOX_BLOB = blob;
        TEXTBOX_CUR = u8::MAX;
    }
}

/// The box's tint and whether it blends: `(r, g, b, wooden)` for `TextBoxType`
/// 0 black, 1 wooden, 2 blue (others draw black).
fn box_style(kind: u8) -> (u8, u8, u8, bool) {
    match kind {
        1 => (70, 50, 30, true),
        2 => (0, 10, 50, false),
        _ => (0, 0, 0, false),
    }
}

/// Upload box background `kind` and its CLUT, unless it is the current one.
fn load_textbox(kind: u8) {
    let blob = unsafe { TEXTBOX_BLOB };
    let (r, g, b, wooden) = box_style(kind);
    let key = if wooden { 1 } else { 2 + (b != 0) as u8 };
    if unsafe { TEXTBOX_CUR } == key {
        return;
    }
    // SAFETY: the HUD draws on the main thread after the skeleton passes.
    // Uploads copy into the GPU FIFO before the next strip reuses the bytes.
    let pixels = unsafe { crate::room::hud_strip() };
    for half in 0..2 {
        let strip = blob[usize::from(wooden) * 2 + half];
        crate::text_index::inflate(strip, pixels).expect("validated textbox strip");
        let y = UI_PAGE_Y + BTN_V as u16 + half as u16 * 32;
        let rect = VramRect::new(UI_PAGE_X + BOX_U as u16 / 4, y, 32, 32);
        vram_map::put_aligned(vram_map::UIFONT, rect, pixels);
    }
    let mut clut = [0u8; 32];
    let mut put = |k: usize, c: u16| {
        clut[k * 2] = c as u8;
        clut[k * 2 + 1] = (c >> 8) as u8;
    };
    if wooden {
        // The wooden box's `(PRIM - ENV) * texel + ENV` with env (50,20,0):
        // opaque (alpha 230 of 255), the planks' dark seams come from the texel.
        for k in 1..16u16 {
            let (r5, g5, b5) = (
                (50 + (r as u16 - 50) * k / 15) >> 3,
                (20 + (g as u16 - 20) * k / 15) >> 3,
                (b as u16 * k / 15) >> 3,
            );
            put(k as usize, (b5 << 10) | (g5 << 5) | r5);
        }
        vram_map::put(vram_map::HUD_CLUTS, VramRect::new(BOX_CLUT_WOOD.0, BOX_CLUT_WOOD.1, 16, 1), &clut);
    } else {
        // Black / blue: the alpha comes from the texel intensity, which is 1.0
        // inside the rounded rectangle; threshold it and let the blend do the rest.
        let c = 0x8000 | (((b as u16) >> 3) << 10) | (((g as u16) >> 3) << 5) | ((r as u16) >> 3);
        for k in 8..16usize {
            put(k, c);
        }
        vram_map::put(vram_map::HUD_CLUTS, VramRect::new(BOX_CLUT_BLACK.0, BOX_CLUT_BLACK.1, 16, 1), &clut);
    }
    unsafe { TEXTBOX_CUR = key };
}

/// `Message_GrowTextbox`: the box opens over eight ticks, width and height
/// following these coefficients (x100) of 256 x 64 around the final box's centre,
/// the texture squeezed to fit.
const GROW_W: [i32; 8] = [120, 150, 180, 200, 210, 220, 210, 200];
const GROW_H: [i32; 8] = [60, 75, 90, 100, 105, 110, 105, 100];
/// Ticks the box takes to open.
pub const BOX_OPEN_TICKS: u32 = 8;

/// The VRAM row of the buffer being drawn into, for primitives that sample the picture under them (the text box). Every
/// `fb.swap()` is followed by [`note_draw_target`].
static mut DRAW_Y: u16 = 0;

/// Record `fb`'s draw buffer (after a swap, or the first selection).
#[inline(always)]
pub fn note_draw_target(fb: &psx_gpu::framebuf::FrameBuffer) {
    // A darkening queued for the buffer just shown is spent, drawn under a box or not.
    unsafe { DRAW_Y = fb.buffer_y(fb.drawing); DARKEN_QUEUED = None };
}

/// The VRAM row of the buffer being drawn into ([`note_draw_target`]).
pub fn draw_target() -> u16 {
    unsafe { DRAW_Y }
}

/// Scale the picture already in the draw buffer under the screen rectangle `x0..x1` x `y0..y1` by `keep / 128`: the buffer
/// itself drawn back as 15-bit textured quads with that tint (each pixel is sampled before it is written; the texture cache
/// is cleared first so nothing stale is read). Dithered, as the N64's blender is: undithered, the 5-bit truncation of a dark
/// picture (5-bit levels 5..8) scaled by a third loses half of what is left. Black pixels (0x0000) are transparent to a
/// textured primitive and stay black, as scaling them would leave them. 15-bit pages start every 64 columns, so a piece starts
/// at most 63 texels into its page and spans at most 192, keeping every UV inside 0..255; a piece that would start on a page's
/// last row (255) is one row on its own, drawn as an undithered sprite.
fn darken_picture(x0: i16, y0: i16, x1: i16, y1: i16, keep: u8) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    psx_io::gpu::write_command(psx_hw::gpu::gp0::CLEAR_CACHE);
    darken_pieces(x0, y0, x1, y1, keep, &mut |p| {
        // The same writes the immediate draws made: the mode, the primitive, and for a quad the mode again.
        let w = &p.words;
        psx_io::gpu::write_commands_when_ready(&w[..2]);
        if p.sprite {
            psx_io::gpu::write_commands_when_ready(&w[2..6]);
        } else {
            psx_io::gpu::write_commands_when_ready(&w[2..12]);
            psx_io::gpu::write_commands_when_ready(&w[12..14]);
        }
    });
}

/// One piece of [`darken_picture`]: GP0 words in the order they are sent, a draw mode, the primitive (a quad with its
/// texture window word, or a one-row sprite) and, after a quad, the undithered mode again.
struct DarkenPiece {
    words: [u32; 14],
    sprite: bool,
}

impl DarkenPiece {
    fn len(&self) -> usize {
        if self.sprite { 6 } else { 14 }
    }
}

/// The pieces of [`darken_picture`]'s rectangle, in drawing order. One resident copy for both of its users.
#[inline(never)]
fn darken_pieces(x0: i16, y0: i16, x1: i16, y1: i16, keep: u8, emit: &mut dyn FnMut(&DarkenPiece)) {
    let base = unsafe { DRAW_Y } as i32;
    let page = |px: i32, py: i32| {
        TextureMaterial::new(0, TexturePage::new(px as u16, py as u16, TextureDepth::Bit15).uv_word(0)).with_tint((keep, keep, keep))
    };
    let (mut y, ye) = (y0 as i32, y1 as i32);
    while y < ye {
        let row = base + y;
        let page_y = row & !255;
        let v = row - page_y;
        let rows = (ye - y).min(255 - v).max(1);
        let (mut x, xe) = (x0 as i32, x1 as i32);
        while x < xe {
            let page_x = x & !63;
            let u = x - page_x;
            let cols = (xe - x).min(192);
            let m = page(page_x, page_y);
            let mut p = DarkenPiece { words: [0; 14], sprite: v == 255 };
            if p.sprite {
                let s = psx_gpu::prim::Sprite::with_material(x as i16, y as i16, cols as u16, 1, (u as u8, 255), m);
                p.words[..2].copy_from_slice(&[m.draw_mode_word(), m.texture_window_word()]);
                p.words[2..6].copy_from_slice(&[s.color_cmd, s.xy, s.uv_clut, s.wh]);
            } else {
                let dm = m.with_dither(true);
                let (xa, xb, ya, yb) = (x as i16, (x + cols) as i16, y as i16, (y + rows) as i16);
                let (ua, ub, va, vb) = (u as u8, (u + cols) as u8, v as u8, (v + rows) as u8);
                let q = psx_gpu::prim::QuadTexturedMaterial::with_material([(xa, ya), (xb, ya), (xa, yb), (xb, yb)],
                    [(ua, va), (ub, va), (ua, vb), (ub, vb)], dm);
                p.words = [dm.draw_mode_word(), dm.texture_window_word(),
                    q.tex_window, q.color_cmd, q.v0, q.uv0_clut, q.v1, q.uv1_tpage, q.v2, q.uv2, q.v3, q.uv3,
                    m.draw_mode_word(), m.texture_window_word()]; // dithering off again for what follows
            }
            emit(&p);
            x += cols;
        }
        y += rows;
    }
}

/// The ordering-table nodes of a queued darken ([`queue_textbox_darken`]): a tag and one piece each, the first node
/// also carrying the texture-cache clear. A rectangle at most 64 rows high crosses at most one 256-row page edge (two
/// bands and the edge's one-row band) and at most 256 columns wide is at most two pieces a band: 18 pieces for the
/// three rectangles of the box's inside.
const DARKEN_NODES: usize = 18;
static mut DARKEN_OT: [[u32; 16]; DARKEN_NODES] = [[0; 16]; DARKEN_NODES];
/// The box [`queue_textbox_darken`] put into this frame's ordering table: `(kind, x, y, age, draw row)`.
static mut DARKEN_QUEUED: Option<(u8, i16, i16, u32, u16)> = None;

fn darken_key(kind: u8, x: i16, y: i16, age: u32) -> Option<(u8, i16, i16, u32, u16)> {
    Some((kind, x, y, age, unsafe { DRAW_Y }))
}

/// Put the darkening of the text box [`draw_textbox`] would draw (same arguments) into the frame's ordering table, after
/// every scene packet, so the GPU does it during the frame's walk instead of the CPU waiting on it at present time; the
/// box drawn later at present time then skips its own. Same GP0 words in the same order relative to the scene, and
/// nothing the present draws before the box covers its inside, so the picture is the same. Call every frame before the
/// walk starts (`None` forgets a box queued earlier).
#[inline(never)]
#[optimize(size)]
pub fn queue_textbox_darken(boxed: Option<(u8, i16, i16, u32)>) {
    unsafe { DARKEN_QUEUED = None };
    let Some((kind, x, y, age)) = boxed else { return };
    let Some((keep, cross)) = textbox_darken(kind, x, y, age) else { return };
    let mut nodes = 0usize;
    let mut lens = [0u8; DARKEN_NODES];
    let mut fits = true;
    for (a, b0, c, d) in cross {
        if c <= a || d <= b0 {
            continue;
        }
        darken_pieces(a, b0, c, d, keep, &mut |p| {
            if nodes == DARKEN_NODES {
                fits = false;
                return;
            }
            let node = unsafe { &mut (*core::ptr::addr_of_mut!(DARKEN_OT))[nodes] };
            let first = (nodes == 0) as usize;
            node[1] = psx_hw::gpu::gp0::CLEAR_CACHE;
            node[1 + first..1 + first + p.len()].copy_from_slice(&p.words[..p.len()]);
            lens[nodes] = (first + p.len()) as u8;
            nodes += 1;
        });
    }
    if !fits || nodes == 0 {
        return;
    }
    // Prepending to the last slot: link the last piece first.
    for i in (0..nodes).rev() {
        let node = unsafe { &mut (*core::ptr::addr_of_mut!(DARKEN_OT))[i] };
        unsafe { crate::room::ot_add_last(node.as_mut_ptr(), lens[i]) };
    }
    unsafe { DARKEN_QUEUED = darken_key(kind, x, y, age) };
}

/// The keep factor and the three rectangles (a cross clear of the corners) [`draw_textbox`] darkens, or `None` when it
/// draws no darkening (no box images, a wooden box).
#[optimize(size)]
fn textbox_darken(kind: u8, x: i16, y: i16, age: u32) -> Option<(u8, [(i16, i16, i16, i16); 3])> {
    if unsafe { TEXTBOX_BLOB.len() } < 4 || box_style(kind).3 {
        return None;
    }
    let g = box_geometry(x, y, age);
    // The inside, as a cross clear of the corners.
    let alpha = box_alpha(age);
    // `(255 - alpha) / 255` of 128, rounded up, plus 13. PS1 dithering (offsets -4..+3) leaves the mean half a 5-bit step
    // under the exact product, and the box mostly sits on dark scenes (5-bit levels 5..12), where that is a large part of
    // what is kept. Measured with s1204 boxedge.py on talk-ko-repeat: the exact 42 (alpha 170) kept 0.175 undithered, 48
    // dithered kept 0.22..0.27; retail keeps 0.33 (n64-041975 0.326, n64-027900 0.371), so 56.
    let keep = (((255 - alpha) * 128 + 254) / 255 + 13).min(128) as u8;
    Some((keep, g.cross()))
}

/// The box's growing rectangle `age` ticks after it opened (`Message_GrowTextbox`).
struct BoxGeometry {
    x0: i16,
    xm: i16,
    xe: i16,
    ya: i16,
    yb: i16,
    cx: i16,
    cy: i16,
}

/// The corners: 11 texels of the 128 x 64 texture, scaled with the box.
const CORNER: i32 = 11;

impl BoxGeometry {
    fn cross(&self) -> [(i16, i16, i16, i16); 3] {
        let (x0, xe, ya, yb, cx, cy) = (self.x0, self.xe, self.ya, self.yb, self.cx, self.cy);
        [(x0, ya + cy, xe, yb - cy), (x0 + cx, ya, xe - cx, ya + cy), (x0 + cx, yb - cy, xe - cx, yb)]
    }
}

fn box_geometry(x: i16, y: i16, age: u32) -> BoxGeometry {
    let i = (age.min(BOX_OPEN_TICKS - 1)) as usize;
    let (w, h) = (256 * GROW_W[i] / 200, 64 * GROW_H[i] / 100);
    // `R_TEXTBOX_X` keeps the centre; `R_TEXTBOX_Y` shifts by half the lost height
    // of the final y scaled by the coefficient.
    let y_t = y as i32;
    let top = y_t + (y_t - (y_t * GROW_H[i] + 50) / 100) / 2;
    let left = x as i32 + 128 - w / 2;
    BoxGeometry {
        x0: left as i16,
        xm: (left + w / 2) as i16,
        xe: (left + w) as i16,
        ya: top as i16,
        yb: (top + h) as i16,
        cx: (CORNER * w / 256) as i16,
        cy: (CORNER * h / 64) as i16,
    }
}

/// The black and blue boxes' alpha `age` ticks after opening (`textboxColorAlphaTarget` 170, a target / 8 a tick).
fn box_alpha(age: u32) -> i32 {
    if age >= BOX_OPEN_TICKS - 1 { 170 } else { 21 * (age as i32 + 1) }
}

/// Draw the textbox background of `kind` with its final top-left at `(x, y)`,
/// `age` ticks after it opened (`BOX_OPEN_TICKS` or more: fully open). The N64
/// draws one rectangle from a 128x64 texture mirrored in X, at the box colour with
/// alpha 170 of 255 for black and blue boxes (`textboxColorAlphaTarget`, rising by
/// a target / 8 a tick while it opens: `Message_GrowTextbox`), 230 for the wooden
/// one, which is drawn opaque. A black or blue box's inside (texel intensity 15)
/// keeps `(255 - alpha) / 255` of the picture: [`darken_picture`] scales it so (the
/// blue box then adds `prim * alpha`); its four rounded 11-texel corners are drawn
/// from the texture as `(back + box) / 2` once or twice.
pub fn draw_textbox(kind: u8, x: i16, y: i16, age: u32) {
    if unsafe { TEXTBOX_BLOB.len() } < 4 {
        return;
    }
    load_textbox(kind);
    let (r, g, b, wooden) = box_style(kind);
    let tpage = TexturePage::new(UI_PAGE_X, UI_PAGE_Y, TextureDepth::Bit4);
    let (clut, layers) = if wooden {
        (BOX_CLUT_WOOD, (age >= 2) as u32)
    } else {
        (BOX_CLUT_BLACK, if age < 2 { 0 } else if age < 6 { 1 } else { 2 })
    };
    let mut mat = TextureMaterial::new(Clut::new(clut.0, clut.1).uv_word(), tpage.uv_word(0));
    if !wooden {
        mat = mat.with_blend_mode(BlendMode::Average);
    }
    let geom = box_geometry(x, y, age);
    let (x0, xm, xe, ya, yb, cx, cy) = (geom.x0, geom.xm, geom.xe, geom.ya, geom.yb, geom.cx, geom.cy);
    let (u0, u1) = (BOX_U, BOX_U + 127);
    let (v0, v1) = (BTN_V, BTN_V + 63);
    if wooden {
        for _ in 0..layers {
            gpu::draw_quad_textured_material(
                [(x0, ya), (xm, ya), (x0, yb), (xm, yb)],
                [(u0, v0), (u1, v0), (u0, v1), (u1, v1)],
                mat,
            );
            // Right half: the same texture mirrored in X.
            gpu::draw_quad_textured_material(
                [(xm, ya), (xe, ya), (xm, yb), (xe, yb)],
                [(u1, v0), (u0, v0), (u1, v1), (u0, v1)],
                mat,
            );
        }
        return;
    }
    for _ in 0..layers {
        let c = CORNER as u8;
        for (sx, sy, us, vs) in [
            (x0, ya, (u0, u0 + c), (v0, v0 + c)),
            (xe - cx, ya, (u0 + c, u0), (v0, v0 + c)),
            (x0, yb - cy, (u0, u0 + c), (v1 - c, v1)),
            (xe - cx, yb - cy, (u0 + c, u0), (v1 - c, v1)),
        ] {
            gpu::draw_quad_textured_material(
                [(sx, sy), (sx + cx, sy), (sx, sy + cy), (sx + cx, sy + cy)],
                [(us.0, vs.0), (us.1, vs.0), (us.0, vs.1), (us.1, vs.1)],
                mat,
            );
        }
    }
    // The inside, as a cross clear of the corners: darkened here unless [`queue_textbox_darken`] put the same
    // darkening into the frame's ordering table.
    let alpha = box_alpha(age);
    let cross = geom.cross();
    let queued = unsafe { DARKEN_QUEUED } == darken_key(kind, x, y, age);
    unsafe { DARKEN_QUEUED = None };
    if !queued {
        if let Some((keep, _)) = textbox_darken(kind, x, y, age) {
            for (a, b0, c, d) in cross {
                darken_picture(a, b0, c, d, keep);
            }
        }
    }
    if (r, g, b) != (0, 0, 0) {
        let add = |v: u8| ((v as i32 * alpha) / 255) as u8;
        for (a, b0, c, d) in cross {
            gpu::draw_tri_flat_blended([(a, b0), (c, b0), (a, d)], add(r), add(g), add(b), BlendMode::Add);
            gpu::draw_tri_flat_blended([(c, b0), (c, d), (a, d)], add(r), add(g), add(b), BlendMode::Add);
        }
    }
}
