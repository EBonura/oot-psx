//! The place-name card shown when Link arrives in a scene (`TitleCard_InitPlaceName`, `TitleCard_Update`, `TitleCard_Draw`).
//!
//! Cooked by `tools/oot-extract` (`place_name.rs`) from the scene's `titleFile` and carried in the scene's own chunk (`scene_data`): the
//! trimmed 4-bit box, whose texels are contrast levels (`A * (2 * I - 15) / 15`, -15 black outline to +15 white). [`load`] puts the box in
//! the HUD page (X 960, u 0, the bottom rows, below the C-item icons and the ammo digits whose columns the widest card reaches) and two
//! palettes beside the heart palettes: the positive levels for an additive pass and the negative ones for a subtractive pass. The N64 blends
//! the texture with the frame by its alpha; the two passes give the same result over a mid-grey frame and the same black and white at
//! the extremes.
//!
//! A boss's name card (`TitleCard_InitBossName`, Gohma's) is the same kind of card in a second box ([`BOSS`]): rows 128..167 of the HUD
//! page, u 0..127, which only the file select's buttons use (uploaded again whenever the front end runs). It rides after Gohma's bank in
//! the bank's chunk, read with the lair; [`boss_start`] and [`boss_update`] are its `TitleCard_Update`, and the HUD draws it with its
//! alpha and intensity ([`draw_boss`]).

use psx_gpu::material::{BlendMode, TextureMaterial};
use psx_gpu::{self as gpu};
use psx_vram::{Clut, TextureDepth, TexturePage, VramRect};

use crate::scene_runtime::TitleCard;
use crate::vram_map;

/// The contrast of each non-zero palette index (`tools/oot-extract/src/place_name.rs` `LEVELS`).
const LEVELS: [i8; 15] = [-15, -13, -11, -9, -7, -5, -3, -1, 3, 5, 7, 9, 11, 13, 15];
const PAGE_X: u16 = 960;
const ADD_CLUT: (u16, u16) = (992, 8);
const SUB_CLUT: (u16, u16) = (1008, 8);
/// The place-name card's box and the boss name card's.
pub const PLACE: usize = 0;
pub const BOSS: usize = 1;
/// Per box: its first row in the HUD page, and the top left corner of the whole texture on screen (the `TitleCard_Init*` centre less
/// half the texture). The place name: rows 232..255 (a card is at most 24 rows), `TitleCard_InitPlaceName(160, 120, 144, 24)`.
/// Gohma's: rows 128..167, `TitleCard_InitBossName(160, 180, 128, 40)`.
const SLOTS: [(u16, i16, i16); 2] = [(232, 160 - 72, 120 - 12), (128, 160 - 64, 180 - 20)];

/// What the last frame's HUD was asked to draw and drew: [alpha asked, box width loaded, 1 when drawn, alpha drawn] (journeys).
#[cfg(feature = "scenecheck")]
#[no_mangle]
pub static mut OOT_PLACE_NAME: [u32; 4] = [0; 4];

/// The boss card (journeys): [alpha, intensity, box width loaded, frames drawn].
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_BOSS_CARD: [u32; 4] = [0; 4];

/// `x0, y0, w, h` of each box's loaded card (w 0: none).
static mut BOX: [[u8; 4]; 2] = [[0; 4]; 2];

/// The place-name card's `TitleCardContext` and the boss card's (journeys read them: delay, duration, alpha, intensity bytes).
#[no_mangle]
pub static mut OOT_TITLE_CARDS: [TitleCard; 2] = [TitleCard::CLEAR; 2];

/// Upload the scene's card (empty: none) and the two palettes. Returns whether the scene has a card.
pub fn load(card: &[u8]) -> bool {
    load_into(PLACE, card)
}

/// Upload a card (empty: none) into box `slot` and the two palettes. Returns whether there is a card.
#[optimize(size)]
pub fn load_into(slot: usize, card: &[u8]) -> bool {
    let row = SLOTS[slot].0;
    if slot == BOSS {
        // SAFETY: single-threaded; a new lair starts with no card showing.
        unsafe { OOT_TITLE_CARDS[BOSS] = TitleCard::CLEAR };
    }
    let Some((head, pixels)) = card.split_at_checked(4) else {
        unsafe { BOX[slot] = [0; 4] };
        return false;
    };
    let (w, h) = (usize::from(head[2]), usize::from(head[3]));
    if pixels.len() < w * h / 2 || w == 0 {
        return false;
    }
    vram_map::put(vram_map::HUD, VramRect::new(PAGE_X, row, (w / 4) as u16, h as u16), &pixels[..w * h / 2]);
    let mut palettes = [[0u8; 32]; 2];
    for (k, level) in LEVELS.iter().enumerate() {
        // The positive levels add, the negative ones subtract: the texel is the magnitude as a grey with the semi-transparency bit set.
        let grey = ((i32::from(level.unsigned_abs()) * 31 + 7) / 15) as u16;
        let colour = (grey | grey << 5 | grey << 10 | 0x8000).to_le_bytes();
        palettes[usize::from(*level < 0)][2 * (k + 1)..2 * (k + 1) + 2].copy_from_slice(&colour);
    }
    for (cell, palette) in [ADD_CLUT, SUB_CLUT].into_iter().zip(&palettes) {
        vram_map::put(vram_map::HUD, VramRect::new(cell.0, cell.1, 16, 1), palette);
    }
    // SAFETY: single-threaded; written here, read by `draw`.
    unsafe { BOX[slot] = [head[0], head[1], head[2], head[3]] };
    #[cfg(feature = "gatelock")]
    if slot == BOSS {
        unsafe { OOT_BOSS_CARD[2] = u32::from(head[2]) };
    }
    true
}

