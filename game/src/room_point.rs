//! OoT Lights_BindPoint at the actor's origin, with GTE matrix units.
pub type Light = ([i32; 3], i32, (u8, u8, u8));

#[derive(Clone, Copy)]
pub struct Sample {
    pub direction: [i16; 3],
    pub colour: [i16; 3],
}

impl Sample {
    pub const DARK: Self = Self {
        direction: [0; 3],
        colour: [0; 3],
    };
    #[inline(always)]
    pub fn peak(self) -> i16 {
        self.colour[0].max(self.colour[1]).max(self.colour[2])
    }
}

/// All supported radii are at most 300. Check the bound before forming
/// d² in Q14. A failed range test needs neither a square root nor division.
#[inline(never)]
#[optimize(size)]
pub fn sample(&(light, radius, rgb): &Light, at: [i32; 3]) -> Sample {
    let d = [light[0] - at[0], light[1] - at[1], light[2] - at[2]];
    if radius <= 0 || radius >= 512 || d.iter().any(|v| v.abs() >= radius) {
        return Sample::DARK;
    }
    let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    let r2 = radius * radius;
    if d2 >= r2 {
        return Sample::DARK;
    }

    // z_lights.c uses a direction of length 120, truncating to s8.
    // Keep seven fractional distance bits, then share one reciprocal.
    let dist = crate::fixed::isqrt_u32((d2 as u32) << 14).max(128) as i32;
    // A truncated reciprocal would turn a perfectly axial 120 into 119.
    let factor = (120 * 128 * 32768 + dist - 1) / dist;
    let remaining = ((r2 - d2) as u32) << 14;
    let fade = ((remaining + r2 as u32 - 1) / r2 as u32) as i32;
    let colours = [rgb.0, rgb.1, rgb.2];
    let mut out = Sample::DARK;
    for i in 0..3 {
        let dir = d[i] * factor / 32768;
        out.direction[i] = (dir * 4096 / 127) as i16;
        out.colour[i] = ((i32::from(colours[i]) * fade >> 14) << 4) as i16;
    }
    out
}
