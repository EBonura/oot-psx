//! EnViewer_DrawFireEffects. Zero-filled with the rest of the Story owner.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Fire {
    hundredths: u8,
    pub scale: u8,
    placed: u8,
    // Signed eight-unit increments, from 50 to -50.
    z: i8,
}

impl Fire {
    #[inline(always)]
    pub fn tick(&mut self, index: usize, random: &mut crate::collectible::Random) {
        // Initialization and reset preserve the previous position. That
        // means one draw at the origin and a hold at the end of each run.
        if self.scale == 0 || self.hundredths == 101 {
            self.hundredths = if self.scale == 0 { (index as u8 / 2) * 10 } else { 0 };
            // Q12 round((12 + 5 * Rand_ZeroOne()) * 0.001). The random
            // fraction has 23 bits, so division by 1000 * 2^11 suffices.
            self.scale = (((12 << 23) + 5 * random.zero_one() + 1_024_000) / 2_048_000) as u8;
        } else {
            // All ten starts land a fraction short of one in single
            // precision. The next step clamps it to exactly one.
            self.hundredths += 1;
            self.z = 50 - self.hundredths.min(100) as i8;
            self.placed = 1;
        }
    }

    #[inline(always)]
    pub fn position(&self, index: usize) -> [i32; 3] {
        let x = if index % 2 == 0 { 100 } else { -100 };
        let placed = i32::from(self.placed);
        [x * placed, -420 * placed, i32::from(self.z) * 8]
    }
}
