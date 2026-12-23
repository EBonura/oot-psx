//! Zero-copy reader for the **PRM v3 / v4** room format.
//!
//! PRM is the PS1-native room mesh + texture blob emitted by the
//! `tools/` extractor (see `docs/formats.md`). It is laid out for zero-copy reads on the
//! PS1 (2 MB RAM, no heap in the render path):
//!
//! ```text
//!   Header        20 B   magic "PRM\x03" / "PRM\x04", counts, data_start, tex_start
//!   ChunkDesc[]   16 B   bounding sphere + counts + data_offset
//!   Chunk data           per chunk: Pos[nv] Color[nv] Uv[nv](pad4) Tri[nt]
//!   Tex table            (at tex_start) v3: (offset u32, len u32) per texture;
//!                        v4: + (mip1 u8, mip2 u8, mip3 u8, pad u8) = 12 B
//!   Texture data         `.psxt` blobs, 4-aligned
//! ```
//!
//! v4 appends each base texture's mip levels to the texture list (base ids
//! unchanged) and names them in the base's table entry (0xFF = none); the
//! renderer picks a level per triangle by its texel/pixel ratio.
//!
//! ```text
//! ```
//!
//! All fields are little-endian and 4-byte aligned. The blob passed in must
//! itself be 4-byte aligned (see the `aligned_include_bytes!` pattern in
//! `main.rs`) so the array reinterprets below are sound: every array start is
//! at a 4-aligned offset and each element type's alignment divides 4.

#![allow(dead_code)]

use core::mem::size_of;

/// `Pos` -- a GTE-native SVector. The trailing `pad` keeps it 8 bytes so it
/// uploads straight into the GTE V registers. 4-aligned (every array of them starts at a 4-aligned offset) so the
/// room projection reads it as two words.
#[repr(C, align(4))]
#[derive(Clone, Copy)]
pub struct Pos {
    pub x: i16,
    pub y: i16,
    pub z: i16,
    pub pad: i16,
}

/// Per-vertex colour (baked N64 vertex shade, RGBA8).
/// 4-aligned (its arrays start at 4-aligned offsets) so the room pass reads it as one word.
#[repr(C, align(4))]
#[derive(Clone, Copy)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// Per-vertex texture coordinate, already biased at extraction time: the low 8 bits of the
/// coordinate (the rest is in [`Pos::pad`]). A triangle's three coordinates carry one common
/// shift of whole tile periods (the texture window repeats the tile), so they never wrap. 2-aligned so the room
/// projection reads the pair as one halfword.
#[repr(C, align(2))]
#[derive(Clone, Copy)]
pub struct Uv {
    pub u: u8,
    pub v: u8,
}

/// Triangle: three chunk-local vertex indices, a texture id, render flags, and
/// the captured `G_SETPRIMCOLOR` RGB (used when [`TRI_FLAT_COLOR`] is set).
#[repr(C, align(4))]
#[derive(Clone, Copy)]
pub struct Tri {
    pub v0: u8,
    pub v1: u8,
    pub v2: u8,
    pub tex_id: u8,
    pub flags: u8,
    pub prim_r: u8,
    pub prim_g: u8,
    pub prim_b: u8,
}

