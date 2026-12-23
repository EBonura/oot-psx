//! Perceptual colour maths: sRGB -> Oklab, colour difference, SSIM.

pub type Lab = [f64; 3];

/// ABGR1555 halfword to 8-bit RGB the way the GPU's 5-bit channels expand on the display.
pub fn rgb_of(c: u16) -> [u8; 3] {
    let e = |v: u16| ((v << 3) | (v >> 2)) as u8;
    [e(c & 31), e((c >> 5) & 31), e((c >> 10) & 31)]
}

fn lin(v: u8) -> f64 {
    let s = f64::from(v) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// Oklab of an 8-bit sRGB colour (L in 0..1, a/b about -0.4..0.4).
pub fn oklab(rgb: [u8; 3]) -> Lab {
    let (r, g, b) = (lin(rgb[0]), lin(rgb[1]), lin(rgb[2]));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

pub fn lab_of(c: u16) -> Lab {
    oklab(rgb_of(c))
}

/// Squared Oklab distance.
pub fn d2(a: &Lab, b: &Lab) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// Oklab delta E scaled by 100 (a just-noticeable difference is about 2).
pub fn delta_e(a: &Lab, b: &Lab) -> f64 {
    100.0 * d2(a, b).sqrt()
}

/// Mean structural similarity of two single-channel images with an 8x8 box window that wraps (the
/// textures tile). Windows shrink to the image when it is smaller than 8.
pub fn ssim_wrap(a: &[f64], b: &[f64], w: usize, h: usize) -> f64 {
    let (c1, c2) = (0.01f64.powi(2), 0.03f64.powi(2));
    let (ww, wh) = (8.min(w), 8.min(h));
    let n = (ww * wh) as f64;
    let mut total = 0.0;
    for y in 0..h {
        for x in 0..w {
            let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for dy in 0..wh {
                for dx in 0..ww {
                    let i = ((y + dy) % h) * w + (x + dx) % w;
                    let (p, q) = (a[i], b[i]);
                    sa += p;
                    sb += q;
                    saa += p * p;
                    sbb += q * q;
                    sab += p * q;
                }
            }
            let (ma, mb) = (sa / n, sb / n);
            let (va, vb, cov) = (saa / n - ma * ma, sbb / n - mb * mb, sab / n - ma * mb);
            total += ((2.0 * ma * mb + c1) * (2.0 * cov + c2))
                / ((ma * ma + mb * mb + c1) * (va + vb + c2));
        }
    }
    total / (w * h) as f64
}
