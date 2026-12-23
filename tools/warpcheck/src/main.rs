//! warpcheck: measure affine texture warp on an oot-psx frame.
//!
//!   warpcheck warp ROOM.prm VIEWFILE DRAWS.csv OUT_PREFIX
//!   warpcheck sheet OUT.png COLS SCALE "label=img" ...
//!   warpcheck chart OUT.png RESULTS.txt
//!
//! `warp`: truth is the room's own triangles (PRM, world space) through the
//! exact GTE view the guest printed (VIEW line: rotation rows Q12,
//! translation, projection plane H), clipped at the near plane, z-buffered,
//! with perspective-correct UVs. The PS1 side is the per-pixel affine UV of
//! the re-rasterised GP0 draw dump (build with `noactors nomip` so actors,
//! HUD and mips do not cover or rescale the room).
//!
//! Per scored pixel (truth has an opaque textured room tri and the PS1 drew a
//! textured primitive whose texture window has the truth texture's size) the
//! error is the wrap-aware texel distance between the two UVs. Also counted:
//! cracks (truth room pixels the PS1 left empty) and mismatches (a different
//! texture size, a sorting or visibility difference rather than warp).
//! Writes OUT_PREFIX.json and OUT_PREFIX_err.png (green 0 to red 8+ texels,
//! magenta cracks, blue mismatches).

mod img;
mod jitter;
mod parity;
mod raster;

use img::Img;
use raster::{H, W};

const NEAR: f64 = 8.0;

struct RoomTri {
    p: [[f64; 3]; 3],
    uv: [[f64; 2]; 3],
    tex: usize,
    flags: u8,
}

fn rd16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn rd32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn load_prm(path: &str) -> (Vec<RoomTri>, Vec<(usize, usize)>) {
    let b = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let stride = if &b[..4] == b"PRM\x04" { 12 } else { 8 };
    let (nc, ntex) = (rd16(&b, 4) as usize, rd16(&b, 10) as usize);
    let (ds, ts) = (rd32(&b, 12) as usize, rd32(&b, 16) as usize);
    let base = ts + ntex * stride;
    let dims = (0..ntex)
        .map(|i| {
            let off = rd32(&b, ts + i * stride) as usize;
            (rd16(&b, base + off + 14) as usize, rd16(&b, base + off + 16) as usize)
        })
        .collect();
    let mut tris = Vec::new();
    for c in 0..nc {
        let h = 20 + 16 * c;
        let (cnv, cnt, off) = (rd16(&b, h + 8) as usize, rd16(&b, h + 10) as usize, rd32(&b, h + 12) as usize);
        let p0 = ds + off;
        let pos = |i: usize| [0, 2, 4].map(|k| rd16(&b, p0 + 8 * i + k) as i16 as f64);
        let uv0 = p0 + cnv * 12;
        let uv = |i: usize| [b[uv0 + 2 * i] as f64, b[uv0 + 2 * i + 1] as f64];
        let t0 = uv0 + ((cnv * 2 + 3) & !3);
        for t in 0..cnt {
            let r = &b[t0 + 8 * t..];
            let v = [r[0] as usize, r[1] as usize, r[2] as usize];
            tris.push(RoomTri { p: v.map(pos), uv: v.map(uv), tex: r[3] as usize, flags: r[4] });
        }
    }
    (tris, dims)
}

fn load_view(path: &str) -> ([[f64; 3]; 3], [f64; 3], f64) {
    let s = std::fs::read_to_string(path).unwrap();
    let v: Vec<f64> = s
        .split_once("VIEW")
        .expect("no VIEW line")
        .1
        .split_whitespace()
        .map(|x| u32::from_str_radix(x, 16).unwrap() as i32 as f64)
        .collect();
    let r = [0, 1, 2].map(|i| [0, 1, 2].map(|j| v[i * 3 + j] / 4096.0));
    (r, [v[9], v[10], v[11]], v[12])
}

