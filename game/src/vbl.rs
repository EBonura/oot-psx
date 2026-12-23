//! The VBlank IRQ runtime, on for the whole run.
//!
//! `psx_rt::interrupts::install_vblank_counter` points the general exception vector at psx-rt's
//! handler (VBlank-only, `$k0/$k1` only, it also steps over the GTE command an IRQ lands on) and
//! enables CPU interrupts. [`install`] does that once, at the top of `main`, and nothing takes it
//! down again: the title, the cutscenes, the menus and gameplay all read the same free-running count,
//! and the game clock ([`crate::frametime`]) is `psx_tick` on it.
//!
//! Until 2026-10-16 gameplay ran with interrupts off because the Deku Tree "booted to a black-screen
//! hang" with the handler installed. That cannot be reproduced on the current SDK: with the handler
//! live through gameplay the Kokiri and Deku Tree journeys run as before, the fault counters stay at
//! zero and the spawn frame rate is unchanged (see NOTES.md H2b). The old hang predates the SDK
//! reader restoring `I_MASK` after every CD stream and the handler's GTE rule.
//!
//! The SDK's `gpu::vsync()` must not be used: it resets Timer 1 and spins until it counts 242
//! lines, which never finishes on PSoXide since its Timer 1 VBlank-phase change (emulator 8eae633).

/// Install the VBlank counter and enable interrupts. Call once, before anything waits on a VBlank.
pub fn install() {
    psx_rt::interrupts::install_vblank_counter();
    // The music pumps from a VBlank hook on psx-rt's dispatcher: one sequencer pump per field, whatever the frame takes
    // (see `music::pump_irq`).
    #[cfg(not(feature = "nomusic"))]
    psx_rt::dispatch::on_vblank(crate::music::pump_irq).unwrap();
}

/// Monotonic VBlank count since [`install`].
#[inline]
pub fn count() -> u32 {
    psx_rt::interrupts::vblank_count()
}

/// Wait for the next VBlank, in place of the SDK's deprecated `gpu::vsync()`. Out of line: a wait (run_game held a 600 B copy).
#[inline(never)]
pub fn wait() {
    #[cfg(feature = "consolediag")]
    crate::diag::mark(crate::diag::site::VBL_WAIT_IN);
    let start = count();
    while count() == start {}
    #[cfg(feature = "consolediag")]
    crate::diag::mark(crate::diag::site::VBL_WAIT_OUT);
}
