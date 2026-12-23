//! `consolediag`: a diagnostic build for finding a freeze on a real console. It never ships.
//!
//! Two things, none of which the shipping build contains:
//!
//! * **Marks.** [`mark`] stores a site code in a small ring and bumps a beat counter. The main loops mark where they
//!   are (see [`site`]); the beat is what says the program is still moving.
//! * **A per-frame overlay**, hidden at boot (hold all four shoulder buttons and press Select to show or hide it).
//!   [`overlay`] prints the frame counter, the scene, the last mark and the hardware state (GPUSTAT, DMA channel 2,
//!   the interrupt registers, the GPU's recovery counters, the stack pointer) over the picture, in a small font
//!   drawn with flat rectangles so it needs no atlas, no texture page and no heap.
//!
//! The stop report (a program that stops moving, or a fatal fault: where the CPU is, the stack, the hardware
//! registers) is psx-rt's own: `consolediag` turns on its `console-diag` feature. This module installs nothing in
//! the exception vector.

use core::ptr::{addr_of, addr_of_mut, read_volatile, write_volatile};

/// Site codes. A code is the area in the top byte and the step in the low byte.
pub mod site {
    pub const MAIN_TOP: u32 = 0x0100;
    pub const VBL_WAIT_IN: u32 = 0x0200;
    pub const VBL_WAIT_OUT: u32 = 0x0201;
    pub const PAD_IN: u32 = 0x0300;
    pub const PAD_OUT: u32 = 0x0301;
    pub const MUSIC_IN: u32 = 0x0400;
    pub const MUSIC_OUT: u32 = 0x0401;
    pub const BG_DRAW_IN: u32 = 0x0500;
    pub const BG_DRAW_OUT: u32 = 0x0501;
    pub const BG_COPY_IN: u32 = 0x0502;
    pub const BG_COPY_OUT: u32 = 0x0503;
    /// Link's House sleep intro: loop top, after the background, after the letterbox and text, before the present.
    pub const SLEEP_TOP: u32 = 0x1000;
    pub const SLEEP_BG: u32 = 0x1001;
    pub const SLEEP_TEXT: u32 = 0x1002;
    pub const SLEEP_PRESENT: u32 = 0x1003;
    pub const SLEEP_DONE: u32 = 0x1004;
    /// Link's House wake-up intro: loop top, clock and pad, cutscene step, background, skeleton, flush, glow, text.
    pub const WAKE_TOP: u32 = 0x1100;
    pub const WAKE_CLOCK: u32 = 0x1101;
    pub const WAKE_STEP: u32 = 0x1102;
    pub const WAKE_BG: u32 = 0x1103;
    pub const WAKE_SKEL: u32 = 0x1104;
    pub const WAKE_FLUSH: u32 = 0x1105;
    pub const WAKE_GLOW: u32 = 0x1106;
    pub const WAKE_TEXT: u32 = 0x1107;
    pub const WAKE_PRESENT: u32 = 0x1108;
    pub const WAKE_DONE: u32 = 0x1109;
    /// The gameplay loop: top, the simulation, the present step, sky and background, room, actors, the flush, the tick wait.
    pub const GAME_TOP: u32 = 0x2000;
    pub const GAME_SIM: u32 = 0x2001;
    pub const GAME_PRESENT: u32 = 0x2002;
    pub const GAME_SKY: u32 = 0x2003;
    pub const GAME_ROOM: u32 = 0x2004;
    pub const GAME_ACTORS: u32 = 0x2005;
    pub const GAME_FLUSH: u32 = 0x2006;
    pub const GAME_WAIT: u32 = 0x2007;
    pub const GAME_FLUSH_WAIT: u32 = 0x2008;
    /// A scene load: start, each batch of sectors, the end.
    pub const LOAD_IN: u32 = 0x3000;
    pub const LOAD_SECTORS: u32 = 0x3001;
    pub const LOAD_OUT: u32 = 0x3002;
}

/// The marks and the overlay's state.
pub struct Diag {
    /// Bumped by every [`mark`].
    pub beat: u32,
    /// The last eight marks.
    pub ring: [u32; 8],
    pub ring_i: u32,
    /// The last mark.
    pub site: u32,
    pub frame: u32,
    pub scene: u32,
    /// Lowest stack pointer seen at a mark point.
    pub sp_min: u32,
    /// Bit 0: draw the interior background with the upload instead of the GPU copy. Bit 1: no retained proxy list.
    /// Bit 2: the overlay is shown (off at boot; all four shoulders plus Select toggle it).
    pub flags: u32,
    /// Gameplay frames drawn since boot.
    pub games: u32,
}

