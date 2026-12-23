//! Bake the SDK's controller prompts (ink style, 12 px, 4bpp) into the text page, always: the message codes for buttons
//! draw the physical PS1 button each is bound to, and a spare cell holds Start for the title. The tiles come from the vendored SDK module `sdk/buttons.rs` (see
//! `sdk/README.md`); the file in data/fonts remains the unmodified reference.
use std::{env, fs, path::{Path, PathBuf}};

#[allow(dead_code)]
#[path = "sdk/buttons.rs"]
mod buttons;

/// The sixteen 12 px ink tiles in binding bit order, 72 bytes each (three little-endian words a row).
fn tiles() -> Vec<u8> {
    buttons::ALL.iter().flat_map(|b| b.px12(buttons::Style::Ink)).flatten().flat_map(u16::to_le_bytes).collect()
}

pub fn select(root: &Path) {
    let font = root.join("data/fonts/oot.fnt");
    println!("cargo:rerun-if-changed={}", font.display());
    println!("cargo:rerun-if-changed={}", root.join("game/sdk/buttons.rs").display());
    println!("cargo:rerun-if-changed={}", root.join("game/bindings.rs").display());
    println!("cargo:rerun-if-changed={}", root.join("game/sdk/sticks.rs").display());
    let mut blob = fs::read(font).expect("read FNT6");
    bake(&mut blob, &tiles());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("pad.fnt");
    println!("cargo:rerun-if-changed={}", root.join("game/font_unpack.rs").display());
    let packed_path = out.with_extension("packed");
    assert_eq!(blob.len() % 8, 0);
    let mut packed = Vec::new();
    for group in blob.chunks_exact(8) {
        let at = packed.len();
        packed.push(0u8);
        for (i, &byte) in group.iter().enumerate() {
            if byte != 0 {
                packed[at] |= 1 << i;
                packed.push(byte);
            }
        }
    }
    let mut decoded = vec![0xff; blob.len()];
    font_unpack::unpack(&packed, &mut decoded).expect("decode packed font");
    assert_eq!(decoded, blob);
    fs::write(&packed_path, packed).expect("write boot font");
    println!("cargo:rustc-env=OOT_BOOT_FONT={}", packed_path.display());
    fs::write(&out, blob).expect("write private font");
    println!("cargo:rustc-env=OOT_FONT_PATH={}", out.display());
}

#[allow(dead_code)]
#[path = "sdk/sticks.rs"]
mod sticks;
#[allow(dead_code)]
#[path = "bindings.rs"]
mod bind;

/// The message code of the control stick (0xAA) draws the SDK's movement prompt of the analogue stick the port moves Link with.
const STICK_CELL: usize = 10;
const MOVE_STICK: sticks::Stick = if bind::MOVE_ON_LEFT_STICK { sticks::Stick::Left } else { sticks::Stick::Right };
fn stick_tile(stick: sticks::Stick) -> Vec<u8> {
    stick.px12(buttons::Style::Ink).iter().flatten().flat_map(|w| w.to_le_bytes()).collect()
}

/// The bit position of a one-button binding (the tile's index in the module's order).
const fn bit(mask: u16) -> usize {
    match buttons::Button::from_mask(mask) {
        Some(b) => b as usize,
        None => panic!("a prompt needs one button"),
    }
}

