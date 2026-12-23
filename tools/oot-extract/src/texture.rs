//! N64 texel decode -> PS1 indexed textures (+ ABGR1555 CLUT).
//!
//! Pipeline (every format goes through the same path, so the cooked result is
//! measurable against one truth):
//!
//! 1. [`decode_rgba`]: the texel values the RDP samples (RGBA8, after its own
//!    5/4/3-bit component expansion; CI through the RGBA16 TLUT; I formats
//!    replicate intensity into alpha).
//! 2. [`to_ps1`]: RGBA8 -> ABGR1555. Alpha < 128 becomes the transparent
//!    0x0000 when the texture needs alpha (XLU/DEC tris, `CVG_X_ALPHA` cutouts,
//!    alpha-compare, or a TLUT with alpha-0 entries); every opaque texel carries
//!    the STP bit (0x8000) so a semi-transparent primitive actually blends it
//!    (the PS1 GPU only blends texels with STP set; STP is ignored on opaque
//!    primitives, so setting it everywhere is always safe). 8 -> 5 bit is
//!    rounded, which is exact for RGBA16/CI sources.
//! 3. [`index`]: palette. <= 16 distinct colours -> exact 4-bit. Anything with more colours
//!    is collapsed to 16 by [`crate::quant::collapse_colors`] (k-means in Oklab, centres snapped
//!    to the 15-bit lattice, transparent index 0 exact): every cooked texture ships 4-bit. The
//!    exceptions live outside this module (the title shield, `title.rs`; pre-rendered
//!    backgrounds are cut into 4-bit panels by `panorama.rs`).
//! 4. Mip levels: tiling textures get wrap-aware 2x2 box-filtered levels down
//!    to 8 texels (up to [`MAX_MIPS`]), each cooked like the base. The runtime
//!    picks the level per triangle from its texel/pixel ratio (room.rs), which
//!    replaces the old global 10-pass blur: close-ups stay texel-exact, and
//!    minified (grazing) surfaces sample a prefiltered level instead of
//!    aliasing into stripes.
//! 5. [`bake_mirror`]: MIRROR tiles are physically doubled to WRAP.

use std::collections::HashMap;

use crate::model::Ps1Texture;
use crate::n64::be_u16;
use crate::rom::Segments;

// N64 image formats / sizes.
pub const FMT_RGBA: u8 = 0;
pub const FMT_CI: u8 = 2;
pub const FMT_IA: u8 = 3;
pub const FMT_I: u8 = 4;
pub const SIZ_4B: u8 = 0;
pub const SIZ_8B: u8 = 1;
pub const SIZ_16B: u8 = 2;
pub const SIZ_32B: u8 = 3;

/// One texel as the N64 RDP samples it (8-bit RGBA).
pub type Rgba8 = [u8; 4];

/// N64-side texture descriptor captured during the DL walk.
#[derive(Clone)]
pub struct TexInfo {
    pub timg_addr: u32,
    pub fmt: u8,
    pub siz: u8,
    pub width: u16,
    pub height: u16,
    pub tlut_addr: u32,
    pub wrap_s: u8,
    pub wrap_t: u8,
    pub needs_alpha: bool,
    /// Skip the base-level prefilter (alpha-baked decals keep their few colours).
    pub no_prefilter: bool,
    /// Pre-composited RGBA8 texels, used instead of reading from the ROM. Set
    /// when baking an N64 two-texture blend into one PS1 texture (the
    /// multi-texture terrain combiner `(TEXEL1-TEXEL0)*env_a + TEXEL0`).
    pub baked: Option<Vec<Rgba8>>,
}

/// Cook options.
#[derive(Clone, Copy, Default)]
pub struct CookOpts {
    /// Multiply intensity (I-format) texels by an RGB8 colour (the
    /// `G_SETENVCOLOR` fold used for Link's tunic).
    pub tint: Option<(u8, u8, u8)>,
    /// Generate mip levels for tiling textures (room PRMs only).
    pub mips: bool,
    /// Bilinear-equivalent prefilter on the base level: the separable
    /// `[1, 6, 1] / 8` kernel. The RDP magnifies with bilinear filtering
    /// (`G_TF_BILERP`); the texel grid that, point sampled, best matches that
    /// image in L2 is the texture convolved with the per-texel mean of the
    /// bilinear tent, which is exactly `[1, 6, 1] / 8` per axis. Mild: 56% centre
    /// weight, so close-ups keep their detail while texel edges soften the way
    /// they do on the N64. Measured by `--dump-textures` PSNR@4x-bilinear.
    pub prefilter: bool,
    /// Ordered-dither strength for the one texture that reads better dithered (Link's adult
    /// Hylian shield: a 32x64 MIRROR tile); 0 = off. Every other texture collapses undithered.
    pub dither: f64,
}

