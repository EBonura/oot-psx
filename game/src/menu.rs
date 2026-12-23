//! File-select / "new game" front-end, shown after the title screen (`ovl_file_choose`).
//!
//! The main menu (`CM_MAIN_MENU`): the real "Please select a file" prompt, the three File buttons, Copy / Erase / Options, the
//! pulsing highlight and the controls strip (`hud::FS_*`); a file shows its name box, connector and name. The selected
//! memory-card slot is validated before gameplay; occupied, empty and unreadable slots are told apart.
//!
//! Behind it the night sky turns as in `FileSelect_ConfigModeDraw`: the title's `vr_fine` skydome at 0:00 (config 3), seen
//! from an eye 1000 units out and 700 below that circles it by -10 binangs a game tick. The window is the real
//! `gFileSelWindow1Tex..20Tex` panel, sliding in from the right (`FileSelect_StartFadeIn`) while its alpha rises
//! (`FileSelect_FadeInMenuElements`).
//!
//! A on an empty file turns the window over to the name entry (z_file_nameset.c; the keyboard itself is `name_entry.rs`); END
//! with a name makes the file and turns back. A on a file opens the Select mode: the other buttons go, the file moves to the
//! top, its info box (hearts, deaths) and Yes / Quit fade in under "Open this file?"; Yes fades out to the game.
//! The logic runs on the original's game tick, every third vblank, with presses gathered in between.
//!
//! Not faithful: the buttons, boxes and labels are 2D sprites placed where the N64's perspective puts them, drawn opaque
//! and shown or hidden halfway through their fades; the window's turn is a vertical squash (no perspective); no sounds
//! (the sound pass); the info box has no quest items; a named file is written to the card by the first save, not at END. Copying and
//! erasing (`file_window.rs`) wait for the card where the original's cartridge answers at once.

/// Inside this module so that its tables are kept with the boot bank (build_layout.rs, `.rodata.*4menu*`).
#[path = "file_window.rs"]
mod file_window;

use psx_gpu::framebuf::FrameBuffer;
use psx_gpu::material::BlendMode;
use psx_gpu::{self as gpu};
use psx_pad::{button, ButtonState};
use crate::padtap::read_pad;

use crate::hud;
use crate::telemetry;
use crate::{fixed, loader, skybox, vram_map};
use psx_gpu::material::TextureMaterial;
use psx_gte::scene;
use psx_vram::{Clut, TextureDepth, TexturePage, VramRect};
use crate::{font,save::SaveContext,save_startup::{self,ReadError,Slot,Startup}};
use crate::manual_save::GameCard;

/// Why the file-select loop exited.
pub enum MenuExit {
    /// Begin a new game in the chosen file slot (`0..NUM_FILES`).
    NewGame(usize),
    Loaded(Startup),
}

/// Three file slots, then Copy, Erase and Options.
const NUM_FILES: usize = 3;
const NUM_ITEMS: usize = 6;
const SCREEN_W: i16 = 320;
/// Fade-in / fade-out length, in frames.
const FADE_FRAMES: u32 = 24;

// Each item: (FS_* sprite, x, y, w, h), measured on the retail frame (N64, 320x240): one column of small buttons at the left of the
// window, the three Files, then Copy and Erase, then Options after a gap.
const ITEMS: [(usize, i16, i16, i16, i16); NUM_ITEMS] = [
    (hud::FS_FILE1, 57, 74, 65, 16),
    (hud::FS_FILE1 + 1, 57, 91, 65, 16),
    (hud::FS_FILE1 + 2, 57, 108, 65, 16),
    (hud::FS_COPY, 57, 133, 65, 16),
    (hud::FS_ERASE, 57, 150, 65, 16),
    (hud::FS_OPTIONS, 57, 175, 65, 16),
];

// The window (z_file_choose.c FileSelect_ConfigModeDraw): a 240 x 160 panel centred on the origin, translated to z -93.6 and
// scaled by 0.78, seen from z 64 with the 60 degree view: one model unit is 0.78 * (120 / tan 30) / 157.6 = 1.0287 pixels.
const MODEL_PX_Q12: i32 = 4213;
/// The disc chunk of the cooked window (`Makefile`: `filesel_window.ofsw`).
const CHUNK_WINDOW: u32 = 117;
/// Where the window's texels and its two palettes go: the pause UI's band, which the front end does not use.
const WINDOW_PAGE: (u16, u16) = (704, 256);
const WINDOW_CLUT_SUB: (u16, u16) = (704, 416);
const WINDOW_CLUT_ADD: (u16, u16) = (720, 416);
const LABEL_CLUT: (u16, u16) = (736, 416);
/// The warning labels sit below the window in the same page, 128 x 16 each from v 176.
const LABEL_V: u8 = 176;
const LABEL_W: i32 = 128;
/// Where each label is in the page: the main menu's three, then (from the name entry's chunk, `NS_LABELS`) "This is an empty file.", "This
/// file is in use." and the title "File erased.".
const LABEL_AT: [(u8, u8); 6] = [(0, 176), (0, 192), (0, 208), (0, 224), (128, 176), (128, 192)];
const LABEL_ERASED: u8 = 5;
const LABEL_H: i32 = 16;
/// The cooked blob: header, ramp and the three palettes, then the window's texels and the labels' (`extract_filesel_window`).
const BLOB_TEXELS: usize = 120;
const WINDOW_W: i32 = 240;
const WINDOW_H: i32 = 160;
/// The ramp's columns are 16 texels apart (tools/oot-extract hud.rs `extract_filesel_window`).
const RAMP: usize = 16;
/// The projection plane for the file select's 60 degree view (titlecam.rs `H_FOR_FOV`).
const H_60: u16 = 208;

// "Please Select a File" header (real prompt texture), at the window top.
const HEADER_X: i16 = 64;
const HEADER_Y: i16 = 45;
const HEADER_W: i16 = 128;
const HEADER_H: i16 = 16;

// Controls strip ("A-Decide / B-Cancel"), centred below the window.
const CTRL_Y: i16 = 206;

/// `NA_SE_SY_FSEL_CURSOR` and `NA_SE_SY_FSEL_DECIDE_L`.
const SFX_FSEL_CURSOR: u16 = 0x4839;
const SFX_FSEL_DECIDE_L: u16 = 0x483B;

/// The file select for journeys: byte 0 is 1 once the window is in VRAM, byte 1 the warning label shown (0 none, 1 "No file to
/// copy.", 2 "No file to erase.", 3 "There is no empty file."), byte 2 1 once the window has slid into place, byte 3 the cursor
/// (0..2 the Files, 3 Copy, 4 Erase, 5 Options).
#[no_mangle]
pub static mut OOT_FILE_SELECT: u32 = 0;

/// File select flow for journeys. Byte 0 records the mode in its low four bits and above them the Copy / Erase pick (0 none, 2 copy from,
/// 3 copy to); the modes: (0 main menu, 1 rotating to the name entry, 2 the name box sliding in,
/// 3 name entry, 4 rotating back to the main menu, 5 a file moving up and its info fading in, 6 "Open this file?" waiting on Yes
/// or Quit, 7 the file going back, 8 fading out to the game, 9 the control scheme card), byte 1 the keyboard cursor (row << 4 | column, row 5 the buttons),
/// byte 2 the name length or the pending sound setting in Options. Byte 3
/// gives the keyboard button in name entry or the Yes/Quit choice in mode 6.
/// In mode 9 its bits mark the selected scheme, new file, active scheme,
/// targeting row, Hold, session-only warning and sound row respectively.
/// Bit 31 remains set while a new file or setting waits to be written.
#[no_mangle]
pub static mut OOT_FILE_SELECT_MODE: u32 = 0;

const MAIN: u8 = 0;
const TO_NAME: u8 = 1;
const START_NAME: u8 = 2;
const NAME: u8 = 3;
const TO_MAIN: u8 = 4;
const SELECT_IN: u8 = 5;
const CONFIRM: u8 = 6;
const SELECT_OUT: u8 = 7;
const FADE_OUT: u8 = 8;
/// The control scheme card (a PS1 addition): before the name entry of a new file, and from Options.
const CARD: u8 = 9;

