//! The loading note shown when START skips an opening cutscene.
//!
//! A skip hands the console to blocking CD loads (the next beat's assets, then Kokiri Forest) that can run for
//! many seconds with nothing new on screen. [`show`] presents one black frame with "Loading..." at the bottom
//! left, in the textbox font and white of OoT's own messages; the loads keep that frame up, and the first frame
//! the next beat (or gameplay) draws replaces it, so it never appears over play.

use psx_gpu::framebuf::FrameBuffer;

use crate::{font, telemetry, vbl};

/// Left edge, and top of the 12 px glyphs, 8 px above the bottom of the 320x240 picture.
const X: i16 = 16;
const Y: i16 = 220;

/// Draw the note into the frame being built. Inlined, as [`show`]: only the Prologue and Nightmare images call them.
#[inline(always)]
pub fn draw() {
    font::draw_message_text(X, Y, "Loading...", (255, 255, 255), 255);
}

/// Replace the picture with black and "Loading..." and present it.
#[inline(always)]
pub fn show(fb: &mut FrameBuffer) {
    fb.clear(0, 0, 0);
    draw();
    vbl::wait();
    fb.swap(); crate::hud::note_draw_target(&fb);
    telemetry::visual_frame();
}