struct Truth {
    u: Vec<f64>,
    v: Vec<f64>,
    tex: Vec<i32>,
    flat: Vec<bool>,
    /// Index (into the PRM tri list) of the tri that won each pixel.
    id: Vec<i32>,
}

fn truth(tris: &[RoomTri], r: &[[f64; 3]; 3], t: &[f64; 3], hp: f64) -> Truth {
    let mut zb = vec![f64::INFINITY; W * H];
    let mut out = Truth { u: vec![f64::NAN; W * H], v: vec![f64::NAN; W * H], tex: vec![-1; W * H], flat: vec![false; W * H], id: vec![-1; W * H] };
    for (ti, tri) in tris.iter().enumerate() {
        if tri.flags & 3 == 1 {
            continue; // XLU: not scored, does not occlude the opaque truth
        }
        let a: Vec<([f64; 3], [f64; 2])> = (0..3)
            .map(|k| {
                let p = tri.p[k];
                let q = [0, 1, 2].map(|i| r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2] + t[i]);
                (q, tri.uv[k])
            })
            .collect();
        let mut poly = Vec::new();
        for k in 0..3 {
            let ((p0, t0), (p1, t1)) = (a[k], a[(k + 1) % 3]);
            let (in0, in1) = (p0[2] >= NEAR, p1[2] >= NEAR);
            if in0 {
                poly.push((p0, t0));
            }
            if in0 != in1 {
                let s = (NEAR - p0[2]) / (p1[2] - p0[2]);
                poly.push(([0, 1, 2].map(|i| p0[i] + s * (p1[i] - p0[i])), [0, 1].map(|i| t0[i] + s * (t1[i] - t0[i]))));
            }
        }
        if poly.len() < 3 {
            continue;
        }
        // (sx, sy, 1/z, uv)
        let s: Vec<(f64, f64, f64, [f64; 2])> =
            poly.iter().map(|(p, uv)| (160.0 + hp * p[0] / p[2], 120.0 + hp * p[1] / p[2], 1.0 / p[2], *uv)).collect();
        if tri.flags & 8 == 0 {
            let cross = (s[1].0 - s[0].0) * (s[2].1 - s[0].1) - (s[2].0 - s[0].0) * (s[1].1 - s[0].1);
            if cross > 0.0 {
                continue; // room.rs: screen cross < 0 is front
            }
        }
        for k in 1..s.len() - 1 {
            let (pa, pb, pc) = (s[0], s[k], s[k + 1]);
            let fx = |f: fn(f64, f64) -> f64, v: [f64; 3]| f(f(v[0], v[1]), v[2]);
            let xmin = (fx(f64::min, [pa.0, pb.0, pc.0]).floor() as i64).max(0);
            let xmax = (fx(f64::max, [pa.0, pb.0, pc.0]).ceil() as i64).min(W as i64 - 1);
            let ymin = (fx(f64::min, [pa.1, pb.1, pc.1]).floor() as i64).max(0);
            let ymax = (fx(f64::max, [pa.1, pb.1, pc.1]).ceil() as i64).min(H as i64 - 1);
            let den = (pb.0 - pa.0) * (pc.1 - pa.1) - (pc.0 - pa.0) * (pb.1 - pa.1);
            if xmin > xmax || ymin > ymax || den.abs() < 1e-9 {
                continue;
            }
            for y in ymin..=ymax {
                for x in xmin..=xmax {
                    let (xf, yf) = (x as f64, y as f64);
                    let l1 = ((xf - pa.0) * (pc.1 - pa.1) - (pc.0 - pa.0) * (yf - pa.1)) / den;
                    let l2 = ((pb.0 - pa.0) * (yf - pa.1) - (xf - pa.0) * (pb.1 - pa.1)) / den;
                    let l0 = 1.0 - l1 - l2;
                    if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
                        continue;
                    }
                    let iz = l0 * pa.2 + l1 * pb.2 + l2 * pc.2;
                    let z = 1.0 / if iz > 0.0 { iz } else { 1e-9 };
                    let i = y as usize * W + x as usize;
                    if z >= zb[i] {
                        continue;
                    }
                    zb[i] = z;
                    out.u[i] = (l0 * pa.3[0] * pa.2 + l1 * pb.3[0] * pb.2 + l2 * pc.3[0] * pc.2) * z;
                    out.v[i] = (l0 * pa.3[1] * pa.2 + l1 * pb.3[1] * pb.2 + l2 * pc.3[1] * pc.2) * z;
                    out.tex[i] = tri.tex as i32;
                    out.flat[i] = tri.flags & 4 != 0;
                    out.id[i] = ti as i32;
                }
            }
        }
    }
    out
}