use file_window::{Act, Step, Window};
use crate::name_entry::{Keyboard, Keys, Typed, KBD_BACKSPACE, KBD_END, KEYS};
/// `FILENAME_SPACE`.
const SPACE: u8 = crate::save::FILENAME_SPACE;

/// The disc chunk of the name entry art (`Makefile`: `filesel_names.ofsn`) and where it lands (tools/oot-extract hud.rs `NS_*`).
const CHUNK_NAMES: u32 = 118;
const ART_PAGE: (u16, u16) = (640, 256);
// (u, v, width, height) in the art page.
const INFO_BOX: (u8, u8, u8, u8) = (0, 80, 168, 56);
const NAME_BOX: (u8, u8, u8, u8) = (0, 136, 108, 16);
const OPEN_FILE: (u8, u8, u8, u8) = (112, 136, 128, 16);
/// The copy and erase titles (`oot-extract` hud.rs `NS_TITLES`), from `FS_TITLE_COPY_FROM` to `FS_TITLE_ERASE_CONFIRM`; "File erased." is
/// among the labels ([`LABEL_AT`]).
const TITLES: [(u8, u8, u8, u8); 6] = [(96, 168, 128, 16), (120, 184, 128, 16), (0, 208, 128, 16), (128, 224, 128, 16), (128, 208, 128, 16), (0, 224, 128, 16)];
const YES: (u8, u8, u8, u8) = (0, 152, 64, 16);
const QUIT: (u8, u8, u8, u8) = (64, 152, 64, 16);
const END_BUTTON: (u8, u8, u8, u8) = (128, 152, 44, 16);
const BACKSPACE: (u8, u8, u8, u8) = (176, 152, 28, 16);
const NAME_LABEL: (u8, u8, u8, u8) = (0, 168, 56, 16);
const CONNECTOR: (u8, u8, u8, u8) = (56, 168, 24, 16);
const HEART: (u8, u8, u8, u8) = (80, 168, 16, 16);
const EMERALD: (u8, u8, u8, u8) = (224, 168, 16, 16);
const CHAR_HIGHLIGHT: (u8, u8, u8, u8) = (0, 184, 24, 24);
const MEDIUM_HIGHLIGHT: (u8, u8, u8, u8) = (24, 184, 56, 24);
const SMALL_HIGHLIGHT: (u8, u8, u8, u8) = (80, 184, 40, 24);
const CLUT_BLUE: (u16, u16) = (704, 417);
const CLUT_HEART: (u16, u16) = (720, 417);
const CLUT_HIGHLIGHT: (u16, u16) = (736, 417);
const CLUT_EMERALD: (u16, u16) = (752, 417);
/// z_file_nameset.c D_808125EC: the name box's x and the first character's (the others 10 apart), from nameEntryBoxPosX.
const NAME_BOX_X: i32 = -30;
const NAME_CHAR_X: i32 = -16;

/// The state of the file select (FileSelectState's fields this screen uses).
struct Fs {
    mode: u8,
    phase: u8,
    /// `windowRot`, in hundredths of a radian.
    rot: i32,
    /// `buttonIndex`.
    cursor: usize,
    /// `fileNames`: names typed this session, and which slots were named here (a new file is not on the card yet).
    names: [[u8; 8]; NUM_FILES],
    named: [bool; NUM_FILES],
    /// A new file the card would not take at its name entry: its slot, and 0 for none or its [`crate::manual_save::refusal`] and one.
    create_error: (u8, u8),
    /// The same of a copy or an erase the card refused, until the player's next input.
    work_error: u8,
    /// A name was confirmed: its file is written after the frame that shows SAVING ([`finish_create`]); input waits for it.
    create_pending: bool,
    /// The name entry's keyboard and the name being typed.
    kbd: Keyboard,
    /// `nameEntryBoxPosX`.
    box_x: i32,
    /// The main window's buttons, names and titles: a file opened, a copy, an erase.
    win: Window,
    /// `confirmButtonIndex`.
    confirm: i32,
    /// `stickXDir`, `inputTimerX`, `stickYDir`, `inputTimerY`.
    dir: [i32; 2],
    dir_timer: [i32; 2],
    /// `sScreenFillAlpha` while leaving.
    fill: i32,
    /// gCharPageEng: the English keyboard's filename codes.
    page: [u8; KEYS],
    /// The control scheme card: it stands before a new file's name entry (else it came from Options), the scheme under its
    /// cursor (Modern when set), and whether Options confirmed a scheme in this visit (it then stands over an opened file's).
    card_new: bool,
    pick: bool,
    touched: bool,
    /// Options starts on Controls. A new game's card only changes that row.
    option_row: u8,
    sound: u8,
    hold: bool,
    settings_pending: bool,
    session_only: bool,
}
/// `NA_SE_SY_FSEL_CLOSE` and `NA_SE_SY_FSEL_ERROR`.
const SFX_FSEL_CLOSE: u16 = 0x483C;
const SFX_FSEL_ERROR: u16 = 0x483D;

/// The pad of one game tick: buttons held now, and pressed since the last tick.
#[derive(Clone, Copy)]
struct Input {
    held: u16,
    pressed: u16,
}

impl Input {
    #[inline(always)]
    fn press(self, mask: u16) -> bool {
        self.pressed & mask != 0
    }
}

/// Run the file-select screen until the player confirms a File slot.
// The file-select phase returns before gameplay replaces the title resources.
#[inline(never)]
#[link_section = ".text.oot_boot"]
pub fn run(fb: &mut FrameBuffer) -> MenuExit {run_owned(fb,None)}

#[inline(never)]
#[link_section = ".text.oot_boot"]
pub fn run_files(fb:&mut FrameBuffer,card:&mut GameCard,save:&mut SaveContext)->MenuExit{
    run_owned(fb,Some((card,save)))
}

#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn run_owned(fb:&mut FrameBuffer,mut storage:Option<(&mut GameCard,&mut SaveContext)>)->MenuExit {
    // A button still held from the title is not a press here.
    let mut prev = read_pad().buttons;
    let mut frame: u32 = 0;
    let mut files=[Slot::Empty;NUM_FILES];
    if let Some((card,save))=storage.as_mut(){for (slot,entry) in files.iter_mut().enumerate(){*entry=save_startup::probe(card,slot,save);}}
    let ramp = load_window();
    let mut fs = Fs::new();
    let art = load_names(&mut fs.page);
    // SAFETY: single-threaded.
    unsafe { OOT_FILE_SELECT = u32::from(ramp.is_some()) };
    let mut pending = 0u16;
    let mut exit: Option<MenuExit> = None;
    let mut saving_shown = false;

    loop {
        telemetry::frame_begin(frame);
        if core::mem::take(&mut saving_shown) {
            if fs.settings_pending {
                fs.settings_pending = false;
                let pair = [fs.sound, fs.hold as u8];
                let saved = storage.as_mut().is_some_and(|(card, _)| {
                    crate::manual_save::paced(|| crate::brightness_card::write_options(*card, pair))
                });
                crate::brightness::apply_options(pair);
                if saved {
                    fs.mode = MAIN;
                } else {
                    fs.session_only = true;
                    crate::sfx::play_if_held(SFX_FSEL_ERROR);
                }
            } else {
                crate::rumble::reset(); // the write polls no pad
                finish_create(&mut fs, &mut files, &mut storage);
            }
            // The presses made while the card was written are not taken.
            prev = read_pad().buttons;
            pending = 0;
        }
        let sample = read_pad();
        let b = sample.buttons;
        // Presses are gathered every vblank and handled on the original's game tick (every third vblank).
        pending |= b.bits() & !prev.bits();
        prev = b;
        if frame % 3 == 0 {
            let input = Input { held: b.bits(), pressed: core::mem::take(&mut pending) };
            if let Some(done) = fs.update(input, &mut files, &mut storage) {
                exit = Some(done);
            }
            if fs.mode == FADE_OUT && fs.fill >= 255 {
                if let Some(exit) = exit.take() {
                    // The game's save carries the scheme played with: the next manual save writes it with the file.
                    if let Some((_, save)) = storage.as_mut() { let _ = save.set_info(crate::bind::SCHEME_INFO_FLAG, crate::padtap::wants_modern()); }
                    return exit;
                }
            }
        }
        draw_scene(fb, &fs, frame, &files, ramp.as_ref(), art, sample.mode.has_sticks());
        saving_shown = fs.settings_pending || (fs.create_pending && fs.mode == MAIN);
        if frame < FADE_FRAMES {
            fade((255 * (FADE_FRAMES - frame) / FADE_FRAMES) as i32);
        }
        if fs.mode == FADE_OUT {
            fade(fs.fill);
        }
        crate::frametime::pump_music();
        crate::vbl::wait();
        fb.swap(); crate::hud::note_draw_target(&fb);
        telemetry::visual_frame();
        frame = frame.wrapping_add(1);
    }
}

