//! tex4bit: study of collapsing the cooked 8-bit textures to 16 colours.
//!
//!   tex4bit inventory <data-dir>
//!   tex4bit study <data-dir> <out-dir> [--dither <strength>]
//!   tex4bit rewrite <data-dir> <out-data-dir> <ids-file> [--dither <strength>]
//!
//! Works on the cooked `.psxt` blobs, so "the 8-bit original" is exactly what the game ships.

mod color;
mod page;
mod panorama;
mod psxt;
mod quant;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use color::{delta_e, lab_of, ssim_wrap, Lab};
use psxt::{parse_prm, scan_any, walk, Blob};

/// One distinct 8-bit texture (identical blobs in several files merge).
pub struct Entry {
    pub id: String,
    pub blob: Blob,
    /// `file#index` for every place it sits.
    pub locs: Vec<String>,
    /// `base` or `mipN of <base id>` .
    pub role: String,
    pub tris: usize,
    pub area: f64,
    pub texel_area: f64,
    pub area_pct: f64,
}

fn rel(data: &Path, p: &Path) -> String {
    p.strip_prefix(data)
        .unwrap_or(p)
        .to_string_lossy()
        .into_owned()
}

/// Gather every 8-bit texture below `data`.
fn gather(data: &Path) -> (Vec<Entry>, BTreeMap<String, (usize, usize, usize)>) {
    let mut by_hash: BTreeMap<u64, Entry> = BTreeMap::new();
    let mut order: Vec<u64> = Vec::new();
    // per file: (8-bit count, 4-bit count, 15-bit count)
    let mut depths: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut mip_of: BTreeMap<u64, (u64, usize)> = BTreeMap::new();
    for path in walk(data) {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let blobs = scan_any(&path, &bytes);
        if blobs.is_empty() {
            continue;
        }
        let name = rel(data, &path);
        let prm = parse_prm(&bytes);
        let d = depths.entry(name.clone()).or_insert((0, 0, 0));
        // Table index of each blob when the file is a PRM.
        let idx_of = |b: &Blob| -> Option<usize> {
            let p = prm.as_ref()?;
            if b.kind != "psxt" {
                return None;
            }
            p.table
                .iter()
                .position(|&(off, len, _)| p.tex_start + off == b.offset && len == b.len)
        };
        let mut hash_of_idx: BTreeMap<usize, u64> = BTreeMap::new();
        for b in &blobs {
            match b.depth {
                8 => d.0 += 1,
                4 => d.1 += 1,
                _ => d.2 += 1,
            }
            if let Some(i) = idx_of(b) {
                hash_of_idx.insert(i, b.hash());
            }
        }
        if let Some(p) = &prm {
            let area_total: f64 = p.area.iter().sum::<f64>().max(1.0);
            for (i, &(_, _, mips)) in p.table.iter().enumerate() {
                for (l, &m) in mips.iter().enumerate() {
                    if m != 0xFF {
                        if let (Some(&mh), Some(&bh)) =
                            (hash_of_idx.get(&(m as usize)), hash_of_idx.get(&i))
                        {
                            mip_of.insert(mh, (bh, l + 1));
                        }
                    }
                }
            }
            for b in blobs.iter().filter(|b| b.depth == 8) {
                let h = b.hash();
                let i = idx_of(b);
                let e = by_hash.entry(h).or_insert_with(|| {
                    order.push(h);
                    Entry {
                        id: format!("{:08x}", h as u32),
                        blob: b.clone(),
                        locs: Vec::new(),
                        role: "base".into(),
                        tris: 0,
                        area: 0.0,
                        texel_area: 0.0,
                        area_pct: 0.0,
                    }
                });
                e.locs.push(match (b.kind, i) {
                    ("psxt", Some(i)) => format!("{name}#{i}"),
                    ("psxt", None) => format!("{name}@{}", b.offset),
                    _ => format!("{name}#{}", b.slot),
                });
                if let Some(i) = i {
                    e.tris += p.tris[i];
                    e.area += p.area[i];
                    e.texel_area += p.texel_area[i];
                    e.area_pct += 100.0 * p.area[i] / area_total;
                }
            }
        } else {
            for b in blobs.iter().filter(|b| b.depth == 8) {
                let h = b.hash();
                let e = by_hash.entry(h).or_insert_with(|| {
                    order.push(h);
                    Entry {
                        id: format!("{:08x}", h as u32),
                        blob: b.clone(),
                        locs: Vec::new(),
                        role: "base".into(),
                        tris: 0,
                        area: 0.0,
                        texel_area: 0.0,
                        area_pct: 0.0,
                    }
                });
                e.locs.push(match b.kind {
                    "psxt" => format!("{name}@{}", b.offset),
                    _ => format!("{name}#{}", b.slot),
                });
            }
        }
    }
    let ids: BTreeMap<u64, String> = by_hash.iter().map(|(h, e)| (*h, e.id.clone())).collect();
    let mut out = Vec::new();
    for h in order {
        let mut e = by_hash.remove(&h).unwrap();
        if let Some((bh, lvl)) = mip_of.get(&h) {
            e.role = format!(
                "mip{lvl} of {}",
                ids.get(bh).cloned().unwrap_or_else(|| "4-bit base".into())
            );
        }
        out.push(e);
    }
    (out, depths)
}

