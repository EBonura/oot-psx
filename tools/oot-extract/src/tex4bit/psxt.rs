//! Finding, parsing and rewriting `.psxt` texture blobs inside the cooked data files.

use std::path::{Path, PathBuf};

/// One parsed `.psxt` blob and where it sits in its file.
#[derive(Clone)]
pub struct Blob {
    pub file: PathBuf,
    /// Byte offset of the `PSXT` magic in the file.
    pub offset: usize,
    /// Total blob length (12-byte asset header plus payload).
    pub len: usize,
    pub depth: u8,
    pub width: usize,
    pub height: usize,
    /// All CLUT entries as stored.
    pub clut: Vec<u16>,
    /// Packed pixel bytes as stored.
    pub pixels: Vec<u8>,
    /// Container the texture lives in: `psxt`, `skm`, `ttl`, `oshp`, `oskb`.
    pub kind: &'static str,
    /// Offset of the container's texture descriptor (SKM and TTL), 0 otherwise.
    pub desc_off: usize,
    /// Slot number in the container (table index, face or config).
    pub slot: usize,
}

impl Blob {
    /// Palette index of every texel, row-major (4-bit: low nibble first, rows contiguous).
    pub fn indices(&self) -> Vec<u8> {
        let n = self.width * self.height;
        (0..n)
            .map(|i| match self.depth {
                4 => {
                    let b = self.pixels.get(i / 2).copied().unwrap_or(0);
                    if i % 2 == 0 {
                        b & 15
                    } else {
                        b >> 4
                    }
                }
                _ => self.pixels.get(i).copied().unwrap_or(0),
            })
            .collect()
    }

    /// Content hash used to merge identical textures that several files carry.
    pub fn hash(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        let mut feed = |b: u8| {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        };
        feed(self.depth);
        for b in (self.width as u32)
            .to_le_bytes()
            .into_iter()
            .chain((self.height as u32).to_le_bytes())
        {
            feed(b);
        }
        for &c in &self.clut {
            feed(c as u8);
            feed((c >> 8) as u8);
        }
        for &b in &self.pixels {
            feed(b);
        }
        h
    }
}

fn u16_at(b: &[u8], o: usize) -> usize {
    usize::from(u16::from_le_bytes([b[o], b[o + 1]]))
}

fn u32_at(b: &[u8], o: usize) -> usize {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize
}

/// Parse a `.psxt` blob at `o`, or `None` when the bytes there are not a consistent one.
pub fn parse_at(bytes: &[u8], o: usize, file: &Path) -> Option<Blob> {
    if bytes.len() < o + 28 || &bytes[o..o + 4] != b"PSXT" || u16_at(bytes, o + 4) != 1 {
        return None;
    }
    let payload = u32_at(bytes, o + 8);
    let t = o + 12;
    let depth = bytes[t];
    if !matches!(depth, 4 | 8 | 15) {
        return None;
    }
    let (w, h) = (u16_at(bytes, t + 2), u16_at(bytes, t + 4));
    let entries = u16_at(bytes, t + 6);
    let (pb, cb) = (u32_at(bytes, t + 8), u32_at(bytes, t + 12));
    if payload != 16 + pb + cb
        || cb != entries * 2
        || o + 12 + payload > bytes.len()
        || w == 0
        || h == 0
    {
        return None;
    }
    let p = t + 16;
    let clut = (0..entries)
        .map(|i| u16_at(bytes, p + pb + i * 2) as u16)
        .collect();
    Some(Blob {
        file: file.to_path_buf(),
        offset: o,
        len: 12 + payload,
        depth,
        width: w,
        height: h,
        clut,
        pixels: bytes[p..p + pb].to_vec(),
        kind: "psxt",
        desc_off: 0,
        slot: 0,
    })
}

/// Every consistent blob in a file, by raw magic scan.
pub fn scan_file(path: &Path, bytes: &[u8]) -> Vec<Blob> {
    let mut out = Vec::new();
    let mut o = 0;
    while o + 4 <= bytes.len() {
        if &bytes[o..o + 4] == b"PSXT" {
            if let Some(b) = parse_at(bytes, o, path) {
                o += b.len;
                out.push(b);
                continue;
            }
        }
        o += 1;
    }
    out
}

/// All regular files below `dir`, sorted.
pub fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// A parsed PRM v4 file: its texture table and per-texture triangle usage.
pub struct Prm {
    pub tex_start: usize,
    /// `(offset, len, mips)` per table entry (offset relative to the blob region).
    pub table: Vec<(usize, usize, [u8; 3])>,
    /// Triangles that sample each texture id.
    pub tris: Vec<usize>,
    /// Summed 3D area of those triangles (model units squared).
    pub area: Vec<f64>,
    /// Summed texture-space area of those triangles (texels squared, tiling counted).
    pub texel_area: Vec<f64>,
}