/// The confirmed name's file (`Sram_InitSave`), written with the SAVING frame on screen and the music playing
/// ([`crate::manual_save::paced`]). A card that will not take it (none, full, a failed write) leaves the file named for this session
/// only: the game still starts, and the main window says the file was not saved.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn finish_create(fs: &mut Fs, files: &mut [Slot; NUM_FILES], storage: &mut Option<(&mut GameCard, &mut SaveContext)>) {
    let i = fs.cursor % NUM_FILES;
    if let Some((card, save)) = storage.as_mut() {
        // The new file is written with the scheme its card confirmed (`reset_new_game` keeps the bit).
        let _ = save.set_info(crate::bind::SCHEME_INFO_FLAG, crate::padtap::wants_modern());
        match crate::manual_save::paced(|| crate::manual_save::create_slot(card, i, save, fs.names[i])) {
            Ok(()) => files[i] = save_startup::probe(card, i, save),
            Err(error) => fs.create_error = (i as u8, 1 + crate::manual_save::refusal(error)),
        }
    }
    fs.create_pending = false;
}

/// The file select's `Rumble_Request`s: a good name, a file opened or copied (300.0f, 180, 20, 100); a file erased (200.0f, 255, 20, 150).
/// The strength falls by `sqrtf(distSq) * 255 / 1000`.
#[inline(never)]
#[link_section = ".text.oot_boot"]
fn rumble(erase: bool) {
    let (strength, decrease) = if erase { (252, 150) } else { (176, 100) };
    crate::rumble::request(crate::rumble::Rumble { strength, duration: 20, decrease });
}

impl Fs {
    #[link_section = ".text.oot_boot"]
    fn new() -> Self {
        // Built field by field: a constant image of the whole state would sit in resident data.
        // SAFETY: every field is an integer, a bool or an array of them, for which zero is a value.
        let mut fs: Fs = unsafe { core::mem::zeroed() };
        fs.box_x = 120;
        for name in fs.names.iter_mut() {
            name.fill(SPACE);
        }
        fs.page.fill(SPACE);
        fs.kbd.start();
        // FileSelect_InitContext: unk_1CAD6 = 0, 3, 6, 8, 10.
        fs.kbd.kbd_return = [0, 3, 6, 8, 10];
        fs
    }

    /// Whether file `i` shows as a file (on the card, or named here).
    #[inline(always)]
    fn has_file(&self, files: &[Slot; NUM_FILES], i: usize) -> bool {
        self.named.get(i) == Some(&true) || matches!(files.get(i), Some(Slot::Occupied { .. }))
    }

    #[inline(never)]
    #[link_section = ".text.oot_boot"]
    fn used(&self, files: &[Slot; NUM_FILES]) -> [bool; NUM_FILES] {
        core::array::from_fn(|i| self.has_file(files, i))
    }

    /// The step of a copy or an erase, for journeys ([`OOT_FILE_SELECT_MODE`]): 0 none, 1 an erase, 2 a copy up to its source, 3 on.
    fn op(&self) -> u32 {
        match self.win.step {
            Step::Main => 0,
            step if step as u8 >= Step::SetupErase as u8 => 1,
            Step::SetupSource | Step::Source | Step::CopyToMain => 2,
            _ => 3,
        }
    }

    /// Whether the card did it; else its refusal is kept for the screen.
    #[inline(always)]
    fn taken(&mut self, done: Result<(), crate::manual_save::Error>) -> bool {
        if let Err(error) = done { self.work_error = 1 + crate::manual_save::refusal(error); }
        done.is_ok()
    }

    /// One tick of a copy or an erase, with the card's part of it.
    #[inline(never)]
    #[optimize(size)]
    #[link_section = ".text.oot_boot"]
    fn work_file(&mut self, accept: bool, back: bool, dy: i32, files: &mut [Slot; NUM_FILES], storage: &mut Option<(&mut GameCard, &mut SaveContext)>) {
        let act = self.win.tick(accept, back, dy, self.used(files));
        if self.win.sound != 0 { crate::sfx::play_if_held(self.win.sound); }
        let (from, to) = (self.win.from, self.win.to);
        match act {
            Act::None => {}
            // Sram_CopySave, then the original's shake (the card write would hold the motor on).
            Act::Copy => {
                let done = storage.as_mut().is_some_and(|(card, save)| {
                    let done = crate::manual_save::paced(|| crate::manual_save::copy_slot(card, from, to, save));
                    files[to] = save_startup::probe(card, to, save);
                    self.taken(done)
                });
                if done { rumble(false) } else { crate::sfx::play_if_held(SFX_FSEL_ERROR) }
                self.win.copied(done);
            }
            Act::EraseAsked => rumble(true),
            // Sram_EraseSave. A file the card never took goes with its name.
            Act::Erase => {
                let only_here = self.named[from] && !matches!(files[from], Slot::Occupied { .. });
                let done = only_here || storage.as_mut().is_some_and(|(card, save)| {
                    crate::rumble::reset(); // the write polls no pad
                    let done = crate::manual_save::paced(|| crate::manual_save::erase_slot(card, from, save));
                    files[from] = save_startup::probe(card, from, save);
                    self.taken(done)
                });
                if done {
                    self.named[from] = false;
                    if self.create_error.0 == from as u8 { self.create_error = (0, 0); }
                } else {
                    crate::sfx::play_if_held(SFX_FSEL_ERROR);
                }
                self.win.erased(done, self.used(files));
            }
        }
        // Back in the main menu on the button the original leaves the cursor on.
        self.cursor = if self.win.step == Step::Main { self.win.cursor } else { 0 };
    }

    /// FileSelect_Main's stick: a move at once, then after 10 more ticks one every third tick while held. `axis` 0 is x, 1 y;
    /// returns -1, 0 or 1 (left / down negative, as stickAdjX / stickAdjY).
    #[link_section = ".text.oot_boot"]
    fn stick(&mut self, axis: usize, input: Input) -> i32 {
        let (neg, pos) = if axis == 0 { (button::LEFT, button::RIGHT) } else { (button::DOWN, button::UP) };
        let now = if input.held & neg != 0 || input.press(neg) {
            -1
        } else if input.held & pos != 0 || input.press(pos) {
            1
        } else {
            0
        };
        if now == 0 {
            self.dir[axis] = 0;
            return 0;
        }
        if self.dir[axis] == now {
            self.dir_timer[axis] -= 1;
            if self.dir_timer[axis] < 0 {
                self.dir_timer[axis] = 2;
                return now;
            }
            return 0;
        }
        self.dir_timer[axis] = 10;
        self.dir[axis] = now;
        now
    }

