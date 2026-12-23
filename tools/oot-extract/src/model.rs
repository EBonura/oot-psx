//! In-memory room model that the DL walker fills and the PRM writer consumes.

// Tri::flags bits (mirror the runtime `game/src/prm.rs`). Modes 0/1/2
// (OPA/XLU/DEC) live in bits 0-1 and are written inline by the DL walker.
pub const TRI_FLAT_COLOR: u8 = 4;
pub const TRI_DOUBLE_SIDED: u8 = 8;
/// Bit 4: the combiner does not use SHADE, so the vertex colour must not
/// modulate the texel (render the texture neutral). Two-texture-blend terrain.
pub const TRI_NO_SHADE: u8 = 16;
/// Combined with TRI_FLAT_COLOR: untextured SHADE * PRIMITIVE, preserving
/// vertex lighting instead of collapsing the face to a constant prim colour.
pub const TRI_FLAT_SHADED: u8 = TRI_NO_SHADE;
/// Bit 5: lit tri -- the three vertices' "colour" bytes are actually the N64
/// vertex NORMAL (signed). The runtime relights them per frame from the scene's
/// env lights (room.rs) instead of the extractor baking a fixed "noon sun" shade.
pub const TRI_LIT: u8 = 32;
/// The N64 drew this tri with texel alpha shaping coverage (CVG_X_ALPHA or an
/// alpha compare: TEX_EDGE cutouts), so its texture has see-through texels.
pub const TRI_CUTOUT: u8 = 64;
/// This tri `(a, b, c)` and the next one `(c, b, d)` (same material, sharing
/// the edge b-c) form the GPU quad `a, b, c, d` (GP0 3Ch draws exactly those
/// two triangles), so the runtime can send one GT4 packet for both.
pub const TRI_QUAD: u8 = 128;
/// Mode 3 (bits 0-1): a decal whose texture was baked for the PS1 blend
/// (`Extractor::bake_decals`): drawn semi-transparent, sorted like mode 2.
pub const TRI_MODE_DECB: u8 = 3;
/// On a mode-3 tri, bit 7: blend subtractively (black decals) instead of
/// averaging. Shares the bit with `TRI_QUAD`, which only the opt-in `OOT_QUADS`
/// pairing sets (and the runtime ignores).
pub const TRI_DECAL_SUB: u8 = 128;

#[derive(Clone, Copy, Default)]
pub struct Vtx {
    pub x: i16,
    pub y: i16,
    pub z: i16,
}

#[derive(Clone, Copy, Default)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

#[derive(Clone, Copy, Default)]
pub struct Uv {
    pub u: u8,
    pub v: u8,
}

#[derive(Clone, Copy, Default)]
pub struct Tri {
    pub v0: u8,
    pub v1: u8,
    pub v2: u8,
    pub tex_id: u8,
    pub flags: u8,
    pub prim: [u8; 3],
}

/// One mesh chunk: parallel vertex arrays + triangles + a bounding sphere.
#[derive(Default)]
pub struct Chunk {
    pub verts: Vec<Vtx>,
    pub colors: Vec<Rgba>,
    pub uvs: Vec<Uv>,
    pub tris: Vec<Tri>,
    /// Per-vertex matrix-limb index (SKM flex skeletons only; empty otherwise).
    /// OoT flex limb DLs switch matrices mid-list (G_MTX seg 0xD) so meshes
    /// stretch across joints; this records which limb's matrix each vertex was
    /// loaded under. The room path leaves it empty (one matrix per chunk).
    pub mtx: Vec<u8>,
    /// Per triangle: its stored texture coordinates differ from the ROM's (the `OOT_UVAUDIT_OUT`
    /// census; empty when the chunk did not come from the display-list walker).
    pub uv_bad: Vec<bool>,
    /// Per vertex: the bits of its texture coordinates above the 8 in `uvs` (bits 0..1 U, 2..3 V),
    /// written to the PRM vertex's spare halfword. A coordinate is `u8 + 256 * hi`. Empty = all
    /// zero.
    pub uv_hi: Vec<u8>,
    pub center: [i16; 3],
    pub radius: i16,
}

impl Chunk {
    /// Merge vertices whose position, colour/normal bytes and texel coords are all
    /// identical (the DL walker emits one per `G_VTX` load, so a corner reached
    /// through two loads appears twice), keeping first-use order and remapping the
    /// tris. The renderer pays per vertex (projection, outcodes, lighting, fog), and
    /// identical inputs give identical outputs, so the picture does not change.
    /// Not for chunks whose vertex order means something else (matrix-tagged
    /// skeleton meshes, animation flipbook bases).
    pub fn weld(&mut self) {
        if !self.mtx.is_empty() {
            return;
        }
        let mut seen: std::collections::HashMap<(i16, i16, i16, u8, u8, u8, u8, u8, u8, u8), u8> =
            std::collections::HashMap::new();
        let mut remap = vec![0u8; self.verts.len()];
        let mut verts = Vec::new();
        let mut colors = Vec::new();
        let mut uvs = Vec::new();
        let mut his = Vec::new();
        for i in 0..self.verts.len() {
            let (p, c, t) = (self.verts[i], self.colors[i], self.uvs[i]);
            let hi = self.uv_hi.get(i).copied().unwrap_or(0);
            let key = (p.x, p.y, p.z, c.r, c.g, c.b, c.a, t.u, t.v, hi);
            let id = *seen.entry(key).or_insert_with(|| {
                verts.push(p);
                colors.push(c);
                uvs.push(t);
                his.push(hi);
                (verts.len() - 1) as u8
            });
            remap[i] = id;
        }
        for t in &mut self.tris {
            t.v0 = remap[t.v0 as usize];
            t.v1 = remap[t.v1 as usize];
            t.v2 = remap[t.v2 as usize];
        }
        self.verts = verts;
        self.colors = colors;
        self.uvs = uvs;
        if !self.uv_hi.is_empty() {
            self.uv_hi = his;
        }
    }
}

