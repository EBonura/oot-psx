//! Pre-rendered panorama faces (256x256 CI8) as 4-bit quads with shared palettes.
//!
//! The runtime draws a face as a 16 x 16 grid of quads, quad `(i, j)` sampling texels from
//! `(252 j / 16, 248 i / 16)`. A CLUT belongs to a primitive, so each quad may use any of 16
//! palettes of 16 colours (one CLUT row of 256 halfwords per face). Which palette a quad uses is
//! chosen by the cook, not by position: quads of similar colour share one, so a face keeps far
//! more colours than one 16-colour palette could and a smooth patch (the haze in a window) is
//! not split by a fixed block border. The blob carries the 16 x 16 quad-to-palette map.

use crate::color::{d2, lab_of, Lab};
use crate::quant::{self, Conv};

/// Quads per face edge in the runtime draw.
pub const GRID: usize = 16;
/// Face edge in texels.
pub const SIZE: usize = 256;
/// Palettes per face (the CLUT row the runtime uploads is `PALETTES * 16` halfwords).
pub const PALETTES: usize = 16;

/// Quad column (axis 0, width 252) or row (axis 1, height 248) that texel `t` belongs to.
fn quad_of(t: usize, extent: usize) -> usize {
    (0..GRID)
        .rev()
        .find(|&q| extent * q / GRID <= t)
        .unwrap_or(0)
}

/// The quad column / row of every texel column / row.
fn quad_tables() -> ([usize; SIZE], [usize; SIZE]) {
    let mut by_x = [0usize; SIZE];
    let mut by_y = [0usize; SIZE];
    for t in 0..SIZE {
        by_x[t] = quad_of(t, 252);
        by_y[t] = quad_of(t, 248);
    }
    (by_x, by_y)
}

/// A face cut into quads: [`PALETTES`] palettes of 16 entries, the palette each of the
/// `GRID * GRID` quads uses (row-major), and one 4-bit index per texel into its quad's palette.
pub struct Panels {
    pub palettes: Vec<u16>,
    pub quad_palette: Vec<u8>,
    pub indices: Vec<u8>,
}

impl Panels {
    /// Palette used by texel `(x, y)`.
    pub fn palette_of(&self, x: usize, y: usize) -> usize {
        usize::from(self.quad_palette[quad_of(y, 248) * GRID + quad_of(x, 252)])
    }
}

/// Refinement rounds (fit palettes, move quads to the palette that suits them best).
const ROUNDS: usize = 14;
/// k-means restarts while refining; the final fit uses the full count.
const FIT_SEEDS: u64 = 6;
/// Extra cost, per differing neighbour, of giving a quad a palette its neighbour does not use
/// (Oklab squared error summed over a quad's texels; a quad's own fit cost is about 0.02). Keeps
/// palettes in patches, so fewer quad borders change palette.
const NEIGHBOUR_COST: f64 = 0.02;

