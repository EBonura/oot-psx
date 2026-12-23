//! Console text, out of line. `psx_rt::tty::println` unrolls into one `putchar` call per byte of a constant string at every call site
//! (12 bytes a character): the fatal messages of the resident image alone were over 3 KB of text. These wrappers keep one copy of the
//! loop, so a message costs a pointer and a length.
#![allow(dead_code)]

/// Write a string and a newline to the BIOS console.
#[inline(never)]
pub fn println(text: &str) {
    psx_rt::tty::println(text);
}

/// Write a string to the BIOS console.
#[inline(never)]
pub fn print(text: &str) {
    psx_rt::tty::print(text);
}

pub use psx_rt::tty::print_hex_u32;
