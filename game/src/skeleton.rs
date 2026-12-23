//! Zero-copy reader for the SKM v5 skeletal-mesh format + a fixed-size
//! forward-kinematics poser.
//!
//! SKM is the PS1-native skeleton + animation blob emitted by
//! `tools/oot-extract`. Like PRM it is laid out for zero-copy reads on
//! the PS1 (2 MB RAM, no heap in the render path):
//!
//! ```text
//!   Header        28 B   magic "SKM\x05", counts, mesh/anim/tex starts, material count, vertex reach (u16), material start
//!   LimbDesc[]    12 B   joint xyz (s16) + child/sibling (u8) + nverts/ntris (u16)
//!   Material[]     4 B   checked texture-slot or flat SHADE factor words
//!   Mesh data            per limb: Pos[nv] Color[nv] Uv[nv](pad4) Tri[nt] Mtx[nv](pad4) Nxy[nv]
//!                        Mtx (u8) is the flex matrix-limb tag per vertex (which
//!                        limb's transform it draws under, so a flex limb's mesh
//!                        stretches across joints -- see `mtx`); Pos and Nxy hold
//!                        what the renderer loads into the GTE as it is
//!   Anim section         AnimDesc[8 B] * num_anims, then frame data
//!   Texture section      TexDesc[12 B] * num_tex, then per-tex pixels+CLUT (pad4)
//! ```
//!
//! All fields are little-endian and 4-byte aligned. The blob passed in must be
//! 4-byte aligned (use the `include_bytes_aligned!` macro in `main.rs`) so the
//! array reinterprets below are sound.
//!
//! # Skeleton model
//!
//! Limbs form a tree traversed by `child` / `sibling` indices (`0xFF` = none),
//! limb 0 is the root. Each limb carries a `joint` offset (its position in its
//! parent's local frame) and, per animation frame, a ZYX-Euler rotation in OoT
//! s16 binary angles (full circle = 0x10000). A frame is:
//! `root_translation(3 s16)` then `num_limbs * (rx, ry, rz) s16`.
//!
//! # Pose (forward kinematics)
//!
//! [`Pose`] holds a world-space rotation matrix + translation per limb in
//! statically sized arrays (no heap). [`Pose::compute`] walks the tree once,
//! composing `world = parent_world * local_rot` for rotations and accumulating
//! `world_pos = parent_pos + parent_rot * joint_offset` for translations. The
//! result is ready for the renderer to draw each limb's mesh: load the limb's
//! view matrix (`camera_rot * limb.rot`) and view translation into the GTE, then
//! project + OT-insert its triangles exactly like a PRM chunk.
//!
//! ## OoT vs. SDK angle units
//!
//! OoT angles are s16 with a full circle of 65536. The SDK's
//! [`Mat3I16::rotate_x`] / `rotate_y` / `rotate_z` take **256-per-revolution**
//! units, so we convert with `angle >> 8` (65536 / 256 = 256). This loses the
//! low 8 bits of angular precision but matches the SDK's sine-table resolution.

#![allow(dead_code)]

use core::mem::size_of;

use psx_gte::math::Mat3I16;
#[cfg(not(target_arch = "mips"))]
use psx_gte::math::Vec3I16;
use psx_gte::transform::sin_1_3_12;

/// Maximum limbs the poser can hold. Adult Link's flex skeleton has 21; 32 is a
/// comfortable cap for any humanoid OoT skeleton and keeps the static `Pose`
/// arrays small (32 * (18 + 12) bytes ~= 1 KB).
pub const MAX_LIMBS: usize = 32;
#[path = "clip_pack.rs"]
mod clip_pack;
const FRAME_RING_SLOTS: usize = 4;
/// Decoded frames of packed clips (`Skm::unpack`).
static mut FRAME_RING: [[i16; clip_pack::MAX_CHANNELS]; FRAME_RING_SLOTS] = [[0; clip_pack::MAX_CHANNELS]; FRAME_RING_SLOTS];
static mut FRAME_RING_NEXT: usize = 0;

const HEADER_SIZE: usize = 28;
const LIMB_DESC_SIZE: usize = 12;
const ANIM_DESC_SIZE: usize = 8;
const TEX_DESC_SIZE: usize = 12;

fn checked_range(start: usize, count: usize, stride: usize, limit: usize) -> Option<usize> {
    let end=start.checked_add(count.checked_mul(stride)?)?;
    if start > limit || end > limit { None } else { Some(end) }
}

fn checked_align4(value: usize) -> Option<usize> {
    Some(value.checked_add(3)? & !3)
}

// ── On-disk record types (zero-copy reinterpreted) ───────────────────────────

/// A vertex as the GTE takes it: the position shifted down by `room::SKEL_VSHIFT`, and the Q12 z of its normal ([`UNLIT`] for a
/// vertex with its own colour). 4-aligned (every limb's array starts at a 4-aligned offset, checked by `Skm::new`) so the skeleton
/// draw reads it as two words.
#[repr(C, align(4))]
#[derive(Clone, Copy)]
pub struct Pos {
    pub x: i16,
    pub y: i16,
    pub z: i16,
    pub nz: i16,
}

/// [`Pos::nz`] of a vertex that is not lit from the scene rig. No normal has it: a component is `32 n + n / 4` of an s8.
pub const UNLIT: i16 = i16::MIN;

/// The s8 a Q12 normal component was made from.
#[inline(always)]
pub fn normal_s8(q12: i16) -> i8 {
    ((q12 >> 5) + (q12 < 0) as i16) as i8
}

/// Per-vertex baked colour (RGBA8).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// Per-vertex texture coordinate (already +128-biased / wrapped at extraction).
/// 2-aligned (its arrays follow the 4-byte colours) so the skeleton draw reads it as one halfword.
#[repr(C, align(2))]
#[derive(Clone, Copy)]
pub struct Uv {
    pub u: u8,
    pub v: u8,
}

/// SKM v1 triangle: three limb-local vertex indices + a texture id. (Render-mode
/// flags are not extracted for skeletons in v1.)
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Tri {
    pub v0: u8,
    pub v1: u8,
    pub v2: u8,
    pub tex_id: u8,
}

/// One limb: its joint offset in the parent frame, tree links, and mesh counts.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LimbDesc {
    pub joint_x: i16,
    pub joint_y: i16,
    pub joint_z: i16,
    /// First child limb index, or `0xFF` for none.
    pub child: u8,
    /// Next sibling limb index, or `0xFF` for none.
    pub sibling: u8,
    pub num_verts: u16,
    pub num_tris: u16,
}

/// One limb's mesh arrays (see [`Skm::limb_mesh_at`]) plus the block offset of
/// the next limb.
pub struct LimbMesh<'a> {
    pub pos: &'a [Pos],
    pub col: &'a [Color],
    pub uv: &'a [Uv],
    pub tris: &'a [Tri],
    /// Per-vertex matrix-limb tags.
    pub mtx: &'a [u8],
    /// Per-vertex normals' Q12 x and y (z is in [`Pos::nz`]).
    pub nxy: &'a [[i16; 2]],
    pub next: usize,
}

/// One animation: frame count, flags (bit 0 = loop), and the byte offset of its
/// first frame from the animation-data base.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AnimDesc {
    pub frame_count: u16,
    pub flags: u8,
    pub reserved: u8,
    pub data_offset: u32,
}

impl AnimDesc {
    /// Whether this animation loops (vs. holds its last frame).
    #[inline]
    pub fn loops(&self) -> bool {
        self.flags & 1 != 0
    }
}

/// One texture: dimensions, depth, CLUT size, and the byte offset of its
/// pixel+CLUT data from the texture-data base. Mirrors `skm.h`'s `TexDesc`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TexDesc {
    pub width: u16,
    pub height: u16,
    /// 0 = 4-bit indexed, 1 = 8-bit indexed.
    pub format: u8,
    /// CLUT colour count; 0 encodes 256.
    pub num_clut_colors: u8,
    pub reserved: u16,
    pub data_offset: u32,
}

impl TexDesc {
    /// Number of CLUT entries (`num_clut_colors`, with 0 meaning 256).
    #[inline]
    pub fn clut_len(&self) -> usize {
        if self.num_clut_colors == 0 {
            256
        } else {
            self.num_clut_colors as usize
        }
    }

    /// Where the texture's pixels sit in its kit's texel tail when the cook took them out of the SKM (`reserved` is then
    /// `1 + offset / 4`, `tools/chunk-cp.rs --texel-bundle`; its data offset names its CLUT): `None` for pixels inside the SKM.
    #[inline]
    pub fn tail_offset(&self) -> Option<usize> {
        if self.reserved == 0 { None } else { Some((self.reserved as usize - 1) * 4) }
    }

    /// Pixel byte count: `w*h/2` for 4-bit, `w*h` for 8-bit.
    #[inline]
    pub fn pixel_bytes(&self) -> usize {
        let n = self.width as usize * self.height as usize;
        if self.format == 0 {
            (n + 1) / 2
        } else {
            n
        }
    }
}

/// `0xFF` sentinel for "no child / no sibling".
pub const NO_LIMB: u8 = 0xFF;

// ── Zero-copy SKM view ───────────────────────────────────────────────────────

