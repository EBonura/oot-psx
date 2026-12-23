//! `padlog`: the pad polls of a run, for replaying it in the emulator front end.
//!
//! Every poll of port 1 goes through [`read_pad`], one `psx_pad::Controllers` poll of port one. In a `padlog` build each result is printed as
//! `PD <buttons> <rx ry lx ly>` (hex), in poll order from boot. `tools/pad-tape` turns that log into a
//! poll-bound input tape (`PXITAPE2`): the front end then feeds poll N the sample the run read at poll N,
//! so a route the journey gate played (with its closed-loop `hold_until` steps) replays open-loop under
//! the profilers. Without `padlog` it is the bare `Controllers` poll.

use psx_io::periph::ControllerPort;
use psx_pad::{Controllers, PadState, Port, Rumble};

/// The pads. The first poll of a pad that answers runs the analog handshake (the boot calls `read_pad` once
/// before anything is drawn, so the title reads its first press); a garbled packet returns the last clean state.
static mut PADS: Controllers = Controllers::new();

/// One poll of port 1: what every simulation tick, cutscene frame and menu loop reads.
#[inline(always)]
fn poll() -> PadState {
    // SAFETY: single-threaded; no interrupt touches the pads. The token is a logic guard (zero-sized): the memory
    // card code takes its own for the length of a transaction and never overlaps a poll.
    unsafe { *(*core::ptr::addr_of_mut!(PADS)).poll(&mut ControllerPort::steal(), Port::One) }
}

/// The DualShock's large motor at `level` from the next poll on (0: off), the motor of a cutscene's
/// `CS_CMD_RUMBLE_CONTROLLER` (`cutscene::events`). The first call maps the motors (`Controllers::set_rumble`); a pad that is not a
/// DualShock in analog mode ignores it.
#[inline(never)]
pub fn set_rumble(level: u8) {
    // SAFETY: single-threaded, as `poll`.
    unsafe { (*core::ptr::addr_of_mut!(PADS)).set_rumble(&mut ControllerPort::steal(), Port::One, Rumble::new(false, level)) }
}

/// The scheme of the last play poll (`bind::scheme`) as the text page's cell step: 0 on a digital pad, `DIRECT_CELLS` while
/// the D-pad holds the three C items (a pad with sticks). The prompts read it (`direct`, `direct_cells`), so they show the
/// buttons `play_pad` is reading.
static mut DIRECT: u8 = 0;
/// How many cells on the D-pad's cell of an item's code is in the text page (`pad_font.rs` `DIRECT_SHIFT`).
const DIRECT_CELLS: u8 = 7;

/// The item scheme in force (`bind::scheme`), for the prompts.
#[inline(always)]
pub fn direct() -> bool {
    direct_cells() != 0
}

/// How many cells on the text page's cell of an item's code is under the scheme in force: 0, or 7 for the D-pad's cell.
#[inline(always)]
pub fn direct_cells() -> u8 {
    // SAFETY: single-threaded; written by `play_pad` only.
    unsafe { DIRECT }
}

/// One poll of port 1 for play (the game's own loop: the field, text, the shop, the ocarina, the pause): `read_pad`'s
/// state with its buttons translated to the logical ones of `game/bindings.rs` under the chosen scheme and the pad's mode. The title,
/// the file select and the name entry read `read_pad` itself: there the D-pad stays a D-pad on every pad.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn play_pad() -> PadState {
    let mut state = read_pad();
    let raw = state.buttons.bits();
    // SAFETY: single-threaded; the three statics are written here only (`MODERN`'s choice bit by `choose`).
    let ((modern, direct, jumping), logical) = crate::bind::poll((in_force(), direct(), unsafe { JUMPING }), wants_modern(), state.mode.has_sticks(), raw);
    unsafe { DIRECT = if direct { DIRECT_CELLS } else { 0 }; JUMPING = jumping; MODERN = MODERN & WANTED | if modern { IN_FORCE } else { 0 } };
    state.buttons = psx_pad::ButtonState::from_bits(logical);
    state
}
/// The logical jump button was held at the last play poll (`bind::with_jump`: the digital pad's chord lasts until Cross is let go).
static mut JUMPING: bool = false;
/// The control scheme: bit 0 (`WANTED`) the player's choice, Modern when set (the card at a new file, Options, or the file
/// opened); bit 1 (`IN_FORCE`) the scheme the last play poll read the pad with (`bind::in_force`).
static mut MODERN: u8 = 0;
const WANTED: u8 = 1;
const IN_FORCE: u8 = 2;

/// The player's choice of scheme: Modern or Classic.
#[inline(always)]
pub fn wants_modern() -> bool {
    // SAFETY: single-threaded.
    unsafe { MODERN & WANTED != 0 }
}

/// The scheme `play_pad` read the pad with at its last poll. The game loop gives it to Link after every play poll
/// (`Player::manual`): a scene change builds a new Link, who knows no scheme of his own.
#[inline(always)]
pub fn in_force() -> bool {
    // SAFETY: single-threaded.
    unsafe { MODERN & IN_FORCE != 0 }
}

/// Set the player's choice (the file select only: no play poll runs there, and `play_pad` takes it up on an empty pad).
#[inline(always)]
pub fn choose(modern: bool) {
    // SAFETY: single-threaded.
    unsafe { MODERN = MODERN & IN_FORCE | u8::from(modern) };
}

#[cfg(not(any(feature = "padlog", feature = "consolediag")))]
pub fn read_pad() -> PadState {
    poll()
}

#[cfg(all(feature = "consolediag", not(feature = "padlog")))]
pub fn read_pad() -> PadState {
    crate::diag::mark(crate::diag::site::PAD_IN);
    let state = poll();
    crate::diag::mark(crate::diag::site::PAD_OUT);
    crate::diag::pad_switches(state.buttons.bits());
    state
}

#[cfg(feature = "padlog")]
pub fn read_pad() -> PadState {
    let state = poll();
    let s = state.sticks;
    psx_rt::tty::print("PD ");
    psx_rt::tty::print_hex_u32(u32::from(state.buttons.bits()));
    psx_rt::tty::print(" ");
    psx_rt::tty::print_hex_u32(u32::from(s.right_x) | u32::from(s.right_y) << 8 | u32::from(s.left_x) << 16 | u32::from(s.left_y) << 24);
    psx_rt::tty::print("\n");
    state
}

/// `padsteer` (test-only): one poll of port 2, where a walk journey holds its waypoint (`steer.rs`).
#[cfg(feature = "padsteer")]
pub fn read_pad2() -> PadState {
    // SAFETY: as `poll`.
    unsafe { *(*core::ptr::addr_of_mut!(PADS)).poll(&mut ControllerPort::steal(), Port::Two) }
}
