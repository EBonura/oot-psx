//! Offline static occlusion audit for the Kokiri PRM4 and the matching OACT.
//! Draw order is approximated conservatively by the farthest blocker vertex.
//! These are diagnostic candidates. No runtime reject is authorized here.
//! Targets use bounding rectangles, with a 64-unit separation heuristic.
//! Occluders ignore animated material changes, packet starvation and OT saturation.
//! Character positions are spawn proxies. Only draw counts and IDs come from
//! OOT_GATE_STATE. Link, held items and other actor passes are outside its list.
#[path = "occlusion/blockers.rs"]
mod blockers;
use std::{env, fs};
type P = [i32; 3];
fn u(b: &[u8], i: usize) -> usize {
    u16::from_le_bytes(b[i..i + 2].try_into().unwrap()) as usize
}
fn w(b: &[u8], i: usize) -> usize {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize
}
fn pos(b: &[u8], i: usize) -> P {
    std::array::from_fn(|k| u(b, i + 2 * k) as i16 as i32)
}
fn opaque(b: &[u8], id: usize) -> bool {
    if id >= u(b, 10) {
        return false;
    }
    let table = w(b, 16);
    let row = table + 12 * id;
    let base = table + 12 * u(b, 10) + w(b, row);
    let t = &b[base..base + w(b, row + 4)];
    if t.len() < 28 || &t[..4] != b"PSXT" {
        return false;
    }
    let data = &t[28..28 + w(t, 20)];
    let clut = &t[28 + w(t, 20)..];
    let valid = |i: u8| (i as usize) * 2 + 2 <= clut.len() && u(clut, i as usize * 2) != 0;
    match t[12] {
        4 => data.iter().all(|&v| valid(v & 15) && valid(v >> 4)),
        8 => data.iter().copied().all(valid),
        15 | 16 => data.chunks_exact(2).all(|x| u(x, 0) != 0),
        _ => false,
    }
}
#[derive(Clone, Copy, Debug)]
struct Bound {
    lo: P,
    hi: P,
}
impl Bound {
    fn union(self, b: Self) -> Self {
        Self {
            lo: std::array::from_fn(|i| self.lo[i].min(b.lo[i])),
            hi: std::array::from_fn(|i| self.hi[i].max(b.hi[i])),
        }
    }
    fn rect(self) -> Option<[i32; 4]> {
        let [x, y, _] = self.lo;
        let [r, b, _] = self.hi;
        (x < 320 && y < 240 && r >= 0 && b >= 0).then_some([
            x.max(0),
            y.max(0),
            r.min(319),
            b.min(239),
        ])
    }
}
struct Cam {
    v: [i32; 12],
    h: i32,
    dr: i32,
    dt: i32,
}
impl Cam {
    fn outside(&self, point: [i32; 3], h: i32) -> u8 {
        // Interval of each Q12 dot product over a box of matrices, including
        // all rotations and translations between samples. Round outwards.
        let delta =
            self.dt + ((point.iter().map(|n| n.abs()).sum::<i32>() * self.dr + 4095) >> 12) + 1;
        let [x, y, z]: [i32; 3] = std::array::from_fn(|i| {
            self.v[9 + i] + ((0..3).map(|j| point[j] * self.v[3 * i + j]).sum::<i32>() >> 12)
        });
        if [x, y, z].iter().any(|q| q.abs() + delta > 32000) {
            return 0;
        }
        let far = z + delta;
        // Keep a generous screen-space margin for GTE projection, clipping and rounding.
        let mut code = if far < 10 { 16 } else { 0 };
        for (k, (u, width)) in [(x, 160), (-x, 160), (y, 120), (-y, 120)]
            .into_iter()
            .enumerate()
        {
            let side = (u + delta) * h + width * far;
            if side < -(h * 8 + far.max(0) * 4) {
                code |= 1 << k;
            }
        }
        code
    }