/// A parsed, borrowed view over an SKM blob. Holds no copies; every accessor
/// reinterprets a sub-slice of the original bytes.
#[derive(Clone, Copy)]
pub struct Skm<'a> {
    bytes: &'a [u8],
    pub num_limbs: u8,
    pub num_anims: u8,
    pub num_textures: u16,
    mesh_start: u32,
    anim_start: u32,
    tex_start: u32,
    material_start: u32,
    num_materials: u16,
    material_flags: u8,
}

impl<'a> Skm<'a> {
    /// Parse the header. Returns `None` if the magic is wrong, the blob is too
    /// short, or the base pointer is not 4-aligned (required for the zero-copy
    /// array reinterprets below).
    // Run at load time only (the draws copy the parsed view): small code beats fast code here.
    #[optimize(size)]
    pub fn new(bytes: &'a [u8]) -> Option<Skm<'a>> {
        if bytes.len() < HEADER_SIZE || !cfg!(target_endian = "little") {
            return None;
        }
        if bytes.as_ptr() as usize % 4 != 0 {
            return None;
        }
        if &bytes[0..4] != b"SKM\x05" { return None; }
        let num_limbs = bytes[4];
        let num_anims = bytes[5];
        let num_textures = u16_at(bytes, 6);
        let mesh_start = u32_at(bytes, 8);
        let anim_start = u32_at(bytes, 12);
        let tex_start = u32_at(bytes, 16);
        if num_limbs as usize > MAX_LIMBS { return None; }
        let mesh = mesh_start as usize;
        let anim = anim_start as usize;
        let tex = tex_start as usize;
        if mesh % 4 != 0 || anim % 4 != 0 || tex % 4 != 0
            || mesh > anim || anim > tex || tex > bytes.len() { return None; }
        let limb_end = checked_range(HEADER_SIZE,num_limbs as usize,LIMB_DESC_SIZE,bytes.len())?;
        let (num_materials,material_start) = (u16_at(bytes,20),u32_at(bytes,24));
        // Bit 0 marks flat entries; bit 1 proves direct texture indexing.
        // Keep both properties in one byte so Skm's live size stays unchanged.
        let mut material_flags = 2;
        let at = material_start as usize;
        if num_materials > 128 || at % 4 != 0 || at < limb_end { return None; }
        checked_range(at,num_materials as usize,4,mesh)?;
        for i in 0..num_materials as usize {
            let word = u32_at(bytes,at+i*4);
            if !crate::skm_material::valid(word,num_textures as usize) { return None; }
            if word >> 24 != 0 { material_flags |= 1; }
            if word >> 24 == 2 { material_flags |= 4; }
            if word != i as u32 { material_flags &= !2; }
        }

        // Validate byte fields and ranges before any typed slice is formed.
        let mut mesh_at = mesh;
        for i in 0..num_limbs as usize {
            let d = HEADER_SIZE+i*LIMB_DESC_SIZE;
            for link in [bytes[d+6],bytes[d+7]] {
                if link != NO_LIMB && link >= num_limbs { return None; }
            }
            let nv = u16_at(bytes,d+8) as usize;
            let nt = u16_at(bytes,d+10) as usize;
            if nv > 256 { return None; }
            let pos_end = checked_range(mesh_at,nv,size_of::<Pos>(),anim)?;
            let col_end = checked_range(pos_end,nv,size_of::<Color>(),anim)?;
            let uv_end = checked_range(col_end,nv,size_of::<Uv>(),anim)?;
            let tri_at = checked_align4(uv_end)?;
            let tri_end = checked_range(tri_at,nt,size_of::<Tri>(),anim)?;
            for j in 0..nt {
                let t = tri_at+j*4;
                if [bytes[t],bytes[t+1],bytes[t+2]].iter().any(|&v| v as usize >= nv) { return None; }
                let material = (bytes[t+3] & 127) as usize;
                if material >= num_materials as usize { return None; }
                // A generated blade coordinate comes from the sword hand's lit vertices.
                if u32_at(bytes,material_start as usize+material*4) >> 24 == 2
                    && (i != 15 || [bytes[t],bytes[t+1],bytes[t+2]].iter()
                        .any(|&v| u16_at(bytes,mesh_at+v as usize*size_of::<Pos>()+6) as i16 == UNLIT)) { return None; }
            }
            let end = checked_range(tri_end,nv,1,anim)?;
            if bytes[tri_end..end].iter().any(|&m| m >= num_limbs) { return None; }
            if bytes[tri_end..end].iter().any(|&m| m as usize != i) { material_flags |= 8; }
            mesh_at = checked_range(checked_align4(end)?,nv,4,anim)?;
        }
        // A limb can only be reached once. This rejects cycles and shared-child
        // graphs before the fixed-size recursive poser traverses them.
        let mut seen = [false; MAX_LIMBS];
        let mut pending = [NO_LIMB; MAX_LIMBS];
        let mut n = if num_limbs == 0 { 0 } else { pending[0]=0; 1 };
        let mut visited = 0;
        while n != 0 {
            n-=1;
            let i=pending[n] as usize;
            if seen[i] { return None; }
            seen[i]=true;
            visited+=1;
            let d=HEADER_SIZE+i*LIMB_DESC_SIZE;
            for link in [bytes[d+7],bytes[d+6]] {
                if link != NO_LIMB {
                    if n == pending.len() { return None; }
                    pending[n]=link; n+=1;
                }
            }
        }
        if visited != num_limbs as usize { return None; }
        let anim_data = checked_range(anim,num_anims as usize,ANIM_DESC_SIZE,tex)?;
        let frame_bytes = (num_limbs as usize+1).checked_mul(6)?;
        for i in 0..num_anims as usize {
            let d=anim+i*ANIM_DESC_SIZE;
            // Bit 0 loops, bit 1 packed, bit 2 half the keyframe rate (`clip_pack::HALF_RATE`, a packed block only), bit 3 a shared
            // list (`clip_pack::SHARED_LIST`, read only for a packed block).
            if bytes[d+2] & !15 != 0 || bytes[d+2] & 6 == 4 || bytes[d+3] != 0 { return None; }
            let offset=u32_at(bytes,d+4) as usize;
            if offset % 2 != 0 { return None; }
            let start=anim_data.checked_add(offset)?;
            if bytes[d+2] & 2 != 0 {
                // A packed clip (`clip_pack`): the whole block is inside the animation section and well formed, so `unpack` indexes freely.
                // The block is inside the animation section; its layout is proved by the cook (`oot-extract --pack-clips` decodes every frame with this
                // decoder), and `decode` indexes through checked slices, so a corrupt block stops the game rather than reading outside it.
                // A half-rate clip's block follows its `keep` words (`clip_pack::HALF_RATE`).
                let start=if bytes[d+2] & clip_pack::HALF_RATE != 0 { start.checked_add(clip_pack::keep_bytes(u16_at(bytes,d) as usize))? } else { start };
                if offset % 4 != 0 || start.checked_add(4)? > tex { return None; }
                let stored = clip_pack::stored_channels(frame_bytes/2, bytes[start+3])?;
                let size = u32_at(bytes,start) as usize & clip_pack::SIZE_MASK;
                if size < clip_pack::header_bytes(stored) + 4 { return None; }
                checked_range(start,size,1,tex)?;
            } else {
                checked_range(start,u16_at(bytes,d) as usize,frame_bytes,tex)?;
            }
        }
        let tex_data = checked_range(tex,num_textures as usize,TEX_DESC_SIZE,bytes.len())?;
        let mut texture_end=tex_data;
        for i in 0..num_textures as usize {
            let d=tex+i*TEX_DESC_SIZE;
            let w=u16_at(bytes,d) as usize;
            let h=u16_at(bytes,d+2) as usize;
            let format=bytes[d+4];
            let colors=if bytes[d+5] == 0 { 256 } else { bytes[d+5] as usize };
            if w == 0 || h == 0 || format > 1 || (format == 0 && colors > 16) { return None; }
            let offset=u32_at(bytes,d+8) as usize;
            if offset % 4 != 0 { return None; }
            let pixels=w.checked_mul(h)?;
            // Pixels cooked out to the kit's texel tail (`TexDesc::tail_offset`): only the CLUT is here.
            let pixel_bytes=if u16_at(bytes,d+6) != 0 { 0 } else if format == 0 { pixels.checked_add(1)?/2 } else { pixels };
            let start=tex_data.checked_add(offset)?;
            let clut=checked_range(start,pixel_bytes,1,bytes.len())?;
            let end=checked_range(clut,colors,2,bytes.len())?;
            texture_end=texture_end.max(end);
        }
        let len=bytes.len();
        if len >= 12 && &bytes[len-4..] == b"SWAP" {
            // Version 2 adds the face block (`face`) in front of a 16 byte tail: one byte per frame of every clip.
            let version=u16_at(bytes,len-6);
            if version != 1 && version != 2 { return None; }
            if version == 2 {
                // The face block (one byte per frame, padded) must fit in front of the 16 byte tail; `face` bounds every read.
                if len < 16 { return None; }
                let block=(u32_at(bytes,len-16) as usize).checked_add(3)? & !3;
                if block > len-16 { return None; }
            }
            let count=u16_at(bytes,len-8) as usize;
            let records=u32_at(bytes,len-12) as usize;
            // A pose bank (no textures) carries the trailer with no records, for its face block alone.
            if (count == 0 && version != 2) || records % 4 != 0 || records < texture_end { return None; }
            let payload_start=checked_range(records,count,8,len-12)?;
            for i in 0..count {
                let r=records+i*8;
                let slot=u16_at(bytes,r) as usize;
                let alternates=u16_at(bytes,r+2) as usize;
                if slot >= num_textures as usize || alternates == 0 { return None; }
                let d=tex+slot*TEX_DESC_SIZE;
                let pixels=(u16_at(bytes,d) as usize).checked_mul(u16_at(bytes,d+2) as usize)?;
                let expected=if bytes[d+4] == 0 { pixels.checked_add(1)?/2 } else { pixels };
                let colors=if bytes[d+5] == 0 { 256 } else { bytes[d+5] as usize };
                let mut at=u32_at(bytes,r+4) as usize;
                if at % 4 != 0 || at < payload_start { return None; }
                for _ in 0..alternates {
                    let payload=checked_range(at,1,8,len-12)?;
                    if u32_at(bytes,at) as usize != expected || u32_at(bytes,at+4) as usize != colors { return None; }
                    let clut=payload.checked_add(checked_align4(expected)?)?;
                    at=clut.checked_add(checked_align4(colors.checked_mul(2)?)?)?;
                    if at > len-12 { return None; }
                }
            }
        }
        Some(Skm {
            bytes,
            num_limbs,
            num_anims,
            num_textures,
            mesh_start,
            anim_start,
            tex_start,
            material_start,
            num_materials,
            material_flags,
        })
    }

    /// The largest `|x| + |y| + |z|` of any vertex, in model units before the shift [`Pos`] has.
    #[inline]
    pub fn reach(&self) -> i32 {
        i32::from(u16_at(self.bytes, 22))
    }

    pub fn has_blade_coordinates(&self) -> bool { self.material_flags & 4 != 0 }

    /// The `LimbDesc` array (length `num_limbs`).
    #[inline]
    pub fn limbs(&self) -> &'a [LimbDesc] {
        unsafe { reinterpret(self.bytes, HEADER_SIZE, self.num_limbs as usize) }
    }