fn colours_used(b: &Blob) -> (usize, bool, usize) {
    let idx = b.indices();
    let mut seen = std::collections::BTreeSet::new();
    let mut set = std::collections::BTreeSet::new();
    let mut trans = false;
    for &i in &idx {
        let c = b.clut.get(usize::from(i)).copied().unwrap_or(0);
        seen.insert(i);
        if c == 0 {
            trans = true;
        } else {
            set.insert(c & 0x7FFF);
        }
    }
    (set.len(), trans, seen.len())
}

fn inventory(data: &Path) {
    let (entries, depths) = gather(data);
    println!("files with textures (8-bit / 4-bit / 15-bit blobs):");
    for (f, (a, b, c)) in &depths {
        println!("  {f}\t{a}\t{b}\t{c}");
    }
    println!("\nid\tsize\tcolours\ttrans\trole\ttris\tarea%\tlocations");
    for e in &entries {
        let (n, t, _) = colours_used(&e.blob);
        println!(
            "{}\t{}x{}\t{}\t{}\t{}\t{}\t{:.2}\t{}",
            e.id,
            e.blob.width,
            e.blob.height,
            n,
            t as u8,
            e.role,
            e.tris,
            e.area_pct,
            e.locs.join(";")
        );
    }
    println!("\n{} distinct 8-bit textures", entries.len());
}

struct Score {
    mae: f64,
    mean: f64,
    p95: f64,
    max: f64,
    ssim: f64,
    blur: f64,
}

/// Convert back to colours: the decoded 15-bit colour per texel (0 = transparent).
fn decode(palette: &[u16], idx: &[u8]) -> Vec<u16> {
    idx.iter()
        .map(|&i| palette.get(usize::from(i)).copied().unwrap_or(0))
        .collect()
}

fn lab_img(px: &[u16]) -> Vec<Lab> {
    px.iter()
        .map(|&c| if c == 0 { [0.0; 3] } else { lab_of(c & 0x7FFF) })
        .collect()
}

fn blur3(l: &[Lab], w: usize, h: usize) -> Vec<Lab> {
    let mut o = vec![[0.0; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut s = [0.0; 3];
            for dy in 0..3 {
                for dx in 0..3 {
                    let i = ((y + h + dy - 1) % h) * w + (x + w + dx - 1) % w;
                    for j in 0..3 {
                        s[j] += l[i][j];
                    }
                }
            }
            o[y * w + x] = [s[0] / 9.0, s[1] / 9.0, s[2] / 9.0];
        }
    }
    o
}

