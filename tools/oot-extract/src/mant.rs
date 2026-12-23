//! Ganondorf's cape (`ovl_En_Ganon_Mant`, the creation story's vision): `gMantDL`'s triangles over `gMant1Vtx` with `gMantTex`.
//!
//! The cape is a cloth of 12 strands of 12 joints the game moves every update (`EnGanonMant_UpdateStrand`) and writes into the
//! vertices (`EnGanonMant_UpdateVertices`: strand `i`, joint `j` is vertex `12 * i + 11 - j`). The cook keeps the triangles, the
//! texture coordinates and the texture, and stores each vertex's own index as its X (Y and Z 0): the runtime (`game/src/story.rs`)
//! puts every vertex at its joint before the draw. One chunk, the vertices in their original order.
use crate::model::{Chunk, Rgba, Tri, Uv, Vtx, TRI_DOUBLE_SIDED};
use crate::rom::{Rom, Segments};
use crate::texture::{self, TexInfo};

/// Where the asset block (`gMantTex` first, the offsets of ovl_En_Ganon_Mant.xml) starts in the overlay file: after its code and the
/// cloth's tables (NTSC 1.2; `gMantMaterialDL` and `gMantDL` end on G_ENDDL exactly there).
const BASE: usize = 0x11E8;
const TEX_W: u16 = 32;
const TEX_H: u16 = 64;
const VTX_AT: usize = BASE + 0x1800;
const VTX_COUNT: usize = 144;
const DL_AT: usize = BASE + 0x21B0;

pub fn extract(rom: &Rom) -> Option<Vec<u8>> {
    let ovl = rom.file_by_name("ovl_En_Ganon_Mant").ok()?;
    // gMantTex: RGBA16 32x64 at the start of the asset block. gMantMaterialDL's tile mirrors S over its 32 texels (G_TX_MIRROR, mask
    // 5) and clamps T (mask 6): the vertices' S runs 0..64 texels, so the mirror is baked into a 64-wide texture.
    let texels: Vec<texture::Rgba8> = (0..2 * usize::from(TEX_W) * usize::from(TEX_H))
        .map(|i| {
            let (x, y) = (i % 64, i / 64);
            let x = if x < 32 { x } else { 63 - x };
            let at = BASE + 2 * (y * usize::from(TEX_W) + x);
            texture::rgba16_to_rgba8(u16::from_be_bytes([ovl[at], ovl[at + 1]]))
        })
        .collect();
    let info = TexInfo {
        timg_addr: 0, fmt: 0, siz: 2, width: 2 * TEX_W, height: TEX_H, tlut_addr: 0, wrap_s: 2, wrap_t: 2,
        needs_alpha: false, no_prefilter: false, baked: Some(texels),
    };
    let tex = texture::convert(&info, &Segments::new());
    let mut chunk = Chunk::default();
    let (mut smax, mut tmax) = (i32::MIN, i32::MIN);
    for v in 0..VTX_COUNT {
        let at = VTX_AT + 16 * v;
        let s = i32::from(i16::from_be_bytes([ovl[at + 8], ovl[at + 9]]));
        let t = i32::from(i16::from_be_bytes([ovl[at + 10], ovl[at + 11]]));
        smax = smax.max(s);
        tmax = tmax.max(t);
        // S10.5 texel coordinates.
        chunk.verts.push(Vtx { x: v as i16, y: 0, z: 0 });
        chunk.colors.push(Rgba { r: 128, g: 128, b: 128, a: 255 });
        chunk.uvs.push(Uv { u: (s >> 5).clamp(0, 63) as u8, v: (t >> 5).clamp(0, 63) as u8 });
    }
    // gMantDL: G_VTX loads from segment 0x0C (the vertices), G_TRI1 / G_TRI2 draw from the loaded buffer.
    let mut buffer = [0u8; 64];
    let mut at = DL_AT;
    loop {
        let w0 = u32::from_be_bytes(ovl.get(at..at + 4)?.try_into().ok()?);
        let w1 = u32::from_be_bytes(ovl.get(at + 4..at + 8)?.try_into().ok()?);
        at += 8;
        let tri = |w: u32, b: &[u8; 64]| -> Tri {
            let i = |k: u32| b[(((w >> k) & 0xFF) / 2) as usize];
            Tri { v0: i(16), v1: i(8), v2: i(0), tex_id: 0, flags: TRI_DOUBLE_SIDED, prim: [255, 255, 255] }
        };
        match w0 >> 24 {
            0x01 => {
                let n = (w0 >> 12) & 0xFF;
                let end = (w0 >> 1) & 0x7F;
                if w1 >> 24 != 0x0C { return None; }
                let first = ((w1 & 0xFF_FFFF) / 16) as usize;
                for k in 0..n {
                    let slot = (end - n + k) as usize;
                    let v = first + k as usize;
                    if slot >= 64 || v >= VTX_COUNT { return None; }
                    buffer[slot] = v as u8;
                }
            }
            0x05 => chunk.tris.push(tri(w0, &buffer)),
            0x06 | 0x07 => {
                chunk.tris.push(tri(w0, &buffer));
                chunk.tris.push(tri(w1, &buffer));
            }
            0xDF => break,
            _ => {}
        }
        if at > DL_AT + 8 * 200 { return None; }
    }
    println!("Ganondorf cape: {} tris, s max {smax}, t max {tmax}", chunk.tris.len());
    chunk.radius = 0;
    Some(crate::prm::write_prm(&[chunk], &[tex, crate::lightning::cook(&rom.file_by_name("gameplay_keep").ok()?)]))
}