    /// Some limb's mesh stretches to another limb's matrix.
    #[inline(always)]
    pub fn is_flex(&self) -> bool { self.material_flags & 8 != 0 }

    #[inline]
    pub fn has_flat_materials(&self) -> bool { self.material_flags & 1 != 0 }

    /// Identity tables use the legacy direct-texture loop. The constructor
    /// proves every word equals its index; general and flat tables still load.
    #[inline]
    pub(crate) fn render_materials(&self) -> Option<&'a [u32]> {
        if self.material_flags & 2 != 0 { None } else { Some(self.materials()) }
    }

    /// The checked material table a triangle's `tex_id` indexes; its high bit remains double-sided.
    #[inline]
    pub fn materials(&self) -> &'a [u32] {
        // SAFETY: constructor checked the complete table bounds/alignment.
        unsafe { reinterpret(self.bytes,self.material_start as usize,self.num_materials as usize) }
    }

    // ── Per-limb mesh accessors ──
    //
    // Limb mesh data is stored sequentially; the start of limb `i`'s block is
    // the sum of all earlier limbs' block sizes. `limb_mesh_offset` walks that
    // prefix sum. For per-frame drawing of all limbs this is O(n^2) in the
    // limb count (n <= 32) which is negligible; if it ever matters, cache the
    // offsets once in a `[u32; MAX_LIMBS]` like `skm.h`'s `LimbMeshCache`.

    /// Byte size of one limb's mesh block (`nv` verts, `nt` tris).
    #[inline]
    fn limb_block_size(&self, nv: usize, nt: usize) -> usize {
        nv * size_of::<Pos>()
            + nv * size_of::<Color>()
            + ((nv * size_of::<Uv>() + 3) & !3)
            + nt * size_of::<Tri>()
            + ((nv + 3) & !3) // Mtx[nv] u8, padded to 4
            + nv * 4 // Nxy[nv]
    }

    /// Byte offset (from `mesh_start`) of limb `i`'s mesh block.
    fn limb_mesh_offset(&self, i: usize) -> usize {
        let ls = self.limbs();
        let mut off = 0usize;
        let mut k = 0;
        while k < i {
            off += self.limb_block_size(ls[k].num_verts as usize, ls[k].num_tris as usize);
            k += 1;
        }
        off
    }

    /// Per-vertex flex matrix-limb tags for limb `i` (after the triangles). `mtx[v]` is the limb whose matrix vertex `v` was
    /// loaded under -- the runtime projects it under that limb's transform so the
    /// limb mesh stretches across joints (OoT flex skeleton; see SKM v2).
    #[inline]
    pub fn mtx(&self, i: usize) -> &'a [u8] {
        let l = self.limbs()[i];
        let nv = l.num_verts as usize;
        let nt = l.num_tris as usize;
        let uv_size = (nv * size_of::<Uv>() + 3) & !3;
        let off = self.mesh_start as usize
            + self.limb_mesh_offset(i)
            + nv * size_of::<Pos>()
            + nv * size_of::<Color>()
            + uv_size
            + nt * size_of::<Tri>();
        unsafe { reinterpret(self.bytes, off, nv) }
    }

    /// Every mesh array of limb `i` in one walk (see [`LimbMesh`]). `off` is the
    /// limb's block offset from `mesh_start`; the renderer keeps a running
    /// offset across the limbs so the per-limb prefix walk of the single
    /// accessors is not repeated five times per limb.
    #[inline]
    pub fn limb_mesh_at(&self, i: usize, off: usize) -> LimbMesh<'a> {
        let l = self.limbs()[i];
        let nv = l.num_verts as usize;
        let nt = l.num_tris as usize;
        let uv_size = (nv * size_of::<Uv>() + 3) & !3;
        let base = self.mesh_start as usize + off;
        let col_off = base + nv * size_of::<Pos>();
        let uv_off = col_off + nv * size_of::<Color>();
        let tri_off = uv_off + uv_size;
        let mtx_off = tri_off + nt * size_of::<Tri>();
        unsafe {
            LimbMesh {
                pos: reinterpret(self.bytes, base, nv),
                col: reinterpret(self.bytes, col_off, nv),
                uv: reinterpret(self.bytes, uv_off, nv),
                tris: reinterpret(self.bytes, tri_off, nt),
                mtx: reinterpret(self.bytes, mtx_off, nv),
                nxy: reinterpret(self.bytes, mtx_off + ((nv + 3) & !3), nv),
                next: off + self.limb_block_size(nv, nt),
            }
        }
    }

    /// Vertex positions for limb `i`.
    #[inline]
    pub fn positions(&self, i: usize) -> &'a [Pos] {
        let nv = self.limbs()[i].num_verts as usize;
        let off = self.mesh_start as usize + self.limb_mesh_offset(i);
        unsafe { reinterpret(self.bytes, off, nv) }
    }

    /// Vertex colours for limb `i` (immediately after positions).
    #[inline]
    pub fn colors(&self, i: usize) -> &'a [Color] {
        let nv = self.limbs()[i].num_verts as usize;
        let off = self.mesh_start as usize + self.limb_mesh_offset(i) + nv * size_of::<Pos>();
        unsafe { reinterpret(self.bytes, off, nv) }
    }

    /// [`Self::colors`] and [`Self::uvs`] of limb `i` for the Gold Skulltula's shell (`gold_draw.rs`), in the Skullwall image with its own walk
    /// of the limb blocks: a call from there to the resident accessors outlined `limb_mesh_offset` into the resident image.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_skullwall.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn colors_uvs_skullwall(&self, i: usize) -> (&'a [Color], &'a [Uv]) {
        let ls = self.limbs();
        let mut off = self.mesh_start as usize;
        for l in &ls[..i] {
            off += self.limb_block_size(l.num_verts as usize, l.num_tris as usize);
        }
        let nv = ls[i].num_verts as usize;
        off += nv * size_of::<Pos>();
        // SAFETY: the constructor checked every limb block against the blob, as for the resident accessors.
        unsafe { (reinterpret(self.bytes, off, nv), reinterpret(self.bytes, off + nv * size_of::<Color>(), nv)) }
    }

    /// Vertex UVs for limb `i` (after colours).
    #[inline]
    pub fn uvs(&self, i: usize) -> &'a [Uv] {
        let nv = self.limbs()[i].num_verts as usize;
        let off = self.mesh_start as usize
            + self.limb_mesh_offset(i)
            + nv * size_of::<Pos>()
            + nv * size_of::<Color>();
        unsafe { reinterpret(self.bytes, off, nv) }
    }

    /// Triangles for limb `i` (after UVs, which are padded to 4 bytes).
    #[inline]
    pub fn triangles(&self, i: usize) -> &'a [Tri] {
        let l = self.limbs()[i];
        let nv = l.num_verts as usize;
        let uv_size = (nv * size_of::<Uv>() + 3) & !3;
        let off = self.mesh_start as usize
            + self.limb_mesh_offset(i)
            + nv * size_of::<Pos>()
            + nv * size_of::<Color>()
            + uv_size;
        unsafe { reinterpret(self.bytes, off, l.num_tris as usize) }
    }

    // ── Animation accessors ──

    /// The `AnimDesc` array (length `num_anims`).
    #[inline]
    pub fn anims(&self) -> &'a [AnimDesc] {
        unsafe {
            reinterpret(
                self.bytes,
                self.anim_start as usize,
                self.num_anims as usize,
            )
        }
    }

    /// s16 count per frame: `(num_limbs + 1) * 3` (root translation + per-limb
    /// rotation triples).
    #[inline]
    pub fn frame_values(&self) -> usize {
        (self.num_limbs as usize + 1) * 3
    }

    /// Byte size of one frame: `(num_limbs + 1) * 6`.
    #[inline]
    pub fn frame_size(&self) -> usize {
        (self.num_limbs as usize + 1) * 6
    }

    /// The raw s16 values for `(anim, frame)`. Length is [`frame_values`]; layout
    /// is `[root_x, root_y, root_z, limb0_rx, limb0_ry, limb0_rz, limb1_rx, ...]`
    /// in OoT s16 binary angles for the rotations.
    ///
    /// [`frame_values`]: Self::frame_values
    #[inline(never)] // nine inlined sites
    pub fn frame(&self, anim: usize, frame: usize) -> Option<&'a [i16]> {
        let ad = self.anims().get(anim)?;
        if frame >= ad.frame_count as usize {
            return None;
        }
        if ad.flags & 2 != 0 {
            return Some(self.unpack(ad, frame));
        }
        let base = self.anim_start as usize
            + self.num_anims as usize * ANIM_DESC_SIZE
            + ad.data_offset as usize
            + frame * self.frame_size();
        let n = self.frame_values();
        if base + n * 2 > self.bytes.len() {
            return None;
        }
        Some(unsafe { reinterpret(self.bytes, base, n) })
    }

    /// Frame `frame` of a packed clip (`Skm::new` proved the block), decoded into the next slot of a small ring. The returned slice stays
    /// valid until three more packed frames are decoded, which covers the callers that hold two frames at once (`compute` blends a
    /// frame and the next).
    #[inline(never)]
    fn unpack(&self, ad: &AnimDesc, frame: usize) -> &'a [i16] {
        let channels = self.frame_values();
        let at = self.anim_start as usize + self.num_anims as usize * ANIM_DESC_SIZE + ad.data_offset as usize;
        // SAFETY: the guest is single-threaded and the ring is touched only here; a slot is rewritten after three other decodes.
        unsafe {
            let slot = &mut (*core::ptr::addr_of_mut!(FRAME_RING))[FRAME_RING_NEXT];
            FRAME_RING_NEXT = (FRAME_RING_NEXT + 1) & (FRAME_RING_SLOTS - 1);
            // The decoder indexes the whole SKM: a shared stream lies earlier in the same section (`clip_pack::SHARED_LIST`).
            let shared = ad.flags & clip_pack::SHARED_LIST != 0;
            if ad.flags & clip_pack::HALF_RATE != 0 {
                // The `keep` words, then the block.
                clip_pack::decode_half(self.bytes, at, channels, ad.frame_count as usize, frame, shared, slot);
            } else {
                clip_pack::decode(self.bytes, at, channels, ad.frame_count as usize, frame, shared, slot);
            }
            core::slice::from_raw_parts(slot.as_ptr(), channels)
        }
    }

    // ── Texture accessors (raw TexDesc + pixels/CLUT form, matching skm.h) ──
    //
    // The SKM texture section is `TexDesc[num_textures]` then, contiguously,
    // each texture's pixel bytes followed by its CLUT halfwords (4-aligned).
    // This is the raw form `skm.h` specifies -- NOT the PRM `.psxt`-blob form
    // that `vram::upload` consumes. A small raw->VRAM upload helper is needed at
    // runtime (the integration recipe sketches it); these accessors feed it.

    /// The `TexDesc` array (length `num_textures`).
    #[inline]
    pub fn textures(&self) -> &'a [TexDesc] {
        unsafe {
            reinterpret(
                self.bytes,
                self.tex_start as usize,
                self.num_textures as usize,
            )
        }
    }

    /// Raw pixel bytes for texture `i` (4-bit packed two-per-byte if
    /// `format == 0`, else one byte per texel).
    #[inline]
    pub fn texture_pixels(&self, i: usize) -> Option<&'a [u8]> {
        let td = self.textures().get(i)?;
        let base = self.tex_data_base() + td.data_offset as usize;
        self.bytes.get(base..base + td.pixel_bytes())
    }

    /// The ABGR1555 CLUT halfwords for texture `i` (immediately after its
    /// pixels). Length is [`TexDesc::clut_len`].
    #[inline]
    pub fn texture_clut(&self, i: usize) -> Option<&'a [u8]> {
        self.clut_of(i, true)
    }

    /// [`Self::texture_clut`], or with `pixels_here` false the CLUT of a texture whose pixels are in the kit's texel tail
    /// ([`TexDesc::tail_offset`]: its data offset names the CLUT). [`Self::texture_pixels`] and [`Self::texture_clut`] are for pixels
    /// inside the SKM, as every texture a swap rewrites has.
    #[inline]
    pub fn clut_of(&self, i: usize, pixels_here: bool) -> Option<&'a [u8]> {
        let td = self.textures().get(i)?;
        let base = self.tex_data_base() + td.data_offset as usize + if pixels_here { td.pixel_bytes() } else { 0 };
        self.bytes.get(base..base + td.clut_len() * 2)
    }

    /// The face-texture swap the extractor cooked (Link's eyes): `(texture index,
    /// alternate count)`. The `SWAP` footer ends the blob: `(records u32, count u16,
    /// version u16, "SWAP")`; a record is `(texture u16, alternates u16, data u32)`.
    #[optimize(size)]
    pub fn swap_target(&self) -> Option<(usize, usize)> {
        self.swap_target_n(0)
    }

    /// Swap record `r` (Link's eyes are 0, his mouth 1).
    pub fn swap_target_n(&self, r: usize) -> Option<(usize, usize)> {
        let b = self.bytes;
        let n = b.len();
        if n < 12 || &b[n - 4..] != b"SWAP" || r >= usize::from(u16_at(b, n - 8)) {
            return None;
        }
        let rec = u32_at(b, n - 12) as usize + r * 8;
        if rec + 8 > n {
            return None;
        }
        Some((u16_at(b, rec) as usize, u16_at(b, rec + 2) as usize))
    }

    /// Alternate `k` of the swap target: its pixels and ABGR1555 CLUT bytes. Each
    /// alternate is `(pixel bytes u32, CLUT entries u32, pixels, CLUT)`, 4-padded.
    pub fn swap_alt(&self, k: usize) -> Option<(&'a [u8], &'a [u8])> {
        self.swap_alt_n(0, k)
    }

    /// Alternate `k` of swap record `r`.
    pub fn swap_alt_n(&self, r: usize, k: usize) -> Option<(&'a [u8], &'a [u8])> {
        let (_, count) = self.swap_target_n(r)?;
        if k >= count {
            return None;
        }
        let b = self.bytes;
        let rec = u32_at(b, b.len() - 12) as usize + r * 8;
        let mut at = u32_at(b, rec + 4) as usize;
        let mut j = 0;
        loop {
            let pix = u32_at(b, at) as usize;
            let entries = u32_at(b, at + 4) as usize;
            let pix_at = at + 8;
            let clut_at = pix_at + ((pix + 3) & !3);
            if j == k {
                return Some((b.get(pix_at..pix_at + pix)?, b.get(clut_at..clut_at + entries * 2)?));
            }
            at = clut_at + ((entries * 2 + 3) & !3);
            j += 1;
        }
    }

    /// The original's face byte of `(anim, frame)` (low nibble: eyes index + 1, high nibble: mouth index + 1, 0 = none), 0 for a model whose
    /// SWAP footer is not version 2. The face block sits just before the 16 byte tail `(face length u32, records u32, count u16, version u16, "SWAP")`.
    pub fn face(&self, anim: usize, frame: usize) -> u8 {
        let b = self.bytes;
        let n = b.len();
        if n < 16 || &b[n - 4..] != b"SWAP" || u16_at(b, n - 6) != 2 {
            return 0;
        }
        let start = n - 16 - ((u32_at(b, n - 16) as usize + 3) & !3);
        let before: usize = self.anims().iter().take(anim).map(|a| a.frame_count as usize).sum();
        match self.anims().get(anim) {
            Some(a) if frame < a.frame_count as usize => b.get(start + before + frame).copied().unwrap_or(0),
            _ => 0,
        }
    }

    /// Byte offset of the texture pixel/CLUT data (just past the `TexDesc` array).
    #[inline]
    fn tex_data_base(&self) -> usize {
        self.tex_start as usize + self.num_textures as usize * TEX_DESC_SIZE
    }
}

