//! The attention arrow over the actor Navi offers (`gLockOnArrowDL`, gameplay_keep), drawn by
//! `Attention_Draw` (z_actor.c) and in the port by `game/src/attention_arrow.rs`.
//!
//! The display list loads `gHilite3Tex` (I8 8x8) and draws the arrow with `G_LIGHTING |
//! G_TEXTURE_GEN | G_TEXTURE_GEN_LINEAR` and the combiner `TEXEL0 * PRIMITIVE`, alpha 1: the colour of
//! each pixel is the texel the vertex normal picks (spherical texgen against the LookAt), tinted by the
//! attention colour. No depth compare (render mode 0x00552048), so it draws over the scene.
//!
//! `--lock-on-arrow <out>` walks the list and writes, little endian:
//! * `u8` position count, triangle count, 0, 0
//! * positions: `[i16; 3]` each, the model's unique vertex positions times the draw's scale, Q8 units
//! * triangles in display-list order: `[u8; 3]` positions, then each corner's vertex normal, `[i8; 3]` three times
//! * the texture, 64 bytes I8, row major
//! * `S_TEXEL[32]`, `T_TEXEL[32]`: the texel column / row that a normal-vs-LookAt dot product picks, for
//!   32 equal bins of the dot over -1..1 (bin centres): `acos(-dot) * 1024 / pi` texture coordinate
//!   (the RSP's linear texgen), times the `gsSPTexture` scale, the tile shift, then the tile's mirror
//!   wrap over its mask. Precomputed here so the game needs no arc cosine.
//!
//! The list's offsets follow `assets/xml/objects/gameplay_keep.xml` for NTSC 1.2: `gLockOnArrowVtx` (47)
//! right after `gGameplayKeepDL_C8B0` (14 commands, ending at 0xC920), the list after the vertices. Every
//! command the walk relies on is checked, so a different list fails instead of cooking a wrong model.

/// `gLockOnArrowVtx` and `gLockOnArrowDL` in gameplay_keep.
const VTX: usize = 0xC920;
const VTX_COUNT: usize = 47;
const DL: usize = VTX + VTX_COUNT * 16;
/// Bins of the texgen tables.
const BINS: usize = 32;

