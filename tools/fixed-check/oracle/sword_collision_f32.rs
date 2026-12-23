//! Native weapon swept quads against En_Kusa's radius12, height44 cylinder.
//! Registration is produced by draw; pending hits are consumed next update.

// Original actor/quad positions are finite. Native bounds use comparisons,
// without IEEE minimum-number helpers or NaN selection semantics.
fn min(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}
fn max(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

pub type Point = [f32; 3];
pub type Quad = [Point; 4];

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn point(a: Point, d: Point, t: f32) -> Point {
    [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t]
}
fn zero(value: f32) -> bool {
    value.abs() < 0.008
}

#[inline(never)]
pub(crate) fn sqrt(value: f32) -> f32 {
    if value <= 0.0 {
        return 0.0;
    }
    let mut estimate = f32::from_bits((value.to_bits() >> 1) + 0x1FC0_0000);
    for _ in 0..8 {
        let next = 0.5 * (estimate + value / estimate);
        if next == estimate {
            break;
        }
        estimate = next;
    }
    estimate
}

#[inline(never)]
fn segment_cylinder(a: Point, b: Point, radius: f32, height: f32) -> Option<Point> {
    let radius_sq = radius * radius;
    let inside = |p: Point| p[0] * p[0] + p[2] * p[2] < radius_sq && p[1] > 0.0 && p[1] < height;
    if inside(a) && inside(b) {
        return Some(a);
    }
    let d = sub(b, a);
    let mut candidates = [None; 4];
    if !zero(d[1]) {
        for (index, y) in [0.0, height].into_iter().enumerate() {
            let t = (y - a[1]) / d[1];
            if (0.0..=1.0).contains(&t) {
                let p = point(a, d, t);
                if p[0] * p[0] + p[2] * p[2] < radius_sq {
                    candidates[index] = Some(p);
                }
            }
        }
    }
    let q = d[0] * d[0] + d[2] * d[2];
    let v = 2.0 * (d[0] * a[0] + d[2] * a[2]);
    let r = a[0] * a[0] + a[2] * a[2] - radius_sq;
    if !zero(2.0 * q) {
        let discriminant = v * v - 4.0 * q * r;
        if discriminant < 0.0 {
            return None;
        }
        let root = sqrt(discriminant);
        for (index, t) in [(root - v) / (2.0 * q), (-v - root) / (2.0 * q)]
            .into_iter()
            .enumerate()
        {
            if index == 1 && discriminant == 0.0 {
                continue;
            }
            if (0.0..=1.0).contains(&t) {
                let p = point(a, d, t);
                if (0.0..=height).contains(&p[1]) {
                    candidates[index + 2] = Some(p);
                }
            }
        }
    } else if !zero(v) {
        let t = -r / v;
        if (0.0..=1.0).contains(&t) {
            let p = point(a, d, t);
            if (0.0..=height).contains(&p[1]) {
                candidates[2] = Some(p);
            }
        }
    } else {
        return None;
    }
    // Native scans base, top, first side, second side. It selects from the
    // first two intersections using its original distance comparison.
    let mut found = None;
    for p in candidates.into_iter().flatten() {
        if let Some(first) = found {
            return Some(
                if dot(sub(first, a), sub(first, a)) < dot(sub(first, p), sub(first, p)) {
                    first
                } else {
                    p
                },
            );
        }
        found = Some(p);
    }
    found
}

fn projected_contains(
    tri: [Point; 3],
    p: Point,
    axes: [usize; 2],
    determinant: f32,
    normal: f32,
) -> bool {
    let [u, v] = axes;
    for axis in axes {
        let low = min(min(tri[0][axis], tri[1][axis]), tri[2][axis]);
        let high = max(max(tri[0][axis], tri[1][axis]), tri[2][axis]);
        if p[axis] < low - 1.0 || p[axis] > high + 1.0 {
            return false;
        }
    }
    let mut det = [0.0; 3];
    for i in 0..3 {
        let a = sub(tri[i], p);
        let b = sub(tri[(i + 1) % 3], p);
        if a[u] * a[u] + a[v] * a[v] < 1.0 {
            return true;
        }
        det[i] = a[u] * b[v] - a[v] * b[u];
    }
    if det.iter().all(|&d| d <= determinant) || det.iter().all(|&d| d >= -determinant) {
        return true;
    }
    if normal.abs() > 0.5 {
        for i in 0..3 {
            let a = tri[i];
            let d = sub(tri[(i + 1) % 3], a);
            let length = d[u] * d[u] + d[v] * d[v];
            if zero(length) {
                continue;
            }
            let t = ((p[u] - a[u]) * d[u] + (p[v] - a[v]) * d[v]) / length;
            if (0.0..=1.0).contains(&t) {
                let q = point(a, d, t);
                if (q[u] - p[u]) * (q[u] - p[u]) + (q[v] - p[v]) * (q[v] - p[v]) < 1.0 {
                    return true;
                }
            }
        }
    }
    false
}

pub(crate) fn cap_sphere(tri: [Point; 3], normal: Point, center: Point, radius: f32) -> Option<Point> {
    for axis in 0..3 {
        let low = min(min(tri[0][axis], tri[1][axis]), tri[2][axis]);
        let high = max(max(tri[0][axis], tri[1][axis]), tri[2][axis]);
        if center[axis] + radius < low || center[axis] - radius > high {
            return None;
        }
    }
    let distance = dot(normal, sub(center, tri[0]));
    if distance.abs() > radius {
        return None;
    }
    let projected = point(center, normal, -distance);
    let mut hit = false;
    for i in 0..3 {
        let a = tri[i];
        let b = tri[(i + 1) % 3];
        if dot(sub(a, center), sub(a, center)) <= radius * radius
            || dot(sub(b, center), sub(b, center)) <= radius * radius
        {
            hit = true;
            break;
        }
        let d = sub(b, a);
        let len = dot(d, d);
        if !zero(len) {
            let t = dot(sub(center, a), d) / len;
            if (0.0..=1.0).contains(&t)
                && dot(sub(point(a, d, t), center), sub(point(a, d, t), center)) <= radius * radius
            {
                hit = true;
                break;
            }
        }
    }
    let (axes, n) = if normal[1].abs() > 0.5 {
        ([2, 0], normal[1])
    } else if normal[0].abs() > 0.5 {
        ([1, 2], normal[0])
    } else {
        ([0, 1], normal[2])
    };
    if !hit && !projected_contains(tri, projected, axes, 0.0, n) {
        return None;
    }
    let midpoint = point(tri[0], sub(tri[1], tri[0]), 0.5);
    let d = sub(midpoint, center);
    let len = sqrt(dot(d, d));
    Some(if zero(len) {
        center
    } else {
        point(center, d, radius / len)
    })
}

#[inline(never)]
fn cylinder_triangle(tri: [Point; 3], radius: f32, height: f32) -> Option<Point> {
    if tri.iter().all(|p| p[1] < 0.0) || tri.iter().all(|p| p[1] > height) {
        return None;
    }
    let mut nearest = None;
    let mut distance = f32::MAX;
    for [a, b] in [[0, 1], [2, 1], [0, 2]] {
        if let Some(p) = segment_cylinder(tri[a], tri[b], radius, height) {
            let d = sub(p, tri[a]);
            let square = dot(d, d);
            if square < distance {
                distance = square;
                nearest = Some(p);
            }
        }
    }
    if nearest.is_some() {
        return nearest;
    }
    let cross = cross(sub(tri[1], tri[0]), sub(tri[2], tri[0]));
    let len = sqrt(dot(cross, cross));
    if zero(len) {
        return None;
    }
    let normal = [cross[0] / len, cross[1] / len, cross[2] / len];
    if !zero(normal[1]) {
        let y = dot(normal, tri[0]) / normal[1];
        if (0.0..=height).contains(&y)
            && projected_contains(tri, [0.0, y, 0.0], [2, 0], 300.0, normal[1])
        {
            let center = [0.0, y, 0.0];
            let midpoint = point(tri[0], sub(tri[1], tri[0]), 0.5);
            let d = sub(midpoint, center);
            let distance = sqrt(d[0] * d[0] + d[2] * d[2]);
            return Some(if zero(distance) {
                midpoint
            } else {
                point(center, d, radius / distance)
            });
        }
    }
    cap_sphere(tri, normal, [0.0, height, 0.0], radius).or_else(|| cap_sphere(tri, normal, [0.0, 0.0, 0.0], radius))
}

/// Native AT-cylinder/AC-quad order (CollisionCheck_ATCylVsACQuad).
/// Shield AC does not use AT-quad nearest-distance selection.
pub fn cylinder_quad_hit(quad: &Quad, cylinder: [i32; 3], radius: f32, height: f32) -> Option<Point> {
    if radius <= 0.0 || height <= 0.0 { return None; }
    let center = cylinder.map(|v| v as f32);
    let q = quad.map(|p| sub(p, center));
    for tri in [[q[2], q[3], q[1]], [q[1], q[0], q[2]]] {
        if let Some(hit) = cylinder_triangle(tri, radius, height) {
            return Some(point(center, hit, 1.0));
        }
    }
    None
}

/// Quad split and nearest-hit origin match CollisionCheck_ATQuadVsACCyl.
#[inline(never)]
pub fn grass_hit_distance(quad: &Quad, cylinder: [i32; 3], previous_distance: f32) -> Option<f32> {
    cylinder_hit_distance(quad, cylinder, 12.0, 44.0, previous_distance)
}

/// Original ColliderCylinder dimensions, shared by grass and EnKarebaba body AC.
#[inline(never)]
pub fn cylinder_hit_distance(quad: &Quad, cylinder: [i32; 3], radius: f32, height: f32, previous_distance: f32) -> Option<f32> {
    // Conservative broad phase includes the original cap-sphere radius. It
    // never changes triangle/cylinder tests or nearest ordering for survivors.
    for axis in 0..3 {
        let low = quad.iter().map(|p| p[axis]).fold(f32::MAX, min);
        let high = quad.iter().map(|p| p[axis]).fold(-f32::MAX, max);
        let bottom = cylinder[axis] as f32 - radius;
        let top = cylinder[axis] as f32 + if axis == 1 { height + radius } else { radius };
        if high < bottom || low > top {
            return None;
        }
    }
    let center = [cylinder[0] as f32, cylinder[1] as f32, cylinder[2] as f32];
    let q = quad.map(|p| sub(p, center));
    // Native dcMid is Vec3s, truncated when the quad is registered.
    let middle = [
        ((quad[3][0] + quad[2][0]) * 0.5) as i16 as f32,
        ((quad[3][1] + quad[2][1]) * 0.5) as i16 as f32,
        ((quad[3][2] + quad[2][2]) * 0.5) as i16 as f32,
    ];
    for tri in [[q[2], q[3], q[1]], [q[2], q[1], q[0]]] {
        if let Some(hit) = cylinder_triangle(tri, radius, height) {
            let d = sub(point(center, hit, 1.0), middle);
            let distance = dot(d, d);
            if distance < previous_distance {
                return Some(distance);
            }
        }
    }
    None
}

pub struct Sweep {
    previous: Option<[Point; 2]>,
    pub pending: Option<Quad>,
}

impl Sweep {
    pub const fn new() -> Self {
        Self {
            previous: None,
            pending: None,
        }
    }
    pub fn reset(&mut self) {
        self.previous = None;
        self.pending = None;
    }
    /// First-position priming and stationary blades do not register AT.
    pub fn register(&mut self, tip: Point, base: Point) {
        self.pending = None;
        if let Some([old_tip, old_base]) = self.previous {
            if old_tip != tip || old_base != base {
                self.pending = Some([base, tip, old_base, old_tip]);
            }
        }
        self.previous = Some([tip, base]);
    }
    pub fn take(&mut self) -> Option<Quad> {
        self.pending.take()
    }
}


