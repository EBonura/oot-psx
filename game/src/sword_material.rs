//! Original child Kokiri blade's G_TEXTURE_GEN_LINEAR recipe.
//! Authored scales are 2000/2500, shifts 0/15, mirrored 16x16 tiles.
//! The view basis uses screen-down Y; RSP LookAt uses screen-up Y.

use psx_gte::math::Mat3I16;

/// The blade's texture coordinates are `(acos(c) * 2000 >> 16) >> 5` (S) and `((acos(c) * 2500 >> 16) << 1) >> 5` (T) of a Q12
/// cosine `c`. Only 32 (S) and 79 (T) different bytes can come out and they fall as the cosine rises, so the byte of a cosine is the
/// number of steps above it: `S_STEPS[k]` is the first cosine whose byte is `k` or less, and `T_STEPS` the same for T.
/// `tests::bytes_match_the_binary_search` checks every cosine.
static S_STEPS: [i16; 31] = [
    4075, 4013, 3912, 3770, 3590, 3374, 3123, 2841, 2531, 2195, 1838, 1461, 1069, 666, 258, -154, -563, -968, -1362, -1743,
    -2107, -2448, -2766, -3055, -3313, -3538, -3727, -3879, -3990, -4063, -4094,
];
static T_STEPS: [i16; 78] = [
    4093, 4083, 4066, 4044, 4013, 3977, 3935, 3886, 3832, 3770, 3703, 3628, 3549, 3465, 3374, 3278, 3176, 3070, 2958, 2841,
    2721, 2595, 2466, 2333, 2195, 2055, 1911, 1763, 1613, 1461, 1306, 1148, 989, 829, 666, 503, 340, 176, 11, -154, -318,
    -482, -645, -807, -968, -1127, -1285, -1440, -1593, -1743, -1891, -2035, -2176, -2315, -2448, -2578, -2704, -2825,
    -2943, -3055, -3162, -3264, -3361, -3453, -3538, -3618, -3692, -3760, -3823, -3879, -3929, -3972, -4008, -4039, -4063,
    -4080, -4091, -4095,
];

/// Where the search of a table starts: entry `k` is the byte of the highest cosine of `128 k - 4096 ..= 128 k - 3969`.
const fn starts(steps: &[i16]) -> [u8; 65] {
    let mut table = [0; 65];
    let mut k = 0;
    while k < table.len() {
        let mut low = 0;
        while low < steps.len() && steps[low] as i32 > k as i32 * 128 - 3969 { low += 1; }
        table[k] = low as u8;
        k += 1;
    }
    table
}
static S_STARTS: [u8; 65] = starts(&S_STEPS);
static T_STARTS: [u8; 65] = starts(&T_STEPS);

/// The byte of a cosine before its bias: the steps above it, counted on from the start of its 128 (at most seven more).
#[inline(never)]
fn byte(steps: &[i16], starts: &[u8; 65], cosine: i32) -> u8 {
    let mut low = usize::from(starts[((cosine + 4096) >> 7).clamp(0, 64) as usize]);
    while low < steps.len() && i32::from(steps[low]) > cosine { low += 1; }
    low as u8
}

/// The two texgen directions of one limb matrix under one camera, in the bytes the RSP stores: they
/// depend on the matrix alone, not on the normal, so a run of normals under one matrix shares them.
pub struct Basis {
    matrix: usize,
    direction: [[i32; 3]; 2],
}

impl Basis {
    /// No matrix loaded yet.
    pub const NONE: Basis = Basis { matrix: usize::MAX, direction: [[0; 3]; 2] };

    fn load(&mut self, matrix: usize, limb: &Mat3I16, camera: &Mat3I16) {
        self.matrix = matrix;
        for axis in 0..2 {
            // guLookAtHilite FTOFRAC8: truncate *128, clamp positive to127.
            // Convert screen-down to native screen-up before signed quantization.
            let look_at = camera.m[axis].map(|v| {
                let v = if axis == 1 {
                    -i32::from(v)
                } else {
                    i32::from(v)
                };
                (v * 128 / 4096).min(127)
            });
            // F3DZEX transforms LookAt by the modelview transpose and normalizes
            // the result before storing signed direction bytes for texgen.
            let mut local = [0i32; 3];
            for column in 0..3 {
                local[column] = (look_at[0] * i32::from(limb.m[0][column])
                    + look_at[1] * i32::from(limb.m[1][column])
                    + look_at[2] * i32::from(limb.m[2][column]))
                    / 16;
            }
            let length = crate::fixed::isqrt(local.iter().map(|v| v * v).sum());
            self.direction[axis] = if length != 0 {
                local.map(|v| (v * 128 / length).min(127))
            } else {
                [0; 3]
            };
        }
    }

