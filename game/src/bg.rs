//! Pre-rendered room background (`OBG1`).
//!
//! OoT's Type-1 rooms (Link's House, shops, ...) are a JPEG image the N64 RSP
//! decodes into the framebuffer, with the 3D actors drawn on top -- the same
//! technique Resident Evil and the pre-render Final Fantasies used on the PS1.
//! We bake the JPEG to a 16-bit image at extract time (`oot-extract --bg`) and,
//! each frame, DMA it straight into the back framebuffer before compositing 3D.
//!
//! Asset layout: `"OBG1"`, `width: u16`, `height: u16`, then `width*height`
//! ABGR1555 pixels (little-endian) -- exactly the PS1 framebuffer format.

use psx_gpu::framebuf::FrameBuffer;
use psx_gpu::{self as gpu, material::TextureMaterial};
use psx_vram::{TextureDepth, TexturePage, VramRect};

use crate::vram_map::{self, FB, PROXY};

/// The Type-1 depth proxy samples the same pixels as the pre-rendered image.
/// House room geometry has no visible material; it only orders actors against
/// the photographed furniture. Its source occupies the unused room-texture band.
const PROXY_TEXTURE_X: u16 = 320;

/// Where the sleep beat keeps a dimmable copy: texture pages 9 and 13, past the house panorama's four pages.
const DIM_TEXTURE_X: u16 = 576;

/// A borrowed view over an `OBG1` background blob.
pub struct Background<'a> {
    width: u16,
    height: u16,
    pixels: &'a [u8],
    /// What follows the pixels: a house's panorama (`panorama.rs`), else nothing.
    pub tail: &'a [u8],
}

impl<'a> Background<'a> {
    /// Parse an `OBG1` blob. Returns `None` on bad magic / truncation.
    pub fn new(blob: &'a [u8]) -> Option<Self> {
        if blob.len() < 8 || &blob[0..4] != b"OBG1" {
            return None;
        }
        let width = psx_math::le::read_u16(blob, 4);
        let height = psx_math::le::read_u16(blob, 6);
        let n = width as usize * height as usize * 2;
        if blob.len() < 8 + n {
            return None;
        }
        Some(Self {
            width,
            height,
            pixels: &blob[8..8 + n],
            tail: &blob[8 + n..],
        })
    }

    /// Blit the background into the back framebuffer. Call before drawing 3D so
    /// actors composite on top; replaces `fb.clear()` (the image fills the buffer).
    pub fn draw(&self, fb: &FrameBuffer) {
        #[cfg(feature = "consolediag")]
        crate::diag::mark(crate::diag::site::BG_DRAW_IN);
        let by = fb.buffer_y(fb.drawing);
        vram_map::put_aligned(FB, VramRect::new(0, by, self.width, self.height), self.pixels);
        #[cfg(feature = "consolediag")]
        crate::diag::mark(crate::diag::site::BG_DRAW_OUT);
    }

    /// [`Background::draw`] for the gameplay interior path, where the proxy copy of this image is resident: the room's depth
    /// proxy samples the copy at `PROXY_TEXTURE_X` on every frame it draws (`capture_panorama_proxy` replaces it for the shop's
    /// shelf and a house's pivot view, which never come here; the scene entry and the way back upload it), so the picture is already in VRAM and a GPU
    /// copy puts it in the buffer. The CPU upload fed 38,400 words through the FIFO, 0.4 M cycles a frame.
    pub fn draw_resident(&self, fb: &FrameBuffer) {
        if !self.supports_proxy() {
            return self.draw(fb);
        }
        let by = fb.buffer_y(fb.drawing);
        let words = [
            psx_hw::gpu::gp0::COPY_VRAM_TO_VRAM,
            u32::from(PROXY_TEXTURE_X),
            u32::from(by) << 16,
            u32::from(self.width) | (u32::from(self.height) << 16),
        ];
        #[cfg(feature = "consolediag")]
        crate::diag::mark(crate::diag::site::BG_COPY_IN);
        for word in words {
            psx_io::gpu::wait_command_ready();
            psx_io::gpu::write_command(word);
        }
        #[cfg(feature = "consolediag")]
        crate::diag::mark(crate::diag::site::BG_COPY_OUT);
    }

    /// Upload this picture where [`Background::draw_dimmed`] samples it (the sleep beat's loan: right of the panorama).
    pub fn upload_dimmable(&self) {
        vram_map::put_aligned(
            vram_map::CUTSCENE,
            VramRect::new(DIM_TEXTURE_X, 0, self.width, self.height),
            self.pixels,
        );
    }

    /// Draw the [`Background::upload_dimmable`] copy multiplied by `tint / 128` (128 is unmodulated). The original draws
    /// its black screen fill twice over this picture, so the picture needs a multiply the GPU's blend modes lack.
    pub fn draw_dimmed(&self, tint: u8) {
        let colors = [(tint, tint, tint); 4];
        let (w, h) = (self.width as i16, self.height as i16);
        for (x0, x1, page) in [(0i16, 256i16.min(w), 0u16), (256, w, 256)] {
            if x1 <= x0 {
                continue;
            }
            let tpage = TexturePage::new(DIM_TEXTURE_X + page, 0, TextureDepth::Bit15).uv_word(0);
            let u1 = (x1 - x0 - 1) as u8;
            let v1 = (h - 1) as u8;
            gpu::draw_quad_textured_gouraud_material(
                [(x0, 0), (x1, 0), (x0, h), (x1, h)],
                [(0, 0), (u1, 0), (0, v1), (u1, v1)],
                colors,
                TextureMaterial::new(0, tpage),
            );
        }
    }

    pub fn supports_proxy(&self) -> bool {
        self.width == 320 && self.height == 240
    }

    /// Upload once on scene entry. The first 128 columns use the page at x320;
    /// the remaining 192 use the overlapping page at x448. Both sample these
    /// same source pixels below the actor texture band.
    pub fn upload_proxy_texture(&self) {
        vram_map::lend(PROXY);
        vram_map::put(
            PROXY,
            VramRect::new(PROXY_TEXTURE_X, 0, self.width, self.height),
            self.pixels,
        );
    }

    /// Sample the already drawn panorama through the original room's depth
    /// geometry. The existing screen-space proxy UVs then preserve its colors
    /// while sorting occluders and actors in the shared ordering table.
    #[inline(never)]
    #[optimize(size)]
    pub fn capture_panorama_proxy(&self, fb: &FrameBuffer) {
        debug_assert!(self.supports_proxy());
        vram_map::lend(PROXY);
        vram_map::permit(PROXY, VramRect::new(PROXY_TEXTURE_X, 0, 320, 240));
        // Panorama packets are direct GP0 draws, not this frame's pending OT.
        // Finish them before copying the DRAW buffer, without presenting it.
        psx_gpu::wait_idle();
        let words = [
            psx_hw::gpu::gp0::mask_bit(true, false),
            psx_hw::gpu::gp0::COPY_VRAM_TO_VRAM,
            u32::from(fb.buffer_y(fb.drawing)) << 16,
            u32::from(PROXY_TEXTURE_X),
            320 | (240 << 16),
            psx_hw::gpu::gp0::mask_bit(false, false),
            psx_hw::gpu::gp0::CLEAR_CACHE,
        ];
        // Forced bit15 makes copied black pixels opaque raw-texture samples.
        // This straight-line sequence always restores the game's E6off state.
        for word in words {
            psx_io::gpu::wait_command_ready();
            psx_io::gpu::write_command(word);
        }
        psx_gpu::wait_idle();
    }
}