/// Max mip levels below the base (level 1 = half size).
pub const MAX_MIPS: usize = 3;

// ── RDP component expansion ────────────────────────────────────────────────

#[inline]
pub fn expand5(v: u16) -> u8 {
    ((v << 3) | (v >> 2)) as u8
}

#[inline]
fn expand4(v: u8) -> u8 {
    (v << 4) | v
}

#[inline]
fn expand3(v: u8) -> u8 {
    (v << 5) | (v << 2) | (v >> 1)
}

/// N64 RGBA5551 -> RGBA8 as the RDP expands it (alpha bit -> 0 / 255).
#[inline]
pub fn rgba16_to_rgba8(c16: u16) -> Rgba8 {
    [
        expand5((c16 >> 11) & 0x1F),
        expand5((c16 >> 6) & 0x1F),
        expand5((c16 >> 1) & 0x1F),
        if c16 & 1 != 0 { 255 } else { 0 },
    ]
}

/// Round an 8-bit channel to 5 bits (exact inverse of [`expand5`]).
#[inline]
pub fn round5(v: u8) -> u16 {
    ((v as u32 * 31 + 127) / 255) as u16
}

/// RGBA8 -> ABGR1555 with the transparency rule: alpha < 128 is transparent
/// (0x0000) when `needs_alpha`; otherwise opaque with STP set.
#[inline]
pub fn to_ps1(c: Rgba8, needs_alpha: bool) -> u16 {
    if needs_alpha && c[3] < 128 {
        return 0x0000;
    }
    // Alpha 254 marks a baked soft-alpha texel that is fully opaque: STP clear, so
    // it stays opaque inside a semi-transparent tri (black becomes 0x0001, since
    // 0x0000 is the transparent entry).
    if needs_alpha && c[3] == 254 {
        let v = (round5(c[2]) << 10) | (round5(c[1]) << 5) | round5(c[0]);
        return if v == 0 { 0x0001 } else { v };
    }
    // Alpha 253 marks a baked light texel (a goddess's aura, a flame): STP set so a semi-transparent tri blends it, and like 254
    // it keeps the cook from building mip levels. A black one is the transparent entry: it would add nothing.
    if needs_alpha && c[3] == 253 {
        let v = (round5(c[2]) << 10) | (round5(c[1]) << 5) | round5(c[0]);
        return if v == 0 { 0x0000 } else { 0x8000 | v };
    }
    0x8000 | (round5(c[2]) << 10) | (round5(c[1]) << 5) | round5(c[0])
}

// ── Decode (truth) ─────────────────────────────────────────────────────────