#[no_mangle]
pub static mut OOT_DIAG: Diag = Diag {
    beat: 0,
    ring: [0; 8],
    ring_i: 0,
    site: 0,
    frame: 0,
    scene: 0,
    sp_min: u32::MAX,
    flags: 0,
    games: 0,
};

/// The CD loader's record: load errors counted, the first and the last code, the last failing LBA, the reader's own
/// failure word, the most GetStat tries a Pause proof needed, how many proofs needed more than one, and how many
/// times the initial action-clip admission was retried.
#[no_mangle]
pub static mut OOT_DIAG_CD: [u32; 8] = [0; 8];

/// A load that failed (`code` is `LoadError::code`).
#[inline(never)]
#[optimize(size)]
pub fn note_load_error(code: u32, lba: u32, reader_word: u32) {
    // SAFETY: single-threaded.
    unsafe {
        let c = &mut *addr_of_mut!(OOT_DIAG_CD);
        if c[0] == 0 {
            c[1] = code;
        }
        c[0] += 1;
        c[2] = code;
        c[3] = lba;
        c[7] = reader_word;
    }
}

/// A Pause proof that needed `failed` GetStats before the drive said it had stopped.
#[inline(never)]
#[optimize(size)]
pub fn note_proof(failed: u32) {
    // SAFETY: single-threaded.
    unsafe {
        let c = &mut *addr_of_mut!(OOT_DIAG_CD);
        if failed > c[4] {
            c[4] = failed;
        }
        if failed > 0 {
            c[5] += 1;
        }
    }
}

/// The initial action-clip admission is being retried.
#[inline(never)]
pub fn note_retry() {
    // SAFETY: single-threaded.
    unsafe { (*addr_of_mut!(OOT_DIAG_CD))[6] += 1 };
}

/// A mark: the program is at `site`, and moving.
#[inline(never)]
#[optimize(size)]
pub fn mark(site: u32) {
    // SAFETY: single-threaded writes through raw pointers.
    unsafe {
        let d = addr_of_mut!(OOT_DIAG);
        let i = read_volatile(addr_of!((*d).ring_i));
        write_volatile(addr_of_mut!((*d).site), site);
        write_volatile(addr_of_mut!((*d).ring[(i & 7) as usize]), site);
        write_volatile(addr_of_mut!((*d).ring_i), i.wrapping_add(1));
        write_volatile(addr_of_mut!((*d).beat), read_volatile(addr_of!((*d).beat)).wrapping_add(1));
    }
}

/// Once per frame of the main loop: the frame and scene for the overlay, and the stack low-water mark.
pub fn tick(frame: u32, scene: u32) {
    // SAFETY: as `mark`.
    unsafe {
        let d = addr_of_mut!(OOT_DIAG);
        write_volatile(addr_of_mut!((*d).frame), frame);
        write_volatile(addr_of_mut!((*d).scene), scene);
        let sp = stack_pointer();
        if sp < read_volatile(addr_of!((*d).sp_min)) {
            write_volatile(addr_of_mut!((*d).sp_min), sp);
        }
    }
}

/// The current stack pointer.
#[inline(always)]
pub fn stack_pointer() -> u32 {
    let sp: u32;
    // SAFETY: reads `$sp` into a register.
    unsafe { core::arch::asm!("move {0}, $29", out(reg) sp, options(nomem, nostack, preserves_flags)) };
    sp
}