/// Cut one face (`colors`: 256 x 256 texels, 15-bit with STP, 0 transparent). `blocks` x `blocks`
/// is the starting layout of the palettes (4 uses all 16); the cook then moves quads between
/// palettes to minimise the colour error.
pub fn cut(colors: &[u16], blocks: usize) -> Panels {
    assert_eq!(colors.len(), SIZE * SIZE);
    let (qx, qy) = quad_tables();
    let quad_of_texel = |i: usize| qy[i / SIZE] * GRID + qx[i % SIZE];
    let labs: Vec<Lab> = colors.iter().map(|&c| lab_of(c & 0x7FFF)).collect();
    let texels_of: Vec<Vec<usize>> = {
        let mut v = vec![Vec::new(); GRID * GRID];
        for i in 0..SIZE * SIZE {
            if colors[i] != 0 {
                v[quad_of_texel(i)].push(i);
            }
        }
        v
    };
    let span = GRID / blocks;
    let mut group: Vec<usize> = (0..GRID * GRID)
        .map(|q| (q / GRID / span) * blocks + (q % GRID) / span)
        .collect();
    let mut palettes;
    let mut round = 0;
    loop {
        let settled = round >= ROUNDS;
        palettes = fit_palettes(colors, &texels_of, &group, if settled { 48 } else { FIT_SEEDS });
        if settled {
            break;
        }
        round += 1;
        // Move every quad to the palette that renders it best (neighbours counted).
        let pal_labs: Vec<Vec<Lab>> = (0..PALETTES)
            .map(|p| (0..16).map(|e| lab_of(palettes[p * 16 + e])).collect())
            .collect();
        let cost: Vec<[f64; PALETTES]> = texels_of
            .iter()
            .map(|texels| {
                let mut c = [0.0; PALETTES];
                for (p, labs_p) in pal_labs.iter().enumerate() {
                    for &t in texels {
                        c[p] += labs_p
                            .iter()
                            .map(|l| d2(&labs[t], l))
                            .fold(f64::MAX, f64::min);
                    }
                }
                c
            })
            .collect();
        let mut moved = 0;
        for q in 0..GRID * GRID {
            let (r, c) = (q / GRID, q % GRID);
            let neighbours: Vec<usize> = [
                (r > 0).then(|| q - GRID),
                (r + 1 < GRID).then(|| q + GRID),
                (c > 0).then(|| q - 1),
                (c + 1 < GRID).then(|| q + 1),
            ]
            .into_iter()
            .flatten()
            .collect();
            let mut best = (f64::MAX, group[q]);
            for p in 0..PALETTES {
                let apart = neighbours.iter().filter(|&&n| group[n] != p).count() as f64;
                let total = cost[q][p] + NEIGHBOUR_COST * apart;
                if total < best.0 - 1e-12 {
                    best = (total, p);
                }
            }
            if best.1 != group[q] {
                group[q] = best.1;
                moved += 1;
            }
        }
        if moved == 0 {
            round = ROUNDS;
        }
    }
    // Index every texel against its quad's palette.
    let pal_labs: Vec<Vec<Lab>> = (0..PALETTES)
        .map(|p| (0..16).map(|e| lab_of(palettes[p * 16 + e])).collect())
        .collect();
    let mut indices = vec![0u8; SIZE * SIZE];
    for i in 0..SIZE * SIZE {
        if colors[i] == 0 {
            continue;
        }
        let labs_p = &pal_labs[group[quad_of_texel(i)]];
        let mut best = (f64::MAX, 0usize);
        for (e, l) in labs_p.iter().enumerate() {
            let d = d2(&labs[i], l);
            if d < best.0 {
                best = (d, e);
            }
        }
        indices[i] = best.1 as u8;
    }
    Panels {
        palettes,
        quad_palette: group.iter().map(|&g| g as u8).collect(),
        indices,
    }
}

/// Fit one 16-colour palette to the texels of the quads in each group. A group with no quads
/// keeps a padding palette.
fn fit_palettes(
    colors: &[u16],
    texels_of: &[Vec<usize>],
    group: &[usize],
    seeds: u64,
) -> Vec<u16> {
    let mut palettes = vec![0x8000u16; PALETTES * 16];
    for p in 0..PALETTES {
        let mut own = vec![false; SIZE * SIZE];
        let mut any = false;
        for (q, texels) in texels_of.iter().enumerate() {
            if group[q] == p {
                for &t in texels {
                    own[t] = true;
                    any = true;
                }
            }
        }
        if !any {
            continue;
        }
        let Conv { palette, .. } =
            quant::collapse_masked_seeds(colors, SIZE, SIZE, 0.0, &own, &own, seeds);
        for e in 0..16 {
            palettes[p * 16 + e] = palette[e.min(palette.len() - 1)];
        }
    }
    palettes
}

/// The 4-bit face pixels in GPU order (low nibble first), 128 bytes per row.
pub fn pack(indices: &[u8]) -> Vec<u8> {
    indices
        .chunks(2)
        .map(|p| p[0] & 15 | (p[1] & 15) << 4)
        .collect()
}

/// A background whose mean error (Oklab dE x 100; about 2 is just noticeable) or 95th percentile
/// error exceeds these is not converted silently: the cook stops and a person looks at it.
pub const REVIEW_MEAN_DE: f64 = 2.5;
pub const REVIEW_P95_DE: f64 = 6.0;