    /// Generated coordinates precede authored texture scale, tile shift, wrapping. `matrix` names the limb
    /// matrix `limb` is (the directions are rebuilt only when it changes between calls).
    pub fn uv(&mut self, matrix: usize, normal: [i8; 3], limb: &Mat3I16, camera: &Mat3I16) -> [u8; 2] {
        if self.matrix != matrix {
            self.load(matrix, limb, camera);
        }
        // RSP lpv expands signed bytes by8bits; vmulf interprets Q15,
        // so each signed normal/direction byte has a denominator128.
        let dot = |axis: usize| {
            self.direction[axis].iter().zip(normal).map(|(a, b)| a * i32::from(b)).sum::<i32>() / 4
        };
        [byte(&S_STEPS, &S_STARTS, dot(0)) + 128, byte(&T_STEPS, &T_STARTS, dot(1)) + 128]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The code this module had before the thresholds and the shared basis: the reference for the checks below.
    mod reference {
        use super::*;
        pub fn acos_angle(cosine: i32) -> i32 {
            let cosine = cosine.clamp(-4096, 4096);
            if cosine == 4096 {
                return 0;
            }
            if cosine == -4096 {
                return 32768;
            }
            if cosine == 0 {
                return 16384;
            }
            let (mut low, mut high) = (0, 32768);
            while high - low > 1 {
                let middle = (low + high) / 2;
                if crate::fixed::cos(middle as i16) > cosine {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            high
        }

        /// Generated coordinates precede authored texture scale, tile shift, wrapping.
        pub fn uv_reference(normal: [i8; 3], limb: &Mat3I16, camera: &Mat3I16) -> [u8; 2] {
            let mut dot = [0i32; 2];
            for axis in 0..2 {
                // guLookAtHilite FTOFRAC8: truncate *128, clamp positive to127.
                // Convert screen-down to native screen-up before signed quantization.
                let look_at = camera.m[axis].map(|v| {
                    let v = if axis == 1 {
                        -i32::from(v)
                    } else {
                        i32::from(v)
                    };
                    (v * 128 / 4096).min(127)
                });
                // F3DZEX transforms LookAt by the modelview transpose and normalizes
                // the result before storing signed direction bytes for texgen.
                let mut local = [0i32; 3];
                for column in 0..3 {
                    local[column] = (look_at[0] * i32::from(limb.m[0][column])
                        + look_at[1] * i32::from(limb.m[1][column])
                        + look_at[2] * i32::from(limb.m[2][column]))
                        / 16;
                }
                let length = crate::fixed::isqrt(local.iter().map(|v| v * v).sum());
                if length != 0 {
                    let direction = local.map(|v| (v * 128 / length).min(127));
                    // RSP lpv expands signed bytes by8bits; vmulf interprets Q15,
                    // so each signed normal/direction byte has a denominator128.
                    dot[axis] = direction
                        .iter()
                        .zip(normal)
                        .map(|(a, b)| a * i32::from(b))
                        .sum::<i32>()
                        / 4;
                }
            }
            // acos/pi*1024 texels is acos_binang in signed S10.5 coordinates.
            let s = (acos_angle(dot[0]) * 2000) >> 16;
            let t = ((acos_angle(dot[1]) * 2500) >> 16) << 1;
            [((s >> 5) + 128) as u8, ((t >> 5) + 128) as u8]
        }


    }

    fn uv(normal: [i8; 3], limb: &Mat3I16, camera: &Mat3I16) -> [u8; 2] {
        let mut basis = Basis::NONE;
        basis.uv(0, normal, limb, camera)
    }

    #[test]
    fn bytes_match_the_binary_search() {
        let s = |cosine| (((i64::from(reference::acos_angle(cosine)) * 2000) >> 16) >> 5) as u8;
        let t = |cosine| ((((i64::from(reference::acos_angle(cosine)) * 2500) >> 16) << 1) >> 5) as u8;
        let steps = |of: &dyn Fn(i32) -> u8, last: u8| (0..last).map(|k| (-4096..).find(|&c| of(c) <= k).unwrap() as i16).collect::<Vec<_>>();
        assert_eq!(S_STEPS[..], steps(&s, 31));
        assert_eq!(T_STEPS[..], steps(&t, 78));
        for cosine in -5000..=5000 {
            assert_eq!(byte(&S_STEPS, &S_STARTS, cosine), s(cosine), "S {cosine}");
            assert_eq!(byte(&T_STEPS, &T_STARTS, cosine), t(cosine), "T {cosine}");
        }
    }

    #[test]
    fn shared_basis_matches_the_reference_for_random_matrices() {
        // Rows no longer than a rotation's (cells within 4096 / sqrt 3), so the reference's sums stay in 32 bits.
        let mut seed = 0x1234_5678u32;
        let mut next = move || {
            seed = psx_fx::NrLcg::step(seed);
            (seed >> 8) as i32
        };
        for _ in 0..400 {
            let mut limb = Mat3I16::IDENTITY;
            let mut camera = Mat3I16::IDENTITY;
            for r in 0..3 {
                for c in 0..3 {
                    limb.m[r][c] = (next() % 4731 - 2365) as i16;
                    camera.m[r][c] = (next() % 4731 - 2365) as i16;
                }
            }
            let mut basis = Basis::NONE;
            for _ in 0..40 {
                let normal = [(next() % 255 - 127) as i8, (next() % 255 - 127) as i8, (next() % 255 - 127) as i8];
                assert_eq!(basis.uv(3, normal, &limb, &camera), reference::uv_reference(normal, &limb, &camera));
            }
        }
    }
    #[test]
    fn original_linear_axes_scale_shift_and_camera_rotation() {
        let identity = Mat3I16::IDENTITY;
        let mut view = identity;
        view.m[1][1] = -4096;
        assert_eq!(uv([127, 0, 0], &identity, &view), [129, 167]);
        assert_eq!(uv([-127, 0, 0], &identity, &view), [157, 167]);
        assert_eq!(uv([0, 127, 0], &identity, &view), [143, 132]);
        assert_eq!(uv([0, -127, 0], &identity, &view), [143, 201]);
        assert_eq!(uv([0, 0, 127], &identity, &view), [143, 167]);
        let rotated = crate::skeleton::rot_y16(16384);
        assert_eq!(uv([0, 0, 127], &rotated, &view), [129, 167]);
    }
}
