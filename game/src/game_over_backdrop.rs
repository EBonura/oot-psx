//! Native pause/game-over cached rendered frame (z_play1237..1255/1372..1384).
//! No RAM framebuffer or renderer fallback: this mode owns the retired room
//! texture band320..639,Y0..239 and copies full existing RGB555 pixels.
use psx_gpu::{self as gpu,framebuf::FrameBuffer};
use psx_io::gpu::{pause_recording,write_command,status};
use crate::vram_map;
const X:u16=320;
const WIDTH:u16=320;
const HEIGHT:u16=240;

/// Recorded at the actual room::flush_async submission, before any flip.
#[derive(Clone,Copy)]
pub struct SceneFrame {buffer:u8,recovery:gpu::RecoveryStats}
impl SceneFrame {
    pub fn submitted(buffer:u8)->Self{Self{buffer,recovery:gpu::recovery_stats()}}
    pub fn submitted_since(buffer:u8,recovery:gpu::RecoveryStats)->Self{Self{buffer,recovery}}
    /// The framebuffer (0 or 1) the frame was drawn into.
    #[inline(always)]
    pub fn buffer(&self)->u8{self.buffer}
    /// No GPU recovery since the frame was submitted: its pixels are the frame as drawn.
    #[inline(always)]
    pub fn intact(&self)->bool{!recovered(self.recovery)}
}
pub struct Backdrop {ready:bool,owned:bool}
impl Backdrop {
    pub const fn new()->Self{Self{ready:false,owned:false}}
    pub fn ready(&self)->bool{self.ready}
    pub fn owns_mode(&self)->bool{self.owned}
    pub fn begin_mode(&mut self){self.owned=true;}
    /// The pause UI managed its own snapshot. It never borrowed BACKDROP.
    pub fn end_mode(&mut self){self.owned=false;self.ready=false;}
    /// Caller first stops world/actor/texture consumers and drains GPU/CD.
    /// Copy overwrites former room textures, so scene VRAM must be restored
    /// before the first resumed world draw, even if admission fails/retries.
    #[optimize(size)]
    pub fn capture(&mut self,fb:&FrameBuffer,frame:SceneFrame)->bool {
        self.owned=true;
        if fb.width!=WIDTH||fb.height!=HEIGHT||frame.buffer>1{return false;}
        let before=frame.recovery;
        crate::gpu_draw_sync();
        if recovered(before){return false;}
        self.ready=false; // a failed replacement copy cannot expose stale/partial pixels
        vram_map::lend(vram_map::BACKDROP);vram_map::permit(vram_map::BACKDROP,psx_vram::VramRect::new(X,0,WIDTH,HEIGHT));
        copy([0,fb.buffer_y(frame.buffer)],[X,0]);
        crate::gpu_draw_sync();
        if recovered(before){return false;}
        self.ready=true;true
    }
    #[optimize(size)]
    pub fn restore(&self,fb:&FrameBuffer)->bool {
        if !self.ready||fb.width!=WIDTH||fb.height!=HEIGHT{return false;}
        let before=gpu::recovery_stats();
        crate::gpu_draw_sync();if recovered(before){return false;}
        copy([X,0],[0,fb.buffer_y(fb.drawing)]);
        crate::gpu_draw_sync();!recovered(before)
    }
    /// Only after scene code/assets/VRAM have been re-admitted and all GPU
    /// reads of the saved frame have completed. No failure clears this owner.
    pub fn scene_restored(&mut self,frame:SceneFrame)->bool {
        if !self.owned||frame.buffer>1{return false;}
        crate::gpu_draw_sync();
        if recovered(frame.recovery){return false;}
        self.ready=false;self.owned=false;vram_map::unlend(vram_map::BACKDROP);true
    }
    /// Target texture uploads overwrite the saved room band. Failure after
    /// this point keeps mode/input ownership and the last displayed frame;
    /// caller must not restore stale pixels or resume an old scene renderer.
    pub fn target_vram_begins(&mut self){self.ready=false;}
    /// Recovery invalidates cached pixels, but cannot relinquish mode/input.
    pub fn cached_pixels_lost(&mut self){self.ready=false;}

}
fn copy(from:[u16;2],to:[u16;2]) {
    copy_width(from, to, WIDTH);
}
#[inline(always)]
pub(crate) fn copy_width(from:[u16;2],to:[u16;2],width:u16) {
    let _direct=pause_recording();
    // Published psx_hw::gpu::gp0::COPY_VRAM_TO_VRAM. Four GP0 words, raw16bpp;
    // independent of draw area, offset, CLUT, texture window and mask palette.
    let mask=(status().bits()>>11)&3;
    write_command(0xE600_0000); // preserve copied pixel bit15; ignore retired texture masks
    write_command(0x8000_0000);
    write_command(u32::from(from[0])|(u32::from(from[1])<<16));
    write_command(u32::from(to[0])|(u32::from(to[1])<<16));
    write_command(u32::from(width)|(u32::from(HEIGHT)<<16));
    write_command(0xE600_0000|mask);
}

fn recovered(before:gpu::RecoveryStats)->bool {
    let after=gpu::recovery_stats();
    before.dma_aborts!=after.dma_aborts||before.command_resets!=after.command_resets
}
