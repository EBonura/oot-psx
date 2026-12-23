//! PRM v4 writer. Mirrors the byte layout the runtime reader (`game/src/prm.rs`)
//! expects: 20-byte header, 16-byte ChunkDesc[], per-chunk
//! positions|colors|uvs(pad4)|indices, then a 12-byte texture table
//! `(offset u32, len u32, mip1 u8, mip2 u8, mip3 u8, pad u8)` and PSoXide
//! `.psxt` texture blobs (parsed at runtime by `psx_asset::Texture`).
//!
//! v4 = v3 + mip levels: a texture's mip levels are appended to the texture
//! list after every base texture (so base ids are unchanged) and referenced by
//! id from the base's table entry (0xFF = none). The runtime picks a level per
//! triangle from its texel/pixel ratio.

use psxed_format::texture::{Depth, TextureHeader, MAGIC, VERSION};
use psxed_format::AssetHeader;

use crate::model::{Chunk, Ps1Texture};

/// Two cooked textures with the same size, format, wrap modes, pixels and palette (their own mips do not count: a mip level has none).
fn same_texture(a: &Ps1Texture, b: &Ps1Texture) -> bool {
    a.width == b.width && a.height == b.height && a.format == b.format && a.wrap_s == b.wrap_s && a.wrap_t == b.wrap_t && a.pixels == b.pixels && a.clut == b.clut
}

pub fn write_prm(chunks: &[Chunk], textures: &[Ps1Texture]) -> Vec<u8> {
    let num_chunks = chunks.len();
    // Flatten: bases first (ids unchanged), then each base's mip levels.
    let mut flat: Vec<&Ps1Texture> = textures.iter().collect();
    let mut mip_ids: Vec<[u8; 3]> = vec![[0xFF; 3]; textures.len()];
    for (i, t) in textures.iter().enumerate() {
        for (l, m) in t.mips.iter().take(3).enumerate() {
            if flat.len() >= 255 {
                break; // tex ids are u8; 0xFF is "none"
            }
            // A level that is byte for byte another level already in the table (a flat colour, or the same artwork under another
            // name) shares its slot (base textures keep their own, a level never leads to a level): the runtime's table holds a fixed number of slots per room (vram.rs MAX_TEX).
            if let Some(at) = (textures.len()..flat.len()).find(|&k| same_texture(flat[k], m)) {
                mip_ids[i][l] = at as u8;
                continue;
            }
            mip_ids[i][l] = flat.len() as u8;
            flat.push(m);
        }
    }
    let textures: &[&Ps1Texture] = &flat;
    let num_textures = textures.len();
    while mip_ids.len() < num_textures {
        mip_ids.push([0xFF; 3]);
    }
    let total_verts: usize = chunks.iter().map(|c| c.verts.len()).sum();
    let total_tris: usize = chunks.iter().map(|c| c.tris.len()).sum();

    // ── chunk data block (positions|colors|uvs(pad4)|indices per chunk) ──
    let mut chunk_data: Vec<u8> = Vec::new();
    let mut chunk_off: Vec<u32> = Vec::with_capacity(num_chunks);
    for c in chunks {
        chunk_off.push(chunk_data.len() as u32);
        for (i, v) in c.verts.iter().enumerate() {
            push_s16(&mut chunk_data, v.x);
            push_s16(&mut chunk_data, v.y);
            push_s16(&mut chunk_data, v.z);
            // The spare halfword carries the texture-coordinate bits above the 8 in the UV array.
            push_s16(&mut chunk_data, i16::from(c.uv_hi.get(i).copied().unwrap_or(0)));
        }
        for col in &c.colors {
            chunk_data.extend_from_slice(&[col.r, col.g, col.b, col.a]);
        }
        for uv in &c.uvs {
            chunk_data.extend_from_slice(&[uv.u, uv.v]);
        }
        while chunk_data.len() % 4 != 0 {
            chunk_data.push(0); // pad the UV section to 4 bytes
        }
        for t in &c.tris {
            chunk_data.extend_from_slice(&[
                t.v0, t.v1, t.v2, t.tex_id, t.flags, t.prim[0], t.prim[1], t.prim[2],
            ]);
        }
    }

    // ── texture blobs: each texture cooked as a PSoXide `.psxt` blob, with an
    // (offset, len) table so the runtime can hand each exact slice to
    // `psx_asset::Texture::from_bytes`. Offsets are relative to the blob region
    // (just past the table).
    let mut tex_blobs: Vec<u8> = Vec::new();
    let mut tex_table: Vec<(u32, u32)> = Vec::with_capacity(num_textures);
    for &t in textures {
        while tex_blobs.len() % 4 != 0 {
            tex_blobs.push(0);
        }
        let off = tex_blobs.len() as u32;
        let blob = build_psxt(t);
        tex_table.push((off, blob.len() as u32));
        tex_blobs.extend_from_slice(&blob);
    }

    let data_start = align4(20 + num_chunks * 16);
    let tex_start = align4(data_start + chunk_data.len());

    // ── assemble ──
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"PRM\x04");
    push_u16(&mut out, num_chunks as u16);
    push_u16(&mut out, total_verts as u16);
    push_u16(&mut out, total_tris as u16);
    push_u16(&mut out, num_textures as u16);
    push_u32(&mut out, data_start as u32);
    push_u32(&mut out, tex_start as u32);

    for (i, c) in chunks.iter().enumerate() {
        push_s16(&mut out, c.center[0]);
        push_s16(&mut out, c.center[1]);
        push_s16(&mut out, c.center[2]);
        push_s16(&mut out, c.radius);
        push_u16(&mut out, c.verts.len() as u16);
        push_u16(&mut out, c.tris.len() as u16);
        push_u32(&mut out, chunk_off[i]);
    }

    while out.len() < data_start {
        out.push(0);
    }
    out.extend_from_slice(&chunk_data);
    while out.len() < tex_start {
        out.push(0);
    }

    for (i, (off, len)) in tex_table.iter().enumerate() {
        push_u32(&mut out, *off);
        push_u32(&mut out, *len);
        out.extend_from_slice(&mip_ids[i]);
        out.push(0);
    }
    out.extend_from_slice(&tex_blobs);

    out
}