/// Switches the pad sets while the game runs. With L2 and R2 held, Square toggles bit 0 and Circle bit 1 of
/// [`Diag::flags`] (see there). With all four shoulder buttons held, Select shows or hides the state overlay (it is
/// hidden at boot; the stop report ignores it and appears on its own), Triangle spins forever and Cross executes
/// BREAK: each stops the program on purpose, so the freeze report can be seen on the console without waiting for a
/// real freeze (Triangle: the report appears after about seven seconds; Cross: at once). Called with every poll's
/// buttons.
#[inline(never)]
#[optimize(size)]
pub fn pad_switches(buttons: u16) {
    static mut PREV: u16 = 0;
    // SAFETY: single-threaded.
    let prev = unsafe { core::mem::replace(&mut *addr_of_mut!(PREV), buttons) };
    const SELECT: u16 = 1;
    const L1: u16 = 1 << 10;
    const R1: u16 = 1 << 11;
    const L2: u16 = 1 << 8;
    const R2: u16 = 1 << 9;
    const TRIANGLE: u16 = 1 << 12;
    const CIRCLE: u16 = 1 << 13;
    const CROSS: u16 = 1 << 14;
    const SQUARE: u16 = 1 << 15;
    if buttons & (L2 | R2) != (L2 | R2) {
        return;
    }
    let edge = buttons & !prev;
    if buttons & (L1 | R1) == (L1 | R1) {
        if edge & TRIANGLE != 0 {
            loop {
                // SAFETY: a no-op the optimiser must keep.
                unsafe { core::arch::asm!("nop", options(nomem, nostack)) };
            }
        }
        if edge & CROSS != 0 {
            // SAFETY: BREAK is the point.
            unsafe { core::arch::asm!("break", options(nomem, nostack)) };
        }
        if edge & SELECT != 0 {
            // SAFETY: as `mark`.
            unsafe {
                let f = addr_of_mut!(OOT_DIAG.flags);
                write_volatile(f, read_volatile(f) ^ FLAG_OVERLAY);
            }
        }
        return;
    }
    // SAFETY: as `mark`.
    unsafe {
        let f = addr_of_mut!(OOT_DIAG.flags);
        let mut v = read_volatile(f);
        if edge & SQUARE != 0 {
            v ^= 1;
        }
        if edge & CIRCLE != 0 {
            v ^= 2;
        }
        write_volatile(f, v);
    }
}

/// The interior background is drawn with the upload (flag bit 0).
#[inline(always)]
pub fn flag_upload_background() -> bool {
    // SAFETY: a volatile read.
    unsafe { read_volatile(addr_of!(OOT_DIAG.flags)) & 1 != 0 }
}

/// [`Diag::flags`] bit 2: the state overlay is shown.
const FLAG_OVERLAY: u32 = 4;

/// The retained proxy list is off (flag bit 1).
#[inline(always)]
pub fn flag_no_retained() -> bool {
    // SAFETY: a volatile read.
    unsafe { read_volatile(addr_of!(OOT_DIAG.flags)) & 2 != 0 }
}

// ---- text -------------------------------------------------------------------------------------------------------

/// The characters the screens use, in the order of [`FONT`]: hex digits first, so a digit's glyph is at its value.
const CHARS: &[u8] = b"0123456789ABCDEFGHILMNOPRSTUVY:- ";

/// A 3 x 5 font, fifteen bits a glyph: row 0 in bits 14..12, the left pixel the top bit of each row.
const FONT: [u16; 34] = [
    0b111_101_101_101_111, // 0
    0b010_110_010_010_111, // 1
    0b111_001_111_100_111, // 2
    0b111_001_111_001_111, // 3
    0b101_101_111_001_001, // 4
    0b111_100_111_001_111, // 5
    0b111_100_111_101_111, // 6
    0b111_001_010_010_010, // 7
    0b111_101_111_101_111, // 8
    0b111_101_111_001_111, // 9
    0b010_101_111_101_101, // A
    0b110_101_110_101_110, // B
    0b011_100_100_100_011, // C
    0b110_101_101_101_110, // D
    0b111_100_110_100_111, // E
    0b111_100_110_100_100, // F
    0b011_100_101_101_011, // G
    0b101_101_111_101_101, // H
    0b111_010_010_010_111, // I
    0b100_100_100_100_111, // L
    0b101_111_111_101_101, // M
    0b110_101_101_101_101, // N
    0b010_101_101_101_010, // O
    0b110_101_110_100_100, // P
    0b110_101_110_101_101, // R
    0b011_100_010_001_110, // S
    0b111_010_010_010_010, // T
    0b101_101_101_101_111, // U
    0b101_101_101_101_010, // V
    0b101_101_010_010_010, // Y
    0b000_010_000_010_000, // :
    0b000_000_111_000_000, // -
    0b000_000_000_000_000, // space
    0b000_000_000_000_000,
];

/// Pixels per font pixel, and from one character cell to the next.
const SCALE: i32 = 2;
const ADVANCE: i32 = 8;
/// Pixels from one row of text to the next.
const ROW: i32 = 12;

/// A flat rectangle straight to GP0 (screen coordinates under the current draw offset).
#[inline(never)]
fn rect(x: i32, y: i32, w: i32, h: i32, rgb: u32) {
    psx_io::gpu::wait_command_ready();
    psx_io::gpu::write_command(0x6000_0000 | rgb);
    psx_io::gpu::write_command(((y as u32) << 16) | (x as u32 & 0xFFFF));
    psx_io::gpu::write_command(((h as u32) << 16) | (w as u32 & 0xFFFF));
}

