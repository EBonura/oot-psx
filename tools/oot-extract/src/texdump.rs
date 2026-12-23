//! Offline texture-parity dump (`--dump-textures <dir>`).
//!
//! For every texture a room (or object model) samples, writes the N64 truth
//! (the RDP's own RGBA8 decode, [`texture::decode_rgba`]) next to the cooked PS1
//! result (index -> CLUT -> RGBA8, [`texture::cooked_rgba`]) as PNGs, plus a
//! per-texture metric line and a summary. This is the objective yardstick for
//! every cook change: PSNR / mean absolute error over the texels the N64 draws
//! opaque, and the alpha-mask mismatch count.
//!
//! It also prints the RDP state each texture was drawn with (decoded combiner,
//! render-mode flags, prim/env colours) and the surface stats the DL walker
//! collects (floorness, texel density), which the cook policy consumes.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::dl::TexUsage;
use crate::model::Ps1Texture;
use crate::rom::Segments;
use crate::texture::{cooked_rgba, decode_rgba, Rgba8, TexInfo};

/// Per-texture parity metrics.
#[derive(Clone, Copy, Debug, Default)]
pub struct TexMetrics {
    /// Texels the N64 draws opaque (alpha >= 128) that are compared.
    pub opaque: usize,
    /// Mean absolute RGB error (8-bit units) over the compared texels.
    pub mae: f64,
    /// PSNR (dB) of RGB over the compared texels (99.0 when identical).
    pub psnr: f64,
    /// Texels whose alpha mask disagrees (N64 opaque vs PS1 transparent, or the
    /// reverse), counted only when the cooked texture has a transparent entry
    /// (otherwise the PS1 texture is opaque by policy and alpha is not judged).
    pub alpha_mismatch: usize,
}

/// Bilinear sample of an RGBA8 texture at texel-space (fx, fy) (texel centres at
/// integer + 0.5), wrap/clamp per axis. Alpha is sampled like the colours.
fn bilinear(img: &[Rgba8], w: usize, h: usize, fx: f64, fy: f64, wrap_x: bool, wrap_y: bool) -> [f64; 4] {
    let sx = fx - 0.5;
    let sy = fy - 0.5;
    let x0 = sx.floor();
    let y0 = sy.floor();
    let tx = sx - x0;
    let ty = sy - y0;
    let ix = |x: f64| -> usize {
        let x = x as i64;
        if wrap_x {
            x.rem_euclid(w as i64) as usize
        } else {
            x.clamp(0, w as i64 - 1) as usize
        }
    };
    let iy = |y: f64| -> usize {
        let y = y as i64;
        if wrap_y {
            y.rem_euclid(h as i64) as usize
        } else {
            y.clamp(0, h as i64 - 1) as usize
        }
    };
    let p = |x: f64, y: f64| img[iy(y) * w + ix(x)];
    let (a, b, c, d) = (p(x0, y0), p(x0 + 1.0, y0), p(x0, y0 + 1.0), p(x0 + 1.0, y0 + 1.0));
    let mut out = [0f64; 4];
    for k in 0..4 {
        let top = a[k] as f64 * (1.0 - tx) + b[k] as f64 * tx;
        let bot = c[k] as f64 * (1.0 - tx) + d[k] as f64 * tx;
        out[k] = top * (1.0 - ty) + bot * ty;
    }
    out
}

/// PSNR of the cooked texture POINT-SAMPLED at 4x magnification against the N64
/// truth BILINEAR-sampled at 4x (how the RDP magnifies with G_TF_BILERP), over
/// the samples the N64 draws opaque. This is the yardstick for a level-0
/// prefilter: a texel grid that, point sampled, best matches the bilinear image.
pub fn measure_mag4(n64: &[Rgba8], w: usize, h: usize, cooked: &Ps1Texture, wrap_s: u8, wrap_t: u8) -> f64 {
    let (cw, ch, ps1) = cooked_rgba(cooked);
    if cw < w || ch < h {
        return 0.0;
    }
    let wrap_x = matches!(wrap_s, 0 | 1);
    let wrap_y = matches!(wrap_t, 0 | 1);
    let m = 4usize;
    let mut se = 0.0;
    let mut n = 0usize;
    for py in 0..h * m {
        for px in 0..w * m {
            let fx = (px as f64 + 0.5) / m as f64;
            let fy = (py as f64 + 0.5) / m as f64;
            let t = bilinear(n64, w, h, fx, fy, wrap_x, wrap_y);
            if t[3] < 128.0 {
                continue;
            }
            let c = ps1[(py / m) * cw + px / m];
            for k in 0..3 {
                let d = t[k] - c[k] as f64;
                se += d * d;
            }
            n += 1;
        }
    }
    if n == 0 {
        return 0.0;
    }
    let mse = se / (n as f64 * 3.0);
    if mse > 0.0 {
        10.0 * (255.0f64 * 255.0 / mse).log10()
    } else {
        99.0
    }
}

