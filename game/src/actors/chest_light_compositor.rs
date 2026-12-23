//! Scoped original two-cycle child destination and strip uploads.
use crate::chest_light_geometry::material::Bank;

/// Numeric-only checked VRAM loan, rebuilt after every room/actor texture
/// upload. The caller destroys this loan BEFORE room layout or kit retirement.
/// Source/views never live in this state. A four-row buffer replaces a full
/// 16KiB RAM image without dropping any destination pixel.
pub struct Compositor {
    rects: [(u16, u16); 2],
    active: bool,
}
impl Compositor {
    pub const STRIP_WORDS: usize = 128 * 4 / 2;
    #[inline(always)]
    pub fn new() -> Option<Self> {
        Some(Self {
            rects: crate::texanim::treasure_rects()?,
            active: true,
        })
    }
    #[inline(always)]
    pub fn clear(&mut self, slots: &mut [crate::vram::TexSlot]) {
        self.active = false;
        for slot in slots {
            slot.valid = false;
        }
    }
    #[inline(never)]
    #[cfg_attr(
        target_arch = "mips",
        link_section = ".overlay.oot_treasure_light.text"
    )]
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub fn update(
        &self,
        bank: &Bank,
        slots: &mut [crate::vram::TexSlot],
        frame: u32,
        alpha_main: u8,
        alpha_secondary: u8,
        words: &mut [u32],
    ) -> bool {
        use psx_gpu::material::{TextureMaterial, TextureWindow, TexturedGouraudPacketMaterial};
        use psx_vram::{TextureDepth, TexturePage, VramRect}; crate::vram_map::claim_for_scene(crate::vram_map::COMP);
        if !self.active || words.len() != Self::STRIP_WORDS || slots.len() != 2 {
            return false;
        }
        let Some(first) = bank.record(0) else {
            return false;
        };
        let Some(second) = bank.record(1) else {
            return false;
        };
        if [first, second].iter().any(|r| r.texture >= 2) {
            return false;
        }
        // u32 arena words meet the SDK's aligned upload requirements. Each
        // upload completes synchronously before the next strip reuses them.
        let pixels =
            unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u16>(), 128 * 4) };
        for (index, record) in [first, second].into_iter().enumerate() {
            let alpha = if record.secondary {
                alpha_secondary
            } else {
                alpha_main
            };
            let (x, y) = self.rects[index];
            if x != 640 || y % 64 != 0 || y + 64 > 256 {
                return false;
            }
            for row in (0..64).step_by(4) {
                // Strip 0 repeats the texture's first scanline and strip 40 its last: the strips after them are the same pixels.
                if !matches!(row, 4 | 44..) && !bank.compose_strip(frame, alpha, row as i32 - 8, pixels) {
                    return false;
                }
                let bytes =
                    unsafe { core::slice::from_raw_parts(pixels.as_ptr().cast::<u8>(), 1024) };
                crate::vram_map::put_aligned(crate::vram_map::COMP, VramRect::new(x, y + row as u16, 128, 4), bytes);
            }
        }
        // A0 uploads do not invalidate the texture cache. Issue the SDK's
        // checked GP0(01h) after all strips and before any sampled primitive.
        {
            let _recording = psx_io::gpu::pause_recording();
            psx_io::gpu::write_command(psx_hw::gpu::gp0::CLEAR_CACHE);
        }
        // Publish only after BOTH complete original images have been uploaded.
        for (index, record) in [first, second].into_iter().enumerate() {
            let (x, y) = self.rects[index];
            let material =
                TextureMaterial::new(0, TexturePage::new(640, 0, TextureDepth::Bit15).uv_word(0))
                    .with_texture_window(TextureWindow::power_of_two_tile(0, y as u8, 128, 64));
            slots[record.texture as usize] = crate::vram::TexSlot {
                packet: TexturedGouraudPacketMaterial::from_texture(material),
                u_off: (x - 640) as u8,
                v_off: y as u8,
                valid: true,
                mip: [crate::vram::NO_MIP; 3],
                fog_inv: [256; 3],
            };
        }
        true
    }
}
