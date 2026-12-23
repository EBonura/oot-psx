//! Title-screen (TTL v1) extractor.
//!
//! Emits the OoT title texture pack -- the shield logo, the three text strips
//! ("The Legend of", "Ocarina of Time", and the copyright line), plus the
//! title-flame mask field -- from the `object_mag` file in the ROM, converted to
//! PS1 indexed textures with ABGR1555 CLUTs. See `reference/psn00b-src/ttl.h`
//! and `docs/formats.md` for the on-disk format.
//!
//! Wire it from `main.rs` with a `--ttl <out>` flag (see the integration
//! recipe). The output goes to `data/` (gitignored, ROM-derived).
//!
//! ## TTL v1 byte layout (little-endian, the runtime `game/src/title.rs` reads
//! this zero-copy)
//!
//! ```text
//!   Header              8 B
//!     magic[4]          "TTL\x01"
//!     num_textures      u16
//!     reserved          u16
//!   TexDesc[N]         12 B each
//!     width             u16   (texels, power-of-two)
//!     height            u16   (texels, power-of-two)
//!     format            u8    (0 = 4-bit indexed, 1 = 8-bit indexed)
//!     num_clut          u8    (0 means 256)
//!     reserved          u16
//!     data_offset       u32   (from the start of the pixel section)
//!   Pixel section       per texture, contiguous, each entry 4-byte aligned:
//!     pixels            (4-bit: (w*h+1)/2 bytes, GPU nibble order; 8-bit: w*h)
//!     CLUT              num_clut * 2 bytes (ABGR1555 halfwords, LE)
//! ```
//!
//! The runtime reads `format`/`num_clut` per texture rather than assuming a
//! depth. The text strips are 4-bit grayscale (`format = 0`, 16-entry CLUT); the
//! shield logo is **8-bit** (`format = 1`, 256-entry CLUT) -- it is RGBA32
//! true-colour art that 16 colours posterised, so it gets the full 256.
//!
//! Texture indices (output order, matching `ttl.h`):
//!   0 = shield logo      (160x160, 8-bit, RGBA32 source, native, 256 colours)
//!   1 = "The Legend of"  (128x8,   4-bit, I8 source 72x8 padded)
//!   2 = "Ocarina of Time"(128x8,   4-bit, I8 source 96x8 padded)
//!   3 = copyright line   (128x16,  4-bit, IA8 source 128x16)
//!   4 = title flame mask (192x192, 4-bit, 9 I4 masks x I8 flame source)

use crate::rom::Rom;

/// Texture indices in the emitted TTL (mirrors `reference/psn00b-src/ttl.h`).
pub const TEX_SHIELD_LOGO: usize = 0;
pub const TEX_THE_LEGEND_OF: usize = 1;
pub const TEX_OCARINA_OF_TIME: usize = 2;
pub const TEX_COPYRIGHT: usize = 3;
pub const TEX_TITLE_FLAME: usize = 4;

/// Source format of a title texture inside `object_mag`.
#[derive(Clone, Copy)]
enum SrcFmt {
    /// RGBA32 (4 bytes/texel), median-cut quantised to a 16-colour CLUT.
    Rgba32,
    /// I8 grayscale (1 byte/texel), quantised 256 -> 16 levels.
    I8,
    /// IA8 (4-bit intensity + 4-bit alpha per byte); alpha < 2 -> transparent.
    Ia8,
}

/// One title texture's location/format within the decompressed `object_mag`.
struct TitleTex {
    /// Byte offset into `object_mag` (from `object_mag.xml`, NTSC v1).
    offset: usize,
    fmt: SrcFmt,
    width: usize,
    height: usize,
}