// ── Forward-kinematics pose ──────────────────────────────────────────────────

/// World-space pose for one animation frame: a rotation matrix and an integer
/// translation per limb, plus the frame's root translation. All arrays are
/// statically sized ([`MAX_LIMBS`]) so a `Pose` lives in `.bss` with no heap.
///
/// `rot[i]` and `pos[i]` are valid for `i < num_limbs`. Translations are in SKM
/// model units (same units as the limb meshes); the renderer applies the actor
/// 1/100 scale and the camera transform on top.
#[derive(Clone, Copy)]
pub struct Pose {
    /// Per-limb world rotation (1.3.12, GTE-ready).
    pub rot: [Mat3I16; MAX_LIMBS],
    /// Per-limb world translation in model units.
    pub pos: [[i32; 3]; MAX_LIMBS],
    /// Number of valid limbs.
    pub num_limbs: u8,
    /// The frame's root translation (model units), copied from the frame header.
    pub root: [i32; 3],
    /// Q12 factor applied to the root translation when it places the root limb
    /// (4096 = as authored). OoT draws child Link's limbs with the animation's
    /// root translation scaled to 0.64 (the animations are authored for adult
    /// proportions), which sets the pelvis ~12 units lower in the idle pose.
    pub root_scale: i32,
}

/// Set around a pose computation to apply `Player_ZeroRootLimbYaw` (see `compute_q12_movement`).
pub static mut ZERO_ROOT_LIMB_YAW: bool = false;
/// [`Pose::compute_q12_morph`] zeroes the root limb's yaw of the pose it morphs from (`Player_ZeroRootLimbYaw` called before
/// `LinkAnimation_Change`), set around the call by the caller.
pub static mut ZERO_MORPH_SOURCE_YAW: bool = false;
/// The face byte of the Link clip last posed (eyes and mouth the animation asks for); `face_state` folds it into the eye state.
#[no_mangle]
pub static mut OOT_FACE_NOW: u8 = 0;