    /// One game tick (FileSelect_ConfigModeUpdate / FileSelect_SelectModeUpdate and the input half of
    /// FileSelect_DrawNameEntry). Returns the menu's result once the file is chosen; the screen then fades out.
    #[inline(never)]
    #[optimize(size)]
    #[link_section = ".text.oot_boot"]
    fn update(
        &mut self,
        input: Input,
        files: &mut [Slot; NUM_FILES],
        storage: &mut Option<(&mut GameCard, &mut SaveContext)>,
    ) -> Option<MenuExit> {
        let dx = self.stick(0, input);
        let dy = self.stick(1, input);
        let accept = input.press(button::CROSS) || input.press(button::START);
        crate::rumble::step();
        if accept || input.press(button::SQUARE) || dx != 0 || dy != 0 { self.work_error = 0; }
        match self.mode {
            MAIN => {
                let i = self.cursor;
                if self.win.step != Step::Main {
                    self.work_file(accept, input.press(button::SQUARE), dy, files, storage);
                    return None;
                }
                self.win.main_menu(self.used(files));
                // FileSelect_UpdateMainMenu on Copy and Erase: with no warning label the pick starts (DECIDE_L), else ERROR.
                if accept && (i == 3 || i == 4) {
                    // (the labels' rule: something to copy and somewhere to copy it; something to erase)
                    let used = (0..NUM_FILES).filter(|&k| self.has_file(files, k)).count();
                    if used != 0 && (i == 4 || used != NUM_FILES) {
                        crate::sfx::play_if_held(SFX_FSEL_DECIDE_L);
                        self.win.begin(i == 4);
                    } else {
                        crate::sfx::play_if_held(SFX_FSEL_ERROR);
                    }
                    return None;
                }
                // FileSelect_UpdateMainMenu: NA_SE_SY_FSEL_DECIDE_L as a file is chosen, NA_SE_SY_FSEL_CURSOR as the cursor moves
                // (the file select's own sounds: they arrive with its music bank, silent until it has).
                if accept && i < NUM_FILES {
                    crate::sfx::play_if_held(SFX_FSEL_DECIDE_L);
                    if let Slot::Failed(_) = files[i] {
                        // A card that could not be read: A tries again and starts on success.
                        if let Some((card, save)) = storage.as_mut() {
                            match save_startup::select(card, i, save) {
                                Ok(startup) => { self.adopt_scheme(i, save); return self.leave(MenuExit::Loaded(startup)) }
                                Err(error) => files[i] = Slot::Failed(error),
                            }
                        }
                    } else if self.has_file(files, i) {
                        // FileSelect_UpdateMainMenu: an occupied file opens the Select mode.
                        self.mode = SELECT_IN;
                        self.phase = 0;
                    } else {
                        // An empty file: the control scheme card, then the name entry.
                        self.open_card(true);
                    }
                } else if accept && i == 5 {
                    crate::sfx::play_if_held(SFX_FSEL_DECIDE_L);
                    self.open_card(false);
                } else if i < NUM_FILES && input.press(button::TRIANGLE) {
                    if let (Slot::Failed(error), Some((_, save))) = (files[i], storage.as_mut()) {
                        return self.leave(MenuExit::Loaded(save_startup::new_without_loading(i, error, save)));
                    }
                } else if dy > 0 {
                    crate::sfx::play_if_held(SFX_FSEL_CURSOR);
                    self.cursor = if i == 0 { NUM_ITEMS - 1 } else { i - 1 };
                } else if dy < 0 {
                    crate::sfx::play_if_held(SFX_FSEL_CURSOR);
                    self.cursor = (i + 1) % NUM_ITEMS;
                }
            }
            // FileSelect_RotateToNameEntry, FileSelect_RotateToMain: windowRot += VREG(16) (25).
            TO_NAME => {
                self.rot += 25;
                if self.rot >= 314 {
                    self.rot = 314;
                    self.mode = START_NAME;
                }
            }
            TO_MAIN => {
                self.rot += 25;
                if self.rot >= 628 {
                    self.rot = 0;
                    self.mode = MAIN;
                }
            }
            // FileSelect_StartNameEntry: the box slides in from the right.
            START_NAME => {
                self.box_x -= 30;
                if self.box_x <= 0 {
                    self.box_x = 0;
                    self.kbd.home();
                    self.mode = NAME;
                }
            }
            NAME => {
                let keys = Keys {
                    a: input.press(button::CROSS),
                    b: input.press(button::SQUARE),
                    start: input.press(button::START),
                    c_left: input.press(button::TRIANGLE),
                    c_right: input.press(button::L2),
                };
                let typed = self.kbd.update(&self.page, dx, dy, keys);
                if self.kbd.sound != 0 { crate::sfx::play_if_held(self.kbd.sound); }
                match typed {
                    Typed::Named => {
                        // The file is made (Sram_InitSave writes it at once) and the window turns back: the write runs once it is
                        // back, after one frame that says so ([`finish_create`]).
                        let i = self.cursor % NUM_FILES;
                        self.names[i] = self.kbd.name;
                        self.named[i] = true;
                        rumble(false);
                        self.create_error = (0, 0);
                        self.create_pending = true;
                        self.mode = TO_MAIN;
                    }
                    Typed::Left => self.mode = TO_MAIN,
                    Typed::Typing => {}
                }
            }
            SELECT_IN => {
                // The cursor is on a file in the Select mode.
                if self.win.select_in(self.phase, self.cursor % NUM_FILES, self.used(files)) {
                    self.phase += 1;
                    self.confirm = 0;
                    if self.phase == 3 {
                        self.mode = CONFIRM;
                    }
                }
            }
            // FileSelect_ConfirmFile.
            CONFIRM => {
                let i = self.cursor % NUM_FILES;
                // FileSelect_ConfirmFile: Yes DECIDE_L, Quit and B CLOSE, the cursor CURSOR.
                if accept && self.confirm == 0 {
                    crate::sfx::play_if_held(SFX_FSEL_DECIDE_L);
                    rumble(false);
                    let exit = match storage.as_mut() {
                        Some((card, save)) => match save_startup::select(card, i, save) {
                            Ok(startup) => {
                                self.adopt_scheme(i, save);
                                // A file named here is new: its name goes into the save (Sram_InitSave).
                                if self.named[i] {
                                    save.player_name = self.names[i];
                                }
                                MenuExit::Loaded(startup)
                            }
                            // A file named here that the card would not take still starts (its name kept), without loading or saving.
                            Err(error) if self.named[i] => {
                                save.player_name = self.names[i];
                                MenuExit::Loaded(save_startup::new_without_loading(i, error, save))
                            }
                            Err(error) => {
                                files[i] = Slot::Failed(error);
                                self.named[i] = false;
                                self.mode = MAIN;
                                return None;
                            }
                        },
                        None => MenuExit::NewGame(i),
                    };
                    return self.leave(exit);
                } else if accept || input.press(button::SQUARE) {
                    crate::sfx::play_if_held(SFX_FSEL_CLOSE);
                    self.mode = SELECT_OUT;
                    self.phase = 0;
                } else if dy != 0 {
                    crate::sfx::play_if_held(SFX_FSEL_CURSOR);
                    self.confirm ^= 1;
                }
            }
            SELECT_OUT => {
                if self.win.select_out(self.phase, self.cursor % NUM_FILES, self.used(files)) {
                    self.phase += 1;
                    if self.phase == 2 {
                        self.mode = MAIN;
                    }
                }
            }
            // Decide confirms the scheme for a new file or applies the Options
            // rows. Cancel leaves the current profile and controls intact.
            CARD => {
                if self.session_only {
                    if accept || input.press(button::SQUARE) {
                        self.mode = MAIN;
                    }
                } else if accept {
                    crate::sfx::play_if_held(SFX_FSEL_DECIDE_L);
                    // A sound or targeting edit leaves a loaded file's controls alone.
                    if self.card_new || self.option_row == 0 || self.pick != crate::padtap::wants_modern() {
                        crate::padtap::choose(self.pick);
                        if !self.card_new { self.touched = true; }
                    }
                    if self.card_new {
                        self.mode = TO_NAME;
                        self.kbd.start();
                        self.box_x = 120;
                    } else if self.hold != crate::brightness::hold_target() || self.sound != crate::brightness::sound_mode() {
                        self.settings_pending = true;
                    } else {
                        self.mode = MAIN;
                    }
                } else if input.press(button::SQUARE) {
                    crate::sfx::play_if_held(SFX_FSEL_CLOSE);
                    self.mode = MAIN;
                } else if !self.card_new && dy != 0 {
                    crate::sfx::play_if_held(SFX_FSEL_CURSOR);
                    self.option_row = (self.option_row + if dy > 0 { 2 } else { 1 }) % 3;
                } else if self.option_row == 2 && dx != 0 {
                    crate::sfx::play_if_held(SFX_FSEL_CURSOR);
                    self.sound = u8::from(self.sound != 1);
                } else if self.option_row == 1 && dx != 0 {
                    crate::sfx::play_if_held(SFX_FSEL_CURSOR);
                    self.hold = !self.hold;
                } else if dx != 0 && self.pick != (dx > 0) {
                    crate::sfx::play_if_held(SFX_FSEL_CURSOR);
                    self.pick = dx > 0;
                }
            }
            // FileSelect_FadeOut: sScreenFillAlpha += VREG(10).
            _ => self.fill = (self.fill + 10).min(255),
        }
        None
    }