fn score(orig: &[u16], conv: &[u16], w: usize, h: usize) -> Score {
    let (lo, lc) = (lab_img(orig), lab_img(conv));
    let mut des: Vec<f64> = Vec::new();
    let mut opaque = Vec::new();
    for i in 0..w * h {
        if orig[i] != 0 {
            des.push(delta_e(&lo[i], &lc[i]));
            opaque.push(i);
        }
    }
    des.sort_by(f64::total_cmp);
    let n = des.len().max(1);
    let mean = des.iter().sum::<f64>() / n as f64;
    let p95 = des
        .get(((n as f64) * 0.95) as usize)
        .copied()
        .unwrap_or(0.0)
        .min(des.last().copied().unwrap_or(0.0));
    let max = des.last().copied().unwrap_or(0.0);
    let mae = {
        let mut s = 0.0;
        for &i in &opaque {
            let (a, b) = (color::rgb_of(orig[i]), color::rgb_of(conv[i]));
            s += (0..3)
                .map(|k| (f64::from(a[k]) - f64::from(b[k])).abs())
                .sum::<f64>()
                / 3.0;
        }
        s / opaque.len().max(1) as f64
    };
    let (bo, bc) = (blur3(&lo, w, h), blur3(&lc, w, h));
    let blur = if opaque.is_empty() {
        0.0
    } else {
        opaque.iter().map(|&i| delta_e(&bo[i], &bc[i])).sum::<f64>() / opaque.len() as f64
    };
    // SSIM on Oklab lightness; transparent texels hold a constant.
    let luma = |l: &[Lab], px: &[u16]| -> Vec<f64> {
        l.iter()
            .zip(px)
            .map(|(v, &c)| if c == 0 { 0.5 } else { v[0] })
            .collect()
    };
    let ssim = ssim_wrap(&luma(&lo, orig), &luma(&lc, conv), w, h);
    Score {
        mae,
        mean,
        p95,
        max,
        ssim,
        blur,
    }
}

fn write_png(path: &Path, w: usize, h: usize, px: &[u16]) {
    let file = std::fs::File::create(path).expect("png create");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().expect("png header");
    let mut raw = Vec::with_capacity(w * h * 4);
    for &c in px {
        if c == 0 {
            raw.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let [r, g, b] = color::rgb_of(c);
            raw.extend_from_slice(&[r, g, b, 255]);
        }
    }
    wr.write_image_data(&raw).expect("png data");
}

fn sub_blob(b: &Blob, x0: usize, y0: usize, w: usize, h: usize) -> Blob {
    let src = b.indices();
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            px.push(src[(y0 + y) * b.width + x0 + x]);
        }
    }
    Blob {
        width: w,
        height: h,
        pixels: px,
        ..b.clone()
    }
}

/// Mean delta E when the texture is cut in two halves, each with its own 16 colours.
fn split_mean(b: &Blob) -> f64 {
    let mut best = f64::MAX;
    for (a, c) in [
        ((b.width / 2, b.height), (b.width / 2, 0)),
        ((b.width, b.height / 2), (0, b.height / 2)),
    ] {
        if a.0 < 4 || a.1 < 4 {
            continue;
        }
        let mut sum = 0.0;
        let mut cnt = 0usize;
        for (x0, y0) in [(0, 0), c] {
            let s = sub_blob(b, x0, y0, a.0, a.1);
            let conv = collapse_blob(&s, 0.0);
            let orig = decode(&s.clut, &s.indices());
            let cv = decode(&conv.palette, &conv.indices);
            let sc = score(&orig, &cv, a.0, a.1);
            let n = orig.iter().filter(|&&c| c != 0).count();
            sum += sc.mean * n as f64;
            cnt += n;
        }
        best = best.min(sum / cnt.max(1) as f64);
    }
    best
}

