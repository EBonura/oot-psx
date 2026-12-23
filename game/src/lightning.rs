//! The lightning bolts of the scripted storms (`CS_MISC_LIGHTNING`: `Environment_AddLightningBolts`, `Environment_DrawLightning`,
//! z_kankyo.c): the nightmare's, the creation story's in Gerudo Valley and the vision's. One body, inlined into each scene's code image.

use crate::fixed::{cos, sin};
use crate::vram::TexSlot;
use psx_gpu::{self as gpu, material::BlendMode};

/// `CS_MISC_LIGHTNING`.
pub const MISC: u16 = 2;

/// The strike playing, where it stands, and the next script frame to read.
#[derive(Default)]
pub struct Lightning {
    /// The strike's first frame plus one, 0 before the first.
    strike: u32,
    foot: [i32; 2],
    pub next: u32,
}

/// A strike asks for three bolts, of which three can be active, so an entry inside the strike before it adds none. Each stands 9,500
/// units ahead of the eye of the strike's first frame (within 2,500 of that point, 4,000 to 5,000 up, leant at most 20 degrees about x
/// and z), waits three updates more than the one before and shows its eight frames, one an update. `gEffLightningDL` maps its 32 x 96
/// texels to half of its 31 x 95 quad (scaled 22 by 100); the other half clamps to empty texels. Drawn between the sky and the scene,
/// which hides what the depth buffer hides.
///
/// `started`: the script's entry from [`Lightning::next`] up to `frame`. `eye` (x, z, units) and `yaw`: the camera's. `slot`: the bolt's
/// eight frames (`oot-extract` lightning.rs). `screen`: a world point on the screen.
#[inline(always)]
pub fn draw(l: &mut Lightning, started: Option<u32>, frame: u32, eye: [i32; 2], yaw: i16, slot: Option<&TexSlot>,
    screen: impl Fn([i32; 3]) -> Option<(i16, i16)>) {
    const LAST: u32 = 3 * 3 + 7;
    l.next = frame + 1;
    if l.strike == 0 || frame + 1 > l.strike + LAST {
        let Some(start) = started else { return };
        l.strike = start + 1;
        l.foot = [eye[0] + (sin(yaw) * 9500 >> 12), eye[1] + (cos(yaw) * 9500 >> 12)];
    }
    let Some(slot) = slot.filter(|slot| slot.valid) else { return };
    let mut seed = l.strike.wrapping_mul(0x9E37_79B1);
    for bolt in 1..=3 {
        // `Rand_ZeroOne` about zero, Q12 (the LCG of `Rand_Next`).
        let mut spread = |range: i32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 20) as i32 - 2048) * range >> 12
        };
        let at = [l.foot[0] + spread(5000), 4500 + spread(1000), l.foot[1] + spread(5000)];
        // 40 degrees across.
        let (pitch, roll) = (spread(7282) as i16, spread(7282) as i16);
        let shown = (frame + 1).wrapping_sub(l.strike + 3 * bolt);
        if shown > 7 {
            continue;
        }
        // The quad's corners in turn, the trigonometry once: this body sits in two small code images.
        let (sr, cr, sp, cp) = (sin(roll), cos(roll), sin(pitch), cos(pitch));
        let mut quad = [(0i16, 0i16); 4];
        let mut seen = true;
        for (i, corner) in quad.iter_mut().enumerate() {
            let x = if i & 1 == 0 { -330 } else { 11 };
            let y = if i & 2 == 0 { 0 } else { -4750 };
            let up = (x * sr + y * cr) >> 12;
            match screen([at[0] + ((x * cr - y * sr) >> 12), at[1] + (up * cp >> 12), at[2] + (up * sp >> 12)]) {
                Some(p) => *corner = p,
                None => seen = false,
            }
        }
        if seen {
            let (u, v) = (slot.u_off + shown as u8 * 16, slot.v_off);
            gpu::draw_quad_textured_material(quad, [(u, v), (u + 15, v), (u, v + 95), (u + 15, v + 95)], slot.material().with_blend_mode(BlendMode::Add));
        }
    }
}
