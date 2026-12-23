//! Bringing a wide triangle's texture coordinates back into the GPU's 8 bits.
//!
//! The cook stores a coordinate as `u8 + 256 * bits` (see `prm::Pos::pad`), so a triangle can span
//! up to 1023 texels, but a GPU primitive carries 8-bit U and V and interpolates them without wrap.
//! Two things get a triangle there: the mip level (the level's texel is the coordinate shifted down
//! by the level) and ONE shift of every corner by whole periods of the texture window, which
//! repeats the tile and so changes no pixel. [`words`] applies both and says whether the result
//! fits; a triangle that does not is cut again by the caller, along the edge [`split_mask`] names.

/// The texel period of a texture window axis: GP0(E2) masks in units of 8 texels, a clear mask
/// meaning no window (256).
#[inline]
pub const fn window_period(mask: u32) -> i32 {
    256 - 8 * (mask & 31) as i32
}

/// The packed U | V << 8 words of a triangle's three corners at mip level `lod`, and whether they
/// fit 8 bits.
///
/// `window` is the slot's GP0(E2) word (X mask in bits 0..4, Y mask in bits 5..9) and `t` the true
/// texel coordinates (with the extra bits, never negative). After the shift the smallest corner is
/// inside the first period, so the largest is at most `min mod period + span`; a triangle with a
/// larger span is returned clamped and not fitting.
#[inline(never)]
pub fn words(window: u32, lod: u8, t: &[(i32, i32); 3]) -> ([u32; 3], bool) {
    // After the shift the smallest corner is `lo & (period - 1)` (never negative; a tile window's
    // period is a power of two, so a mask, not a divide) and every other corner is above it, so no
    // clamp from below is needed. A value past 255 only happens when the triangle does not fit:
    // the words are then clamped (the best effort at the coarsest level there is).
    let (pu, pv) = (window_period(window) - 1, window_period(window >> 5) - 1);
    let (ua, ub, uc) = (t[0].0 >> lod, t[1].0 >> lod, t[2].0 >> lod);
    let (va, vb, vc) = (t[0].1 >> lod, t[1].1 >> lod, t[2].1 >> lod);
    let lu = ua.min(ub).min(uc);
    let lv = va.min(vb).min(vc);
    let (su, sv) = ((lu & pu) - lu, (lv & pv) - lv);
    let (u0, u1, u2) = (ua + su, ub + su, uc + su);
    let (v0, v1, v2) = (va + sv, vb + sv, vc + sv);
    let fits = (u0 | u1 | u2 | v0 | v1 | v2) < 256;
    let word = |u: i32, v: i32| u.min(255) as u32 | ((v.min(255) as u32) << 8);
    ([word(u0, v0), word(u1, v1), word(u2, v2)], fits)
}

/// [`words`] for a triangle that fits, `None` for one that does not. `t`: each corner's true texels as U | V << 16, both below
/// 0x8000, so one operation serves U and V.
#[inline(always)]
pub fn fit(window: u32, lod: u8, t: [u32; 3]) -> Option<[u32; 3]> {
    const TOP: u32 = 0x8000_8000;
    let keep = (0xFFFF >> lod) * 0x1_0001;
    let [a, b, c] = t.map(|t| t >> lod & keep);
    let least = |x: u32, y: u32| {
        // 0x7FFF in each half where `x` is not below `y`.
        let above = ((x | TOP) - y) & TOP;
        let mask = above - (above >> 15);
        y & mask | x & !mask
    };
    // Whole periods below the smallest corner.
    let period = ((window & 31) << 3 | (window >> 5 & 31) << 19) ^ 0x00FF_00FF;
    let shift = least(least(a, b), c) & !period;
    let (a, b, c) = (a - shift, b - shift, c - shift);
    if (a | b | c) & 0xFF00_FF00 != 0 {
        return None;
    }
    Some([a, b, c].map(|t| (t | t >> 8) & 0xFFFF))
}