/// Decode a texture to the RDP's own RGBA8 texel values (the "N64 truth" every
/// cooked PS1 texture is measured against). Format semantics per the RDP:
/// RGBA16 5/5/5/1; RGBA32 8/8/8/8; IA16 8/8; IA8 4/4; IA4 3/1; I8 and I4
/// replicate intensity into alpha; CI4/CI8 go through the RGBA16 TLUT. `tint`
/// multiplies intensity formats by an env colour. `None` when the source bytes
/// are unreadable.
pub fn decode_rgba(tex: &TexInfo, segs: &Segments, tint: Option<(u8, u8, u8)>) -> Option<Vec<Rgba8>> {
    let n = tex.width as usize * tex.height as usize;
    if let Some(b) = &tex.baked {
        if b.len() >= n {
            return Some(b[..n].to_vec());
        }
    }
    let tinted = |i: u8, a: u8| -> Rgba8 {
        match tint {
            Some((tr,tg,tb)) => crate::texture_bake::multiply_pixel([i,i,i,a],[tr,tg,tb]),
            None => [i, i, i, a],
        }
    };
    let nibbles = |src: &[u8]| -> Vec<u8> {
        (0..n)
            .map(|i| {
                let b = src[i / 2];
                if i % 2 == 0 {
                    b >> 4
                } else {
                    b & 0x0F
                }
            })
            .collect()
    };
    let out: Vec<Rgba8> = match (tex.fmt, tex.siz) {
        (FMT_CI, SIZ_8B) => {
            let src = segs.slice(tex.timg_addr, n)?;
            let tlut = segs.slice(tex.tlut_addr, 256 * 2)?;
            src.iter()
                .map(|&p| rgba16_to_rgba8(be_u16(tlut, p as usize * 2)))
                .collect()
        }
        (FMT_CI, SIZ_4B) => {
            let src = segs.slice(tex.timg_addr, (n + 1) / 2)?;
            let tlut = segs.slice(tex.tlut_addr, 16 * 2)?;
            nibbles(src)
                .iter()
                .map(|&p| rgba16_to_rgba8(be_u16(tlut, p as usize * 2)))
                .collect()
        }
        (FMT_RGBA, SIZ_16B) => {
            let src = segs.slice(tex.timg_addr, n * 2)?;
            (0..n).map(|i| rgba16_to_rgba8(be_u16(src, i * 2))).collect()
        }
        (FMT_RGBA, SIZ_32B) => {
            let src = segs.slice(tex.timg_addr, n * 4)?;
            (0..n)
                .map(|i| [src[i * 4], src[i * 4 + 1], src[i * 4 + 2], src[i * 4 + 3]])
                .collect()
        }
        (FMT_IA, SIZ_16B) => {
            let src = segs.slice(tex.timg_addr, n * 2)?;
            (0..n).map(|i| tinted(src[i * 2], src[i * 2 + 1])).collect()
        }
        (FMT_IA, SIZ_8B) => {
            let src = segs.slice(tex.timg_addr, n)?;
            src.iter()
                .map(|&b| tinted(expand4(b >> 4), expand4(b & 0x0F)))
                .collect()
        }
        (FMT_IA, SIZ_4B) => {
            let src = segs.slice(tex.timg_addr, (n + 1) / 2)?;
            nibbles(src)
                .iter()
                .map(|&nib| {
                    tinted(
                        expand3((nib >> 1) & 7),
                        if nib & 1 != 0 { 255 } else { 0 },
                    )
                })
                .collect()
        }
        (FMT_I, SIZ_8B) => {
            let src = segs.slice(tex.timg_addr, n)?;
            src.iter().map(|&b| tinted(b, b)).collect()
        }
        (FMT_I, SIZ_4B) => {
            let src = segs.slice(tex.timg_addr, (n + 1) / 2)?;
            nibbles(src)
                .iter()
                .map(|&nib| {
                    let i = expand4(nib);
                    tinted(i, i)
                })
                .collect()
        }
        _ => return None,
    };
    Some(out)
}

/// Resolve a cooked PS1 texture back to RGBA8 (index -> CLUT -> 5-bit expanded
/// like the RDP does, transparent 0x0000 -> alpha 0). Returns `(w, h, texels)`.
pub fn cooked_rgba(tex: &Ps1Texture) -> (usize, usize, Vec<Rgba8>) {
    let w = tex.width as usize;
    let h = tex.height as usize;
    let out = (0..w * h)
        .map(|i| {
            let c = tex.clut.get(tex.index_at(i) as usize).copied().unwrap_or(0);
            if c == 0x0000 {
                [0, 0, 0, 0]
            } else {
                [
                    expand5(c & 0x1F),
                    expand5((c >> 5) & 0x1F),
                    expand5((c >> 10) & 0x1F),
                    255,
                ]
            }
        })
        .collect();
    (w, h, out)
}

// ── Cook ───────────────────────────────────────────────────────────────────

/// Decode a captured N64 texture into a cooked PS1 texture (no tint, no mips).
pub fn convert(tex: &TexInfo, segs: &Segments) -> Ps1Texture {
    cook(tex, segs, &CookOpts::default())
}

/// Like [`convert`], with an env tint folded into intensity textures.
pub fn convert_tinted(tex: &TexInfo, segs: &Segments, tint: Option<(u8, u8, u8)>) -> Ps1Texture {
    cook(tex, segs, &CookOpts { tint, mips: false, prefilter: false, dither: 0.0 })
}

