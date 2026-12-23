//! Float Camera_BGCheckInfo/func_80043F94 geometry, z_camera.c377–509.
//! The caller supplies the original Camera-prepared extended ray and normal.
//! Results copy full dynamic namespace keys; no poly pointer escapes a lease.
use crate::oracle::{
    collision::{Col, Poly, PolyClass, BGCHECK_Y_MIN, IGNORE_CAMERA, VTX_INDEX_MASK},
    dyna_owners::{ActorOwner, CollisionSet, Handle},
};
#[derive(Clone, Copy)]
pub struct Plane {
    pub owner: Option<(Handle, ActorOwner)>,
    pub poly: u16,
    pub normal: [f32; 3],
    pub distance: f32,
}
#[derive(Clone, Copy)]
pub struct Hit {
    pub plane: Plane,
    pub position: [f32; 3],
}
#[derive(Clone, Copy)]
pub struct EyeQuery {
    pub from: [f32; 3],
    pub desired: [f32; 3],
    pub extended: [f32; 3],
    pub reverse_normal: [f32; 3],
    pub alternate: bool,
    pub player_floor: Option<(Option<(Handle, ActorOwner)>, u16)>,
}
#[inline(always)]
fn square(v: f32) -> f32 {
    v * v
}
#[inline(always)]
fn edge_distance(a: [f32; 2], b: [f32; 2], point: [f32; 2]) -> Option<f32> {
    // sys_math3d.c1428: do not clamp the perpendicular ratio to an endpoint.
    let x = b[0] - a[0];
    let y = b[1] - a[1];
    let length = x * x + y * y;
    if length.abs() < 0.008 {
        return None;
    }
    let ratio = ((point[0] - a[0]) * x + (point[1] - a[1]) * y) / length;
    if !(0.0..=1.0).contains(&ratio) {
        return None;
    }
    Some(square(x * ratio + a[0] - point[0]) + square(y * ratio + a[1] - point[1]))
}
#[inline(never)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_collision_engine.text"
)]
fn projected_triangle(t: [[f32; 2]; 3], point: [f32; 2], maximum: f32, normal: f32) -> bool {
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
    if point[0] < min[0] - 1.0
        || point[0] > max[0] + 1.0
        || point[1] < min[1] - 1.0
        || point[1] > max[1] + 1.0
    {
        return false;
    }
    for vertex in t {
        if square(vertex[0]-point[0])+square(vertex[1]-point[1])<1.0 {return true;}
    }
    let mut det=[0.0;3];
    for i in 0..3 {
        let a=t[i];let b=t[(i+1)%3];
        det[i]=(a[0]-point[0])*(b[1]-point[1])-(a[1]-point[1])*(b[0]-point[0]);
    }
    if (det[0]<=maximum&&det[1]<=maximum&&det[2]<=maximum)
        ||(det[0]>=-maximum&&det[1]>=-maximum&&det[2]>=-maximum){return true;}
    if normal.abs()>0.5 {
        for i in 0..3 {
            if let Some(distance)=edge_distance(t[i],t[(i+1)%3],point) {
                if distance<1.0{return true;}
            }
        }
    }
    false

}
#[inline(always)]
fn vertices(col: &Col, p: &Poly) -> [[f32; 3]; 3] {
    let v = col.vertices();
    [
        usize::from(p.v0 & VTX_INDEX_MASK),
        usize::from(p.v1 & VTX_INDEX_MASK),
        usize::from(p.v2),
    ]
    .map(|i| [f32::from(v[i].x), f32::from(v[i].y), f32::from(v[i].z)])
}
#[inline(always)]
fn plane(
    col: &Col,
    index: u16,
    origin: [i32; 3],
    owner: Option<(Handle, ActorOwner)>,
) -> Option<Plane> {
    let p = col.polys().get(usize::from(index))?;
    let n = [f32::from(p.nx), f32::from(p.ny), f32::from(p.nz)].map(|n| n * (1.0 / 32767.0));
    Some(Plane {
        owner,
        poly: index,
        normal: n,
        distance: f32::from(p.dist)
            - (n[0] * origin[0] as f32 + n[1] * origin[1] as f32 + n[2] * origin[2] as f32),
    })
}
#[inline(always)]
fn signed_plane_distance(p:&Poly,v:[f32;3])->f32 {
 (f32::from(p.nx)*v[0]+f32::from(p.ny)*v[1]+f32::from(p.nz)*v[2])*(1.0/32767.0)+f32::from(p.dist)
}
#[inline(never)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_collision_engine.text"
)]
fn line_model(
    col: &Col,
    origin: [i32; 3],
    owner: Option<(Handle, ActorOwner)>,
    ceiling: bool,
    from: [f32; 3],
    to: &mut [f32; 3],
    best: &mut Option<Hit>,
    distance: &mut f32,
) {
    // Preserve the cooked COL's existing per-class query order, shortening the
    // endpoint on a strict nearer hit; Dyna owners are visited in actual bgId order.
    for class in [PolyClass::Floor, PolyClass::Wall, PolyClass::Ceiling] {
        if class == PolyClass::Ceiling && !ceiling {
            continue;
        }
        for (index, p) in col.polys().iter().enumerate() {
            if p.class() != class || p.ignores(IGNORE_CAMERA) {
                continue;
            }
            let local_a = core::array::from_fn::<_, 3, _>(|i| from[i] - origin[i] as f32);
            let local_b = core::array::from_fn::<_, 3, _>(|i| to[i] - origin[i] as f32);
            let tri = vertices(col, p);
            let min_y = tri[0][1].min(tri[1][1]).min(tri[2][1]);
            if local_a[1] < min_y && local_b[1] < min_y {
                continue;
            }
            // z_bgcheck.c CollisionPoly_LineVsPoly multiplies the s16 plane sum
            // by NORMAL_FRAC after adding all three products.
            let a=signed_plane_distance(p,local_a);
            let b=signed_plane_distance(p,local_b);
            let delta = a - b;
            if (a >= 0.0 && b >= 0.0) || (a < 0.0 && b < 0.0) || delta.abs() < 0.008 {
                continue;
            }
            let ratio = a / delta;
            let hit =
                core::array::from_fn::<_, 3, _>(|i| local_a[i] + (local_b[i] - local_a[i]) * ratio);
            let n =
                [f32::from(p.nx), f32::from(p.ny), f32::from(p.nz)].map(|n| n * (1.0 / 32767.0));
            let inside = (n[0].abs() > 0.5
                && projected_triangle(tri.map(|v| [v[1], v[2]]), [hit[1], hit[2]], 0.0, n[0]))
                || (n[1].abs() > 0.5
                    && projected_triangle(tri.map(|v| [v[2], v[0]]), [hit[2], hit[0]], 0.0, n[1]))
                || (n[2].abs() > 0.5
                    && projected_triangle(tri.map(|v| [v[0], v[1]]), [hit[0], hit[1]], 0.0, n[2]));
            if !inside {
                continue;
            }
            let world = core::array::from_fn::<_, 3, _>(|i| hit[i] + origin[i] as f32);
            let d = square(world[0] - from[0])
                + square(world[1] - from[1])
                + square(world[2] - from[2]);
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
    origin: [i32; 3],
    owner: Option<(Handle, ActorOwner)>,
    probe: [f32; 3],
    best: &mut Option<Hit>,
    height: &mut f32,
) {
    let local = core::array::from_fn::<_, 3, _>(|i| probe[i] - origin[i] as f32);
    for (index, p) in col.polys().iter().enumerate() {
        if p.class() == PolyClass::Ceiling || p.ignores(IGNORE_CAMERA) {
            continue;
        }
        let n = [f32::from(p.nx), f32::from(p.ny), f32::from(p.nz)].map(|n| n * (1.0 / 32767.0));
        if n[1].abs() < 0.008 {
            continue;
        }
        let tri = vertices(col, p);
        if !projected_triangle(tri.map(|v| [v[2], v[0]]), [local[2], local[0]], 300.0, n[1]) {
            continue;
        }
        let y = ((-n[0] * local[0]) - (n[2] * local[2])) - f32::from(p.dist);
        let y = y / n[1] + origin[1] as f32;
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
pub fn eye(col: &Col, set: &CollisionSet<'_, '_, '_>, query: EyeQuery) -> Option<[f32; 3]> {
    if !query
        .from
        .iter()
        .chain(query.desired.iter())
        .chain(query.extended.iter())
        .chain(query.reverse_normal.iter())
        .all(|v| v.is_finite())
    {
        return None;
    }
    let mut to = query.extended;
    let mut hit = None;
    let mut distance = f32::MAX;
    line_model(
        col,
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
        let probe = [query.desired[0], query.desired[1] + 5.0, query.desired[2]];
        let mut height = BGCHECK_Y_MIN as f32;
        floor_model(col, [0; 3], None, probe, &mut hit, &mut height);
        for (handle, registration, view) in set.enabled_geometry() {
            floor_model(
                view.collision,
                view.origin,
                Some((handle, registration.actor)),
                probe,
                &mut hit,
                &mut height,
            );
        }
        if query.desired[1] - height > 5.0 {
            return Some(core::array::from_fn(|i| {
                query.desired[i] + query.reverse_normal[i]
            }));
        }
        if let Some(floor) = hit.as_mut() {
            floor.position[1] = height + 1.0;
        }
    }
    let hit = hit?;
    if !query.alternate || hit.plane.normal[1] > 0.5 || hit.plane.normal[1] < -0.8 {
        return Some(core::array::from_fn(|i| {
            hit.position[i] + hit.plane.normal[i]
        }));
    }
    if let Some(floor) = player_floor(col, set, query.player_floor) {
        let signed = |p: [f32; 3]| {
            floor.normal[0] * p[0]
                + floor.normal[1] * p[1]
                + floor.normal[2] * p[2]
                + floor.distance
        };
        let a = signed(query.from);
        let b = signed(query.extended);
        if a * b <= 0.0 && !(a < 0.0 && b > 0.0) {
            let delta = a - b;
            if delta.abs() >= 0.008 {
                let ratio = a / delta;
                return Some(core::array::from_fn(|i| {
                    query.from[i] + (query.extended[i] - query.from[i]) * ratio + floor.normal[i]
                }));
            }
        }
        return Some(core::array::from_fn(|i| {
            query.desired[i] + query.reverse_normal[i]
        }));
    }
    // Native alternate leaves the supplied desired point when no Player floor.
    Some(query.desired)
}
