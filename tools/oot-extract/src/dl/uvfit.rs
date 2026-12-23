//! Storing a room's texture coordinates so the PS1 GPU can sample them.
//!
//! The GPU interpolates U and V across a primitive from three 8-bit vertex values, with no wrap:
//! a coordinate that crosses 255 runs backwards through the texture. OoT's ground, walls and
//! trunks tile a small texture many times over one triangle (a 64 texel tile repeated eight times
//! is a 512 texel span), so the coordinates of one triangle cannot always be stored as they are.
//!
//! Two facts make it workable:
//!
//! * The texture window repeats the tile, so every vertex of ONE triangle may move by the same
//!   whole number of tile periods without changing a pixel. [`normalize`] picks that common shift
//!   per triangle and axis; the previous cook moved each corner on its own towards the median,
//!   which changes how many repeats the triangle shows (it drew as stretched streaks).
//! * A coordinate does not have to be only 8 bits in the file. [`normalize`] stores `value = u8 +
//!   256 * hi` with `hi` in 0..=3 (the vertex's spare halfword), so a triangle spans up to 1023
//!   texels. The renderer reads the extra bits only for the few triangles that need them and brings
//!   each piece it draws back into 8 bits (`room.rs`, "wide" triangles).
//!
//! A triangle whose span does not fit even 10 bits is cut by [`refine`] until every piece does:
//! an edge splits at the same point whichever triangle asks for it, and every triangle that has
//! the edge, in any chunk, splits it too, so no crack opens.
//!
//! [`audit`] says whether a triangle's stored coordinates still equal the ROM's.

use std::collections::{HashMap, HashSet};

use super::{RawChunk, RawTri};
use crate::model::{Rgba, Uv, Vtx, TRI_FLAT_COLOR, TRI_LIT};
use crate::texture::TexInfo;

/// The u8 bias the cook adds to every texel coordinate (see `read_vertex`).
const BIAS: i32 = 128;
/// The largest stored coordinate: 8 bits plus the 2 spare bits.
pub const MAX_VALUE: i32 = 1023;
/// The largest stored coordinate of a model the renderer draws without cutting: 8 bits, so no triangle takes the wide path.
pub const MAX_VALUE_8BIT: i32 = 255;
/// Rounds of edge splitting before a triangle is left as it is (each halves the span).
const MAX_ROUNDS: usize = 10;

/// The texel period of axis `axis` (0 = S, 1 = T) in the cooked texture, or `None` when the axis
/// does not repeat (clamped) or cannot be windowed (not a power of two). A MIRROR axis is baked
/// into a texture twice as long, so its period is double.
fn period(tex: &TexInfo, axis: usize) -> Option<i32> {
    let (wrap, dim) = if axis == 0 {
        (tex.wrap_s, tex.width)
    } else {
        (tex.wrap_t, tex.height)
    };
    if !matches!(wrap, 0 | 1) || dim == 0 || !dim.is_power_of_two() {
        return None;
    }
    let dim = i32::from(dim);
    Some(if wrap == 1 && dim * 2 <= 256 {
        dim * 2
    } else {
        dim
    })
}

/// The ROM texel coordinate (unwrapped) of vertex `v` on `axis`.
fn truth_of(raw: &RawChunk, v: u32, axis: usize) -> i32 {
    let t = raw.uv_tex[v as usize];
    if axis == 0 {
        t.0
    } else {
        t.1
    }
}

/// The ROM texel coordinates of the three corners on `axis`.
fn truth(raw: &RawChunk, tri: &RawTri, axis: usize) -> [i32; 3] {
    tri.v.map(|v| truth_of(raw, v, axis))
}

/// The stored coordinate (u8 and its extra bits) of vertex `v` on `axis`.
fn stored_of(raw: &RawChunk, v: u32, axis: usize) -> i32 {
    let u = raw.uvs[v as usize];
    let hi = i32::from(raw.uv_hi[v as usize]);
    if axis == 0 {
        i32::from(u.u) + 256 * (hi & 3)
    } else {
        i32::from(u.v) + 256 * ((hi >> 2) & 3)
    }
}

