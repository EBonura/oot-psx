//! Tiny PSoXide emulator-telemetry shim.
//!
//! The event writers are `psx_telemetry::emit` (the Expansion 2 ports are its job); they compile to
//! nothing unless this crate's `emulator-telemetry` or `jitlog` feature turns on its `emit` feature, so a
//! shipping build never touches the debug port. What stays here is the game's own: `visual_frame` and the
//! `JIT` log; `dprint` is `emit::debug_write` (no newline added, a line is built from many pieces).

pub use psx_telemetry::counter;
#[cfg(feature = "simprof")]
pub use psx_telemetry::stage;
pub use psx_telemetry::emit::{frame_begin, stage_begin, stage_end};

/// Write a string to the emulator's guest debug-log channel (include `\n` to flush a line; the
/// frontend prints it via `--guest-debug-log`). SDK `emit::debug_write`: nothing without the `emit` feature.
pub use psx_telemetry::emit::debug_write as dprint;

#[inline(always)]
pub fn visual_frame() {
    psx_telemetry::emit::counter(counter::VISUAL_FRAMES, 1);
    #[cfg(feature = "jitlog")]
    jit_flip();
}

/// Presentation-time log: one `JIT <kind> <tau>` line per picture shown, where `tau` is the game
/// time (in 1/16 vblank) the picture shows. A loop calls [`jit`] as it builds a frame; the line is
/// printed by [`visual_frame`] right after the frame is flipped, so the emulator's cycle stamp on
/// it falls in the same route tick as the flip. `warpcheck jitter` pairs the lines with the route
/// log's display flips: in a perfectly paced loop `tau` equals the flip time plus a constant.
#[cfg(feature = "jitlog")]
static mut JIT_PENDING: (&str, u32) = ("", 0);

#[cfg(feature = "jitlog")]
pub fn jit(kind: &'static str, tau_q4: u32) {
    // SAFETY: single-threaded.
    unsafe { JIT_PENDING = (kind, tau_q4) };
}
#[cfg(not(feature = "jitlog"))]
#[inline(always)]
pub fn jit(_kind: &'static str, _tau_q4: u32) {}

#[cfg(feature = "jitlog")]
fn jit_flip() {
    // SAFETY: single-threaded.
    let (kind, tau) = unsafe {
        let pending = JIT_PENDING;
        JIT_PENDING = ("", 0);
        pending
    };
    if kind.is_empty() {
        return;
    }
    dprint("JIT ");
    dprint(kind);
    dprint(" ");
    dprint(crate::font::dec_i32(tau as i32).as_str());
    dprint("\n");
}