fn study(data: &Path, out: &Path, dither: f64) {
    let (entries, _) = gather(data);
    std::fs::create_dir_all(out.join("tex")).expect("mkdir");
    let mut tsv = String::from(
        "id\tname\tlocs\trole\tw\th\tcolours\ttrans\ttris\tarea\ttexel_area\tarea_pct\t\
         nd_mean\tnd_p95\tnd_max\tnd_ssim\tnd_blur\td_mean\td_p95\td_max\td_ssim\td_blur\t\
         split_mean\tvram8\tvram4\tnd_colours\tnd_mae\td_mae\tscale\n",
    );
    for e in &entries {
        let b = &e.blob;
        let (w, h) = (b.width, b.height);
        let (ncol, trans, _) = colours_used(b);
        let orig = decode(&b.clut, &b.indices());
        let nd = collapse_blob(b, 0.0);
        let dd = collapse_blob(b, dither);
        let (pn, pd) = (
            decode(&nd.palette, &nd.indices),
            decode(&dd.palette, &dd.indices),
        );
        let (sn, sd) = (score(&orig, &pn, w, h), score(&orig, &pd, w, h));
        let split = if w >= 8 && h >= 8 {
            split_mean(b)
        } else {
            f64::NAN
        };
        let mut strip = Vec::with_capacity(3 * w * h);
        for y in 0..h {
            for img in [&orig, &pn, &pd] {
                strip.extend_from_slice(&img[y * w..(y + 1) * w]);
            }
        }
        write_png(
            &out.join("tex").join(format!("{}.png", e.id)),
            3 * w,
            h,
            &strip,
        );
        let scale = (256 / w).clamp(1, 4);
        let name = e.locs[0].replace(".prm", "").replace('/', "_");
        let vram8 = w * h + 512;
        let vram4 = w * h / 2 + 32;
        let _ = writeln!(
            tsv,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.0}\t{:.0}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.4}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.4}\t{:.3}\t{:.3}\t{}\t{}\t{}\t{:.3}\t{:.3}\t{}",
            e.id, name, e.locs.join(";"), e.role, w, h, ncol, trans as u8, e.tris, e.area, e.texel_area,
            e.area_pct, sn.mean, sn.p95, sn.max, sn.ssim, sn.blur, sd.mean, sd.p95, sd.max, sd.ssim,
            sd.blur, split, vram8, vram4, nd.palette.len(), sn.mae, sd.mae, scale
        );
        eprintln!("{} {}x{} {} colours: nd mean {:.2} p95 {:.2} ssim {:.3} | dither mean {:.2} blur {:.2} vs {:.2}",
            e.id, w, h, ncol, sn.mean, sn.p95, sn.ssim, sd.mean, sd.blur, sn.blur);
    }
    std::fs::write(out.join("study.tsv"), tsv).expect("write tsv");
    rooms(data, out);
}

