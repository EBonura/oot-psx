//! Shared cook-time color arithmetic. The terrain blend keeps its established
//! jittered 2x2 sampling, bilinear upscale and every rounding step.

pub fn multiply_pixel(mut pixel: [u8; 4], factor: [u8; 3]) -> [u8; 4] {
    for c in 0..3 {
        pixel[c] = (pixel[c] as u16 * factor[c] as u16 / 255) as u8;
    }
    pixel
}
pub fn multiply_rgb(pixels: &mut [[u8; 4]], factor: [u8; 3]) {
    for pixel in pixels {
        *pixel = multiply_pixel(*pixel, factor);
    }
}

/// Bake an opaque two-texture ENV-alpha composite on the first tile's grid.
/// Mapping inputs are already reduced from the caller's complete sampler state.
pub fn terrain_blend(
    s0: &[[u8; 4]],
    s1: &[[u8; 4]],
    size0: (usize, usize),
    size1: (usize, usize),
    scale_s: f64,
    scale_t: f64,
    upscale: (usize, usize),
    a: u32,
) -> Vec<[u8; 4]> {
    let (ks, kt) = upscale;
    let (w0, h0) = size0;
    let (wb, hb) = (w0 << ks, h0 << kt);
    let (w1, h1) = size1;
    // Bake texel -> tile-1 texels, at the (possibly upscaled) bake grid.
    let bs = scale_s / (1 << ks) as f64;
    let bt = scale_t / (1 << kt) as f64;
    let sample1 = |i: usize, j: usize| -> [u32; 3] {
        // Bake texel (i, j)'s footprint in tile-1 texel space, sampled 2x2
        // at a position jittered within the footprint by a fixed hash of
        // (i, j) (see above); nearest texel when tile 1 is the coarser one.
        let hash = (i as u32).wrapping_mul(0x9E37_79B1) ^ (j as u32).wrapping_mul(0x85EB_CA77);
        let hash = hash ^ (hash >> 15);
        let fu = (hash & 0xFFFF) as f64 / 65536.0;
        let fv = ((hash >> 16) & 0xFFFF) as f64 / 65536.0;
        let (us, vs) = (i as f64 * bs, j as f64 * bt);
        let u0 = (us + fu * bs.max(1.0)).floor() as i64;
        let v0 = (vs + fv * bt.max(1.0)).floor() as i64;
        let n = if bs >= 2.0 && bt >= 2.0 { 2i64 } else { 1 };
        let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
        for v in v0..v0 + n {
            for u in u0..u0 + n {
                let c =
                    s1[v.rem_euclid(h1 as i64) as usize * w1 + u.rem_euclid(w1 as i64) as usize];
                r += c[0] as u32;
                g += c[1] as u32;
                b += c[2] as u32;
            }
        }
        let k = (n * n) as u32;
        [(r + k / 2) / k, (g + k / 2) / k, (b + k / 2) / k]
    };
    // Tile 0 on the bake grid: bilinear (the RDP's magnification filter) when
    // upscaled, exact texels otherwise. Wrap on both axes (the blend terrain
    // tiles); texel centres at +0.5.
    let sample0 = |i: usize, j: usize| -> [u32; 3] {
        if ks == 0 && kt == 0 {
            let c = s0[j * w0 + i];
            return [c[0] as u32, c[1] as u32, c[2] as u32];
        }
        let fx = (i as f64 + 0.5) / (1 << ks) as f64 - 0.5;
        let fy = (j as f64 + 0.5) / (1 << kt) as f64 - 0.5;
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let px = |x: f64, y: f64| {
            s0[(y as i64).rem_euclid(h0 as i64) as usize * w0
                + (x as i64).rem_euclid(w0 as i64) as usize]
        };
        let (p00, p10, p01, p11) = (
            px(x0, y0),
            px(x0 + 1.0, y0),
            px(x0, y0 + 1.0),
            px(x0 + 1.0, y0 + 1.0),
        );
        let mut out = [0u32; 3];
        for k in 0..3 {
            let top = p00[k] as f64 * (1.0 - tx) + p10[k] as f64 * tx;
            let bot = p01[k] as f64 * (1.0 - tx) + p11[k] as f64 * tx;
            out[k] = (top * (1.0 - ty) + bot * ty).round() as u32;
        }
        out
    };
    let lerp = |x0: u32, x1: u32| -> u8 { ((x0 * (255 - a) + x1 * a + 127) / 255) as u8 };
    let mut baked: Vec<[u8; 4]> = Vec::with_capacity(wb * hb);
    for j in 0..hb {
        for i in 0..wb {
            let c0 = sample0(i, j);
            let c1 = sample1(i, j);
            // The blend's alpha cycle is `(0-0)*0 + 1`: opaque.
            baked.push([
                lerp(c0[0], c1[0]),
                lerp(c0[1], c1[1]),
                lerp(c0[2], c1[2]),
                255,
            ]);
        }
    }
    baked
}

