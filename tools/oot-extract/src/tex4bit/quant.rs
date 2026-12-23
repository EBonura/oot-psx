//! Collapse an indexed texture to 16 colours: weighted k-means in Oklab with the centroids
//! snapped to the 15-bit colour lattice, and an optional ordered dither.

use std::sync::OnceLock;

use crate::color::{d2, lab_of, Lab};

/// Oklab of every 15-bit colour (index = b << 10 | g << 5 | r).
fn lattice() -> &'static [Lab] {
    static T: OnceLock<Vec<Lab>> = OnceLock::new();
    T.get_or_init(|| (0..32768u16).map(lab_of).collect())
}

fn nearest_lattice(l: &Lab) -> u16 {
    let t = lattice();
    let mut best = (f64::MAX, 0u16);
    for (i, c) in t.iter().enumerate() {
        let d = d2(l, c);
        if d < best.0 {
            best = (d, i as u16);
        }
    }
    best.1
}

struct Pt {
    /// 15-bit colour.
    c: u16,
    lab: Lab,
    w: f64,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f64) / ((1u64 << 31) as f64)
    }
}

fn assign(pts: &[Pt], cents: &[Lab]) -> (Vec<usize>, f64) {
    let mut cost = 0.0;
    let a = pts
        .iter()
        .map(|p| {
            let mut best = (f64::MAX, 0);
            for (i, c) in cents.iter().enumerate() {
                let d = d2(&p.lab, c);
                if d < best.0 {
                    best = (d, i);
                }
            }
            cost += best.0 * p.w;
            best.1
        })
        .collect();
    (a, cost)
}

fn recentre(pts: &[Pt], a: &[usize], k: usize, old: &[Lab]) -> Vec<Lab> {
    let mut sum = vec![[0.0f64; 3]; k];
    let mut wt = vec![0.0f64; k];
    for (p, &i) in pts.iter().zip(a) {
        for j in 0..3 {
            sum[i][j] += p.lab[j] * p.w;
        }
        wt[i] += p.w;
    }
    (0..k)
        .map(|i| {
            if wt[i] > 0.0 {
                [sum[i][0] / wt[i], sum[i][1] / wt[i], sum[i][2] / wt[i]]
            } else {
                old[i]
            }
        })
        .collect()
}

fn kmeans(pts: &[Pt], k: usize, seed: u64) -> (Vec<Lab>, f64) {
    let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
    // k-means++ seeding, weighted.
    let first = {
        let tot: f64 = pts.iter().map(|p| p.w).sum();
        let mut r = rng.next() * tot;
        pts.iter()
            .position(|p| {
                r -= p.w;
                r <= 0.0
            })
            .unwrap_or(0)
    };
    let mut cents = vec![pts[first].lab];
    while cents.len() < k {
        let ds: Vec<f64> = pts
            .iter()
            .map(|p| cents.iter().map(|c| d2(&p.lab, c)).fold(f64::MAX, f64::min) * p.w)
            .collect();
        let tot: f64 = ds.iter().sum();
        if tot <= 0.0 {
            break;
        }
        let mut r = rng.next() * tot;
        let pick = ds
            .iter()
            .position(|&d| {
                r -= d;
                r <= 0.0
            })
            .unwrap_or(0);
        cents.push(pts[pick].lab);
    }
    let k = cents.len();
    let mut best = (cents.clone(), f64::MAX);
    for _ in 0..60 {
        let (a, cost) = assign(pts, &cents);
        if cost < best.1 - 1e-12 {
            best = (cents.clone(), cost);
        }
        let next = recentre(pts, &a, k, &cents);
        if next == cents {
            break;
        }
        cents = next;
    }
    let (_, cost) = assign(pts, &best.0);
    (best.0, cost)
}

/// A converted texture: palette (index 0 is 0x0000 when the source had transparent texels) and a
/// palette index per texel.
pub struct Conv {
    pub palette: Vec<u16>,
    pub indices: Vec<u8>,
}