impl Pose {
    /// Scratch for a complete, validated FK traversal. Skm::new rejects
    /// unreachable limbs. Every used rotation is written before the first
    /// read, so the empty joint table need not construct 32 identities.
    pub(crate) const fn collision_scratch() -> Self {
        Self { rot:[Mat3I16::ZERO;MAX_LIMBS], ..Self::new() }
    }

    /// An empty pose (identity rotations, zero translations). Suitable as a
    /// `static mut` initialiser.
    pub const fn new() -> Self {
        Self {
            rot: [Mat3I16::IDENTITY; MAX_LIMBS],
            pos: [[0; 3]; MAX_LIMBS],
            num_limbs: 0,
            root: [0; 3],
            root_scale: 4096,
        }
    }

    /// Compute the bind pose: limbs posed by their joint offsets only, every
    /// local rotation identity. Useful to verify the hierarchy/mesh before
    /// wiring animation. `root_rot` is an extra world rotation applied at the
    /// root (e.g. the player's facing); pass [`Mat3I16::IDENTITY`] for none.
    pub fn compute_bind(&mut self, skm: &Skm, root_rot: &Mat3I16) {
        self.num_limbs = skm.num_limbs;
        self.root = [0, 0, 0];
        let ls = skm.limbs();
        if ls.is_empty() {
            return;
        }
        self.rot[0] = *root_rot;
        self.pos[0] = [0, 0, 0];
        if ls[0].child != NO_LIMB {
            #[cfg(target_arch = "mips")]
            let saved = psx_gte::scene::read_rotation();
            self.walk_limbs(skm, usize::from(ls[0].child), None, &[]);
            #[cfg(target_arch = "mips")]
            psx_gte::scene::load_rotation(&saved);
        }
    }

    /// Compute the pose for `(anim, frame)`. Walks the limb tree once, composing
    /// each limb's world rotation `parent_world * local_euler` and accumulating
    /// `world_pos = parent_pos + parent_rot * joint_offset`.
    ///
    /// `root_rot` is an extra world rotation applied to limb 0 on top of the
    /// frame's limb-0 rotation (commonly the player's facing yaw). Returns
    /// `false` if the frame is out of range (the pose is left unchanged).
    pub fn compute(&mut self, skm: &Skm, anim: usize, frame: usize, root_rot: &Mat3I16) -> bool {
        // Integer frame == no interpolation (gameplay anims that step whole frames).
        self.compute_q12(skm, anim, (frame as u32) << 12, root_rot)
    }

    /// Compute the pose at a Q12 *fractional* frame, INTERPOLATING the joint angles
    /// between frame floor and floor+1 by the fractional part. OoT's SkelAnime
    /// samples a float `curFrame` and lerps the s16 jointTable every step
    /// (SkelAnime_InterpFrameTable, z_skelanime.c) -- verified from the N64's live
    /// curFrame (=19.20, fractional) -- so 24 baked gallop frames read as smooth
    /// 60 fps motion instead of popping between integer frames. The gallop loops.
    pub fn compute_q12(
        &mut self,
        skm: &Skm,
        anim: usize,
        frame_q12: u32,
        root_rot: &Mat3I16,
    ) -> bool {
        self.compute_q12_with_root(skm, anim, frame_q12, root_rot, None)
    }

    /// Apply native animation-movement jointTable[0] restoration before drawing.
    pub fn compute_q12_with_root(
        &mut self, skm: &Skm, anim: usize, frame_q12: u32,
        root_rot: &Mat3I16, movement_root: Option<([i16; 2], bool)>,
    ) -> bool {
        self.compute_q12_movement(skm, anim, frame_q12, root_rot, movement_root, None, 0)
    }

    /// Chest translation consumes every root axis, then restores the child base.
    pub fn compute_q12_chest(
        &mut self, skm: &Skm, anim: usize, frame_q12: u32, root_rot: &Mat3I16,
    ) -> bool {
        self.compute_q12_movement(skm, anim, frame_q12, root_rot, None, Some([-57, 3377, 0]), 0)
    }

    pub fn compute_q12_movement(
        &mut self, skm: &Skm, anim: usize, frame_q12: u32, root_rot: &Mat3I16,
        movement_root: Option<([i16; 2], bool)>, chest_root: Option<[i16; 3]>, model_y: i8,
    ) -> bool {
        let fc = match skm.anims().get(anim) {
            Some(a) => a.frame_count as usize,
            None => return false,
        };
        if fc == 0 {
            return false;
        }
        let p = frame_q12 % ((fc as u32) << 12);
        let f0 = (p >> 12) as usize;
        let w = (p & 0xFFF) as i32; // Q12 blend weight
        // Link's skeleton (21 limbs: his clips and banks share it) carries the clip's eyes and mouth; the Kokiri and Mido skeletons do not.
        if skm.num_limbs == 21 {
            unsafe { OOT_FACE_NOW = skm.face(anim, f0) };
        }
        let f1 = if f0 + 1 >= fc { 0 } else { f0 + 1 };
        let (a, b) = match (skm.frame(anim, f0), skm.frame(anim, f1)) {
            (Some(a), Some(b)) => (a, b),
            _ => return false,
        };
        let n = a.len().min(b.len()).min(3 + MAX_LIMBS * 3);
        let mut buf = [0i16; 3 + MAX_LIMBS * 3];
        let mut k = 0;
        while k < n {
            if k < 3 {
                // Root translation: plain lerp.
                let lo = a[k] as i32;
                buf[k] = (lo + (((b[k] as i32 - lo) * w) >> 12)) as i16;
            } else {
                // Joint angle: shortest-arc lerp -- the i16 subtract wraps the
                // difference into [-180, 180) deg so e.g. 359->1 goes through 0.
                let d = b[k].wrapping_sub(a[k]) as i32;
                buf[k] = (a[k] as i32 + ((d * w) >> 12)) as i16;
            }
            k += 1;
        }
        // `Player_ZeroRootLimbYaw` (jointTable[1].y = 0): the cutscene cue actions turn the body with
        // the actor's shape yaw alone, so the animation's own root-limb yaw must not add to it.
        if unsafe { ZERO_ROOT_LIMB_YAW } && n >= 6 { buf[4] = 0; }
        buf[1] = buf[1].wrapping_add(model_y as i16);
        if let Some(root) = chest_root { buf[..3].copy_from_slice(&root); }
        if let Some((xz, _)) = movement_root { buf[0] = xz[0]; buf[2] = xz[1]; }
        self.pose_from_frame(skm, &buf[..n], root_rot, movement_root.map_or(false, |(_, y)| y))
    }

    /// `LinkAnimation_Morph`: the pose that is `weight_q12` (0..=4096) of the way from `from` (bank, clip, Q12 frame; frozen) to `to`; `skm`
    /// supplies the limb tree. Retail blends a cutscene player's old pose into the new clip's over the first three frames of a cue; every
    /// joint is lerped (rotations along the shortest arc) before the limb tree is walked.
    pub fn compute_q12_morph(
        &mut self, skm: &Skm, from: (&Skm, usize, u32), to: (&Skm, usize, u32), weight_q12: i32, root_rot: &Mat3I16,
    ) -> bool {
        #[inline(always)]
        fn sample(skm: &Skm, anim: usize, frame_q12: u32, buf: &mut [i16; 3 + MAX_LIMBS * 3]) -> usize {
            interp_frame_table(skm, anim, frame_q12, buf)
        }
        let (mut x, mut y) = ([0i16; 3 + MAX_LIMBS * 3], [0i16; 3 + MAX_LIMBS * 3]);
        let (nx, ny) = (sample(from.0, from.1, from.2, &mut x), sample(to.0, to.1, to.2, &mut y));
        let n = nx.min(ny);
        if n == 0 { return false; }
        // `Player_ZeroRootLimbYaw` before the morph's snapshot (`..MorphAdjustedZeroRootYawSpeed`): the old pose turns from zero.
        if unsafe { ZERO_MORPH_SOURCE_YAW } && n >= 6 { x[4] = 0; }
        // Link's face is the new clip's (as `compute_q12_movement` sets it).
        if skm.num_limbs == 21 {
            unsafe { OOT_FACE_NOW = to.0.face(to.1, (to.2 >> 12) as usize) };
        }
        let w = weight_q12.clamp(0, 4096);
        for k in 0..n {
            y[k] = if k < 3 {
                (x[k] as i32 + (((y[k] as i32 - x[k] as i32) * w) >> 12)) as i16
            } else {
                (x[k] as i32 + ((y[k].wrapping_sub(x[k]) as i32 * w) >> 12)) as i16
            };
        }
        if unsafe { ZERO_ROOT_LIMB_YAW } && n >= 6 { y[4] = 0; }
        self.pose_from_frame(skm, &y[..n], root_rot, false)
    }

