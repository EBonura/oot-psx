//! Frame parity against a reference capture: `compare` (SSIM + MSE + panel) and
//! `framediff` (UI-masked moon and horizon framing). Rust ports of
//! tools/n64ref/compare.py and tools/framediff.py, plus the image steps of
//! tools/modelcheck.sh (`topng`, `modelsheet`).

use crate::img::Img;

/// PIL-style bilinear resize (triangle filter, widened when shrinking).
fn resize(src: &Img, w: usize, h: usize) -> Img {
    let axis = |n_in: usize, n_out: usize| -> Vec<(usize, Vec<f64>)> {
        let scale = n_in as f64 / n_out as f64;
        let fscale = scale.max(1.0);
        let support = fscale;
        (0..n_out)
            .map(|o| {
                let center = (o as f64 + 0.5) * scale;
                let lo = ((center - support + 0.5).floor().max(0.0)) as usize;
                let hi = ((center + support + 0.5).floor() as usize).min(n_in);
                let mut ws: Vec<f64> = (lo..hi)
                    .map(|i| {
                        let x = ((i as f64 + 0.5 - center) / fscale).abs();
                        (1.0 - x).max(0.0)
                    })
                    .collect();
                let s: f64 = ws.iter().sum();
                ws.iter_mut().for_each(|v| *v /= s.max(1e-12));
                (lo, ws)
            })
            .collect()
    };
    let (ax, ay) = (axis(src.w, w), axis(src.h, h));
    // horizontal pass
    let mut tmp = vec![[0f64; 3]; w * src.h];
    for y in 0..src.h {
        for (x, (lo, ws)) in ax.iter().enumerate() {
            let mut acc = [0f64; 3];
            for (k, wt) in ws.iter().enumerate() {
                let p = src.px[y * src.w + lo + k];
                for c in 0..3 {
                    acc[c] += wt * p[c] as f64;
                }
            }
            tmp[y * w + x] = acc;
        }
    }
    let mut out = Img::new(w, h, [0, 0, 0]);
    for (y, (lo, ws)) in ay.iter().enumerate() {
        for x in 0..w {
            let mut acc = [0f64; 3];
            for (k, wt) in ws.iter().enumerate() {
                let p = tmp[(lo + k) * w + x];
                for c in 0..3 {
                    acc[c] += wt * p[c];
                }
            }
            out.px[y * w + x] = [0, 1, 2].map(|c| acc[c].round().clamp(0.0, 255.0) as u8);
        }
    }
    out
}

fn luma(i: &Img) -> Vec<f64> {
    i.px.iter().map(|p| (0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64) / 255.0).collect()
}

/// Mean SSIM over uniform win x win windows (Wang et al. constants).
fn ssim(a: &[f64], b: &[f64], w: usize, h: usize, win: usize) -> f64 {
    let (c1, c2) = (0.01f64.powi(2), 0.03f64.powi(2));
    // integral images for the five window sums
    let integ = |f: &dyn Fn(usize) -> f64| -> Vec<f64> {
        let mut s = vec![0.0; (w + 1) * (h + 1)];
        for y in 0..h {
            let mut row = 0.0;
            for x in 0..w {
                row += f(y * w + x);
                s[(y + 1) * (w + 1) + x + 1] = s[y * (w + 1) + x + 1] + row;
            }
        }
        s
    };
    let (sa, sb) = (integ(&|i| a[i]), integ(&|i| b[i]));
    let (saa, sbb, sab) = (integ(&|i| a[i] * a[i]), integ(&|i| b[i] * b[i]), integ(&|i| a[i] * b[i]));
    let rect = |s: &Vec<f64>, x: usize, y: usize| {
        s[(y + win) * (w + 1) + x + win] - s[y * (w + 1) + x + win] - s[(y + win) * (w + 1) + x] + s[y * (w + 1) + x]
    };
    let n = (win * win) as f64;
    let (mut total, mut count) = (0.0, 0usize);
    for y in 0..=h - win {
        for x in 0..=w - win {
            let (ma, mb) = (rect(&sa, x, y) / n, rect(&sb, x, y) / n);
            let va = rect(&saa, x, y) / n - ma * ma;
            let vb = rect(&sbb, x, y) / n - mb * mb;
            let cov = rect(&sab, x, y) / n - ma * mb;
            total += ((2.0 * ma * mb + c1) * (2.0 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2));
            count += 1;
        }
    }
    total / count as f64
}