/// A cooked PS1 indexed texture: pixels + an ABGR1555 CLUT.
pub struct Ps1Texture {
    pub width: u16,
    pub height: u16,
    /// 0 = 4-bit indexed, 1 = 8-bit indexed.
    pub format: u8,
    /// 0 = WRAP, 2 = CLAMP (MIRROR is baked away before output).
    pub wrap_s: u8,
    pub wrap_t: u8,
    pub pixels: Vec<u8>,
    pub clut: Vec<u16>,
    /// Mip levels below the base (level 1 = half size, ...), each a complete
    /// texture of its own. Room PRMs append them to the texture table and the
    /// runtime picks one per triangle by its texel/pixel ratio. Empty for
    /// actor/UI textures.
    pub mips: Vec<Ps1Texture>,
}

impl Ps1Texture {
    /// Palette index of linear texel `i` (4-bit: low nibble first).
    #[inline]
    pub fn index_at(&self, i: usize) -> u8 {
        if self.format == 0 {
            let b = self.pixels.get(i / 2).copied().unwrap_or(0);
            if i % 2 == 0 {
                b & 0x0F
            } else {
                b >> 4
            }
        } else {
            self.pixels.get(i).copied().unwrap_or(0)
        }
    }
}

impl Chunk {
    /// The room pass shades a batch, then emits it. One vertex can therefore
    /// carry only one material's final colour within that batch. Keep the
    /// first index and duplicate only corners shared between distinct keys.
    /// Preserve draw order, bounds, UV high bits and all original indices
    /// except for references to the new copies. Room geometry only.
    pub fn separate_materials(&mut self) -> Result<(), &'static str> {
        if !self.mtx.is_empty() {
            return Err("room material split on matrix-indexed vertices");
        }
        let original = self.verts.len();
        let mut corners = std::collections::HashMap::new();
        let mut owner = vec![false; original];
        for tri in &mut self.tris {
            let flags = tri.flags & (TRI_FLAT_COLOR | TRI_LIT | TRI_NO_SHADE);
            let texture = if flags & TRI_FLAT_COLOR == 0 { tri.tex_id } else { 0 };
            for index in [&mut tri.v0, &mut tri.v1, &mut tri.v2] {
                let i = usize::from(*index);
                let key = (i, flags, texture, tri.prim);
                if let Some(&previous) = corners.get(&key) {
                    *index = previous;
                    continue;
                }
                if owner[i] {
                    *index = u8::try_from(self.verts.len()).map_err(|_| "material split exceeds 256 vertices")?;
                    self.verts.push(self.verts[i]);
                    self.colors.push(self.colors[i]);
                    self.uvs.push(self.uvs[i]);
                    if !self.uv_hi.is_empty() {
                        self.uv_hi.push(self.uv_hi[i]);
                    }
                }
                owner[i] = true;
                corners.insert(key, *index);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod material_tests {
    use super::*;

    fn mesh(size: usize) -> Chunk {
        Chunk {
            verts: vec![Vtx::default(); size],
            colors: vec![Rgba::default(); size],
            uvs: vec![Uv::default(); size],
            tris: vec![Tri { v0: 0, v1: 1, v2: 2, tex_id: 3, flags: TRI_LIT, prim: [255; 3] }],
            ..Chunk::default()
        }
    }

    #[test]
    fn another_material_never_overwrites_a_queued_corner() {
        let mut c = mesh(5);
        c.verts[0].x = -17;
        c.colors[0].a = 195;
        c.uvs[0].v = 202;
        c.uv_hi = vec![9, 0, 0, 0, 0];
        let other = Tri { v1: 3, v2: 4, tex_id: 1, ..c.tris[0] };
        c.tris.extend([other, c.tris[0], other]);
        c.separate_materials().unwrap();
        assert_eq!(c.verts.len(), 6);
        assert_eq!(c.tris.iter().map(|t| t.v0).collect::<Vec<_>>(), [0, 5, 0, 5]);
        assert_eq!((c.verts[5].x, c.colors[5].a, c.uvs[5].v, c.uv_hi[5]), (-17, 195, 202, 9));
        c.separate_materials().unwrap();
        assert_eq!(c.verts.len(), 6);
    }

    #[test]
    fn distinguish_tint_and_shading_but_ignore_winding_and_flat_texture_ids() {
        let mut c = mesh(3);
        let t = c.tris[0];
        let flat = Tri { flags: TRI_FLAT_COLOR, ..t };
        c.tris.extend([
            Tri { flags: t.flags | TRI_DOUBLE_SIDED, ..t },
            Tri { prim: [100; 3], ..t },
            Tri { flags: TRI_NO_SHADE, ..t },
            flat,
            Tri { tex_id: 32, ..flat },
        ]);
        c.separate_materials().unwrap();
        assert_eq!(c.tris.iter().map(|t| t.v0).collect::<Vec<_>>(), [0, 0, 3, 6, 9, 9]);
        assert!(c.uv_hi.is_empty());
    }

    #[test]
    fn reject_overflow_instead_of_wrapping_a_corner_index() {
        let mut c = mesh(256);
        c.tris.push(Tri { tex_id: 0, ..c.tris[0] });
        assert!(c.separate_materials().is_err());
        assert_eq!(c.verts.len(), 256);
    }
}