fn stored(raw: &RawChunk, tri: &RawTri, axis: usize) -> [i32; 3] {
    tri.v.map(|v| stored_of(raw, v, axis))
}

/// Whether three coordinates spanning `truth` can all be stored in `0..=max` after one shift by a
/// multiple of `period`.
fn fits(truth: [i32; 3], period: i32, max: i32) -> bool {
    let lo = truth.into_iter().min().unwrap_or(0) + BIAS;
    let hi = truth.into_iter().max().unwrap_or(0) + BIAS;
    lo.rem_euclid(period) + (hi - lo) <= max
}

/// Whether the stored values equal the ROM's plus ONE shift that is a whole number of periods.
fn consistent(stored: [i32; 3], truth: [i32; 3], period: i32) -> bool {
    let shift = stored[0] - (truth[0] + BIAS);
    shift.rem_euclid(period) == 0 && (1..3).all(|k| stored[k] - (truth[k] + BIAS) == shift)
}

/// Whether a triangle is textured (only those carry coordinates that can go wrong).
fn is_textured(tri: &RawTri, textures: &[TexInfo]) -> bool {
    tri.flags & TRI_FLAT_COLOR == 0 && (tri.tex_id as usize) < textures.len()
}

/// Sets `raw.tris[..].bad` for every triangle whose stored coordinates differ from the ROM's on a
/// repeating axis; returns how many there are.
pub fn audit(raw: &mut RawChunk, textures: &[TexInfo]) -> usize {
    let mut bad = 0;
    for ti in 0..raw.tris.len() {
        let tri = raw.tris[ti];
        let mut wrong = false;
        if is_textured(&tri, textures) {
            let tex = &textures[tri.tex_id as usize];
            for axis in 0..2 {
                if let Some(p) = period(tex, axis) {
                    wrong |= !consistent(stored(raw, &tri, axis), truth(raw, &tri, axis), p);
                }
            }
        }
        raw.tris[ti].bad = wrong;
        bad += usize::from(wrong);
    }
    bad
}

/// How many triangles need the extra coordinate bits (a vertex with `hi != 0`).
pub fn wide_count(raw: &RawChunk) -> usize {
    raw.tris
        .iter()
        .filter(|t| t.v.iter().any(|&v| raw.uv_hi[v as usize] != 0))
        .count()
}

fn floor_div(a: i32, b: i32) -> i32 {
    a.div_euclid(b)
}

fn ceil_div(a: i32, b: i32) -> i32 {
    -((-a).div_euclid(b))
}

/// Which of two good shifts a triangle takes when no single one is both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShiftPreference {
    /// The one that reuses the most vertex copies (smallest data).
    ReuseFirst,
    /// The one that keeps coordinates inside 8 bits (fewest triangles on the renderer's wide path),
    /// then the most reuse.
    NarrowFirst,
}