/// Bayer 4x4 thresholds 0..15.
const BAYER4: [[usize; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// Collapse per-texel 15-bit colours (STP set on opaque texels, 0x0000 transparent) to at most 16
/// palette entries. `dither` is the ordered-dither strength (0 off).
pub fn collapse_colors(colors: &[u16], w: usize, h: usize, dither: f64) -> Conv {
    let all = vec![true; w * h];
    collapse_masked(colors, w, h, dither, &all, &all)
}

/// Like [`collapse_colors`], but the palette is fitted on the texels where `fit` is set and only
/// the texels where `map` is set get an index (the rest stay 0). Used for panels that share a
/// texture with their neighbours: the fit set carries a one-texel margin so the palette also
/// suits the edge texels a neighbouring quad may sample.
pub fn collapse_masked(
    colors: &[u16],
    w: usize,
    h: usize,
    dither: f64,
    fit: &[bool],
    map: &[bool],
) -> Conv {
    collapse_masked_seeds(colors, w, h, dither, fit, map, 48)
}

/// [`collapse_masked`] with `seeds` k-means restarts (more is better and slower).
pub fn collapse_masked_seeds(
    colors: &[u16],
    w: usize,
    h: usize,
    dither: f64,
    fit: &[bool],
    map: &[bool],
    seeds: u64,
) -> Conv {
    collapse_masked_seeds_k(colors, w, h, dither, fit, map, seeds, 16)
}

/// [`collapse_masked_seeds`] with at most `k_max` colour entries (the transparent entry, when present, still counts
/// against the 16).
#[allow(clippy::too_many_arguments)]
pub fn collapse_masked_seeds_k(
    colors: &[u16],
    w: usize,
    h: usize,
    dither: f64,
    fit: &[bool],
    map: &[bool],
    seeds: u64,
    k_max: usize,
) -> Conv {
    let has_t = (0..w * h).any(|i| fit[i] && colors[i] == 0);
    let k = (16 - usize::from(has_t)).min(k_max);
    let mut freq = std::collections::BTreeMap::<u16, f64>::new();
    for i in 0..w * h {
        if fit[i] && colors[i] != 0 {
            *freq.entry(colors[i] & 0x7FFF).or_insert(0.0) += 1.0;
        }
    }
    let pts: Vec<Pt> = freq
        .iter()
        .map(|(&c, &w)| Pt {
            c,
            lab: lab_of(c),
            w,
        })
        .collect();
    let mut pal15: Vec<u16> = Vec::new();
    if pts.len() <= k {
        pal15 = pts.iter().map(|p| p.c).collect();
    } else {
        let mut best = (Vec::new(), f64::MAX);
        for seed in 0..seeds {
            let (mut c, _) = kmeans(&pts, k, seed);
            // Snap to the 15-bit lattice, then let the assignment settle on the real colours.
            for _ in 0..3 {
                for l in &mut c {
                    *l = lattice()[usize::from(nearest_lattice(l))];
                }
                let (a, _) = assign(&pts, &c);
                c = recentre(&pts, &a, c.len(), &c);
            }
            for l in &mut c {
                *l = lattice()[usize::from(nearest_lattice(l))];
            }
            let (_, real) = assign(&pts, &c);
            if real < best.1 {
                best = (c, real);
            }
        }
        for l in &best.0 {
            let c = nearest_lattice(l);
            if !pal15.contains(&c) {
                pal15.push(c);
            }
        }
    }
    let mut palette: Vec<u16> = Vec::new();
    if has_t {
        palette.push(0);
    }
    let first = palette.len();
    palette.extend(pal15.iter().map(|&c| c | 0x8000));
    let labs: Vec<Lab> = palette[first..].iter().map(|&c| lab_of(c)).collect();
    let near = |t: &Lab| -> usize {
        let mut b = (f64::MAX, 0);
        for (i, l) in labs.iter().enumerate() {
            let d = d2(t, l);
            if d < b.0 {
                b = (d, i);
            }
        }
        b.1
    };
    let mut indices = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if !map[i] || colors[i] == 0 || labs.is_empty() {
                continue;
            }
            let t = lab_of(colors[i] & 0x7FFF);
            let pick = if dither > 0.0 && labs.len() > 1 {
                let mut e = [0.0f64; 3];
                let mut plan = Vec::with_capacity(16);
                for _ in 0..16 {
                    let q = [
                        t[0] + e[0] * dither,
                        t[1] + e[1] * dither,
                        t[2] + e[2] * dither,
                    ];
                    let c = near(&q);
                    plan.push(c);
                    for j in 0..3 {
                        e[j] += t[j] - labs[c][j];
                    }
                }
                plan.sort_by(|&a, &b| labs[a][0].total_cmp(&labs[b][0]).then(a.cmp(&b)));
                plan[BAYER4[y & 3][x & 3]]
            } else {
                near(&t)
            };
            indices[i] = (first + pick) as u8;
        }
    }
    Conv { palette, indices }
}
