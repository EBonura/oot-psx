//! The BRIGHTNESS setting: one step of `psx_display::Brightness`, drawn as the SDK's overlay packet just before a frame is
//! presented, and kept on the card by `brightness_card` as a `psx_settings` file of its own (the OOTPSX save files are not touched).
//! At the default step nothing is sent, so every frame is the frame as drawn.
use psx_display::Brightness;
use psx_gpu::{display::Resolution, framebuf::FrameBuffer};
use crate::manual_save::GameCard;

/// The step as `Brightness::to_byte` in a word (zero is the default; DARKER 1 is 255). Read by the pause menu and the journeys.
#[no_mangle]
pub static mut OOT_BRIGHTNESS: u32 = 0;

/// Low byte is the NTSC sound setting, next byte is Switch (0) or Hold (1).
/// Only file select and the boot load can replace this single-threaded word.
#[no_mangle]
pub static mut OOT_OPTIONS: u32 = 0;

#[inline(always)]
pub fn sound_mode() -> u8 {
    unsafe { OOT_OPTIONS as u8 }
}

#[inline(always)]
pub fn hold_target() -> bool {
    unsafe { OOT_OPTIONS & 0x100 != 0 }
}

#[inline(always)]
pub fn apply_options(pair: [u8; 2]) {
    unsafe { OOT_OPTIONS = u32::from(u16::from_le_bytes(pair)); }
}

pub fn current() -> Brightness {
    Brightness::from_byte(unsafe { OOT_BRIGHTNESS } as u8)
}

/// Move the step `delta` places (stops at the ends).
pub fn step(delta: i8) {
    unsafe { OOT_BRIGHTNESS = u32::from(current().stepped(delta).to_byte()) };
}

/// Present `fb` with the overlay over the finished frame (HUD and menus included).
#[inline(never)]
#[optimize(size)]
pub fn swap(fb: &mut FrameBuffer) {
    if let Some(overlay) = current().overlay(Resolution::R320X240) {
        for word in overlay.words() {
            psx_io::gpu::wait_command_ready();
            psx_io::gpu::write_command(word);
        }
    }
    fb.swap(); crate::hud::note_draw_target(&fb);
}

/// The saved step, if the card holds one. No card, an unformatted card or a damaged file leave the step as it is.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(all(target_arch = "mips", not(feature = "modeltest")), link_section = ".text.oot_boot")] // boot_assets is its one caller
pub fn load(card: &mut GameCard) {
    if let Some((saved, pair)) = crate::brightness_card::read_setup(card) {
        if let Some(pair) = pair { apply_options(pair); }
        unsafe { OOT_BRIGHTNESS = u32::from(saved.to_byte()) };
    }
}

/// Write the step to the card. A missing, unformatted or full card is ignored: the setting stays for this session and
/// the game is never formatted or blocked for it.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")] // only the pause image calls it
pub fn save() {
    let mut card = crate::manual_save::game_card();
    let _ = crate::brightness_card::write(&mut card, current());
}

/// The pause menu's row, drawn as one string: `BRIGHTNESS: DEFAULT` and the Select prompt, and `BRIGHTNESS: < DARKER 2 >` in gold while
/// SELECT has it open for the stick.
/// Under the info panel, at the frame's foot: the top is the HUD's (the hearts, Return, Save and Decide).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
#[optimize(size)]
pub fn draw_row(editing: bool) {
    let mut line = [0u8; 40];
    let mut at = 0;
    let mut put = |text: &str| {
        let bytes = text.as_bytes();
        line[at..at + bytes.len()].copy_from_slice(bytes);
        at += bytes.len();
    };
    put("BRIGHTNESS: ");
    put(if editing { "< " } else { "" });
    put(current().label().as_str());
    // Closed, the row ends with the prompt of the button that opens it: the text page's cell for `bind::L`, Select (`pad_font.rs`).
    const _: () = assert!(crate::message::TOKEN_GLYPH_FIRST + 2 == 3);
    put(if editing { " >" } else { "  \x03" });
    let tint = if editing { (128, 128, 0) } else { (128, 128, 128) };
    crate::font::draw_text(40, 224, core::str::from_utf8(&line[..at]).unwrap_or(""), tint);
}