/// `TitleCard_InitBossName`: the boss card shows for 80 ticks, from no delay.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_gohma.text")]
pub fn boss_start() {
    // SAFETY: single-threaded.
    unsafe { OOT_TITLE_CARDS[BOSS] = OOT_TITLE_CARDS[BOSS].start(0) };
    report_boss();
}

/// `TitleCard_Update` of the boss card, once a tick.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_gohma.text")]
pub fn boss_update() {
    // SAFETY: single-threaded.
    unsafe { OOT_TITLE_CARDS[BOSS] = OOT_TITLE_CARDS[BOSS].update() };
    report_boss();
}

#[inline(always)]
fn report_boss() {
    #[cfg(feature = "gatelock")]
    // SAFETY: single-threaded.
    unsafe {
        OOT_BOSS_CARD[0] = u32::from(OOT_TITLE_CARDS[BOSS].alpha);
        OOT_BOSS_CARD[1] = u32::from(OOT_TITLE_CARDS[BOSS].intensity);
    }
}

/// A scene change: `TitleCard_Init`, then `TitleCard_InitPlaceName` with the arrival's 20 tick delay when the entrance shows the card.
pub fn place_start(card: bool) {
    // SAFETY: single-threaded.
    unsafe { OOT_TITLE_CARDS[PLACE] = if card { TitleCard::CLEAR.start(20) } else { TitleCard::CLEAR } };
}

/// `TitleCard_Update` of the place-name card, once a tick.
pub fn place_update() {
    // SAFETY: single-threaded.
    unsafe { OOT_TITLE_CARDS[PLACE] = OOT_TITLE_CARDS[PLACE].update() };
}

/// The place-name card's alpha (0: not shown).
pub fn place_alpha() -> u8 {
    // SAFETY: single-threaded.
    unsafe { OOT_TITLE_CARDS[PLACE].alpha }
}

/// Draw the boss card while it shows (the HUD's last picture before the screen fade).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
pub fn draw_boss() {
    // SAFETY: single-threaded; written by `boss_update`.
    let TitleCard { alpha, intensity, .. } = unsafe { OOT_TITLE_CARDS[BOSS] };
    if alpha != 0 {
        #[cfg(feature = "gatelock")]
        unsafe {
            OOT_BOSS_CARD[3] = OOT_BOSS_CARD[3].wrapping_add(1);
        }
        draw_card(BOSS, alpha, intensity);
    }
}

/// Draw the card at `alpha` (0..255) as the HUD's last picture: both passes modulated by the alpha.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
pub fn draw(alpha: u8) {
    #[cfg(feature = "scenecheck")]
    unsafe {
        OOT_PLACE_NAME[0] = u32::from(alpha);
        OOT_PLACE_NAME[1] = u32::from(BOX[PLACE][2]);
    }
    if alpha != 0 && unsafe { BOX[PLACE][2] } != 0 {
        #[cfg(feature = "scenecheck")]
        unsafe {
            OOT_PLACE_NAME[2] = 1;
            OOT_PLACE_NAME[3] = u32::from(alpha);
        }
    }
    draw_card(PLACE, alpha, 255);
}

/// Draw box `slot`'s card: the white levels added at `alpha` times `intensity` (the primitive colour), the black outline subtracted at
/// `alpha` (`TitleCard_Draw`'s primitive is grey `intensity` with alpha `alpha`: at a low intensity the letters darken).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
fn draw_card(slot: usize, alpha: u8, intensity: u8) {
    // SAFETY: single-threaded; `BOX` is written by `load_into`.
    let [x0, y0, w, h] = unsafe { BOX[slot] };
    let (row, box_x, box_y) = SLOTS[slot];
    if w == 0 || alpha == 0 {
        return;
    }
    let page = TexturePage::new(PAGE_X, 0, TextureDepth::Bit4).uv_word(0);
    let (x, y) = (box_x + i16::from(x0), box_y + i16::from(y0));
    let (w, h) = (i16::from(w), i16::from(h));
    let row = row as u8;
    let sub = (u16::from(alpha) * 128 / 255) as u8;
    let add = (u32::from(alpha) * u32::from(intensity) * 128 / (255 * 255)) as u8;
    for (cell, mode, tint) in [(ADD_CLUT, BlendMode::Add, add), (SUB_CLUT, BlendMode::Subtract, sub)] {
        let material = TextureMaterial::new(Clut::new(cell.0, cell.1).uv_word(), page).with_blend_mode(mode);
        gpu::draw_quad_textured_gouraud_material(
            [(x, y), (x + w, y), (x, y + h), (x + w, y + h)],
            [(0, row), (w as u8 - 1, row), (0, row + h as u8 - 1), (w as u8 - 1, row + h as u8 - 1)],
            [(tint, tint, tint); 4],
            material,
        );
    }
}
