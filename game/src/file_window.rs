//! The file select's main window while a file is opened, copied or erased: the Select mode of z_file_choose.c and the whole of
//! z_file_copy_erase.c. The buttons slide and fade over eight game ticks a step, a copied file's info box slides down from under its
//! source, an erased file drops out of the window. Pure state, so the host tests walk it; `menu.rs` draws it and works the card.

/// `FS_TITLE_*`.
pub const TITLE_SELECT: u8 = 0;
pub const TITLE_OPEN: u8 = 1;
pub const TITLE_COPY_FROM: u8 = 2;
pub const TITLE_COPY_TO: u8 = 3;
pub const TITLE_COPY_CONFIRM: u8 = 4;
pub const TITLE_COPIED: u8 = 5;
pub const TITLE_ERASE: u8 = 6;
pub const TITLE_ERASE_CONFIRM: u8 = 7;
pub const TITLE_ERASED: u8 = 8;
/// The warning labels of the picks, after the main menu's three (`FS_WARNING_FILE_EMPTY`, `FS_WARNING_FILE_IN_USE`).
pub const WARN_EMPTY: u8 = 4;
pub const WARN_IN_USE: u8 = 5;
/// `NA_SE_SY_FSEL_CURSOR`, `_DECIDE_L`, `_CLOSE`, `_ERROR`, `NA_SE_EV_DIAMOND_SWITCH`, `NA_SE_OC_ABYSS`.
pub const SFX_CURSOR: u16 = 0x4839;
pub const SFX_DECIDE_L: u16 = 0x483B;
pub const SFX_CLOSE: u16 = 0x483C;
pub const SFX_ERROR: u16 = 0x483D;
pub const SFX_SWITCH: u16 = 0x28BA;
pub const SFX_ABYSS: u16 = 0x5801;

/// The pick's fourth button (`FS_BTN_COPY_QUIT`, `FS_BTN_ERASE_QUIT`), and `ActionButtonIndex`.
pub const QUIT: usize = 3;
/// [`Window::alphas`]' bits; the first four are file 1's.
const FILE: u32 = 1;
const BOX: u32 = 1 << 3;
const NAME: u32 = 1 << 6;
const INFO: u32 = 1 << 9;
const COPY: u32 = 1 << 12;
const ERASE: u32 = 1 << 13;
const YES: u32 = 1 << 14;
const LEAVE: u32 = 1 << 15;
const OPTION: u32 = 1 << 16;
const MAIN: u32 = COPY | ERASE | OPTION;
/// `sChooseFileYOffsets`, `D_8081248C`, `D_808124A4`, and the way up for a file (`fileYOffsets`, `D_808124AC`).
#[cfg_attr(target_arch = "mips", link_section = ".rodata.oot_boot_assets")]
static PICK_Y: [i32; 5] = [-48, -48, -48, -24, -24];
#[cfg_attr(target_arch = "mips", link_section = ".rodata.oot_boot_assets")]
static DEST_Y: [[i32; 3]; 3] = [[0, -48, -48], [-64, 16, -48], [-64, -64, 32]];
#[cfg_attr(target_arch = "mips", link_section = ".rodata.oot_boot_assets")]
static COPY_Y: [i32; 3] = [-56, -40, -24];
#[cfg_attr(target_arch = "mips", link_section = ".rodata.oot_boot_assets")]
static TOP_Y: [i32; 3] = [0, 16, 32];

/// `CM_MAIN_MENU` and the copy and erase modes, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Step {
    Main,
    SetupSource,
    Source,
    SetupDest1,
    SetupDest2,
    Dest,
    ExitToSource1,
    ExitToSource2,
    SetupCopyConfirm1,
    SetupCopyConfirm2,
    CopyConfirm,
    ReturnToDest,
    CopyAnim1,
    CopyAnim2,
    CopyAnim3,
    CopyAnim4,
    CopyAnim5,
    CopyToMain,
    SetupErase,
    EraseSelect,
    SetupEraseConfirm1,
    SetupEraseConfirm2,
    EraseConfirm,
    ExitToErase1,
    ExitToErase2,
    EraseAnim1,
    EraseAnim2,
    EraseAnim3,
    EraseToMain,
}

