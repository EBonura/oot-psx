//! The file select's name entry keyboard (z_file_nameset.c, NTSC English page): the cursor over the 13 x 5 character grid and
//! the backspace / END buttons below it (FileSelect_UpdateKeyboardCursor), and what A, B, START and the C buttons do to the name
//! (the input half of FileSelect_DrawNameEntry). Pure state, so the host tests walk it; `menu.rs` draws it.

/// `FS_KBD_BTN_*`: no button, backspace, END (the English keyboard shows only those two of the five).
pub const KBD_NONE: i32 = -1;
pub const KBD_BACKSPACE: i32 = 3;
pub const KBD_END: i32 = 4;
/// Keys of the English page (gCharPageEng).
pub const KEYS: usize = 65;
/// What a tick sounds (`NA_SE_SY_FSEL_*`): the cursor moved, a character typed or deleted, START or a good END, END without a name.
pub const SFX_CURSOR: u16 = 0x4839;
pub const SFX_DECIDE_S: u16 = 0x483A;
pub const SFX_DECIDE_L: u16 = 0x483B;
pub const SFX_ERROR: u16 = 0x483D;
/// `FILENAME_SPACE` (message.h, NTSC).
const SPACE: u8 = 0xDF;

/// The buttons pressed on this game tick (A, B, START, C-left, C-right).
#[derive(Clone, Copy, Default)]
pub struct Keys {
    pub a: bool,
    pub b: bool,
    pub start: bool,
    pub c_left: bool,
    pub c_right: bool,
}

/// What a tick of the name entry did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Typing,
    /// END with a name: the file is made.
    Named,
    /// B on an empty name: back to the main menu without a file.
    Left,
}

/// FileSelectState's keyboard fields.
#[derive(Clone, Copy)]
pub struct Keyboard {
    /// `fileNames[buttonIndex]`: the name being typed, filename codes.
    pub name: [u8; 8],
    /// `newFileNameCharCount`: where the next character goes.
    pub count: i32,
    pub kbd_x: i32,
    pub kbd_y: i32,
    pub char_index: i32,
    pub kbd_button: i32,
    /// `unk_1CAD6`: the column each button returns the cursor to.
    pub kbd_return: [i32; 5],
    /// The sound of the last tick, 0 for none; a button's goes over the cursor's.
    pub sound: u16,
}

impl Keyboard {
    pub const fn new() -> Self {
        // FileSelect_InitContext: unk_1CAD6 = 0, 3, 6, 8, 10.
        Keyboard { name: [SPACE; 8], count: 0, kbd_x: 0, kbd_y: 0, char_index: 0, kbd_button: KBD_NONE, kbd_return: [0, 3, 6, 8, 10], sound: 0 }
    }

    /// FileSelect_UpdateMainMenu on an empty file: an empty name, the cursor on the first key.
    #[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
    pub fn start(&mut self) {
        self.name = [SPACE; 8];
        self.count = 0;
        self.char_index = 0;
        self.home();
    }

    /// FileSelect_StartNameEntry: once the box is in place the cursor starts at the top left.
    #[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
    pub fn home(&mut self) {
        self.kbd_x = 0;
        self.kbd_y = 0;
        self.kbd_button = KBD_NONE;
    }

