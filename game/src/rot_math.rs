//! The rotation products of the pose maths, bit for bit what `Mat3I16::mul` gives, without its saturating adds.
//!
//! `Mat3I16::mul` forms every cell as `clamp16((a . b) >> 12)` with each dot product built by `saturating_add`,
//! which the R3000 has to emulate with a compare sequence per addition: about 1.8 thousand cycles a product. Pose
//! rotations are Q12 sines, cosines and products of them, never beyond 4096 in magnitude, so no sum of three
//! products comes near the i32 limits and plain additions give the same cell.

use psx_gte::math::Mat3I16;

/// Is every cell within +-16384? Then each product is below 2^28, a sum of three below 2^30, and the saturating
/// adds of `Mat3I16::mul` never saturate.
#[inline]
fn small(m: &Mat3I16) -> bool {
    m.m.iter().flatten().all(|&v| (i32::from(v) + 16384) as u32 <= 32768)
}

/// `a.mul(b)`: the same cells for every pair of matrices (a pair with a cell beyond +-16384 takes the SDK's product).
#[inline(always)]
pub fn mul(a: &Mat3I16, b: &Mat3I16) -> Mat3I16 {
    if !(small(a) && small(b)) {
        return a.mul(b);
    }
    let mut out = [[0i16; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let sum = i32::from(a.m[i][0]) * i32::from(b.m[0][j])
                + i32::from(a.m[i][1]) * i32::from(b.m[1][j])
                + i32::from(a.m[i][2]) * i32::from(b.m[2][j]);
            out[i][j] = (sum >> 12).clamp(-32768, 32767) as i16;
        }
    }
    Mat3I16 { m: out }
}

/// `rot_z(z) * rot_y(y) * rot_x(x)` from the Q12 cosines and sines of the three angles (each within +-4096): the
/// two products of `Mat3I16::mul` with the zero and 4096 cells of the axis matrices folded away. Every cell is
/// the floor of the same sum of products the general product forms, so the result is identical.
#[inline(always)]
pub fn euler_zyx(cx: i32, sx: i32, cy: i32, sy: i32, cz: i32, sz: i32) -> Mat3I16 {
    // A = rot_z * rot_y
    let a00 = (cz * cy) >> 12;
    let a01 = -sz;
    let a02 = (cz * sy) >> 12;
    let a10 = (sz * cy) >> 12;
    let a11 = cz;
    let a12 = (sz * sy) >> 12;
    // A * rot_x: column 0 is A's, columns 1 and 2 mix A's columns 1 and 2 with the x rotation.
    Mat3I16 {
        m: [
            [a00 as i16, ((a01 * cx + a02 * sx) >> 12) as i16, ((a02 * cx - a01 * sx) >> 12) as i16],
            [a10 as i16, ((a11 * cx + a12 * sx) >> 12) as i16, ((a12 * cx - a11 * sx) >> 12) as i16],
            [(-sy) as i16, ((cy * sx) >> 12) as i16, ((cy * cx) >> 12) as i16],
        ],
    }
}

/// `rot_y(y) * rot_x(x) * rot_z(z)`, folded the same way: `rot_y.mul(&rot_x).mul(&rot_z)` cell for cell.
#[inline(always)]
pub fn euler_yxz(cx: i32, sx: i32, cy: i32, sy: i32, cz: i32, sz: i32) -> Mat3I16 {
    // B = rot_y * rot_x; the z rotation mixes its columns 0 and 1.
    let row = |b0: i32, b1: i32, b2: i32| [((b0 * cz + b1 * sz) >> 12) as i16, ((b1 * cz - b0 * sz) >> 12) as i16, b2 as i16];
    Mat3I16 { m: [row(cy, (sy * sx) >> 12, (sy * cx) >> 12), row(0, cx, -sx), row(-sy, (cy * sx) >> 12, (cy * cx) >> 12)] }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rot_x(c: i32, s: i32) -> Mat3I16 {
        Mat3I16 { m: [[0x1000, 0, 0], [0, c as i16, -s as i16], [0, s as i16, c as i16]] }
    }
    fn rot_y(c: i32, s: i32) -> Mat3I16 {
        Mat3I16 { m: [[c as i16, 0, s as i16], [0, 0x1000, 0], [-s as i16, 0, c as i16]] }
    }
    fn rot_z(c: i32, s: i32) -> Mat3I16 {
        Mat3I16 { m: [[c as i16, -s as i16, 0], [s as i16, c as i16, 0], [0, 0, 0x1000]] }
    }

    fn lcg(seed: &mut u32) -> i32 {
        *seed = psx_fx::NrLcg::step(*seed);
        (*seed >> 8) as i32
    }

    #[test]
    fn the_euler_products_equal_the_two_general_products() {
        let mut seed = 0xC0FF_EE11u32;
        let v = |seed: &mut u32| lcg(seed) % 8193 - 4096;
        for _ in 0..300_000 {
            let (cx, sx, cy, sy, cz, sz) =
                (v(&mut seed), v(&mut seed), v(&mut seed), v(&mut seed), v(&mut seed), v(&mut seed));
            let old = rot_z(cz, sz).mul(&rot_y(cy, sy)).mul(&rot_x(cx, sx));
            assert_eq!(euler_zyx(cx, sx, cy, sy, cz, sz).m, old.m, "{cx} {sx} {cy} {sy} {cz} {sz}");
            let old = rot_y(cy, sy).mul(&rot_x(cx, sx)).mul(&rot_z(cz, sz));
            assert_eq!(euler_yxz(cx, sx, cy, sy, cz, sz).m, old.m, "{cx} {sx} {cy} {sy} {cz} {sz}");
        }
        // The extremes of every input.
        for &a in &[-4096, -4095, -1, 0, 1, 2047, 4095, 4096] {
            for &b in &[-4096, -1, 0, 1, 4096] {
                let old = rot_z(a, b).mul(&rot_y(b, a)).mul(&rot_x(a, b));
                assert_eq!(euler_zyx(a, b, b, a, a, b).m, old.m, "{a} {b}");
                let old = rot_y(b, a).mul(&rot_x(a, b)).mul(&rot_z(a, b));
                assert_eq!(euler_yxz(a, b, b, a, a, b).m, old.m, "{a} {b}");
            }
        }
    }

    #[test]
    fn product_equals_the_sdk_product() {
        let mut seed = 0x1357_9BDFu32;
        for round in 0..200_000 {
            // Rounds alternate between pose-sized cells, the +-16384 edge and values that force the fallback.
            let span = match round % 3 { 0 => 4097, 1 => 16385, _ => 32768 };
            let mut a = Mat3I16::IDENTITY;
            let mut b = Mat3I16::IDENTITY;
            for r in 0..3 {
                for c in 0..3 {
                    a.m[r][c] = (lcg(&mut seed) % (2 * span) - span) as i16;
                    b.m[r][c] = (lcg(&mut seed) % (2 * span) - span) as i16;
                }
            }
            assert_eq!(mul(&a, &b).m, a.mul(&b).m, "round {round}");
        }
    }
}