/// The textures of a cooked PRM, read back from its `.psxt` blobs (base levels only: the mip ids are dropped, wrap is not stored in a
/// blob and comes back as WRAP). `None` for a blob that is not a 4- or 8-bit texture.
pub fn read_textures(prm: &[u8]) -> Option<Vec<Ps1Texture>> {
    let u16_at = |o: usize| Some(u16::from_le_bytes(prm.get(o..o + 2)?.try_into().ok()?));
    let u32_at = |o: usize| Some(u32::from_le_bytes(prm.get(o..o + 4)?.try_into().ok()?));
    if prm.get(0..3)? != b"PRM" {
        return None;
    }
    let count = usize::from(u16_at(10)?);
    let table = u32_at(16)? as usize;
    let blobs = table + 12 * count;
    (0..count)
        .map(|i| {
            let b = blobs + u32_at(table + 12 * i)? as usize;
            let h = b + AssetHeader::SIZE;
            let format = match *prm.get(h)? { 4 => 0, 8 => 1, _ => return None };
            let (width, height) = (u16_at(h + 2)?, u16_at(h + 4)?);
            let (pixel_bytes, clut_bytes) = (u32_at(h + 8)? as usize, u32_at(h + 12)? as usize);
            let p = h + TextureHeader::SIZE;
            let pixels = prm.get(p..p + pixel_bytes)?.to_vec();
            let clut = prm.get(p + pixel_bytes..p + pixel_bytes + clut_bytes)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            Some(Ps1Texture { width, height, format, wrap_s: 0, wrap_t: 0, pixels, clut, mips: Vec::new() })
        })
        .collect()
}