#[cfg(test)]
mod tests {
    use super::*;
    // Frozen 8e908c24 terrain loop, retained independently of the shared helper.
    fn legacy(
        s0: &[[u8; 4]],
        s1: &[[u8; 4]],
        size0: (usize, usize),
        size1: (usize, usize),
        scale_s: f64,
        scale_t: f64,
        upscale: (usize, usize),
        a: u32,
    ) -> Vec<[u8; 4]> {
        let (ks, kt) = upscale;
        let (w0, h0) = size0;
        let (wb, hb) = (w0 << ks, h0 << kt);
        let (w1, h1) = size1;
        // Bake texel -> tile-1 texels, at the (possibly upscaled) bake grid.
        let bs = scale_s / (1 << ks) as f64;
        let bt = scale_t / (1 << kt) as f64;
        let sample1 = |i: usize, j: usize| -> [u32; 3] {
            // Bake texel (i, j)'s footprint in tile-1 texel space, sampled 2x2
            // at a position jittered within the footprint by a fixed hash of
            // (i, j) (see above); nearest texel when tile 1 is the coarser one.
            let hash = (i as u32).wrapping_mul(0x9E37_79B1) ^ (j as u32).wrapping_mul(0x85EB_CA77);
            let hash = hash ^ (hash >> 15);
            let fu = (hash & 0xFFFF) as f64 / 65536.0;
            let fv = ((hash >> 16) & 0xFFFF) as f64 / 65536.0;
            let (us, vs) = (i as f64 * bs, j as f64 * bt);
            let u0 = (us + fu * bs.max(1.0)).floor() as i64;
            let v0 = (vs + fv * bt.max(1.0)).floor() as i64;
            let n = if bs >= 2.0 && bt >= 2.0 { 2i64 } else { 1 };
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            for v in v0..v0 + n {
                for u in u0..u0 + n {
                    let c = s1
                        [v.rem_euclid(h1 as i64) as usize * w1 + u.rem_euclid(w1 as i64) as usize];
                    r += c[0] as u32;
                    g += c[1] as u32;
                    b += c[2] as u32;
                }
            }
            let k = (n * n) as u32;
            [(r + k / 2) / k, (g + k / 2) / k, (b + k / 2) / k]
        };
        // Tile 0 on the bake grid: bilinear (the RDP's magnification filter) when
        // upscaled, exact texels otherwise. Wrap on both axes (the blend terrain
        // tiles); texel centres at +0.5.
        let sample0 = |i: usize, j: usize| -> [u32; 3] {
            if ks == 0 && kt == 0 {
                let c = s0[j * w0 + i];
                return [c[0] as u32, c[1] as u32, c[2] as u32];
            }
            let fx = (i as f64 + 0.5) / (1 << ks) as f64 - 0.5;
            let fy = (j as f64 + 0.5) / (1 << kt) as f64 - 0.5;
            let (x0, y0) = (fx.floor(), fy.floor());
            let (tx, ty) = (fx - x0, fy - y0);
            let px = |x: f64, y: f64| {
                s0[(y as i64).rem_euclid(h0 as i64) as usize * w0
                    + (x as i64).rem_euclid(w0 as i64) as usize]
            };
            let (p00, p10, p01, p11) = (
                px(x0, y0),
                px(x0 + 1.0, y0),
                px(x0, y0 + 1.0),
                px(x0 + 1.0, y0 + 1.0),
            );
            let mut out = [0u32; 3];
            for k in 0..3 {
                let top = p00[k] as f64 * (1.0 - tx) + p10[k] as f64 * tx;
                let bot = p01[k] as f64 * (1.0 - tx) + p11[k] as f64 * tx;
                out[k] = (top * (1.0 - ty) + bot * ty).round() as u32;
            }
            out
        };
        let lerp = |x0: u32, x1: u32| -> u8 { ((x0 * (255 - a) + x1 * a + 127) / 255) as u8 };
        let mut baked: Vec<[u8; 4]> = Vec::with_capacity(wb * hb);
        for j in 0..hb {
            for i in 0..wb {
                let c0 = sample0(i, j);
                let c1 = sample1(i, j);
                // The blend's alpha cycle is `(0-0)*0 + 1`: opaque.
                baked.push([
                    lerp(c0[0], c1[0]),
                    lerp(c0[1], c1[1]),
                    lerp(c0[2], c1[2]),
                    255,
                ]);
            }
        }
        baked
    }
    #[test]
    fn shared_blend_matches_frozen_sampling_and_rounding() {
        let s0: Vec<_> = (0..64)
            .map(|i| {
                [
                    (i * 3) as u8,
                    (255 - i * 2) as u8,
                    (i * 7) as u8,
                    (i * 11) as u8,
                ]
            })
            .collect();
        let s1: Vec<_> = (0..64)
            .map(|i| {
                [
                    (i * 13) as u8,
                    (i * 17) as u8,
                    (255 - i * 3) as u8,
                    (i * 5) as u8,
                ]
            })
            .collect();
        for a in [0, 1, 127, 128, 254, 255] {
            for scale_s in [0.25, 1.0, 2.0, 16.0] {
                for scale_t in [0.5, 1.0, 4.0] {
                    for upscale in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        assert_eq!(
                            terrain_blend(&s0, &s1, (8, 8), (8, 8), scale_s, scale_t, upscale, a),
                            legacy(&s0, &s1, (8, 8), (8, 8), scale_s, scale_t, upscale, a)
                        );
                    }
                }
            }
        }
    }
}