pub fn extract(keep: &[u8]) -> Result<Vec<u8>, String> {
    let word = |at: usize| -> Result<u32, String> {
        keep.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or_else(|| format!("gameplay_keep ends at {at:#x}"))
    };
    let mut buffer = [usize::MAX; 32];
    let mut tris: Vec<[usize; 3]> = Vec::new();
    let mut texture = None;
    let mut scale = None;
    let mut tile = None;
    let mut geometry = None;
    let mut combine = None;
    let mut render = None;
    let mut at = DL;
    loop {
        let (w0, w1) = (word(at)?, word(at + 4)?);
        at += 8;
        if at > DL + 34 * 8 {
            return Err("gLockOnArrowDL runs past its 34 commands".into());
        }
        let tri = |w: u32| -> Result<[usize; 3], String> {
            let slot = |shift: u32| {
                let index = ((w >> shift) & 0xFF) as usize / 2;
                buffer.get(index).copied().filter(|v| *v != usize::MAX)
                    .ok_or_else(|| format!("triangle reads unloaded vertex slot {index}"))
            };
            Ok([slot(16)?, slot(8)?, slot(0)?])
        };
        match w0 >> 24 {
            // G_VTX: count, end slot, segmented address.
            0x01 => {
                let count = ((w0 >> 12) & 0xFF) as usize;
                let end = ((w0 >> 1) & 0x7F) as usize;
                let address = (w1 & 0x00FF_FFFF) as usize;
                if w1 >> 24 != 4 || address < VTX || (address - VTX) % 16 != 0 || (address - VTX) / 16 + count > VTX_COUNT
                    || count > end || end > buffer.len() {
                    return Err(format!("unexpected G_VTX {w0:08x} {w1:08x}"));
                }
                for k in 0..count {
                    buffer[end - count + k] = (address - VTX) / 16 + k;
                }
            }
            0x05 => tris.push(tri(w0)?),
            0x06 => {
                tris.push(tri(w0)?);
                tris.push(tri(w1)?);
            }
            // G_TEXTURE: on, scale s and t.
            0xD7 => scale = Some(((w1 >> 16) as u16, w1 as u16)),
            // G_SETTIMG
            0xFD => texture = Some((w0, (w1 & 0x00FF_FFFF) as usize, w1 >> 24)),
            // G_SETTILE of the render tile (tile 0).
            0xF5 if (w1 >> 24) & 7 == 0 => tile = Some((w0, w1)),
            0xD9 => geometry = Some(w1),
            0xFC => combine = Some((w0, w1)),
            0xE2 => render = Some(w1),
            0xDF => break,
            _ => {}
        }
    }
    // The state the cook below assumes: texgen linear with lighting (normals), TEXEL0 * PRIMITIVE.
    if geometry != Some(0x000E_0400) {
        return Err(format!("geometry mode {geometry:x?}, not lighting | texgen | texgen linear | cull back"));
    }
    if combine != Some((0xFC11_FE23, 0xFFFF_FDF8)) || render != Some(0x0055_2048) {
        return Err(format!("combiner {combine:x?} or render mode {render:x?} changed"));
    }
    let (timg, tex_at, tex_segment) = texture.ok_or("no G_SETTIMG")?;
    // I8 (format 4, size 1), segment 4.
    if timg >> 19 & 0x1F != 0x12 || tex_segment != 4 {
        return Err(format!("texture image {timg:08x}"));
    }
    let tex = keep.get(tex_at..tex_at + 64).ok_or("texture past the file")?;
    let (s_scale, t_scale) = scale.ok_or("no G_TEXTURE")?;
    let (tile0, tile1) = tile.ok_or("no render tile")?;
    // I8 render tile: cms/cmt mirror, masks 3 (8 texels), shifts from the command.
    if tile0 >> 19 & 0x1F != 0x11 {
        return Err(format!("render tile {tile0:08x}"));
    }
    let cmt = (tile1 >> 18) & 3;
    let mask_t = (tile1 >> 14) & 0xF;
    let shift_t = (tile1 >> 10) & 0xF;
    let cms = (tile1 >> 8) & 3;
    let mask_s = (tile1 >> 4) & 0xF;
    let shift_s = tile1 & 0xF;
    if cmt != 1 || cms != 1 || mask_s != 3 || mask_t != 3 || shift_s > 10 || shift_t > 10 {
        return Err(format!("render tile wrap {tile1:08x}, not mirrored over 8 texels"));
    }
    if tris.len() != 34 {
        return Err(format!("{} triangles, expected 34", tris.len()));
    }

    // Unique positions, pre-scaled by Attention_Draw's Matrix_Scale((iREG(27) + 35) / 1000, (iREG(28) + 60) / 1000,
    // (iREG(29) + 50) / 1000) (the REGs are zero) into Q8 units; each triangle then names its three positions and carries
    // its three vertex normals (the PS1 shades each corner by the texel its normal picks, see game/src/attention_arrow.rs).
    let vertex = |i: usize| {
        let o = VTX + i * 16;
        let half = |k: usize| i16::from_be_bytes([keep[o + k], keep[o + k + 1]]);
        ([half(0), half(2), half(4)], [keep[o + 12] as i8, keep[o + 13] as i8, keep[o + 14] as i8])
    };
    let mut positions: Vec<[i16; 3]> = Vec::new();
    let mut index_of = Vec::new();
    for i in 0..VTX_COUNT {
        let (p, _) = vertex(i);
        index_of.push(positions.iter().position(|q| *q == p).unwrap_or_else(|| {
            positions.push(p);
            positions.len() - 1
        }));
    }
    const SCALE: [f64; 3] = [0.035, 0.06, 0.05];
    let mut out = vec![positions.len() as u8, tris.len() as u8, 0, 0];
    for p in &positions {
        for k in 0..3 {
            let q8 = (f64::from(p[k]) * SCALE[k] * 256.0).round() as i16;
            out.extend_from_slice(&q8.to_le_bytes());
        }
    }
    for t in &tris {
        out.extend(t.iter().map(|v| index_of[*v] as u8));
        for v in t {
            out.extend(vertex(*v).1.iter().map(|c| *c as u8));
        }
    }
    out.extend_from_slice(tex);
    // Texel index along one axis: the coordinate in texels, the tile shift, the mirror over 8.
    let texel = |dot: f64, scale: u16, shift: u32| -> u8 {
        let coordinate = (-dot).acos() * 1024.0 / std::f64::consts::PI * f64::from(scale) / 65536.0;
        let shifted = coordinate / f64::from(1u32 << shift);
        let wrapped = (shifted.floor() as i64).rem_euclid(16) as u8;
        if wrapped >= 8 { 15 - wrapped } else { wrapped }
    };
    for (scale, shift) in [(s_scale, shift_s), (t_scale, shift_t)] {
        for bin in 0..BINS {
            let dot = -1.0 + (2 * bin + 1) as f64 / BINS as f64;
            out.push(texel(dot, scale, shift));
        }
    }
    Ok(out)
}