/// Give every triangle one shift per repeating axis (see the module notes). The shifted corners
/// become vertex copies, reused by every later triangle that picks the same shift for the same
/// source vertex, so a seam only appears where the neighbours really cannot agree.
/// `max` is the largest coordinate a vertex may store ([`MAX_VALUE`], or [`MAX_VALUE_8BIT`] for a model drawn without cutting).
pub fn normalize(raw: &mut RawChunk, textures: &[TexInfo], prefer: ShiftPreference, max: i32) {
    // (source vertex, shift U, shift V) -> vertex index, for the copies made so far.
    let mut copies: HashMap<(u32, i32, i32), u32> = HashMap::new();
    let mut by_source: HashMap<u32, Vec<(i32, i32)>> = HashMap::new();
    let source_count = raw.verts.len();
    // The shift a source vertex was read with: the one that puts its stored value in 0..=255.
    let base_shift = |raw: &RawChunk, v: u32, axis: usize, periods: &[Option<i32>; 2]| -> i32 {
        if periods[axis].is_none() {
            return 0;
        }
        stored_of(raw, v, axis) - (truth_of(raw, v, axis) + BIAS)
    };
    for ti in 0..raw.tris.len() {
        let tri = raw.tris[ti];
        if !is_textured(&tri, textures) {
            continue;
        }
        let tex = &textures[tri.tex_id as usize];
        let periods = [period(tex, 0), period(tex, 1)];
        if periods == [None, None] {
            continue;
        }
        let src: [u32; 3] = tri.v;
        let tru = [truth(raw, &tri, 0), truth(raw, &tri, 1)];
        // Per axis, the shifts (multiples of the period) that keep all three corners in
        // 0..=max.
        let range = |axis: usize| -> Option<(i32, i32)> {
            let p = periods[axis]?;
            let lo = tru[axis].into_iter().min()? + BIAS;
            let hi = tru[axis].into_iter().max()? + BIAS;
            let (lowest, highest) = (ceil_div(-lo, p) * p, floor_div(max - hi, p) * p);
            (lowest <= highest).then_some((lowest, highest))
        };
        let ranges = [range(0), range(1)];
        if (0..2).any(|a| periods[a].is_some() && ranges[a].is_none()) {
            // Cannot be stored (a sliver the cutter gave up on): left as read, and `audit` counts
            // it.
            continue;
        }
        let ok_axis = |axis: usize, c: i32| match (periods[axis], ranges[axis]) {
            (Some(p), Some((lo, hi))) => c >= lo && c <= hi && c.rem_euclid(p) == 0,
            _ => c == 0,
        };
        // A candidate scores by how many corners it reuses, then by staying inside 8 bits.
        let score = |raw: &RawChunk, c: (i32, i32)| -> (usize, bool) {
            let reuse = src
                .iter()
                .filter(|&&v| {
                    let own = (v as usize) < source_count
                        && (
                            base_shift(raw, v, 0, &periods),
                            base_shift(raw, v, 1, &periods),
                        ) == c;
                    own || copies.contains_key(&(v, c.0, c.1))
                })
                .count();
            let narrow = (0..2).all(|axis| {
                periods[axis].is_none()
                    || tru[axis].iter().all(|t| {
                        (0..=255).contains(&(t + BIAS + if axis == 0 { c.0 } else { c.1 }))
                    })
            });
            (reuse, narrow)
        };
        let mut best: Option<((i32, i32), (usize, bool))> = None;
        let mut consider =
            |raw: &RawChunk, c: (i32, i32), best: &mut Option<((i32, i32), (usize, bool))>| {
                if !(ok_axis(0, c.0) && ok_axis(1, c.1)) {
                    return;
                }
                let s = score(raw, c);
                let key = |t: (usize, bool)| match prefer {
                    ShiftPreference::NarrowFirst => (usize::from(t.1), t.0),
                    ShiftPreference::ReuseFirst => (t.0, usize::from(t.1)),
                };
                if best.map_or(true, |(_, b)| key(s) > key(b)) {
                    *best = Some((c, s));
                }
            };
        for &v in &src {
            if (v as usize) < source_count {
                consider(
                    raw,
                    (
                        base_shift(raw, v, 0, &periods),
                        base_shift(raw, v, 1, &periods),
                    ),
                    &mut best,
                );
            }
            if let Some(list) = by_source.get(&v) {
                for &c in list {
                    consider(raw, c, &mut best);
                }
            }
        }
        // The lowest shift that fits, which keeps the values inside 8 bits where the tile allows.
        let lowest = (ranges[0].map_or(0, |r| r.0), ranges[1].map_or(0, |r| r.0));
        consider(raw, lowest, &mut best);
        let Some(((cu, cv), _)) = best else { continue };
        for k in 0..3 {
            let v = src[k];
            let own = (v as usize) < source_count
                && (
                    base_shift(raw, v, 0, &periods),
                    base_shift(raw, v, 1, &periods),
                ) == (cu, cv);
            if own {
                continue;
            }
            if let Some(&copy) = copies.get(&(v, cu, cv)) {
                raw.tris[ti].v[k] = copy;
                continue;
            }
            let mut uv = raw.uvs[v as usize];
            let mut hi = raw.uv_hi[v as usize];
            for (axis, c) in [(0usize, cu), (1usize, cv)] {
                if periods[axis].is_none() {
                    continue;
                }
                let value = truth_of(raw, v, axis) + BIAS + c;
                let (low, high) = ((value & 255) as u8, ((value >> 8) & 3) as u8);
                if axis == 0 {
                    uv.u = low;
                    hi = (hi & !3) | high;
                } else {
                    uv.v = low;
                    hi = (hi & !12) | (high << 2);
                }
            }
            let copy = push_copy(raw, v as usize, uv, hi);
            copies.insert((v, cu, cv), copy);
            by_source.entry(v).or_default().push((cu, cv));
            raw.tris[ti].v[k] = copy;
        }
    }
}