/// The `.psxt` blob of texture `i` of a cooked PRM, as stored.
pub fn texture_blob(prm: &[u8], i: usize) -> Option<&[u8]> {
    let u16_at = |o: usize| Some(u16::from_le_bytes(prm.get(o..o + 2)?.try_into().ok()?));
    let u32_at = |o: usize| Some(u32::from_le_bytes(prm.get(o..o + 4)?.try_into().ok()?));
    let count = usize::from(u16_at(10)?);
    if i >= count {
        return None;
    }
    let table = u32_at(16)? as usize;
    let blobs = table + 12 * count;
    let (off, len) = (u32_at(table + 12 * i)? as usize, u32_at(table + 12 * i + 4)? as usize);
    prm.get(blobs + off..blobs + off + len)
}

/// [`--check-carried`](crate): `carrier`'s texture `index` is `source`'s texture 0 as stored, and `user` has no textures and every
/// textured tri of it draws `index`.
pub fn check_carried(carrier: &[u8], index: usize, source: &[u8], user: &[u8]) -> Result<(), String> {
    let carried = texture_blob(carrier, index).ok_or("the carrier has no such texture")?;
    if texture_blob(source, 0).ok_or("the source has no texture")? != carried {
        return Err("the carried texture is not the source's".into());
    }
    let u16_at = |o: usize| u16::from_le_bytes([user[o], user[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes([user[o], user[o + 1], user[o + 2], user[o + 3]]);
    if user.len() < 20 || u16_at(10) != 0 {
        return Err("the user keeps textures of its own".into());
    }
    let data = u32_at(12) as usize;
    for c in 0..usize::from(u16_at(4)) {
        let h = 20 + 16 * c;
        let (verts, tris, off) = (usize::from(u16_at(h + 8)), usize::from(u16_at(h + 10)), u32_at(h + 12) as usize);
        let uv_end = data + off + 14 * verts;
        let tri0 = uv_end + (4 - uv_end % 4) % 4;
        for t in 0..tris {
            let tex = usize::from(*user.get(tri0 + 8 * t + 3).ok_or("short user")?);
            if tex != 0xFF && tex != index {
                return Err(format!("a user tri draws texture {tex}"));
            }
        }
    }
    Ok(())
}

/// Cook one PS1 texture into a PSoXide `.psxt` blob (the format
/// `psx_asset::Texture` parses). Pixels are already GPU-packed; the CLUT is
/// padded to the depth's full entry count so the runtime can upload it as-is.
fn build_psxt(t: &Ps1Texture) -> Vec<u8> {
    let depth = if t.format == 0 {
        Depth::Bit4
    } else {
        Depth::Bit8
    };
    let entries = depth.clut_entries().unwrap() as usize; // 16 or 256
    let pixel_bytes = t.pixels.len();
    let clut_bytes = entries * 2;
    let payload_len = TextureHeader::SIZE + pixel_bytes + clut_bytes;

    let mut b = Vec::with_capacity(AssetHeader::SIZE + payload_len);
    // AssetHeader (12 B): magic, version, flags, payload_len.
    b.extend_from_slice(&MAGIC);
    push_u16(&mut b, VERSION);
    push_u16(&mut b, 0);
    push_u32(&mut b, payload_len as u32);
    // TextureHeader (16 B).
    b.push(depth as u8);
    b.push(0); // _pad
    push_u16(&mut b, t.width);
    push_u16(&mut b, t.height);
    push_u16(&mut b, entries as u16);
    push_u32(&mut b, pixel_bytes as u32);
    push_u32(&mut b, clut_bytes as u32);
    // Pixel block (already packed in GPU nibble order, rows halfword-aligned).
    b.extend_from_slice(&t.pixels);
    // CLUT block, ABGR1555 halfwords, padded to `entries` with transparent 0.
    for i in 0..entries {
        push_u16(&mut b, t.clut.get(i).copied().unwrap_or(0));
    }
    b
}

/// A one-line `chunks / verts / tris / textures` summary read back from a
/// finished PRM v3 blob (for extractor logging). `None` if the magic is wrong.
pub fn summary(blob: &[u8]) -> Option<String> {
    if blob.len() < 12 || &blob[0..3] != b"PRM" {
        return None;
    }
    let u16_at = |o: usize| u16::from_le_bytes([blob[o], blob[o + 1]]);
    Some(format!(
        "{} chunks, {} verts, {} tris, {} textures",
        u16_at(4),
        u16_at(6),
        u16_at(8),
        u16_at(10),
    ))
}

#[inline]
fn align4(n: usize) -> usize {
    (n + 3) & !3
}

#[inline]
fn push_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[inline]
fn push_s16(v: &mut Vec<u8>, x: i16) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[inline]
fn push_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// Append the animated-texture trailer: 48-byte records, then a 12-byte footer
/// `(records offset u32, count u16, version u16 = 2, "TANM")`, so a reader
/// finds it from the end and older readers ignore it. Record kinds (byte 0):
///
/// - 1 composite: comp, log2 w, log2 h, env alpha, segment, sum (1: the layers
///   are added at full weight, not lerped by the env alpha), pad; then two
///   20-byte layers.
/// - 2 UV scroll: tex; one layer at byte 8.
/// - 3 flipbook: base, frame count, shift, mask; frame ids from byte 8.
/// - 4 leak entry: entry, end env index opa, xlu (0xFF none); center xyz and
///   radius (i16) from byte 8.
/// - 5 leak alias: alias, entry, xlu, variant count; variant ids from byte 8.
///
/// Layer: src u8, sh_s i8, sh_t i8, pad; then per axis (s, t) c i16, k i16,
/// m u16, neg u8, pad. A record whose textures no longer have the size the
/// walker saw (the cook budget can shrink them) is dropped, which leaves that
/// texture's frame-0 bake static.
pub fn append_anim_section(blob: &mut Vec<u8>, ex: &crate::dl::Extractor, textures: &[Ps1Texture]) {
    use crate::dl::AnimLayer;
    use crate::scenecfg::{Axis, TileScroll};
    let same = |id: u8| -> bool {
        let (Some(c), Some(i)) = (textures.get(id as usize), ex.textures.get(id as usize)) else { return false };
        c.width == i.width && c.height == i.height
    };
    fn axis(r: &mut Vec<u8>, a: &Axis) {
        r.extend_from_slice(&a.c.to_le_bytes());
        r.extend_from_slice(&a.k.to_le_bytes());
        r.extend_from_slice(&a.m.to_le_bytes());
        r.push(a.neg as u8);
        r.push(0);
    }
    fn layer(r: &mut Vec<u8>, src: u8, sh_s: i8, sh_t: i8, sc: &TileScroll) {
        r.extend_from_slice(&[src, sh_s as u8, sh_t as u8, 0]);
        axis(r, &sc.s);
        axis(r, &sc.t);
    }
    let mut recs: Vec<Vec<u8>> = Vec::new();
    // The runtime has room for a few composites per room; give it the ones
    // covering the most surface first.
    let mut anims: Vec<&crate::dl::AnimTex> = ex.anims.iter().collect();
    let area = |id: u8| ex.usage.get(id as usize).map(|u| u.area_world).unwrap_or(0.0);
    anims.sort_by(|a, b| area(b.comp).partial_cmp(&area(a.comp)).unwrap_or(std::cmp::Ordering::Equal));
    for a in anims {
        // The composite's own texture is only its frame-0 stand-in (the runtime
        // repoints the slot), so the cook budget may shrink it; the sources it
        // reads must keep their size.
        if !a.layers.iter().all(|l: &AnimLayer| same(l.src)) {
            eprintln!("anim: dropped composite {} (cooked size changed)", a.comp);
            continue;
        }
        let mut r = vec![1, a.comp, a.w.trailing_zeros() as u8, a.h.trailing_zeros() as u8, a.env_a, a.seg, a.sum as u8, 0];
        for l in &a.layers {
            layer(&mut r, l.src, l.sh_s, l.sh_t, &l.scroll);
        }
        recs.push(r);
    }
    for u in &ex.uv_scrolls {
        if !same(u.tex) {
            eprintln!("anim: dropped UV scroll {} (cooked size changed)", u.tex);
            continue;
        }
        let mut r = vec![2, u.tex, 0, 0, 0, 0, 0, 0];
        layer(&mut r, u.tex, 0, 0, &u.scroll);
        recs.push(r);
    }
    for f in &ex.flips {
        if f.frames.len() > 40 {
            continue;
        }
        let mut r = vec![3, f.base, f.frames.len() as u8, f.shift, f.mask as u8, 0, 0, 0];
        r.extend_from_slice(&f.frames);
        recs.push(r);
    }
    if !ex.leak_aliases.is_empty() {
        for (i, e) in ex.leak_entries.iter().enumerate() {
            let mut r = vec![4, i as u8, e.end[0].unwrap_or(0xFF), e.end[1].unwrap_or(0xFF), 0, 0, 0, 0];
            for v in [e.center[0], e.center[1], e.center[2], e.radius] {
                r.extend_from_slice(&v.to_le_bytes());
            }
            recs.push(r);
        }
        for a in &ex.leak_aliases {
            let mut r = vec![5, a.alias, a.entry, a.xlu as u8, a.variants.len() as u8, 0, 0, 0];
            r.extend_from_slice(&a.variants);
            recs.push(r);
        }
    }
    if recs.is_empty() {
        return;
    }
    while blob.len() % 4 != 0 {
        blob.push(0);
    }
    let start = blob.len() as u32;
    for mut r in recs.iter().cloned() {
        r.resize(48, 0);
        blob.extend_from_slice(&r);
    }
    blob.extend_from_slice(&start.to_le_bytes());
    blob.extend_from_slice(&(recs.len() as u16).to_le_bytes());
    blob.extend_from_slice(&2u16.to_le_bytes());
    blob.extend_from_slice(b"TANM");
    println!(
        "  anim: {} composite(s), {} UV scroll(s), {} flipbook(s), {} env-leak alias(es) over {} entries",
        ex.anims.len(),
        ex.uv_scrolls.len(),
        ex.flips.len(),
        ex.leak_aliases.len(),
        ex.leak_entries.len()
    );
}

/// Append the static-actor instance table: 8-byte records `(entry u16, sub u8,
/// kind u8 | 0x80 when drawn by default, first chunk u16, chunk count u16)`, then a
/// 12-byte footer `(records offset u32, count u16, version u16 = 1, "INST")`. Sections
/// chain from the end of the blob (the `TANM` footer, when there is one, comes last
/// and its records offset marks where this section's footer ends), so a reader walks
/// back footer by footer and an older reader still finds `TANM` at the very end.
pub fn append_inst_section(blob: &mut Vec<u8>, insts: &[crate::instances::Inst]) {
    if insts.is_empty() {
        return;
    }
    while blob.len() % 4 != 0 {
        blob.push(0);
    }
    let start = blob.len() as u32;
    for i in insts {
        blob.extend_from_slice(&i.entry.to_le_bytes());
        blob.push(i.sub);
        blob.push(i.kind | if i.on { 0x80 } else { 0 });
        blob.extend_from_slice(&i.first.to_le_bytes());
        blob.extend_from_slice(&i.count.to_le_bytes());
    }
    blob.extend_from_slice(&start.to_le_bytes());
    blob.extend_from_slice(&(insts.len() as u16).to_le_bytes());
    blob.extend_from_slice(&1u16.to_le_bytes());
    blob.extend_from_slice(b"INST");
}