/// The four title textures and where they live in `object_mag` (NTSC 1.2).
/// These offsets are the load-bearing, ROM-version-specific part of this
/// extractor -- see the status section of the recipe.
const TITLE_TEXTURES: [TitleTex; 4] = [
    TitleTex {
        offset: 0x0_0300,
        fmt: SrcFmt::Rgba32,
        width: 160,
        height: 160,
    },
    TitleTex {
        offset: 0x1_E700,
        fmt: SrcFmt::I8,
        width: 72,
        height: 8,
    },
    TitleTex {
        offset: 0x1_E940,
        fmt: SrcFmt::I8,
        width: 96,
        height: 8,
    },
    TitleTex {
        offset: 0x1_9300,
        fmt: SrcFmt::Ia8,
        width: 128,
        height: 16,
    },
];

const TITLE_EFFECT_MASK_BASE: usize = 0x1_9B00;
const TITLE_EFFECT_MASK_SIZE: usize = 64 * 64 / 2;
const TITLE_EFFECT_FLAME_OFFSET: usize = 0x1_E300;
const TITLE_EFFECT_W: usize = 192;
const TITLE_EFFECT_H: usize = 192;

/// A cooked PS1 4-bit-indexed texture: power-of-two dims, packed pixels, CLUT.
struct CookedTex {
    width: u16,
    height: u16,
    /// 0 = 4-bit indexed (everything this extractor emits is 4-bit).
    format: u8,
    /// Packed 4-bit pixels, GPU nibble order (low nibble = left texel).
    pixels: Vec<u8>,
    /// ABGR1555 CLUT halfwords (16 entries for 4-bit).
    clut: Vec<u16>,
}

/// Extract the title texture pack from `object_mag`. Returns the TTL v1 blob,
/// or `None` if `object_mag` is missing or a texture offset runs past the file.
pub fn extract_title(rom: &Rom) -> Option<Vec<u8>> {
    let obj = rom.file_by_name("object_mag").ok()?;

    let mut cooked: Vec<CookedTex> = Vec::with_capacity(TITLE_TEXTURES.len() + 1);
    for t in &TITLE_TEXTURES {
        cooked.push(cook(&obj, t)?);
    }
    cooked.push(cook_title_effect(&obj)?);
    cooked.push(cook_title_bloom(&obj)?);
    Some(write_ttl(&cooked))
}

/// Extract the ConsoleLogo "Nintendo" word as a TTL blob, faithful to
/// `z_title.c` `ConsoleLogo_Draw` (which draws `nintendo_rogo_static_Tex_000000`,
/// a 192x32 I8 word). The PS1 splits the 192-wide word into two power-of-two
/// tiles (128x32 + 64x32), 4-bit grayscale (index 0 = the black ground stays
/// transparent). Tile 1 is the left 128 texels, tile 1 the right 64.
pub fn extract_rogo(rom: &Rom) -> Option<Vec<u8>> {
    let asset = rom.file_by_name("nintendo_rogo_static").ok()?;
    const W: usize = 192;
    const H: usize = 32;
    let word = asset.get(0..W * H)?; // Tex_000000 (192x32 I8)

    // Cook a sub-rect [x0, x0+tw) of the 192-wide word to a 4-bit grayscale tile.
    let cook_subrect = |x0: usize, tw: usize| -> CookedTex {
        let mut indices = vec![0u8; tw * H];
        for y in 0..H {
            for x in 0..tw {
                let v = word[y * W + x0 + x];
                indices[y * tw + x] = ((v >> 4) as u8).min(15);
            }
        }
        CookedTex {
            width: tw as u16,
            height: H as u16,
            format: 0,
            pixels: pack_4bit(&indices),
            clut: grayscale_clut_16(),
        }
    };
    let cooked = [cook_subrect(0, 128), cook_subrect(128, 64)];
    Some(write_ttl(&cooked))
}

/// Decode + convert one source texture to a 4-bit PS1 texture.
fn cook(obj: &[u8], t: &TitleTex) -> Option<CookedTex> {
    match t.fmt {
        SrcFmt::Rgba32 => cook_rgba32(obj, t),
        SrcFmt::I8 => cook_i8(obj, t),
        SrcFmt::Ia8 => cook_ia8(obj, t),
    }
}

