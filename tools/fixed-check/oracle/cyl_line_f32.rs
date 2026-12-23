//! `Math3D_PointInCyl` and `Math3D_CylVsLineSeg` (sys_math3d.c) in f32, reduced to whether the original returns a
//! nonzero intersection count: the condition `CollisionCheck_LineOC_Cyl` tests. Host-test oracle for
//! `game/src/talk_math.rs`; never linked into the guest.

pub struct Cylinder16 {
    pub radius: i16,
    pub height: i16,
    pub y_shift: i16,
    pub pos: [i16; 3],
}

fn point_in_cyl(cyl: &Cylinder16, point: [f32; 3]) -> bool {
    let x = cyl.pos[0] as f32 - point[0];
    let z = cyl.pos[2] as f32 - point[2];
    let bottom = cyl.pos[1] as f32 + cyl.y_shift as f32;
    let top = cyl.height as f32 + bottom;
    (x * x + z * z) < (cyl.radius as f32 * cyl.radius as f32) && bottom < point[1] && point[1] < top
}

fn is_zero(v: f32) -> bool {
    v.abs() < 0.008
}

pub fn cyl_vs_line_seg(cyl: &Cylinder16, a: [f32; 3], b: [f32; 3]) -> bool {
    if point_in_cyl(cyl, a) && point_in_cyl(cyl, b) {
        return true;
    }
    let to_a = [a[0] - cyl.pos[0] as f32, a[1] - cyl.pos[1] as f32 - cyl.y_shift as f32, a[2] - cyl.pos[2] as f32];
    let to_b = [b[0] - cyl.pos[0] as f32, b[1] - cyl.pos[1] as f32 - cyl.y_shift as f32, b[2] - cyl.pos[2] as f32];
    let ab = [to_b[0] - to_a[0], to_b[1] - to_a[1], to_b[2] - to_a[2]];
    let radius_sq = cyl.radius as f32 * cyl.radius as f32;
    let sqxz = |v: [f32; 3]| v[0] * v[0] + v[2] * v[2];
    let dotxz = |u: [f32; 3], v: [f32; 3]| u[0] * v[0] + u[2] * v[2];
    let rad_sq_diff = sqxz(to_a) - radius_sq;
    let (mut side_a, mut side_b, frac_a, mut frac_b);
    if !is_zero(2.0 * sqxz(ab)) {
        let dot2ab = 2.0 * dotxz(ab, to_a);
        if dot2ab * dot2ab < 4.0 * sqxz(ab) * rad_sq_diff {
            return false;
        }
        if dot2ab * dot2ab - (4.0 * sqxz(ab) * rad_sq_diff) > 0.0 {
            side_a = true;
            side_b = true;
        } else {
            side_a = true;
            side_b = false;
        }
        let dist = (dot2ab * dot2ab - (4.0 * sqxz(ab) * rad_sq_diff)).sqrt();
        frac_a = (dist - dot2ab) / (2.0 * sqxz(ab));
        frac_b = (-dot2ab - dist) / (2.0 * sqxz(ab));
    } else if !is_zero(2.0 * dotxz(ab, to_a)) {
        frac_a = -rad_sq_diff / (2.0 * dotxz(ab, to_a));
        frac_b = 0.0;
        side_a = true;
        side_b = false;
    } else {
        return false;
    }
    if !side_b {
        if frac_a < 0.0 || 1.0 < frac_a {
            return false;
        }
    } else {
        let beyond_a = frac_a < 0.0 || 1.0 < frac_a;
        let beyond_b = frac_b < 0.0 || 1.0 < frac_b;
        if beyond_a && beyond_b {
            return false;
        }
        if beyond_a {
            side_a = false;
        }
        if beyond_b {
            side_b = false;
        }
    }
    let height = cyl.height as f32;
    if side_a && ((frac_a * ab[1] + to_a[1]) < 0.0 || height < (frac_a * ab[1] + to_a[1])) {
        side_a = false;
    }
    if side_b && ((frac_b * ab[1] + to_a[1]) < 0.0 || height < (frac_b * ab[1] + to_a[1])) {
        side_b = false;
    }
    let _ = &mut frac_b;
    side_a || side_b
}