/// Rewrite every PRM below `data` into `outdata`, replacing the textures listed in `ids`.
fn rewrite(data: &Path, outdata: &Path, ids: &Path, dither: f64) {
    let want: std::collections::BTreeSet<String> = std::fs::read_to_string(ids)
        .expect("ids file")
        .lines()
        .map(|l| l.split_whitespace().next().unwrap_or("").to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let mut changed = 0usize;
    let mut saved = 0usize;
    for path in walk(data) {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Some(prm) = parse_prm(&bytes) else {
            // SKM actors and the title's TTL: convert in place, the descriptor says the new depth.
            let mut blobs = psxt::scan_skm(&path, &bytes);
            blobs.extend(psxt::scan_ttl(&path, &bytes));
            let swaps = psxt::skm_swap_targets(&bytes);
            let mut out = bytes.clone();
            let mut n = 0;
            let mut done_swaps: Vec<usize> = Vec::new();
            for b in blobs.iter().filter(|b| b.depth == 8) {
                if !want.contains(&format!("{:08x}", b.hash() as u32)) {
                    continue;
                }
                let c = collapse_blob(b, dither);
                let blob = psxt::build_4bit(b.width, b.height, &c.indices, &c.palette);
                let (px, clut) = (
                    &blob[28..28 + (b.width * b.height).div_ceil(2)],
                    &blob[blob.len() - 32..],
                );
                let at = b.offset;
                out[at..at + px.len()].copy_from_slice(px);
                out[at + px.len()..at + px.len() + 32].copy_from_slice(clut);
                out[b.desc_off + 4] = 0;
                out[b.desc_off + 5] = 16;
                if b.kind == "skm" && swaps.contains(&b.slot) {
                    done_swaps.push(b.slot);
                }
                n += 1;
            }
            if !done_swaps.is_empty() {
                out = rebuild_swaps(&out, &done_swaps, dither);
            }
            if n > 0 {
                let dest = outdata.join(path.strip_prefix(data).unwrap());
                std::fs::create_dir_all(dest.parent().unwrap()).ok();
                std::fs::write(&dest, out).expect("write");
                changed += n;
                eprintln!("rewrote {} ({n} textures in place)", dest.display());
            }
            continue;
        };
        let ntex = prm.table.len();
        let table_at = prm.tex_start - ntex * 12;
        let mut blobs: Vec<Vec<u8>> = Vec::new();
        let mut touched = false;
        for &(off, len, _) in &prm.table {
            let at = prm.tex_start + off;
            let orig = bytes[at..at + len].to_vec();
            let new = match psxt::parse_at(&bytes, at, &path) {
                Some(b) if b.depth == 8 && want.contains(&format!("{:08x}", b.hash() as u32)) => {
                    let c = collapse_blob(&b, dither);
                    touched = true;
                    changed += 1;
                    psxt::build_4bit(b.width, b.height, &c.indices, &c.palette)
                }
                _ => orig,
            };
            blobs.push(new);
        }
        if !touched {
            continue;
        }
        let mut out = bytes[..table_at].to_vec();
        let mut region: Vec<u8> = Vec::new();
        let mut table = Vec::new();
        for (i, b) in blobs.iter().enumerate() {
            while region.len() % 4 != 0 {
                region.push(0);
            }
            table.extend_from_slice(&(region.len() as u32).to_le_bytes());
            table.extend_from_slice(&(b.len() as u32).to_le_bytes());
            table.extend_from_slice(&prm.table[i].2);
            table.push(0);
            region.extend_from_slice(b);
        }
        out.extend_from_slice(&table);
        out.extend_from_slice(&region);
        saved += bytes.len().saturating_sub(out.len());
        let dest = outdata.join(path.strip_prefix(data).unwrap());
        std::fs::create_dir_all(dest.parent().unwrap()).ok();
        std::fs::write(&dest, out).expect("write prm");
        eprintln!("rewrote {}", dest.display());
    }
    eprintln!("{changed} textures converted, {saved} file bytes saved");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dither = args
        .iter()
        .position(|a| a == "--dither")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(1.0);
    let p = |i: usize| PathBuf::from(args.get(i).expect("missing argument"));
    match args.get(1).map(String::as_str) {
        Some("inventory") => inventory(&p(2)),
        Some("study") => study(&p(2), &p(3), dither),
        Some("rewrite") => rewrite(&p(2), &p(3), &p(4), dither),
        Some("page") => page::build(&p(2), &p(3)),
        Some("pano") => pano(&p(2)),
        Some("view") => view(&p(2), p(3).to_string_lossy().parse().unwrap(), &p(4)),
        Some("panoimg") => panoimg(&p(2), &p(3)),
        Some("rooms") => rooms(&p(2), &p(3)),
        Some("diff") => diff(&p(2), &p(3), &p(4)),
        _ => eprintln!("usage: tex4bit inventory|study|rewrite|page ..."),
    }
}

/// Per-PRM texture budget: 4-bit and 8-bit texel totals and the ids of the 8-bit textures.
fn rooms(data: &Path, out: &Path) {
    let mut tsv = String::from("file\tn4\ttexels4\tn8\ttexels8\tids8\n");
    for path in walk(data) {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if parse_prm(&bytes).is_none() {
            continue;
        }
        let (mut n4, mut t4, mut n8, mut t8) = (0, 0, 0, 0);
        let mut ids = Vec::new();
        for b in psxt::scan_file(&path, &bytes) {
            match b.depth {
                4 => {
                    n4 += 1;
                    t4 += b.width * b.height;
                }
                8 => {
                    n8 += 1;
                    t8 += b.width * b.height;
                    ids.push(format!("{:08x}:{}", b.hash() as u32, b.width * b.height));
                }
                _ => {}
            }
        }
        let _ = writeln!(
            tsv,
            "{}\t{n4}\t{t4}\t{n8}\t{t8}\t{}",
            rel(data, &path),
            ids.join(",")
        );
    }
    std::fs::write(out.join("rooms.tsv"), tsv).expect("write rooms");
}

fn read_png(path: &Path) -> (usize, usize, Vec<u8>) {
    let dec = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(path).expect("open png"),
    ));
    let mut rd = dec.read_info().expect("png info");
    let mut buf = vec![0; rd.output_buffer_size().expect("png size")];
    let info = rd.next_frame(&mut buf).expect("png frame");
    let ch = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        other => panic!("unsupported png colour type {other:?}"),
    };
    let (w, h) = (info.width as usize, info.height as usize);
    let mut rgb = Vec::with_capacity(w * h * 3);
    for p in buf[..w * h * ch].chunks(ch) {
        rgb.extend_from_slice(&p[..3]);
    }
    (w, h, rgb)
}