/// numpy's default (linear) percentile.
fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let pos = q / 100.0 * (sorted.len() - 1) as f64;
    let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
    sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64)
}

fn pct(e: &[f64], f: impl Fn(f64) -> bool) -> f64 {
    100.0 * e.iter().filter(|&&x| f(x)).count() as f64 / e.len().max(1) as f64
}

fn warp(args: &[String]) {
    let (prm, viewf, draws, out) = (&args[0], &args[1], &args[2], &args[3]);
    let (tris, dims) = load_prm(prm);
    let (r, t, hp) = load_view(viewf);
    let tr = truth(&tris, &r, &t, hp);
    let fr = raster::rasterise(&std::fs::read_to_string(draws).unwrap(), 0);
    let mut img = Img::new(W, H, [0, 0, 0]);
    let mut e = Vec::new();
    let (mut truth_px, mut cracks, mut mism) = (0, 0, 0);
    let mut gross_by_tri: std::collections::HashMap<i32, (u32, f64)> = Default::default();
    let dbg_tri: Option<(i32,)> = std::env::var("WARP_PIX").ok().and_then(|s| s.parse().ok()).map(|t| (t,));
    let mut dbg_n = 0;
    for i in 0..W * H {
        let truth_tex = tr.tex[i] >= 0 && !tr.flat[i];
        if !truth_tex {
            continue;
        }
        truth_px += 1;
        if !fr.textured[i] {
            if !fr.semi[i] {
                cracks += 1;
                img.px[i] = [255, 0, 255];
            }
            continue;
        }
        let tw = fr.prims[fr.prim[i] as usize].tw;
        let (mx, my) = ((tw & 31) * 8, ((tw >> 5) & 31) * 8);
        let ww = if mx == 0 { 256 } else { 256 - mx } as usize;
        let wh = if my == 0 { 256 } else { 256 - my } as usize;
        if (ww, wh) != dims[tr.tex[i] as usize] {
            mism += 1;
            img.px[i] = [40, 40, 160];
            continue;
        }
        let (wf, hf) = (ww as f64, wh as f64);
        let du = (fr.u[i] - tr.u[i] + wf / 2.0).rem_euclid(wf) - wf / 2.0;
        let dv = (fr.v[i] - tr.v[i] + hf / 2.0).rem_euclid(hf) - hf / 2.0;
        let err = (du * du + dv * dv).sqrt();
        e.push(err);
        if let Some(w) = &dbg_tri {
            if err > 12.0 && tr.id[i] == w.0 && dbg_n < 10 {
                dbg_n += 1;
                println!("pix {},{} truth ({:.1},{:.1}) ps1 ({:.1},{:.1}) err {:.1} win {}x{} prim {}", i % W, i / W, tr.u[i], tr.v[i], fr.u[i], fr.v[i], err, ww, wh, fr.prims[fr.prim[i] as usize].line);
            }
        }
        if err > 12.0 {
            let g = gross_by_tri.entry(tr.id[i]).or_default();
            g.0 += 1;
            g.1 = g.1.max(err);
        }
        let em = (err / 8.0 * 255.0).clamp(0.0, 255.0) as u8;
        img.px[i] = [em, 255 - em, 0];
    }
    e.sort_by(|a, b| a.partial_cmp(b).unwrap());
    // > 12 texels is not affine warp at these spans but a UV-wrap fault (a u8
    // UV straddling the 256 wrap interpolates the long way round).
    let ex: Vec<f64> = e.iter().copied().filter(|&x| x <= 12.0).collect();
    let json = format!(
        "{{\"scored_px\":{},\"truth_px\":{},\"mean\":{:.4},\"p90\":{:.4},\"pct_gt4\":{:.4},\"pct_gt2\":{:.4},\"pct_gross\":{:.4},\"p90_ex_gross\":{:.4},\"pct_gt4_ex_gross\":{:.4},\"crack_px\":{},\"mismatch_px\":{},\"ps1_prims\":{}}}",
        e.len(),
        truth_px,
        e.iter().sum::<f64>() / e.len().max(1) as f64,
        percentile(&e, 90.0),
        pct(&e, |x| x > 4.0),
        pct(&e, |x| x > 2.0),
        pct(&e, |x| x > 12.0),
        percentile(&ex, 90.0),
        pct(&ex, |x| x > 4.0),
        cracks,
        mism,
        fr.prims.len()
    );
    println!("{json}");
    std::fs::write(format!("{out}.json"), &json).unwrap();
    // WARP_TRIS=N: list the N room tris with the most gross-error pixels, with
    // the facts needed to tell a UV-wrap fault from a split artefact.
    if let Some(n) = std::env::var("WARP_TRIS").ok().and_then(|s| s.parse::<usize>().ok()) {
        let mut v: Vec<_> = gross_by_tri.into_iter().collect();
        v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
        let mut s = String::new();
        for (id, (px, worst)) in v.into_iter().take(n) {
            let t = &tris[id as usize];
            let (us, vs) = (t.uv.map(|p| p[0]), t.uv.map(|p| p[1]));
            let span = |a: [f64; 3]| a.iter().cloned().fold(f64::MIN, f64::max) - a.iter().cloned().fold(f64::MAX, f64::min);
            s += &format!(
                "tri {id}: {px} gross px (worst {worst:.0} texels), tex {} dims {:?} flags {:#x}, u {:?} (span {}), v {:?} (span {}), pos {:?}\n",
                t.tex, dims[t.tex], t.flags, us, span(us), vs, span(vs), t.p
            );
        }
        std::fs::write(format!("{out}.grosstris.txt"), &s).unwrap();
    }
    let mut big = Img::new(W * 2, H * 2, [0, 0, 0]);
    big.blit(&img, 0, 0, 2);
    big.save(&format!("{out}_err.png"));
}

