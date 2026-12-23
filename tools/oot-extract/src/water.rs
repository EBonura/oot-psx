//! Water ordering for room meshes.
//!
//! The PS1 has no depth buffer, so the runtime orders room tris by depth (a large tri by its far vertex). A flat
//! translucent water tri then lands among the riverbed tris under it, and any bed tri whose far vertex is nearer than the
//! water's draws after it and breaks through the surface. Water has to draw after the ground beneath it and before
//! everything above it (banks, stepping stones, actors), whatever the camera.
//!
//! Neither order follows from a tri's own depth, so the cook decides it. A flat water tri (`MODE_XLU`, three equal
//! heights) that has opaque tris under it gets `TRI_WATER`, and each of those opaque tris (entirely at or below the water
//! level, overlapping it in plan) gets `TRI_BELOW`. So does a tri that crosses the water level but lies flat enough to be
//! ground (a bank sloping into the water: its submerged part is most of it, and a sliver above the level is the price). A
//! steep tri that crosses the level (the side of a stepping stone) keeps its own slot: drawn before the water it would sit
//! behind the water that is farther along the same rays, so the water would wash over a wall standing in it. Cutting such
//! tris along the level is exact but adds tris to the very views that are slowest (4.6% on the spawn vista), so it is not done. The runtime puts BELOW tris in the farthest slots, water right after
//! them, and everything else at its normal slot. Both flags reuse bit 7, which only `TRI_QUAD` (opt-in, never read by the
//! runtime) and `TRI_DECAL_SUB` (mode 3 only) share.

use crate::model::Chunk;

/// Mode bits of `Tri::flags` for a translucent (water) tri.
const MODE_XLU: u8 = 1;

pub const TRI_WATER: u8 = 128;
pub const TRI_BELOW: u8 = 128;

/// A tri may be this much above the water level and still count as under it (cooked heights are rounded).
const LEVEL_SLACK: i64 = 2;

type P = (i64, i64, i64);

#[derive(Clone, Copy)]
struct T {
    p: [P; 3],
    chunk: usize,
    tri: usize,
}

fn cross(o: (i64, i64), a: (i64, i64), b: (i64, i64)) -> i64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

fn xz(p: P) -> (i64, i64) {
    (p.0, p.2)
}

/// `q` lies strictly inside the plan triangle `t` (either winding).
fn inside(t: &[P; 3], q: (i64, i64)) -> bool {
    let (a, b, c) = (xz(t[0]), xz(t[1]), xz(t[2]));
    let (d0, d1, d2) = (cross(a, b, q), cross(b, c, q), cross(c, a, q));
    (d0 > 0 && d1 > 0 && d2 > 0) || (d0 < 0 && d1 < 0 && d2 < 0)
}

fn centroid(t: &[P; 3]) -> (i64, i64) {
    ((t[0].0 + t[1].0 + t[2].0) / 3, (t[0].2 + t[1].2 + t[2].2) / 3)
}

/// Two plan segments cross at a point interior to both.
fn cross_proper(a: (i64, i64), b: (i64, i64), c: (i64, i64), d: (i64, i64)) -> bool {
    let (d1, d2, d3, d4) = (cross(a, b, c), cross(a, b, d), cross(c, d, a), cross(c, d, b));
    ((d1 > 0 && d2 < 0) || (d1 < 0 && d2 > 0)) && ((d3 > 0 && d4 < 0) || (d3 < 0 && d4 > 0))
}

/// The two plan triangles share area (touching along an edge or at a corner does not count).
fn overlap(a: &[P; 3], b: &[P; 3]) -> bool {
    if inside(b, centroid(a)) || inside(a, centroid(b)) {
        return true;
    }
    if a.iter().any(|&p| inside(b, xz(p))) || b.iter().any(|&p| inside(a, xz(p))) {
        return true;
    }
    for i in 0..3 {
        for j in 0..3 {
            if cross_proper(xz(a[i]), xz(a[(i + 1) % 3]), xz(b[j]), xz(b[(j + 1) % 3])) {
                return true;
            }
        }
    }
    false
}

/// Tag water and the ground under it (see the module doc). Returns `(water tris, below tris)`.
pub fn mark(chunks: &mut [Chunk]) -> (usize, usize) {
    let mut water: Vec<T> = Vec::new();
    let mut solid: Vec<T> = Vec::new();
    for (ci, ch) in chunks.iter().enumerate() {
        for (ti, t) in ch.tris.iter().enumerate() {
            let v = |i: u8| {
                let p = ch.verts[i as usize];
                (p.x as i64, p.y as i64, p.z as i64)
            };
            let p = [v(t.v0), v(t.v1), v(t.v2)];
            let item = T { p, chunk: ci, tri: ti };
            match t.flags & 3 {
                MODE_XLU if p[0].1 == p[1].1 && p[1].1 == p[2].1 => water.push(item),
                0 => solid.push(item),
                _ => {}
            }
        }
    }
    let mut below = vec![false; solid.len()];
    let mut water_hit = vec![false; water.len()];
    for (wi, w) in water.iter().enumerate() {
        let wy = w.p[0].1;
        let (wx0, wx1) = (w.p.iter().map(|p| p.0).min().unwrap(), w.p.iter().map(|p| p.0).max().unwrap());
        let (wz0, wz1) = (w.p.iter().map(|p| p.2).min().unwrap(), w.p.iter().map(|p| p.2).max().unwrap());
        for (k, s) in solid.iter().enumerate() {
            let (lo, hi) = (s.p.iter().map(|p| p.1).min().unwrap(), s.p.iter().map(|p| p.1).max().unwrap());
            if hi > wy + LEVEL_SLACK && !(lo < wy - LEVEL_SLACK && is_ground(&s.p)) {
                continue;
            }
            if s.p.iter().map(|p| p.0).max().unwrap() < wx0
                || s.p.iter().map(|p| p.0).min().unwrap() > wx1
                || s.p.iter().map(|p| p.2).max().unwrap() < wz0
                || s.p.iter().map(|p| p.2).min().unwrap() > wz1
            {
                continue;
            }
            if overlap(&w.p, &s.p) {
                below[k] = true;
                water_hit[wi] = true;
            }
        }
    }
    let (mut nw, mut nb) = (0, 0);
    for (k, s) in solid.iter().enumerate() {
        if below[k] {
            chunks[s.chunk].tris[s.tri].flags |= TRI_BELOW;
            nb += 1;
        }
    }
    for (wi, w) in water.iter().enumerate() {
        if water_hit[wi] {
            chunks[w.chunk].tris[w.tri].flags |= TRI_WATER;
            nw += 1;
        }
    }
    (nw, nb)
}

/// The tri's normal is within 60 degrees of straight up (or down): ground, not a wall.
fn is_ground(p: &[P; 3]) -> bool {
    let (a, b) = ([p[1].0 - p[0].0, p[1].1 - p[0].1, p[1].2 - p[0].2], [p[2].0 - p[0].0, p[2].1 - p[0].1, p[2].2 - p[0].2]);
    let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    // |ny| >= 1/2 |n|  <=>  4 ny^2 >= nx^2 + ny^2 + nz^2
    3 * n[1] * n[1] >= n[0] * n[0] + n[2] * n[2]
}