/// One character at `(x, y)`.
#[inline(never)]
fn ch(x: i32, y: i32, c: u8, rgb: u32) {
    let mut i = 0;
    while i < CHARS.len() && CHARS[i] != c {
        i += 1;
    }
    let bits = FONT[i];
    let mut b = 0;
    while b < 15 {
        if bits & (0x4000 >> b) != 0 {
            rect(x + (b % 3) * SCALE, y + (b / 3) * SCALE, SCALE, SCALE, rgb);
        }
        b += 1;
    }
}

/// One row: a tag character, then four 32-bit values in hex, on a black strip.
#[inline(never)]
fn row(y: i32, tag: u8, vals: &[u32; 4], rgb: u32) {
    rect(0, y - 1, 320, ROW, 0);
    ch(4, y, tag, rgb);
    let mut v = 0;
    while v < 4 {
        let mut d = 0;
        while d < 8 {
            let nib = (vals[v] >> (28 - d * 4)) & 0xF;
            ch(16 + v as i32 * 76 + d * ADVANCE, y, CHARS[nib as usize], rgb);
            d += 1;
        }
        v += 1;
    }
}

// ---- hardware registers -----------------------------------------------------------------------------------------

#[inline(always)]
fn reg(addr: u32) -> u32 {
    // SAFETY: a volatile read of a memory-mapped register (reads have no side effect on these).
    unsafe { read_volatile(addr as *const u32) }
}
const I_STAT: u32 = psx_hw::irq::I_STAT;
const I_MASK: u32 = psx_hw::irq::I_MASK;
const DMA2_CHCR: u32 = psx_hw::dma::CHANNEL_BASE + psx_hw::dma::CHANNEL_STRIDE * psx_hw::dma::channel::GPU + psx_hw::dma::CHCR;

// ---- the overlay ------------------------------------------------------------------------------------------------

/// The per-frame overlay, five rows at the top of the screen, shown only while [`FLAG_OVERLAY`] is set (all four
/// shoulders plus Select toggle it; hidden at boot). Draw it where the GPU is not walking an ordering
/// table (the present step, a cutscene frame): the text goes straight to GP0 over the current draw buffer.
///
/// Row `F`: frame, scene, last mark, beat. `G`: GPUSTAT, DMA channel 2 CHCR, I_STAT, I_MASK. `C`: GPU command-buffer
/// resets, faults stepped over, GTE interrupts skipped, stray interrupts. `S`: stack pointer, its lowest value,
/// the pad switches, the VBlank count. `X`: the last fault's EPC, BadVAddr, Cause, gameplay frames.
#[optimize(size)]
pub fn overlay() {
    // SAFETY: volatile reads of this module's state.
    let d = unsafe { &*addr_of!(OOT_DIAG) };
    let rd = |p: *const u32| unsafe { read_volatile(p) };
    if rd(addr_of!(d.flags)) & FLAG_OVERLAY == 0 {
        return;
    }
    row(2, b'F', &[rd(addr_of!(d.frame)), rd(addr_of!(d.scene)), rd(addr_of!(d.site)), rd(addr_of!(d.beat))], 0xFFFFFF);
    row(2 + ROW, b'G', &[psx_io::gpu::status().bits(), reg(DMA2_CHCR), reg(I_STAT), reg(I_MASK)], 0xFFFFFF);
    row(
        2 + 2 * ROW,
        b'C',
        &[
            psx_io::gpu::command_reset_count(),
            psx_rt::interrupts::fault_count(),
            psx_rt::interrupts::gte_skip_count(),
            psx_rt::interrupts::stray_interrupt_count(),
        ],
        0xFFFFFF,
    );
    row(2 + 3 * ROW, b'S', &[stack_pointer(), rd(addr_of!(d.sp_min)), rd(addr_of!(d.flags)), psx_rt::interrupts::vblank_count()], 0xFFFFFF);
    // SAFETY: volatile reads of this module's state.
    let cd = unsafe { &*addr_of!(OOT_DIAG_CD) };
    row(2 + 5 * ROW, b'R', &[cd[0], (cd[1] << 8) | cd[2], (cd[4] << 16) | cd[5], cd[6]], 0xFFFFFF);
    row(
        2 + 4 * ROW,
        b'X',
        &[
            psx_rt::interrupts::fault_pc(),
            psx_rt::interrupts::fault_bad_address(),
            psx_rt::interrupts::fault_cause(),
            rd(addr_of!(d.games)),
        ],
        0xFFFFFF,
    );
}
