//! EnGoma_Draw's egg deformation, shared between the dungeon and the boss room.
use crate::skeleton::{rot_x16, rot_y16};
use psx_gte::math::Mat3I16;
use psx_math::Wide;

/// Convert Q12 radians to binary angles. The initial phase alone can reach
/// 1000 radians. Narrowing before the shift loses turns and flips the axis.
#[inline(always)]
fn angle(a: i32, factor_q29: i32) -> i16 {
    Wide::mul(a, factor_q29).plus(1 << 28).sar(29).low() as i16
}

/// Scale in the moving egg axis, then apply the static stretch, the body's yaw
/// and the rolling pitch. The translation follows the deformed Y before pitch.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size), link_section = goma_section!())]
pub fn pose(yaw: i16, phase: i32, amount: i32, stretch: i32, offset: i32, pitch: i32) -> (Mat3I16, [i32; 3]) {
    // Ry(0.15 phase) Rz(0.10 phase) diag(a,b,a) Rz^-1 Ry^-1 =
    // a I + (b-a) n n^T, where n is the rotated Y axis.
    let y = angle(phase, 205_069_583);
    let z = angle(phase, 136_713_055);
    // Reuse the resident sine/cosine pairs instead of inlining the interpolator
    // four times in each actor overlay.
    let [cy, _, sy] = rot_y16(y).m[0].map(i32::from);
    let [cz, _, sz] = rot_y16(z).m[0].map(i32::from);
    let n = [(-sz * cy) >> 12, cz, (sz * sy) >> 12];
    let a = 3891 - amount;
    let diff = 4301 + amount - a;
    let mut squash = Mat3I16 { m: [[0; 3]; 3] };
    for i in 0..3 {
        let scale = if i == 1 { (1 << 24) / stretch.max(1) } else { stretch };
        let axis = (diff * n[i]) >> 12;
        for j in 0..3 {
            let cell = ((axis * n[j]) >> 12) + if i == j { a } else { 0 };
            squash.m[i][j] = ((scale * cell) >> 12) as i16;
        }
    }
    let body = rot_y16(yaw).mul(&squash);
    let mut delta = [0; 3];
    let mut model = body.mul(&rot_x16(angle(pitch, 1_367_130_551)));
    for i in 0..3 {
        // Actor scale 0.01. Matrix entries keep Q12 precision until the final rounding.
        delta[i] = i32::from(body.m[i][1]) * (offset >> 12) / 409600;
        for c in &mut model.m[i] {
            let x = i32::from(*c);
            *c = ((x + x.signum() * 50) / 100) as i16;
        }
    }
    (model, delta)
}