/// Grid of labelled images: `label=path` (PPM or PNG), scaled by SCALE.
fn sheet(args: &[String]) {
    let (out, cols, scale) = (&args[0], args[1].parse::<usize>().unwrap(), args[2].parse::<usize>().unwrap());
    let cells: Vec<(String, Img)> = args[3..]
        .iter()
        .map(|a| {
            let (l, p) = a.split_once('=').unwrap();
            (l.to_string(), Img::load(p))
        })
        .collect();
    let cw = cells.iter().map(|c| c.1.w).max().unwrap() * scale;
    let ch = cells.iter().map(|c| c.1.h).max().unwrap() * scale;
    let lab = 24;
    let rows = cells.len().div_ceil(cols);
    let mut img = Img::new(cols * (cw + 8) + 8, rows * (ch + lab + 8) + 8, [24, 24, 28]);
    for (n, (l, c)) in cells.iter().enumerate() {
        let (x, y) = ((8 + (n % cols) * (cw + 8)) as i32, (8 + (n / cols) * (ch + lab + 8)) as i32);
        img.text(x, y + 4, 3, [235, 235, 235], l);
        img.blit(c, x, y + lab as i32, scale);
    }
    img.save(out);
}

/// Pareto chart from sweep_results.txt lines: "name | ... = 12.29 fps ... | {json}".
fn chart(args: &[String]) {
    let (out, res) = (&args[0], std::fs::read_to_string(&args[1]).unwrap());
    let mut pts: Vec<(String, f64, f64, f64)> = Vec::new(); // name, fps, %>4, cracks
    for l in res.lines() {
        let f: Vec<&str> = l.split(" | ").collect();
        if f.len() < 3 || !f[2].starts_with('{') {
            continue;
        }
        let fps = f[1].split(" = ").nth(1).and_then(|s| s.split_whitespace().next()).and_then(|s| s.parse().ok());
        let get = |k: &str| {
            f[2].split(&format!("\"{k}\":")).nth(1).and_then(|s| s.split([',', '}']).next()).and_then(|s| s.parse::<f64>().ok())
        };
        if let (Some(fps), Some(p4), Some(cr)) = (fps, get("pct_gt4"), get("crack_px")) {
            pts.retain(|p| p.0 != f[0]);
            pts.push((f[0].to_string(), fps, p4, cr));
        }
    }
    let (w, h): (i32, i32) = (1200, 760);
    let (l, r, t, b): (i32, i32, i32, i32) = (110, 40, 70, 90);
    let (x0, x1) = (10.0, 22.0);
    let ymax = 22.0;
    let mut img = Img::new(w as usize, h as usize, [250, 250, 250]);
    let px = |fps: f64| l + ((fps - x0) / (x1 - x0) * (w - l - r) as f64) as i32;
    let py = |p: f64| (h - b) - (p / ymax * (h - t - b) as f64) as i32;
    for f in (x0 as i32)..=(x1 as i32) {
        img.line(px(f as f64), t, px(f as f64), h - b, 1, [225, 225, 225]);
        let s = f.to_string();
        img.text(px(f as f64) - img::text_width(&s, 3) / 2, h - b + 12, 3, [60, 60, 60], &s);
    }
    for p in (0..=22).step_by(2) {
        img.line(l, py(p as f64), w - r, py(p as f64), 1, [225, 225, 225]);
        let s = format!("{p}%");
        img.text(l - 12 - img::text_width(&s, 3), py(p as f64) - 7, 3, [60, 60, 60], &s);
    }
    img.line(l, h - b, w - r, h - b, 2, [60, 60, 60]);
    img.line(l, t, l, h - b, 2, [60, 60, 60]);
    img.text(l, 20, 4, [30, 30, 30], "KOKIRI VIEW: FPS VS % PIXELS WARPED > 4 TEXELS");
    img.text(w / 2 - 200, h - 40, 3, [60, 60, 60], "GAMEPLAY FPS (RIGHT IS FASTER)");
    img.text(l + 10, t + 10, 3, [60, 60, 60], "LOWER IS SHARPER");
    let colour = |n: &str| {
        if n.starts_with("orig") {
            [40, 90, 200]
        } else if n.contains("l768") {
            [230, 120, 20]
        } else if n.contains("l512") {
            [30, 160, 70]
        } else {
            [180, 40, 160]
        }
    };
    // runtime-only curve as a polyline
    let mut rt: Vec<&(String, f64, f64, f64)> = pts.iter().filter(|p| p.0.starts_with("orig")).collect();
    rt.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
    for p in rt.windows(2) {
        img.line(px(p[0].1), py(p[0].2), px(p[1].1), py(p[1].2), 3, [140, 170, 230]);
    }
    for (n, fps, p4, cr) in &pts {
        let c = colour(n);
        img.rect(px(*fps) - 7, py(*p4) - 7, 14, 14, c);
        let lab = format!("{} C{}", n.replace("u0_", "BAKE ").replace("orig_", "RUNTIME "), *cr as i64);
        img.text(px(*fps) + 12, py(*p4) - 7, 2, c, &lab);
    }
    let legend = [("RUNTIME SPLIT ONLY", [40, 90, 200]), ("BAKE L768", [230, 120, 20]), ("BAKE L512", [30, 160, 70]), ("OTHER", [180, 40, 160])];
    for (i, (s, c)) in legend.iter().enumerate() {
        let y = t + 40 + i as i32 * 22;
        img.rect(w - r - 260, y, 12, 12, *c);
        img.text(w - r - 240, y, 3, *c, s);
    }
    img.text(w - r - 260, t + 40 + 4 * 22, 2, [90, 90, 90], "W = RUNTIME WARP PX, C = CRACK PX");
    img.save(out);
}

