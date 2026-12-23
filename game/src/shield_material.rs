//! Original Deku Shield's G_TEXTURE_GEN_LINEAR recipe.
//! Authored scales are 0x0FA0/0x0FA0, shifts 1/1, wrapped 32x32 tiles.
//! The view basis uses screen-down Y; RSP LookAt uses screen-up Y.

use psx_gte::math::Mat3I16;

/// The validated Shield model has four material instances. Every referenced
/// atlas slot must be present; unrelated trailing slots cannot fill a hole.
pub fn textures_ready(num_textures: u16, valid_slots: impl Iterator<Item = bool>) -> bool {
    num_textures == 4 && valid_slots.take(4).filter(|valid| *valid).count() == 4
}

pub(crate) fn acos_angle(cosine: i32) -> i32 {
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
pub fn uv(normal: [i8; 3], limb: &Mat3I16, camera: &Mat3I16) -> [u8; 2] {
    let mut dot = [0i32; 2];
    for axis in 0..2 {
        // guLookAtHilite FTOFRAC8: truncate *128, clamp positive to127.
        // Convert screen-down to native screen-up before signed quantization.
        let look_at = camera.m[axis].map(|v| {
            let v = if axis == 1 { -i32::from(v) } else { i32::from(v) };
            (v * 128 / 4096).min(127)
        });
        // F3DZEX transforms LookAt by the modelview transpose and normalizes
        // the result before storing signed direction bytes for texgen.
        let mut local = [0i32; 3];
        for column in 0..3 {
            local[column] = (look_at[0] * i32::from(limb.m[0][column])
                + look_at[1] * i32::from(limb.m[1][column])
                + look_at[2] * i32::from(limb.m[2][column])) / 16;
        }
        let length = crate::fixed::isqrt(local.iter().map(|v| v * v).sum());
        if length != 0 {
            let direction = local.map(|v| (v * 128 / length).min(127));
            // RSP lpv expands signed bytes by8bits; vmulf interprets Q15,
            // so each signed normal/direction byte has a denominator128.
            dot[axis] = direction.iter().zip(normal).map(|(a, b)| a * i32::from(b)).sum::<i32>() / 4;
        }
    }
    // acos/pi*1024 texels is acos_binang in signed S10.5 coordinates.
    let s = ((acos_angle(dot[0]) * 0x0fa0) >> 16) >> 1;
    let t = ((acos_angle(dot[1]) * 0x0fa0) >> 16) >> 1;
    [((s >> 5) + 128) as u8, ((t >> 5) + 128) as u8]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_linear_axes_scale_shift_and_camera_rotation() {
        let identity = Mat3I16::IDENTITY;
        let mut view = identity;
        view.m[1][1] = -4096;
        assert_eq!(uv([127, 0, 0], &identity, &view), [129, 143]);
        assert_eq!(uv([-127, 0, 0], &identity, &view), [157, 143]);
        assert_eq!(uv([0, 127, 0], &identity, &view), [143, 129]);
        assert_eq!(uv([0, -127, 0], &identity, &view), [143, 157]);
        assert_eq!(uv([0, 0, 127], &identity, &view), [143, 143]);
        let rotated = crate::skeleton::rot_y16(16384);
        assert_eq!(uv([0, 0, 127], &rotated, &view), [129, 143]);
    }
}
