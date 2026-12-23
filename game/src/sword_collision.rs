//! Native weapon swept quads against En_Kusa's radius12, height44 cylinder.
//! Registration is produced by draw; pending hits are consumed next update.
//!
//! Fixed point (see `nf`): points are Q8 lengths ([`W`]), distances compared as squares are Q16
//! ([`Sq`]), and the unit normals and segment parameters are Q12 scalars. Nothing here is divided
//! by a value that can be zero, and the quadratic's roots come from the exact integer discriminant.
//! The f32 version this replaced is the host-test oracle in
//! `tools/fixed-check/oracle/sword_collision_f32.rs`.
use crate::nf::{self, S, Sq, W};
use psx_math::Wide;

/// `0.008`, the original's degenerate-geometry epsilon, as a length and as a Q16 square.
const EPS: W = W(2);
const EPS_SQ: Wide = Wide::of(524);

pub type Point = [W; 3];
pub type Quad = [Point; 4];

/// A hard AC registration that won AT_NEAREST for one of Link's blades.
/// Carry the material with the point across both normal and guard-stab paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HardHit {
    Stone([i32; 3]),
    Metal([i32; 3]),
}

/// The contact nearest a blade's middle in this tick's enemy pass (`hitPos`), where `CollisionCheck_HitEffects` draws its mark.
static mut CONTACT: Option<(Sq, Point)> = None;

/// Record a contact unless this pass already has a nearer one.
#[inline(never)]
#[optimize(size)]
pub fn note_contact(distance: Sq, at: &Point) {
    // SAFETY: the pass is single-threaded and keeps no reference.
    unsafe {
        if CONTACT.map_or(true, |(nearest, _)| distance < nearest) { CONTACT = Some((distance, *at)); }
    }
}

/// The pass's contact, once. The pass takes it before it starts, and an owner whose collider is not flesh takes it for itself.
#[inline(never)]
#[optimize(size)]
pub fn take_contact() -> Option<[i32; 3]> {
    // SAFETY: as [`note_contact`].
    unsafe { (*core::ptr::addr_of_mut!(CONTACT)).take().map(|(_, at)| at.map(W::trunc)) }
}

/// ObjSyokudai's sCylInitStand accepts the child sword and stick. The
/// nearby flame cylinder has a different mask and cannot bounce either.
#[inline(always)]
pub fn nearest_stand(
    quad: &Quad,
    blade: u32,
    mut bound: Sq,
    stands: impl Iterator<Item = (usize, [i32; 3])>,
) -> Option<usize> {
    if blade & 0xEE01_FFFF == 0 {
        return None;
    }
    let mut nearest = None;
    for (slot, pos) in stands {
        if let Some(distance) = cylinder_hit_distance(quad, pos, W::units(12), W::units(45), bound) {
            bound = distance;
            nearest = Some(slot);
        }
    }
    nearest
}


fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: Point, b: Point) -> Sq {
    nf::dot(a, b)
}
/// The cross product of two length vectors: each component is a Q16 square length.
fn cross(a: Point, b: Point) -> [Sq; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
/// `a + d * t` for a Q12 parameter.
fn point(a: Point, d: Point, t: S) -> Point {
    [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t]
}
/// `a + d * (num / den)` with the ratio kept exact; `den > 0`.
fn along(a: Point, d: Point, num: Wide, den: Wide) -> Point {
    core::array::from_fn(|i| a[i] + W(crate::wdiv::div_fit(num.times(d[i].0), den)))
}
/// Whether `num / den` lies in `[0, 1]` (`den != 0`).
fn unit_fraction(num: Wide, den: Wide) -> bool {
    let (num, den) = if den.is_negative() { (-num, -den) } else { (num, den) };
    num >= Wide::ZERO && num <= den
}
fn zero(value: W) -> bool {
    value.abs() < EPS
}
fn zero_sq(value: Sq) -> bool {
    value.0.abs() < EPS_SQ
}
/// `numerator / denominator` of two Q16 squares, as a Q12 ratio.
fn ratio(numerator: Wide, denominator: Wide) -> S {
    S(crate::wdiv::div_fit(numerator.times(4096), denominator))
}
/// `(n . v)` for a Q12 unit normal and a length vector, as a length.
fn dot_unit(n: [S; 3], v: Point) -> W {
    let sum = Wide::mul(n[0].0, v[0].0).mul_add(n[1].0, v[1].0).mul_add(n[2].0, v[2].0);
    W(sum.plus(2048).shr_i32(12))
}

#[inline(never)]
#[optimize(size)]
fn segment_cylinder(a: Point, b: Point, radius: W, height: W) -> Option<Point> {
    let radius_sq = radius * radius;
    let inside = |p: Point| p[0] * p[0] + p[2] * p[2] < radius_sq && p[1] > W::ZERO && p[1] < height;
    if inside(a) && inside(b) {
        return Some(a);
    }
    let d = sub(b, a);
    let mut candidates = [None; 4];
    if !zero(d[1]) {
        for (index, y) in [W::ZERO, height].into_iter().enumerate() {
            let (num, den) = (Wide::of((y - a[1]).0), Wide::of(d[1].0));
            if unit_fraction(num, den) {
                let (num, den) = if den.is_negative() { (-num, -den) } else { (num, den) };
                let p = along(a, d, num, den);
                if p[0] * p[0] + p[2] * p[2] < radius_sq {
                    candidates[index] = Some(p);
                }
            }
        }
    }
    // |a + t d|^2 = radius^2, as q t^2 + 2 h t + r = 0 with h = d . a (horizontal).
    let q = d[0] * d[0] + d[2] * d[2];
    let h = d[0] * a[0] + d[2] * a[2];
    let r = a[0] * a[0] + a[2] * a[2] - radius_sq;
    if q.0.times(2) >= EPS_SQ {
        let discriminant = h.0.mul_w(h.0) - q.0.mul_w(r.0);
        if discriminant.is_negative() {
            return None;
        }
        let root = Wide::of_u(nf::isqrt64(nf::unsigned(discriminant)));
        for (index, num) in [root - h.0, -h.0 - root].into_iter().enumerate() {
            if index == 1 && discriminant.is_zero() {
                continue;
            }
            if unit_fraction(num, q.0) {
                let p = along(a, d, num, q.0);
                if p[1] >= W::ZERO && p[1] <= height {
                    candidates[index + 2] = Some(p);
                }
            }
        }
    } else if h.0.abs().times(2) >= EPS_SQ {
        // t = -r / (2 h)
        let (num, den) = (-r.0, h.0.times(2));
        if unit_fraction(num, den) {
            let (num, den) = if den.is_negative() { (-num, -den) } else { (num, den) };
            let p = along(a, d, num, den);
            if p[1] >= W::ZERO && p[1] <= height {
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

#[optimize(size)]
fn projected_contains(
    tri: [Point; 3],
    p: Point,
    axes: [usize; 2],
    determinant: Sq,
    normal: S,
) -> bool {
    let [u, v] = axes;
    for axis in axes {
        let low = tri[0][axis].min(tri[1][axis]).min(tri[2][axis]);
        let high = tri[0][axis].max(tri[1][axis]).max(tri[2][axis]);
        if p[axis] < low - W::units(1) || p[axis] > high + W::units(1) {
            return false;
        }
    }
    let mut det = [Sq::ZERO; 3];
    for i in 0..3 {
        let a = sub(tri[i], p);
        let b = sub(tri[(i + 1) % 3], p);
        if a[u] * a[u] + a[v] * a[v] < Sq::of_units(1) {
            return true;
        }
        det[i] = a[u] * b[v] - a[v] * b[u];
    }
    if det.iter().all(|&d| d <= determinant) || det.iter().all(|&d| d >= -determinant) {
        return true;
    }
    if normal.abs() > S::ratio(1, 2) {
        for i in 0..3 {
            let a = tri[i];
            let d = sub(tri[(i + 1) % 3], a);
            let length = d[u] * d[u] + d[v] * d[v];
            if zero_sq(length) {
                continue;
            }
            let along_edge = (p[u] - a[u]) * d[u] + (p[v] - a[v]) * d[v];
            if unit_fraction(along_edge.0, length.0) {
                let q = along(a, d, along_edge.0, length.0);
                if (q[u] - p[u]) * (q[u] - p[u]) + (q[v] - p[v]) * (q[v] - p[v]) < Sq::of_units(1) {
                    return true;
                }
            }
        }
    }
    false
}

#[optimize(size)]
pub(crate) fn cap_sphere(tri: [Point; 3], normal: [S; 3], center: Point, radius: W) -> Option<Point> {
    for axis in 0..3 {
        let low = tri[0][axis].min(tri[1][axis]).min(tri[2][axis]);
        let high = tri[0][axis].max(tri[1][axis]).max(tri[2][axis]);
        if center[axis] + radius < low || center[axis] - radius > high {
            return None;
        }
    }
    let distance = dot_unit(normal, sub(center, tri[0]));
    if distance.abs() > radius {
        return None;
    }
    let projected: Point = core::array::from_fn(|i| center[i] + normal[i] * -distance);
    let radius_sq = radius * radius;
    let mut hit = false;
    for i in 0..3 {
        let a = tri[i];
        let b = tri[(i + 1) % 3];
        if dot(sub(a, center), sub(a, center)) <= radius_sq || dot(sub(b, center), sub(b, center)) <= radius_sq {
            hit = true;
            break;
        }
        let d = sub(b, a);
        let len = dot(d, d);
        if !zero_sq(len) {
            let along_edge = dot(sub(center, a), d);
            if unit_fraction(along_edge.0, len.0) {
                let p = along(a, d, along_edge.0, len.0);
                if dot(sub(p, center), sub(p, center)) <= radius_sq {
                    hit = true;
                    break;
                }
            }
        }
    }
    let (axes, n) = if normal[1].abs() > S::ratio(1, 2) {
        ([2, 0], normal[1])
    } else if normal[0].abs() > S::ratio(1, 2) {
        ([1, 2], normal[0])
    } else {
        ([0, 1], normal[2])
    };
    if !hit && !projected_contains(tri, projected, axes, Sq::ZERO, n) {
        return None;
    }
    let midpoint = point(tri[0], sub(tri[1], tri[0]), S::ratio(1, 2));
    let d = sub(midpoint, center);
    let len = dot(d, d).sqrt();
    Some(if zero(len) {
        center
    } else {
        core::array::from_fn(|i| center[i] + W(crate::wdiv::mul_div(d[i].0, radius.0, len.0)))
    })
}

#[inline(never)]
#[optimize(size)]
fn cylinder_triangle(tri: [Point; 3], radius: W, height: W) -> Option<Point> {
    if tri.iter().all(|p| p[1] < W::ZERO) || tri.iter().all(|p| p[1] > height) {
        return None;
    }
    let mut nearest = None;
    let mut distance = Sq::MAX;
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
    // |cross| in Q16 (a length times a length).
    let len = Wide::of_u(nf::isqrt64(nf::unsigned(
        cross[0].0.mul_w(cross[0].0) + cross[1].0.mul_w(cross[1].0) + cross[2].0.mul_w(cross[2].0),
    )));
    if len < EPS_SQ {
        return None;
    }
    let normal = cross.map(|c| ratio(c.0, len));
    if normal[1].abs() >= S(33) {
        let y = dot_unit(normal, tri[0]) / normal[1];
        if y >= W::ZERO && y <= height
            && projected_contains(tri, [W::ZERO, y, W::ZERO], [2, 0], Sq::from_q16(300 * 65536), normal[1])
        {
            let center = [W::ZERO, y, W::ZERO];
            let midpoint = point(tri[0], sub(tri[1], tri[0]), S::ratio(1, 2));
            let d = sub(midpoint, center);
            let distance = (d[0] * d[0] + d[2] * d[2]).sqrt();
            return Some(if zero(distance) {
                midpoint
            } else {
                core::array::from_fn(|i| center[i] + W(crate::wdiv::mul_div(d[i].0, radius.0, distance.0)))
            });
        }
    }
    cap_sphere(tri, normal, [W::ZERO, height, W::ZERO], radius).or_else(|| cap_sphere(tri, normal, [W::ZERO; 3], radius))
}

/// Native AT-cylinder/AC-quad order (CollisionCheck_ATCylVsACQuad).
/// Shield AC does not use AT-quad nearest-distance selection.
pub fn cylinder_quad_hit(quad: &Quad, cylinder: [i32; 3], radius: W, height: W) -> Option<Point> {
    if radius <= W::ZERO || height <= W::ZERO { return None; }
    let center = cylinder.map(W::units);
    let q = quad.map(|p| sub(p, center));
    for tri in [[q[2], q[3], q[1]], [q[1], q[0], q[2]]] {
        if let Some(hit) = cylinder_triangle(tri, radius, height) {
            return Some(core::array::from_fn(|i| center[i] + hit[i]));
        }
    }
    None
}

/// Quad split and nearest-hit origin match CollisionCheck_ATQuadVsACCyl.
#[inline(never)]
pub fn grass_hit_distance(quad: &Quad, cylinder: [i32; 3], previous_distance: Sq) -> Option<Sq> {
    cylinder_hit_distance(quad, cylinder, W::units(12), W::units(44), previous_distance)
}

/// Whether `hit` is nearer the blade's middle than `nearest`; if so it becomes the nearest and is noted as the pass's contact.
#[inline(never)]
#[optimize(size)]
pub fn nearer_hit(quad: &Quad, hit: &Point, nearest: &mut Sq) -> bool {
    // Native dcMid is Vec3s, truncated when the quad is registered.
    let middle: Point = core::array::from_fn(|i| W::units(i32::from(((quad[3][i] + quad[2][i]) * S::ratio(1, 2)).s16())));
    let d = sub(*hit, middle);
    let distance = dot(d, d);
    if distance >= *nearest { return false; }
    *nearest = distance;
    note_contact(distance, hit);
    true
}

/// One triangle of a quad against a sphere: its unit normal (from the cross product), then the shared kernel.
#[inline(never)]
#[optimize(size)]
fn sphere_tri(tri: [Point; 3], c: Point, r: W) -> Option<Point> {
    let a = sub(tri[1], tri[0]);
    let b = sub(tri[2], tri[0]);
    let cross = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let length = Wide::of_u(nf::isqrt64(nf::unsigned(
        cross[0].0.mul_w(cross[0].0) + cross[1].0.mul_w(cross[1].0) + cross[2].0.mul_w(cross[2].0))));
    // 0.008 square units, in Q16.
    if length < Wide::of(524) { return None; }
    let normal = cross.map(|v| S(crate::wdiv::div_fit(v.0.times(4096), length)));
    cap_sphere(tri, normal, c, r)
}

/// A blade or shield quad against a sphere (`CollisionCheck_ATQuadVsACJntSph`): the two triangles in the original order.
#[inline(never)]
#[optimize(size)]
pub fn sphere_quad(quad: &Quad, center: [i16; 3], radius: i16) -> Option<Point> {
    if radius <= 0 { return None; }
    let c: Point = center.map(|v| W::units(i32::from(v)));
    let r = W::units(i32::from(radius));
    sphere_tri([quad[2], quad[3], quad[1]], c, r).or_else(|| sphere_tri([quad[2], quad[1], quad[0]], c, r))
}

/// Original ColliderCylinder dimensions, shared by grass and EnKarebaba body AC.
#[inline(never)]
#[optimize(size)]
pub fn cylinder_hit_distance(quad: &Quad, cylinder: [i32; 3], radius: W, height: W, previous_distance: Sq) -> Option<Sq> {
    // Conservative broad phase includes the original cap-sphere radius. It
    // never changes triangle/cylinder tests or nearest ordering for survivors.
    for axis in 0..3 {
        let low = quad.iter().map(|p| p[axis]).fold(W::MAX, W::min);
        let high = quad.iter().map(|p| p[axis]).fold(W(-W::MAX.0), W::max);
        let bottom = W::units(cylinder[axis]) - radius;
        let top = W::units(cylinder[axis]) + if axis == 1 { height + radius } else { radius };
        if high < bottom || low > top {
            return None;
        }
    }
    let center = cylinder.map(W::units);
    let q = quad.map(|p| sub(p, center));
    let mut nearest = previous_distance;
    for tri in [[q[2], q[3], q[1]], [q[2], q[1], q[0]]] {
        if let Some(hit) = cylinder_triangle(tri, radius, height) {
            let hit_world: Point = core::array::from_fn(|i| center[i] + hit[i]);
            if nearer_hit(quad, &hit_world, &mut nearest) { return Some(nearest); }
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
    /// The last registered `[tip, base]`.
    pub fn last(&self) -> Option<[Point; 2]> {
        self.previous
    }
    pub fn take(&mut self) -> Option<Quad> {
        self.pending.take()
    }
}

// En_Kusa.sCylinderInit and En_Wonder_Item.damageFlags[0]. Check before
// nearest-hit selection so an ineligible prop never shields the next target.
#[inline(always)]
pub const fn grass_accepts(blade: u32) -> bool {
    blade & 0x4FC0_0758 != 0
}

#[inline(always)]
pub const fn slash_switch_accepts(blade: u32) -> bool {
    blade & 0x0702 != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i32, y: i32, z: i32) -> Point {
        [W::units(x), W::units(y), W::units(z)]
    }

    #[test]
    fn the_nearest_contact_of_a_pass_is_taken_once() {
        let _ = take_contact();
        note_contact(Sq::MAX, &p(1, 2, 3));
        note_contact(Sq::ZERO, &p(4, 5, 6));
        note_contact(Sq::MAX, &p(7, 8, 9));
        assert_eq!(take_contact(), Some([4, 5, 6]));
        assert_eq!(take_contact(), None);
    }

    #[test]
    fn priming_stationary_and_deferred_consumption() {
        let mut sweep = Sweep::new();
        sweep.register(p(10, 20, 0), p(0, 20, 0));
        assert!(sweep.take().is_none());
        sweep.register(p(10, 20, 0), p(0, 20, 0));
        assert!(sweep.take().is_none());
        sweep.register(p(10, 20, 10), p(0, 20, 10));
        assert!(sweep.pending.is_some());
        assert!(sweep.take().is_some());
        assert!(sweep.take().is_none());
        sweep.reset();
        sweep.register(p(10, 20, 15), p(0, 20, 15));
        assert!(sweep.take().is_none());
    }

    #[test]
    fn grass_and_slash_switch_receive_different_melee_attacks() {
        // Same fixtures can run in the standalone collision checker without Sword.
        for (flags, grass, switch) in [
            (1 << 8, true, true),   // Kokiri slash
            (1 << 1, false, true),  // Deku Stick
            (1 << 25, true, false), // Kokiri jump
            (1 << 27, true, false), // stick jump uses master jump damage
            (1, false, false),      // Nut
            (1 << 2, false, false), // seed
        ] {
            assert_eq!((grass_accepts(flags), slash_switch_accepts(flags)), (grass, switch));
        }
    }

    #[test]
    fn torch_stands_respect_the_blade_mask_and_previous_nearest() {
        let q = [p(-30, 20, -5), p(30, 20, -5), p(-30, 20, 5), p(30, 20, 5)];
        let stands = [(0, [0, 100, 0]), (2, [0; 3]), (3, [0, 0, 90])];
        let choose = |mask, bound| nearest_stand(&q, mask, bound, stands.into_iter());
        assert_eq!(choose(0x100, Sq::MAX), Some(2));
        assert_eq!(choose(2, Sq::MAX), Some(2));
        assert_eq!(choose(0x20_000, Sq::MAX), None);
        assert_eq!(choose(0x100, Sq::ZERO), None);
        let contact = cylinder_quad_hit(&q, [0; 3], W::units(12), W::units(45)).unwrap();
        assert_eq!(contact[1].trunc(), 20);
    }

    #[test]
    fn finite_grass_cylinder_and_nearest_rejection() {
        let quad = [p(-30, 20, -5), p(30, 20, -5), p(-30, 20, 5), p(30, 20, 5)];
        let near = grass_hit_distance(&quad, [0, 0, 0], Sq::MAX).unwrap();
        assert!(grass_hit_distance(&quad, [0, 100, 0], Sq::MAX).is_none());
        assert!(grass_hit_distance(&quad, [0, 0, 100], Sq::MAX).is_none());
        assert!(grass_hit_distance(&quad, [0, 0, 0], Sq::ZERO).is_none());
        assert!(near >= Sq::ZERO);
    }
    #[test]
    fn native_karebaba_upright_body_extends_above_grass() {
        let quad = [p(-20, 70, -2), p(20, 70, -2), p(-20, 70, 2), p(20, 70, 2)];
        assert!(grass_hit_distance(&quad, [0; 3], Sq::MAX).is_none());
        assert!(cylinder_hit_distance(&quad, [0; 3], W::units(15), W::units(80), Sq::MAX).is_some());
        assert!(cylinder_hit_distance(&quad, [0; 3], W::units(7), W::units(25), Sq::MAX).is_none());
    }
}
