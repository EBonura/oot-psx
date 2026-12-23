//! Light directions in a model's space.
//!
//! A model's normals stay as cooked, so the lights turn instead: F3DEX2 multiplies each direction by the loaded matrix
//! (`light_dir_xfrm`: the matrix transposed) and brings it back to unit length. The product is the GTE's; these two keep a scaled
//! model's directions exact and bring them back to length.
use crate::fixed::isqrt_u32;
use psx_gte::math::Mat3I16;

/// The model matrix doubled until its largest cell fills 12 bits: a prop's scale can be 0.01, and the product keeps 12.
#[optimize(size)]
#[inline(never)]
pub fn raise(model: &Mat3I16) -> Mat3I16 {
    let mut any = 1;
    for v in each(model.m.as_flattened()) {
        any |= u32::from(v.unsigned_abs());
    }
    let mut up = 0;
    while any << up < 1 << 12 {
        up += 1;
    }
    let mut m = *model;
    for v in m.m.as_flattened_mut() {
        *v <<= up;
    }
    m
}

/// Each direction at unit length (Q12). An empty light slot stays empty.
#[optimize(size)]
#[inline(never)]
pub fn unit(lights: &mut Mat3I16) {
    for row in &mut lights.m {
        let mut sum = 0;
        for v in each(row) {
            sum += (i32::from(*v) * i32::from(*v)) as u32;
        }
        let len = (isqrt_u32(sum) as i32).max(1);
        for v in row {
            *v = ((i32::from(*v) << 12) / len) as i16;
        }
    }
}

/// The turned directions as a model scaled by `scale` along its own axes sees them.
#[optimize(size)]
#[inline(never)]
pub fn stretch(lights: &mut Mat3I16, scale: &[i32; 3]) {
    for row in &mut lights.m {
        for (v, s) in row.iter_mut().zip(scale) {
            *v = ((i32::from(*v) * s) >> 12) as i16;
        }
    }
    unit(lights);
}

/// The cells of a slice whose length the compiler does not see, so that it keeps the loop.
#[inline(always)]
fn each(cells: &[i16]) -> core::slice::Iter<'_, i16> {
    core::hint::black_box(cells).iter()
}