    /// Start the fade out to the game with `exit` as the result.
    #[inline(always)]
    fn leave(&mut self, exit: MenuExit) -> Option<MenuExit> {
        self.mode = FADE_OUT;
        Some(exit)
    }

    /// Open the control scheme card with the cursor on the scheme chosen so far.
    #[inline(never)]
    #[link_section = ".text.oot_boot"]
    fn open_card(&mut self, new_game: bool) {
        self.card_new = new_game;
        self.session_only = false;
        self.option_row = 0;
        self.sound = crate::brightness::sound_mode();
        self.hold = crate::brightness::hold_target();
        self.pick = crate::padtap::wants_modern();
        self.mode = CARD;
    }

    /// File `i` was read from the card and opens: its scheme is the player's choice from here on, unless Options confirmed one
    /// in this visit or the file was named in it (its card was confirmed a moment ago). The scheme goes back to the card only
    /// with the file, at the game's own save.
    #[inline(never)]
    #[link_section = ".text.oot_boot"]
    fn adopt_scheme(&self, i: usize, save: &SaveContext) {
        if !(self.touched || self.named[i]) {
            crate::padtap::choose(matches!(save.info(crate::bind::SCHEME_INFO_FLAG), Ok(true)));
        }
    }
}

/// Stream the name entry art into VRAM (a list of uploads) and drop the chunk; keeps the keyboard page. `true` once in VRAM.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn load_names(page: &mut [u8; KEYS]) -> bool {
    let mark = loader::mark();
    let ok = loader::load(CHUNK_NAMES).is_some_and(|blob| {
        if blob.len() < 72 || &blob[0..4] != b"OFSN" {
            return false;
        }
        page.copy_from_slice(&blob[6..6 + KEYS]);
        // The pause UI's band again (load_window borrows it too; the art sits in its X 640 page).
        vram_map::modal_begin();
        let count = psx_math::le::read_u16(blob, 4);
        let mut p = 72;
        for _ in 0..count {
            let Some(head) = blob.get(p..p + 8) else { return false };
            let r = |o: usize| psx_math::le::read_u16(head, o);
            let rect = VramRect::new(r(0), r(2), r(4), r(6));
            let n = 2 * usize::from(r(4)) * usize::from(r(6));
            let Some(bytes) = blob.get(p + 8..p + 8 + n) else { return false };
            vram_map::put(vram_map::MODAL, rect, bytes);
            p += 8 + n;
        }
        true
    });
    loader::release(mark);
    ok
}

/// One model unit of the file select's view in pixels, Q12, and the window's flip: `c` is the cosine of its rotation (Q12, 4096
/// flat), which shrinks it vertically about the middle of the screen.
#[inline(always)]
fn px(x: i32) -> i16 {
    (160 + ((x * MODEL_PX_Q12) >> 12)) as i16
}
#[inline(always)]
fn py(y: i32, c: i32) -> i16 {
    (120 - ((((y * c) >> 12) * MODEL_PX_Q12) >> 12)) as i16
}
/// A screen row of the unrotated window, flipped by `c`.
#[inline(always)]
fn flip(y: i16, c: i32) -> i16 {
    (120 + ((i32::from(y) - 120) * c >> 12)) as i16
}

/// The cosine (Q12) of `rot` hundredths of a radian.
#[inline(always)]
fn cos_rot(rot: i32) -> i32 {
    fixed::cos((rot * 10430 / 100) as i16)
}

/// Draw `art` (u, v, w, h in the art page) over the model rectangle at (`x`, `top`), `w` x `h` units, flipped by `c`, through
/// `clut` with `blend`, modulated by `tint` (128 = as cooked).
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn art(art: (u8, u8, u8, u8), clut: (u16, u16), blend: BlendMode, x: i32, top: i32, w: i32, h: i32, c: i32, tint: u8) {
    let tpage = TexturePage::new(ART_PAGE.0, ART_PAGE.1, TextureDepth::Bit4).uv_word(0);
    let material = TextureMaterial::new(Clut::new(clut.0, clut.1).uv_word(), tpage).with_blend_mode(blend);
    let (x0, x1, y0, y1) = (px(x), px(x + w), py(top, c), py(top - h, c));
    let (u0, v0) = (art.0, art.1);
    let (u1, v1) = (u0 + (art.2 - 1), v0 + (art.3 - 1));
    gpu::draw_quad_textured_gouraud_material(
        [(x0, y0), (x1, y0), (x0, y1), (x1, y1)],
        [(u0, v0), (u1, v0), (u0, v1), (u1, v1)],
        [(tint, tint, tint); 4],
        material,
    );
}

/// UV span of a keyboard glyph: the extractor cooks each to the 12 x 12 image of the N64's 12-unit bilinear quad.
const KEY_SPAN: u8 = 12;

/// The ordered font's character `code` (a filename code) over the model rectangle at (`x`, `top`), `w` x `h` units, in `rgb`.
#[inline(never)]
#[link_section = ".text.oot_boot"]
fn glyph(page: &[u8; KEYS], code: u8, x: i32, top: i32, w: i32, h: i32, c: i32, rgb: (u8, u8, u8)) {
    let Some(k) = page.iter().position(|&p| p == code) else { return };
    if code == SPACE {
        return;
    }
    let tpage = TexturePage::new(ART_PAGE.0, ART_PAGE.1, TextureDepth::Bit4);
    let (x0, y0) = (px(x), py(top, c));
    font::draw_cell(tpage, (16 * (k % 16)) as u8, (16 * (k / 16)) as u8, KEY_SPAN, x0, y0, px(x + w) - x0, py(top - h, c) - y0, rgb, 255);
}

/// The highlight's pulse as a modulation (FileSelect_PulsateCursor swings its alpha between 70 and 200).
#[inline(always)]
fn pulse(frame: u32) -> u8 {
    let t = (frame % 32) as u8;
    64 + 4 * if t < 16 { t } else { 32 - t }
}

