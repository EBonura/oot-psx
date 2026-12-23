//! Offline occluder mesh. Weld by exact 3-D position across material seams.
//! The boundary at a depth threshold consists of the directed edges left
//! after cancelling reverse edges. Openings and silhouette edges survive.
//! Screen-space uncertainty only erodes the outer edges of this mesh.
use super::{Bound, Cam, Face, P};
use std::collections::BTreeMap;

pub(super) struct Shell {
    points: Vec<P>,
    triangles: Vec<[usize; 3]>,
}

impl Shell {
    pub(super) fn cook(faces: &[Face]) -> Self {
        let mut ids = BTreeMap::new();
        let mut points = vec![];
        let mut triangles = vec![];
        for f in faces.iter().filter(|f| f.solid) {
            let tri = f.pts.map(|p| {
                *ids.entry(p).or_insert_with(|| {
                    points.push(p);
                    points.len() - 1
                })
            });
            if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
                triangles.push(tri);
            }
        }
        Self { points, triangles }
    }
    pub(super) fn export(&self, path: &str) -> std::io::Result<()> {
        use std::io::Write;
        let mut out = std::io::BufWriter::new(std::fs::File::create_new(path)?);
        writeln!(
            out,
            "# Private offline blocker candidates in source coordinates"
        )?;
        for [x, y, z] in &self.points {
            writeln!(out, "v {x} {y} {z}")?;
        }
        for [a, b, c] in &self.triangles {
            writeln!(out, "f {} {} {}", a + 1, b + 1, c + 1)?;
        }
        out.flush()
    }
    pub(super) fn depth(&self, cam: &Cam, strict: bool) -> Vec<i32> {
        let projected: Vec<_> = self.points.iter().map(|&p| cam.project(p, 0)).collect();
        self.layers(&projected, strict)
    }
    fn layers(&self, p: &[Bound], strict: bool) -> Vec<i32> {
        let mut tris = Vec::new();
        for &t in &self.triangles {
            let [a, b, c] = t.map(|i| p[i]);
            let bounds = a.union(b).union(c);
            if bounds.lo[2] <= 10 || bounds.rect().is_none() {
                continue;
            }
            if strict {
                let [x, y, z] = bounds.lo;
                let [r, b, far] = bounds.hi;
                if x < 0
                    || y < 0
                    || r >= 320
                    || b >= 240
                    || (r - x).max(b - y) * (far - z) > 16 * (far + z)
                {
                    continue;
                }
            }
            // Sum signed coverage. Back faces can reduce the winding but
            // never create positive coverage on their own. Keep only front
            // facing reference triangles for a tighter silhouette.
            let [[x, y], [r, s], [u, v]] = [a, b, c].map(mid);
            if i64::from(r - x) * i64::from(v - y) >= i64::from(s - y) * i64::from(u - x) {
                continue;
            }
            tris.push((bounds.hi[2], t));
        }
        tris.sort_unstable();
        let mut edges = BTreeMap::new();
        let mut out = vec![1_000_000; 320 * 240];
        let mut delta = vec![[0i32; 2]; 321 * 240];
        let mut i = 0;
        while i < tris.len() {
            // Round the layer back, never toward the camera. Multiple layers
            // keep a distant extension from hiding nearer coverage.
            let far = (tris[i].0 + 127) & !127;
            while i < tris.len() && tris[i].0 <= far {
                let [a, b, c] = tris[i].1;
                for (x, y) in [(a, b), (b, c), (c, a)] {
                    let key = (x.min(y), x.max(y));
                    let count = edges.entry(key).or_insert(0i32);
                    let prev = *count;
                    *count += if x < y { 1 } else { -1 };
                    // Apply only changed edge contributions to the row table.
                    // Use the same endpoint order for both visits so that rounding
                    // cannot leave a one-pixel residue on a cancelled edge.
                    edge(
                        &mut delta,
                        p[key.0],
                        p[key.1],
                        *count - prev,
                        count.abs() - prev.abs(),
                    );
                }
                i += 1;
            }
            for (row, dst) in delta.chunks_exact(321).zip(out.chunks_exact_mut(320)) {
                let (mut winding, mut uncertain) = (0, 0);
                for ([w, u], z) in row.iter().zip(dst) {
                    winding += w;
                    uncertain += u;
                    if winding > 0 && uncertain == 0 {
                        *z = (*z).min(far);
                    }
                }
            }
        }
        out
    }
}
fn mid(p: Bound) -> [i32; 2] {
    [(p.lo[0] + p.hi[0]) / 2, (p.lo[1] + p.hi[1]) / 2]
}