/// `compare REF.png OURS.png [OUT.png] [WxH]`
pub fn compare(args: &[String]) {
    let (w, h) = args
        .get(3)
        .and_then(|s| s.split_once('x'))
        .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
        .unwrap_or((320usize, 240usize));
    let a = resize(&Img::load(&args[0]), w, h);
    let b = resize(&Img::load(&args[1]), w, h);
    let mse = a
        .px
        .iter()
        .zip(&b.px)
        .map(|(p, q)| (0..3).map(|c| ((p[c] as f64 - q[c] as f64) / 255.0).powi(2)).sum::<f64>())
        .sum::<f64>()
        / (w * h * 3) as f64;
    println!("SSIM(luma) = {:.4}   (1.0 = identical structure)", ssim(&luma(&a), &luma(&b), w, h, 11));
    println!("MSE(rgb)   = {mse:.4}   (0.0 = identical colour)");
    let out = args.get(2).map_or("compare.png", |s| s.as_str());
    let mut panel = Img::new(w * 3 + 8, h, [255, 255, 255]);
    let mut diff = Img::new(w, h, [0, 0, 0]);
    for i in 0..w * h {
        diff.px[i] = [0, 1, 2].map(|c| ((a.px[i][c] as f64 - b.px[i][c] as f64).abs() * 2.5).min(255.0) as u8);
    }
    panel.blit(&a, 0, 0, 1);
    panel.blit(&b, w as i32 + 4, 0, 1);
    panel.blit(&diff, 2 * (w as i32 + 4), 0, 1);
    panel.save(out);
    println!("wrote {out}  (ref | ours | diff)");
}

const TOP_MASK: usize = 24;
const BOT_MASK: usize = 40;

fn masked(path: &str) -> Vec<[f64; 3]> {
    let i = resize(&Img::load(path), 320, 240);
    let mut v: Vec<[f64; 3]> = i.px.iter().map(|p| [p[0] as f64, p[1] as f64, p[2] as f64]).collect();
    for (n, p) in v.iter_mut().enumerate() {
        let y = n / 320;
        if y < TOP_MASK || y >= 240 - BOT_MASK {
            *p = [0.0; 3];
        }
    }
    v
}

fn grey(v: &[[f64; 3]]) -> Vec<f64> {
    v.iter().map(|p| (p[0] + p[1] + p[2]) / 3.0).collect()
}

fn moon(a: &[[f64; 3]]) -> Option<(f64, f64, usize)> {
    let g = grey(a);
    let reg: Vec<f64> = g.iter().enumerate().map(|(n, &v)| if n / 320 >= 140 { 0.0 } else { v }).collect();
    let mx = reg.iter().cloned().fold(0.0, f64::max);
    if mx < 170.0 {
        return None;
    }
    let pts: Vec<(f64, f64)> = reg.iter().enumerate().filter(|(_, &v)| v >= mx - 25.0).map(|(n, _)| ((n % 320) as f64, (n / 320) as f64)).collect();
    if pts.len() < 6 {
        return None;
    }
    let k = pts.len() as f64;
    Some((pts.iter().map(|p| p.0).sum::<f64>() / k, pts.iter().map(|p| p.1).sum::<f64>() / k, pts.len()))
}

fn horizon(a: &[[f64; 3]]) -> (f64, f64) {
    let g = grey(a);
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for x in (0..320).step_by(8) {
        let mut best = (0.0f64, 0usize);
        for y in TOP_MASK..240 - BOT_MASK - 1 {
            let d = (g[(y + 1) * 320 + x] - g[y * 320 + x]).abs();
            if d > best.0 {
                best = (d, y);
            }
        }
        xs.push(x as f64);
        ys.push((TOP_MASK + (best.1 - TOP_MASK)) as f64);
    }
    let n = xs.len() as f64;
    let (sx, sy) = (xs.iter().sum::<f64>(), ys.iter().sum::<f64>());
    let sxx: f64 = xs.iter().map(|x| x * x).sum();
    let sxy: f64 = xs.iter().zip(&ys).map(|(x, y)| x * y).sum();
    let slope = (n * sxy - sx * sy) / (n * sxx - sx * sx);
    (slope, (sy - slope * sx) / n)
}