/// Compare the N64 truth against the cooked texture over the ORIGINAL w x h
/// (a MIRROR bake doubles the cooked texture; its top-left quadrant is the
/// source tile).
pub fn measure(n64: &[Rgba8], w: usize, h: usize, cooked: &Ps1Texture) -> TexMetrics {
    let (cw, ch, ps1) = cooked_rgba(cooked);
    let judge_alpha = cooked.clut.contains(&0x0000);
    let mut m = TexMetrics::default();
    let mut se: f64 = 0.0;
    let mut ae: f64 = 0.0;
    for y in 0..h.min(ch) {
        for x in 0..w.min(cw) {
            let a = n64[y * w + x];
            let b = ps1[y * cw + x];
            let n64_opaque = a[3] >= 128;
            if judge_alpha && n64_opaque != (b[3] != 0) {
                m.alpha_mismatch += 1;
            }
            if !n64_opaque {
                continue;
            }
            m.opaque += 1;
            for c in 0..3 {
                let d = a[c] as f64 - b[c] as f64;
                se += d * d;
                ae += d.abs();
            }
        }
    }
    if m.opaque > 0 {
        let mse = se / (m.opaque as f64 * 3.0);
        m.mae = ae / (m.opaque as f64 * 3.0);
        m.psnr = if mse > 0.0 {
            10.0 * (255.0f64 * 255.0 / mse).log10()
        } else {
            99.0
        };
    }
    m
}

pub(crate) fn write_png(path: &Path, w: usize, h: usize, rgba: &[Rgba8]) -> std::io::Result<()> {
    let file = File::create(path)?;
    let mut enc = png::Encoder::new(BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    let flat: Vec<u8> = rgba.iter().flat_map(|p| p.iter().copied()).collect();
    writer.write_image_data(&flat)?;
    Ok(())
}

/// Symbolic name of a colour-combiner input (per gbi.h `G_CCMUX_*`), for the
/// slot it sits in (the `0` / `1` / K4 / K5 aliases differ per slot).
fn cc_name(slot: char, v: u32) -> &'static str {
    match (slot, v) {
        (_, 0) => "COMBINED",
        (_, 1) => "TEXEL0",
        (_, 2) => "TEXEL1",
        (_, 3) => "PRIM",
        (_, 4) => "SHADE",
        (_, 5) => "ENV",
        ('a', 6) => "1",
        ('b', 6) => "CENTER",
        ('c', 6) => "SCALE",
        ('d', 6) => "1",
        ('a', 7) => "NOISE",
        ('b', 7) => "K4",
        ('c', 7) => "COMBINED_A",
        ('c', 8) => "TEXEL0_A",
        ('c', 9) => "TEXEL1_A",
        ('c', 10) => "PRIM_A",
        ('c', 11) => "SHADE_A",
        ('c', 12) => "ENV_A",
        ('c', 13) => "LOD_FRAC",
        ('c', 14) => "PRIM_LOD_FRAC",
        ('c', 15) => "K5",
        _ => "0",
    }
}

fn ac_name(slot: char, v: u32) -> &'static str {
    match (slot, v) {
        (_, 0) if slot == 'c' => "LOD_FRAC",
        (_, 0) => "COMBINED",
        (_, 1) => "TEXEL0",
        (_, 2) => "TEXEL1",
        (_, 3) => "PRIM",
        (_, 4) => "SHADE",
        (_, 5) => "ENV",
        ('c', 6) => "PRIM_LOD_FRAC",
        (_, 6) => "1",
        _ => "0",
    }
}