// Message byte -> psx_pad::button bit position, through the port's binding table. Generic C, target marker and
// analog stick have no single physical button. Pause tabs use separate art.
const PROMPTS: [(u8, usize); 9] = [
    (0x9f, bit(bind::A)),
    (0xa0, bit(bind::B)),
    (0xa2, bit(bind::L)),
    (0xa3, bit(bind::R)),
    (0xa4, bit(bind::Z)),
    (0xa5, bit(bind::C_UP)),
    (0xa6, bit(bind::C_DOWN)),
    (0xa7, bit(bind::C_LEFT)),
    (0xa8, bit(bind::C_RIGHT)),
];
/// The title's Start prompt: the extra glyphs' cell 12, one of the five no message code uses (`font::draw_start_prompt`).
const START_CELL: usize = 12;
const START: usize = bit(bind::START);
const EXTRA: usize = 144 + 128 * 128 + 16;
/// Where an extra cell's texels start in the blob (eight 16 px cells a row, 64 bytes a texel row).
const fn extra_cell(k: usize) -> usize {
    EXTRA + k / 8 * 16 * 64 + k % 8 * 8
}
fn bake(font: &mut [u8], tiles: &[u8]) {
    assert_eq!(font.len(), EXTRA + 2048);
    assert_eq!(
        &font[..16],
        b"FNT\x06\x10\x10\x10\x08\x20\x60\x41\x1a\x7a\x0e\0\0"
    );
    assert_eq!(tiles.len(), 16 * 72);
    for y in 0..16 {
        let row = extra_cell(START_CELL) + y * 64;
        assert!(font[row..row + 8].iter().all(|&b| b == 0), "the Start prompt's cell is in use");
    }
    for (code, bit) in PROMPTS.into_iter().chain([(0xa0 + START_CELL as u8, START)]) {
        let (base, pitch) = if code == 0x9f {
            (144 + 7 * 16 * 128 + 10 * 8, 128)
        } else {
            let k = usize::from(code - 0xa0);
            assert_eq!(font[EXTRA - 16 + k], if k == START_CELL { 0 } else { 14 });
            (extra_cell(k), 64)
        };
        let tile = &tiles[bit * 72..(bit + 1) * 72];
        put(font, base, pitch, tile);
    }
    // Generic C (0xA1) draws a run of the three bound items. Reuse its
    // former cell for movement when the D-pad isn't assigned to items.
    let dpad: Vec<u8> = buttons::DPad.px12(buttons::Style::Ink).into_iter().flatten().flat_map(u16::to_le_bytes).collect();
    assert_eq!(font[EXTRA - 16 + 1], 14);
    // The three consecutive item keys need a two-pixel gutter. The single
    // movement prompt still uses the stick's advance, even though it draws here.
    font[EXTRA - 16 + 1] = 16;
    put(font, extra_cell(1), 64, &dpad);
    assert_eq!(font[EXTRA - 16 + STICK_CELL], 14);
    put(font, extra_cell(STICK_CELL), 64, &stick_tile(MOVE_STICK));
    // FNT6 cell 11 is reserved for the control card's right stick.
    for y in 0..16 {
        let row = extra_cell(11) + y * 64;
        assert!(font[row..row + 8].iter().all(|&b| b == 0), "right stick cell occupied");
    }
    put(font, extra_cell(11), 64, &stick_tile(sticks::Stick::Right));
    // The direct scheme's cells: a code whose button the scheme moves (`bind::physical`) has a second cell, `DIRECT_SHIFT`
    // cells on, with that button's tile. `font.rs` draws it while the scheme is in force (`DIRECT_CODES` there).
    let mut moved = 0;
    for (code, bit) in PROMPTS {
        let shown = bind::physical(1 << bit, true);
        if shown == 1 << bit {
            continue;
        }
        let cell = usize::from(code - 0xa0) + DIRECT_SHIFT;
        assert!(cell > START_CELL && cell < 16 && (DIRECT_FIRST..DIRECT_FIRST + 3).contains(&code));
        for y in 0..16 {
            let row = extra_cell(cell) + y * 64;
            assert!(font[row..row + 8].iter().all(|&b| b == 0), "a direct prompt's cell is in use");
        }
        let shown = self::bit(shown);
        put(font, extra_cell(cell), 64, &tiles[shown * 72..(shown + 1) * 72]);
        moved += 1;
    }
    assert_eq!(moved, bind::DIRECT.len());
}
/// The codes with a second cell (C-down, C-left, C-right: 0xa6 to 0xa8) and how far on it is: cells 13, 14 and 15.
const DIRECT_FIRST: u8 = 0xa6;
const DIRECT_SHIFT: usize = 7;