    /// Static original pause joint table (root translation followed by limb rotations).
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")] // draw_pause_portrait (the Pause image) is its one caller
    pub fn compute_pause_table(&mut self, skm: &Skm, bytes: &[u8], root_rot: &Mat3I16) -> bool {
        let words = 3 + usize::from(skm.num_limbs) * 3;
        if words > 3 + MAX_LIMBS * 3 || bytes.len() < words * 2 { return false; }
        let mut frame = [0i16; 3 + MAX_LIMBS * 3];
        for (index, word) in bytes[..words * 2].chunks_exact(2).enumerate() {
            frame[index] = psx_math::le::read_i16(word, 0);
        }
        self.pose_from_frame(skm, &frame[..words], root_rot, false)
    }

    /// Walk the limb tree for one (already-interpolated) frame slice `f`.
    pub fn compute_joint_table(&mut self, skm: &Skm, joints: &[i16], root_rot: &Mat3I16) -> bool {
        if joints.len() < 3 + skm.num_limbs as usize * 3 { return false; }
        self.pose_from_frame(skm, joints, root_rot, false)
    }

    pub fn compute_joint_table_overrides(&mut self, skm: &Skm, joints: &[i16], root_rot: &Mat3I16, overrides: &[LimbOverride]) -> bool {
        if joints.len() < 3 + skm.num_limbs as usize * 3 { return false; }
        self.pose_from_frame_overrides(skm, joints, root_rot, false, overrides)
    }

    /// Walk the limb tree for one frame slice `f` with no limb overrides.
    #[inline(always)]
    fn pose_from_frame(&mut self, skm: &Skm, f: &[i16], root_rot: &Mat3I16, native_root_y: bool) -> bool {
        self.pose_from_frame_overrides(skm, f, root_rot, native_root_y, &[])
    }
}

impl Pose {
    fn pose_from_frame_overrides(&mut self, skm: &Skm, f: &[i16], root_rot: &Mat3I16, native_root_y: bool, overrides: &[LimbOverride]) -> bool {
        self.num_limbs = skm.num_limbs;
        self.root = [f[0] as i32, f[1] as i32, f[2] as i32];

        let ls = skm.limbs();
        if ls.is_empty() {
            return true;
        }

        // Root limb: frame rotation, then the caller's root rotation on the
        // outside so it rotates the whole skeleton in world space:
        //   world0 = root_rot * euler(frame limb 0)
        // The turns borrow the GTE rotation until the tree is done.
        #[cfg(target_arch = "mips")]
        let saved = psx_gte::scene::read_rotation();
        let mut turn = Turn::new();
        turn.set(root_rot);
        self.rot[0] = turn.compose(limb_rot(f, 0));
        // Root limb position = the frame's root translation, in the actor's
        // (facing-rotated) frame -- OoT's `SkelAnime_DrawOpa` sets the root
        // limb's `pos` from `jointTable[0]` then `Matrix_TranslateRotateZYX`.
        // (Dropping it sinks the whole skeleton, e.g. legs through the floor.)
        let rs = |v: i32| ((v * self.root_scale + 2048) >> 12) as i16;
        self.pos[0] = turn.offset([
            rs(self.root[0]),
            if native_root_y { self.root[1] as i16 } else { rs(self.root[1]) },
            rs(self.root[2]),
        ]);

        if ls[0].child != NO_LIMB {
            self.walk_limbs(skm, usize::from(ls[0].child), Some(f), overrides);
        }
        #[cfg(target_arch = "mips")]
        psx_gte::scene::load_rotation(&saved);
        true
    }

    /// Pose `first` (a child of limb 0) and everything under and after it, children before siblings as the original draws.
    /// `frame` is `None` for the bind pose. At most `MAX_LIMBS` limbs are posed, so a malformed (cyclic) tree ends too.
    fn walk_limbs(&mut self, skm: &Skm, first: usize, frame: Option<&[i16]>, overrides: &[LimbOverride]) {
        let ls = skm.limbs();
        let count = usize::from(self.num_limbs).min(MAX_LIMBS).min(ls.len());
        let angles = frame.map_or(&[][..], |f| f[3..].as_chunks::<3>().0);
        // The siblings still to pose: limb | parent << 8.
        let mut pending = [0u16; MAX_LIMBS];
        let (mut top, mut left) = (0, MAX_LIMBS);
        let (mut limb, mut parent) = (first, 0);
        let mut turn = Turn::new();
        // The limb whose rotation `turn` holds.
        let mut held = usize::MAX;
        loop {
            if limb < count && left != 0 {
                left -= 1;
                let l = &ls[limb];
                let mut pos = self.pos[parent];
                if let Some(entry) = overrides.iter().find(|entry| entry.limb == limb) {
                    turn.set(&self.rot[parent]);
                    let off = turn.offset(entry.translation);
                    for axis in 0..3 { pos[axis] += off[axis]; }
                    let turned = turn.compose_matrix(&entry.rotation);
                    turn.set(&turned);
                    held = usize::MAX;
                } else if held != parent {
                    turn.set(&self.rot[parent]);
                    held = parent;
                }
                // World position = parent position + parent rotation * joint offset, world rotation = parent rotation * local.
                let off = turn.offset([l.joint_x, l.joint_y, l.joint_z]);
                self.pos[limb] = [pos[0] + off[0], pos[1] + off[1], pos[2] + off[2]];
                let [x, y, z] = angles.get(limb).copied().unwrap_or([0; 3]);
                self.rot[limb] = if x | y | z == 0 && held == parent { self.rot[parent] } else { turn.compose((x, y, z)) };
                if l.sibling != NO_LIMB {
                    pending[top] = u16::from(l.sibling) | (parent as u16) << 8;
                    top += 1;
                }
                if l.child != NO_LIMB {
                    (parent, limb) = (limb, usize::from(l.child));
                    continue;
                }
            }
            if top == 0 { return; }
            top -= 1;
            let next = usize::from(pending[top]);
            (limb, parent) = (next & 0xFF, next >> 8);
        }
    }
}

/// The rotation the pose walk turns vectors by, in the GTE's RT on the console. A shifted MVMVA leaves `(row . v) >> 12` in
/// MAC1..3 and the same clamped to i16 in IR1..3: the roundings of `Mat3I16::transform` and `Mat3I16::mul`, whose saturating sums
/// never saturate here (joint offsets are a few thousand units, local rotations at most 8192).
pub(crate) struct Turn {
    #[cfg(not(target_arch = "mips"))]
    basis: Mat3I16,
}

#[cfg(not(target_arch = "mips"))]
impl Turn {
    pub(crate) fn new() -> Turn { Turn { basis: Mat3I16::IDENTITY } }
    pub(crate) fn set(&mut self, m: &Mat3I16) { self.basis = *m; }
    pub(crate) fn offset(&self, v: [i16; 3]) -> [i32; 3] { self.basis.transform(Vec3I16::new(v[0], v[1], v[2])) }
    pub(crate) fn compose_matrix(&self, m: &Mat3I16) -> Mat3I16 { rot_math::mul(&self.basis, m) }
    pub(crate) fn compose(&self, angles: (i16, i16, i16)) -> Mat3I16 { self.compose_matrix(&euler_zyx(angles)) }
}

#[cfg(target_arch = "mips")]
impl Turn {
    #[inline(always)]
    pub(crate) fn new() -> Turn { Turn {} }

    /// RT's five words are the matrix's own bytes: two cells a word, row by row.
    #[inline(always)]
    pub(crate) fn set(&mut self, m: &Mat3I16) {
        let at = (m as *const Mat3I16).cast::<u32>();
        // SAFETY: `Mat3I16` is `repr(C)` of nine i16: four words, unaligned, and a last half.
        unsafe {
            psx_gte::write_control!(0, at.read_unaligned());
            psx_gte::write_control!(1, at.add(1).read_unaligned());
            psx_gte::write_control!(2, at.add(2).read_unaligned());
            psx_gte::write_control!(3, at.add(3).read_unaligned());
        }
        psx_gte::write_control!(4, i32::from(m.m[2][2]) as u32);
    }