/// Decode a `G_SETCOMBINE` pair into `(a-b)*c+d` text for both cycles
/// (colour then alpha), e.g.
/// `c0: (TEXEL0-0)*SHADE+0 | (TEXEL0-0)*SHADE+0 ; c1: ...`.
pub fn combine_text(w0: u32, w1: u32) -> String {
    let a0 = (w0 >> 20) & 0xF;
    let c0 = (w0 >> 15) & 0x1F;
    let aa0 = (w0 >> 12) & 0x7;
    let ac0 = (w0 >> 9) & 0x7;
    let a1 = (w0 >> 5) & 0xF;
    let c1 = w0 & 0x1F;
    let b0 = (w1 >> 28) & 0xF;
    let b1 = (w1 >> 24) & 0xF;
    let aa1 = (w1 >> 21) & 0x7;
    let ac1 = (w1 >> 18) & 0x7;
    let d0 = (w1 >> 15) & 0x7;
    let ab0 = (w1 >> 12) & 0x7;
    let ad0 = (w1 >> 9) & 0x7;
    let d1 = (w1 >> 6) & 0x7;
    let ab1 = (w1 >> 3) & 0x7;
    let ad1 = w1 & 0x7;
    format!(
        "c0: ({}-{})*{}+{} | ({}-{})*{}+{} ; c1: ({}-{})*{}+{} | ({}-{})*{}+{}",
        cc_name('a', a0),
        cc_name('b', b0),
        cc_name('c', c0),
        cc_name('d', d0),
        ac_name('a', aa0),
        ac_name('b', ab0),
        ac_name('c', ac0),
        ac_name('d', ad0),
        cc_name('a', a1),
        cc_name('b', b1),
        cc_name('c', c1),
        cc_name('d', d1),
        ac_name('a', aa1),
        ac_name('b', ab1),
        ac_name('c', ac1),
        ac_name('d', ad1),
    )
}

/// Human-readable othermode_L flags (render mode + alpha compare).
pub fn othermode_text(w: u32) -> String {
    let mut f: Vec<&str> = Vec::new();
    match w & 3 {
        1 => f.push("AC_THRESHOLD"),
        3 => f.push("AC_DITHER"),
        _ => {}
    }
    if w & 0x0008 != 0 {
        f.push("AA");
    }
    if w & 0x0010 != 0 {
        f.push("Z_CMP");
    }
    if w & 0x0020 != 0 {
        f.push("Z_UPD");
    }
    if w & 0x0040 != 0 {
        f.push("IM_RD");
    }
    if w & 0x0080 != 0 {
        f.push("CLR_ON_CVG");
    }
    f.push(match (w >> 8) & 3 {
        0 => "CVG_CLAMP",
        1 => "CVG_WRAP",
        2 => "CVG_FULL",
        _ => "CVG_SAVE",
    });
    f.push(match (w >> 10) & 3 {
        0 => "ZMODE_OPA",
        1 => "ZMODE_INTER",
        2 => "ZMODE_XLU",
        _ => "ZMODE_DEC",
    });
    if w & 0x1000 != 0 {
        f.push("CVG_X_ALPHA");
    }
    if w & 0x2000 != 0 {
        f.push("ALPHA_CVG_SEL");
    }
    if w & 0x4000 != 0 {
        f.push("FORCE_BL");
    }
    let bl = |c: u32| -> String {
        let p = (c >> 12) & 3;
        let a = (c >> 8) & 3;
        let m = (c >> 4) & 3;
        let b = c & 3;
        let pm = ["CLR_IN", "CLR_MEM", "CLR_BL", "CLR_FOG"];
        let aa = ["A_IN", "A_FOG", "A_SHADE", "0"];
        let bb = ["1MA", "A_MEM", "1", "0"];
        format!("{}*{}+{}*{}", pm[p as usize], aa[a as usize], pm[m as usize], bb[b as usize])
    };
    // Blender: cycle 0 uses bits 30,26,22,18 (2 bits each); cycle 1 bits 28,24,20,16.
    let c0 = ((w >> 30) & 3) << 12 | ((w >> 26) & 3) << 8 | ((w >> 22) & 3) << 4 | ((w >> 18) & 3);
    let c1 = ((w >> 28) & 3) << 12 | ((w >> 24) & 3) << 8 | ((w >> 20) & 3) << 4 | ((w >> 16) & 3);
    format!("{} bl0={} bl1={}", f.join("|"), bl(c0), bl(c1))
}

fn fmt_name(fmt: u8, siz: u8) -> String {
    let f = match fmt {
        0 => "RGBA",
        2 => "CI",
        3 => "IA",
        4 => "I",
        _ => "?",
    };
    let s = match siz {
        0 => 4,
        1 => 8,
        2 => 16,
        _ => 32,
    };
    format!("{f}{s}")
}