/// `tex4bit diff a.png b.png out.png`: amplified absolute difference and a one-line summary.
fn diff(a: &Path, b: &Path, out: &Path) {
    let (w, h, pa) = read_png(a);
    let (w2, h2, pb) = read_png(b);
    assert_eq!((w, h), (w2, h2), "frame sizes differ");
    let mut raw = Vec::with_capacity(w * h * 3);
    let (mut sum, mut changed, mut peak) = (0u64, 0usize, 0u8);
    for (x, y) in pa.chunks(3).zip(pb.chunks(3)) {
        let d: Vec<u8> = (0..3).map(|k| x[k].abs_diff(y[k])).collect();
        let m = *d.iter().max().unwrap();
        sum += d.iter().map(|&v| u64::from(v)).sum::<u64>();
        if m > 0 {
            changed += 1;
        }
        peak = peak.max(m);
        raw.extend(d.iter().map(|&v| v.saturating_mul(8)));
    }
    let file = std::fs::File::create(out).expect("create diff");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .expect("hdr")
        .write_image_data(&raw)
        .expect("data");
    println!(
        "{:.2}% of pixels differ, mean abs {:.3} per channel, peak {}",
        100.0 * changed as f64 / (w * h) as f64,
        sum as f64 / (w * h * 3) as f64,
        peak
    );
}

/// Per-texel 15-bit colours of an 8-bit blob (0x0000 transparent).
fn blob_colors(b: &Blob) -> Vec<u16> {
    b.indices()
        .iter()
        .map(|&i| b.clut[usize::from(i)])
        .collect()
}

fn collapse_blob(b: &Blob, dither: f64) -> quant::Conv {
    quant::collapse_colors(&blob_colors(b), b.width, b.height, dither)
}

/// `tex4bit pano <data-dir>`: error of each panorama face for 1, 2 and 4 panels per axis.
fn pano(data: &Path) {
    for path in walk(data) {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        for (f, b) in psxt::scan_oshp(&path, &bytes).iter().enumerate() {
            let orig = blob_colors(b);
            for p in [1usize, 2, 4] {
                let cut = panorama::cut(&orig, p);
                let conv: Vec<u16> = (0..orig.len())
                    .map(|i| {
                        let (x, y) = (i % 256, i / 256);
                        cut.palettes[cut.palette_of(x, y) * 16 + usize::from(cut.indices[i])]
                    })
                    .collect();
                let s = score(&orig, &conv, 256, 256);
                println!(
                    "{} face {f} panels {}x{}: mean dE {:.2} p95 {:.2} max {:.2} ssim {:.4}",
                    rel(data, &path),
                    p,
                    p,
                    s.mean,
                    s.p95,
                    s.max,
                    s.ssim
                );
            }
        }
    }
}