/// Full cook: decode, index, crush, mips, mirror bake.
pub fn cook(tex: &TexInfo, segs: &Segments, opts: &CookOpts) -> Ps1Texture {
    let Some(rgba) = decode_rgba(tex, segs, opts.tint) else {
        return fallback_tex(tex);
    };
    let w = tex.width as usize;
    let h = tex.height as usize;
    let wrap_x = matches!(tex.wrap_s, 0 | 1);
    let wrap_y = matches!(tex.wrap_t, 0 | 1);
    let base_src = if opts.prefilter && !tex.no_prefilter {
        prefilter_161(&rgba, w, h, wrap_x, wrap_y)
    } else {
        rgba.clone()
    };
    let mut base = cook_level(&base_src, w, h, tex, if tex_dithers(tex, opts) { opts.dither } else { 0.0 });
    let soft = tex.baked.as_ref().map_or(false, |b| b.iter().any(|p| p[3] == 254 || p[3] == 253));
    if opts.mips && tiles(tex) && !soft {
        let (mut lw, mut lh, mut cur) = (w, h, rgba);
        for _ in 0..MAX_MIPS {
            if lw / 2 < 8 || lh / 2 < 8 {
                break;
            }
            let next = downsample2(&cur, lw, lh, wrap_x, wrap_y);
            lw /= 2;
            lh /= 2;
            base.mips.push(cook_level(&next, lw, lh, tex, if tex_dithers(tex, opts) { opts.dither } else { 0.0 }));
            cur = next;
        }
    }
    bake_mirror(&mut base);
    for m in &mut base.mips {
        bake_mirror(m);
    }
    base
}

/// Does this texture take the dither strength of `opts`? Only a 32x64 MIRROR tile does (Link's adult
/// Hylian shield); the strength is non-zero only when the skeleton cook asks for it.
fn tex_dithers(tex: &TexInfo, opts: &CookOpts) -> bool {
    opts.dither > 0.0 && tex.width == 32 && tex.height == 64 && tex.wrap_s == 1 && tex.wrap_t == 1
}

/// Cook one RGBA8 level into an indexed PS1 texture (no mips, no mirror bake).
fn cook_level(rgba: &[Rgba8], w: usize, h: usize, tex: &TexInfo, dither: f64) -> Ps1Texture {
    let colors: Vec<u16> = rgba.iter().map(|&c| to_ps1(c, tex.needs_alpha)).collect();
    if let Some(t) = exact_4bit(&colors, w, h, tex.wrap_s, tex.wrap_t) {
        return t;
    }
    // More than 16 colours: every texture ships 4-bit. The palette is fitted on the source colours
    // (not on the 256-colour intermediate), with the transparent entry kept exact at index 0.
    // A texture holding both blended (STP set) and solid (STP clear) texels gets a palette part for each, in
    // proportion to their texels, so neither band is mapped onto the other's entries (the quantiser sets STP on all).
    // Only for the light bakes that mark both bands (253 and 254: the vision's flames); other mixed textures keep the old
    // single palette until their cooks are checked.
    let both = tex.baked.as_ref().map_or(false, |b| b.iter().any(|p| p[3] == 253) && b.iter().any(|p| p[3] == 254));
    let conv = match split_stp(&colors, w, h, dither).filter(|_| both) {
        Some(conv) => conv,
        None => crate::quant::collapse_colors(&colors, w, h, dither),
    };
    Ps1Texture {
        width: w as u16,
        height: h as u16,
        format: 0,
        wrap_s: tex.wrap_s,
        wrap_t: tex.wrap_t,
        pixels: pack_4bit(&conv.indices),
        clut: conv.palette,
        mips: Vec::new(),
    }
}

/// The two STP bands of a texture quantised apart (see `cook_level`); `None` when it holds only one band.
fn split_stp(colors: &[u16], w: usize, h: usize, dither: f64) -> Option<crate::quant::Conv> {
    let blended: Vec<bool> = colors.iter().map(|&c| c & 0x8000 != 0).collect();
    let solid: Vec<bool> = colors.iter().map(|&c| c != 0 && c & 0x8000 == 0).collect();
    let (nb, ns) = (blended.iter().filter(|&&b| b).count(), solid.iter().filter(|&&b| b).count());
    if nb == 0 || ns == 0 {
        return None;
    }
    let has_t = colors.iter().any(|&c| c == 0);
    let room = 16 - usize::from(has_t);
    let ks = ((room * ns + (nb + ns) / 2) / (nb + ns)).clamp(1, room - 1);
    let a = crate::quant::collapse_masked_seeds_k(colors, w, h, dither, &blended, &blended, 48, room - ks);
    let b = crate::quant::collapse_masked_seeds_k(colors, w, h, dither, &solid, &solid, 48, ks);
    let mut palette = Vec::with_capacity(16);
    if has_t {
        palette.push(0);
    }
    let base_a = palette.len();
    palette.extend(a.palette.iter().copied());
    let base_b = palette.len();
    // The solid part: STP clear (black kept off the transparent entry).
    palette.extend(b.palette.iter().map(|&c| if c & 0x7FFF == 0 { 0x0001 } else { c & 0x7FFF }));
    let indices = (0..w * h)
        .map(|i| {
            if blended[i] {
                (base_a + usize::from(a.indices[i])) as u8
            } else if solid[i] {
                (base_b + usize::from(b.indices[i])) as u8
            } else {
                0
            }
        })
        .collect();
    Some(crate::quant::Conv { palette, indices })
}