/// Where a moving step takes the buttons: nowhere, the pick's places, the copy's places for its source, the main menu's, or one file to
/// its place in the copy's confirmation, at the top, or in the pick.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Slide { None, Pick, Dest, Home, CopyRow, Top, PickRow }
/// The files a step leaves alone while the others fade.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Keep { None, From, Both, First }
/// A step of eight ticks: what fades in and out (the file bits are the source's, the copy's or both files'), what slides, what comes next.
#[derive(Clone, Copy)]
struct Move {
    step: Step,
    next: Step,
    slide: Slide,
    /// The other files: 1 in, -1 out, 0 as they are.
    others: i8,
    keep: Keep,
    /// The new title's alpha a tick; [`OUT`] is the old one going alone.
    title: u8,
    /// Its fades out go twice as fast.
    fast: bool,
    /// The cursor afterwards.
    cursor: Option<u8>,
    /// 0 the source's bits, 1 the copy's, 2 both.
    who: u8,
    up: u32,
    down: u32,
}
const OUT: u8 = 1;
const STILL: Move = Move { step: Step::Main, next: Step::Main, slide: Slide::None, others: 0, keep: Keep::None, title: 0, fast: false, cursor: None, who: 0, up: 0, down: 0 };
const AT_QUIT: Option<u8> = Some(QUIT as u8);
#[cfg_attr(target_arch = "mips", link_section = ".rodata.oot_boot_assets")]
static MOVES: [Move; 21] = [
    Move { step: Step::SetupSource, next: Step::Source, slide: Slide::Pick, title: 31, cursor: AT_QUIT, up: LEAVE, down: MAIN, ..STILL },
    Move { step: Step::SetupErase, next: Step::EraseSelect, slide: Slide::Pick, title: 31, fast: true, cursor: AT_QUIT, up: LEAVE, down: MAIN, ..STILL },
    Move { step: Step::SetupDest1, next: Step::SetupDest2, slide: Slide::Dest, title: 31, down: BOX, ..STILL },
    Move { step: Step::SetupDest2, next: Step::Dest, cursor: AT_QUIT, up: INFO, ..STILL },
    Move { step: Step::ExitToSource1, next: Step::ExitToSource2, up: BOX, down: INFO | YES, ..STILL },
    Move { step: Step::ExitToErase1, next: Step::ExitToErase2, up: BOX, down: INFO | YES, ..STILL },
    Move { step: Step::ExitToSource2, next: Step::Source, slide: Slide::Pick, title: 31, cursor: AT_QUIT, ..STILL },
    Move { step: Step::SetupCopyConfirm1, next: Step::SetupCopyConfirm2, slide: Slide::CopyRow, others: -1, keep: Keep::Both, title: 31, ..STILL },
    Move { step: Step::SetupCopyConfirm2, next: Step::CopyConfirm, cursor: Some(1), up: YES, ..STILL },
    Move { step: Step::ReturnToDest, next: Step::Dest, slide: Slide::Dest, others: 1, keep: Keep::Both, title: 31, cursor: AT_QUIT, down: YES, ..STILL },
    Move { step: Step::CopyAnim1, next: Step::CopyAnim2, title: OUT, down: YES | LEAVE, ..STILL },
    Move { step: Step::CopyAnim2, next: Step::CopyAnim3, title: 31, who: 1, up: INFO | NAME, ..STILL },
    // `buttonIndex` is still Yes, 0: the main menu starts on file 1.
    Move { step: Step::CopyAnim4, next: Step::CopyAnim5, title: OUT, cursor: Some(0), who: 2, up: BOX, down: INFO, ..STILL },
    // File 1 is passed over (it is `buttonIndex`): if it was neither of the two, it comes back with the last tick.
    Move { step: Step::CopyAnim5, slide: Slide::Home, others: 1, keep: Keep::First, title: 31, up: MAIN, ..STILL },
    Move { step: Step::CopyToMain, slide: Slide::Home, title: 31, up: MAIN, down: LEAVE, ..STILL },
    Move { step: Step::EraseToMain, slide: Slide::Home, title: 31, fast: true, up: MAIN, down: LEAVE, ..STILL },
    // Copy, Erase and Options come back with the last tick.
    Move { step: Step::EraseAnim3, slide: Slide::Home, others: 1, title: 31, ..STILL },
    Move { step: Step::SetupEraseConfirm1, next: Step::SetupEraseConfirm2, slide: Slide::Top, others: -1, keep: Keep::From, title: 15, down: BOX, ..STILL },
    Move { step: Step::SetupEraseConfirm2, next: Step::EraseConfirm, title: 15, cursor: Some(1), up: YES | INFO, ..STILL },
    Move { step: Step::ExitToErase2, next: Step::EraseSelect, slide: Slide::PickRow, others: 1, keep: Keep::From, title: 31, cursor: AT_QUIT, ..STILL },
    Move { step: Step::EraseAnim1, next: Step::EraseAnim2, title: 31, down: INFO | YES | LEAVE, ..STILL },
];