// ── RGBA32 (shield logo) ────────────────────────────────────────────────────

/// RGBA32 source -> native-resolution 8-bit, 256-colour median-cut. The shield
/// is true-colour art that En_Mag draws MODULATEIA with a white PRIM (the texture
/// RGB IS the whole look -- z_en_mag.c:612), so faithful = preserve RGB at enough
/// colours. The old 16-colour 4-bit crush posterised the metal/red gradient; 256
/// colours fixes it. We keep the native 160x160 (no downscale): PS1 CLAMP tiles
/// need no power-of-two, so the runtime draws it window-less at 1:1 with the
/// 160x160 screen rect (no upscale blur).
fn cook_rgba32(obj: &[u8], t: &TitleTex) -> Option<CookedTex> {
    let raw = obj.get(t.offset..t.offset + t.width * t.height * 4)?;

    // Read source RGBA texels.
    let src: Vec<[u8; 4]> = (0..t.width * t.height)
        .map(|i| {
            let o = i * 4;
            [raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]
        })
        .collect();

    let (palette, indices) = median_cut_quantize(&src, 256);
    let clut = build_clut_rgb(&palette, &src);

    // 8-bit: one byte per texel (indices are already 0..255).
    Some(CookedTex {
        width: t.width as u16,
        height: t.height as u16,
        format: 1,
        pixels: indices,
        clut,
    })
}

// ── I8 (the two title-text strips) ──────────────────────────────────────────

/// I8 grayscale source -> pad to power-of-two with index 0 -> quantise 256->16
/// -> packed 4-bit with a 16-level grayscale CLUT (index 0 transparent).
fn cook_i8(obj: &[u8], t: &TitleTex) -> Option<CookedTex> {
    let raw = obj.get(t.offset..t.offset + t.width * t.height)?;
    let (pw, ph) = (next_pow2(t.width), next_pow2(t.height));

    // Pad to power-of-two (border texels stay 0 -> transparent), then map each
    // byte to a 4-bit index (top nibble, clamped to 15).
    let mut indices = vec![0u8; pw * ph];
    for y in 0..t.height {
        for x in 0..t.width {
            let v = raw[y * t.width + x];
            indices[y * pw + x] = ((v >> 4) as u8).min(15);
        }
    }

    let pixels = pack_4bit(&indices);
    let clut = grayscale_clut_16();
    Some(CookedTex {
        width: pw as u16,
        height: ph as u16,
        format: 0,
        pixels,
        clut,
    })
}

// ── IA8 (copyright line) ────────────────────────────────────────────────────

/// IA8 source (high nibble intensity, low nibble alpha) -> pad to power-of-two
/// -> alpha < 2 becomes index 0 (transparent), else the intensity nibble ->
/// packed 4-bit with the grayscale CLUT.
fn cook_ia8(obj: &[u8], t: &TitleTex) -> Option<CookedTex> {
    let raw = obj.get(t.offset..t.offset + t.width * t.height)?;
    let (pw, ph) = (next_pow2(t.width), next_pow2(t.height));

    let mut indices = vec![0u8; pw * ph];
    for y in 0..t.height {
        for x in 0..t.width {
            let b = raw[y * t.width + x];
            let intensity = (b >> 4) & 0x0F;
            let alpha = b & 0x0F;
            indices[y * pw + x] = if alpha < 2 { 0 } else { intensity };
        }
    }

    let pixels = pack_4bit(&indices);
    let clut = grayscale_clut_16();
    Some(CookedTex {
        width: pw as u16,
        height: ph as u16,
        format: 0,
        pixels,
        clut,
    })
}

// ── Title flame effect (En_Mag 3x3 mask field) ─────────────────────────────