/// Draw one frame of the file-select screen (FileSelect_ConfigModeDraw / FileSelect_SelectModeDraw).
#[inline(never)]
#[link_section = ".text.oot_boot"]
#[cfg_attr(target_arch="mips",optimize(size))]
fn draw_scene(fb: &FrameBuffer, fs: &Fs, frame: u32, files: &[Slot; NUM_FILES], ramp: Option<&[u8; RAMP]>, art_ok: bool, sticks: bool) {
    // The original runs its game state every third vblank.
    let tick = (frame / 3) as i32;
    // FileSelect_StartFadeIn: the window starts at windowPosX 6 and moves 20 a tick to -94; everything in it moves with it.
    let pos_x = (6 - 20 * (tick + 1)).max(-94);
    // FileSelect_FadeInMenuElements: windowAlpha rises 4 a tick until the title label is opaque, then rests at 200.
    let window_alpha = if tick >= 50 { 200 } else { 4 * (tick + 1) };
    if skybox::ready() {
        sky(fb, frame);
    } else {
        background();
    }
    // The main window turns away by windowRot and the name entry's turns in by windowRot - 314 (each drawn while it faces
    // the view).
    let main_c = cos_rot(fs.rot);
    let name_c = cos_rot(fs.rot - 314);
    let naming = matches!(fs.mode, TO_NAME | START_NAME | NAME | TO_MAIN);
    if let Some(ramp) = ramp {
        if main_c > 0 && fs.mode != NAME && fs.mode != START_NAME {
            window(ramp, pos_x, window_alpha, main_c);
        }
        if naming && name_c > 0 {
            window(ramp, -94, window_alpha, name_c);
        }
    }
    let mut state = u32::from(ramp.is_some()) | (u32::from(pos_x == -94) << 16) | ((fs.cursor as u32) << 24);
    if fs.mode == CARD {
        crate::control_card::draw(fs.pick, fs.card_new, sticks, fs.option_row, fs.hold, fs.sound, fs.settings_pending, fs.session_only);
    } else if main_c > 0 && fs.mode != NAME && fs.mode != START_NAME {
        state |= draw_main(fs, frame, files, pos_x, main_c, art_ok) << 8;
    }
    if naming && name_c > 0 && art_ok {
        draw_name_entry(fs, frame, name_c);
    }
    // Controls strip ("A-Decide / B-Cancel").
    let (cwid, chgt) = hud::filesel_size(hud::FS_CONTROLS);
    hud::draw_filesel(hud::FS_CONTROLS, (SCREEN_W - cwid) / 2, CTRL_Y, cwid, chgt);
    let button = if fs.mode == NAME { (fs.kbd.kbd_button + 1) as u32 } else if fs.mode == CARD { u32::from(fs.pick) | u32::from(fs.card_new) << 1 | u32::from(crate::padtap::wants_modern()) << 2
        | u32::from(fs.option_row == 1) << 3 | u32::from(fs.option_row == 2) << 6 | u32::from(fs.hold) << 4 | u32::from(fs.session_only) << 5 } else { fs.confirm as u32 };
    let count = if fs.mode == CARD && !fs.card_new { fs.sound as u32 } else { fs.kbd.count as u32 };
    let mode = u32::from(fs.mode) | fs.op() << 4 | ((fs.kbd.kbd_y << 4 | fs.kbd.kbd_x) as u32) << 8 | count << 16 | button << 24
        | u32::from(fs.create_pending || fs.settings_pending) << 31;
    // SAFETY: single-threaded.
    unsafe {
        OOT_FILE_SELECT = state;
        OOT_FILE_SELECT_MODE = mode;
    }
}

/// The main window's contents (FileSelect_DrawWindowContents, FileSelect_DrawFileInfo). Returns the warning label shown (0
/// none, 1..3).
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn draw_main(fs: &Fs, frame: u32, files: &[Slot; NUM_FILES], pos_x: i32, c: i32, art_ok: bool) -> u32 {
    let dx = (((pos_x + 94) * MODEL_PX_Q12) >> 12) as i16;
    let win = &fs.win;
    let main = fs.mode == MAIN && win.step == Step::Main;
    let shift = |y: i16, offset: i32| flip(y - ((offset * MODEL_PX_Q12) >> 12) as i16, c);
    let height = |y: i16, h: i16| flip(y + h, c) - flip(y, c);
    match win.title() {
        None => {}
        Some(file_window::TITLE_ERASED) if art_ok => draw_label(LABEL_ERASED, pos_x, py(72, c)),
        Some(title @ 1..) if art_ok => {
            art(if title == file_window::TITLE_OPEN { OPEN_FILE } else { TITLES[usize::from(title) - 2] }, LABEL_CLUT, BlendMode::Opaque, pos_x, 72, 128, 16, c, 128);
        }
        _ => hud::draw_menu_header(HEADER_X + dx, flip(HEADER_Y, c), HEADER_W, height(HEADER_Y, HEADER_H)),
    }
    for i in 0..NUM_FILES {
        if !(win.shows_info(i) && art_ok) {
            continue;
        }
        // The info box behind the file at the top (a copy's below it), its hearts (healthCapacity / 16, ten to a row) and the deaths, hundreds
        // first (FileSelect_SplitNumber).
        let y = win.info_top(i) - 44;
        art(INFO_BOX, CLUT_BLUE, BlendMode::Opaque, pos_x - 6, y + 44, 168, 56, c, 128);
        let (capacity, deaths, quest_items) = match files[i] {
            Slot::Occupied { capacity, deaths, quest_items, .. } => (i32::from(capacity), i32::from(deaths), quest_items),
            _ => (0x30, 0, 0),
        };
        for j in 0..capacity / 16 {
            let (x, top) = if j < 10 { (pos_x + 63 + 9 * j, 28) } else { (pos_x + 63 + 9 * (j - 10), 20) };
            art(HEART, CLUT_HEART, BlendMode::Opaque, x, y + top, 10, 10, c, 128);
        }
        // The one spiritual stone or medallion this game gives (sQuestItemTextures, the first of the row).
        if quest_items & 1 << crate::pause::quest::KOKIRI_EMERALD != 0 {
            art(EMERALD, CLUT_EMERALD, BlendMode::Opaque, pos_x + 4, y + 10, 16, 16, c, 128);
        }
        for (k, digit) in [deaths / 100, deaths / 10 % 10, deaths % 10].into_iter().enumerate() {
            glyph(&fs.page, digit as u8, pos_x + 12 + 10 * k as i32, y + 24, 12, 12, c, (255, 255, 255));
        }
    }
    for (index, &(sprite, x, y, w, h)) in ITEMS.iter().enumerate() {
        let (shows, offset) = match index {
            0..=2 => (win.shows_file(index), win.y[index]),
            3 | 4 => (win.shows_action(index - 3), win.y[index]),
            _ => (win.shows_options(), 0),
        };
        if shows {
            hud::draw_filesel(sprite, x + dx, shift(y, offset), w, height(y, h));
        }
    }
    // Yes and Quit in the places of Copy and Erase.
    for (k, button) in [YES, QUIT].into_iter().enumerate() {
        if win.shows_action(2 + k) && art_ok {
            art(button, CLUT_BLUE, BlendMode::Opaque, pos_x - 6, action_top(win, k), 64, 16, c, 128);
        }
    }
    for (index, slot) in files.iter().enumerate() {
        let top = 44 - 16 * index as i32 + win.y[index];
        match slot {
            Slot::Failed(_) if !win.shows_file(index) => {}
            Slot::Failed(error) => font::draw_text(132 + dx, shift(ITEMS[index].2 + 3, win.y[index]), match error {
                ReadError::Storage(crate::manual_save::Error::Card(psx_mc::Error::NoCard)) => "NO CARD",
                ReadError::Storage(crate::manual_save::Error::Card(psx_mc::Error::NotFormatted)) => "UNFORMATTED",
                ReadError::Storage(crate::manual_save::Error::Codec(_)) => "BAD SAVE",
                ReadError::Scene(_) => "SCENE PENDING",
                _ => "READ ERROR",
            }, (255, 140, 100)),
            _ if fs.has_file(files, index) && art_ok => {
                // The name box and the connector, then the name.
                if win.shows_box(index) {
                    art(NAME_BOX, CLUT_BLUE, BlendMode::Opaque, pos_x + 58, top, 108, 16, c, 128);
                }
                if win.shows_connector(index) {
                    art(CONNECTOR, CLUT_BLUE, BlendMode::Opaque, pos_x + 46, top, 24, 16, c, 128);
                }
                if !win.shows_name(index) {
                    continue;
                }
                let name = match slot {
                    Slot::Occupied { name, .. } if !fs.named[index] => *name,
                    _ => fs.names[index],
                };
                for (k, &code) in name.iter().enumerate() {
                    glyph(&fs.page, code, pos_x - 9 + 0x40 + 14 + 10 * k as i32, win.name_top(index) - 1, 11, 12, c, (255, 255, 255));
                }
            }
            _ => {}
        }
    }
    // The memory card's lines (a PS1 addition) sit over the window's top: lower down they would cross Erase and Options.
    if fs.create_pending && fs.mode == MAIN {
        font::draw_text(60 + dx, 18, "SAVING...", (255, 255, 255));
    }
    if fs.work_error != 0 {
        let lines = crate::manual_save::REFUSALS[usize::from(fs.work_error - 1 & 3)];
        font::draw_text(60 + dx, 18, lines[0], (255, 140, 100));
        font::draw_text(60 + dx, 30, lines[1], (255, 255, 255));
    } else if let (slot, error @ 1..) = fs.create_error {
        if main && usize::from(slot) == fs.cursor {
            font::draw_text(60 + dx, 18, match error {
                2 => "NO MEMORY CARD: THIS FILE",
                3 => "CARD FULL, FREE 1 BLOCK: THIS FILE",
                4 => "CARD NOT FORMATTED: THIS FILE",
                _ => "THE MEMORY CARD FAILED: THIS FILE",
            }, (255, 140, 100));
            font::draw_text(60 + dx, 30, "WAS NOT SAVED. A STARTS IT ANYWAY", (255, 255, 255));
        }
    }
    if fs.cursor < NUM_FILES && matches!(files[fs.cursor], Slot::Failed(_)) && main {
        font::draw_text(60 + dx, 18, "A: RETRY  TRIANGLE: NEW GAME", (255, 255, 255));
        font::draw_text(60 + dx, 30, "WITHOUT LOADING OR SAVING", (255, 255, 255));
    }
    // The pulsing highlight: on the cursor's button in the main menu or a pick, on Yes or Quit while confirming.
    let p = pulse(frame);
    if main || win.picking() && win.cursor < file_window::QUIT {
        let (cursor, offset) = if main { (fs.cursor % NUM_ITEMS, 0) } else { (win.cursor, win.y[win.cursor]) };
        let (_, cx, cy, cw, ch) = ITEMS[cursor];
        hud::draw_filesel_modulated(hud::FS_HIGHLIGHT, cx - 4 + dx, shift(cy - 3, offset), cw + 8, height(cy - 3, ch + 6), (p, p, p));
    } else if fs.mode == CONFIRM || win.confirming() || win.picking() {
        let button = if fs.mode == CONFIRM { fs.confirm as usize } else if win.picking() { 1 } else { win.cursor };
        let top = action_top(win, button);
        let (x0, y0) = (px(pos_x - 10), py(top + 4, c));
        hud::draw_filesel_modulated(hud::FS_HIGHLIGHT, x0, y0, px(pos_x + 62) - x0, py(top - 20, c) - y0, (p, p, p));
    }
    if !art_ok || fs.mode != MAIN {
        return 0;
    }
    // `warningLabel` beside the button it is about: 1..3 the main menu's, then the picks'.
    let (label, row) = if main {
        let used = fs.used(files).into_iter().filter(|&used| used).count();
        (warning(fs.cursor, used).map_or(0, |label| label + 1), fs.cursor % NUM_ITEMS)
    } else {
        (win.warning, win.warning_at)
    };
    if label != 0 {
        draw_label(label - 1, pos_x + 0x3A, shift(ITEMS[row].2, if main { 0 } else { win.y[row] }));
    }
    u32::from(label)
}

