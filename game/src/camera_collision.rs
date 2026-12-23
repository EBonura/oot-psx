//! Camera_BGCheckInfo/func_80043F94 geometry, z_camera.c377–509, in fixed point (see `nf`).
//! The caller supplies the original Camera-prepared extended ray and normal.
//! Results copy full dynamic namespace keys; no poly pointer escapes a lease.
//!
//! Plane normals stay the cooked `s16` triple (`1.0 == 32767`) so plane distances keep their full
//! precision; positions and lengths are `W` (Q8). The f32 version this replaced is the host-test
//! oracle in `tools/fixed-check/oracle/camera_collision_f32.rs`.
use psx_math::Wide;
use crate::{
    collision::{Col, Poly, PolyClass, PolySet, BGCHECK_Y_MIN, IGNORE_CAMERA, VTX_INDEX_MASK},
    dyna_owners::{ActorOwner, CollisionSet, Handle},
    nf::{S, Sq, W},
};
/// `(n . p) / 32767` for a cooked normal and a position, Q8.
#[inline(always)]
fn dot15(n: [i32; 3], p: [W; 3]) -> W {
    let sum = Wide::mul(n[0], p[0].0).mul_add(n[1], p[1].0).mul_add(n[2], p[2].0);
    W(crate::wdiv::div_nearest(sum, 32767))
}
/// A cooked normal component as a one-unit-long vector component, Q8.
#[inline(always)]
fn unit(n: i32) -> W {
    W(crate::wdiv::div_nearest(Wide::mul(n, 256), 32767))
}
#[inline(always)]
fn normal_of(p: &Poly) -> [i32; 3] {
    [i32::from(p.nx), i32::from(p.ny), i32::from(p.nz)]
}
/// `a + (b - a) * (numerator / denominator)` per component, with the ratio kept exact.
#[inline(always)]
fn along(a: W, b: W, numerator: W, denominator: W) -> W {
    a + W(crate::wdiv::mul_div(b.0 - a.0, numerator.0, denominator.0))
}
#[derive(Clone, Copy)]
pub struct Plane {
    pub owner: Option<(Handle, ActorOwner)>,
    pub poly: u16,
    /// The cooked normal, `1.0 == 32767`.
    pub normal: [i32; 3],
    pub distance: W,
}
#[derive(Clone, Copy)]
pub struct Hit {
    pub plane: Plane,
    pub position: [W; 3],
}
#[derive(Clone, Copy)]
pub struct EyeQuery {
    pub from: [W; 3],
    pub desired: [W; 3],
    pub extended: [W; 3],
    pub reverse_normal: [S; 3],
    pub alternate: bool,
    pub player_floor: Option<(Option<(Handle, ActorOwner)>, u16)>,
}
/// `|a|^2` of a 2D difference.
#[inline(always)]
fn square2(x: W, y: W) -> Sq {
    x * x + y * y
}
#[inline(always)]
fn edge_distance(a: [W; 2], b: [W; 2], point: [W; 2]) -> Option<Sq> {
    // sys_math3d.c1428: do not clamp the perpendicular ratio to an endpoint.
    let x = b[0] - a[0];
    let y = b[1] - a[1];
    let length = x * x + y * y;
    if length.0 < SMALL_SQUARE {
        return None;
    }
    let along_edge = (point[0] - a[0]) * x + (point[1] - a[1]) * y;
    // ratio = along_edge / length, in Q12; both are Q16 squares.
    let ratio = S(crate::wdiv::div_fit(along_edge.0.times(4096), length.0));
    if ratio < S::ZERO || ratio > S::ONE {
        return None;
    }
    Some(square2(x * ratio + a[0] - point[0], y * ratio + a[1] - point[1]))
}
/// `0.008` as a length and as a squared length (the original's degenerate-geometry epsilon).
const SMALL: W = W(2);
const SMALL_SQUARE: Wide = Wide::of(524);
/// The next poly index at or after `from` (below `len`) that `set` holds, or `from` itself with no set (every poly).
#[inline(never)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_collision_engine.text"
)]
fn next_poly(set: Option<&PolySet>, from: usize, len: usize) -> Option<usize> {
    let Some(set) = set else { return (from < len).then_some(from) };
    let mut word = from >> 5;
    let mut bits = set.get(word)? & (u32::MAX << (from & 31));
    loop {
        if bits != 0 {
            let index = (word << 5) | bits.trailing_zeros() as usize;
            return (index < len).then_some(index);
        }
        word += 1;
        bits = *set.get(word)?;
    }
}
/// Units the candidate box grows by past the segment's XZ box: a poly the line test can hit lies within the projected
/// triangle's 1-unit bound of the hit, and the hit's third axis follows the poly's plane (at most about 2.5 units for a
/// normal past the 0.5 projection threshold), so every such poly's XZ box (grown by 1 in the grid) is within 4 units.
const CANDIDATE_MARGIN: i32 = 4;
#[inline(never)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_collision_engine.text"
)]
#[optimize(size)]
fn projected_triangle(t: [[W; 2]; 3], point: [W; 2], maximum: Sq, perpendicular: bool) -> bool {
    // Math3D_TriChkPointPara{X,Y,Z}Impl: original bounding, vertex,
    // determinant and perpendicular edge tests; chkDist=1.0 camera query.
    let min = [
        t[0][0].min(t[1][0]).min(t[2][0]),
        t[0][1].min(t[1][1]).min(t[2][1]),
    ];
    let max = [
        t[0][0].max(t[1][0]).max(t[2][0]),
        t[0][1].max(t[1][1]).max(t[2][1]),
    ];
    let one = W::units(1);
    if point[0] < min[0] - one
        || point[0] > max[0] + one
        || point[1] < min[1] - one
        || point[1] > max[1] + one
    {
        return false;
    }
    for vertex in t {
        if square2(vertex[0] - point[0], vertex[1] - point[1]) < Sq::of_units(1) {
            return true;
        }
    }
    let mut det = [Sq::ZERO; 3];
    for i in 0..3 {
        let a = t[i];
        let b = t[(i + 1) % 3];
        det[i] = (a[0] - point[0]) * (b[1] - point[1]) - (a[1] - point[1]) * (b[0] - point[0]);
    }
    if (det[0] <= maximum && det[1] <= maximum && det[2] <= maximum)
        || (det[0] >= -maximum && det[1] >= -maximum && det[2] >= -maximum)
    {
        return true;
    }
    if perpendicular {
        for i in 0..3 {
            if let Some(distance) = edge_distance(t[i], t[(i + 1) % 3], point) {
                if distance < Sq::of_units(1) {
                    return true;
                }
            }
        }
    }
    false
}
#[inline(always)]
fn vertices(col: &Col, p: &Poly) -> [[W; 3]; 3] {
    let v = col.vertices();
    [
        usize::from(p.v0 & VTX_INDEX_MASK),
        usize::from(p.v1 & VTX_INDEX_MASK),
        usize::from(p.v2),
    ]
    .map(|i| [W::units(i32::from(v[i].x)), W::units(i32::from(v[i].y)), W::units(i32::from(v[i].z))])
}
#[inline(always)]
fn plane(
    col: &Col,
    index: u16,
    origin: [i32; 3],
    owner: Option<(Handle, ActorOwner)>,
) -> Option<Plane> {
    let p = col.polys().get(usize::from(index))?;
    let n = normal_of(p);
    Some(Plane {
        owner,
        poly: index,
        normal: n,
        distance: W::units(i32::from(p.dist)) - dot15(n, origin.map(W::units)),
    })
}
/// `(n . v) / 32767 + dist`, the s16 plane sum scaled after adding all three products.
#[inline(always)]
fn signed_plane_distance(p: &Poly, v: [W; 3]) -> W {
    dot15(normal_of(p), v) + W::units(i32::from(p.dist))
}
#[inline(never)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_collision_engine.text"
)]
fn line_model(
    col: &Col,
    set: Option<&PolySet>,
    origin: [i32; 3],
    owner: Option<(Handle, ActorOwner)>,
    ceiling: bool,
    from: [W; 3],
    to: &mut [W; 3],
    best: &mut Option<Hit>,
    distance: &mut Sq,
) {
    // Preserve the cooked COL's existing per-class query order, shortening the
    // endpoint on a strict nearer hit; Dyna owners are visited in actual bgId order.
    let origin_w = origin.map(W::units);
    for class in [PolyClass::Floor, PolyClass::Wall, PolyClass::Ceiling] {
        if class == PolyClass::Ceiling && !ceiling {
            continue;
        }
        let polys = col.polys();
        let mut next = 0;
        while let Some(index) = next_poly(set, next, polys.len()) {
            next = index + 1;
            let p = &polys[index];
            if p.class() != class || p.ignores(IGNORE_CAMERA) {
                continue;
            }
            let local_a = core::array::from_fn::<_, 3, _>(|i| from[i] - origin_w[i]);
            let local_b = core::array::from_fn::<_, 3, _>(|i| to[i] - origin_w[i]);
            let tri = vertices(col, p);
            let min_y = tri[0][1].min(tri[1][1]).min(tri[2][1]);
            if local_a[1] < min_y && local_b[1] < min_y {
                continue;
            }
            // z_bgcheck.c CollisionPoly_LineVsPoly multiplies the s16 plane sum
            // by NORMAL_FRAC after adding all three products.
            let a = signed_plane_distance(p, local_a);
            let b = signed_plane_distance(p, local_b);
            let delta = a - b;
            if (a >= W::ZERO && b >= W::ZERO) || (a < W::ZERO && b < W::ZERO) || delta.abs() < SMALL {
                continue;
            }
            let hit = core::array::from_fn::<_, 3, _>(|i| along(local_a[i], local_b[i], a, delta));
            let n = normal_of(p);
            let inside = (n[0].abs() > 16383
                && projected_triangle(tri.map(|v| [v[1], v[2]]), [hit[1], hit[2]], Sq::ZERO, true))
                || (n[1].abs() > 16383
                    && projected_triangle(tri.map(|v| [v[2], v[0]]), [hit[2], hit[0]], Sq::ZERO, true))
                || (n[2].abs() > 16383
                    && projected_triangle(tri.map(|v| [v[0], v[1]]), [hit[0], hit[1]], Sq::ZERO, true));
            if !inside {
                continue;
            }
            let world = core::array::from_fn::<_, 3, _>(|i| hit[i] + origin_w[i]);
            let d = (world[0] - from[0]) * (world[0] - from[0])
                + (world[1] - from[1]) * (world[1] - from[1])
                + (world[2] - from[2]) * (world[2] - from[2]);
            if d < *distance {
                *distance = d;
                *to = world;
                *best = Some(Hit {
                    plane: plane(col, index as u16, origin, owner).expect("checked COL poly"),
                    position: world,
                });
            }
        }
    }
}
#[inline(never)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_collision_engine.text"
)]
fn floor_model(
    col: &Col,
    set: Option<&PolySet>,
    origin: [i32; 3],
    owner: Option<(Handle, ActorOwner)>,
    probe: [W; 3],
    best: &mut Option<Hit>,
    height: &mut W,
) {
    let origin_w = origin.map(W::units);
    let local = core::array::from_fn::<_, 3, _>(|i| probe[i] - origin_w[i]);
    let polys = col.polys();
    let mut next = 0;
    while let Some(index) = next_poly(set, next, polys.len()) {
        next = index + 1;
        let p = &polys[index];
        if p.class() == PolyClass::Ceiling || p.ignores(IGNORE_CAMERA) {
            continue;
        }
        let n = normal_of(p);
        // |ny / 32767| < 0.008
        if n[1].abs() < 262 {
            continue;
        }
        let tri = vertices(col, p);
        if !projected_triangle(
            tri.map(|v| [v[2], v[0]]),
            [local[2], local[0]],
            Sq::from_q16(300 * 65536),
            n[1].abs() > 16383,
        ) {
            continue;
        }
        // y = (((-nx * x) - (nz * z)) - dist) / ny, with the normal scaled by 32767.
        let numerator = Wide::mul(n[0], local[0].0).mul_add(n[2], local[2].0).negate()
            .mul_sub(i32::from(p.dist), 32767 * 256);
        let y = W(crate::wdiv::div_nearest(numerator, n[1])) + origin_w[1];
        if y < probe[1] && y > *height {
            *height = y;
            *best = Some(Hit {
                plane: plane(col, index as u16, origin, owner).expect("checked COL poly"),
                position: [probe[0], y, probe[2]],
            });
        }
    }
}
#[inline(never)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_collision_engine.text"
)]
pub fn player_floor(
    col: &Col,
    set: &CollisionSet<'_, '_, '_>,
    key: Option<(Option<(Handle, ActorOwner)>, u16)>,
) -> Option<Plane> {
    let (owner, index) = key?;
    match owner {
        None => plane(col, index, [0; 3], None),
        Some((handle, actor)) => {
            let view = set.geometry_for(handle, actor)?;
            plane(view.collision, index, view.origin, owner)
        }
    }
}
#[inline(never)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_collision_engine.text"
)]
#[optimize(size)]
pub fn eye(col: &Col, set: &CollisionSet<'_, '_, '_>, query: EyeQuery) -> Option<[W; 3]> {
    let mut to = query.extended;
    let mut hit = None;
    let mut distance = Sq::MAX;
    // BgCheck_CameraLineTest1 and the floor probe walk the static lookup, not every poly: the cells under the ray's XZ box
    // (the floor probe at `desired` lies on the ray). The visit order stays ascending per class, so the result is the full scan's.
    let box_of = |i: usize| {
        let (a, b) = (query.from[i].0 >> 8, query.extended[i].0 >> 8);
        (a.min(b) - CANDIDATE_MARGIN, a.max(b) + 1 + CANDIDATE_MARGIN)
    };
    let ((x0, x1), (z0, z1)) = (box_of(0), box_of(2));
    let mut cell_set: PolySet = [0; core::mem::size_of::<PolySet>() / 4];
    let cells = col.candidates(&mut cell_set, x0, x1, z0, z1).then_some(&cell_set);
    line_model(
        col,
        cells,
        [0; 3],
        None,
        true,
        query.from,
        &mut to,
        &mut hit,
        &mut distance,
    );
    for (handle, registration, view) in set.enabled_geometry() {
        line_model(
            view.collision,
            None,
            view.origin,
            Some((handle, registration.actor)),
            registration.ceiling_enabled,
            query.from,
            &mut to,
            &mut hit,
            &mut distance,
        );
    }
    if hit.is_none() {
        let probe = [query.desired[0], query.desired[1] + W::units(5), query.desired[2]];
        let mut height = W::units(BGCHECK_Y_MIN);
        floor_model(col, cells, [0; 3], None, probe, &mut hit, &mut height);
        for (handle, registration, view) in set.enabled_geometry() {
            floor_model(
                view.collision,
                None,
                view.origin,
                Some((handle, registration.actor)),
                probe,
                &mut hit,
                &mut height,
            );
        }
        if query.desired[1] - height > W::units(5) {
            return Some(core::array::from_fn(|i| {
                query.desired[i] + query.reverse_normal[i].to_w()
            }));
        }
        if let Some(floor) = hit.as_mut() {
            floor.position[1] = height + W::units(1);
        }
    }
    let hit = hit?;
    if !query.alternate || hit.plane.normal[1] > 16383 || hit.plane.normal[1] < -26213 {
        return Some(core::array::from_fn(|i| {
            hit.position[i] + unit(hit.plane.normal[i])
        }));
    }
    if let Some(floor) = player_floor(col, set, query.player_floor) {
        let signed = |p: [W; 3]| dot15(floor.normal, p) + floor.distance;
        let a = signed(query.from);
        let b = signed(query.extended);
        if !Wide::mul(a.0, b.0).is_positive() && !(a < W::ZERO && b > W::ZERO) {
            let delta = a - b;
            if delta.abs() >= SMALL {
                return Some(core::array::from_fn(|i| {
                    along(query.from[i], query.extended[i], a, delta) + unit(floor.normal[i])
                }));
            }
        }
        return Some(core::array::from_fn(|i| {
            query.desired[i] + query.reverse_normal[i].to_w()
        }));
    }
    // Native alternate leaves the supplied desired point when no Player floor.
    Some(query.desired)
}