/// Bake the N64 title-flame combiner sources into one PS1 texture. `En_Mag`
/// draws a 3x3 grid of 64x64 I4 masks over `(64,0)..(256,192)`, with the 32x32
/// I8 flame texture wrapped beneath each mask. The PS1 GPU cannot do the N64
/// two-texture combiner, so we pre-multiply mask intensity by flame intensity and
/// draw this single 192x192 texture additively at runtime.
fn cook_title_effect(obj: &[u8]) -> Option<CookedTex> {
    let flame = obj.get(TITLE_EFFECT_FLAME_OFFSET..TITLE_EFFECT_FLAME_OFFSET + 32 * 32)?;
    let mut indices = vec![0u8; TITLE_EFFECT_W * TITLE_EFFECT_H];

    for tile_y in 0..3 {
        for tile_x in 0..3 {
            let mask_idx = tile_y * 3 + tile_x;
            let mask_off = TITLE_EFFECT_MASK_BASE + mask_idx * TITLE_EFFECT_MASK_SIZE;
            let mask = obj.get(mask_off..mask_off + TITLE_EFFECT_MASK_SIZE)?;
            for y in 0..64 {
                for x in 0..64 {
                    let m = i4_at(mask, x, y, 64) as u16;
                    let f = flame[(y & 31) * 32 + (x & 31)] as u16;
                    let v = ((m * f + 127) / 255).min(15) as u8;
                    let v = if v < 2 { 0 } else { v };
                    let dx = tile_x * 64 + x;
                    let dy = tile_y * 64 + y;
                    indices[dy * TITLE_EFFECT_W + dx] = v;
                }
            }
        }
    }

    Some(CookedTex {
        width: TITLE_EFFECT_W as u16,
        height: TITLE_EFFECT_H as u16,
        format: 0,
        pixels: pack_4bit(&indices),
        clut: grayscale_clut_16_blended(),
    })
}

/// The bare 3x3 mask field (no flame), 3x downsampled to 64x64: `En_Mag`'s
/// combiner is `mask + (flame - prim) * primLodFrac`, so while primLodFrac is
/// still low (the first 40 ticks of the fade-in) the glow is the SMOOTH mask
/// alone -- a broad bloom around the logo -- and only later does the flame
/// carve it. The runtime cross-fades this bloom with the carved field above.
fn cook_title_bloom(obj: &[u8]) -> Option<CookedTex> {
    let (w, h) = (64usize, 64usize);
    let mut indices = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            // 3x3 box over the 192x192 field; each source texel lives in mask
            // (sy/64*3 + sx/64) at (sx%64, sy%64).
            let mut sum = 0u16;
            for dy in 0..3 {
                for dx in 0..3 {
                    let (sx, sy) = (x * 3 + dx, y * 3 + dy);
                    let mask_idx = (sy / 64) * 3 + sx / 64;
                    let mask_off = TITLE_EFFECT_MASK_BASE + mask_idx * TITLE_EFFECT_MASK_SIZE;
                    let mask = obj.get(mask_off..mask_off + TITLE_EFFECT_MASK_SIZE)?;
                    sum += i4_at(mask, sx % 64, sy % 64, 64) as u16;
                }
            }
            indices[y * w + x] = ((sum + 4) / 9).min(15) as u8;
        }
    }
    Some(CookedTex {
        width: w as u16,
        height: h as u16,
        format: 0,
        pixels: pack_4bit(&indices),
        clut: grayscale_clut_16_blended(),
    })
}

// ── CLUT builders ───────────────────────────────────────────────────────────

/// 16-entry grayscale CLUT for the text strips. Index 0 = transparent (0x0000);
/// 1..15 ramp white. Matches the Python `make_grayscale_clut_16`.
fn grayscale_clut_16() -> Vec<u16> {
    let mut clut = vec![0u16; 16];
    clut[0] = 0x0000; // transparent
    for i in 1..16u16 {
        let v = (i * 31 + 7) / 15; // 0..31
        clut[i as usize] = (v << 10) | (v << 5) | v;
    }
    clut
}