/// The top of Yes (0) or Quit (1), where Copy and Erase stand in the main menu.
#[inline(always)]
fn action_top(win: &Window, k: usize) -> i32 {
    -12 - 16 * k as i32 + win.y[3 + k]
}

/// The name entry window (FileSelect_DrawNameEntry, FileSelect_SetNameEntryVtx, FileSelect_DrawKeyboard): the "Name" label,
/// the name box sliding in with the name, the keyboard, backspace and END, the two pulsing highlights, the character under the
/// cursor in yellow.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn draw_name_entry(fs: &Fs, frame: u32, c: i32) {
    let white = (255, 255, 255);
    let p = pulse(frame);
    art(NAME_LABEL, LABEL_CLUT, BlendMode::Opaque, -94, 72, 56, 16, c, 128);
    art(BACKSPACE, CLUT_BLUE, BlendMode::Opaque, 32, -48, 28, 16, c, 128);
    art(END_BUTTON, CLUT_BLUE, BlendMode::Opaque, 64, -48, 44, 16, c, 128);
    art(NAME_BOX, CLUT_BLUE, BlendMode::Opaque, NAME_BOX_X + fs.box_x, 72, 108, 16, c, 128);
    for (k, &code) in fs.kbd.name.iter().enumerate() {
        glyph(&fs.page, code, NAME_CHAR_X + 10 * k as i32 + fs.box_x, 69, 10, 10, c, white);
    }
    for (k, &code) in fs.page.iter().enumerate() {
        let (col, row) = ((k % 13) as i32, (k / 13) as i32);
        glyph(&fs.page, code, -96 + 16 * col, 38 - 16 * row, 12, 12, c, white);
    }
    if fs.mode != NAME {
        return;
    }
    // The name's cursor, then the keyboard's: a key, or the backspace / END button.
    let add = BlendMode::Add;
    let kbd = &fs.kbd;
    art(CHAR_HIGHLIGHT, CLUT_HIGHLIGHT, add, NAME_CHAR_X + 10 * kbd.count + fs.box_x - 6, 76, 24, 24, c, p);
    match kbd.kbd_button {
        KBD_END => art(MEDIUM_HIGHLIGHT, CLUT_HIGHLIGHT, add, 60, -44, 52, 24, c, p),
        KBD_BACKSPACE => art(SMALL_HIGHLIGHT, CLUT_HIGHLIGHT, add, 28, -44, 40, 24, c, p),
        _ if kbd.kbd_y != 5 => {
            let (x, top) = (-96 + 16 * kbd.kbd_x, 38 - 16 * kbd.kbd_y);
            art(CHAR_HIGHLIGHT, CLUT_HIGHLIGHT, add, x - 6, top + 6, 24, 24, c, p);
            glyph(&fs.page, fs.page[kbd.char_index.clamp(0, KEYS as i32 - 1) as usize], x, top, 12, 12, c, (255, 255, 0));
        }
        _ => {}
    }
}

/// Stream the cooked window, put its texels and palettes in VRAM and drop the chunk: what stays is its alpha ramp.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn load_window() -> Option<[u8; RAMP]> {
    let mark = loader::mark();
    let ramp = loader::load(CHUNK_WINDOW).and_then(|blob| {
        let texels = (WINDOW_W * WINDOW_H / 2) as usize;
        let labels = (3 * LABEL_W * LABEL_H / 2) as usize;
        if blob.len() < BLOB_TEXELS + texels + labels || &blob[0..4] != b"OFSW" {
            return None;
        }
        // The pause UI's band and palette rows are this screen's until the next area load uploads the pause art again.
        vram_map::modal_begin();
        let (px, py) = WINDOW_PAGE;
        let at = BLOB_TEXELS + texels;
        vram_map::put(vram_map::MODAL, VramRect::new(px, py, (WINDOW_W / 4) as u16, WINDOW_H as u16), &blob[BLOB_TEXELS..at]);
        let label_rect = VramRect::new(px, py + u16::from(LABEL_V), (LABEL_W / 4) as u16, (3 * LABEL_H) as u16);
        vram_map::put(vram_map::MODAL, label_rect, &blob[at..at + labels]);
        vram_map::put(vram_map::MODAL, VramRect::new(WINDOW_CLUT_SUB.0, WINDOW_CLUT_SUB.1, 16, 1), &blob[24..56]);
        vram_map::put(vram_map::MODAL, VramRect::new(WINDOW_CLUT_ADD.0, WINDOW_CLUT_ADD.1, 16, 1), &blob[56..88]);
        vram_map::put(vram_map::MODAL, VramRect::new(LABEL_CLUT.0, LABEL_CLUT.1, 16, 1), &blob[88..120]);
        // The prompt and the button sprites follow, each a u32 length and its OSPR padded to 4: header, file 1..3, copy,
        // erase, options, controls, highlight.
        let mut sprites: [&[u8]; 9] = [&[]; 9];
        let mut p = at + labels;
        for sprite in sprites.iter_mut() {
            let n = psx_math::le::read_u32(blob.get(p..p + 4)?, 0) as usize;
            *sprite = blob.get(p + 4..p + 4 + n)?;
            p = (p + 4 + n + 3) & !3;
        }
        hud::init_menu_header(sprites[0]);
        let [_, rest @ ..] = sprites;
        hud::init_filesel(&rest);
        let mut ramp = [0u8; RAMP];
        ramp.copy_from_slice(&blob[8..8 + RAMP]);
        Some(ramp)
    });
    loader::release(mark);
    ramp
}