    fn project(&self, p: P, radius: i32) -> Bound {
        let q: P = std::array::from_fn(|i| {
            self.v[i + 9] + ((0..3).map(|j| p[j] * self.v[i * 3 + j]).sum::<i32>() >> 12)
        });
        let d =
            self.dt + ((p.iter().map(|n| n.abs()).sum::<i32>() * self.dr + 4095) >> 12) + radius;
        let (near, far) = (q[2] - d, q[2] + d);
        if near <= 10 {
            return Bound {
                lo: [0, 0, near],
                hi: [319, 239, far],
            };
        }
        let axis = |a: i32, c: i32| {
            [
                (a - d) * self.h / near,
                (a + d) * self.h / near,
                (a - d) * self.h / far,
                (a + d) * self.h / far,
            ]
            .map(|n| n + c)
        };
        let x = axis(q[0], 160);
        let y = axis(q[1], 120);
        let pad = if self.dr == 0 && self.dt == 0 { 0 } else { 3 };
        Bound {
            lo: [
                x.iter().min().unwrap() - pad,
                y.iter().min().unwrap() - pad,
                near,
            ],
            hi: [
                x.iter().max().unwrap() + pad,
                y.iter().max().unwrap() + pad,
                far,
            ],
        }
    }
}
// Every possible position of both ends must keep the pixel on the inside.
// A bilinear orientation reaches its extrema at corners of the endpoint boxes.
fn raster(depth: &mut [i32], p: [Bound; 3], mode: usize) {
    let b = p[0].union(p[1]).union(p[2]);
    let Some([x0, y0, x1, y1]) = b.rect() else {
        return;
    };
    if b.lo[2] < 10 {
        return;
    }
    if mode >= 2 && (x0 != b.lo[0] || y0 != b.lo[1] || x1 != b.hi[0] || y1 != b.hi[1])
        || mode >= 3 && (x1 - x0).max(y1 - y0) * (b.hi[2] - b.lo[2]) > 16 * (b.lo[2] + b.hi[2])
    {
        return;
    }
    let corners = |v: Bound| {
        let mut a = vec![];
        for x in [v.lo[0], v.hi[0]] {
            for y in [v.lo[1], v.hi[1]] {
                if !a.contains(&(x, y)) {
                    a.push((x, y));
                }
            }
        }
        a
    };
    let mut edges = vec![];
    for i in 0..3 {
        for (x, y) in corners(p[i]) {
            for (r, s) in corners(p[(i + 1) % 3]) {
                let (a, b) = (s - y, x - r);
                edges.push((a, b, -a * x - b * y));
            }
        }
    }
    for y in y0..=y1 {
        for x in x0..=x1 {
            let z = &mut depth[(y * 320 + x) as usize];
            if *z <= b.hi[2] {
                continue;
            }
            if edges.iter().all(|&(a, b, c)| {
                a * x + b * y + c > if mode == 0 { -1 } else { a.abs() + b.abs() }
            }) {
                *z = b.hi[2];
            }
        }
    }
}
fn hidden(depth: &[i32], target: Bound) -> bool {
    let Some([x, y, r, b]) = target.rect() else {
        return false;
    };
    target.lo[2] > 10
        && (y..=b).all(|v| (x..=r).all(|u| depth[(v * 320 + u) as usize] + 64 < target.lo[2]))
}
// Diagnostic winding test only. Signed area is multi-affine, so test
// all corner triples, keeping every triangle that touches the near plane.
fn back(p: [Bound; 3]) -> bool {
    if p.iter().any(|v| v.lo[2] <= 10) {
        return false;
    }
    let [a, b, c] = p.map(|v| {
        [
            [v.lo[0], v.lo[1]],
            [v.lo[0], v.hi[1]],
            [v.hi[0], v.lo[1]],
            [v.hi[0], v.hi[1]],
        ]
    });
    for [x, y] in a {
        for [r, s] in b {
            for [u, v] in c {
                if i64::from(r - x) * i64::from(v - y) < i64::from(s - y) * i64::from(u - x) {
                    return false;
                }
            }
        }
    }
    true
}
struct Face {
    pts: [P; 3],
    solid: bool,
    group: usize,
    double: bool,
}
fn main() {
    let args: Vec<_> = env::args().collect();
    let b = &fs::read(&args[1]).unwrap();
    let actors = &fs::read(&args[2]).unwrap();
    let table = w(b, 16);
    let gap = 20 + 16 * u(b, 4);
    assert_eq!(&b[gap..gap + 4], b"PVS1");
    assert_eq!(&actors[..4], b"OACT");
    let mut tail = b.len();
    while &b[tail - 4..tail] == b"TANM" {
        tail = w(b, tail - 12);
    }
    assert_eq!(&b[tail - 4..tail], b"INST");
    let groups = u(b, w(b, tail - 12) + 4);
    assert_eq!(groups, 59);
    let npc: Vec<_> = (0..u(actors, 6))
        .map(|i| 8 + 16 * i)
        .filter(|&i| matches!(u(actors, i), 0x163 | 0x146 | 0x16d))
        .map(|i| pos(actors, i + 2))
        .collect();
    let solid: Vec<_> = (0..u(b, 10))
        .map(|id| {
            opaque(b, id)
                && b[table + id * 12 + 8..table + id * 12 + 11]
                    .iter()
                    .all(|&i| i == 255 || opaque(b, i as usize))
        })
        .collect();
    let mut faces = vec![];
    for j in 0..groups {
        let o = 20 + 16 * j;
        let n = u(b, o + 8);
        let base = w(b, 12) + w(b, o + 12);
        for k in 0..u(b, o + 10) {
            let a = base + 12 * n + ((n * 2 + 3) & !3) + 8 * k;
            let pts = std::array::from_fn(|h| pos(b, base + 8 * b[a + h] as usize));
            let flags = b[a + 4];
            faces.push(Face {
                pts,
                group: j,
                double: flags & 8 != 0,
                solid: flags & 0xc7 == 0 && solid.get(b[a + 3] as usize) == Some(&true),
            });
        }
    }
    eprintln!(
        "{} triangles, {} opaque candidates, {} actor starts",
        faces.len(),
        faces.iter().filter(|f| f.solid).count(),
        npc.len()
    );
    let shell = blockers::Shell::cook(&faces);
    if let Some(path) = args.get(4) {
        shell.export(path).unwrap();
    }
    let mut cameras = vec![];
    for i in 0..u(b, gap + 4) {
        let a = gap + 8 + 36 * i;
        cameras.push(Cam {
            v: std::array::from_fn(|j| u(b, a + 2 * j) as i16 as i32),
            h: u(b, gap + 6) as i32,
            dr: u(b, a + 24) as i32,
            dt: u(b, a + 26) as i32,
        });
    }
    let intervals = cameras.len();
    let mut prev = None;
    let mut draws = vec![vec![]; cameras.len()];
    let log = fs::read_to_string(&args[3]).unwrap();
    let columns: Vec<_> = log.lines().next().unwrap().split(',').collect();
    let index = |key: &str| columns.iter().position(|n| *n == key).unwrap();
    let mut state = None;
    let mut last_frame = None;
    for row in log.lines().skip(1) {
        let a: Vec<_> = row.split(',').collect();
        let val = |key: &str| a[index(key)].parse::<u32>().unwrap();
        // A flip can already contain the next frame's partial simulation.
        // Use only the last fully published draw before the flip.
        if val("flipped") == 1 {
            let s = val("step");
            let cur = (s, val("X"), val("Z"));
            if let Some((ps, x, z)) = prev.replace(cur) {
                if (184..=196).contains(&s) && s % 2 == 0 && ps == s && (x, z) != (cur.1, cur.2) {
                    let (frame, cam, ids) = state.take().expect("missing published frame");
                    assert_ne!(last_frame.replace(frame), Some(frame));
                    cameras.push(cam);
                    draws.push(ids);
                }
            }
        }
        if val("W4") != 1 || val("step") < 183 {
            continue;
        }
        let rot = [val("W36"), val("W40"), val("W44"), val("W48"), val("W52")];
        let t = [val("W56"), val("W60"), val("W64")];
        let cam = Cam {
            v: std::array::from_fn(|j| {
                if j < 9 {
                    (rot[j / 2] >> (16 * (j % 2))) as i16 as i32
                } else {
                    t[j - 9] as i32
                }
            }),
            h: val("H") as i32,
            dr: 0,
            dt: 0,
        };
        assert!(val("W12") <= 2);
        let ids: Vec<_> = (0..val("W12"))
            .map(|i| {
                (
                    (val("W16") >> (8 * i)) as u8,
                    if i == 0 {
                        (val("W16") >> 16) as u16
                    } else {
                        val("W20") as u16
                    },
                )
            })
            .collect();
        state = Some((val("W8"), cam, ids));
    }
    assert!(cameras.len() > intervals, "no moving gameplay frames");
    println!("mode,view,covered_px,hidden_faces,hidden_groups,npc_candidates,npc_hidden,submitted_villagers,submitted_packets,hidden_villager_starts,live_groups,occluded_after_frustum,occluded_after_winding,frustum_vertices,occluded_vertices");
    for (i, c) in cameras.iter().enumerate() {
        for &mode in if i >= intervals {
            &[0usize, 1, 2, 3, 5, 7, 8, 9, 10][..]
        } else {
            &[4usize, 6, 11, 12][..]
        } {
            // A tiny interval around each individual sample tests whether
            // spending more room data on finer cells could rescue this path.
            let tighter = Cam {
                v: c.v,
                h: c.h,
                dr: 1,
                dt: 1,
            };
            let c = if matches!(mode, 5 | 9 | 10) {
                &tighter
            } else {
                c
            };
            let label = [
                "ideal",
                "inset",
                "on_screen",
                "unsplit",
                "interval",
                "tight",
                "interval_relaxed",
                "shell_sample",
                "shell_sample_strict",
                "shell_tight",
                "shell_tight_strict",
                "shell_interval",
                "shell_interval_strict",
            ][mode];
            let mut z = if mode >= 7 {
                shell.depth(c, mode % 2 == 0)
            } else {
                vec![1000000; 320 * 240]
            };
            let mut total = [0; 59];
            let mut culled = [0; 59];
            for f in faces.iter().filter(|f| mode < 7 && f.solid) {
                raster(
                    &mut z,
                    f.pts.map(|p| c.project(p, 0)),
                    if mode == 6 { 1 } else { mode },
                );
            }
            let mut survivors = [0usize; 59];
            let mut remaining = [0usize; 59];
            let mut front = [0usize; 59];
            let mut kept = [0usize; 59];
            for f in &faces {
                let p = f.pts.map(|v| c.project(v, 0));
                let b = p[0].union(p[1]).union(p[2]);
                let blocked = hidden(&z, b);
                if f.pts
                    .iter()
                    .fold(31u8, |flags, &pt| flags & c.outside(pt, c.h))
                    == 0
                {
                    let g = f.group;
                    survivors[g] += 1;
                    remaining[g] += usize::from(!blocked);
                    if f.double || !back(p) {
                        front[g] += 1;
                        kept[g] += usize::from(!blocked);
                    }
                }
                if b.hi[2] < 10 || b.rect().is_none() {
                    continue;
                }
                total[f.group] += 1;
                if hidden(&z, b) {
                    culled[f.group] += 1
                }
            }
            let mut eligible = 0;
            let mut skipped = 0;
            for &p in &npc {
                let bound = c.project(
                    p,
                    if mode < 4 || matches!(mode, 7 | 8) {
                        100
                    } else {
                        104
                    },
                );
                if bound.rect().is_some() && bound.hi[2] >= 10 {
                    eligible += 1;
                    skipped += hidden(&z, bound) as usize;
                }
            }
            let packets: usize = draws[i].iter().map(|p| p.1 as usize).sum();
            let mut at_start = 0;
            for &(id, _) in &draws[i] {
                let addr = 8 + 16 * id as usize;
                if addr + 16 <= actors.len()
                    && matches!(u(actors, addr), 0x163 | 0x146)
                    && hidden(&z, c.project(pos(actors, addr + 2), 100))
                {
                    at_start += 1;
                }
            }
            let mut live = 0;
            let mut removed = 0;
            let mut combined = 0;
            let mut spent = 0;
            let mut saved = 0;
            for g in 0..groups {
                if survivors[g] == 0 {
                    continue;
                }
                let nv = u(b, 28 + 16 * g);
                live += 1;
                spent += nv;
                if remaining[g] == 0 {
                    removed += 1;
                    saved += nv;
                }
                if front[g] > 0 && kept[g] == 0 {
                    combined += 1;
                }
            }
            println!(
                "{label},{i},{},{},{},{eligible},{skipped},{},{packets},{at_start},{live},{removed},{combined},{spent},{saved}",
                z.iter().filter(|&&v| v < 1000000).count(),
                culled.iter().sum::<i32>(),
                (0..59)
                    .filter(|&k| total[k] > 0 && total[k] == culled[k])
                    .count(),
                draws[i].len()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixed(x: i32, y: i32, z: i32) -> Bound {
        Bound {
            lo: [x, y, z],
            hi: [x, y, z],
        }
    }
    #[test]
    fn depth_and_holes() {
        let mut d = vec![1_000_000; 320 * 240];
        let tri = [fixed(10, 10, 128), fixed(10, 110, 128), fixed(110, 10, 128)];
        raster(&mut d, tri, 4);
        let t = Bound {
            lo: [20, 20, 240],
            hi: [30, 30, 280],
        };
        assert!(hidden(&d, t));
        assert!(!hidden(&d, fixed(20, 20, 190)));
        assert!(!hidden(&d, fixed(100, 100, 240)));
        d[25 * 320 + 25] = 1000000;
        assert!(!hidden(&d, t));
    }
    #[test]
    fn winding_clipping_and_split() {
        for tri in [
            [fixed(10, 10, 128), fixed(110, 10, 128), fixed(10, 110, 128)],
            [fixed(-1, 10, 128), fixed(10, 110, 128), fixed(110, 10, 128)],
            [fixed(10, 10, 128), fixed(10, 110, 500), fixed(110, 10, 128)],
        ] {
            let mut d = vec![1_000_000; 320 * 240];
            raster(&mut d, tri, 4);
            assert!(d.iter().all(|&z| z == 1_000_000));
        }
    }
    #[test]
    fn animated_bounds_keep_protruding_limbs() {
        let c = Cam {
            v: [4096, 0, 0, 0, 4096, 0, 0, 0, 4096, 0, 0, 0],
            h: 290,
            dr: 1,
            dt: 1,
        };
        let mut d = vec![1_000_000; 320 * 240];
        for y in 100..141 {
            for x in 140..181 {
                d[y * 320 + x] = 100;
            }
        }
        assert!(hidden(&d, c.project([0, 0, 500], 0)));
        assert!(!hidden(&d, c.project([0, 0, 500], 104)));
        assert!(!hidden(&d, c.project([0, 0, 90], 104)));
    }
}