/// Grayscale CLUT for semi-transparent/additive textured primitives. On PS1,
/// the primitive's semi-transparent bit only blends texels whose CLUT entry has
/// STP set, so the flame effect needs bit 15 on every visible intensity.
fn grayscale_clut_16_blended() -> Vec<u16> {
    let mut clut = grayscale_clut_16();
    for c in &mut clut[1..] {
        *c |= 0x8000;
    }
    clut
}

/// Build the ABGR1555 CLUT for a median-cut palette. If the source had any
/// transparent texels, index 0 is forced to transparent (the quantiser already
/// reserves it); otherwise opaque black is promoted to 0x8000 (visible black).
fn build_clut_rgb(palette: &[[u8; 3]], src: &[[u8; 4]]) -> Vec<u16> {
    let has_transparent = src.iter().any(|p| p[3] < 128);
    let mut clut = vec![0u16; palette.len()];
    for (i, &[r, g, b]) in palette.iter().enumerate() {
        if i == 0 && has_transparent {
            clut[0] = 0x0000;
            continue;
        }
        let r5 = (r as u16 * 31 + 127) / 255;
        let g5 = (g as u16 * 31 + 127) / 255;
        let b5 = (b as u16 * 31 + 127) / 255;
        let c = (b5 << 10) | (g5 << 5) | r5;
        clut[i] = if c == 0 { 0x8000 } else { c };
    }
    clut
}

// ── Median-cut quantiser (mirrors extract_title.py) ─────────────────────────

/// Quantise RGBA texels to <= `max_colors` via median cut. Transparent texels
/// (alpha < 128) reserve index 0. Returns (palette RGB, per-texel indices).
pub(crate) fn median_cut_quantize(pixels: &[[u8; 4]], max_colors: usize) -> (Vec<[u8; 3]>, Vec<u8>) {
    let has_transparent = pixels.iter().any(|p| p[3] < 128);
    let color_budget = if has_transparent {
        max_colors - 1
    } else {
        max_colors
    };

    // Opaque RGB triples feed the boxes.
    let opaque: Vec<[i32; 3]> = pixels
        .iter()
        .filter(|p| p[3] >= 128)
        .map(|p| [p[0] as i32, p[1] as i32, p[2] as i32])
        .collect();

    // Degenerate: no opaque texels at all.
    if opaque.is_empty() {
        let mut palette = vec![[0u8; 3]; max_colors];
        if has_transparent {
            palette[0] = [0, 0, 0];
        }
        return (palette, vec![0u8; pixels.len()]);
    }

    // Split the largest-range box until we hit the colour budget.
    let mut boxes: Vec<Vec<[i32; 3]>> = vec![opaque];
    while boxes.len() < color_budget {
        let mut best_box = usize::MAX;
        let mut best_ch = 0usize;
        let mut best_range = -1i32;
        for (i, b) in boxes.iter().enumerate() {
            if b.len() < 2 {
                continue;
            }
            for ch in 0..3 {
                let (mut lo, mut hi) = (i32::MAX, i32::MIN);
                for p in b {
                    lo = lo.min(p[ch]);
                    hi = hi.max(p[ch]);
                }
                let r = hi - lo;
                if r > best_range {
                    best_range = r;
                    best_box = i;
                    best_ch = ch;
                }
            }
        }
        if best_box == usize::MAX {
            break;
        }
        let mut b = boxes.swap_remove(best_box);
        b.sort_by_key(|p| p[best_ch]);
        let mid = b.len() / 2;
        let upper = b.split_off(mid);
        boxes.push(b);
        boxes.push(upper);
    }

    // Average each box into a palette entry.
    let mut palette: Vec<[u8; 3]> = boxes
        .iter()
        .map(|b| {
            if b.is_empty() {
                return [0u8, 0, 0];
            }
            let n = b.len() as i32;
            let r = (b.iter().map(|p| p[0]).sum::<i32>() / n) as u8;
            let g = (b.iter().map(|p| p[1]).sum::<i32>() / n) as u8;
            let bl = (b.iter().map(|p| p[2]).sum::<i32>() / n) as u8;
            [r, g, bl]
        })
        .collect();
    while palette.len() < color_budget {
        palette.push([0, 0, 0]);
    }
    if has_transparent {
        palette.insert(0, [0, 0, 0]); // index 0 = transparent
    }
    // Pad to the full CLUT size so callers always see `max_colors` entries.
    while palette.len() < max_colors {
        palette.push([0, 0, 0]);
    }

    // Map every texel to its nearest opaque palette entry (transparent -> 0).
    let start = if has_transparent { 1 } else { 0 };
    let indices: Vec<u8> = pixels
        .iter()
        .map(|p| {
            if has_transparent && p[3] < 128 {
                return 0u8;
            }
            let mut best_i = start as u8;
            let mut best_d = i32::MAX;
            for i in start..palette.len() {
                let dr = p[0] as i32 - palette[i][0] as i32;
                let dg = p[1] as i32 - palette[i][1] as i32;
                let db = p[2] as i32 - palette[i][2] as i32;
                let d = dr * dr + dg * dg + db * db;
                if d < best_d {
                    best_d = d;
                    best_i = i as u8;
                }
            }
            best_i
        })
        .collect();

    (palette, indices)
}