/// Rewrite an SKM's swap trailer after the base textures in `slots` went 4-bit: each alternate
/// of those slots (8-bit pixels + a CLUT of the base's old size) is collapsed to 16 colours too,
/// and the records are laid out again from the same start (they shrink, so the file does).
fn rebuild_swaps(skm: &[u8], slots: &[usize], dither: f64) -> Vec<u8> {
    let rd16 = |o: usize| usize::from(u16::from_le_bytes([skm[o], skm[o + 1]]));
    let rd32 = |o: usize| u32::from_le_bytes([skm[o], skm[o + 1], skm[o + 2], skm[o + 3]]) as usize;
    let len = skm.len();
    let (recs, count) = (rd32(len - 12), rd16(len - 8));
    let (num_tex, tex_start) = (rd16(6), rd32(16));
    let mut heads = Vec::new();
    let mut data = Vec::new();
    let data_base = recs + count * 8;
    for r in 0..count {
        let (slot, alts, mut at) = (
            rd16(recs + r * 8),
            rd16(recs + r * 8 + 2),
            rd32(recs + r * 8 + 4),
        );
        let d = tex_start + slot * 12;
        assert!(slot < num_tex);
        let (w, h) = (rd16(d), rd16(d + 2));
        heads.extend_from_slice(&(slot as u16).to_le_bytes());
        heads.extend_from_slice(&(alts as u16).to_le_bytes());
        heads.extend_from_slice(&((data_base + data.len()) as u32).to_le_bytes());
        for _ in 0..alts {
            let (pb, ce) = (rd32(at), rd32(at + 4));
            let px = &skm[at + 8..at + 8 + pb];
            let clut_at = at + 8 + (pb + 3) / 4 * 4;
            let clut: Vec<u16> = (0..ce).map(|i| rd16(clut_at + i * 2) as u16).collect();
            at = clut_at + (ce * 2 + 3) / 4 * 4;
            if slots.contains(&slot) {
                // The original base was 8-bit with `ce` entries: the alternate is the same size.
                let colors: Vec<u16> = px
                    .iter()
                    .map(|&i| clut.get(usize::from(i)).copied().unwrap_or(0))
                    .collect();
                let conv = quant::collapse_colors(&colors, w, h, dither);
                let blob = psxt::build_4bit(w, h, &conv.indices, &conv.palette);
                let packed = &blob[28..28 + (w * h).div_ceil(2)];
                data.extend_from_slice(&(packed.len() as u32).to_le_bytes());
                data.extend_from_slice(&16u32.to_le_bytes());
                data.extend_from_slice(packed);
                while data.len() % 4 != 0 {
                    data.push(0);
                }
                data.extend_from_slice(&blob[blob.len() - 32..]);
            } else {
                data.extend_from_slice(&(pb as u32).to_le_bytes());
                data.extend_from_slice(&(ce as u32).to_le_bytes());
                data.extend_from_slice(px);
                while data.len() % 4 != 0 {
                    data.push(0);
                }
                for &c in &clut {
                    data.extend_from_slice(&c.to_le_bytes());
                }
                while data.len() % 4 != 0 {
                    data.push(0);
                }
            }
        }
    }
    let mut out = skm[..recs].to_vec();
    out.extend_from_slice(&heads);
    out.extend_from_slice(&data);
    out.extend_from_slice(&(recs as u32).to_le_bytes());
    out.extend_from_slice(&(count as u16).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(b"SWAP");
    out
}

/// `tex4bit view <skm-file> <slot> <out.png>`: one SKM texture, as cooked, at 4x.
fn view(file: &Path, slot: usize, out: &Path) {
    let bytes = std::fs::read(file).expect("read");
    let b = psxt::scan_skm(file, &bytes)
        .into_iter()
        .find(|b| b.slot == slot)
        .expect("slot");
    let px: Vec<u16> = blob_colors(&b);
    let (w, h) = (b.width, b.height);
    let mut big = Vec::with_capacity(w * h * 16);
    for y in 0..h * 4 {
        for x in 0..w * 4 {
            big.push(px[(y / 4) * w + x / 4]);
        }
    }
    write_png(out, w * 4, h * 4, &big);
    println!("{}x{} depth {} clut {}", w, h, b.depth, b.clut.len());
}

/// `tex4bit panoimg <old-data-dir> <out-dir>`: every panorama face of the 8-bit data as a strip
/// (8-bit original, one 16-colour palette, 4 x 4 panels), `pano-<file>-<face>.png`, plus a line
/// of scores per face in `pano.tsv`.
fn panoimg(data: &Path, out: &Path) {
    std::fs::create_dir_all(out.join("tex")).expect("mkdir");
    let mut tsv = String::from("name\tone_mean\tone_p95\tpanel_mean\tpanel_p95\n");
    for path in walk(data) {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        for (f, b) in psxt::scan_oshp(&path, &bytes).iter().enumerate() {
            let orig = blob_colors(b);
            let one = quant::collapse_colors(&orig, 256, 256, 0.0);
            let one_px: Vec<u16> = one
                .indices
                .iter()
                .map(|&i| one.palette[usize::from(i)])
                .collect();
            let cut = panorama::cut(&orig, 4);
            let panel_px: Vec<u16> = (0..orig.len())
                .map(|i| {
                    cut.palettes[cut.palette_of(i % 256, i / 256) * 16 + usize::from(cut.indices[i])]
                })
                .collect();
            let mut strip = Vec::with_capacity(3 * orig.len());
            for y in 0..256 {
                for img in [&orig, &one_px, &panel_px] {
                    strip.extend_from_slice(&img[y * 256..(y + 1) * 256]);
                }
            }
            let name = format!("pano-{stem}-{f}");
            write_png(
                &out.join("tex").join(format!("{name}.png")),
                768,
                256,
                &strip,
            );
            let (s1, sp) = (
                score(&orig, &one_px, 256, 256),
                score(&orig, &panel_px, 256, 256),
            );
            let _ = writeln!(
                tsv,
                "{name}\t{:.3}\t{:.3}\t{:.3}\t{:.3}",
                s1.mean, s1.p95, sp.mean, sp.p95
            );
        }
    }
    std::fs::write(out.join("pano.tsv"), tsv).expect("write pano.tsv");
}