/// Cook one native CI8 face into its blob part: 256 palette halfwords (16 palettes of 16
/// colours), the 256-byte quad-to-palette map, then 32,768 bytes of 4-bit pixels (see [`cut`]).
/// `palette_be` is the 512-byte RGBA16 TLUT.
///
/// Prints the score of the cut. When the score is over [`REVIEW_MEAN_DE`] or [`REVIEW_P95_DE`] it
/// returns an error naming the face, unless `OOT_ALLOW_BACKGROUND_REVIEW` is set (then it only
/// prints the same line with `REVIEW`). See `README.md` next to this file for the rule.
pub fn cook_face(
    name: &str,
    face: usize,
    palette_be: &[u8],
    pixels: &[u8],
) -> Result<Vec<u8>, String> {
    let clut: Vec<u16> = (0..256)
        .map(|i| {
            let c = u16::from_be_bytes([palette_be[i * 2], palette_be[i * 2 + 1]]);
            let rgb = ((c >> 11) & 31) | (((c >> 6) & 31) << 5) | (((c >> 1) & 31) << 10);
            // An opaque native black must not become the PSX transparent texel.
            0x8000 | rgb
        })
        .collect();
    let colors: Vec<u16> = pixels.iter().map(|&p| clut[usize::from(p)]).collect();
    let cut = cut(&colors, 4);
    let got: Vec<u16> = (0..SIZE * SIZE)
        .map(|i| {
            let (x, y) = (i % SIZE, i / SIZE);
            cut.palettes[cut.palette_of(x, y) * 16 + usize::from(cut.indices[i])]
        })
        .collect();
    let (seam, inner, borders) = seam_score(&colors, &got, &cut.quad_palette);
    eprintln!(
        "background {name} face {face} palette changes on {borders} of {} quad borders: colour step mean {:.2}, p95 {:.2}, max {:.2} (borders sharing a palette: {:.2})",
        2 * GRID * (GRID - 1),
        seam.0,
        seam.1,
        seam.2,
        inner.0
    );
    report(
        name,
        &format!("face {face} ({PALETTES} palettes of 16 colours)"),
        &colors,
        &got,
    )?;
    let mut out = Vec::with_capacity(512 + GRID * GRID + SIZE * SIZE / 2);
    for &c in &cut.palettes {
        out.extend_from_slice(&c.to_le_bytes());
    }
    out.extend_from_slice(&cut.quad_palette);
    out.extend_from_slice(&pack(&cut.indices));
    Ok(out)
}

/// How visible the borders between quads are: the jump of the conversion error across each one.
///
/// The error of a texel is its converted colour minus its source colour (Oklab). Across a border
/// the mean error of the two texel columns (rows) on one side is compared with the other side over
/// 8-texel runs; the result is the length of that difference, x 100 (about 2 is just noticeable).
/// Returns (mean, p95, max) over runs on borders where the two quads use different palettes,
/// the same over runs where they share one, and how many borders differ.
pub fn seam_score(
    orig: &[u16],
    got: &[u16],
    quad_palette: &[u8],
) -> ((f64, f64, f64), (f64, f64, f64), usize) {
    let (qx, qy) = quad_tables();
    let err = |x: usize, y: usize| -> Option<Lab> {
        let i = y * SIZE + x;
        if orig[i] == 0 {
            return None;
        }
        let (a, b) = (lab_of(orig[i] & 0x7FFF), lab_of(got[i] & 0x7FFF));
        Some([b[0] - a[0], b[1] - a[1], b[2] - a[2]])
    };
    // Mean error of a 2 x 8 block whose first texel is (x, y); `along_x` is the run direction.
    let block = |x: usize, y: usize, along_x: bool| -> Option<Lab> {
        let mut sum = [0.0f64; 3];
        for run in 0..8 {
            for side in 0..2 {
                let (bx, by) = if along_x {
                    (x + run, y + side)
                } else {
                    (x + side, y + run)
                };
                let e = err(bx, by)?;
                for j in 0..3 {
                    sum[j] += e[j] / 16.0;
                }
            }
        }
        Some(sum)
    };
    let step = |lo: Option<Lab>, hi: Option<Lab>| -> Option<f64> {
        let (lo, hi) = (lo?, hi?);
        Some(100.0 * d2(&lo, &hi).sqrt())
    };
    let first_texel = |extent: usize, q: usize| -> usize {
        (0..SIZE).find(|&t| quad_of(t, extent) == q).unwrap_or(0)
    };
    let (mut seams, mut inner, mut borders) = (Vec::new(), Vec::new(), 0usize);
    for r in 0..GRID {
        for c in 0..GRID {
            let q = r * GRID + c;
            let (x0, y0) = (first_texel(252, c), first_texel(248, r));
            if c + 1 < GRID {
                let apart = quad_palette[q] != quad_palette[q + 1];
                let bx = first_texel(252, c + 1);
                borders += usize::from(apart);
                for run in [y0, y0 + 8] {
                    if run + 8 <= SIZE && qy[run + 7] == r {
                        let s = step(block(bx - 2, run, false), block(bx, run, false));
                        if apart {
                            seams.extend(s)
                        } else {
                            inner.extend(s)
                        }
                    }
                }
            }
            if r + 1 < GRID {
                let apart = quad_palette[q] != quad_palette[q + GRID];
                let by = first_texel(248, r + 1);
                borders += usize::from(apart);
                for run in [x0, x0 + 8] {
                    if run + 8 <= SIZE && qx[run + 7] == c {
                        let s = step(block(run, by - 2, true), block(run, by, true));
                        if apart {
                            seams.extend(s)
                        } else {
                            inner.extend(s)
                        }
                    }
                }
            }
        }
    }
    let stats = |mut v: Vec<f64>| -> (f64, f64, f64) {
        if v.is_empty() {
            return (0.0, 0.0, 0.0);
        }
        v.sort_by(f64::total_cmp);
        (
            v.iter().sum::<f64>() / v.len() as f64,
            v[v.len() * 95 / 100],
            v[v.len() - 1],
        )
    };
    (stats(seams), stats(inner), borders)
}