fn edges(a: &[[f64; 3]]) -> Vec<f64> {
    let g = grey(a);
    let e: Vec<f64> = (0..320 * 240)
        .map(|n| {
            let (x, y) = (n % 320, n / 320);
            let dx = if x > 0 { (g[n] - g[n - 1]).abs() } else { 0.0 };
            let dy = if y > 0 { (g[n] - g[n - 320]).abs() } else { 0.0 };
            dx.hypot(dy)
        })
        .collect();
    let m = e.iter().cloned().fold(1.0, f64::max);
    e.iter().map(|v| (v / m * 255.0).clamp(0.0, 255.0)).collect()
}

/// `framediff OUT_DIR REF.png:OURS.png:LABEL ...`
pub fn framediff(args: &[String]) {
    for arg in &args[1..] {
        let f: Vec<&str> = arg.split(':').collect();
        let (n, p) = (masked(f[0]), masked(f[1]));
        let (mn, mp) = (moon(&n), moon(&p));
        let ((sn, inn), (sp, ip)) = (horizon(&n), horizon(&p));
        let (en, ep) = (edges(&n), edges(&p));
        let mut ov = Img::new(320, 240, [0, 0, 0]);
        for i in 0..320 * 240 {
            ov.px[i] = [en[i] as u8, ep[i] as u8, 0];
        }
        ov.save(&format!("{}/ov_cs{}.png", args[0], f[2]));
        let d = match (mn, mp) {
            (Some(a), Some(b)) => format!("{:.1}", ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()),
            _ => "NA".into(),
        };
        let fm = |m: Option<(f64, f64, usize)>| m.map_or("None".to_string(), |m| format!("({:.0}, {:.0})", m.0, m.1));
        println!(
            "cs{}: moonN={} moonP={} dMoon={d}px | horizon icptN={inn:.0} icptP={ip:.0} (d={:.0}px) slopeN={sn:.2} slopeP={sp:.2} (d={:.2})",
            f[2],
            fm(mn),
            fm(mp),
            (inn - ip).abs(),
            (sn - sp).abs()
        );
    }
}

/// `topng IN.ppm [OUT.png]`: convert an emulator dump to PNG (OUT defaults to IN
/// with a .png extension).
pub fn topng(args: &[String]) {
    let out = args.get(1).cloned().unwrap_or_else(|| std::path::Path::new(&args[0]).with_extension("png").to_string_lossy().into_owned());
    Img::load(&args[0]).save(&out);
}

/// `modelsheet OUT_DIR PREVIEW_DIR MODEL_INDEX..` (tools/modelcheck.sh): per model,
/// the extractor's two reference rows (top 2560x960 of PREVIEW_DIR/<name>.png)
/// above the four PS1 captures OUT_DIR/ps1_<name>_v0..3.png, each resized 2x
/// nearest into 640x480 cells. Writes OUT_DIR/<name>_compare.png.
pub fn modelsheet(args: &[String]) {
    const NAMES: [&str; 7] = ["child_link", "adult_link", "kokiri_boy", "kokiri_girl", "zelda_rider", "impa_rider", "ganondorf_rider"];
    let (out, prev) = (&args[0], &args[1]);
    let (w, vh) = (2560usize, 480usize);
    for m in &args[2..] {
        let n = NAMES[m.parse::<usize>().expect("model index")];
        let mut sheet = Img::new(w, vh * 3, [0, 0, 0]);
        let refp = format!("{prev}/{n}.png");
        if std::path::Path::new(&refp).exists() {
            let r = Img::load(&refp);
            for y in 0..(vh * 2).min(r.h) {
                for x in 0..w.min(r.w) {
                    sheet.px[y * w + x] = r.px[y * r.w + x];
                }
            }
        } else {
            println!("missing reference {refp}");
        }
        for v in 0..4 {
            let cp = format!("{out}/ps1_{n}_v{v}.png");
            if !std::path::Path::new(&cp).exists() {
                continue;
            }
            let c = Img::load(&cp);
            // PIL NEAREST: the source index starts at half a step and accumulates
            // one double-precision step per destination pixel (truncated).
            let axis = |n_in: usize, n_out: usize| -> Vec<usize> {
                let step = n_in as f64 / n_out as f64;
                let mut at = step * 0.5;
                (0..n_out)
                    .map(|_| {
                        let i = (at as usize).min(n_in - 1);
                        at += step;
                        i
                    })
                    .collect()
            };
            let (xs, ys) = (axis(c.w, 640), axis(c.h, 480));
            for (y, &sy) in ys.iter().enumerate() {
                for (x, &sx) in xs.iter().enumerate() {
                    sheet.px[(vh * 2 + y) * w + v * 640 + x] = c.px[sy * c.w + sx];
                }
            }
        }
        let p = format!("{out}/{n}_compare.png");
        sheet.save(&p);
        println!("wrote {p}");
    }
}

