//! The SDK's controller prompts for the cooked HUD, pause and file select art. The tiles come from the vendored SDK module
//! (`game/sdk/buttons.rs`, see `game/sdk/README.md`) and the button of each prompt from the port's one binding table
//! (`game/bindings.rs`): nothing here names a physical button. No tile sheet or palette is stored anywhere.
#[allow(dead_code)]
#[path = "../../../game/sdk/buttons.rs"]
pub mod buttons;
#[allow(dead_code)]
#[path = "../../../game/bindings.rs"]
pub mod bind;

use buttons::{Button, Style};

/// The one button a binding names.
pub fn button(mask: u16) -> Button {
    Button::from_mask(mask).expect("a prompt needs one button")
}

/// A binding's native `n` px tile (12, 16 or 24) as one 4-bit index a texel, row by row.
pub fn tile(mask: u16, n: usize, style: Style) -> Vec<u8> {
    let b = button(mask);
    let words: Vec<u16> = match n {
        12 => b.px12(style).iter().flatten().copied().collect(),
        16 => b.px16(style).iter().flatten().copied().collect(),
        24 => b.px24(style).iter().flatten().copied().collect(),
        _ => panic!("no {n} px tile"),
    };
    (0..n * n).map(|i| (words[i / n * (n / 4) + i % n / 4] >> (i % n % 4 * 4) & 15) as u8).collect()
}

/// Put a tile at `(x, y)` of a `width`-texel wide index picture, every texel of it (clear ones too).
pub fn paste(picture: &mut [u8], width: usize, mask: u16, n: usize, style: Style, x: usize, y: usize) {
    for (i, v) in tile(mask, n, style).into_iter().enumerate() {
        picture[(y + i / n) * width + x + i % n] = v;
    }
}

/// The HUD atlas' eight 16 px colour tiles, four a row from the atlas' corner, in this order (`game/src/hud.rs` `Pad`).
pub const HUD_TILES: [u16; 8] = [bind::A, bind::B, bind::C_LEFT, bind::C_DOWN, bind::C_RIGHT, bind::C_UP, bind::START, bind::STICK_LEFT];
/// The direct scheme's three item prompts (`bind::DIRECT`: D-pad Left, Down, Right; `Pad` tiles 7, 8 and 9). Left is tile 7,
/// Right is drawn as tile 7 mirrored (`stick_right_is_stick_left_mirrored`), Down has this cell of the atlas.
pub const HUD_DIRECT_TILES: [u16; 3] = [bind::physical(bind::C_LEFT, true), bind::physical(bind::C_DOWN, true), bind::physical(bind::C_RIGHT, true)];
pub const HUD_DOWN_CELL: (usize, usize) = (48, 80);
const _: () = assert!(HUD_DIRECT_TILES[0] == HUD_TILES[7] && HUD_DIRECT_TILES[1] == bind::STICK_DOWN && HUD_DIRECT_TILES[2] == bind::STICK_RIGHT);

/// The module's colour palette with the PS1 mask bit on every drawn entry, so one palette serves the opaque draw and the
/// half-transparent one of a disabled button (the bit means nothing to an opaque primitive). Entry 0 stays clear.
pub fn hud_clut() -> [u16; 16] {
    let mut clut = buttons::CLUT;
    for c in &mut clut[1..] {
        *c |= 0x8000;
    }
    clut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_is_the_modules_texels_in_reading_order() {
        for (n, style) in [(12, Style::Ink), (16, Style::Colour), (16, Style::Ink), (24, Style::Ink)] {
            for b in buttons::ALL {
                let t = tile(b.mask(), n, style);
                assert_eq!(t.len(), n * n);
                for y in 0..n {
                    for x in 0..n {
                        let word = match n {
                            12 => b.px12(style)[y][x / 4],
                            16 => b.px16(style)[y][x / 4],
                            _ => b.px24(style)[y][x / 4],
                        };
                        assert_eq!(u16::from(t[y * n + x]), word >> (x % 4 * 4) & 15);
                    }
                }
            }
        }
    }

    /// The shop draws the stick's right prompt as the left one mirrored: the module's two tiles are mirror images.
    #[test]
    fn stick_right_is_stick_left_mirrored() {
        assert_eq!(button(bind::STICK_LEFT), Button::Left);
        let (l, r) = (tile(bind::STICK_LEFT, 16, Style::Colour), tile(bind::STICK_RIGHT, 16, Style::Colour));
        for y in 0..16 {
            for x in 0..16 {
                assert_eq!(l[y * 16 + x], r[y * 16 + 15 - x]);
            }
        }
    }

    #[test]
    fn the_hud_palette_is_the_modules_colours() {
        let clut = hud_clut();
        assert_eq!(clut[0], 0);
        for k in 1..16 {
            assert_eq!(clut[k] & 0x7fff, buttons::CLUT[k]);
            assert_ne!(buttons::CLUT[k], 0);
            assert_eq!(clut[k] >> 15, 1);
        }
    }

    /// The bindings the prompts show, by name (the table is the source; this pins what a player sees).
    #[test]
    fn the_bindings_are_the_ports() {
        use Button::*;
        let table = [(bind::A, Cross), (bind::B, Square), (bind::Z, L1), (bind::R, R1), (bind::L, Select), (bind::START, Start), (bind::C_UP, R2),
            (bind::C_DOWN, Circle), (bind::C_LEFT, Triangle), (bind::C_RIGHT, L2), (bind::STICK_UP, Up), (bind::STICK_RIGHT, Right),
            (bind::STICK_DOWN, Down), (bind::STICK_LEFT, Left)];
        for (mask, b) in table {
            assert_eq!(button(mask), b);
        }
    }
}