/// Semi-transparent (N64 ZMODE_XLU or FORCE_BL).
pub const TRI_MODE_XLU: u8 = 1;
/// Decal -- drawn on top of the coplanar surface it overlays.
pub const TRI_MODE_DEC: u8 = 2;
/// Mode 3: a decal whose texture was baked for the PS1 blend (alpha gradient
/// folded into the CLUT, see `tools/oot-extract` `bake_decals`): semi-transparent,
/// sorted like [`TRI_MODE_DEC`].
pub const TRI_MODE_DECB: u8 = 3;
/// On a mode-3 tri, bit 7: blend subtractively (black decals), else average.
pub const TRI_DECAL_SUB: u8 = 128;
/// Mask for the mode bits 0..1.
pub const TRI_MODE_MASK: u8 = 3;
/// Bit 2: untextured, use `prim_r/g/b` as a flat vertex colour.
pub const TRI_FLAT_COLOR: u8 = 4;
/// Bit 3: visible from both sides (skip backface cull).
pub const TRI_DOUBLE_SIDED: u8 = 8;
/// Bit 4: the N64 combiner doesn't use SHADE, so the vertex colour must not
/// modulate the texel -- render the texture neutral (two-texture-blend terrain).
pub const TRI_NO_SHADE: u8 = 16;
/// On a flat-colour triangle, the same bit requests vertex SHADE * PRIMITIVE.
pub const TRI_FLAT_SHADED: u8 = TRI_NO_SHADE;
/// Bit 5: lit tri -- the vertices' "colour" bytes are the N64 vertex NORMAL
/// (signed). The room renderer relights them per frame from the scene env lights
/// rather than using a baked shade.
pub const TRI_LIT: u8 = 32;
/// Bit 6: the texture has see-through texels (an N64 TEX_EDGE cutout).
pub const TRI_CUTOUT: u8 = 64;

impl Tri {
    /// The cooker places both words on four-byte boundaries. Read each once
    /// instead of rebuilding packed indices/material RGB from byte loads.
    #[inline]
    pub fn indices(&self) -> [usize; 3] {
        let w = u32::from_le(unsafe { core::ptr::read(self as *const Self as *const u32) });
        [(w & 255) as usize, ((w >> 8) & 255) as usize, ((w >> 16) & 255) as usize]
    }
    #[inline]
    pub fn color_word(&self) -> u32 {
        u32::from_le(unsafe { core::ptr::read((self as *const Self as *const u32).add(1)) })
    }
    #[inline]
    pub fn mode(&self) -> u8 {
        self.flags & TRI_MODE_MASK
    }
    #[inline]
    pub fn is_flat_color(&self) -> bool {
        self.flags & TRI_FLAT_COLOR != 0
    }
    #[inline]
    pub fn is_double_sided(&self) -> bool {
        self.flags & TRI_DOUBLE_SIDED != 0
    }
    #[inline]
    pub fn is_lit(&self) -> bool {
        self.flags & TRI_LIT != 0
    }
}

/// Bounding sphere + counts + offset to a chunk's vertex/colour/uv/tri data.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ChunkDesc {
    pub cx: i16,
    pub cy: i16,
    pub cz: i16,
    pub radius: i16,
    pub num_verts: u16,
    pub num_tris: u16,
    pub data_offset: u32,
}

/// One static actor baked into the room (the `INST` trailer written by
/// `tools/oot-extract` `instances.rs`): its chunks are `first..first + count` of
/// the room's chunk table, so hiding the instance is skipping those chunks.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Inst {
    /// Index of the ROM actor-list entry the instance came from.
    pub entry: u16,
    /// Member of an `Obj_Mure2` ring (0 for everything else).
    pub sub: u8,
    /// Kind (bits 0..6; see `instances.rs`) and bit 7: drawn by default.
    pub kind: u8,
    pub first: u16,
    pub count: u16,
}

impl Inst {
    #[inline]
    pub fn kind_id(&self) -> u8 {
        self.kind & 0x7F
    }
    #[inline]
    pub fn on_by_default(&self) -> bool {
        self.kind & 0x80 != 0
    }
}

const HEADER_SIZE: usize = 20;
/// Byte offset of the texture count in the header.
pub const TEXTURE_COUNT_AT: usize = 10;
/// Flag in the header's texture count: see [`Prm::textures_streamed`].
pub const TEXTURES_STREAMED: u16 = 0x8000;

/// A parsed, borrowed view over a PRM v3 blob. Holds no copies; every accessor
/// reinterprets a sub-slice of the original bytes.
pub struct Prm<'a> {
    bytes: &'a [u8],
    /// Texture table entry stride: 8 (v3) or 12 (v4, with mip ids).
    tex_stride: usize,
    pub num_chunks: u16,
    pub num_verts: u16,
    pub num_tris: u16,
    pub num_textures: u16,
    data_start: u32,
    tex_start: u32,
}