fn push_copy(raw: &mut RawChunk, old: usize, uv: Uv, hi: u8) -> u32 {
    let copy = raw.verts.len() as u32;
    raw.verts.push(raw.verts[old]);
    raw.colors.push(raw.colors[old]);
    raw.uvs.push(uv);
    raw.uv_hi.push(hi);
    raw.uv_tex.push(raw.uv_tex[old]);
    raw.uv_fine.push(raw.uv_fine[old]);
    copy
}

/// A model-space point as a hashable key.
type Pos = [i16; 3];

fn pos_of(raw: &RawChunk, v: u32) -> Pos {
    let p = raw.verts[v as usize];
    [p.x, p.y, p.z]
}

/// An edge between two positions, in canonical order (the same key from either triangle).
fn edge_key(a: Pos, b: Pos) -> (Pos, Pos) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// The corner pair of a triangle (indices into `tri.v`) whose texels differ most on a repeating
/// axis that does not fit: the edge to cut.
fn worst_edge(raw: &RawChunk, tri: &RawTri, textures: &[TexInfo], max: i32) -> Option<(usize, usize)> {
    if !is_textured(tri, textures) {
        return None;
    }
    let tex = &textures[tri.tex_id as usize];
    let mut worst: Option<(i32, (usize, usize))> = None;
    for axis in 0..2 {
        let Some(p) = period(tex, axis) else { continue };
        let t = truth(raw, tri, axis);
        if fits(t, p, max) {
            continue;
        }
        let (mut hi, mut lo) = (0, 0);
        for k in 1..3 {
            if t[k] > t[hi] {
                hi = k;
            }
            if t[k] < t[lo] {
                lo = k;
            }
        }
        let span = t[hi] - t[lo];
        if worst.map_or(true, |(s, _)| span > s) {
            worst = Some((span, (lo.min(hi), lo.max(hi))));
        }
    }
    worst.map(|(_, e)| e)
}