/// Columns of a CSV with a header row, by name.
fn csv_cols(path: &str, names: &[&str]) -> Vec<Vec<i64>> {
    let s = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut lines = s.lines();
    let hdr: Vec<&str> = lines.next().unwrap().split(',').collect();
    let idx: Vec<usize> = names.iter().map(|n| hdr.iter().position(|h| h == n).unwrap_or_else(|| panic!("{path}: no {n}"))).collect();
    lines
        .map(|l| {
            let f: Vec<&str> = l.split(',').collect();
            idx.iter().map(|&i| f.get(i).and_then(|x| x.parse().ok()).unwrap_or(0)).collect()
        })
        .collect()
}

/// Rendered fps over port-1 polls [FROM, TO) from the frontend's route log
/// (display flips per vblank x 59.94, NTSC) plus the GPU's busy share.
fn fps(args: &[String]) {
    let (route, gpu, name) = (&args[0], &args[1], &args[2]);
    let (from, to) = (args.get(3).map_or(60, |s| s.parse().unwrap()), args.get(4).map_or(200, |s| s.parse().unwrap()));
    let rows = csv_cols(route, &["route_tick", "port1_polls", "display_start_changed", "bus_cycle_delta"]);
    let g: std::collections::HashMap<i64, i64> =
        csv_cols(gpu, &["route_tick", "gpu_cycles"]).into_iter().map(|r| (r[0], r[1])).collect();
    let t: Vec<&Vec<i64>> = rows.iter().filter(|r| r[1] >= from && r[1] < to).collect();
    let flips: i64 = t.iter().map(|r| r[2]).sum();
    let bus: i64 = t.iter().map(|r| r[3]).sum();
    let busy: i64 = t.iter().map(|r| g.get(&r[0]).copied().unwrap_or(0)).sum();
    println!(
        "{name}: {flips} frames / {} vblanks = {:.2} fps, GPU busy {:.1}%, game speed {:.0}%",
        t.len(),
        flips as f64 / t.len().max(1) as f64 * 59.94,
        100.0 * busy as f64 / bus.max(1) as f64,
        // One poll is one simulation tick, 3 vblanks at the N64's 20 Hz.
        100.0 * ((to - from) * 3) as f64 / t.len().max(1) as f64
    );
}