/// Does this texture TILE on at least one axis (G_TX_WRAP=0 or G_TX_MIRROR=1)?
#[inline]
pub fn tiles(tex: &TexInfo) -> bool {
    matches!(tex.wrap_s, 0 | 1) || matches!(tex.wrap_t, 0 | 1)
}

/// Separable `[1, 6, 1] / 8` prefilter (see [`CookOpts::prefilter`]), wrap or
/// clamp per axis. Colour averages only texels with alpha >= 128 (weights
/// renormalised) so cut-out edges don't bleed their (often black) transparent
/// neighbours; alpha itself is left untouched so the alpha mask is exact.
pub fn prefilter_161(src: &[Rgba8], w: usize, h: usize, wrap_x: bool, wrap_y: bool) -> Vec<Rgba8> {
    if w < 2 || h < 2 {
        return src.to_vec();
    }
    let sx = |x: i64| -> usize {
        if wrap_x {
            x.rem_euclid(w as i64) as usize
        } else {
            x.clamp(0, w as i64 - 1) as usize
        }
    };
    let sy = |y: i64| -> usize {
        if wrap_y {
            y.rem_euclid(h as i64) as usize
        } else {
            y.clamp(0, h as i64 - 1) as usize
        }
    };
    let k = [1u32, 6, 1];
    let mut out = vec![[0u8; 4]; w * h];
    for y in 0..h {
        for x in 0..w {
            let centre = src[y * w + x];
            if centre[3] < 128 {
                out[y * w + x] = centre;
                continue;
            }
            let (mut r, mut g, mut b, mut wsum) = (0u32, 0u32, 0u32, 0u32);
            for dy in 0..3 {
                for dx in 0..3 {
                    let c = src[sy(y as i64 + dy as i64 - 1) * w + sx(x as i64 + dx as i64 - 1)];
                    if c[3] < 128 {
                        continue;
                    }
                    let wt = k[dy] * k[dx];
                    r += c[0] as u32 * wt;
                    g += c[1] as u32 * wt;
                    b += c[2] as u32 * wt;
                    wsum += wt;
                }
            }
            out[y * w + x] = [
                ((r + wsum / 2) / wsum) as u8,
                ((g + wsum / 2) / wsum) as u8,
                ((b + wsum / 2) / wsum) as u8,
                centre[3],
            ];
        }
    }
    out
}

/// Wrap/clamp-aware 2x2 box downsample of an RGBA8 level (one mip step). Alpha
/// averages; colour averages only the texels with alpha >= 128 so transparent
/// (often black) texels don't darken cut-out edges.
pub fn downsample2(src: &[Rgba8], w: usize, h: usize, wrap_x: bool, wrap_y: bool) -> Vec<Rgba8> {
    let nw = w / 2;
    let nh = h / 2;
    let mut out = vec![[0u8; 4]; nw * nh];
    let sx = |x: usize| if wrap_x { x % w } else { x.min(w - 1) };
    let sy = |y: usize| if wrap_y { y % h } else { y.min(h - 1) };
    for y in 0..nh {
        for x in 0..nw {
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for dy in 0..2 {
                for dx in 0..2 {
                    let c = src[sy(y * 2 + dy) * w + sx(x * 2 + dx)];
                    a += c[3] as u32;
                    if c[3] >= 128 {
                        r += c[0] as u32;
                        g += c[1] as u32;
                        b += c[2] as u32;
                        n += 1;
                    }
                }
            }
            out[y * nw + x] = if n > 0 {
                [
                    ((r + n / 2) / n) as u8,
                    ((g + n / 2) / n) as u8,
                    ((b + n / 2) / n) as u8,
                    ((a + 2) / 4) as u8,
                ]
            } else {
                [0, 0, 0, ((a + 2) / 4) as u8]
            };
        }
    }
    out
}