/// Write the dump for one texture set. `label` prefixes the file names (e.g. the
/// room name). Returns the summary line.
pub fn dump(
    dir: &Path,
    label: &str,
    infos: &[TexInfo],
    usage: &[TexUsage],
    cooked: &[Ps1Texture],
    segs: &Segments,
) -> std::io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let csv_path = dir.join(format!("{label}.csv"));
    let mut csv = BufWriter::new(File::create(&csv_path)?);
    writeln!(
        csv,
        "id,fmt,w,h,wrap_s,wrap_t,baked,needs_alpha,ps1_bits,ps1_colors,opaque,mae,psnr,psnr_mag4,alpha_mismatch,tris,floorness,texel_density,combines,othermodes,prims,envs"
    )?;
    let mut sum_mae = 0.0;
    let mut sum_psnr = 0.0;
    let mut sum_mag4 = 0.0;
    let mut n_measured = 0usize;
    let mut worst: Vec<(f64, usize)> = Vec::new();
    let mut n4 = 0usize;
    let mut n8 = 0usize;
    let mut texels8 = 0usize;
    for (i, info) in infos.iter().enumerate() {
        let w = info.width as usize;
        let h = info.height as usize;
        let name = format!("{label}_{i:02}");
        let tex = &cooked[i];
        if tex.format == 0 {
            n4 += 1;
        } else {
            n8 += 1;
            texels8 += tex.width as usize * tex.height as usize;
        }
        let (cw, ch, ps1) = cooked_rgba(tex);
        write_png(&dir.join(format!("{name}_ps1.png")), cw, ch, &ps1)?;
        let (metrics, mag4, n64_ok) = match decode_rgba(info, segs, None) {
            Some(n64) => {
                write_png(&dir.join(format!("{name}_n64.png")), w, h, &n64)?;
                (
                    measure(&n64, w, h, tex),
                    measure_mag4(&n64, w, h, tex, info.wrap_s, info.wrap_t),
                    true,
                )
            }
            None => (TexMetrics::default(), 0.0, false),
        };
        if n64_ok && metrics.opaque > 0 {
            sum_mae += metrics.mae;
            sum_psnr += metrics.psnr;
            sum_mag4 += mag4;
            n_measured += 1;
            worst.push((metrics.psnr, i));
        }
        let u = usage.get(i).cloned().unwrap_or_default();
        let combines: Vec<String> = u
            .combines
            .iter()
            .map(|&(a, b)| combine_text(a, b))
            .collect();
        let others: Vec<String> = u.othermodes.iter().map(|&o| othermode_text(o)).collect();
        let prims: Vec<String> = u.prims.iter().map(|p| format!("{p:08X}")).collect();
        let envs: Vec<String> = u.envs.iter().map(|p| format!("{p:08X}")).collect();
        let colors = tex.clut.len();
        writeln!(
            csv,
            "{i},{},{w},{h},{},{},{},{},{},{colors},{},{:.2},{:.2},{:.2},{},{},{:.2},{:.3},\"{}\",\"{}\",\"{}\",\"{}\"",
            fmt_name(info.fmt, info.siz),
            info.wrap_s,
            info.wrap_t,
            info.baked.is_some() as u8,
            info.needs_alpha as u8,
            if tex.format == 0 { 4 } else { 8 },
            metrics.opaque,
            metrics.mae,
            metrics.psnr,
            mag4,
            metrics.alpha_mismatch,
            u.tris,
            u.floorness(),
            u.texel_density(),
            combines.join(" / "),
            others.join(" / "),
            prims.join(" "),
            envs.join(" "),
        )?;
    }
    worst.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let worst_txt: Vec<String> = worst
        .iter()
        .take(5)
        .map(|(p, i)| format!("#{i}:{p:.1}dB"))
        .collect();
    let summary = format!(
        "{label}: {} textures ({n4} 4-bit, {n8} 8-bit, {texels8} 8-bit texels); measured {n_measured}: mean MAE {:.2}, mean PSNR {:.2} dB, mean PSNR@4x-bilinear {:.2} dB; worst {}",
        infos.len(),
        if n_measured > 0 { sum_mae / n_measured as f64 } else { 0.0 },
        if n_measured > 0 { sum_psnr / n_measured as f64 } else { 0.0 },
        if n_measured > 0 { sum_mag4 / n_measured as f64 } else { 0.0 },
        worst_txt.join(" ")
    );
    let mut sf = File::create(dir.join(format!("{label}.summary.txt")))?;
    writeln!(sf, "{summary}")?;
    Ok(summary)
}