    /// `RT * v` with no translation, shifted by 12: MAC1..3 (`FROM` 25) or the clamped IR1..3 (`FROM` 9).
    #[inline(always)]
    fn turn<const FROM: u32>(x: i32, y: i32, z: i32) -> [i32; 3] {
        let (xy, z) = ((x & 0xFFFF) | y << 16, z);
        let (a, b, c): (i32, i32, i32);
        // SAFETY: the SDK's scheduled MVMVA (`scene::rotate_vector_unshifted_scheduled`): V0, two NOPs, the command, three reads
        // and the last one's load delay. Only the declared registers change.
        unsafe {
            core::arch::asm!(
                ".word {w0}", ".word {w1}", ".word 0", ".word 0", ".word 0x4A486012", ".word {r0}", ".word {r1}", ".word {r2}", ".word 0",
                w0 = const psx_hw::gte::mtc2(8, 0), w1 = const psx_hw::gte::mtc2(9, 1),
                r0 = const psx_hw::gte::mfc2(8, FROM), r1 = const psx_hw::gte::mfc2(9, FROM + 1), r2 = const psx_hw::gte::mfc2(10, FROM + 2),
                inlateout("$8") xy => a, inlateout("$9") z => b, lateout("$10") c,
                options(nostack, nomem, preserves_flags),
            );
        }
        [a, b, c]
    }

    #[inline(always)]
    pub(crate) fn offset(&self, v: [i16; 3]) -> [i32; 3] {
        Self::turn::<25>(i32::from(v[0]), i32::from(v[1]), i32::from(v[2]))
    }

    #[inline(always)]
    pub(crate) fn compose(&self, angles: (i16, i16, i16)) -> Mat3I16 { self.compose_matrix(&euler_zyx(angles)) }

    #[inline(always)]
    pub(crate) fn compose_matrix(&self, m: &Mat3I16) -> Mat3I16 {
        let l = m.m.map(|row| row.map(i32::from));
        let [a, b, c]: [[i32; 3]; 3] = core::array::from_fn(|j| Self::turn::<9>(l[0][j], l[1][j], l[2][j]));
        Mat3I16 { m: core::array::from_fn(|i| [a[i] as i16, b[i] as i16, c[i] as i16]) }
    }
}

impl Default for Pose {
    fn default() -> Self {
        Self::new()
    }
}

// ── Animation playback cursor ────────────────────────────────────────────────

/// Native override callback transform applied before a limb's joint transform.
pub struct LimbOverride {
    pub limb: usize,
    pub rotation: Mat3I16,
    pub translation: [i16; 3],
}

/// A tiny animation clock: current animation index + frame, advanced once per
/// game tick. Looping anims wrap; non-looping hold the last frame.
#[derive(Clone, Copy)]
pub struct AnimState {
    pub anim: u8,
    pub frame: u16,
}

impl AnimState {
    pub const fn new(anim: u8) -> Self {
        Self { anim, frame: 0 }
    }

    /// Switch to a different animation, restarting at frame 0 (no-op if same).
    #[inline]
    pub fn set(&mut self, anim: u8) {
        if anim != self.anim {
            self.anim = anim;
            self.frame = 0;
        }
    }

    /// Advance one frame, honouring the animation's loop flag. Safe if `anim` is
    /// out of range (it simply does nothing). Called out of line only from the Prologue image, so it lives there (12-06 round 21).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
    pub fn advance(&mut self, skm: &Skm) {
        let ad = match skm.anims().get(self.anim as usize) {
            Some(a) => a,
            None => return,
        };
        let next = self.frame + 1;
        self.frame = if next >= ad.frame_count {
            if ad.loops() {
                0
            } else {
                ad.frame_count.saturating_sub(1)
            }
        } else {
            next
        };
    }
}

// ── Euler / angle helpers ────────────────────────────────────────────────────

/// Pull limb `i`'s `(rx, ry, rz)` from a frame's s16 array. Limb rotations start
/// at index 3 (after the root translation); each limb is a `(rx, ry, rz)` triple
/// in OoT s16 binary angles.
#[inline]
fn limb_rot(frame: &[i16], i: usize) -> (i16, i16, i16) {
    let base = 3 + i * 3;
    (frame[base], frame[base + 1], frame[base + 2])
}

/// Sine of an OoT s16 angle (full circle 65536) in 1.3.12, at FULL 16-bit
/// resolution -- linearly interpolating the SDK's 256-entry table with the low 8
/// bits of the angle. The old path truncated every joint angle to the top 8 bits
/// (`>> 8`, the 256/rev `rotate_*` table), snapping limbs to ~1.4-degree steps;
/// compounded down the 4-deep arm/leg FK chains that read as the disjointed,
/// stiff rider. OoT's SkelAnime poses at full s16 precision, so we match it.
#[inline]
pub(crate) fn sin16(a: i16) -> i16 {
    let u = a as u16;
    let idx = u >> 8;
    let frac = (u & 0xFF) as i32;
    let s0 = sin_1_3_12(idx) as i32;
    let s1 = sin_1_3_12(idx.wrapping_add(1)) as i32;
    (s0 + ((s1 - s0) * frac) / 256) as i16
}

/// Cosine of an OoT s16 angle (= sine + a quarter turn = +0x4000 of 65536).
#[inline]
pub(crate) fn cos16(a: i16) -> i16 {
    sin16(a.wrapping_add(0x4000))
}

// Per-axis 1.3.12 rotation matrices, SAME layout as the SDK `Mat3I16::rotate_*`
// (verified against transform.rs) but built from the full-16-bit `sin16`/`cos16`.
#[inline]
pub(crate) fn rot_x16(a: i16) -> Mat3I16 {
    let (c, s) = (cos16(a), sin16(a));
    Mat3I16 {
        m: [[0x1000, 0, 0], [0, c, -s], [0, s, c]],
    }
}
#[inline(never)] // a few calls a frame (the pose path builds its rotations in `euler_zyx`); inlined at 17 sites
pub(crate) fn rot_y16(a: i16) -> Mat3I16 {
    let (c, s) = (cos16(a), sin16(a));
    Mat3I16 {
        m: [[c, 0, s], [0, 0x1000, 0], [-s, 0, c]],
    }
}
#[inline]
pub(crate) fn rot_z16(a: i16) -> Mat3I16 {
    let (c, s) = (cos16(a), sin16(a));
    Mat3I16 {
        m: [[c, -s, 0], [s, c, 0], [0, 0, 0x1000]],
    }
}

/// Build a ZYX-Euler rotation matrix from OoT `(rx, ry, rz)` angles, matching
/// OoT's `Matrix_RotateZYX` order: `Rz * Ry * Rx` (X applied first to a vector),
/// at full 16-bit angle precision. The N64->PS1 handedness flip is applied once
/// at the camera (see `camera.rs`), not per limb, so we compose OoT angles here.
#[inline(never)]
pub fn euler_zyx((rx, ry, rz): (i16, i16, i16)) -> Mat3I16 {
    // Rz * Ry * Rx  (so a vertex v transforms as Rz*(Ry*(Rx*v))), folded in `rot_math`.
    rot_math::euler_zyx(
        i32::from(cos16(rx)), i32::from(sin16(rx)),
        i32::from(cos16(ry)), i32::from(sin16(ry)),
        i32::from(cos16(rz)), i32::from(sin16(rz)),
    )
}

/// `rot_y16(ry).mul(&rot_x16(rx)).mul(&rot_z16(rz))`, cell for cell.
#[inline(always)]
pub fn euler_yxz((rx, ry, rz): (i16, i16, i16)) -> Mat3I16 {
    rot_math::euler_yxz(
        i32::from(cos16(rx)), i32::from(sin16(rx)),
        i32::from(cos16(ry)), i32::from(sin16(ry)),
        i32::from(cos16(rz)), i32::from(sin16(rz)),
    )
}

/// `euler_zyx(a).mul(&euler_zyx(b))`, cell for cell (`rot_math::mul`): the head and torso turns of the NPC limb overrides
/// (`Matrix_RotateX` then `Matrix_RotateZ` or `Matrix_RotateY`), inlined into the image of each caller (Mido, the villagers).
#[inline(always)]
pub fn euler_pair(a: (i16, i16, i16), b: (i16, i16, i16)) -> Mat3I16 {
    rot_math::mul(&euler_zyx(a), &euler_zyx(b))
}

#[path = "rot_math.rs"]
pub(crate) mod rot_math;

// ── Raw reinterpret helpers (mirror prm.rs) ──────────────────────────────────

use psx_asset::le::{read_u16 as u16_at, read_u32 as u32_at};

/// Reinterpret `n` elements of `T` starting at `off` in `b`.
///
/// SAFETY: caller guarantees `off + n * size_of::<T>()` is in bounds, the base
/// pointer is 4-aligned, and `off` is aligned for `T`. Every SKM array starts at
/// a 4-aligned offset (header/limb-desc/anim-desc are 4-multiples; mesh blocks
/// and frame data are 4-aligned by the writer) and each element type has
/// alignment <= 4, so these hold for blobs this crate's extractor emits.
#[inline]
unsafe fn reinterpret<T>(b: &[u8], off: usize, n: usize) -> &[T] {
    core::slice::from_raw_parts(b.as_ptr().add(off) as *const T, n)
}

/// Link's eye blink (`FaceChange_UpdateBlinking(&faceChange, 20, 80, 6)`): a timer drawn
/// from 20..100 ticks; the last six ticks close the eyes (half open for two, closed for
/// two, half open for two).
pub struct Blink {
    timer: i16,
    rng: u32,
}

impl Blink {
    pub const fn new() -> Blink {
        Blink { timer: 0, rng: 0x1234_5678 }
    }