pub fn parse_prm(b: &[u8]) -> Option<Prm> {
    if b.len() < 20 || &b[0..3] != b"PRM" || b[3] != 4 {
        return None;
    }
    let nchunks = u16_at(b, 4);
    let ntex = u16_at(b, 10);
    let data_start = u32_at(b, 12);
    let tex_start = u32_at(b, 16);
    let mut tris = vec![0usize; ntex];
    let mut area = vec![0f64; ntex];
    let mut texel_area = vec![0f64; ntex];
    for c in 0..nchunks {
        let d = 20 + c * 16;
        let (nv, nt, off) = (u16_at(b, d + 8), u16_at(b, d + 10), u32_at(b, d + 12));
        let base = data_start + off;
        let pos = base;
        let uvs = base + nv * 8 + nv * 4;
        let tri0 = uvs + ((nv * 2 + 3) & !3);
        for t in 0..nt {
            let o = tri0 + t * 8;
            let (v0, v1, v2, tex) = (
                b[o] as usize,
                b[o + 1] as usize,
                b[o + 2] as usize,
                b[o + 3] as usize,
            );
            if tex >= ntex || v0 >= nv || v1 >= nv || v2 >= nv {
                continue;
            }
            let p = |v: usize| {
                let q = pos + v * 8;
                let s = |k: usize| f64::from(i16::from_le_bytes([b[q + k], b[q + k + 1]]));
                [s(0), s(2), s(4)]
            };
            let uv = |v: usize| {
                let q = uvs + v * 2;
                [f64::from(b[q]), f64::from(b[q + 1])]
            };
            let (a, bb, cc) = (p(v0), p(v1), p(v2));
            let e1 = [bb[0] - a[0], bb[1] - a[1], bb[2] - a[2]];
            let e2 = [cc[0] - a[0], cc[1] - a[1], cc[2] - a[2]];
            let cr = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            let ar = 0.5 * (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
            let (ua, ub, uc) = (uv(v0), uv(v1), uv(v2));
            let ta =
                0.5 * ((ub[0] - ua[0]) * (uc[1] - ua[1]) - (uc[0] - ua[0]) * (ub[1] - ua[1])).abs();
            tris[tex] += 1;
            area[tex] += ar;
            texel_area[tex] += ta;
        }
    }
    let mut table = Vec::new();
    for i in 0..ntex {
        let e = tex_start + i * 12;
        table.push((
            u32_at(b, e),
            u32_at(b, e + 4),
            [b[e + 8], b[e + 9], b[e + 10]],
        ));
    }
    Some(Prm {
        tex_start: tex_start + ntex * 12,
        table,
        tris,
        area,
        texel_area,
    })
}

/// Serialise a 4-bit blob (asset header, texture header, packed pixels, 16 CLUT entries).
pub fn build_4bit(w: usize, h: usize, indices: &[u8], clut: &[u16]) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(indices.len().div_ceil(2));
    for pair in indices.chunks(2) {
        pixels.push(pair[0] & 15 | (pair.get(1).copied().unwrap_or(0) & 15) << 4);
    }
    let payload = 16 + pixels.len() + 32;
    let mut b = Vec::with_capacity(12 + payload);
    b.extend_from_slice(b"PSXT");
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(&(payload as u32).to_le_bytes());
    b.push(4);
    b.push(0);
    b.extend_from_slice(&(w as u16).to_le_bytes());
    b.extend_from_slice(&(h as u16).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
    b.extend_from_slice(&32u32.to_le_bytes());
    b.extend_from_slice(&pixels);
    for i in 0..16 {
        b.extend_from_slice(&clut.get(i).copied().unwrap_or(0).to_le_bytes());
    }
    b
}

/// Textures of a descriptor-table container (SKM actors, the title's TTL): `(desc_off, w, h,
/// format, clut entries, data offset)` per texture.
fn desc_table(
    bytes: &[u8],
    first: usize,
    n: usize,
    base: usize,
) -> Vec<(usize, usize, usize, u8, usize, usize)> {
    let mut out = Vec::new();
    for i in 0..n {
        let d = first + i * 12;
        if d + 12 > bytes.len() {
            break;
        }
        let nclut = usize::from(bytes[d + 5]);
        out.push((
            d,
            u16_at(bytes, d),
            u16_at(bytes, d + 2),
            bytes[d + 4],
            if nclut == 0 { 256 } else { nclut },
            base + u32_at(bytes, d + 8),
        ));
    }
    out
}

fn table_blobs(
    path: &Path,
    bytes: &[u8],
    table: &[(usize, usize, usize, u8, usize, usize)],
    kind: &'static str,
) -> Vec<Blob> {
    let mut out = Vec::new();
    for (slot, &(d, w, h, fmt, nclut, off)) in table.iter().enumerate() {
        let (depth, pb) = if fmt == 1 {
            (8, w * h)
        } else {
            (4, (w * h).div_ceil(2))
        };
        if off + pb + nclut * 2 > bytes.len() || w == 0 || h == 0 {
            continue;
        }
        let clut = (0..nclut)
            .map(|i| u16_at(bytes, off + pb + i * 2) as u16)
            .collect();
        out.push(Blob {
            file: path.to_path_buf(),
            offset: off,
            len: pb + nclut * 2,
            depth,
            width: w,
            height: h,
            clut,
            pixels: bytes[off..off + pb].to_vec(),
            kind,
            desc_off: d,
            slot,
        });
    }
    out
}

/// SKM v4 actor textures.
pub fn scan_skm(path: &Path, b: &[u8]) -> Vec<Blob> {
    if b.len() < 28 || &b[0..3] != b"SKM" {
        return Vec::new();
    }
    let (n, tex_start) = (u16_at(b, 6), u32_at(b, 16));
    if tex_start + n * 12 > b.len() {
        return Vec::new();
    }
    let t = desc_table(b, tex_start, n, tex_start + n * 12);
    table_blobs(path, b, &t, "skm")
}

/// Texture slots the SKM swaps at run time (Link's eyes): they must keep their depth.
pub fn skm_swap_targets(b: &[u8]) -> Vec<usize> {
    let l = b.len();
    if l < 12 || &b[l - 4..] != b"SWAP" {
        return Vec::new();
    }
    let (recs, count) = (u32_at(b, l - 12), u16_at(b, l - 8));
    (0..count)
        .filter(|i| recs + i * 8 + 2 <= l)
        .map(|i| u16_at(b, recs + i * 8))
        .collect()
}

/// The title's TTL textures.
pub fn scan_ttl(path: &Path, b: &[u8]) -> Vec<Blob> {
    if b.len() < 8 || &b[0..4] != b"TTL\x01" {
        return Vec::new();
    }
    let n = u16_at(b, 4);
    let t = desc_table(b, 8, n, 8 + n * 12);
    table_blobs(path, b, &t, "ttl")
}

/// Pre-rendered panoramas (`OSHP`): 256x256 CI8 faces, each with its own 256-entry CLUT.
pub fn scan_oshp(path: &Path, b: &[u8]) -> Vec<Blob> {
    if b.len() < 8 || &b[0..4] != b"OSHP" || b[4] != 1 {
        return Vec::new();
    }
    let n = u16_at(b, 6);
    let mut out = Vec::new();
    for f in 0..n {
        let o = 8 + f * (512 + 65536);
        if o + 512 + 65536 > b.len() {
            break;
        }
        out.push(Blob {
            file: path.to_path_buf(),
            offset: o + 512,
            len: 65536,
            depth: 8,
            width: 256,
            height: 256,
            clut: (0..256).map(|i| u16_at(b, o + i * 2) as u16).collect(),
            pixels: b[o + 512..o + 512 + 65536].to_vec(),
            kind: "oshp",
            desc_off: 0,
            slot: f,
        });
    }
    out
}

/// Skybox configs (`OSKB`): four 64x32 sides and a 64x64 top sharing one CLUT, stacked as one
/// 64x192 image so the palette is chosen jointly.
pub fn scan_oskb(path: &Path, b: &[u8]) -> Vec<Blob> {
    if b.len() < 8 || &b[0..4] != b"OSKB" || b[4] != 1 {
        return Vec::new();
    }
    let n = u16_at(b, 6);
    let each = 512 + 4 * 64 * 32 + 64 * 64;
    let mut out = Vec::new();
    for c in 0..n {
        let o = 8 + c * each;
        if o + each > b.len() {
            break;
        }
        out.push(Blob {
            file: path.to_path_buf(),
            offset: o + 512,
            len: each - 512,
            depth: 8,
            width: 64,
            height: 192,
            clut: (0..256).map(|i| u16_at(b, o + i * 2) as u16).collect(),
            pixels: b[o + 512..o + each].to_vec(),
            kind: "oskb",
            desc_off: 0,
            slot: c,
        });
    }
    out
}

/// Every texture a data file carries, whatever its container.
pub fn scan_any(path: &Path, b: &[u8]) -> Vec<Blob> {
    let mut v = scan_file(path, b);
    v.extend(scan_skm(path, b));
    v.extend(scan_ttl(path, b));
    v.extend(scan_oshp(path, b));
    v.extend(scan_oskb(path, b));
    v
}