/// Decode the culling tour's corner stamp (see main.rs `draw_overlay`): a white
/// sync square then 8 pose bits and 2 mode bits, MSB first. `None` if the sync
/// square is not white (a frame without the stamp, e.g. mid-load).
fn tour_stamp(img: &Img) -> Option<(u32, u32)> {
    let k = img.w as f64 / 320.0;
    let bit = |i: usize| {
        let (x, y) = (((2 + 8 * i + 3) as f64 * k) as usize, (5.0 * k) as usize);
        img.px[y * img.w + x].iter().map(|&c| c as u32).sum::<u32>() > 384
    };
    if !bit(0) {
        return None;
    }
    let mut v = 0u32;
    for i in 1..11 {
        v = v << 1 | bit(i) as u32;
    }
    Some((v >> 2, v & 3))
}

/// `tourpair DIR OUT_PREFIX [TOL]`: for every pose in DIR's tick-*.ppm frames,
/// diff the exact-cull frame (mode 0) and the legacy-cull frame (mode 2) against
/// the no-cull reference (mode 1), excluding the stamp. Prints one row per pose
/// with the number of pixels whose channel difference exceeds TOL (default 6),
/// and writes `OUT_PREFIX_<pose>_<exact|legacy>.png` (reference | culled | diff)
/// for each differing pair.
pub fn tourpair(args: &[String]) {
    let tol: i32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(6);
    let mut files: Vec<_> = std::fs::read_dir(&args[0])
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map_or(false, |e| e == "ppm"))
        .collect();
    files.sort();
    // pose -> [mode] -> (file, image); keep the latest frame of each window.
    let mut by: std::collections::BTreeMap<u32, [Option<Img>; 3]> = Default::default();
    for f in &files {
        let img = Img::load(f.to_str().unwrap());
        if let Some((p, m)) = tour_stamp(&img) {
            if m < 3 {
                by.entry(p).or_default()[m as usize] = Some(img);
            }
        }
    }
    let (mut tot_exact, mut tot_legacy, mut poses) = (0usize, 0usize, 0usize);
    for (pose, m) in &by {
        let Some(reference) = &m[1] else { continue };
        let diff = |o: &Img| -> (usize, Img) {
            let mut d = Img::new(o.w, o.h, [0, 0, 0]);
            let mut n = 0;
            for y in 0..o.h {
                for x in 0..o.w {
                    if y < 12 * o.h / 240 && x < 96 * o.w / 320 {
                        continue; // the stamp
                    }
                    let (a, b) = (reference.px[y * o.w + x], o.px[y * o.w + x]);
                    let md = (0..3).map(|c| (a[c] as i32 - b[c] as i32).abs()).max().unwrap();
                    if md > tol {
                        n += 1;
                        d.px[y * o.w + x] = [255, 64, 64];
                    }
                }
            }
            (n, d)
        };
        let mut row = format!("pose {pose:3}:");
        for (mi, name) in [(0usize, "exact"), (2, "legacy")] {
            match &m[mi] {
                Some(o) => {
                    let (n, d) = diff(o);
                    row += &format!(" {name}={n}");
                    if mi == 0 { tot_exact += n } else { tot_legacy += n }
                    if n > 0 {
                        let mut panel = Img::new(o.w * 3 + 8, o.h, [255, 255, 255]);
                        panel.blit(reference, 0, 0, 1);
                        panel.blit(o, o.w as i32 + 4, 0, 1);
                        panel.blit(&d, 2 * (o.w as i32 + 4), 0, 1);
                        panel.save(&format!("{}_{pose}_{name}.png", args[1]));
                    }
                }
                None => row += &format!(" {name}=NA"),
            }
        }
        poses += 1;
        println!("{row}");
    }
    println!("poses={poses} differing_pixels exact={tot_exact} legacy={tot_legacy} (tol {tol})");
}