    /// Advance one 20 Hz tick; 0 open, 1 half open, 2 closed (`PLAYER_EYES_*`).
    pub fn tick(&mut self) -> u8 {
        if self.timer > 0 {
            self.timer -= 1;
        }
        if self.timer == 0 {
            self.rng = psx_fx::NrLcg::step(self.rng);
            self.timer = 20 + ((self.rng >> 16) % 80) as i16;
        }
        let d = self.timer - 6;
        if d > 0 {
            0
        } else if d > -2 || self.timer < 2 {
            1
        } else {
            2
        }
    }
}

/// The face state the screen shows (`vram::skm_swap_texture`'s `state`): the eyes the posed clip names (`Player_DrawImpl`: low nibble of its
/// face byte minus one) or else the blink `blink`, and in the high nibble the mouth the clip names (0, closed, when it names none).
pub fn face_state(blink: u8) -> u8 {
    // SAFETY: single-threaded; FACE_NOW is only written by the pose computation.
    let face = unsafe { OOT_FACE_NOW };
    let eyes = match face & 15 {
        0 => blink,
        n => n - 1,
    };
    eyes | (((face >> 4).saturating_sub(1)) << 4)
}

/// Negative-duration SkelAnime morph. The signed delta wraps even for root
/// translation, and conversion back to s16 truncates toward zero.
#[inline(always)]
pub fn morph_joint(current: i16, frozen: i16, old_weight_q12: i32) -> i16 {
    let delta = frozen.wrapping_sub(current);
    current.wrapping_add(((i32::from(delta) * old_weight_q12) / 4096) as i16)
}

/// `SkelAnime_InterpFrameTable` (z_skelanime.c) between two joint tables: `to` becomes `weight_q12` (0..=4096) of the way
/// from `from` to it, the root translation lerped and every rotation along the shorter arc, as `Pose::compute_q12_morph` blends.
/// Inlined into each caller.
#[inline(always)]
pub fn interp_joints(from: &[i16], to: &mut [i16], weight_q12: i32) {
    for k in 0..from.len().min(to.len()) {
        to[k] = if k < 3 {
            (from[k] as i32 + (((to[k] as i32 - from[k] as i32) * weight_q12) >> 12)) as i16
        } else {
            (from[k] as i32 + ((to[k].wrapping_sub(from[k]) as i32 * weight_q12) >> 12)) as i16
        };
    }
}

/// `SkelAnime_InterpFrameTable` (z_skelanime.c) at the Q12 `frame_q12` of clip `anim` into `out`: the root translation lerped,
/// every rotation along the shorter arc (the s16 delta wraps), the frame after the last being the first. Returns the values
/// written (0 when the clip or a frame is absent). Inlined into each caller, so an owner image that samples a clip carries its own
/// copy of this one source.
#[inline(always)]
pub fn interp_frame_table<const N: usize>(skm: &Skm, anim: usize, frame_q12: u32, out: &mut [i16; N]) -> usize {
    let count = match skm.anims().get(anim) { Some(clip) if clip.frame_count != 0 => clip.frame_count as u32, _ => return 0 };
    let p = frame_q12 % (count << 12);
    let (f0, w) = ((p >> 12) as usize, (p & 0xFFF) as i32);
    let f1 = if f0 + 1 >= count as usize { 0 } else { f0 + 1 };
    let (Some(a), Some(b)) = (skm.frame(anim, f0), skm.frame(anim, f1)) else { return 0 };
    let n = a.len().min(b.len()).min(N);
    for k in 0..n {
        out[k] = if k < 3 {
            (a[k] as i32 + (((b[k] as i32 - a[k] as i32) * w) >> 12)) as i16
        } else {
            (a[k] as i32 + ((b[k].wrapping_sub(a[k]) as i32 * w) >> 12)) as i16
        };
    }
    n
}

#[cfg(test)]
mod gold_tests {
    use super::*;

    /// The recursion the pose walk replaced, as the reference.
    fn recurse(p: &mut Pose, skm: &Skm, limb: usize, parent: usize, frame: Option<&[i16]>, overrides: &[LimbOverride]) {
        let l = skm.limbs()[limb];
        let angles = frame.map_or((0, 0, 0), |f| limb_rot(f, limb));
        let entry = overrides.iter().find(|entry| entry.limb == limb);
        let basis = entry.map_or(p.rot[parent], |entry| p.rot[parent].mul(&entry.rotation));
        p.rot[limb] = basis.mul(&euler_zyx(angles));
        let mut off = basis.transform(Vec3I16::new(l.joint_x, l.joint_y, l.joint_z));
        if let Some(entry) = entry {
            let t = p.rot[parent].transform(Vec3I16::new(entry.translation[0], entry.translation[1], entry.translation[2]));
            for axis in 0..3 { off[axis] += t[axis]; }
        }
        p.pos[limb] = core::array::from_fn(|axis| p.pos[parent][axis] + off[axis]);
        if l.child != NO_LIMB { recurse(p, skm, l.child as usize, limb, frame, overrides); }
        if l.sibling != NO_LIMB { recurse(p, skm, l.sibling as usize, parent, frame, overrides); }
    }

    #[test]
    fn the_pose_walk_equals_the_recursion_on_every_skeleton() {
        let dir = std::env::var_os("OOT_MIDO_DATA").map(std::path::PathBuf::from).unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
        });
        let (mut seed, mut models) = (1u32, 0);
        let mut next = || { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (seed >> 13) as i16 };
        for file in std::fs::read_dir(dir.join("actors")).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "skm")) {
            let bytes = std::fs::read(&file).unwrap();
            let words: Vec<u32> = bytes.chunks(4).map(|c| { let mut w = [0; 4]; w[..c.len()].copy_from_slice(c); u32::from_le_bytes(w) }).collect();
            let blob = unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), bytes.len()) };
            let Some(skm) = Skm::new(blob) else { continue };
            let ls = skm.limbs();
            if ls.is_empty() || ls[0].child == NO_LIMB { continue; }
            models += 1;
            // What the console's GTE sums assume.
            assert!(ls.iter().all(|l| [l.joint_x, l.joint_y, l.joint_z].iter().all(|v| v.unsigned_abs() < 16384)), "{file:?}");
            for round in 0..12 {
                let frame: Vec<i16> = (0..3 + ls.len() * 3).map(|k| if round < 6 && k / 3 % 3 == round % 3 { 0 } else { next() }).collect();
                let turn = |v: [i16; 3]| euler_zyx((v[0], v[1], v[2]));
                let overrides: Vec<LimbOverride> = (0..round % 3).map(|k| LimbOverride {
                    limb: 1 + (next() as u16 as usize + k) % ls.len(), rotation: turn([next(), next(), next()]), translation: [next() >> 6, next() >> 6, next() >> 6],
                }).collect();
                let (mut a, mut b) = (Pose::new(), Pose::new());
                for p in [&mut a, &mut b] { p.num_limbs = skm.num_limbs; p.rot[0] = turn([frame[3], frame[4], frame[5]]); p.pos[0] = [5, -7, 11]; }
                let frame = (round != 11).then_some(&frame[..]);
                a.walk_limbs(&skm, usize::from(ls[0].child), frame, &overrides);
                recurse(&mut b, &skm, usize::from(ls[0].child), 0, frame, &overrides);
                assert!(a.rot.iter().zip(&b.rot).all(|(a, b)| a.m == b.m) && a.pos == b.pos, "{file:?} round {round}");
            }
        }
        assert!(models > 20, "{models} skeletons");
    }

    /// `gold_draw.rs` tilts the Gold Skulltula with `euler_zyx((TILT, 0, 0))` in place of `rot_x16(TILT)`.
    #[test]
    fn euler_zyx_of_an_x_angle_alone_is_rot_x16() {
        for a in [-14564i16, -0x4000, 0, 1, 0x1234, i16::MAX, i16::MIN] {
            assert_eq!(euler_zyx((a, 0, 0)).m, rot_x16(a).m, "angle {a}");
        }
    }

    /// The Skullwall image's accessor finds the same arrays as the resident ones, for every limb of the gold set and the Skulltula.
    #[test]
    fn the_skullwall_colors_and_uvs_are_the_resident_ones() {
        // The camera, renderer, scrub and boss harnesses also compile this test.
        let dir = std::env::var_os("OOT_MIDO_DATA").map(std::path::PathBuf::from).unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
        });
        for name in ["actors/gold_skulltula.skm", "actors/skulltula.skm"] {
            let bytes = std::fs::read(dir.join(name)).unwrap();
            let words: Vec<u32> = bytes.chunks(4).map(|c| { let mut w = [0; 4]; w[..c.len()].copy_from_slice(c); u32::from_le_bytes(w) }).collect();
            let words = Vec::leak(words);
            let blob = unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), bytes.len()) };
            let skm = Skm::new(blob).unwrap();
            for i in 0..usize::from(skm.num_limbs) {
                let (c, u) = skm.colors_uvs_skullwall(i);
                assert_eq!((c.as_ptr(), c.len()), (skm.colors(i).as_ptr(), skm.colors(i).len()), "{name} limb {i}");
                assert_eq!((u.as_ptr(), u.len()), (skm.uvs(i).as_ptr(), skm.uvs(i).len()), "{name} limb {i}");
            }
        }
    }
}