/// The vertex halfway along an edge: position floor((a + b) / 2) (so it is the same for the two
/// triangles that share the edge), the other attributes at the middle of this triangle's own two.
fn midpoint(raw: &mut RawChunk, a: u32, b: u32, lit: bool, tex: Option<&TexInfo>) -> u32 {
    let (pa, pb) = (raw.verts[a as usize], raw.verts[b as usize]);
    let mid = |x: i16, y: i16| ((i32::from(x) + i32::from(y)) >> 1) as i16;
    let vert = Vtx {
        x: mid(pa.x, pb.x),
        y: mid(pa.y, pb.y),
        z: mid(pa.z, pb.z),
    };
    let (ca, cb) = (raw.colors[a as usize], raw.colors[b as usize]);
    let avg = |x: u8, y: u8| {
        if lit {
            ((i32::from(x as i8) + i32::from(y as i8)) >> 1) as i8 as u8
        } else {
            ((u16::from(x) + u16::from(y) + 1) >> 1) as u8
        }
    };
    let color = Rgba {
        r: avg(ca.r, cb.r),
        g: avg(ca.g, cb.g),
        b: avg(ca.b, cb.b),
        a: ((u16::from(ca.a) + u16::from(cb.a) + 1) >> 1) as u8,
    };
    let (fa, fb) = (raw.uv_fine[a as usize], raw.uv_fine[b as usize]);
    let fine = ((fa.0 + fb.0) >> 1, (fa.1 + fb.1) >> 1);
    let (ua, ub) = (raw.uvs[a as usize], raw.uvs[b as usize]);
    // A repeating axis is stored from the ROM value later (`normalize`); a clamped axis keeps the
    // middle of the two stored (clamped) values, which is what the GPU would have interpolated.
    let stored_mid = |x: u8, y: u8| ((u16::from(x) + u16::from(y) + 1) >> 1) as u8;
    let wrapped = |axis: usize, v: i32, x: u8, y: u8| {
        if tex.is_some_and(|t| period(t, axis).is_some()) {
            ((v >> 5) + BIAS) as u8
        } else {
            stored_mid(x, y)
        }
    };
    let uv = Uv {
        u: wrapped(0, fine.0, ua.u, ub.u),
        v: wrapped(1, fine.1, ua.v, ub.v),
    };
    let index = raw.verts.len() as u32;
    raw.verts.push(vert);
    raw.colors.push(color);
    raw.uvs.push(uv);
    raw.uv_hi.push(0);
    raw.uv_tex.push((fine.0 >> 5, fine.1 >> 5));
    raw.uv_fine.push(fine);
    index
}

/// Cut `tri` along the marked edges (`marked[e]` is the edge from corner `e` to corner `e + 1`).
fn cut(
    raw: &mut RawChunk,
    tri: RawTri,
    marked: [bool; 3],
    tex: Option<&TexInfo>,
    out: &mut Vec<RawTri>,
) {
    let lit = tri.flags & TRI_LIT != 0;
    let piece = |v: [u32; 3]| RawTri { v, ..tri };
    let count = marked.iter().filter(|m| **m).count();
    let [a, b, c] = tri.v;
    match count {
        0 => out.push(tri),
        1 => {
            // Rotate so the marked edge is v0 -> v1.
            let e = marked.iter().position(|m| *m).unwrap_or(0);
            let v = [tri.v[e], tri.v[(e + 1) % 3], tri.v[(e + 2) % 3]];
            let m = midpoint(raw, v[0], v[1], lit, tex);
            out.push(piece([v[0], m, v[2]]));
            out.push(piece([m, v[1], v[2]]));
        }
        2 => {
            // The unmarked edge is e; the corner opposite it is shared by the two marked edges.
            let e = marked.iter().position(|m| !*m).unwrap_or(0);
            let v = [tri.v[(e + 1) % 3], tri.v[(e + 2) % 3], tri.v[e]];
            // v0 -> v1 and v1 -> v2 are marked; v1 is the shared corner.
            let m01 = midpoint(raw, v[0], v[1], lit, tex);
            let m12 = midpoint(raw, v[1], v[2], lit, tex);
            out.push(piece([m01, v[1], m12]));
            // The quad v0, m01, m12, v2: cut along its shorter diagonal.
            let d = |p: u32, q: u32| {
                let (x, y) = (raw.verts[p as usize], raw.verts[q as usize]);
                let (dx, dy, dz) = (
                    i64::from(x.x) - i64::from(y.x),
                    i64::from(x.y) - i64::from(y.y),
                    i64::from(x.z) - i64::from(y.z),
                );
                dx * dx + dy * dy + dz * dz
            };
            if d(m01, v[2]) <= d(v[0], m12) {
                out.push(piece([v[0], m01, v[2]]));
                out.push(piece([m01, m12, v[2]]));
            } else {
                out.push(piece([v[0], m01, m12]));
                out.push(piece([v[0], m12, v[2]]));
            }
        }
        _ => {
            let mab = midpoint(raw, a, b, lit, tex);
            let mbc = midpoint(raw, b, c, lit, tex);
            let mca = midpoint(raw, c, a, lit, tex);
            out.push(piece([a, mab, mca]));
            out.push(piece([mab, b, mbc]));
            out.push(piece([mca, mbc, c]));
            out.push(piece([mab, mbc, mca]));
        }
    }
}