/// What the caller does after a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    None,
    /// Yes to the copy: write it, then [`Window::copied`].
    Copy,
    /// Yes to the erase (the pad shakes); the file is still there.
    EraseAsked,
    /// The file has dropped out of the window: erase it, then [`Window::erased`].
    Erase,
}

/// FileSelectState's fields for the window's contents.
pub struct Window {
    pub step: Step,
    /// `actionTimer`, `sEraseDelayTimer` and `D_80813800`.
    pub timer: i32,
    delay: i32,
    fall: i32,
    /// `buttonIndex`: in a pick 0..2 the files and 3 Quit, in a confirmation 0 Yes and 1 Quit, back in the main menu its button.
    pub cursor: usize,
    /// `selectedFileIndex`, `copyDestFileIndex`.
    pub from: usize,
    pub to: usize,
    /// `titleLabel`, `nextTitleLabel`, `titleAlpha`.
    title: [u8; 2],
    title_alpha: [i32; 2],
    /// `buttonYOffsets` (the files, then Copy or Yes, Erase or Quit) and `fileNamesY`.
    pub y: [i32; 5],
    names_y: [i32; 3],
    /// `fileButtonAlpha`, `nameBoxAlpha`, `nameAlpha` and `fileInfoAlpha` (three each), `actionButtonAlpha` (four) and `optionButtonAlpha`:
    /// each bit of [`FILE`] to [`OPTION`] is one of them.
    alphas: [i32; 17],
    /// `connectorAlpha`.
    connector: [i32; 3],
    /// `warningLabel` (0 none) and `warningButtonIndex`.
    pub warning: u8,
    pub warning_at: usize,
    /// The sound of the last tick, 0 for none.
    pub sound: u16,
}

impl Window {
    /// The main menu with the files in `used`.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size), link_section = ".text.oot_boot")]
    pub fn main_menu(&mut self, used: [bool; 3]) {
        self.step = Step::Main;
        self.timer = 8;
        self.title = [TITLE_SELECT; 2];
        self.title_alpha = [255, 0];
        self.y = [0; 5];
        self.names_y = [0; 3];
        self.warning = 0;
        let mut lit = FILE * 7 | MAIN;
        for i in 0..3 {
            self.connector[i] = 0;
            if used[i] {
                lit |= (BOX | NAME) << i;
                self.connector[i] = 255;
            }
        }
        self.alphas = [0; 17];
        self.fade(lit, 200);
    }

    /// A on Copy or on Erase in the main menu.
    #[inline(always)]
    pub fn begin(&mut self, erase: bool) {
        self.timer = 8;
        (self.step, self.title[1]) = if erase { (Step::SetupErase, TITLE_ERASE) } else { (Step::SetupSource, TITLE_COPY_FROM) };
    }

    /// The screen draws a part whole or not at all, from halfway through its fade.
    #[inline(always)]
    fn shown(&self, at: usize) -> bool {
        self.alphas.get(at).is_some_and(|&alpha| alpha > 100)
    }
    #[inline(always)]
    pub fn shows_file(&self, i: usize) -> bool {
        self.shown(i)
    }
    #[inline(always)]
    pub fn shows_box(&self, i: usize) -> bool {
        self.shown(3 + i)
    }
    #[inline(always)]
    pub fn shows_name(&self, i: usize) -> bool {
        self.shown(6 + i)
    }
    #[inline(always)]
    pub fn shows_connector(&self, i: usize) -> bool {
        self.connector[i] > 131
    }
    #[inline(always)]
    pub fn shows_info(&self, i: usize) -> bool {
        self.shown(9 + i)
    }
    /// 0 Copy, 1 Erase, 2 Yes, 3 Quit.
    #[inline(always)]
    pub fn shows_action(&self, i: usize) -> bool {
        self.shown(12 + i)
    }
    #[inline(always)]
    pub fn shows_options(&self) -> bool {
        self.shown(16)
    }