    /// One tick: the stick (`dx`, `dy`: -1, 0, 1, up positive) moves the cursor, then the buttons act. `page` is gCharPageEng.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
    pub fn update(&mut self, page: &[u8; KEYS], dx: i32, dy: i32, keys: Keys) -> Typed {
        self.kbd_button = KBD_NONE;
        self.sound = if dx != 0 || dy != 0 { SFX_CURSOR } else { 0 };
        if self.kbd_y != 5 {
            if dx < 0 {
                self.char_index -= 1;
                self.kbd_x -= 1;
                if self.kbd_x < 0 {
                    self.kbd_x = 12;
                    self.char_index = self.kbd_y * 13 + self.kbd_x;
                }
            } else if dx > 0 {
                self.char_index += 1;
                self.kbd_x += 1;
                if self.kbd_x >= 13 {
                    self.kbd_x = 0;
                    self.char_index = self.kbd_y * 13 + self.kbd_x;
                }
            }
        } else if dx < 0 {
            self.kbd_x -= 1;
            if self.kbd_x < 3 {
                self.kbd_x = 4;
            }
        } else if dx > 0 {
            self.kbd_x += 1;
            if self.kbd_x >= 5 {
                self.kbd_x = 3;
            }
        }
        if dy > 0 {
            self.kbd_y -= 1;
            if self.kbd_y < 0 {
                // Not to the bottom row: the columns under the buttons go to them.
                if self.kbd_x < 8 {
                    self.kbd_y = 4;
                    self.char_index = self.kbd_x + 52;
                } else {
                    self.kbd_y = 5;
                    self.char_index += 52;
                    self.to_button();
                }
            } else {
                self.char_index -= 13;
                if self.kbd_y == 4 {
                    self.kbd_x = self.kbd_return[self.kbd_x.clamp(0, 4) as usize];
                    self.char_index = 52 + self.kbd_x;
                }
            }
        } else if dy < 0 {
            self.kbd_y += 1;
            if self.kbd_y >= 6 {
                self.kbd_y = 0;
                self.kbd_x = self.kbd_return[self.kbd_x.clamp(0, 4) as usize];
                self.char_index = self.kbd_x;
            } else {
                self.char_index += 13;
                if self.kbd_y == 5 {
                    if self.kbd_x < 8 {
                        self.kbd_y = 0;
                        self.char_index = self.kbd_x;
                    } else {
                        self.to_button();
                    }
                }
            }
        }
        if self.kbd_y == 5 {
            self.kbd_button = self.kbd_x;
        }

        if keys.start {
            // The cursor goes to END.
            self.sound = SFX_DECIDE_L;
            self.kbd_y = 5;
            self.kbd_x = 4;
        } else if keys.b {
            // B: delete the character before the cursor, or leave once the name is empty.
            if self.count == 7 && self.name[7] != SPACE {
                self.name[7] = SPACE;
            } else {
                self.count -= 1;
                if self.count < 0 {
                    self.count = 0;
                    return Typed::Left;
                }
                self.delete_at_count();
            }
            self.sound = SFX_DECIDE_S;
        } else {
            if self.kbd_y != 5 {
                if keys.a {
                    self.sound = SFX_DECIDE_S;
                    self.name[self.count.clamp(0, 7) as usize] = page[self.char_index.clamp(0, KEYS as i32 - 1) as usize];
                    self.count = (self.count + 1).min(7);
                }
            } else if keys.a {
                if self.kbd_button == KBD_BACKSPACE {
                    self.sound = SFX_DECIDE_S;
                    if self.count == 7 && self.name[7] != SPACE {
                        self.name[7] = SPACE;
                    } else {
                        self.count = (self.count - 1).max(0);
                        self.delete_at_count();
                    }
                } else if self.kbd_button == KBD_END {
                    if self.name.iter().any(|&c| c != SPACE) {
                        self.sound = SFX_DECIDE_L;
                        return Typed::Named;
                    }
                    self.sound = SFX_ERROR;
                }
            }
            // C-right / C-left move the name's cursor.
            if keys.c_right || keys.c_left { self.sound = SFX_CURSOR; }
            if keys.c_right {
                self.count = (self.count + 1).min(7);
            } else if keys.c_left {
                self.count = (self.count - 1).max(0);
            }
        }
        Typed::Typing
    }

    /// From a keyboard column to the button under it (row 5), remembering the column to come back to.
    #[inline(always)]
    fn to_button(&mut self) {
        let column = self.kbd_x;
        let button = if column < 10 { 3 } else { 4 };
        self.kbd_x = button as i32;
        self.kbd_return[button] = column;
    }