/// The edge of a triangle to cut when its coordinates do not fit: the one whose texel coordinates
/// differ most (mask bit 1 = a-b, 2 = b-c, 4 = c-a, as for the warp splits).
#[inline]
pub fn split_mask(t: &[(i32, i32); 3]) -> u8 {
    let d = |p: (i32, i32), q: (i32, i32)| (p.0 - q.0).abs().max((p.1 - q.1).abs());
    let (ab, bc, ca) = (d(t[0], t[1]), d(t[1], t[2]), d(t[2], t[0]));
    if ab >= bc && ab >= ca {
        1
    } else if bc >= ca {
        2
    } else {
        4
    }
}

/// Where to draw the vertex that cuts the screen edge `a`-`b` of a wide triangle whose third corner is `c`: on the edge, rounded away
/// from `c`. The neighbour across the edge may be drawn whole; the vertex as projected (`m`, a rounded model position) can lie inside the
/// edge, and the gap between shows as a dashed line. `shared` (a blended surface, where an overlap shows as well) rounds one way for both
/// sides. `a` and `b` in the same order for both. Coordinates within 1023 pixels of the screen; any others leave `m`.
#[inline]
#[optimize(size)]
pub fn on_edge(a: (i32, i32), b: (i32, i32), c: (i32, i32), m: (i32, i32), shared: bool) -> (i32, i32) {
    let near = |v: i32| (v + 1023) as u32 <= 2046;
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    if ![a.0, a.1, b.0, b.1, c.0, c.1].into_iter().all(near) || dx | dy == 0 {
        return m;
    }
    let inside = dx * (c.1 - a.1) - dy * (c.0 - a.0);
    // Along the longer axis the vertex stays where it is; `up`: the outside is towards larger values of the other.
    let steep = dy.abs() > dx.abs();
    let (along, from, span, rise, start, up) = if steep {
        (m.1, a.1, dy, dx, a.0, (inside > 0) == (dy > 0))
    } else {
        (m.0, a.0, dx, dy, a.1, (inside > 0) != (dx > 0))
    };
    let (num, span) = if span < 0 { ((from - along) * rise, -span) } else { ((along - from) * rise, span) };
    let low = start + num.div_euclid(span);
    let across = if up && !shared && (low - start) * span != num { low + 1 } else { low };
    if steep { (across, along) } else { (along, across) }
}

/// [`on_edge`] without its divide, for a vertex a few pixels from the edge and coordinates within 1023 pixels of the screen: the
/// distance to the edge along the shorter axis is the cross product over the longer side, so it takes a subtraction a pixel.
#[inline(always)]
pub fn near_edge(a: (i32, i32), b: (i32, i32), c: (i32, i32), m: (i32, i32), shared: bool) -> (i32, i32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let off = dx * (m.1 - a.1) - dy * (m.0 - a.0);
    if off == 0 {
        return m;
    }
    // Along the longer axis the vertex stays where it is. `above / long` is how far it lies above the edge on the other.
    let steep = dy.abs() > dx.abs();
    let (mut long, mut above) = if steep { (dy, -off) } else { (dx, off) };
    let mut up = false;
    if !shared {
        // Towards larger values lies the outside.
        let inside = dx * (c.1 - a.1) - dy * (c.0 - a.0);
        up = (inside > 0) == ((long > 0) == steep);
    }
    if long < 0 {
        (long, above) = (-long, -above);
    }
    // Onto the edge, rounded up to the outside or down.
    let least = if up { 0 } else { 1 - long };
    let mut step = 0;
    while above < least {
        above += long;
        step += 1;
    }
    while above >= least + long {
        above -= long;
        step -= 1;
    }
    if steep { (m.0 + step, m.1) } else { (m.0, m.1 + step) }
}