    /// The title on the screen; none between the question and the news of a copy.
    #[inline(always)]
    pub fn title(&self) -> Option<u8> {
        let k = usize::from(self.title_alpha[1] > self.title_alpha[0]);
        (self.title_alpha[k] > 127).then_some(self.title[k])
    }

    /// The top of file `i`'s info box, and of its name (`FileSelect_SetWindowContentVtx`).
    #[inline(always)]
    pub fn info_top(&self, i: usize) -> i32 {
        self.names_y[i] + 44
    }
    pub fn name_top(&self, i: usize) -> i32 {
        let slot = 44 - 16 * i as i32 + self.y[i];
        match self.step {
            Step::CopyAnim2 if i == self.to => self.names_y[i] + 44,
            Step::CopyAnim3 | Step::CopyAnim4 if i == self.to => slot,
            _ => slot + self.names_y[i],
        }
    }

    #[inline(always)]
    pub fn picking(&self) -> bool {
        matches!(self.step, Step::Source | Step::Dest | Step::EraseSelect)
    }
    #[inline(always)]
    pub fn confirming(&self) -> bool {
        matches!(self.step, Step::CopyConfirm | Step::EraseConfirm)
    }

    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size), link_section = ".text.oot_boot")]
    fn slide(&mut self, to: &[i32]) {
        for (y, &to) in self.y.iter_mut().zip(to) {
            let step = (*y - to).abs() / self.timer.max(1);
            *y += if *y >= to { -step } else { step };
        }
    }
    /// One button, the others where they are.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size), link_section = ".text.oot_boot")]
    fn slide_one(&mut self, i: usize, to: i32) {
        let mut all = self.y;
        all[i] = to;
        self.slide(&all);
    }
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size), link_section = ".text.oot_boot")]
    fn fade_title(&mut self, by: i32) {
        self.title_alpha[0] = (self.title_alpha[0] - by).max(0);
        self.title_alpha[1] = (self.title_alpha[1] + by).min(255);
    }
    #[inline(always)]
    fn settle_title(&mut self) {
        self.title[0] = self.title[1];
        self.title_alpha = [255, 0];
    }
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size), link_section = ".text.oot_boot")]
    fn go(&mut self, step: Step, title: u8) {
        self.title[1] = title;
        self.step = step;
    }
    /// The parts of `mask`, by `by` a tick.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size), link_section = ".text.oot_boot")]
    fn fade(&mut self, mask: u32, by: i32) {
        for (i, alpha) in self.alphas.iter_mut().enumerate() {
            if mask >> i & 1 != 0 {
                *alpha = (*alpha + by).clamp(0, 200);
            }
        }
    }
    /// Every file but those of `keep` (bits), each with its name and connector.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size), link_section = ".text.oot_boot")]
    fn fade_files(&mut self, keep: u32, sign: i32, used: [bool; 3]) {
        self.fade(!keep & 7, 25 * sign);
        for i in 0..3 {
            if keep >> i & 1 == 0 && used[i] {
                self.alphas[3 + i] = self.alphas[i];
                self.alphas[6 + i] = self.alphas[i];
                self.connector[i] = (self.connector[i] + 31 * sign).clamp(0, 255);
            }
        }
    }
    /// One tick of an eight-tick step; true on its last.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
    fn passed(&mut self) -> bool {
        self.timer -= 1;
        if self.timer <= 0 {
            self.timer = 8;
            return true;
        }
        false
    }
    /// [`Window::passed`] for a step that brings its new title in, by `by` a tick.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
    fn titled(&mut self, by: i32) -> bool {
        self.fade_title(by);
        let done = self.passed();
        if done {
            self.settle_title();
        }
        done
    }

    /// `FileSelect_FadeMainToSelect`, `_MoveSelectedFileToTop`, `_FadeInFileInfo` (`phase` 0, 1, 2) for file `i`; true as one ends.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size), link_section = ".text.oot_boot")]
    pub fn select_in(&mut self, phase: u8, i: usize, used: [bool; 3]) -> bool {
        match phase {
            0 => {
                self.title[1] = TITLE_OPEN;
                self.fade_files(1 << i, -1, used);
                self.fade(MAIN, -25);
                self.titled(31)
            }
            1 => {
                self.slide_one(i, TOP_Y[i]);
                let done = self.passed() || self.y[i] == TOP_Y[i];
                if done {
                    self.timer = 8;
                    self.y[3] = -24;
                    self.y[4] = -24;
                }
                done
            }
            _ => {
                // The info box with Yes and Quit, against the name box.
                self.fade(INFO << i | YES | LEAVE, 25);
                self.fade(BOX << i, -50);
                self.passed()
            }
        }
    }

    /// `FileSelect_FadeOutFileInfo`, `_MoveSelectedFileToSlot` (`phase` 0, 1); true as one ends.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size), link_section = ".text.oot_boot")]
    pub fn select_out(&mut self, phase: u8, i: usize, used: [bool; 3]) -> bool {
        if phase == 0 {
            self.fade(INFO << i | YES | LEAVE, -25);
            self.fade(BOX << i, 25);
            let done = self.passed();
            if done {
                self.y[3] = 0;
                self.y[4] = 0;
                self.title[1] = TITLE_SELECT;
            }
            return done;
        }
        self.slide_one(i, 0);
        self.fade_files(1 << i, 1, used);
        self.fade(MAIN, 25);
        self.titled(31)
    }

    /// The copy the card was asked for (`Sram_CopySave`): the animation, or back to the pick if the card would not take it.
    #[inline(always)]
    pub fn copied(&mut self, done: bool) {
        self.timer = 8;
        if done {
            self.fade((INFO | NAME) << self.to, -200);
            self.go(Step::CopyAnim1, TITLE_COPIED);
        } else {
            self.go(Step::ReturnToDest, TITLE_COPY_TO);
        }
    }

    /// The file is off the card: "File erased." for ninety ticks. If the card would not do it, the main menu again.
    #[inline(always)]
    pub fn erased(&mut self, done: bool, used: [bool; 3]) {
        if !done {
            self.cursor = 0;
            return self.main_menu(used);
        }
        let i = self.from;
        self.connector[i] = 0;
        self.fade((INFO | BOX | NAME) << i, -200);
        self.settle_title();
        self.timer = 90;
        self.step = Step::EraseAnim2;
    }

    /// One tick of a moving step; true on its last.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size), link_section = ".text.oot_boot")]
    fn advance(&mut self, used: [bool; 3]) -> bool {
        let Some(m) = MOVES.iter().find(|m| m.step == self.step) else { return false };
        let (from, to) = (self.from, self.to);
        let mut all = self.y;
        match m.slide {
            Slide::Pick => all = PICK_Y,
            Slide::Home => all = [0; 5],
            Slide::Dest => all[..3].copy_from_slice(&DEST_Y[from]),
            Slide::CopyRow => all[to] = COPY_Y[to],
            Slide::Top => all[from] = TOP_Y[from],
            Slide::PickRow => all[from] = PICK_Y[from],
            Slide::None => {}
        }
        self.slide(&all);
        for (k, i) in [from, to].into_iter().enumerate() {
            if m.who == 2 || usize::from(m.who) == k {
                let bits = |mask: u32| (mask & 0xFFF) << i | mask & !0xFFF;
                self.fade(bits(m.up), 25);
                self.fade(bits(m.down), if m.fast { -50 } else { -25 });
            }
        }
        if m.others != 0 {
            let keep = match m.keep { Keep::None => 0, Keep::From => 1 << from, Keep::Both => 1 << from | 1 << to, Keep::First => 1 };
            self.fade_files(keep, i32::from(m.others), used);
        }
        if m.title == OUT {
            self.title_alpha[0] = (self.title_alpha[0] - 31).max(0);
        } else {
            self.fade_title(i32::from(m.title));
        }
        if !self.passed() {
            return false;
        }
        if m.title == OUT {
            self.title_alpha[0] = 0;
        } else if m.title != 0 && m.step != Step::SetupEraseConfirm1 {
            self.settle_title();
        }
        if let Some(cursor) = m.cursor {
            self.cursor = usize::from(cursor);
        }
        self.step = m.next;
        if m.next == Step::Main {
            self.main_menu(used);
        }
        true
    }

    /// One game tick of a copy or an erase. `accept` is A or START, `back` B, `dy` the stick (up positive).
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size), link_section = ".text.oot_boot")]
    pub fn tick(&mut self, accept: bool, back: bool, dy: i32, used: [bool; 3]) -> Act {
        self.sound = 0;
        let (from, to, step) = (self.from, self.to, self.step);
        if self.picking() {
            self.pick(accept, back, dy, used);
        } else if self.confirming() {
            let erase = step == Step::EraseConfirm;
            if back || accept && self.cursor != 0 {
                self.sound = SFX_CLOSE;
                let (step, title) = if erase { (Step::ExitToErase1, TITLE_ERASE) } else { (Step::ReturnToDest, TITLE_COPY_TO) };
                self.go(step, title);
            } else if accept {
                if !erase {
                    self.sound = SFX_DECIDE_L;
                    return Act::Copy;
                }
                self.sound = SFX_SWITCH;
                self.connector[from] = 0;
                self.delay = 15;
                self.fall = 1;
                self.go(Step::EraseAnim1, TITLE_ERASED);
                return Act::EraseAsked;
            } else if dy != 0 {
                self.sound = SFX_CURSOR;
                self.cursor ^= 1;
            }
        } else if step == Step::CopyAnim3 {
            if self.timer == 75 {
                self.connector[to] = 255;
                self.sound = SFX_SWITCH;
            }
            self.timer -= 1;
            if self.timer < 74 && (accept || back || self.timer == 0) {
                self.sound = SFX_DECIDE_L;
                self.timer = 8;
                self.go(Step::CopyAnim4, TITLE_SELECT);
            }
        } else if step == Step::EraseAnim2 {
            self.timer -= 1;
            if accept || back || self.timer == 0 {
                self.sound = SFX_CLOSE;
                self.y[3] = 0;
                self.timer = 8;
                self.cursor = 0;
                self.go(Step::EraseAnim3, TITLE_SELECT);
            }
        } else if step == Step::EraseAnim1 && self.delay != 0 {
            self.delay -= 1;
            if self.delay == 0 {
                self.sound = SFX_ABYSS;
            }
        } else {
            if step == Step::CopyAnim2 {
                self.names_y[to] -= (self.names_y[to] + 56).abs() / self.timer.max(1);
            } else if step == Step::EraseAnim1 {
                self.names_y[from] -= self.fall;
                self.fall += 2;
            }
            if self.advance(used) {
                if step == Step::CopyAnim2 {
                    self.timer = 90;
                } else if step == Step::CopyAnim4 {
                    self.names_y[to] = 0;
                    self.y[3] = 0;
                } else if step == Step::EraseAnim1 {
                    return Act::Erase;
                }
            }
        }
        Act::None
    }

    /// The cursor in a pick: the three files and Quit.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size), link_section = ".text.oot_boot")]
    fn pick(&mut self, accept: bool, back: bool, dy: i32, used: [bool; 3]) {
        let (dest, erase) = (self.step == Step::Dest, self.step == Step::EraseSelect);
        let i = self.cursor;
        if back || accept && i == QUIT {
            self.sound = SFX_CLOSE;
            if dest {
                return self.go(Step::ExitToSource1, TITLE_COPY_FROM);
            }
            self.warning = 0;
            // Copy or Erase in the main menu.
            self.cursor = 3 + usize::from(erase);
            return self.go(if erase { Step::EraseToMain } else { Step::CopyToMain }, TITLE_SELECT);
        }
        if accept {
            if used[i] == dest {
                self.sound = SFX_ERROR;
                return;
            }
            self.sound = SFX_DECIDE_L;
            *(if dest { &mut self.to } else { &mut self.from }) = i;
            let (step, title) = if dest {
                (Step::SetupCopyConfirm1, TITLE_COPY_CONFIRM)
            } else if erase {
                (Step::SetupEraseConfirm1, TITLE_ERASE_CONFIRM)
            } else {
                (Step::SetupDest1, TITLE_COPY_TO)
            };
            return self.go(step, title);
        }
        if dy != 0 {
            self.sound = SFX_CURSOR;
            let by = if dy > 0 { 3 } else { 1 };
            self.cursor = (i + by) & 3;
            // The file a copy comes from is passed over.
            if dest && self.cursor == self.from {
                self.cursor = (self.cursor + by) & 3;
            }
        }
        let i = self.cursor;
        if i != QUIT {
            self.warning_at = i;
            self.warning = if used[i] != dest { 0 } else if dest { WARN_IN_USE } else { WARN_EMPTY };
        } else if erase {
            // Only the erase's Quit takes the label away; a copy's keeps the last one.
            self.warning = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USED: [bool; 3] = [true, false, true];

    fn window() -> Window {
        // SAFETY: every field is an integer, an array of them, or `Step`, whose zero is `Main`.
        let mut w: Window = unsafe { core::mem::zeroed() };
        w.main_menu(USED);
        w
    }
    /// Ticks until the step changes; how many.
    fn pass(w: &mut Window, used: [bool; 3]) -> u32 {
        let step = w.step;
        for n in 1..200 {
            w.tick(false, false, 0, used);
            if w.step != step {
                return n;
            }
        }
        panic!("{step:?} never ends");
    }

    #[test]
    fn a_copy_runs_the_originals_steps() {
        let mut w = window();
        w.begin(false);
        assert_eq!(pass(&mut w, USED), 8);
        assert_eq!((w.step, w.cursor, w.title(), w.y), (Step::Source, QUIT, Some(TITLE_COPY_FROM), PICK_Y));
        assert!(!w.shows_action(0) && !w.shows_options() && w.shows_action(3));
        // Up from Quit is file 3, then the empty file 2: its label, and an error on A. A copy's Quit keeps the label.
        w.tick(false, false, 1, USED);
        w.tick(false, false, 1, USED);
        assert_eq!((w.cursor, w.warning, w.warning_at), (1, WARN_EMPTY, 1));
        w.tick(true, false, 0, USED);
        assert_eq!((w.step, w.sound), (Step::Source, SFX_ERROR));
        w.tick(false, false, -1, USED);
        assert_eq!((w.cursor, w.warning), (2, 0));
        w.tick(true, false, 0, USED);
        assert_eq!((w.step, w.sound), (Step::SetupDest1, SFX_DECIDE_L));
        assert_eq!((pass(&mut w, USED), pass(&mut w, USED)), (8, 8));
        assert_eq!((w.step, w.title(), &w.y[..3]), (Step::Dest, Some(TITLE_COPY_TO), &DEST_Y[2][..]));
        assert!(w.shows_info(2) && !w.shows_box(2) && w.shows_name(2) && w.name_top(2) == 44);
        // File 3 is passed over; file 1 is in use.
        w.tick(false, false, 1, USED);
        assert_eq!((w.cursor, w.warning), (1, 0));
        w.tick(false, false, 1, USED);
        assert_eq!((w.cursor, w.warning), (0, WARN_IN_USE));
        w.tick(false, false, -1, USED);
        w.tick(true, false, 0, USED);
        assert_eq!((pass(&mut w, USED), pass(&mut w, USED)), (8, 8));
        assert_eq!((w.step, w.cursor, w.title(), w.y[1]), (Step::CopyConfirm, 1, Some(TITLE_COPY_CONFIRM), -40));
        assert!(!w.shows_file(0) && w.shows_file(1) && w.shows_action(2));
        w.tick(false, false, 1, USED);
        assert_eq!(w.tick(true, false, 0, USED), Act::Copy);
        w.copied(true);
        let used = [true; 3];
        assert_eq!(pass(&mut w, used), 8);
        assert_eq!(w.title(), None);
        assert_eq!(pass(&mut w, used), 8);
        // Both boxes, the copy's name in its row, and the connector fifteen ticks later with its sound.
        assert_eq!((w.title(), w.info_top(1), w.name_top(1), w.shows_info(1)), (Some(TITLE_COPIED), -12, -12, true));
        let mut heard = 0;
        for n in 1..=16 {
            w.tick(true, false, 0, used);
            if w.sound == SFX_SWITCH {
                heard = n;
            }
        }
        assert_eq!((heard, w.step, w.shows_connector(1)), (16, Step::CopyAnim3, true));
        w.tick(true, false, 0, used);
        assert_eq!((w.step, w.sound), (Step::CopyAnim4, SFX_DECIDE_L));
        assert_eq!((pass(&mut w, used), pass(&mut w, used)), (8, 8));
        assert_eq!((w.step, w.cursor, w.y, w.title()), (Step::Main, 0, [0; 5], Some(TITLE_SELECT)));
        assert!((0..3).all(|i| w.shows_file(i) && w.shows_box(i) && w.shows_name(i) && w.shows_connector(i) && !w.shows_info(i)));
    }

    #[test]
    fn an_erased_file_drops_out_before_it_is_erased() {
        let mut w = window();
        w.begin(true);
        assert_eq!(pass(&mut w, USED), 8);
        assert_eq!((w.step, w.title()), (Step::EraseSelect, Some(TITLE_ERASE)));
        w.tick(false, false, -1, USED);
        w.tick(true, false, 0, USED);
        assert_eq!((w.from, pass(&mut w, USED), pass(&mut w, USED)), (0, 8, 8));
        // Quit, and the pick again.
        w.tick(true, false, 0, USED);
        assert_eq!((w.step, w.sound), (Step::ExitToErase1, SFX_CLOSE));
        assert_eq!((pass(&mut w, USED), pass(&mut w, USED), w.step, w.y), (8, 8, Step::EraseSelect, PICK_Y));
        w.tick(false, false, -1, USED);
        w.tick(true, false, 0, USED);
        pass(&mut w, USED);
        pass(&mut w, USED);
        assert_eq!((w.step, w.title()), (Step::EraseConfirm, Some(TITLE_ERASE_CONFIRM)));
        w.tick(false, false, 1, USED);
        assert_eq!((w.tick(true, false, 0, USED), w.sound), (Act::EraseAsked, SFX_SWITCH));
        // Fifteen ticks still, then 1, 3, 5... down for eight.
        for n in 1..=15 {
            assert_eq!(w.tick(true, false, 0, USED), Act::None);
            assert_eq!((w.sound == SFX_ABYSS, w.info_top(0)), (n == 15, 44));
        }
        for n in 1..=8 {
            assert_eq!(w.tick(false, false, 0, USED), if n == 8 { Act::Erase } else { Act::None });
            assert_eq!(w.info_top(0), 44 - n * n);
        }
        let used = [false, false, true];
        w.erased(true, used);
        assert_eq!((w.title(), w.shows_file(0), w.shows_name(0), w.shows_action(3)), (Some(TITLE_ERASED), true, false, false));
        assert_eq!((pass(&mut w, used), w.sound), (90, SFX_CLOSE));
        assert_eq!((pass(&mut w, used), w.step, w.cursor), (8, Step::Main, 0));
        assert!(w.shows_name(2) && !w.shows_name(0) && w.shows_options());
    }

    #[test]
    fn quit_and_a_refused_card_go_back() {
        let mut w = window();
        for (erase, home) in [(false, 3), (true, 4)] {
            w.begin(erase);
            pass(&mut w, USED);
            w.tick(false, true, 0, USED);
            assert_eq!((pass(&mut w, USED), w.step, w.cursor, w.y), (8, Step::Main, home, [0; 5]));
        }
        w.begin(false);
        pass(&mut w, USED);
        w.tick(false, false, -1, USED);
        w.tick(true, false, 0, USED);
        pass(&mut w, USED);
        pass(&mut w, USED);
        w.tick(false, false, -1, USED);
        w.tick(true, false, 0, USED);
        pass(&mut w, USED);
        pass(&mut w, USED);
        w.copied(false);
        assert_eq!((pass(&mut w, USED), w.step, &w.y[..3]), (8, Step::Dest, &DEST_Y[0][..]));
        assert!(w.shows_file(2) && !w.shows_action(2));
        w.tick(false, true, 0, USED);
        assert_eq!((pass(&mut w, USED), pass(&mut w, USED), w.step, w.y), (8, 8, Step::Source, PICK_Y));
        assert!(w.shows_box(0) && !w.shows_info(0));
    }

    #[test]
    fn a_file_opens_and_goes_back_to_its_slot() {
        let mut w = window();
        let (mut phase, mut ticks) = (0, 0);
        while phase < 3 {
            ticks += 1;
            phase += u8::from(w.select_in(phase, 2, USED));
        }
        assert_eq!((ticks, w.y, w.title()), (24, [0, 0, 32, -24, -24], Some(TITLE_OPEN)));
        assert!(w.shows_info(2) && !w.shows_file(0) && w.shows_action(2) && w.shows_action(3) && !w.shows_action(0));
        phase = 0;
        while phase < 2 {
            phase += u8::from(w.select_out(phase, 2, USED));
        }
        assert_eq!((w.y, w.title()), ([0; 5], Some(TITLE_SELECT)));
        assert!(w.shows_file(0) && w.shows_action(0) && !w.shows_action(2) && !w.shows_info(2));
    }
}