    /// The name's character at `count` goes, the rest moving left.
    #[inline(always)]
    fn delete_at_count(&mut self) {
        let mut i = self.count.max(0) as usize;
        while i < 7 {
            self.name[i] = self.name[i + 1];
            i += 1;
        }
        self.name[7] = SPACE;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// gCharPageEng (ovl_file_choose, NTSC 1.2): A..Z, a..z, 1..9, 0, '.', '-', space.
    fn page() -> [u8; KEYS] {
        let mut p = [0u8; KEYS];
        for i in 0..26 {
            p[i] = 0xAB + i as u8;
            p[26 + i] = 0xC5 + i as u8;
        }
        for i in 0..9 {
            p[52 + i] = 1 + i as u8;
        }
        p[61] = 0;
        p[62] = 0xEA;
        p[63] = 0xE4;
        p[64] = SPACE;
        p
    }

    fn cell(k: &Keyboard) -> i32 {
        k.kbd_y << 4 | k.kbd_x
    }

    /// The journeys' New Game prelude (tests/prelude-new-game-file1.toml) types "Link" with these moves; each step names the
    /// cursor cell (OOT_FILE_SELECT_MODE byte 1) it waits for.
    #[test]
    fn the_prelude_route_types_link_and_ends() {
        let page = page();
        let mut k = Keyboard::new();
        k.start();
        let none = Keys::default();
        let a = Keys { a: true, ..Keys::default() };
        // (dx, dy, expected cell after the move); (0, 0) with A types.
        let route: [(i32, i32, i32); 22] = [
            (-1, 0, 0x0C), (-1, 0, 0x0B), (0, 0, -1),
            (0, -1, 0x1B), (0, -1, 0x2B), (-1, 0, 0x2A), (-1, 0, 0x29), (-1, 0, 0x28), (0, 0, -1),
            (0, -1, 0x38), (1, 0, 0x39), (1, 0, 0x3A), (1, 0, 0x3B), (1, 0, 0x3C), (1, 0, 0x30), (0, 0, -1),
            (0, 1, 0x20), (-1, 0, 0x2C), (-1, 0, 0x2B), (-1, 0, 0x2A), (0, 0, -1), (0, 0, -2),
        ];
        for &(dx, dy, want) in route.iter() {
            match want {
                -1 => assert_eq!(k.update(&page, 0, 0, a), Typed::Typing),
                -2 => {}
                _ => {
                    assert_eq!(k.update(&page, dx, dy, none), Typed::Typing);
                    assert_eq!(cell(&k), want, "after ({dx},{dy})");
                }
            }
        }
        // "Link": L, i, n, k.
        assert_eq!(k.name, [0xAB + 11, 0xC5 + 8, 0xC5 + 13, 0xC5 + 10, SPACE, SPACE, SPACE, SPACE]);
        assert_eq!(k.count, 4);
        // START puts the cursor on END; the button is under it from the next tick; A there makes the file.
        assert_eq!(k.update(&page, 0, 0, Keys { start: true, ..Keys::default() }), Typed::Typing);
        assert_eq!((cell(&k), k.kbd_button), (0x54, KBD_NONE));
        assert_eq!(k.update(&page, 0, 0, none), Typed::Typing);
        assert_eq!(k.kbd_button, KBD_END);
        assert_eq!(k.update(&page, 0, 0, a), Typed::Named);
    }

    #[test]
    fn end_needs_a_name_and_b_leaves_an_empty_one() {
        let page = page();
        let mut k = Keyboard::new();
        k.start();
        k.update(&page, 0, 0, Keys { start: true, ..Keys::default() });
        k.update(&page, 0, 0, Keys::default());
        assert_eq!(k.sound, 0);
        assert_eq!(k.update(&page, 0, 0, Keys { a: true, ..Keys::default() }), Typed::Typing);
        assert_eq!(k.sound, SFX_ERROR);
        assert_eq!(k.update(&page, 0, 0, Keys { b: true, ..Keys::default() }), Typed::Left);
    }

    #[test]
    fn the_buttons_row_and_backspace() {
        let page = page();
        let mut k = Keyboard::new();
        k.start();
        let a = Keys { a: true, ..Keys::default() };
        // Type "AB", then down from column 9 of row 4 reaches backspace (columns 8, 9) and back up returns to column 9.
        k.update(&page, 0, 0, a);
        k.update(&page, 1, 0, Keys::default());
        k.update(&page, 0, 0, a);
        assert_eq!((&k.name[..2], k.sound), (&[0xAB, 0xAC][..], SFX_DECIDE_S));
        for _ in 0..4 {
            k.update(&page, 0, -1, Keys::default());
        }
        for _ in 0..8 {
            k.update(&page, 1, 0, Keys::default());
        }
        assert_eq!(cell(&k), 0x49);
        k.update(&page, 0, -1, Keys::default());
        assert_eq!((cell(&k), k.kbd_button), (0x53, KBD_BACKSPACE));
        assert_eq!(k.update(&page, 0, 0, a), Typed::Typing);
        assert_eq!((k.count, k.name[1]), (1, SPACE));
        k.update(&page, 0, 1, Keys::default());
        assert_eq!(cell(&k), 0x49);
        // Down twice from row 4: the button, then past the last row to row 0 at the remembered column.
        k.update(&page, 0, -1, Keys::default());
        k.update(&page, 0, -1, Keys::default());
        assert_eq!(cell(&k), 0x09);
    }
}
