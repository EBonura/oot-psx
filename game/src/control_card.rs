//! Layout shared by New Game and Options. The caller draws the file window
//! before this card and its bound Decide / Cancel strip after it.
use crate::{font, hud};

// Store literal bytes with the retired frontend assets, not in resident RAM.
macro_rules! copy {
    ($s:literal) => {{
        #[link_section = ".rodata.oot_boot_assets"]
        static TEXT: [u8; $s.len()] = *$s;
        // SAFETY: each byte string below is an ASCII literal.
        unsafe { core::str::from_utf8_unchecked(&TEXT) }
    }};
}

#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn line(x: i16, y: i16, text: &str, tint: (u8, u8, u8)) {
    font::draw_message_text(x - font::message_width(text) / 2, y, text, tint, 255);
}

/// Present the pending choice. No pad reads, writes, or save side effects.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
pub fn draw(modern: bool, new_game: bool, sticks: bool, row: u8, hold: bool, sound: u8, saving: bool, session_only: bool) {
    let white = (255, 255, 255);
    let gold = (255, 228, 110);
    let pale = (180, 230, 255);
    if saving || session_only {
        line(160, 94, if saving { copy!(b"Saving settings") } else { copy!(b"Could not save") }, gold);
        line(160, 120, if saving { copy!(b"Do not remove card") } else { copy!(b"For this session only") }, white);
        return;
    }
    line(160, 47, if new_game { copy!(b"Choose controls") } else { copy!(b"Options") }, white);
    let scheme = 76;
    if row != 0 {
        hud::draw_filesel(hud::FS_HIGHLIGHT, 163, if row == 1 { 146 } else { 168 }, 90, 23);
    } else {
        hud::draw_filesel(hud::FS_HIGHLIGHT, if modern { 166 } else { 64 }, scheme - 5, 90, 23);
    }
    line(109, scheme, copy!(b"Classic"), if modern { pale } else { gold });
    line(211, scheme, copy!(b"Modern"), if modern { gold } else { pale });
    let direct = modern && sticks;
    let (jump, camera, items) = if new_game { (105, 125, 145) } else { (97, 113, 129) };
    let label = |y, text| font::draw_message_text(78, y, text, white, 255);
    label(jump, copy!(b"Jump"));
    label(camera, copy!(b"Camera"));
    label(items, copy!(b"Items"));
    if direct {
        icon(7, 202, jump); // Triangle
        icon(11, 202, camera); // right stick
    } else {
        if modern {
            icon(5, 186, jump); // R2
            line(208, jump, copy!(b"+"), pale);
            icon(16, 218, jump); // Cross
        } else {
            line(208, jump, copy!(b"Automatic"), gold);
        }
        line(208, camera, copy!(b"Follow"), gold);
    }
    let offset = if direct { 7 } else { 0 };
    icon(7 + offset, 182, items);
    icon(6 + offset, 202, items);
    icon(8 + offset, 222, items);
    if new_game {
        line(160, 174, copy!(b"Change in Options"), pale);
    } else {
        icon(4, 61, 151); // L1
        label(151, copy!(b"Targeting"));
        line(208, 151, if hold { copy!(b"Hold") } else { copy!(b"Switch") }, gold);
        label(173, copy!(b"Sound"));
        line(208, 173, if sound == 1 { copy!(b"Mono") } else { copy!(b"Stereo") }, gold);
    }
}

// Same SDK ink tiles as the dialogue font. Cross lives in the main atlas,
// the other button cells are in the two rows of FNT6 extras.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn icon(cell: u8, x: i16, y: i16) {
    let (u, v) = if cell == 16 { (160, 112) } else { (128 + (cell % 8) * 16, 192 + (cell / 8) * 16) };
    font::draw_font_cell(u, v, 12, x, y, 12, 12, (255, 255, 255), 255);
}