/// One 12 px tile (six bytes a row) into a cell of the page.
fn put(font: &mut [u8], base: usize, pitch: usize, tile: &[u8]) {
    {
        assert!(tile.iter().any(|&b| b != 0), "empty button");
        for y in 0..12 {
            let row = &tile[y * 6..y * 6 + 6];
            assert_eq!(
                row[0] & 15 | row[5] >> 4,
                0,
                "button exceeds 10px text advance"
            );
            let dst = base + y * pitch;
            font[dst..dst + 6].copy_from_slice(row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_bound_button_and_stick_cells_change() {
        let mut f = vec![0; 18592];
        f[..16].copy_from_slice(b"FNT\x06\x10\x10\x10\x08\x20\x60\x41\x1a\x7a\x0e\0\0");
        f[EXTRA - 16..EXTRA - 5].fill(14);
        let mut original = f.clone();
        original[EXTRA - 16 + 1] = 16;
        let mut tiles = [0; 16 * 72];
        for (b, tile) in tiles.chunks_exact_mut(72).enumerate() {
            for row in tile.chunks_exact_mut(6) {
                row[1..5].fill(b as u8 + 1);
            }
        }
        bake(&mut f, &tiles);
        for (pos, bit, stride) in [
            (14560, 14, 128),
            (16544, 15, 64),
            (16560, 0, 64),
            (16568, 11, 64),
            (16576, 10, 64),
            (16584, 9, 64),
            (16592, 13, 64),
            (16600, 12, 64),
            (17568, 8, 64),
            (17600, 3, 64),
            // The direct scheme's cells 13, 14, 15: D-pad Down, Left and Right for C-down, C-left and C-right.
            (17608, 6, 64),
            (17616, 7, 64),
            (17624, 5, 64),
        ] {
            for y in 0..12 {
                let p = pos + y * stride + 1;
                assert_eq!(f[p..p + 4], [bit + 1; 4]);
                f[p..p + 4].fill(0);
            }
        }
        for (y, row) in buttons::DPad.px12(buttons::Style::Ink).iter().enumerate() {
            let p = extra_cell(1) + y * 64;
            let expected: Vec<u8> = row.iter().flat_map(|w| w.to_le_bytes()).collect();
            assert_eq!(&f[p..p + 6], &expected);
            f[p..p + 6].fill(0);
        }
        // The stick's cell holds the SDK's movement prompt whatever the tiles passed in.
        for (y, row) in stick_tile(MOVE_STICK).chunks_exact(6).enumerate() {
            let p = extra_cell(STICK_CELL) + y * 64;
            assert_eq!(&f[p..p + 6], row);
            f[p..p + 6].fill(0);
        }
        for (y, row) in stick_tile(sticks::Stick::Right).chunks_exact(6).enumerate() {
            let p = extra_cell(11) + y * 64;
            assert_eq!(&f[p..p + 6], row);
            f[p..p + 6].fill(0);
        }
        assert_eq!(f, original);
    }

    /// SHA-256 (FIPS 180-4), for the vendored file's check below.
    fn sha256(data: &[u8]) -> String {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
            0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
            0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
            0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
            0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
            0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
        ];
        let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
        let mut m = data.to_vec();
        m.push(0x80);
        while m.len() % 64 != 56 {
            m.push(0);
        }
        m.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
        for block in m.chunks_exact(64) {
            let mut w = [0u32; 64];
            for (i, c) in block.chunks_exact(4).enumerate() {
                w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
            }
            let mut v = h;
            for i in 0..64 {
                let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
                let t1 = v[7].wrapping_add(s1).wrapping_add((v[4] & v[5]) ^ (!v[4] & v[6])).wrapping_add(K[i]).wrapping_add(w[i]);
                let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
                let t2 = s0.wrapping_add((v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]));
                v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
            }
            for i in 0..8 {
                h[i] = h[i].wrapping_add(v[i]);
            }
        }
        h.iter().map(|x| format!("{x:08x}")).collect()
    }

    /// The vendored module is the SDK's file, byte for byte (sdk/README.md).
    #[test]
    fn the_vendored_module_is_the_sdks() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sha256(include_bytes!("sdk/buttons.rs")), "ce00266733c5f6d1c7f6892f43170a19881d127c7ea8430bcc65ecfd90e7aa14");
        assert_eq!(sha256(include_bytes!("sdk/sticks.rs")), "0dbde1f4725b0187ffd1f12a705c1efe52f7978627c4bf41a09a65be7d5b0506");
    }

    /// Every prompt cell of the baked page holds the module's own 12 px ink tile of the button it is bound to.
    #[test]
    fn the_baked_cells_are_the_modules_tiles() {
        let mut f = vec![0; 18592];
        f[..16].copy_from_slice(b"FNT\x06\x10\x10\x10\x08\x20\x60\x41\x1a\x7a\x0e\0\0");
        f[EXTRA - 16..EXTRA - 5].fill(14);
        bake(&mut f, &tiles());
        assert_eq!(buttons::ALL[START], buttons::Button::Start);
        assert!(bind::MOVE_ON_LEFT_STICK);
        for (y, row) in sticks::Stick::Left.px12(buttons::Style::Ink).iter().enumerate() {
            let want: Vec<u8> = row.iter().flat_map(|w| w.to_le_bytes()).collect();
            let p = extra_cell(STICK_CELL) + y * 64;
            assert_eq!(f[p..p + 6], want[..], "stick row {y}");
        }
        for (code, bit) in PROMPTS.into_iter().chain([(0xa0 + START_CELL as u8, START)]) {
            let (base, pitch) = if code == 0x9f {
                (144 + 7 * 16 * 128 + 10 * 8, 128)
            } else {
                (extra_cell(usize::from(code - 0xa0)), 64)
            };
            assert_eq!(buttons::ALL[bit] as usize, bit);
            for (y, row) in buttons::ALL[bit].px12(buttons::Style::Ink).iter().enumerate() {
                let want: Vec<u8> = row.iter().flat_map(|w| w.to_le_bytes()).collect();
                assert_eq!(f[base + y * pitch..base + y * pitch + 6], want[..], "code {code:#x} row {y}");
            }
        }
        // Under the direct scheme the three item codes draw the D-pad button the scheme reads for that item.
        use buttons::Button::{Down, Left, Right};
        for (code, item, button) in [(0xa6usize, bind::C_DOWN, Down), (0xa7, bind::C_LEFT, Left), (0xa8, bind::C_RIGHT, Right)] {
            assert_eq!(bind::logical(button.mask(), true), item);
            let base = extra_cell(code - 0xa0 + DIRECT_SHIFT);
            for (y, row) in button.px12(buttons::Style::Ink).iter().enumerate() {
                let want: Vec<u8> = row.iter().flat_map(|w| w.to_le_bytes()).collect();
                assert_eq!(f[base + y * 64..base + y * 64 + 6], want[..], "direct code {code:#x} row {y}");
            }
        }
    }
}

#[path = "font_unpack.rs"]
mod font_unpack;