// Mark the swept boundary of one edge. At a given y the hull of two
// endpoint boxes is bounded by the extreme interpolation parameters.
// Expand one pixel on each side for sample location and rounding.
fn edge(delta: &mut [[i32; 2]], a: Bound, b: Bound, direction: i32, change: i32) {
    let [x0, y0] = mid(a);
    let [x1, y1] = mid(b);
    let ymin = (a.lo[1].min(b.lo[1]) - 1).max(0);
    let ymax = (a.hi[1].max(b.hi[1]) + 1).min(239);
    for y in ymin..=ymax {
        let row = &mut delta[y as usize * 321..][..321];
        if y >= y0.min(y1) && y < y0.max(y1) {
            let x = x0 as f64 + (x1 - x0) as f64 * (y - y0) as f64 / (y1 - y0) as f64;
            row[x.ceil().clamp(0., 320.) as usize][0] += direction * (y1 - y0).signum();
        }
        let mut low = 0f64;
        let mut high = 1f64;
        // lo_y(t) <= y+1, hi_y(t) >= y-1
        for (k, d) in [
            (b.lo[1] - a.lo[1], y + 1 - a.lo[1]),
            (a.hi[1] - b.hi[1], a.hi[1] - y + 1),
        ] {
            if k > 0 {
                high = high.min(d as f64 / k as f64)
            }
            if k < 0 {
                low = low.max(d as f64 / k as f64)
            }
        }
        let at = |x: i32, r: i32, t: f64| x as f64 + (r - x) as f64 * t;
        let left = at(a.lo[0], b.lo[0], low).min(at(a.lo[0], b.lo[0], high));
        let right = at(a.hi[0], b.hi[0], low).max(at(a.hi[0], b.hi[0], high));
        let l = (left.floor() as i32 - 1).clamp(0, 320) as usize;
        let r = (right.ceil() as i32 + 2).clamp(0, 320) as usize;
        row[l][1] += change;
        row[r][1] -= change;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(x: i32, y: i32, z: i32) -> Bound {
        Bound {
            lo: [x - 1, y - 1, z],
            hi: [x + 1, y + 1, z],
        }
    }
    fn square(x: i32, y: i32, z: i32) -> [Bound; 4] {
        [
            at(x, y, z),
            at(x, y + 80, z),
            at(x + 80, y + 80, z),
            at(x + 80, y, z),
        ]
    }
    #[test]
    fn material_seams_weld_but_cutouts_do_not() {
        let p = square(30, 20, 256).map(|v| v.lo);
        let faces = [
            Face {
                double: false,
                pts: [p[0], p[1], p[2]],
                solid: true,
                group: 0,
            },
            Face {
                double: false,
                pts: [p[0], p[2], p[3]],
                solid: true,
                group: 1,
            },
            Face {
                double: false,
                pts: [[0; 3], p[1], p[2]],
                solid: false,
                group: 2,
            },
        ];
        let shell = Shell::cook(&faces);
        assert_eq!(shell.points.len(), 4);
        let z = shell.layers(&square(30, 20, 256), true);
        assert_eq!(z[60 * 320 + 70], 256);
        assert_eq!(z[60 * 320 + 30], 1_000_000);
    }
    #[test]
    fn depth_layers_do_not_bridge_a_gap() {
        let mut pts = square(10, 10, 256).to_vec();
        pts.extend(square(100, 10, 512));
        let shell = Shell {
            points: vec![],
            triangles: vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]],
        };
        let z = shell.layers(&pts, true);
        for (x, expected) in [(50, 256), (95, 1_000_000), (140, 512)] {
            assert_eq!(z[50 * 320 + x], expected);
        }
    }
    #[test]
    fn reversed_and_near_crossing_surfaces_never_block() {
        let mut pts = square(10, 10, 256);
        pts[3].lo[2] = 5;
        let shell = Shell {
            points: vec![],
            triangles: vec![[2, 1, 0], [0, 2, 3]],
        };
        assert!(shell.layers(&pts, true).iter().all(|&z| z == 1_000_000));
    }
    #[test]
    fn uncertainty_does_not_invent_coverage() {
        let shell = Shell {
            points: vec![],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        };
        let p = square(20, 30, 256);
        let z = shell.layers(&p, true);
        for k in 0..256 {
            let mut exact = p;
            for (i, v) in exact.iter_mut().enumerate() {
                for axis in 0..2 {
                    if k & (1 << (2 * i + axis)) != 0 {
                        v.lo[axis] = v.hi[axis]
                    }
                    v.hi[axis] = v.lo[axis];
                }
            }
            let reference = shell.layers(&exact, true);
            if let Some(index) = z.iter().zip(reference).position(|(&far, r)| far < r) {
                panic!("case {k} at {} {} {exact:?}", index % 320, index / 320);
            }
        }
    }
}