/// Aggregate `--pc-sample-log` counts per function from a linker map.
fn pcmap(args: &[String]) {
    let map = std::fs::read_to_string(&args[0]).unwrap();
    let mut syms: Vec<(u64, u64, String)> = Vec::new();
    for l in map.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 5 || f[0].len() < 8 || f[1].len() < 8 {
            continue;
        }
        let (Ok(vma), Ok(_), Ok(size)) = (u64::from_str_radix(f[0], 16), u64::from_str_radix(f[1], 16), u64::from_str_radix(f[2], 16)) else {
            continue;
        };
        if f[3].parse::<u64>().is_err() {
            continue;
        }
        let name = f[4..].join(" ");
        if size > 0 && !name.starts_with('.') && !name.starts_with('/') && !name[..2.min(name.len())].contains(':') {
            syms.push((vma, size, name));
        }
    }
    syms.sort();
    let mut agg: std::collections::HashMap<String, u64> = Default::default();
    let mut tot = 0;
    for l in std::fs::read_to_string(&args[1]).unwrap().lines().filter(|l| !l.starts_with("pc")) {
        let f: Vec<&str> = l.split(',').collect();
        let (pc, n) = (u64::from_str_radix(f[0].trim_start_matches("0x"), 16).unwrap(), f[1].parse::<u64>().unwrap());
        tot += n;
        let i = syms.partition_point(|s| s.0 <= pc);
        let name = if i > 0 && pc < syms[i - 1].0 + syms[i - 1].1 { syms[i - 1].2.clone() } else { "?".into() };
        *agg.entry(name).or_default() += n;
    }
    let mut v: Vec<_> = agg.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    for (name, n) in v.iter().take(args.get(2).map_or(25, |s| s.parse().unwrap())) {
        println!("{:5.1}%  {}", 100.0 * *n as f64 / tot as f64, &name[..name.len().min(110)]);
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("warp") if a.len() == 5 => warp(&a[1..]),
        Some("sheet") if a.len() >= 5 => sheet(&a[1..]),
        Some("chart") if a.len() == 3 => chart(&a[1..]),
        Some("fps") if a.len() >= 4 => fps(&a[1..]),
        Some("pcmap") if a.len() >= 3 => pcmap(&a[1..]),
        Some("disasm") if a.len() >= 4 => disasm(&a[1..]),
        Some("compare") if a.len() >= 3 => parity::compare(&a[1..]),
        Some("framediff") if a.len() >= 3 => parity::framediff(&a[1..]),
        Some("tourpair") if a.len() >= 3 => parity::tourpair(&a[1..]),
        Some("topng") if a.len() >= 2 => parity::topng(&a[1..]),
        Some("jitter") if a.len() >= 3 => jitter::run(&a[1..]),
        Some("predict") if a.len() >= 4 => jitter::predict(&a[1..]),
        Some("modelsheet") if a.len() >= 4 => parity::modelsheet(&a[1..]),
        _ => {
            eprintln!("usage: warpcheck warp ROOM.prm VIEW DRAWS.csv OUT | sheet OUT.png COLS SCALE label=img.. | chart OUT.png RESULTS.txt | fps ROUTE.csv GPU.csv NAME [FROM TO] | pcmap MAP PCS.csv [N] | disasm EXE MAP SYMBOL [PCS.csv] | compare REF OURS [OUT.png] [WxH] | framediff OUT_DIR REF:OURS:LABEL.. | tourpair DIR OUT_PREFIX [TOL] | topng IN.ppm [OUT.png] | modelsheet OUT_DIR PREVIEW_DIR MODEL..");
            std::process::exit(2);
        }
    }
}