// ── small helpers ───────────────────────────────────────────────────────────

/// Pack 4-bit indices two-per-byte in PS1 GPU order (low nibble = left texel).
fn pack_4bit(idx: &[u8]) -> Vec<u8> {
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

fn i4_at(data: &[u8], x: usize, y: usize, width: usize) -> u8 {
    let b = data[(y * width + x) / 2];
    if x & 1 == 0 {
        b >> 4
    } else {
        b & 0x0F
    }
}

/// Round up to the next power of two (>= 1).
fn next_pow2(n: usize) -> usize {
    let mut p = 1;
    while p < n {
        p *= 2;
    }
    p
}

// ── TTL writer ──────────────────────────────────────────────────────────────

/// Assemble the TTL v1 blob from the cooked textures. Each texture's
/// pixel-then-CLUT payload is padded to a 4-byte boundary so the whole blob is
/// safe for the runtime's 4-aligned zero-copy reads.
fn write_ttl(texs: &[CookedTex]) -> Vec<u8> {
    let num = texs.len();

    let mut descs: Vec<u8> = Vec::with_capacity(num * 12);
    let mut data: Vec<u8> = Vec::new();

    for t in texs {
        let data_offset = data.len() as u32;
        let num_clut = t.clut.len(); // 16 -> stored as 16 (only 0 means 256)

        // TexDesc (12 bytes).
        push_u16(&mut descs, t.width);
        push_u16(&mut descs, t.height);
        descs.push(t.format);
        descs.push((num_clut & 0xFF) as u8);
        push_u16(&mut descs, 0); // reserved
        push_u32(&mut descs, data_offset);

        // Pixel bytes, then pad to even (CLUT halfwords need 2-byte alignment).
        data.extend_from_slice(&t.pixels);
        if data.len() % 2 != 0 {
            data.push(0);
        }
        // CLUT halfwords.
        for &c in &t.clut {
            push_u16(&mut data, c);
        }
        // Pad each entry to 4 bytes so every `data_offset` is 4-aligned.
        while data.len() % 4 != 0 {
            data.push(0);
        }
    }

    let mut out: Vec<u8> = Vec::with_capacity(8 + descs.len() + data.len());
    out.extend_from_slice(b"TTL\x01");
    push_u16(&mut out, num as u16);
    push_u16(&mut out, 0); // reserved
    out.extend_from_slice(&descs);
    out.extend_from_slice(&data);
    out
}

#[inline]
fn push_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[inline]
fn push_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