/// [`near_edge`] of the point halfway along the edge (rounded down, coordinates not negative), without a multiply. `left` is whether the
/// triangle's cross product (b - a) x (c - a) is above 0.
#[inline(always)]
pub fn half_edge(a: (i32, i32), b: (i32, i32), left: bool) -> (i32, i32) {
    let (sx, sy) = (a.0 + b.0, a.1 + b.1);
    let (x, y) = (sx >> 1, sy >> 1);
    if (sx | sy) & 1 == 0 {
        return (x, y);
    }
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let steep = dy.abs() > dx.abs();
    let (long, short, half_long, half_short) = if steep { (dy, dx, sy & 1, sx & 1) } else { (dx, dy, sx & 1, sy & 1) };
    let up = left == ((long > 0) == steep);
    let falls = (long ^ short) < 0;
    // The edge passes half a pixel, less half its slope if the long axis was rounded, from the vertex.
    let step = if half_long == 0 {
        up as i32
    } else if half_short == 0 {
        if short == 0 || falls != up { 0 } else if up { 1 } else { -1 }
    } else if long.abs() == short.abs() {
        falls as i32
    } else {
        up as i32
    };
    if steep { (x + step, y) } else { (x, y + step) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_gives_the_words_of_every_triangle_that_fits() {
        let mut seed = 7u32;
        let mut next = |n: u32| { seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345); (seed >> 8) % n };
        let mut fitted = 0;
        for i in 0..400_000 {
            // Every tile window (a power of two of texels), and spans from a few texels to the widest there are.
            let mask = |k: u32| [0, 16, 24, 28, 30, 31][k as usize];
            let window = mask(next(6)) | mask(next(6)) << 5;
            let (lod, span) = (next(4) as u8, [40, 300, 1100, 4096][i % 4]);
            let (u, v) = (next(4096 - span + 1), next(4096 - span + 1));
            let t = [0; 3].map(|_| (u + next(span), v + next(span)));
            let (words, fits) = words(window, lod, &t.map(|(u, v)| (u as i32, v as i32)));
            fitted += fits as u32;
            assert_eq!(fit(window, lod, t.map(|(u, v)| u | v << 16)), fits.then_some(words), "{window:#x} {lod} {t:?}");
        }
        assert!((100_000..300_000).contains(&fitted), "{fitted}");
    }

    /// Every edge of 0 to 12 pixels each way, from an even and an odd corner, with the triangle on either side.
    #[test]
    fn halving_an_edge_puts_the_vertex_where_near_edge_does() {
        for a in [(20, 20), (21, 20), (20, 21), (21, 21)] {
            for (dx, dy) in (-12..=12).flat_map(|x| (-12..=12).map(move |y| (x, y))) {
                let b = (a.0 + dx, a.1 + dy);
                let m = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
                if (dx, dy) == (0, 0) { continue; }
                for c in [(a.0 - 40 * dy, a.1 + 40 * dx), (a.0 + 40 * dy, a.1 - 40 * dx)] {
                    let left = dx * (c.1 - a.1) - dy * (c.0 - a.0) > 0;
                    assert_eq!(half_edge(a, b, left), near_edge(a, b, c, m, false), "{a:?} {b:?} {left}");
                }
            }
        }
    }

    /// The cut vertex never lies inside the edge and is less than a pixel off it; blended, both sides draw it at one place.
    #[test]
    fn a_cut_vertex_lies_on_its_edge_or_just_outside() {
        let mut seed = 1u32;
        let mut next = |n: i32| { seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345); ((seed >> 8) % (2 * n as u32 + 1)) as i32 - n };
        for _ in 0..200_000 {
            let (a, b, c) = ((next(340), next(340)), (next(340), next(340)), (next(340), next(340)));
            let side = |p: (i32, i32)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
            if side(c) == 0 { continue }
            let m = ((a.0 + b.0) / 2 + next(3), (a.1 + b.1) / 2 + next(3));
            let place = |c, shared| on_edge(a, b, c, m, shared);
            for shared in [false, true] {
                assert_eq!(near_edge(a, b, c, m, shared), place(c, shared), "{a:?} {b:?} {c:?} {m:?}");
                assert_eq!(near_edge(b, a, c, m, shared), place(c, shared), "{a:?} {b:?} {c:?} {m:?}");
            }
            let p = place(c, false);
            assert!(side(p) * side(c).signum() <= 0, "{a:?} {b:?} {c:?} {p:?}");
            let other = (a.0 + b.0 - c.0, a.1 + b.1 - c.1);
            let reach = (b.0 - a.0).abs().max((b.1 - a.1).abs());
            for q in [p, place(other, false), place(c, true)] {
                assert!(side(q).abs() < reach, "{a:?} {b:?} {q:?}");
                assert!((q.0 - m.0).abs() <= 7 && (q.1 - m.1).abs() <= 7);
            }
            assert_eq!(place(c, true), place(other, true));
        }
    }
}