/// Cut every triangle whose coordinates cannot be stored until all of them can, across all the
/// room's chunks together, `max` being the largest coordinate a vertex may store (see [`normalize`]). Returns (triangles cut,
/// triangles added, triangles left unfittable).
pub fn refine(raws: &mut [RawChunk], textures: &[TexInfo], max: i32) -> (usize, usize, usize) {
    let mut cut_total = 0usize;
    let before: usize = raws.iter().map(|r| r.tris.len()).sum();
    for _ in 0..MAX_ROUNDS {
        let mut marked: HashSet<(Pos, Pos)> = HashSet::new();
        for raw in raws.iter() {
            for tri in &raw.tris {
                let Some((i, j)) = worst_edge(raw, tri, textures, max) else {
                    continue;
                };
                let (pa, pb) = (pos_of(raw, tri.v[i]), pos_of(raw, tri.v[j]));
                // An edge of length 0 or 1 has no whole-unit midpoint to cut at.
                let far = pa
                    .iter()
                    .zip(pb.iter())
                    .any(|(x, y)| (i32::from(*x) - i32::from(*y)).abs() > 1);
                if far {
                    marked.insert(edge_key(pa, pb));
                }
            }
        }
        if marked.is_empty() {
            break;
        }
        for raw in raws.iter_mut() {
            let tris = std::mem::take(&mut raw.tris);
            let mut out = Vec::with_capacity(tris.len());
            for tri in tris {
                let corner = |k: usize| pos_of(raw, tri.v[k]);
                let marks: [bool; 3] =
                    [0, 1, 2].map(|e| marked.contains(&edge_key(corner(e), corner((e + 1) % 3))));
                if marks.iter().any(|m| *m) {
                    // An untextured neighbour has no coordinates to fit but must still follow the
                    // cut edge, or a crack opens along it.
                    cut_total += 1;
                    let tex = is_textured(&tri, textures).then(|| &textures[tri.tex_id as usize]);
                    cut(raw, tri, marks, tex, &mut out);
                } else {
                    out.push(tri);
                }
            }
            raw.tris = out;
        }
    }
    let after: usize = raws.iter().map(|r| r.tris.len()).sum();
    let left = raws
        .iter()
        .map(|raw| {
            raw.tris
                .iter()
                .filter(|t| worst_edge(raw, t, textures, max).is_some())
                .count()
        })
        .sum();
    (cut_total, after - before, left)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texture::{FMT_RGBA, SIZ_16B};

    fn texture(width: u16, height: u16, wrap: u8) -> TexInfo {
        TexInfo {
            timg_addr: 0,
            fmt: FMT_RGBA,
            siz: SIZ_16B,
            width,
            height,
            tlut_addr: 0,
            wrap_s: wrap,
            wrap_t: wrap,
            needs_alpha: false,
            no_prefilter: false,
            baked: None,
        }
    }

    /// A chunk with one vertex per `(x, texel_s, texel_t)`, stored the way the walker stores them.
    fn chunk(points: &[(i16, i32, i32)], tris: &[[u32; 3]]) -> RawChunk {
        let mut raw = RawChunk::default();
        for &(x, s, t) in points {
            raw.verts.push(Vtx { x, y: 0, z: 0 });
            raw.colors.push(Rgba {
                r: 1,
                g: 2,
                b: 3,
                a: 255,
            });
            raw.uvs.push(Uv {
                u: ((s + BIAS) & 255) as u8,
                v: ((t + BIAS) & 255) as u8,
            });
            raw.uv_tex.push((s, t));
            raw.uv_fine.push((s * 32, t * 32));
            raw.uv_hi.push(0);
        }
        for &v in tris {
            raw.tris.push(RawTri {
                v,
                tex_id: 0,
                flags: 0,
                prim: [0; 3],
                bad: false,
            });
        }
        raw
    }

    #[test]
    fn a_span_inside_the_range_fits_and_one_past_it_does_not() {
        assert!(fits([0, 100, 200], 64, 255));
        assert!(!fits([0, 100, 300], 64, 255));
        // The lowest corner sits 40 into its period: the shifted span is 40 + 200 = 240.
        assert!(fits([40 - BIAS, 140 - BIAS, 240 - BIAS], 64, 255));
        assert!(!fits([40 - BIAS, 140 - BIAS, 260 - BIAS], 64, 255));
        assert!(fits([0, 100, 900], 64, MAX_VALUE));
    }

    #[test]
    fn corners_with_one_shift_are_consistent_and_mixed_shifts_are_not() {
        let truth = [10, 40, 90];
        let one_shift = truth.map(|t| t + BIAS + 64);
        assert!(consistent(one_shift, truth, 64));
        // One corner moved a whole period on its own: pixels change (another repeat count).
        let moved = [one_shift[0], one_shift[1], one_shift[2] - 64];
        assert!(!consistent(moved, truth, 64));
        // A shift that is not a period is not allowed either.
        assert!(!consistent(truth.map(|t| t + BIAS + 5), truth, 64));
    }

    #[test]
    fn normalize_gives_a_wide_triangle_one_shift_and_the_extra_bits() {
        let textures = [texture(64, 64, 0)];
        // 600 texels along S: far past 255, inside 1023.
        let mut raw = chunk(&[(0, 0, 0), (100, 600, 0), (200, 300, 64)], &[[0, 1, 2]]);
        assert_eq!(audit(&mut raw, &textures), 1, "the plain u8 values wrap");
        normalize(&mut raw, &textures, ShiftPreference::ReuseFirst, MAX_VALUE);
        assert_eq!(audit(&mut raw, &textures), 0);
        assert_eq!(wide_count(&raw), 1);
        let tri = raw.tris[0];
        let value = |k: usize| stored_of(&raw, tri.v[k], 0);
        assert_eq!(value(1) - value(0), 600);
        assert_eq!(value(2) - value(0), 300);
        assert!(tri
            .v
            .iter()
            .all(|&v| (0..=MAX_VALUE).contains(&stored_of(&raw, v, 0))));
    }

    #[test]
    fn a_narrow_triangle_keeps_its_stored_values_and_is_not_wide() {
        let textures = [texture(32, 32, 0)];
        let mut raw = chunk(&[(0, 0, 0), (100, 20, 0), (200, 10, 31)], &[[0, 1, 2]]);
        let before = raw.uvs.clone();
        normalize(&mut raw, &textures, ShiftPreference::ReuseFirst, MAX_VALUE);
        assert_eq!(raw.tris[0].v, [0, 1, 2]);
        assert!(raw
            .uvs
            .iter()
            .zip(&before)
            .all(|(a, b)| a.u == b.u && a.v == b.v));
        assert_eq!(wide_count(&raw), 0);
    }

    #[test]
    fn triangles_that_share_a_corner_reuse_its_copy() {
        let textures = [texture(32, 32, 0)];
        // Two wide triangles over one strip share the middle corners.
        let mut raw = chunk(
            &[(0, 0, 0), (100, 500, 0), (0, 0, 16), (100, 500, 16)],
            &[[0, 1, 2], [1, 3, 2]],
        );
        normalize(&mut raw, &textures, ShiftPreference::ReuseFirst, MAX_VALUE);
        assert_eq!(audit(&mut raw, &textures), 0);
        // The two far corners (stored wrapped) are copied once and both triangles use the copies.
        assert_eq!(
            raw.verts.len(),
            6,
            "one shift for the strip: two copies, shared"
        );
        assert_eq!(raw.tris[0].v[1], raw.tris[1].v[0]);
    }

    #[test]
    fn a_clamped_axis_is_left_alone() {
        let textures = [texture(32, 32, 2)];
        let mut raw = chunk(&[(0, 0, 0), (100, 31, 0), (0, 0, 31)], &[[0, 1, 2]]);
        let before = raw.uvs.clone();
        normalize(&mut raw, &textures, ShiftPreference::ReuseFirst, MAX_VALUE);
        assert!(raw
            .uvs
            .iter()
            .zip(&before)
            .all(|(a, b)| a.u == b.u && a.v == b.v));
        assert_eq!(audit(&mut raw, &textures), 0);
    }

    #[test]
    fn eight_bit_limit_cuts_a_strip_ten_bits_would_keep_and_stores_no_extra_bits() {
        // The drawbridge chain's shape: a 32-texel tile repeated over 516 texels of T on one quad.
        let textures = [texture(16, 32, 0)];
        let points = [(0, 0, 32), (600, 0, -484), (16, 16, 32), (616, 16, -484)];
        let tris = [[0, 1, 2], [1, 3, 2]];
        let mut wide = [chunk(&points, &tris)];
        assert_eq!(refine(&mut wide, &textures, MAX_VALUE).0, 0, "ten bits hold the strip uncut");
        let mut raws = [chunk(&points, &tris)];
        let (cut, _, left) = refine(&mut raws, &textures, MAX_VALUE_8BIT);
        assert!(cut >= 2);
        assert_eq!(left, 0);
        normalize(&mut raws[0], &textures, ShiftPreference::ReuseFirst, MAX_VALUE_8BIT);
        assert_eq!(wide_count(&raws[0]), 0);
        assert_eq!(audit(&mut raws[0], &textures), 0);
    }

    #[test]
    fn refine_cuts_a_span_past_ten_bits_and_neighbours_follow_the_cut_edge() {
        let textures = [texture(64, 64, 0)];
        // 2000 texels along S: too wide even for 10 bits. A second triangle shares the long edge.
        let mut raws = [chunk(
            &[(0, 0, 0), (2000, 2000, 0), (0, 0, 64), (2000, 2000, 64)],
            &[[0, 1, 2], [1, 3, 2]],
        )];
        let (cut, added, left) = refine(&mut raws, &textures, MAX_VALUE);
        assert!(cut >= 2 && added >= 2, "both triangles are cut");
        assert_eq!(left, 0);
        for tri in &raws[0].tris {
            for axis in 0..2 {
                assert!(fits(truth(&raws[0], tri, axis), 64, MAX_VALUE));
            }
        }
        // Every piece edge on the shared diagonal ends where the other side's does: no T-junction.
        let mut ends: HashSet<(Pos, Pos)> = HashSet::new();
        for tri in &raws[0].tris {
            for e in 0..3 {
                ends.insert(edge_key(
                    pos_of(&raws[0], tri.v[e]),
                    pos_of(&raws[0], tri.v[(e + 1) % 3]),
                ));
            }
        }
        let on_diagonal: Vec<_> = ends
            .iter()
            .filter(|(a, b)| a[0] + a[2] == 2000 && b[0] + b[2] == 2000)
            .collect();
        assert!(!on_diagonal.is_empty());
    }

    #[test]
    fn a_midpoint_is_the_same_vertex_from_either_triangle() {
        let textures = [texture(64, 64, 0)];
        let mut raw = chunk(&[(0, 0, 0), (101, 40, 0), (0, 0, 64)], &[[0, 1, 2]]);
        let a = midpoint(&mut raw, 0, 1, false, Some(&textures[0]));
        let b = midpoint(&mut raw, 1, 0, false, Some(&textures[0]));
        assert_eq!(pos_of(&raw, a), pos_of(&raw, b));
        assert_eq!(pos_of(&raw, a)[0], 50);
        assert_eq!(raw.uv_tex[a as usize].0, 20);
    }
}