impl<'a> Prm<'a> {
    /// The whole blob (trailing sections such as the animated-texture `TANM`
    /// table sit after the textures; see `texanim.rs`).
    #[inline]
    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Parse the header. Returns `None` if the magic is wrong or the blob is
    /// too short / misaligned for zero-copy reads.
    pub fn new(bytes: &'a [u8]) -> Option<Prm<'a>> {
        if bytes.len() < HEADER_SIZE {
            return None;
        }
        if bytes.as_ptr() as usize % 4 != 0 {
            // Array reinterprets below require a 4-aligned base.
            return None;
        }
        let tex_stride = match &bytes[0..4] {
            b"PRM\x03" => 8,
            b"PRM\x04" | b"PRM\x05" => 12,
            _ => return None,
        };
        let num_chunks = u16_at(bytes, 4);
        let num_verts = u16_at(bytes, 6);
        let num_tris = u16_at(bytes, 8);
        let num_textures = u16_at(bytes, 10);
        let data_start = u32_at(bytes, 12);
        let tex_start = u32_at(bytes, 16);
        if tex_start as usize > bytes.len() || data_start as usize > bytes.len() {
            return None;
        }
        if data_start & 3 != 0 || tex_start & 3 != 0
            || HEADER_SIZE + num_chunks as usize * size_of::<ChunkDesc>() > data_start as usize
            || data_start > tex_start {
            return None;
        }
        for i in 0..num_chunks as usize {
            let c = HEADER_SIZE + i * size_of::<ChunkDesc>();
            let nv = u16_at(bytes, c + 8) as usize;
            let nt = u16_at(bytes, c + 10) as usize;
            let offset = u32_at(bytes, c + 12) as usize;
            let len = nv * (size_of::<Pos>() + size_of::<Color>())
                + ((nv * size_of::<Uv>() + 3) & !3) + nt * size_of::<Tri>();
            if offset & 3 != 0 || offset.checked_add(len)? > (tex_start - data_start) as usize {
                return None;
            }
        }
        Some(Prm {
            bytes,
            tex_stride,
            num_chunks,
            num_verts,
            num_tris,
            num_textures,
            data_start,
            tex_start,
        })
    }

    /// The `ChunkDesc` array.
    #[inline]
    pub fn chunks(&self) -> &'a [ChunkDesc] {
        // SAFETY: offset 20 is 4-aligned; base is 4-aligned; ChunkDesc is
        // repr(C) 16 bytes, align 4. Bounds were not validated against
        // bytes.len() here; callers iterate only num_chunks descriptors which
        // the extractor wrote.
        unsafe { reinterpret(self.bytes, HEADER_SIZE, self.num_chunks as usize) }
    }