/// An exact 4-bit texture from per-texel ABGR1555 colours, or `None` when the colours do not fit
/// 16 palette entries.
fn exact_4bit(colors: &[u16], w: usize, h: usize, wrap_s: u8, wrap_t: u8) -> Option<Ps1Texture> {
    let mut freq: HashMap<u16, u32> = HashMap::new();
    for &c in colors {
        *freq.entry(c).or_insert(0) += 1;
    }
    if freq.len() > 16 {
        return None;
    }
    let mut palette: Vec<u16> = freq.keys().copied().collect();
    // Deterministic order: most frequent first, ties by value.
    palette.sort_by(|a, b| freq[b].cmp(&freq[a]).then(a.cmp(b)));
    let map: HashMap<u16, u8> = palette.iter().enumerate().map(|(i, &c)| (c, i as u8)).collect();
    let indices: Vec<u8> = colors.iter().map(|c| map[c]).collect();
    Some(Ps1Texture {
        width: w as u16,
        height: h as u16,
        format: 0,
        wrap_s,
        wrap_t,
        pixels: pack_4bit(&indices),
        clut: palette,
        mips: Vec::new(),
    })
}

pub fn pack_4bit(idx: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity((idx.len() + 1) / 2);
    let mut i = 0;
    while i < idx.len() {
        let lo = idx[i] & 0x0F;
        let hi = if i + 1 < idx.len() {
            idx[i + 1] & 0x0F
        } else {
            0
        };
        out.push(lo | (hi << 4));
        i += 2;
    }
    out
}

/// A small grey 8x8 placeholder for textures we can't resolve/decode.
fn fallback_tex(tex: &TexInfo) -> Ps1Texture {
    let w = tex.width.max(8).min(64);
    let h = tex.height.max(8).min(64);
    Ps1Texture {
        width: w,
        height: h,
        format: 0,
        wrap_s: 0,
        wrap_t: 0,
        pixels: vec![0; (w as usize * h as usize + 1) / 2],
        clut: vec![0x8000, 0xFFFF],
        mips: Vec::new(),
    }
}