/// The turning night sky (FileSelect_ConfigModeDraw): the eye at (1000 (cos a - sin a), -700, 1000 (sin a + cos a)) looks at
/// the origin, `a` (ZREG(11)) falling by 10 a game tick; Skybox_Draw at that eye with SKYBOX_NORMAL_SKY at skyboxTime 0:00,
/// which Environment_UpdateSkybox (skyboxConfig 2, z_kankyo.c gTimeBasedSkyboxConfigs) gives as the night sky unblended.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn sky(fb: &FrameBuffer, frame: u32) {
    let a = (-(frame as i32 * 10 / 3)) as i16;
    let (s, c) = (fixed::sin(a), fixed::cos(a));
    // Q12 * 1000 -> Q4 world units.
    let eye = [(1000 * (c - s)) >> 8, -700 * 16, (1000 * (s + c)) >> 8];
    let (r, _) = crate::titlecam::look_at(eye, [0, 0, 0]);
    scene::set_projection_plane(H_60);
    // The cube's edge rule can leave the first row and column uncovered: clear first (as the title does).
    fb.clear(SKY_TOP.0, SKY_TOP.1, SKY_TOP.2);
    skybox::draw(&r, 3, 3, 0);
}

/// FileSelect_UpdateMainMenu's warning for the button under the cursor: on Copy "No file to copy." (0) with no file and
/// "There is no empty file." (2) with three, on Erase "No file to erase." (1) with no file.
#[inline(always)]
fn warning(cursor: usize, used: usize) -> Option<u8> {
    match (cursor, used) {
        (3, 0) => Some(0),
        (3, NUM_FILES) => Some(2),
        (4, 0) => Some(1),
        _ => None,
    }
}

/// A warning label, white and opaque (FileSelect_DrawWindowContents: prim 255, 255, 255 at emptyFileTextAlpha 255), at
/// windowPosX + 0x3A on the row of the button it warns about (FileSelect_SetWindowContentVtx).
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn draw_label(label: u8, x: i32, y: i16) {
    let tpage = TexturePage::new(WINDOW_PAGE.0, WINDOW_PAGE.1, TextureDepth::Bit4).uv_word(0);
    let material = TextureMaterial::new(Clut::new(LABEL_CLUT.0, LABEL_CLUT.1).uv_word(), tpage);
    let x0 = px(x);
    let w = ((LABEL_W * MODEL_PX_Q12) >> 12) as i16;
    let h = ((LABEL_H * MODEL_PX_Q12) >> 12) as i16;
    let (u0, v0) = LABEL_AT[usize::from(label)];
    let (u1, v1) = (u0.saturating_add(LABEL_W as u8), v0 + LABEL_H as u8);
    gpu::draw_quad_textured_gouraud_material(
        [(x0, y), (x0 + w, y), (x0, y + h), (x0 + w, y + h)],
        [(u0, v0), (u1, v0), (u0, v1), (u1, v1)],
        [(128, 128, 128); 4],
        material,
    );
}

/// The retail sky behind the window (sampled on the N64 frame): near black navy at the top, a mid blue at half height, bright
/// blue at the bottom.
const SKY_TOP: (u8, u8, u8) = (0, 9, 34);
const SKY_MID: (u8, u8, u8) = (1, 17, 61);
const SKY_BOT: (u8, u8, u8) = (1, 60, 176);

/// The sky colour at screen row `y`, on the samples above.
#[inline(always)]
fn sky_at(y: i32) -> (i32, i32, i32) {
    let (a, b, t) = if y < 120 { (SKY_TOP, SKY_MID, y) } else { (SKY_MID, SKY_BOT, y - 120) };
    let mix = |p: u8, q: u8| i32::from(p) + (i32::from(q) - i32::from(p)) * t.clamp(0, 120) / 120;
    (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

/// The window (gFileSelWindow1DL..3DL with G_CC_MODULATEIA_PRIM and an XLU mode: the sky times 1 - alpha plus windowColor
/// times the texel's intensity times alpha, alpha = the texel's alpha times windowAlpha). The texel alpha depends on x only, so
/// it comes from the cooked ramp as vertex colours: one subtractive pass takes the sky's share out (the retail sky colour at
/// that row times alpha, through the white palette) and one additive pass adds the window colour (through the window palette).
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn window(ramp: &[u8; RAMP], pos_x: i32, window_alpha: i32, c: i32) {
    let tpage = TexturePage::new(WINDOW_PAGE.0, WINDOW_PAGE.1, TextureDepth::Bit4).uv_word(0);
    let sub = TextureMaterial::new(Clut::new(WINDOW_CLUT_SUB.0, WINDOW_CLUT_SUB.1).uv_word(), tpage)
        .with_blend_mode(BlendMode::Subtract);
    let add = TextureMaterial::new(Clut::new(WINDOW_CLUT_ADD.0, WINDOW_CLUT_ADD.1).uv_word(), tpage)
        .with_blend_mode(BlendMode::Add);
    // FileSelect_SetWindowVtx: x from windowPosX - 26 over 240, y from 80 down over 160.
    let sx = |t: i32| (160 + (((pos_x - 26 + t) * MODEL_PX_Q12) >> 12)) as i16;
    let sy = |t: i32| py(80 - t, c);
    // Alpha of ramp column k, 0..255, then as a texel modulation (128 = 1).
    let alpha = |k: usize| i32::from(ramp[k]) * window_alpha / 255;
    for k in 0..RAMP - 1 {
        let (a0, a1) = (alpha(k), alpha(k + 1));
        if a0 == 0 && a1 == 0 {
            continue;
        }
        let (t0, t1) = ((k * 16) as i32, (k * 16 + 16) as i32);
        for half in 0..2 {
            let (v0, v1) = (half * WINDOW_H / 2, half * WINDOW_H / 2 + WINDOW_H / 2);
            let verts = [(sx(t0), sy(v0)), (sx(t1), sy(v0)), (sx(t0), sy(v1)), (sx(t1), sy(v1))];
            let uvs = [(t0 as u8, v0 as u8), (t1 as u8, v0 as u8), (t0 as u8, v1 as u8), (t1 as u8, v1 as u8)];
            let taken = |a: i32, y: i16| {
                let (r, g, b) = sky_at(i32::from(y));
                let f = |c: i32| (c * a * 128 / (255 * 255)) as u8;
                (f(r), f(g), f(b))
            };
            gpu::draw_quad_textured_gouraud_material(
                verts,
                uvs,
                [taken(a0, verts[0].1), taken(a1, verts[1].1), taken(a0, verts[2].1), taken(a1, verts[3].1)],
                sub,
            );
            let (m0, m1) = ((a0 * 128 / 255) as u8, (a1 * 128 / 255) as u8);
            gpu::draw_quad_textured_gouraud_material(verts, uvs, [(m0, m0, m0), (m1, m1, m1), (m0, m0, m0), (m1, m1, m1)], add);
        }
    }
}

/// Vertical night-sky gradient filling the whole screen (also clears the frame), for a build without the skydome.
fn background() {
    const W: i16 = SCREEN_W;
    const H: i16 = 240;
    const TOP: (u8, u8, u8) = SKY_TOP;
    const MID: (u8, u8, u8) = SKY_MID;
    const BOT: (u8, u8, u8) = SKY_BOT;
    const HALF: i16 = H / 2;
    gpu::draw_tri_gouraud([(0, 0), (W, 0), (0, HALF)], [TOP, TOP, MID]);
    gpu::draw_tri_gouraud([(W, 0), (W, HALF), (0, HALF)], [TOP, MID, MID]);
    gpu::draw_tri_gouraud([(0, HALF), (W, HALF), (0, H)], [MID, MID, BOT]);
    gpu::draw_tri_gouraud([(W, HALF), (W, H), (0, H)], [MID, BOT, BOT]);
}

/// Subtractive full-screen darken (`255` = black, `0` = no-op).
#[inline(never)]
#[link_section = ".text.oot_boot"]
fn fade(v: i32) {
    let v = v.clamp(0, 255) as u8;
    if v == 0 {
        return;
    }
    const W: i16 = SCREEN_W;
    const H: i16 = 240;
    gpu::draw_tri_flat_blended([(0, 0), (W, 0), (0, H)], v, v, v, BlendMode::Subtract);
    gpu::draw_tri_flat_blended([(W, 0), (W, H), (0, H)], v, v, v, BlendMode::Subtract);
}