    /// Vertex positions for a chunk.
    #[inline]
    pub fn positions(&self, c: &ChunkDesc) -> &'a [Pos] {
        let off = self.data_start as usize + c.data_offset as usize;
        unsafe { reinterpret(self.bytes, off, c.num_verts as usize) }
    }

    /// Vertex colours for a chunk (immediately after positions).
    #[inline]
    pub fn colors(&self, c: &ChunkDesc) -> &'a [Color] {
        let off = self.data_start as usize
            + c.data_offset as usize
            + c.num_verts as usize * size_of::<Pos>();
        unsafe { reinterpret(self.bytes, off, c.num_verts as usize) }
    }

    /// Vertex UVs for a chunk (after colours).
    #[inline]
    pub fn uvs(&self, c: &ChunkDesc) -> &'a [Uv] {
        let nv = c.num_verts as usize;
        let off = self.data_start as usize
            + c.data_offset as usize
            + nv * size_of::<Pos>()
            + nv * size_of::<Color>();
        unsafe { reinterpret(self.bytes, off, nv) }
    }

    /// Triangles for a chunk (after UVs, which are padded to a 4-byte boundary).
    #[inline]
    pub fn triangles(&self, c: &ChunkDesc) -> &'a [Tri] {
        let nv = c.num_verts as usize;
        let uv_size = (nv * size_of::<Uv>() + 3) & !3;
        let off = self.data_start as usize
            + c.data_offset as usize
            + nv * size_of::<Pos>()
            + nv * size_of::<Color>()
            + uv_size;
        unsafe { reinterpret(self.bytes, off, c.num_tris as usize) }
    }

    /// The exact PSoXide `.psxt` blob for texture `i`, ready for
    /// `psx_asset::Texture::from_bytes`. The texture section is an
    /// `(offset, len)` table at `tex_start`, then the 4-aligned blobs.
    #[inline]
    pub fn texture_blob(&self, i: usize) -> Option<&'a [u8]> {
        if i >= self.num_textures as usize {
            return None;
        }
        let table = self.tex_start as usize;
        let e = table + i * self.tex_stride;
        let off = u32_at(self.bytes, e) as usize;
        let len = u32_at(self.bytes, e + 4) as usize;
        let base = table + self.num_textures as usize * self.tex_stride;
        self.bytes.get(base + off..base + off + len)
    }

    /// The baked static-actor instances (empty when the room has none). The
    /// trailer sections chain from the end of the blob: each footer ends with its
    /// magic, and a `TANM` footer's records offset is where the footer before it
    /// ends.
    pub fn instances(&self) -> &'a [Inst] {
        let b = self.bytes;
        let mut end = b.len();
        loop {
            if end < 12 || end > b.len() {
                return &[];
            }
            let off = u32_at(b, end - 12) as usize;
            match &b[end - 4..end] {
                b"INST" => {
                    let n = u16_at(b, end - 8) as usize;
                    if off % 4 != 0 || off + n * size_of::<Inst>() > end - 12 {
                        return &[];
                    }
                    // SAFETY: bounds checked above; `off` is 4-aligned and `Inst`
                    // is repr(C) with alignment 2.
                    return unsafe { reinterpret(b, off, n) };
                }
                b"TANM" if off < end - 12 => end = off,
                _ => return &[],
            }
        }
    }

    /// The texture data was streamed into VRAM as the chunk was read (`room_stream`) and is not in this view: bit 15 of the
    /// header's texture count ([`TEXTURES_STREAMED`]), set in RAM once the room's slots were filled. The table, the mesh and the
    /// trailers are here; [`Prm::texture_blob`] is not.
    #[inline]
    pub fn textures_streamed(&self) -> bool {
        self.num_textures & TEXTURES_STREAMED != 0
    }

    /// Texture ids of texture `i`'s mip levels 1..=3 (0xFF = none). v3 blobs
    /// have no mips.
    #[inline]
    pub fn texture_mips(&self, i: usize) -> [u8; 3] {
        if self.tex_stride < 12 || i >= self.num_textures as usize {
            return [0xFF; 3];
        }
        let e = self.tex_start as usize + i * self.tex_stride + 8;
        match self.bytes.get(e..e + 3) {
            Some(m) => [m[0], m[1], m[2]],
            None => [0xFF; 3],
        }
    }
}

/// A vertex-animation flipbook (**PRMA**): a base PRM v3 mesh plus N frames of
/// baked vertex positions. The skinning is done at extraction time (Epona's
/// gallop), so the runtime just selects a frame's positions and renders the base
/// mesh's tris/UVs/colours/textures with them. The game now poses Epona as a skinned skeleton (`skin::PrmSkin`); the
/// extractor still writes this flipbook (`--epona-anim`) as the reference its host test compares her against.
///
/// ```text
///   Header 16 B   magic "PRMA", frame_count u16, total_verts u16,
///                 base_len u32 (4-padded), rider_pos_off u32 (0 if absent)
///   Base PRM v3   base_len bytes (mesh; its own positions are frame 0)
///   Frames        frame_count * total_verts * 8 B  (Pos each, in the base PRM's
///                 chunk-vertex order)
///   Rider anchors optional frame_count * Pos at rider_pos_off: Epona's
///                 model-space rider attachment point from EnHorse_PostDraw
///   Clip table    optional, after the anchors: u16 clip count, then each clip's
///                 u16 frame count (the frames are the clips back to back)
/// ```
pub struct PrmAnim<'a> {
    base: Prm<'a>,
    frames: &'a [Pos],
    rider_anchors: Option<&'a [Pos]>,
    clips: &'a [u8],
    frame_count: u16,
    total_verts: u16,
}