/// Physically double a MIRROR-wrapped texture into a WRAP texture.
fn bake_mirror(tex: &mut Ps1Texture) {
    let mirror_s = tex.wrap_s == 1;
    let mirror_t = tex.wrap_t == 1;
    if !mirror_s && !mirror_t {
        return;
    }
    let ow = tex.width as usize;
    let oh = tex.height as usize;
    let nw = if mirror_s { ow * 2 } else { ow };
    let nh = if mirror_t { oh * 2 } else { oh };
    if nw > 256 || nh > 256 {
        // Too large to double; leave as-is (runtime wrap window approximates).
        tex.wrap_s = if mirror_s { 0 } else { tex.wrap_s };
        tex.wrap_t = if mirror_t { 0 } else { tex.wrap_t };
        return;
    }
    let mut new_idx = vec![0u8; nw * nh];
    for y in 0..nh {
        let sy = if y >= oh { oh - 1 - (y - oh) } else { y };
        for x in 0..nw {
            let sx = if x >= ow { ow - 1 - (x - ow) } else { x };
            new_idx[y * nw + x] = tex.index_at(sy * ow + sx);
        }
    }
    tex.pixels = if tex.format == 0 {
        pack_4bit(&new_idx)
    } else {
        new_idx
    };
    tex.width = nw as u16;
    tex.height = nh as u16;
    tex.wrap_s = if mirror_s { 0 } else { tex.wrap_s };
    tex.wrap_t = if mirror_t { 0 } else { tex.wrap_t };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(fmt: u8, siz: u8, w: u16, h: u16, wrap: u8, na: bool) -> TexInfo {
        TexInfo {
            timg_addr: 0x0600_0000,
            fmt,
            siz,
            width: w,
            height: h,
            tlut_addr: 0x0600_1000,
            wrap_s: wrap,
            wrap_t: wrap,
            needs_alpha: na,
            no_prefilter: false,
            baked: None,
        }
    }

    /// Segment 6 = `pixels` at 0, TLUT at 0x1000.
    fn segs(pixels: &[u8], tlut: &[u8]) -> Segments {
        let mut data = vec![0u8; 0x1000 + 512];
        data[..pixels.len()].copy_from_slice(pixels);
        data[0x1000..0x1000 + tlut.len()].copy_from_slice(tlut);
        let mut s = Segments::new();
        s.set(6, data);
        s
    }

    #[test]
    fn decode_rgba16_expands_5551_like_the_rdp() {
        // R=31 G=0 B=16 A=1 ; R=0 G=31 B=0 A=0
        let px = [0b1111_1000, 0b0010_0001, 0b0000_0111, 0b1100_0000];
        let s = segs(&px, &[]);
        let out = decode_rgba(&info(FMT_RGBA, SIZ_16B, 2, 1, 2, false), &s, None).unwrap();
        assert_eq!(out[0], [255, 0, 132, 255]);
        assert_eq!(out[1], [0, 255, 0, 0]);
    }

    #[test]
    fn decode_ci4_ci8_through_tlut() {
        let tlut = [0x00, 0x01, 0x07, 0xC1, 0x00, 0x3F]; // black, green, blue (opaque)
        let s = segs(&[0x01, 0x20, 0x02, 0x00], &tlut);
        let ci4 = decode_rgba(&info(FMT_CI, SIZ_4B, 4, 1, 2, false), &s, None).unwrap();
        assert_eq!(ci4[0][..3], [0, 0, 0]);
        assert_eq!(ci4[1][..3], [0, 255, 0]);
        assert_eq!(ci4[2][..3], [0, 0, 255]);
        assert_eq!(ci4[3][..3], [0, 0, 0]);
        let ci8 = decode_rgba(&info(FMT_CI, SIZ_8B, 4, 1, 2, false), &s, None).unwrap();
        assert_eq!(ci8[0][..3], [0, 255, 0]);
        assert_eq!(ci8[1][..3], [0, 0, 0]);
        assert_eq!(ci8[2][..3], [0, 0, 255]);
    }

    #[test]
    fn decode_ia_formats() {
        // IA16: I=0x80 A=0x40 ; IA8: I=0xF A=0x0 ; IA4: (I=7,A=1) (I=2,A=0)
        let s = segs(&[0x80, 0x40, 0xF0, 0xF0, 0xF4], &[]);
        let ia16 = decode_rgba(&info(FMT_IA, SIZ_16B, 1, 1, 2, false), &s, None).unwrap();
        assert_eq!(ia16[0], [128, 128, 128, 64]);
        let mut i8 = info(FMT_IA, SIZ_8B, 1, 1, 2, false);
        i8.timg_addr = 0x0600_0002;
        let ia8 = decode_rgba(&i8, &s, None).unwrap();
        assert_eq!(ia8[0], [255, 255, 255, 0]);
        let mut i4 = info(FMT_IA, SIZ_4B, 2, 1, 2, false);
        i4.timg_addr = 0x0600_0004;
        let ia4 = decode_rgba(&i4, &s, None).unwrap();
        assert_eq!(ia4[0], [255, 255, 255, 255]);
        assert_eq!(ia4[1], [73, 73, 73, 0]);
    }

    #[test]
    fn decode_i_formats_replicate_alpha_and_tint() {
        let s = segs(&[0x40, 0x5A], &[]);
        let i8 = decode_rgba(&info(FMT_I, SIZ_8B, 1, 1, 2, false), &s, None).unwrap();
        assert_eq!(i8[0], [64, 64, 64, 64]);
        let mut i4i = info(FMT_I, SIZ_4B, 2, 1, 2, false);
        i4i.timg_addr = 0x0600_0001;
        let i4 = decode_rgba(&i4i, &s, Some((255, 0, 128))).unwrap();
        assert_eq!(i4[0], [0x55, 0, 42, 0x55]);
        assert_eq!(i4[1], [0xAA, 0, 85, 0xAA]);
    }

    #[test]
    fn to_ps1_rounds_and_sets_stp() {
        assert_eq!(to_ps1([255, 255, 255, 255], false), 0xFFFF);
        assert_eq!(to_ps1([0, 0, 0, 255], false), 0x8000);
        // 132 = expand5(16) -> back to 16 exactly.
        assert_eq!(to_ps1([132, 0, 0, 255], false) & 0x1F, 16);
        assert_eq!(to_ps1([10, 10, 10, 10], true), 0x0000);
        assert_ne!(to_ps1([10, 10, 10, 10], false), 0x0000);
    }

    #[test]
    fn rgba16_round_trips_exactly() {
        for v in 0..32u16 {
            let c = (v << 11) | (v << 6) | (v << 1) | 1;
            let p = to_ps1(rgba16_to_rgba8(c), false);
            assert_eq!(p & 0x1F, v);
            assert_eq!((p >> 5) & 0x1F, v);
            assert_eq!((p >> 10) & 0x1F, v);
        }
    }

    #[test]
    fn exact_4bit_when_it_fits() {
        let cols: Vec<u16> = (0..64).map(|i| 0x8000 | (i % 16) as u16).collect();
        let t = exact_4bit(&cols, 8, 8, 0, 0).unwrap();
        assert_eq!(t.format, 0);
        assert_eq!(t.clut.len(), 16);
        let (_, _, back) = cooked_rgba(&t);
        assert_eq!(back[5][0], expand5(5));
        let more: Vec<u16> = (0..64).map(|i| 0x8000 | (i % 17) as u16).collect();
        assert!(exact_4bit(&more, 8, 8, 0, 0).is_none());
    }

    #[test]
    fn many_colours_collapse_to_16_with_exact_transparency() {
        let mut cols: Vec<u16> = (0..256u16)
            .map(|i| 0x8000 | ((i * 7) % 32) | (((i * 13) % 32) << 5) | (((i * 3) % 32) << 10))
            .collect();
        cols[3] = 0;
        let conv = crate::quant::collapse_colors(&cols, 16, 16, 0.0);
        assert_eq!(conv.palette[0], 0, "transparent stays index 0");
        assert!(conv.palette.len() <= 16);
        assert_eq!(conv.indices[3], 0);
        assert!(conv.indices.iter().enumerate().all(|(i, &x)| i == 3 || x != 0));
        assert!(conv.palette[1..].iter().all(|&c| c & 0x8000 != 0), "opaque entries keep STP");
    }

    #[test]
    fn downsample_wraps_and_skips_transparent() {
        let src = vec![
            [255, 255, 255, 255],
            [0, 0, 0, 0],
            [100, 100, 100, 255],
            [200, 200, 200, 255],
            [255, 255, 255, 255],
            [0, 0, 0, 0],
            [100, 100, 100, 255],
            [200, 200, 200, 255],
        ];
        let out = downsample2(&src, 4, 2, true, true);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], [255, 255, 255, 128]);
        assert_eq!(out[1], [150, 150, 150, 255]);
    }

    #[test]
    fn prefilter_161_is_mild_and_keeps_alpha() {
        // A single white texel on black: it keeps 36/64 of its value, its 4-edge
        // neighbours get 6/64, corners 1/64.
        let mut src = vec![[0, 0, 0, 255]; 25];
        src[12] = [255, 255, 255, 255];
        let out = prefilter_161(&src, 5, 5, false, false);
        assert_eq!(out[12][0], 143);
        assert_eq!(out[11][0], 24);
        assert_eq!(out[6][0], 4);
        // Transparent texels are untouched and never averaged in.
        let mut src = vec![[200, 200, 200, 255]; 9];
        src[4] = [0, 0, 0, 0];
        let out = prefilter_161(&src, 3, 3, false, false);
        assert_eq!(out[4], [0, 0, 0, 0]);
        assert_eq!(out[0], [200, 200, 200, 255]);
    }

    #[test]
    fn mirror_bake_doubles() {
        let cols: Vec<u16> = (0..16u16).map(|i| 0x8000 | i).collect();
        let mut t = exact_4bit(&cols, 4, 4, 1, 0).unwrap();
        bake_mirror(&mut t);
        assert_eq!((t.width, t.height), (8, 4));
        assert_eq!(t.index_at(3), t.index_at(4));
        assert_eq!(t.index_at(0), t.index_at(7));
        assert_eq!(t.wrap_s, 0);
    }

    #[test]
    fn cook_generates_wrap_mips() {
        // 32x16 RGBA16 wrap texture -> mips 16x8 only (8 is the floor).
        let px: Vec<u8> = (0..32 * 16)
            .flat_map(|i| {
                let v = (i % 32) as u16;
                let c = (v << 11) | (v << 6) | (v << 1) | 1;
                c.to_be_bytes()
            })
            .collect();
        let s = segs(&px, &[]);
        let t = cook(
            &info(FMT_RGBA, SIZ_16B, 32, 16, 0, false),
            &s,
            &CookOpts { tint: None, mips: true, prefilter: false, dither: 0.0 },
        );
        assert_eq!(t.mips.len(), 1);
        assert_eq!((t.mips[0].width, t.mips[0].height), (16, 8));
        let clamp = cook(
            &info(FMT_RGBA, SIZ_16B, 32, 16, 2, false),
            &s,
            &CookOpts { tint: None, mips: true, prefilter: false, dither: 0.0 },
        );
        assert!(clamp.mips.is_empty());
    }

}
