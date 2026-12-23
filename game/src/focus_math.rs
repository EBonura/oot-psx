//! Camera geometry: the spherical offsets of z_olib.c (`OLib_Vec3fToVecSph`, `OLib_VecGeoToVec3f`) and
//! the degree/binang conversions of z_camera.c, in fixed point (see `nf`). The N64 code reaches for
//! libm's `atan2f` here, which the PS1 does not have; `nf::atan2_binang` is accurate to under two
//! binary angles. The previous f32 version is kept as the host-test oracle in
//! `tools/fixed-check/oracle/focus_math_f32.rs`.
use crate::nf::{self, S, W};

#[derive(Clone, Copy, Default)]
pub struct Geo {
    pub r: W,
    pub pitch: i16,
    pub yaw: i16,
}

/// `CAM_DEG_TO_BINANG`.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
pub fn camera_angle(degrees: S) -> i16 {
    nf::deg_to_binang(degrees)
}

/// A binang in degrees (`BINANG_TO_DEG`).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
pub fn degrees(angle: i16) -> S {
    nf::binang_to_deg(angle)
}

/// `OLib_Vec3fDiffToVecGeo(a, b)`: the radius, pitch and yaw of `b - a`. Pitch is measured from the
/// horizontal plane the way the original does, as `0x3fff - polar angle`.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
pub fn between(a: [W; 3], b: [W; 3]) -> Geo {
    let d = nf::sub3(b, a);
    let xz_square = d[0] * d[0] + d[2] * d[2];
    let xz = xz_square.sqrt();
    let polar = if xz == W::ZERO && d[1] == W::ZERO { 0 } else { nf::atan2_binang(d[1].0, xz.0) };
    Geo {
        r: (d[1] * d[1] + xz_square).sqrt(),
        pitch: 0x3fffi16.wrapping_sub(polar),
        yaw: if d[0] == W::ZERO && d[2] == W::ZERO { 0 } else { nf::atan2_binang(d[2].0, d[0].0) },
    }
}

/// `Camera_AddVecGeoToVec3f`: `origin + OLib_VecGeoToVec3f(geo)`.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
pub fn add_geo(origin: [W; 3], geo: Geo) -> [W; 3] {
    let polar = 0x3fffi16.wrapping_sub(geo.pitch);
    let sin_pitch = nf::sin_q15(polar);
    let cos_pitch = nf::cos_q15(polar);
    let sin_yaw = nf::sin_q15(geo.yaw);
    let cos_yaw = nf::cos_q15(geo.yaw);
    [
        origin[0] + geo.r.mul_q15(sin_pitch).mul_q15(sin_yaw),
        origin[1] + geo.r.mul_q15(cos_pitch),
        origin[2] + geo.r.mul_q15(sin_pitch).mul_q15(cos_yaw),
    ]
}