/// `disasm EXE MAP SYMBOL [PCS.csv] [CONTEXT]`: the instructions of every
/// function whose map name contains SYMBOL, each with its PC-sample count from
/// the profile (`pc,samples` CSV) so the hot lines show. EXE is the flat PS-EXE
/// (0x800 header, text address at +0x18).
fn disasm(args: &[String]) {
    let exe = std::fs::read(&args[0]).unwrap();
    let load = rd32(&exe, 0x18);
    let map = std::fs::read_to_string(&args[1]).unwrap();
    let want = &args[2];
    let mut counts: std::collections::HashMap<u32, u64> = Default::default();
    if let Some(p) = args.get(3) {
        for l in std::fs::read_to_string(p).unwrap().lines().skip(1) {
            let f: Vec<&str> = l.split(',').collect();
            if f.len() >= 2 {
                if let (Ok(pc), Ok(n)) = (u32::from_str_radix(f[0].trim_start_matches("0x"), 16), f[1].parse::<u64>()) {
                    *counts.entry(pc).or_default() += n;
                }
            }
        }
    }
    for l in map.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 5 || f[0].len() < 8 {
            continue;
        }
        let (Ok(vma), Ok(size)) = (u32::from_str_radix(f[0], 16), u32::from_str_radix(f[2], 16)) else { continue };
        let name = f[4..].join(" ");
        if f[3].parse::<u64>().is_err() || size == 0 || name.starts_with('.') || !name.contains(want.as_str()) {
            continue;
        }
        let total: u64 = (vma..vma + size).step_by(4).map(|a| counts.get(&a).copied().unwrap_or(0)).sum();
        println!("== {name} @ {vma:08x} size {size} samples {total}");
        let off = (vma - load) as usize + 0x800;
        let end = (off + size as usize).min(exe.len());
        psx_disasm::objdump_listing(&exe[off..end], vma, |pc, _w, insn| {
            let n = counts.get(&pc).copied().unwrap_or(0);
            let text = insn.map_or(".word".to_string(), |i| format!("{} {}", i.mnemonic, i));
            println!("{pc:08x} {n:6}  {text}");
        });
    }
}