impl<'a> PrmAnim<'a> {
    /// Parse a PRMA blob. Returns `None` on bad magic / misalignment / truncation.
    pub fn new(bytes: &'a [u8]) -> Option<PrmAnim<'a>> {
        if bytes.len() < 16 || bytes.as_ptr() as usize % 4 != 0 || &bytes[0..4] != b"PRMA" {
            return None;
        }
        let frame_count = u16_at(bytes, 4);
        let total_verts = u16_at(bytes, 6);
        let base_len = u32_at(bytes, 8) as usize;
        let rider_pos_off = u32_at(bytes, 12) as usize;
        let base_off = 16;
        let base = Prm::new(bytes.get(base_off..base_off + base_len)?)?;

        // Frame positions follow the (4-padded) base; reinterpret zero-copy.
        let anim_off = base_off + base_len;
        if anim_off & 3 != 0 || rider_pos_off & 3 != 0 {
            return None;
        }
        let n = frame_count as usize * total_verts as usize;
        let _ = bytes.get(anim_off..anim_off + n * size_of::<Pos>())?; // bounds check
        let frames = unsafe { reinterpret(bytes, anim_off, n) };
        let mut tail = anim_off + n * size_of::<Pos>();
        let rider_anchors = if rider_pos_off == 0 {
            None
        } else {
            let n = frame_count as usize;
            tail = rider_pos_off + n * size_of::<Pos>();
            let _ = bytes.get(rider_pos_off..tail)?;
            Some(unsafe { reinterpret(bytes, rider_pos_off, n) })
        };
        let clips = bytes.get(tail..).unwrap_or(&[]);
        Some(PrmAnim {
            base,
            frames,
            rider_anchors,
            clips,
            frame_count,
            total_verts,
        })
    }

    /// The base mesh (tris/UVs/colours/textures/chunk structure).
    #[inline]
    pub fn base(&self) -> &Prm<'a> {
        &self.base
    }

    /// Number of animation frames.
    #[inline]
    pub fn frame_count(&self) -> u16 {
        self.frame_count
    }

    /// Vertex positions for frame `f` (wraps), in the base PRM's chunk-vertex order.
    #[inline]
    pub fn frame(&self, f: usize) -> &'a [Pos] {
        let count = self.frame_count.max(1) as usize;
        let tv = self.total_verts as usize;
        let base = (f % count) * tv;
        &self.frames[base..base + tv]
    }

    /// Clip `clip` of the clip table as (first flipbook frame, frame count), or `None` without one.
    pub fn clip(&self, clip: usize) -> Option<(usize, usize)> {
        let count = u16_at(self.clips.get(..2)?, 0) as usize;
        if clip >= count || self.clips.len() < 2 + count * 2 {
            return None;
        }
        let len = |i: usize| u16_at(self.clips, 2 + i * 2) as usize;
        Some(((0..clip).map(len).sum(), len(clip)))
    }

    /// Epona's model-space rider attachment point for frame `f`, if present.
    #[inline]
    pub fn rider_anchor(&self, f: usize) -> Option<Pos> {
        let anchors = self.rider_anchors?;
        let count = self.frame_count.max(1) as usize;
        Some(anchors[f % count])
    }
}

use psx_asset::le::{read_u16 as u16_at, read_u32 as u32_at};

/// Reinterpret `n` elements of `T` starting at `off` in `b`.
///
/// SAFETY: caller guarantees `off` plus `n * size_of::<T>()` is in bounds, the
/// base pointer is 4-aligned, and `off` is aligned for `T` (true for every PRM
/// array: all starts are at 4-aligned offsets and every element type has
/// alignment <= 4).
#[inline]
unsafe fn reinterpret<T>(b: &[u8], off: usize, n: usize) -> &[T] {
    core::slice::from_raw_parts(b.as_ptr().add(off) as *const T, n)
}