/// Score a converted background against its source (both 15-bit colour per texel), print the
/// line the cook report carries, and fail when it is over the review threshold.
pub fn report(name: &str, what: &str, orig: &[u16], got: &[u16]) -> Result<(), String> {
    use crate::color::delta_e;
    let mut des: Vec<f64> = orig
        .iter()
        .zip(got)
        .map(|(&a, &b)| delta_e(&lab_of(a & 0x7FFF), &lab_of(b & 0x7FFF)))
        .collect();
    des.sort_by(f64::total_cmp);
    let mean = des.iter().sum::<f64>() / des.len() as f64;
    let p95 = des[des.len() * 95 / 100];
    let review = mean > REVIEW_MEAN_DE || p95 > REVIEW_P95_DE;
    eprintln!(
        "background {name} {what}: mean dE {mean:.2}, p95 {p95:.2}{}",
        if review { "  REVIEW" } else { "" }
    );
    if review && std::env::var_os("OOT_ALLOW_BACKGROUND_REVIEW").is_none() {
        return Err(format!(
            "background {name} {what} is over the 4-bit review threshold (mean dE {mean:.2} > {REVIEW_MEAN_DE} or p95 {p95:.2} > {REVIEW_P95_DE}): look at it, then set OOT_ALLOW_BACKGROUND_REVIEW=1 or raise the palette count"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::delta_e;

    #[test]
    fn quads_choose_palettes_by_colour_and_indices_stay_in_range() {
        // Sixteen colour families scattered over the face by quad, each with two shades in
        // alternating columns: a free quad-to-palette map fits them all in 16 palettes.
        let colors: Vec<u16> = (0..SIZE * SIZE)
            .map(|i| {
                let (x, y) = (i % SIZE, i / SIZE);
                let quad = quad_of(y, 248) * GRID + quad_of(x, 252);
                let family = (quad * 7) % PALETTES;
                0x8000 | (family as u16 * 2 + (x as u16 & 1)) | (((y as u16) & 3) << 5)
            })
            .collect();
        let cut = cut(&colors, 4);
        assert_eq!(cut.palettes.len(), PALETTES * 16);
        assert_eq!(cut.quad_palette.len(), GRID * GRID);
        assert!(cut.indices.iter().all(|&i| i < 16));
        assert!(cut.quad_palette.iter().all(|&p| usize::from(p) < PALETTES));
        // Deterministic.
        let again = super::cut(&colors, 4);
        assert_eq!(cut.palettes, again.palettes);
        assert_eq!(cut.quad_palette, again.quad_palette);
        assert_eq!(pack(&cut.indices).len(), SIZE * SIZE / 2);
        // Every texel decodes close to its source colour.
        let worst = (0..SIZE * SIZE)
            .map(|i| {
                let (x, y) = (i % SIZE, i / SIZE);
                let got = cut.palettes[cut.palette_of(x, y) * 16 + usize::from(cut.indices[i])];
                delta_e(&lab_of(colors[i] & 0x7FFF), &lab_of(got & 0x7FFF))
            })
            .fold(0.0, f64::max);
        assert!(worst < 6.0, "worst texel error {worst}");
    }
}
