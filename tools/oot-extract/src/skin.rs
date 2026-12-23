//! Epona (SKIN skeleton) -> static bind-pose mesh, emitted as a PRM v3 blob.
//!
//! OoT's `LimbType="Skin"` model is the hardest geometry format in the game:
//! unlike Link (one display list per limb), a Skin skeleton stores most of its
//! mesh as a *single* big display list whose vertices are recomputed every frame
//! from per-vertex blend weights against the limb matrices. This module bakes
//! that mesh once, in the **bind pose** (all joint rotations identity), so the
//! existing PRM v3 room renderer can draw Epona as a static model.
//!
//! ## How the OoT Skin format works (see `src/code/z_skin.c`, `z_skin_awb.c`)
//!
//! `gEponaSkel` (offset 0x9D74 in `object_horse`, bound to segment 6) is a
//! `SkeletonHeader { void** segment; u8 limbCount; }` pointing at a table of 47
//! `SkinLimb*`. Each `SkinLimb` (0x10 B) is:
//! ```c
//! Vec3s jointPos;   // translation relative to parent
//! u8 child, sibling;
//! s32 segmentType;  // 4 = ANIMATED, 11 = NORMAL, anything else = pivot-only
//! void* segment;    // SkinAnimatedLimbData* (type 4) or Gfx* (type 11)
//! ```
//!
//! `Skin_DrawImpl` builds a world matrix per limb (`gSkinLimbMatrices[]`) by
//! walking the tree depth-first composing `parent * local`, where each `local`
//! is `SetTranslateRotateZYX(jointRot, jointPos)`. In the **bind pose** every
//! `jointRot` is zero, so every local matrix is a *pure translation* by
//! `jointPos`, and the product down any chain is a pure translation by the
//! cumulative sum of `jointPos` from the root. We therefore reduce the whole
//! matrix stack to one `cum_translation[i]` per limb (see [`bind_translations`]).
//!
//! Then geometry is produced two ways:
//!
//! * **NORMAL limbs (type 11)** -- `Skin_DrawLimb` pushes `gSkinLimbMatrices[i]`
//!   and draws the limb's plain `Gfx*`. Bind-pose = translate the limb's whole
//!   DL by `cum_translation[i]`. Epona's head, hooves and horseshoes are here.
//!
//! * **ANIMATED limb (type 4)** -- `Skin_DrawAnimatedLimb` first runs
//!   `Skin_ApplyLimbModifications`, which fills a vertex buffer (segment 0x08)
//!   from a list of `SkinLimbModif` records, then draws `data->dlist` (which
//!   reads segment 8). Each modif holds N `SkinVertex` and a list of
//!   `SkinTransformation { u8 limbIndex; s16 x,y,z; u8 scale; }`. The baked
//!   model-space position for the modif's vertices is, from the C:
//!   ```text
//!     if transformCount == 1:  pos = M[t0.limb] * t0.offset            (no scale)
//!     else:                    pos = Σ_t (t.scale/100) * (M[t.limb] * t.offset)
//!   ```
//!   With bind matrices being pure translations, `M[li] * offset` is just
//!   `offset + cum_translation[li]`. (The `arg3 == 1` single-entry branch is
//!   only taken by the Phantom-Ganon horse; the normal `EnHorse`/`EnViewer`
//!   draw path passes `arg3 == 0`, so we never take it.) Epona's body, neck and
//!   saddle are this one big skinned limb (374 vertices, 134 modifs).
//!
//! We bake every `SkinVertex` into a synthetic 16-byte N64 `Vtx` (position from
//! the formula above, plus the modif's `s/t`, `normX/Y/Z`, `alpha`), lay them
//! into a buffer indexed by `SkinVertex.index`, bind it to segment 8, and walk
//! `data->dlist` with the same kind of self-contained F3DEX2 walker `skm.rs`
//! uses (the `dl.rs` `Extractor` can only walk room headers and its internals
//! are private, and the project rules forbid editing it). The DL also patches a
//! per-frame eye texture into segment 8; for the static pose we point segment 8
//! at the open-eye texture so the head's eye samples resolve.
//!
//! The output is a PRM v3 blob via [`crate::prm::write_prm`], byte-identical in
//! layout to the room extractor, so `game/src/prm.rs` + `room::render` can draw
//! Epona at a world origin with no new runtime code.
//!
//! ## Vertex-animated gallop (PRMA)
//!
//! [`extract_epona_anim`] reuses this exact pipeline to bake
//! `gEponaGallopingAnim` into a **flipbook of vertex positions**: every frame is
//! fully skinned at build time (in `f32`), so the PS1 runtime only swaps i16
//! position arrays -- no runtime skinning. The bind-pose shortcut (pure
//! translations) is generalised to full affine limb matrices: each limb's local
//! transform is `SetTranslateRotateZYX(jointRot[frame][limb], jointPos)` and the
//! world matrices are composed down the limb tree exactly as
//! `Skin_ApplyAnimTransformations` + `func_800A698C`. The static bind path is
//! just the all-rotations-zero special case of the same matrix code. The PRMA
//! also appends Epona's per-frame rider attachment point, matching
//! `EnHorse_PostDraw`'s `Skin_GetLimbPos(skin, 30, {600,-1670,0})`, so Link can
//! be seated from the same animated saddle point the N64 uses.

use std::collections::HashMap;

use crate::dl::{classify_combine, combine_prim_use, combine_uses_shade};
use crate::model::{
    Chunk, Ps1Texture, Rgba, Tri, Uv, Vtx, TRI_DOUBLE_SIDED, TRI_FLAT_COLOR,
    TRI_FLAT_SHADED, TRI_LIT, TRI_NO_SHADE,
};
use crate::n64::{be_s16, be_u16, be_u32, s8, seg_split};
use crate::rom::{Rom, Segments};
use crate::texture::{convert, TexInfo, FMT_CI};

// ── Horse SKIN asset configuration (NTSC 1.2 object offsets) ─────────────────

/// DMA file holding Epona's skeleton, meshes and textures (bound to segment 6).
pub const HORSE_DMA_FILE: &str = "object_horse";

struct SkinHorseSpec {
    label: &'static str,
    /// The cooked file's stem after `horse_` (or the whole stem for Epona): names the optional reference dump.
    name: &'static str,
    dma_file: &'static str,
    skel_header_off: usize,
    eye_tex_off: usize,
    /// The baked clips, in order. With more than one, the PRMA ends in a clip table (their frame counts).
    anims: &'static [usize],
    /// Store each lit vertex's real N64 normal (rotated into model space, as
    /// `Skin_UpdateVertices` does) in the colour bytes and tag the tris `TRI_LIT`,
    /// so the runtime relights the horse per frame from the scene's env lights
    /// (OoT's `ambient + sum(light * max(0, N.L))`) instead of a baked shade.
    lit_normals: bool,
    /// Cook the textures as a room's (bilinear prefilter, mips for tiling ones) for a horse mostly seen small, whose rivets
    /// and chain mail point sample into speckle; plain otherwise (Epona's 8..32-texel textures, seen close on the title).
    room_textures: bool,
}

const EPONA_SPEC: SkinHorseSpec = SkinHorseSpec {
    label: "Epona title",
    name: "epona",
    dma_file: HORSE_DMA_FILE,
    skel_header_off: 0x9D74,
    eye_tex_off: 0x9F80,
    // object_horse.xml: gallop, rear, idle (the title uses cue 65 at the river).
    anims: &[0x1E2C, 0x3CEC, 0x6D50],
    lit_normals: true,
    room_textures: false,
};

const ZELDA_HORSE_SPEC: SkinHorseSpec = SkinHorseSpec {
    label: "Zelda horse gallop",
    name: "horse_zelda",
    dma_file: "object_horse_zelda",
    skel_header_off: 0x6B2C,
    eye_tex_off: 0x0008,
    anims: &[0x7148],
    lit_normals: true,
    room_textures: true,
};

const GANON_HORSE_SPEC: SkinHorseSpec = SkinHorseSpec {
    label: "Ganon horse rearing and idle",
    name: "horse_ganon",
    dma_file: "object_horse_ganon",
    skel_header_off: 0x8668,
    eye_tex_off: 0xAC10,
    // `ENVIEWER_TYPE_4_HORSE_GANONDORF` (z_en_viewer.c) only ever plays `gHorseGanonRearingAnim` (its `sInitData` clip, and
    // cue 1) and `gHorseGanonIdleAnim` (cue 2 once `sTimer` runs out). The gallop belongs to type 6, which the nightmare
    // does not place.
    anims: &[0x3858, 0x4AA4],
    lit_normals: true,
    room_textures: true,
};

/// `ENVIEWER_TYPE_6_HORSE_GANONDORF` (z_en_viewer.c), the creation story's vision (the cutscene map's layer 5): Ganondorf's horse
/// plays only `gHorseGanonGallopingAnim`, looped at speed 3.
const GANON_GALLOP_SPEC: SkinHorseSpec = SkinHorseSpec {
    label: "Ganon horse gallop",
    name: "horse_ganon_gallop",
    dma_file: "object_horse_ganon",
    skel_header_off: 0x8668,
    eye_tex_off: 0xAC10,
    anims: &[0x2650],
    lit_normals: true,
    room_textures: true,
};

/// SkinLimb::segmentType discriminants (`z64skin.h`).
const SKIN_LIMB_TYPE_ANIMATED: u32 = 4;
const SKIN_LIMB_TYPE_NORMAL: u32 = 11;

/// `MODEL_SCALE` 1: keep full int16 model-space precision (the runtime applies
/// the actor's 1/100 scale via GTE), matching `skm.rs`. Epona spans ~7500 model
/// units, well inside i16.
const MODEL_SCALE: i32 = 1;

// ── Skeleton records ─────────────────────────────────────────────────────────

#[derive(Clone)]
struct SkinLimb {
    joint: [i16; 3],
    child: u8,
    sibling: u8,
    seg_type: u32,
    /// Segment pointer: `SkinAnimatedLimbData*` (type 4) or `Gfx*` (type 11).
    segment: u32,
}

const LIMB_NONE: u8 = 0xFF;

// ── Affine limb matrix (build-time float; output is always i16) ───────────────

/// A 3x4 affine transform: a 3x3 rotation/linear part `r` (row-major) plus a
/// translation column `t`. Mirrors the meaningful part of OoT's `MtxF`
/// (`xx..zz` rotation, `xw/yw/zw` translation); the bottom row is always
/// `[0 0 0 1]` here because every transform we compose is rotate-then-translate.
#[derive(Clone, Copy)]
struct Mat {
    r: [[f32; 3]; 3],
    t: [f32; 3],
}

impl Mat {
    /// Pure translation by `v` (the bind-pose / static-limb case).
    fn from_translate(v: [f32; 3]) -> Mat {
        Mat {
            r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            t: v,
        }
    }

    /// `Translate(t) * RotateZYX(rot)`, matching `SkinMatrix_SetTranslateRotateZYX`
    /// (which builds `translation * rotation`). Because translation only fills the
    /// last column, the product's linear part is exactly the ZYX rotation and its
    /// translation column is exactly `t`.
    fn from_rotate_zyx_translate(rot: [i16; 3], t: [f32; 3]) -> Mat {
        Mat {
            r: rotate_zyx(rot[0], rot[1], rot[2]),
            t,
        }
    }

    /// Matrix product `self * rhs` (compose: apply `rhs` first, then `self`).
    /// Both are affine with implicit `[0 0 0 1]` bottom row, so
    /// `r = self.r * rhs.r` and `t = self.r * rhs.t + self.t`.
    fn mul(&self, rhs: &Mat) -> Mat {
        let mut r = [[0.0f32; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                r[i][j] = self.r[i][0] * rhs.r[0][j]
                    + self.r[i][1] * rhs.r[1][j]
                    + self.r[i][2] * rhs.r[2][j];
            }
        }
        let mut t = [0.0f32; 3];
        for i in 0..3 {
            t[i] = self.r[i][0] * rhs.t[0]
                + self.r[i][1] * rhs.t[1]
                + self.r[i][2] * rhs.t[2]
                + self.t[i];
        }
        Mat { r, t }
    }

    /// Rotate an s8 N64 vertex normal by the linear part only (the C zeroes the
    /// matrix translation before `SkinMatrix_Vec3fMtxFMultXYZ` on normals), and
    /// clamp back to the s8 range. Length is preserved by a pure rotation.
    fn rotate_normal(&self, n: [i8; 3]) -> [u8; 3] {
        let v = [n[0] as f32, n[1] as f32, n[2] as f32];
        let mut out = [0u8; 3];
        for i in 0..3 {
            let r = self.r[i][0] * v[0] + self.r[i][1] * v[1] + self.r[i][2] * v[2];
            out[i] = (round_f32(r).clamp(-127, 127) as i8) as u8;
        }
        out
    }

    /// Transform a point: `t + r * p`, matching `SkinMatrix_Vec3fMtxFMultXYZ`.
    fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        [
            self.t[0] + self.r[0][0] * p[0] + self.r[0][1] * p[1] + self.r[0][2] * p[2],
            self.t[1] + self.r[1][0] * p[0] + self.r[1][1] * p[1] + self.r[1][2] * p[2],
            self.t[2] + self.r[2][0] * p[0] + self.r[2][1] * p[1] + self.r[2][2] * p[2],
        ]
    }
}

/// Binary-angle sine: OoT `Math_SinS(x) = sinf(x * pi / 0x8000)` (full turn =
/// 0x10000). Done in `f64` for accuracy, returned as `f32`.
fn sin_s(a: i16) -> f32 {
    ((a as f64) * (std::f64::consts::PI / 32768.0)).sin() as f32
}
fn cos_s(a: i16) -> f32 {
    ((a as f64) * (std::f64::consts::PI / 32768.0)).cos() as f32
}

/// 3x3 ZYX Tait-Bryan rotation, replicating `SkinMatrix_SetRotateZYX` exactly
/// (the composed Z-then-Y-then-X form the game uses, branching on zero Y/X to
/// match the source's exact float ops). The MtxF field `mf.<row><col>` maps to
/// `r[row][col]`, so `xx = r[0][0]`, `xy = r[0][1]`, ... `zz = r[2][2]`.
fn rotate_zyx(x: i16, y: i16, z: i16) -> [[f32; 3]; 3] {
    // r[row][col]; only the upper-left 3x3 of the MtxF matters here.
    let mut r = [[0.0f32; 3]; 3];

    let sin_z = sin_s(z);
    let cos_z = cos_s(z);

    // Z step: yy = cosZ, xy = -sinZ (mf.wx/wy/wz/.. are 0/1, irrelevant to 3x3).
    r[1][1] = cos_z; // yy
    r[0][1] = -sin_z; // xy

    if y != 0 {
        let sin = sin_s(y);
        let cos = cos_s(y);
        r[0][0] = cos_z * cos; // xx
        r[0][2] = cos_z * sin; // xz
        r[1][0] = sin_z * cos; // yx
        r[1][2] = sin_z * sin; // yz
        r[2][0] = -sin; // zx
        r[2][2] = cos; // zz
    } else {
        r[0][0] = cos_z; // xx
        r[1][0] = sin_z; // yx
        r[2][0] = 0.0; // zx
        r[0][2] = 0.0; // xz
        r[1][2] = 0.0; // yz
        r[2][2] = 1.0; // zz
    }

    if x != 0 {
        let sin = sin_s(x);
        let cos = cos_s(x);

        let xy = r[0][1];
        let xz = r[0][2];
        r[0][1] = (xy * cos) + (xz * sin);
        r[0][2] = (xz * cos) - (xy * sin);

        let yz = r[1][2];
        let yy = r[1][1];
        r[1][1] = (yy * cos) + (yz * sin);
        r[1][2] = (yz * cos) - (yy * sin);

        r[2][1] = r[2][2] * sin; // zy = zz * sin
        r[2][2] = r[2][2] * cos; // zz = zz * cos
    } else {
        r[2][1] = 0.0; // zy
    }

    r
}

// ── Public entry point ───────────────────────────────────────────────────────

/// Extract Epona's bind-pose mesh into a PRM v3 blob, or `None` if the horse
/// object or skeleton header can't be resolved.
pub fn extract_epona(rom: &Rom) -> Option<Vec<u8>> {
    extract_horse_bind(rom, &EPONA_SPEC)
}

fn extract_horse_bind(rom: &Rom, spec: &SkinHorseSpec) -> Option<Vec<u8>> {
    let obj = rom.file_by_name(spec.dma_file).ok()?;
    let limbs = parse_skeleton(&obj, spec.skel_header_off)?;

    // Bind pose: every joint rotation is zero, so each limb's world matrix is a
    // pure translation by the root-to-limb sum of `jointPos`.
    let mats: Vec<Mat> = bind_translations(&limbs)
        .iter()
        .map(|c| Mat::from_translate(i32x3_to_f32(*c)))
        .collect();

    let (builder, segs) = bake_pose(&obj, &limbs, &mats, spec.eye_tex_off, spec.lit_normals, false);
    let mut chunks = builder.finish();
    let textures: Vec<Ps1Texture> = builder.textures.iter().map(|t| convert(t, &segs)).collect();
    bake_flat_colors(&mut chunks, &textures);

    Some(crate::prm::write_prm(&chunks, &textures))
}

/// Average RGB of a decoded PS1 texture (indices resolved through its CLUT),
/// skipping fully-transparent texels. Used to bake Epona's texture colours into
/// her vertex colours.
fn tex_avg_rgb(t: &Ps1Texture) -> (u8, u8, u8) {
    let w = t.width as usize;
    let h = t.height as usize;
    if w == 0 || h == 0 || t.clut.is_empty() {
        return (255, 255, 255);
    }
    let (mut rs, mut gs, mut bs, mut n) = (0u32, 0u32, 0u32, 0u32);
    for py in 0..h {
        for px in 0..w {
            let idx = if t.format == 0 {
                // 4-bit indexed: two texels per byte, low nibble first.
                let byte = t.pixels[(py * w + px) / 2];
                if px & 1 == 0 {
                    (byte & 0x0F) as usize
                } else {
                    (byte >> 4) as usize
                }
            } else {
                t.pixels[py * w + px] as usize
            };
            let c = t.clut.get(idx).copied().unwrap_or(0);
            // PS1 ABGR1555: R bits 0..4, G 5..9, B 10..14, STP 15. Skip
            // fully-transparent-black CLUT entries so they don't muddy the mean.
            if c & 0x7FFF == 0 {
                continue;
            }
            rs += ((c & 0x1F) << 3) as u32;
            gs += (((c >> 5) & 0x1F) << 3) as u32;
            bs += (((c >> 10) & 0x1F) << 3) as u32;
            n += 1;
        }
    }
    if n == 0 {
        return (255, 255, 255);
    }
    ((rs / n) as u8, (gs / n) as u8, (bs / n) as u8)
}

/// Bake texture averages for the static flat fallback. A source vertex shared
/// by flat and textured faces, or by two differently coloured textures, needs
/// a separate cooked vertex for each material. A lit tri's bytes are its
/// vertices' signed normals, never a colour: they stay as they are (scaled,
/// a negative axis turned positive). The animated title horse uses
/// resident textures and does not call this fallback.
pub fn bake_flat_colors(chunks: &mut Vec<Chunk>, textures: &[Ps1Texture]) {
    let avg: Vec<(u8, u8, u8)> = textures.iter().map(tex_avg_rgb).collect();
    let mut cooked = Vec::new();
    for ch in chunks.drain(..) {
        let mut raw = SkinChunk::default();
        let mut remap: HashMap<(u8, Option<(u8, u8, u8)>), usize> = HashMap::new();
        for tri in &ch.tris {
            let tint = if tri.flags & (TRI_FLAT_COLOR | TRI_LIT) != 0 || tri.tex_id == NO_TEX {
                None
            } else {
                avg.get(tri.tex_id as usize).copied()
            };
            let mut v = [0usize; 3];
            for (slot, vi) in [tri.v0, tri.v1, tri.v2].into_iter().enumerate() {
                v[slot] = *remap.entry((vi, tint)).or_insert_with(|| {
                    let source = vi as usize;
                    let mut c = ch.colors[source];
                    if let Some((r, g, b)) = tint {
                        c.r = ((c.r as u32 * r as u32) / 255) as u8;
                        c.g = ((c.g as u32 * g as u32) / 255) as u8;
                        c.b = ((c.b as u32 * b as u32) / 255) as u8;
                    }
                    let index = raw.verts.len();
                    raw.verts.push(ch.verts[source]);
                    raw.colors.push(c);
                    raw.uvs.push(ch.uvs[source]);
                    index
                });
            }
            raw.tris.push(SkinTri { v, tex_id: tri.tex_id, flags: tri.flags, prim: tri.prim });
        }
        split_into_chunks(raw, &mut cooked, None);
    }
    *chunks = cooked;
}

/// Build the whole Epona mesh for one pose (one set of per-limb world matrices),
/// returning the populated [`MeshBuilder`] and the [`Segments`] map (kept so the
/// caller can convert the accumulated textures). This is the single bake path
/// shared by the static bind pose and every animation frame; only `mats`
/// differs between them, so the chunk count / vertex order / triangles /
/// textures are identical pose-to-pose -- exactly what the PRMA flipbook needs.
fn bake_pose(
    obj: &[u8],
    limbs: &[SkinLimb],
    mats: &[Mat],
    eye_tex_off: usize,
    lit_normals: bool,
    trace: bool,
) -> (MeshBuilder, Segments) {
    // Segment map. 6 = object (geometry + textures). 8 is reused: the body uses
    // it for the synthetic skinned-vertex buffer; the head uses it for the eye
    // texture. We rebind it per pass below.
    let mut segs = Segments::new();
    segs.set(6, obj.to_vec());

    let mut builder = MeshBuilder::new();

    // ── ANIMATED limbs (the skinned body) ──
    for (i, limb) in limbs.iter().enumerate() {
        if limb.seg_type == SKIN_LIMB_TYPE_ANIMATED && limb.segment != 0 {
            bake_animated_limb(obj, &mut segs, mats, limb, &mut builder, i, lit_normals, trace);
        }
    }

    // ── NORMAL limbs (head, hooves, horseshoes) ──
    // Bind segment 8 to the open-eye texture region so the head's per-frame eye
    // `SETTIMG 0x08000000` resolves; a CI8 texture only reads forward from the
    // base, so an 0x08000000-relative slice of the object starting at the eye
    // image is exactly right.
    if obj.len() > eye_tex_off {
        segs.set(8, obj[eye_tex_off..].to_vec());
    }
    for (i, limb) in limbs.iter().enumerate() {
        if limb.seg_type == SKIN_LIMB_TYPE_NORMAL && limb.segment != 0 {
            bake_normal_limb(&segs, mats, limb, &mut builder, i, lit_normals, trace);
        }
    }

    (builder, segs)
}

#[inline]
fn i32x3_to_f32(v: [i32; 3]) -> [f32; 3] {
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

/// Bake `gEponaGallopingAnim` into a **PRMA** vertex-position flipbook: all
/// per-frame skinning is done here (float), so the PS1 runtime only swaps i16
/// position arrays. Returns `None` if the horse object, skeleton or animation
/// can't be resolved.
///
/// ## PRMA container (little-endian, 4-aligned)
/// ```text
///   Header 16 B: magic "PRMA"(4) frame_count(u16) total_verts(u16)
///                base_len(u32) rider_pos_off(u32 = 0 if absent)
///   Base PRM v3: base_len bytes -- a normal PRM v3 blob (mesh: chunks, colours,
///                UVs, tris, textures) whose positions are animation frame 0,
///                padded to a multiple of 4. `base_len` is that padded length,
///                so the anim blocks begin at exactly `16 + base_len`.
///   Anim positions: frame_count blocks, each total_verts * 8 bytes. Each vertex
///                is Pos { x:i16, y:i16, z:i16, pad:i16 }, in the SAME order the
///                base PRM lists vertices iterating chunks in order (chunk 0's
///                verts, then chunk 1's, ...). So total_verts == Σ chunk verts.
///   Rider anchors: optional frame_count * Pos at rider_pos_off. Each Pos is the
///                model-space rider attachment point from EnHorse_PostDraw
///                (limb 30 + {600,-1670,0}), before actor scale/yaw.
///   Clip table:  only with more than one clip: u16 clip count, then each clip's
///                u16 frame count (the frames above are the clips back to back),
///                padded to 4.
/// ```
/// The runtime renders frame `f` using the base PRM's chunks/UVs/colours/tris/
/// textures but the positions from anim block `f`, mapping chunk `c`'s verts to
/// the running vertex offset within the block. Because every frame is baked
/// through the same [`bake_pose`] pipeline, the chunking and vertex order are
/// identical frame-to-frame; only positions differ.
pub fn extract_epona_anim(rom: &Rom) -> Option<Vec<u8>> {
    extract_horse_anim(rom, &EPONA_SPEC)
}

fn extract_horse_anim(rom: &Rom, spec: &SkinHorseSpec) -> Option<Vec<u8>> {
    let obj = rom.file_by_name(spec.dma_file).ok()?;
    let limbs = parse_skeleton(&obj, spec.skel_header_off)?;
    let mut clips = Vec::with_capacity(spec.anims.len());
    for &off in spec.anims {
        let anim = parse_anim(&obj, off)?;
        if anim.frame_count <= 1 {
            eprintln!(
                "skin: {} clip 0x{off:X} has frame_count {} (need > 1)",
                spec.label, anim.frame_count
            );
            return None;
        }
        clips.push(anim);
    }
    let frame_count: i32 = clips.iter().map(|a| a.frame_count).sum();
    // jointTable has limbCount + 1 entries (root translation + per-limb rot).
    let joint_count = limbs.len() + 1;

    // Build every frame's chunk list. Frame 0 is the base PRM; all frames share
    // identical chunking/vertex order (only positions differ).
    let mut per_frame_chunks: Vec<Vec<Chunk>> = Vec::with_capacity(frame_count as usize);
    let mut rider_anchors: Vec<[i16; 3]> = Vec::with_capacity(frame_count as usize);
    let mut base_textures: Vec<Ps1Texture> = Vec::new();
    for (anim, f) in clips.iter().flat_map(|a| (0..a.frame_count).map(move |f| (a, f))) {
        let joint_table = get_frame_data(&obj, anim, f, joint_count);
        let mats = pose_limb_matrices(&limbs, &joint_table);
        rider_anchors.push(rider_anchor(&mats));
        let (builder, segs) = bake_pose(&obj, &limbs, &mats, spec.eye_tex_off, spec.lit_normals, false);
        let chunks = builder.finish();
        if per_frame_chunks.is_empty() {
            base_textures = builder.textures.iter().map(|t| convert(t, &segs)).collect();
        }
        per_frame_chunks.push(chunks);
    }

    // Sanity: identical chunk/vertex layout across frames (the flipbook contract).
    let total_verts: usize = per_frame_chunks[0].iter().map(|c| c.verts.len()).sum();
    for (f, chunks) in per_frame_chunks.iter().enumerate() {
        let nv: usize = chunks.iter().map(|c| c.verts.len()).sum();
        let nc = chunks.len();
        if nc != per_frame_chunks[0].len() || nv != total_verts {
            eprintln!(
                "skin: {} frame {f} layout drift ({nc} chunks / {nv} verts vs \
                 {} / {total_verts}); PRMA requires identical layout per frame",
                spec.label,
                per_frame_chunks[0].len()
            );
            return None;
        }
    }
    if total_verts > u16::MAX as usize || frame_count > u16::MAX as i32 {
        eprintln!(
            "skin: {} PRMA counts overflow u16 (verts {total_verts}, frames {frame_count})",
            spec.label
        );
        return None;
    }

    // Base PRM v3 from frame 0. Pad to a multiple of 4 so the frame blocks (and
    // their i16 `Pos`es) stay 4-aligned, and record the *padded* length as
    // `base_len` so the anim blocks begin at exactly `16 + base_len` -- which is
    // where the runtime reader (`PrmAnim::new`) looks. `write_prm` already emits
    // a 4-aligned blob for this asset (base_len = 26420), so the pad is a no-op
    // here, but recording the padded length keeps the container correct for any
    // future base mesh whose raw length is not a multiple of 4. The trailing
    // zero pad is harmless to `Prm::new`, which ignores bytes past its tables.
    // NOTE: do NOT bake the texture-average into the vertex colours here. The
    // title now uploads Epona's textures (vram::upload_title_actors) and renders
    // her TEXTURED, where the GPU already does texel * shade. Baking the texture
    // average in too double-applied it -- her brown hide came out dark red. The
    // vertex colours stay the SKIN lit shade, which modulates the texture as the
    // N64 does. (The flat-fallback the bake served is dead on the title.)
    let base_chunks: Vec<Chunk> = per_frame_chunks[0].iter().map(clone_chunk).collect();
    let mut base = crate::prm::write_prm(&base_chunks, &base_textures);
    while base.len() % 4 != 0 {
        base.push(0);
    }
    let base_len = base.len() as u32;

    // ── Assemble PRMA ──
    let frame_bytes = frame_count as usize * total_verts * 8;
    let rider_pos_off = (16 + base.len() + frame_bytes) as u32;
    let mut out: Vec<u8> = Vec::with_capacity(rider_pos_off as usize + frame_count as usize * 8);
    out.extend_from_slice(b"PRMA");
    out.extend_from_slice(&(frame_count as u16).to_le_bytes());
    out.extend_from_slice(&(total_verts as u16).to_le_bytes());
    out.extend_from_slice(&base_len.to_le_bytes());
    out.extend_from_slice(&rider_pos_off.to_le_bytes());
    out.extend_from_slice(&base);

    // Per-frame position blocks, in chunk-vertex order.
    for chunks in &per_frame_chunks {
        for c in chunks {
            for v in &c.verts {
                out.extend_from_slice(&v.x.to_le_bytes());
                out.extend_from_slice(&v.y.to_le_bytes());
                out.extend_from_slice(&v.z.to_le_bytes());
                out.extend_from_slice(&0i16.to_le_bytes()); // pad
            }
        }
    }
    for p in &rider_anchors {
        out.extend_from_slice(&p[0].to_le_bytes());
        out.extend_from_slice(&p[1].to_le_bytes());
        out.extend_from_slice(&p[2].to_le_bytes());
        out.extend_from_slice(&0i16.to_le_bytes()); // pad
    }
    // Clip table: u16 count, then each clip's frame count, padded to 4. Only when there is more than one clip, so
    // the single-clip horses stay byte-identical.
    if clips.len() > 1 {
        out.extend_from_slice(&(clips.len() as u16).to_le_bytes());
        for a in &clips {
            out.extend_from_slice(&(a.frame_count as u16).to_le_bytes());
        }
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }

    Some(out)
}

/// Zelda's nightmare horse as a skinned skeleton (PRMK): see [`extract_horse_skinned`].
pub fn extract_zelda_horse_skin(rom: &Rom) -> Option<Vec<u8>> {
    extract_horse_skinned(rom, &ZELDA_HORSE_SPEC)
}

/// Ganondorf's nightmare horse as a skinned skeleton (PRMK): see [`extract_horse_skinned`].
pub fn extract_ganon_horse_skin(rom: &Rom) -> Option<Vec<u8>> {
    extract_horse_skinned(rom, &GANON_HORSE_SPEC)
}

/// The creation story's galloping Ganon horse ([`GANON_GALLOP_SPEC`]).
pub fn extract_ganon_gallop_skin(rom: &Rom) -> Option<Vec<u8>> {
    extract_horse_skinned(rom, &GANON_GALLOP_SPEC)
}

/// Epona's title gallop as a skinned skeleton (PRMK): see [`extract_horse_skinned`]. The rider's seat
/// (`Skin_GetLimbPos(skin, 30, {600, -1670, 0})`, `EnHorse_PostDraw`) is posed at runtime from limb 30.
pub fn extract_epona_skin(rom: &Rom) -> Option<Vec<u8>> {
    extract_horse_skinned(rom, &EPONA_SPEC)
}

/// Words of runtime workspace a PRMK needs (`game/src/prm.rs` `PrmSkin::workspace_words` lays it out the same way): per limb
/// a world translation (3 words) and rotation (18 bytes), the joint table, per modif a weighted sum (3 words) and a position,
/// and one position and one normal (colour word) per skinned vertex.
fn skin_workspace_words(limbs: usize, sources: usize, skinned_verts: usize) -> usize {
    limbs * 3 + (limbs * 18).div_ceil(4) + ((limbs + 1) * 6).div_ceil(4) + sources * 5 + skinned_verts * 3
}

/// A SKIN horse as the original keeps it, for runtime skinning: the mesh, the skeleton, the animations as joint rotations
/// (`SkelAnime_GetFrameData`'s tables, as the object stores them) and the skin's modifs (`Skin_ApplyLimbModifications`).
/// Every frame is posed and skinned at runtime instead of baked into a vertex flipbook.
///
/// Rigid limbs (`SKIN_LIMB_TYPE_NORMAL`: head, legs, hooves) keep their vertices in the limb's own space and are drawn under
/// the limb's matrix (`Skin_DrawLimb`); the skinned body's vertices each name the modif whose weighted transformations place
/// them. The mesh, its chunking and vertex order are the flipbook's (same bake), and before writing, every frame of every
/// clip is rebuilt from these tables and checked against the flipbook bake vertex for vertex.
///
/// ```text
///   Header 20 B   "PRMK", limb count u8, clip count u8, skinned vertex count u16, base_len u32,
///                 modif count u16, transformation count u16, chunk count u16, workspace words u16
///   Base PRM v3   base_len bytes (4-padded): rigid chunks in limb space, skinned chunks posed as clip 0 frame 0; a lit
///                 vertex's colour bytes are its normal in its limb's space (rigid) or its modif's first limb's (skinned)
///   Limbs         limb count * 8 B: joint position i16 x3, parent u8 (0xFF for the root), pad
///   Chunk limbs   chunk count u8: the limb a rigid chunk is drawn under, 0xFF for a skinned chunk (pad 4)
///   Limb starts   (limb count + 1) u16: first transformation of each limb, then the end (pad 4)
///   Transforms    transformation count * 8 B, limb by limb: offset i16 x3, modif u8, weight u8 (percent; 100 for a
///                 modif's only transformation)
///   Vertex map    skinned vertex count u16 (pad 4): the modif of each skinned-chunk vertex (chunk order), 0xFFFF keeps
///                 the base position
///   Normal starts (limb count + 1) u16 (pad 4): first entry of each limb's run in the normal list, then the end
///   Normal list   u16 each (pad 4), limb by limb: the skinned vertices whose normal that limb turns
///   Clips         per clip: frame count u16, static index max u16, frame data words u16, reach u16 (the farthest a
///                 vertex gets from the model's origin over the clip), then
///                 (limb count + 1) * 3 u16 joint indices (pad 4), frame data i16 (pad 4)
/// ```
fn extract_horse_skinned(rom: &Rom, spec: &SkinHorseSpec) -> Option<Vec<u8>> {
    let obj = rom.file_by_name(spec.dma_file).ok()?;
    let limbs = parse_skeleton(&obj, spec.skel_header_off)?;
    let n = limbs.len();
    let clips: Vec<AnimHeader> = spec.anims.iter().map(|&off| parse_anim(&obj, off)).collect::<Option<_>>()?;
    if n == 0 || n > 64 || clips.is_empty() {
        eprintln!("skin: {} has {n} limbs, {} clips", spec.label, clips.len());
        return None;
    }

    // Parents from the child/sibling tree; the runtime poses limbs in index order, so every parent must come first.
    let mut parent = vec![LIMB_NONE; n];
    let mut seen = vec![false; n];
    let mut stack = vec![(0usize, LIMB_NONE)];
    while let Some((i, p)) = stack.pop() {
        if i >= n || seen[i] {
            continue;
        }
        seen[i] = true;
        parent[i] = p;
        if limbs[i].sibling != LIMB_NONE {
            stack.push((limbs[i].sibling as usize, p));
        }
        if limbs[i].child != LIMB_NONE {
            stack.push((limbs[i].child as usize, i as u8));
        }
    }
    if (1..n).any(|i| !seen[i] || parent[i] == LIMB_NONE || parent[i] as usize >= i) {
        eprintln!("skin: {} limb tree is not parent-first", spec.label);
        return None;
    }

    // The traced bake of clip 0 frame 0: the base mesh and every vertex's source.
    let joint_count = n + 1;
    let mats0 = pose_limb_matrices(&limbs, &get_frame_data(&obj, &clips[0], 0, joint_count));
    let (builder, segs) = bake_pose(&obj, &limbs, &mats0, spec.eye_tex_off, spec.lit_normals, true);
    let chunks = builder.finish();
    // With `room_textures`, cooked as a room's textures are (`Extractor::decode_textures`): the bilinear prefilter and mip
    // levels for tiling ones, so a horse seen small draws an averaged level instead of point sampling into speckle.
    let opts = crate::texture::CookOpts { tint: None, mips: true, prefilter: true, dither: 0.0 };
    let textures: Vec<Ps1Texture> = builder
        .textures
        .iter()
        .map(|t| if spec.room_textures { crate::texture::cook(t, &segs, &opts) } else { convert(t, &segs) })
        .collect();
    if builder.srcs.len() != chunks.len() {
        eprintln!("skin: {} traced {} source lists for {} chunks", spec.label, builder.srcs.len(), chunks.len());
        return None;
    }
    let mut chunk_limb = Vec::with_capacity(chunks.len());
    let mut vmap: Vec<u16> = Vec::new();
    for src in &builder.srcs {
        let rigid = src.first().copied().filter(|&t| t & SRC_RIGID != 0);
        match rigid {
            Some(tag) if src.iter().all(|&t| t == tag) => chunk_limb.push((tag & 0xFF) as u8),
            _ => {
                if src.iter().any(|&t| t & SRC_RIGID != 0) {
                    eprintln!("skin: {} mixes rigid and skinned vertices in one chunk", spec.label);
                    return None;
                }
                chunk_limb.push(LIMB_NONE);
                vmap.extend(src.iter().map(|&t| if t == SRC_CONST { 0xFFFF } else { t as u16 }));
            }
        }
    }
    let modifs = &builder.modifs;
    let transforms: usize = modifs.iter().map(|m| m.len()).sum();

    // Normals (`Skin_UpdateVertices`, and the RSP's own transform of a rigid limb's normals): every vertex a lit triangle reads
    // holds its own normal in the space of one limb, the rigid chunk's limb or the first transformation's limb of a skinned
    // vertex's modif; the runtime turns it by that limb's matrix each frame. A vertex that a lit triangle reads as a normal and
    // another triangle reads as a colour could not hold both.
    let mut nlimb: Vec<Vec<Option<u8>>> = Vec::with_capacity(chunks.len());
    let mut nlit: Vec<Vec<bool>> = Vec::with_capacity(chunks.len());
    for (c, src) in chunks.iter().zip(&builder.srcs) {
        let mut use_ = vec![0u8; c.verts.len()];
        for t in &c.tris {
            let flat = t.flags & TRI_FLAT_COLOR != 0;
            let reads = if t.flags & TRI_LIT != 0 {
                1
            } else if (flat && t.flags & TRI_FLAT_SHADED != 0) || (!flat && t.flags & TRI_NO_SHADE == 0) {
                2
            } else {
                0
            };
            for v in [t.v0, t.v1, t.v2] {
                use_[v as usize] |= reads;
            }
        }
        if use_.iter().any(|&u| u == 3) {
            eprintln!("skin: {} has a vertex read both as a normal and as a colour", spec.label);
            return None;
        }
        nlit.push(use_.iter().map(|&u| u == 1).collect());
        nlimb.push(use_.iter().zip(src).map(|(&u, &t)| {
            if u != 1 || t == SRC_CONST {
                None
            } else if t & SRC_RIGID != 0 {
                Some((t & 0xFF) as u8)
            } else {
                modifs.get(t as usize).and_then(|m| m.first()).map(|x| x.limb)
            }
        }).collect());
    }
    let unit = Mat::from_translate([0.0, 0.0, 0.0]);
    let raw_normal = |c: &Rgba| [c.r as i8, c.g as i8, c.b as i8];
    // With OOT_SKIN_REF_DIR set, every frame's baked normals (and which vertices are lit) go to `<dir>/<name>.nrm` for the
    // host test of the runtime's normals (`tools/player-check` skin_tests): "NRMR", frames u16, vertices u16, then per frame
    // and vertex (chunk order) the normal's three bytes and 1 for a lit vertex.
    let ref_dir = std::env::var_os("OOT_SKIN_REF_DIR");
    let mut nref: Vec<u8> = Vec::new();
    if modifs.len() >= 0xFFFF || transforms > 0xFFFF || vmap.len() > 0xFFFF {
        eprintln!("skin: {} counts overflow u16", spec.label);
        return None;
    }

    // Every frame rebuilt from the tables must be the flipbook's bake, vertex for vertex.
    // Each clip's reach: the farthest any vertex gets from the model's origin over its frames (the draw's whole-actor cull).
    let mut worst = 0i32;
    let mut reach = vec![0u16; clips.len()];
    for (anim, reach) in clips.iter().zip(reach.iter_mut()) {
        for f in 0..anim.frame_count {
            let mats = pose_limb_matrices(&limbs, &get_frame_data(&obj, anim, f, joint_count));
            let (fb, _) = bake_pose(&obj, &limbs, &mats, spec.eye_tex_off, spec.lit_normals, false);
            let want = fb.finish();
            if want.len() != chunks.len() {
                eprintln!("skin: {} frame {f} has {} chunks, the traced bake {}", spec.label, want.len(), chunks.len());
                return None;
            }
            for ((w, c), src) in want.iter().zip(&chunks).zip(&builder.srcs) {
                if w.verts.len() != c.verts.len() {
                    eprintln!("skin: {} frame {f}: chunk vertex counts differ", spec.label);
                    return None;
                }
                for ((wv, cv), &t) in w.verts.iter().zip(&c.verts).zip(src) {
                    let got: [i32; 3] = if t & SRC_RIGID != 0 {
                        let m = mats[(t & 0xFF) as usize];
                        let p = m.apply([cv.x as f32, cv.y as f32, cv.z as f32]);
                        [round_f32(p[0]), round_f32(p[1]), round_f32(p[2])]
                    } else if t == SRC_CONST {
                        [cv.x as i32, cv.y as i32, cv.z as i32]
                    } else {
                        modif_point(&modifs[t as usize], &mats)
                    };
                    for (g, w) in got.iter().zip([wv.x as i32, wv.y as i32, wv.z as i32]) {
                        worst = worst.max((g - w).abs());
                    }
                    let d2: f64 = got.iter().map(|&g| (g as f64) * (g as f64)).sum();
                    *reach = (*reach).max(d2.sqrt().ceil().min(u16::MAX as f64) as u16);
                }
            }
            // The frame's normals from the tables (each raw normal turned by its limb's matrix) must be the bake's.
            for (((w, c), nl), lits) in want.iter().zip(&chunks).zip(&nlimb).zip(&nlit) {
                for (((wc, cc), l), &lit) in w.colors.iter().zip(&c.colors).zip(nl).zip(lits) {
                    if ref_dir.is_some() {
                        nref.extend_from_slice(&[wc.r, wc.g, wc.b, lit as u8]);
                    }
                    let got = match l {
                        Some(l) => mats.get(*l as usize).unwrap_or(&unit).rotate_normal(raw_normal(cc)),
                        None if lit => [cc.r, cc.g, cc.b],
                        None => continue,
                    };
                    if got != [wc.r, wc.g, wc.b] {
                        eprintln!("skin: {} frame {f}: a normal from the tables differs from the bake", spec.label);
                        return None;
                    }
                }
            }
        }
    }
    if worst != 0 {
        eprintln!("skin: {} skinned frames differ from the flipbook bake by up to {worst} units", spec.label);
        return None;
    }

    let mut base = crate::prm::write_prm(&chunks, &textures);
    while base.len() % 4 != 0 {
        base.push(0);
    }
    let pad4 = |out: &mut Vec<u8>| {
        while out.len() % 4 != 0 {
            out.push(0);
        }
    };
    let mut out = Vec::new();
    out.extend_from_slice(b"PRMK");
    out.push(n as u8);
    out.push(clips.len() as u8);
    out.extend_from_slice(&(vmap.len() as u16).to_le_bytes());
    out.extend_from_slice(&(base.len() as u32).to_le_bytes());
    out.extend_from_slice(&(modifs.len() as u16).to_le_bytes());
    out.extend_from_slice(&(transforms as u16).to_le_bytes());
    out.extend_from_slice(&(chunks.len() as u16).to_le_bytes());
    let ws = skin_workspace_words(n, modifs.len(), vmap.len());
    out.extend_from_slice(&u16::try_from(ws).ok()?.to_le_bytes());
    out.extend_from_slice(&base);
    for (l, &p) in limbs.iter().zip(&parent) {
        for v in l.joint {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.push(p);
        out.push(0);
    }
    out.extend_from_slice(&chunk_limb);
    pad4(&mut out);
    // The transformations limb by limb (one rotation load a limb at runtime), each naming its modif and weight; a modif's
    // only transformation weighs 100, which places it exactly as the original's unweighted path does.
    if modifs.len() > 0xFF {
        eprintln!("skin: {} has more than 255 modifs", spec.label);
        return None;
    }
    let mut first = 0u16;
    for l in 0..n {
        out.extend_from_slice(&first.to_le_bytes());
        first += modifs.iter().flatten().filter(|x| x.limb as usize == l).count() as u16;
    }
    out.extend_from_slice(&first.to_le_bytes());
    if first as usize != transforms {
        eprintln!("skin: {} transformation names a limb past the skeleton", spec.label);
        return None;
    }
    pad4(&mut out);
    for l in 0..n {
        for (m, xfs) in modifs.iter().enumerate() {
            for xf in xfs.iter().filter(|x| x.limb as usize == l) {
                for v in xf.off {
                    out.extend_from_slice(&v.to_le_bytes());
                }
                out.push(m as u8);
                out.push(if xfs.len() == 1 { 100 } else { xf.scale });
            }
        }
    }
    for v in &vmap {
        out.extend_from_slice(&v.to_le_bytes());
    }
    pad4(&mut out);
    // The skinned vertices whose normal turns with a limb, limb by limb (one rotation load a limb at runtime): starts, then
    // the vertices (skinned-vertex numbers, chunk order).
    let mut groups: Vec<Vec<u16>> = vec![Vec::new(); n];
    let mut sv = 0u16;
    for (nl, &cl) in nlimb.iter().zip(&chunk_limb) {
        if cl != LIMB_NONE {
            continue;
        }
        for l in nl {
            if let Some(l) = l {
                groups.get_mut(*l as usize)?.push(sv);
            }
            sv += 1;
        }
    }
    let mut first_n = 0u16;
    for g in &groups {
        out.extend_from_slice(&first_n.to_le_bytes());
        first_n += g.len() as u16;
    }
    out.extend_from_slice(&first_n.to_le_bytes());
    pad4(&mut out);
    for v in groups.iter().flatten() {
        out.extend_from_slice(&v.to_le_bytes());
    }
    pad4(&mut out);
    for (anim, &reach) in clips.iter().zip(&reach) {
        let mut idx = Vec::with_capacity(joint_count * 3);
        let mut words = 0usize;
        for j in 0..joint_count * 3 {
            let i = be_u16(&obj, anim.joint_indices + j * 2) as usize;
            idx.push(i as u16);
            words = words.max(if i < anim.static_index_max as usize { i + 1 } else { i + anim.frame_count as usize });
        }
        if anim.frame_data + words * 2 > obj.len() || words > 0xFFFF {
            eprintln!("skin: {} clip frame data out of range", spec.label);
            return None;
        }
        out.extend_from_slice(&(anim.frame_count as u16).to_le_bytes());
        out.extend_from_slice(&anim.static_index_max.to_le_bytes());
        out.extend_from_slice(&(words as u16).to_le_bytes());
        out.extend_from_slice(&reach.to_le_bytes());
        for i in idx {
            out.extend_from_slice(&i.to_le_bytes());
        }
        pad4(&mut out);
        for w in 0..words {
            out.extend_from_slice(&be_s16(&obj, anim.frame_data + w * 2).to_le_bytes());
        }
        pad4(&mut out);
    }
    if let Some(dir) = ref_dir {
        let frames: i32 = clips.iter().map(|a| a.frame_count).sum();
        let verts: usize = chunks.iter().map(|c| c.verts.len()).sum();
        let mut file = b"NRMR".to_vec();
        file.extend_from_slice(&(frames as u16).to_le_bytes());
        file.extend_from_slice(&(verts as u16).to_le_bytes());
        file.extend_from_slice(&nref);
        let path = std::path::Path::new(&dir).join(format!("{}.nrm", spec.name));
        if let Err(e) = std::fs::write(&path, file) {
            eprintln!("skin: {}: {}: {e}", spec.label, path.display());
        }
    }
    eprintln!(
        "skin: {}: {n} limbs, {} chunks ({} rigid), {} modifs, {transforms} transformations, {} skinned vertices, {} lit normals \
         turned by their limbs, {} clips ({} frames) match the flipbook bake exactly, positions and normals",
        spec.label,
        chunks.len(),
        chunk_limb.iter().filter(|&&l| l != LIMB_NONE).count(),
        modifs.len(),
        vmap.len(),
        first_n,
        clips.len(),
        clips.iter().map(|a| a.frame_count).sum::<i32>()
    );
    Some(out)
}

/// A modif's position from its traced transformations under `mats` (`modif_position` from the records instead of the object).
fn modif_point(xfs: &[SkinXf], mats: &[Mat]) -> [i32; 3] {
    let ident = Mat::from_translate([0.0, 0.0, 0.0]);
    let at = |x: &SkinXf| mats.get(x.limb as usize).unwrap_or(&ident).apply([x.off[0] as f32, x.off[1] as f32, x.off[2] as f32]);
    let p = if xfs.len() == 1 {
        at(&xfs[0])
    } else {
        let mut acc = [0.0f64; 3];
        for x in xfs {
            let w = (x.scale as f32 * 0.01) as f64;
            let q = at(x);
            for a in 0..3 {
                acc[a] += q[a] as f64 * w;
            }
        }
        [acc[0] as f32, acc[1] as f32, acc[2] as f32]
    };
    [round_f32(p[0]), round_f32(p[1]), round_f32(p[2])]
}

fn rider_anchor(mats: &[Mat]) -> [i16; 3] {
    let p = mats
        .get(RIDER_LIMB)
        .map(|m| m.apply(RIDER_OFFSET))
        .unwrap_or(RIDER_OFFSET);
    let clamp =
        |v: f32| (round_f32(v) / MODEL_SCALE).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    [clamp(p[0]), clamp(p[1]), clamp(p[2])]
}

// ── Skeleton parse + bind-pose matrix reduction ──────────────────────────────

/// Read the `SkeletonHeader` and its `SkinLimb` table (pointers are segment-6
/// addresses resolved straight against the object bytes).
fn parse_skeleton(obj: &[u8], skel_header_off: usize) -> Option<Vec<SkinLimb>> {
    if obj.len() < skel_header_off + 8 {
        eprintln!(
            "skin: object too small for SkeletonHeader @ {:#x}",
            skel_header_off
        );
        return None;
    }
    let table_ptr = be_u32(obj, skel_header_off);
    let limb_count = obj[skel_header_off + 4] as usize;
    let table = resolve_seg6(obj, table_ptr).or_else(|| {
        eprintln!("skin: cannot resolve limb table ptr {:#010x}", table_ptr);
        None
    })?;

    let mut limbs = Vec::with_capacity(limb_count);
    for i in 0..limb_count {
        let p = be_u32(obj, table + i * 4);
        let lo = match resolve_seg6(obj, p) {
            Some(o) if o + 16 <= obj.len() => o,
            _ => {
                limbs.push(SkinLimb {
                    joint: [0; 3],
                    child: LIMB_NONE,
                    sibling: LIMB_NONE,
                    seg_type: 0,
                    segment: 0,
                });
                continue;
            }
        };
        limbs.push(SkinLimb {
            joint: [be_s16(obj, lo), be_s16(obj, lo + 2), be_s16(obj, lo + 4)],
            child: obj[lo + 6],
            sibling: obj[lo + 7],
            seg_type: be_u32(obj, lo + 8),
            segment: be_u32(obj, lo + 12),
        });
    }
    Some(limbs)
}

/// Reduce the bind-pose matrix tree to one cumulative model-space translation
/// per limb. Mirrors `Skin_ApplyAnimTransformations` + `func_800A698C` with all
/// joint rotations zero: each limb's world matrix is a pure translation by the
/// root-to-limb sum of `jointPos`.
fn bind_translations(limbs: &[SkinLimb]) -> Vec<[i32; 3]> {
    let mut cum = vec![[0i32; 3]; limbs.len()];
    // Depth-first, sibling chains share the parent (matches the recursion in
    // `func_800A698C`: child gets `limbIndex` as parent, sibling keeps it).
    let mut stack: Vec<(u8, [i32; 3])> = vec![(0, [0, 0, 0])];
    let mut seen = vec![false; limbs.len()];
    while let Some((idx, parent_t)) = stack.pop() {
        let i = idx as usize;
        if i >= limbs.len() || seen[i] {
            continue;
        }
        seen[i] = true;
        let limb = &limbs[i];
        let t = [
            parent_t[0] + limb.joint[0] as i32,
            parent_t[1] + limb.joint[1] as i32,
            parent_t[2] + limb.joint[2] as i32,
        ];
        cum[i] = t;
        // Sibling shares this limb's parent translation; child is relative to t.
        if limb.sibling != LIMB_NONE {
            stack.push((limb.sibling, parent_t));
        }
        if limb.child != LIMB_NONE {
            stack.push((limb.child, t));
        }
    }
    cum
}

/// Build per-limb **world** matrices for one animation pose, replicating
/// `Skin_ApplyAnimTransformations` + `func_800A698C` (the body actor's
/// `setTranslation` path, ignoring the FHG `turnRot` special case).
///
/// `joint_table` has `limbs.len() + 1` `Vec3s` entries (as
/// `SkelAnime_InitSkin` allocates `limbCount + 1`): entry 0 is the root model
/// translation, entry `i + 1` is limb `i`'s ZYX rotation. Each limb's *local*
/// matrix is `SetTranslateRotateZYX(rot, jointPos)` (limb 0 uses the root
/// translation as its `jointPos`); world matrices are the parent product down
/// the tree. We do not apply the actor's `skin->mtx` (scale/world placement) --
/// the runtime applies the actor scale, exactly as the static bake leaves model
/// space untouched.
fn pose_limb_matrices(limbs: &[SkinLimb], joint_table: &[[i16; 3]]) -> Vec<Mat> {
    let n = limbs.len();
    let jt = |i: usize| joint_table.get(i).copied().unwrap_or([0, 0, 0]);

    // Local matrices (rotate then translate), indexed by limb.
    let mut local = vec![Mat::from_translate([0.0, 0.0, 0.0]); n];
    if n > 0 {
        // Limb 0: rotation = jointTable[1], translation = jointTable[0] (root).
        local[0] = Mat::from_rotate_zyx_translate(jt(1), i16x3_to_f32(jt(0)));
    }
    for i in 1..n {
        let rot = jt(i + 1);
        let t = i16x3_to_f32(limbs[i].joint);
        local[i] = Mat::from_rotate_zyx_translate(rot, t);
    }

    // Compose world = parent_world * local, depth-first. Same tree walk as
    // `bind_translations`: child inherits this limb as parent, sibling inherits
    // this limb's parent.
    let mut world = vec![Mat::from_translate([0.0, 0.0, 0.0]); n];
    let ident = Mat::from_translate([0.0, 0.0, 0.0]);
    let mut stack: Vec<(u8, Mat)> = vec![(0, ident)];
    let mut seen = vec![false; n];
    while let Some((idx, parent_w)) = stack.pop() {
        let i = idx as usize;
        if i >= n || seen[i] {
            continue;
        }
        seen[i] = true;
        let w = parent_w.mul(&local[i]);
        world[i] = w;
        let limb = &limbs[i];
        if limb.sibling != LIMB_NONE {
            stack.push((limb.sibling, parent_w));
        }
        if limb.child != LIMB_NONE {
            stack.push((limb.child, w));
        }
    }
    world
}

#[inline]
fn i16x3_to_f32(v: [i16; 3]) -> [f32; 3] {
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

// ── Animation header parse + per-frame joint table ───────────────────────────

/// `EnHorse_PostDraw`: saddle/rider attachment is limb 30 plus this model-space
/// offset, before actor scale/yaw are applied.
const RIDER_LIMB: usize = 30;
const RIDER_OFFSET: [f32; 3] = [600.0, -1670.0, 0.0];

/// A parsed OoT `AnimationHeader` with its two segment-6 tables resolved to file
/// offsets. Layout (`include/animation.h`):
/// `s16 frameCount; s16 pad; s16* frameData; JointIndex* jointIndices; u16 staticIndexMax`.
struct AnimHeader {
    frame_count: i32,
    /// File offset of the `s16` frame-data table.
    frame_data: usize,
    /// File offset of the `JointIndex[]` (u16 x,y,z per joint) table.
    joint_indices: usize,
    static_index_max: u16,
}

/// Parse the `AnimationHeader` at `off` in `obj` (segment-6 pointers resolved
/// against the same object bytes).
fn parse_anim(obj: &[u8], off: usize) -> Option<AnimHeader> {
    if off + 0x10 > obj.len() {
        eprintln!("skin: object too small for AnimationHeader @ {off:#x}");
        return None;
    }
    let frame_count = be_s16(obj, off) as i32;
    let frame_data_ptr = be_u32(obj, off + 4);
    let joint_indices_ptr = be_u32(obj, off + 8);
    let static_index_max = be_u16(obj, off + 0xC);
    let frame_data = resolve_seg6(obj, frame_data_ptr).or_else(|| {
        eprintln!("skin: cannot resolve anim frameData ptr {frame_data_ptr:#010x}");
        None
    })?;
    let joint_indices = resolve_seg6(obj, joint_indices_ptr).or_else(|| {
        eprintln!("skin: cannot resolve anim jointIndices ptr {joint_indices_ptr:#010x}");
        None
    })?;
    Some(AnimHeader {
        frame_count,
        frame_data,
        joint_indices,
        static_index_max,
    })
}

/// Build the joint table for `frame`, replicating `SkelAnime_GetFrameData`:
/// `count` `Vec3s` entries; for each, an index `< staticIndexMax` reads the
/// constant `frameData[idx]`, otherwise the per-frame `frameData[idx + frame]`.
/// `jointIndices` entries are read as `u16` (x,y,z).
fn get_frame_data(obj: &[u8], anim: &AnimHeader, frame: i32, count: usize) -> Vec<[i16; 3]> {
    let mut out = vec![[0i16; 3]; count];
    let smax = anim.static_index_max as usize;
    let sample = |index: usize| -> i16 {
        let elem = if index < smax {
            index
        } else {
            index + frame as usize
        };
        let p = anim.frame_data + elem * 2;
        if p + 2 <= obj.len() {
            be_s16(obj, p)
        } else {
            0
        }
    };
    for j in 0..count {
        let ji = anim.joint_indices + j * 6;
        if ji + 6 > obj.len() {
            break;
        }
        let ix = be_u16(obj, ji) as usize;
        let iy = be_u16(obj, ji + 2) as usize;
        let iz = be_u16(obj, ji + 4) as usize;
        out[j] = [sample(ix), sample(iy), sample(iz)];
    }
    out
}

/// Resolve a segment-6 pointer to a file offset, if it is seg 6 and in range.
fn resolve_seg6(obj: &[u8], addr: u32) -> Option<usize> {
    let (seg, off) = seg_split(addr);
    if seg == 6 && off < obj.len() {
        Some(off)
    } else {
        None
    }
}

// ── ANIMATED limb: bake the skinned vertex buffer, then walk its DL ───────────

/// Bake one `SkinAnimatedLimbData` (the body) into the shared mesh.
fn bake_animated_limb(
    obj: &[u8],
    segs: &mut Segments,
    mats: &[Mat],
    limb: &SkinLimb,
    builder: &mut MeshBuilder,
    limb_index: usize,
    lit_normals: bool,
    trace: bool,
) {
    let adl = match resolve_seg6(obj, limb.segment) {
        Some(o) if o + 12 <= obj.len() => o,
        _ => return,
    };
    let total_vtx = be_u16(obj, adl) as usize;
    let modif_count = be_u16(obj, adl + 2) as usize;
    let modifs_ptr = be_u32(obj, adl + 4);
    let dlist = be_u32(obj, adl + 8);
    let modifs = match resolve_seg6(obj, modifs_ptr) {
        Some(o) => o,
        None => return,
    };

    // Synthetic segment-8 vertex buffer: `total_vtx` N64 Vtx (16 B each), filled
    // by index. Pre-zeroed so any gap stays harmless.
    let mut vbuf = vec![0u8; total_vtx * 16];
    // With `trace`, which modif (numbered across the skeleton, `MeshBuilder::modifs`) wrote each buffer vertex.
    let mut vbuf_src = vec![SRC_CONST; total_vtx];

    for m in 0..modif_count {
        let e = modifs + m * 0x10;
        if e + 0x10 > obj.len() {
            break;
        }
        let vtx_count = be_u16(obj, e) as usize;
        let transform_count = be_u16(obj, e + 2) as usize;
        let skin_verts_ptr = be_u32(obj, e + 8);
        let transf_ptr = be_u32(obj, e + 12);
        let (sv, lt) = match (
            resolve_seg6(obj, skin_verts_ptr),
            resolve_seg6(obj, transf_ptr),
        ) {
            (Some(a), Some(b)) => (a, b),
            _ => continue,
        };

        // Position shared by every vertex in this modif (the C computes one
        // `vtxPoint` per modif and applies it to all its skin vertices).
        let pos = modif_position(obj, lt, transform_count, mats);
        let modif_id = builder.modifs.len() as u32;
        if trace {
            builder.modifs.push(
                (0..transform_count)
                    .map(|k| {
                        let to = lt + k * 0xA;
                        SkinXf {
                            limb: obj[to],
                            scale: obj[to + 8],
                            off: [be_s16(obj, to + 2), be_s16(obj, to + 4), be_s16(obj, to + 6)],
                        }
                    })
                    .collect(),
            );
        }
        // `Skin_UpdateVertices` rotates every skin vertex normal by the matrix of
        // the modif's FIRST transformation limb (translation zeroed).
        // A traced bake keeps the vertex's own normal (in that limb's space): the runtime turns it by the limb's matrix
        // every frame, as the C does.
        let norm_mat = if trace {
            Mat::from_translate([0.0, 0.0, 0.0])
        } else {
            mats.get(obj[lt] as usize).copied().unwrap_or(Mat::from_translate([0.0, 0.0, 0.0]))
        };

        for v in 0..vtx_count {
            let so = sv + v * 0xA;
            if so + 0xA > obj.len() {
                break;
            }
            let index = be_u16(obj, so) as usize;
            if index >= total_vtx {
                continue;
            }
            let s = be_s16(obj, so + 2);
            let t = be_s16(obj, so + 4);
            let n = norm_mat.rotate_normal([
                obj[so + 6] as i8,
                obj[so + 7] as i8,
                obj[so + 8] as i8,
            ]);
            let alpha = obj[so + 9];
            write_n64_vtx(&mut vbuf, index * 16, pos, s, t, n, alpha);
            vbuf_src[index] = modif_id;
        }
    }

    // Bind the baked buffer to segment 8 and walk the body DL. The body's
    // positions are already in model space (baked above), so the walker applies
    // no further transform.
    segs.set(8, vbuf);
    let mut w = DlWalker::new(segs, builder, lit_normals);
    if trace {
        w.src_body = Some(vbuf_src);
    }
    w.run(dlist, limb_index, Mat::from_translate([0.0, 0.0, 0.0]));
}

/// Compute a modif's model-space position from its transform list, replicating
/// `Skin_ApplyLimbModifications` (the `arg3 == 0` path the normal draw uses):
///
/// ```text
///   transformCount == 1:  vtxPoint = M[t0.limb] * offset_t0           (no scale)
///   else:                 vtxPoint = Σ_t (t.scale * 0.01) * (M[t.limb] * offset_t)
/// ```
///
/// `M[li]` is the limb's world matrix for this pose; in the bind pose it is a
/// pure translation (so the result collapses to `offset + cum[li]`), and in an
/// animation frame it is the full rotate/translate chain. The weighted sum is
/// done in `f64` and rounded to nearest at the end.
fn modif_position(obj: &[u8], lt: usize, transform_count: usize, mats: &[Mat]) -> [i32; 3] {
    // Reads one `SkinTransformation` (0xA): u8 limbIndex, pad, s16 x,y,z, u8 scale.
    let read = |k: usize| -> ([f32; 3], usize, f32) {
        let to = lt + k * 0xA;
        let li = obj[to] as usize;
        let x = be_s16(obj, to + 2) as f32;
        let y = be_s16(obj, to + 4) as f32;
        let z = be_s16(obj, to + 6) as f32;
        let scale = obj[to + 8] as f32;
        ([x, y, z], li, scale)
    };
    let ident = Mat::from_translate([0.0, 0.0, 0.0]);
    let xform =
        |off: [f32; 3], li: usize| -> [f32; 3] { mats.get(li).unwrap_or(&ident).apply(off) };

    let p = if transform_count == 1 {
        let (off, li, _scale) = read(0);
        xform(off, li) // single transform: applied directly, no scale weighting
    } else {
        let mut acc = [0.0f64; 3];
        for k in 0..transform_count {
            let (off, li, scale) = read(k);
            let w = (scale * 0.01) as f64;
            let q = xform(off, li);
            for a in 0..3 {
                acc[a] += q[a] as f64 * w;
            }
        }
        [acc[0] as f32, acc[1] as f32, acc[2] as f32]
    };
    [round_f32(p[0]), round_f32(p[1]), round_f32(p[2])]
}

/// Round to nearest i32 (ties away from zero, like `roundf`).
#[inline]
fn round_f32(v: f32) -> i32 {
    v.round() as i32
}

/// Write one synthetic 16-byte big-endian N64 `Vtx` into the segment-8 buffer:
/// `s16 x,y,z; s16 flag; s16 s,t; s8 nx,ny,nz; u8 alpha`.
fn write_n64_vtx(buf: &mut [u8], off: usize, pos: [i32; 3], s: i16, t: i16, n: [u8; 3], alpha: u8) {
    let put16 = |b: &mut [u8], o: usize, v: i16| b[o..o + 2].copy_from_slice(&v.to_be_bytes());
    let px = (pos[0] / MODEL_SCALE).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    let py = (pos[1] / MODEL_SCALE).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    let pz = (pos[2] / MODEL_SCALE).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    put16(buf, off, px);
    put16(buf, off + 2, py);
    put16(buf, off + 4, pz);
    put16(buf, off + 6, 0); // flag
    put16(buf, off + 8, s);
    put16(buf, off + 10, t);
    buf[off + 12] = n[0];
    buf[off + 13] = n[1];
    buf[off + 14] = n[2];
    buf[off + 15] = alpha;
}

// ── NORMAL limb: walk its DL, then offset by the limb's bind translation ──────

fn bake_normal_limb(
    segs: &Segments,
    mats: &[Mat],
    limb: &SkinLimb,
    builder: &mut MeshBuilder,
    limb_index: usize,
    lit_normals: bool,
    trace: bool,
) {
    let ident = Mat::from_translate([0.0, 0.0, 0.0]);
    let m = mats.get(limb_index).copied().unwrap_or(ident);
    let mut w = DlWalker::new(segs, builder, lit_normals);
    if trace {
        // Positions stay in the limb's own space (the runtime draws the chunk under the limb's matrix); normals are still
        // turned by this pose's matrix, as the flipbook's base frame has them.
        w.src_rigid = Some(SRC_RIGID | limb_index as u32);
    }
    w.run(limb.segment, limb_index, m);
}

// ── Shared mesh accumulator (one chunk per limb, shared texture table) ────────

/// Accumulates finished per-limb chunks and the deduplicated texture set. The
/// texture table is shared so PRM `tex_id`s index one global list (as the room
/// extractor does).
/// The display-list cache can be overwritten many times within one limb. Keep
/// its accumulated indices wide until the finished triangles are repartitioned
/// into PRM's u8-indexed chunks. Capping loads at 255 leaves cache slots
/// pointing at stale vertices and stretches later triangles across the body.
#[derive(Default)]
struct SkinChunk {
    verts: Vec<Vtx>,
    colors: Vec<Rgba>,
    uvs: Vec<Uv>,
    tris: Vec<SkinTri>,
    /// Per vertex, with a traced bake: where its position comes from (`SRC_*`, or a modif number). Empty otherwise.
    src: Vec<u32>,
}

/// A traced vertex's source: a modif number (below `SRC_RIGID`), a rigid limb (`SRC_RIGID | limb`), or a position no limb
/// moves (`SRC_CONST`).
const SRC_RIGID: u32 = 0x1000_0000;
const SRC_CONST: u32 = 0x2000_0000;

/// One `SkinTransformation` of a modif: limb, weight in percent, offset in the limb's space.
#[derive(Clone, Copy)]
struct SkinXf {
    limb: u8,
    scale: u8,
    off: [i16; 3],
}

#[derive(Clone, Copy)]
struct SkinTri {
    v: [usize; 3],
    tex_id: u8,
    flags: u8,
    prim: [u8; 3],
}

struct MeshBuilder {
    chunks: Vec<Chunk>,
    textures: Vec<TexInfo>,
    tex_dedup: HashMap<(u32, u16, u16, u32), u8>,
    /// Per chunk, with a traced bake: each vertex's source (see `SkinChunk::src`).
    srcs: Vec<Vec<u32>>,
    /// With a traced bake: every modif's transformations, numbered as `SkinChunk::src` counts them.
    modifs: Vec<Vec<SkinXf>>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            chunks: Vec::new(),
            textures: Vec::new(),
            tex_dedup: HashMap::new(),
            srcs: Vec::new(),
            modifs: Vec::new(),
        }
    }

    fn push_chunk(&mut self, c: SkinChunk) {
        if c.tris.is_empty() {
            return;
        }
        // A single limb DL can load more than 255 vertices into its cache over
        // time. Split only after every triangle has resolved the current slots.
        split_into_chunks(c, &mut self.chunks, Some(&mut self.srcs));
    }

    fn finish(&self) -> Vec<Chunk> {
        // Chunks were pushed eagerly; expose them by value for the writer.
        self.chunks.iter().map(clone_chunk).collect()
    }
}

fn clone_chunk(c: &Chunk) -> Chunk {
    Chunk {
        verts: c.verts.clone(),
        colors: c.colors.clone(),
        uvs: c.uvs.clone(),
        tris: c.tris.clone(),
        mtx: c.mtx.clone(),
        uv_bad: c.uv_bad.clone(),
        uv_hi: c.uv_hi.clone(),
        center: c.center,
        radius: c.radius,
    }
}

// ── F3DEX2 walker (one limb DL -> one Chunk, applying a constant offset) ──────

const NO_TEX: u8 = 0xFF;
const G_LIGHTING: u32 = 0x0002_0000;
// F3DEX2 cull bits (`gbi.h`, `F3DEX_GBI_2`); 0x1000/0x2000 are F3DEX 1.x.
const G_CULL_FRONT: u32 = 0x0000_0200;
const G_CULL_BACK: u32 = 0x0000_0400;
/// What `Gfx_SetupDL_25Opa` leaves set before an actor's DLs run (z_rcp.c
/// SETUPDL_25: ZBUFFER | SHADE | CULL_BACK | FOG | LIGHTING | SMOOTH); the DLs
/// only toggle bits on top of it.
const SKIN_GEOM_SEED: u32 = G_LIGHTING | G_CULL_BACK;
/// Baked "noon sun" light rig, matching `dl.rs`/`skm.rs`.
const LIGHT_DIR: [i32; 3] = [73, 73, 73];

/// Walks one display list, emitting into a fresh `Chunk`, and transforms every
/// vertex position by the limb's world matrix `mat` (the limb's bind/pose
/// transform; the skinned body already bakes its positions into segment-8 so it
/// passes identity). In the bind pose `mat` is a pure translation, reproducing
/// the original constant-offset add exactly.
struct DlWalker<'a, 'b> {
    segs: &'a Segments,
    builder: &'b mut MeshBuilder,
    mat: Mat,
    /// Emit real normals + `TRI_LIT` for lit geometry (see `SkinHorseSpec`).
    lit_normals: bool,
    /// Traced bake, skinned body: the source of each segment-8 buffer vertex.
    src_body: Option<Vec<u32>>,
    /// Traced bake, rigid limb: the source of every vertex; positions stay in the limb's space.
    src_rigid: Option<u32>,

    mesh: SkinChunk,
    cache: [Option<usize>; 64],

    timg_addr: u32,
    tlut_addr: u32,
    t0_fmt: u8,
    t0_siz: u8,
    t0_cms: u8,
    t0_cmt: u8,
    cur_tex: u8,
    scale_s: u16,
    scale_t: u16,
    render_mode: u8,
    geom_mode: u32,
    prim: [u8; 4],
    combine_class: u8,
    combine_uses_shade: bool,
    combine_prim: u8,
}

impl<'a, 'b> DlWalker<'a, 'b> {
    fn new(segs: &'a Segments, builder: &'b mut MeshBuilder, lit_normals: bool) -> Self {
        Self {
            segs,
            builder,
            mat: Mat::from_translate([0.0, 0.0, 0.0]),
            lit_normals,
            src_body: None,
            src_rigid: None,
            mesh: SkinChunk::default(),
            cache: [None; 64],
            timg_addr: 0,
            tlut_addr: 0,
            t0_fmt: 0,
            t0_siz: 0,
            t0_cms: 0,
            t0_cmt: 0,
            cur_tex: NO_TEX,
            scale_s: 0xFFFF,
            scale_t: 0xFFFF,
            render_mode: 0,
            geom_mode: SKIN_GEOM_SEED,
            prim: [255; 4],
            combine_class: 0,
            combine_uses_shade: true,
            combine_prim: 1,
        }
    }

    fn run(&mut self, dlist: u32, _limb_index: usize, mat: Mat) {
        self.mat = mat;
        self.mesh = SkinChunk::default();
        self.cache = [None; 64];
        self.cur_tex = NO_TEX;
        self.scale_s = 0xFFFF;
        self.scale_t = 0xFFFF;
        self.render_mode = 0;
        self.geom_mode = SKIN_GEOM_SEED;
        self.prim = [255; 4];
        self.combine_class = 0;
        self.combine_uses_shade = true;
        self.combine_prim = 1;
        if dlist != 0 {
            self.walk(dlist, 0);
        }
        let finished = std::mem::take(&mut self.mesh);
        self.builder.push_chunk(finished);
    }

    fn walk(&mut self, start: u32, depth: u32) {
        if depth > 16 {
            return;
        }
        let mut a = start;
        loop {
            let (w0, w1) = match self.segs.read_cmd(a) {
                Some(c) => c,
                None => return,
            };
            a = a.wrapping_add(8);
            match (w0 >> 24) as u8 {
                0x01 => self.op_vtx(w0, w1),
                0x05 => self.op_tri(w0),
                0x06 => {
                    self.op_tri(w0);
                    self.op_tri(w1);
                }
                0xFD => self.timg_addr = w1,
                0xF0 => self.op_loadtlut(),
                0xF5 => self.op_settile(w0, w1),
                0xF2 => self.op_settilesize(w0, w1),
                0xD7 => {
                    self.scale_s = (w1 >> 16) as u16;
                    self.scale_t = w1 as u16;
                }
                0xFC => {
                    self.combine_class = classify_combine(w0, w1);
                    self.combine_uses_shade = combine_uses_shade(w0, w1);
                    self.combine_prim = combine_prim_use(w0, w1);
                }
                0xE2 | 0xEF => self.set_render_mode(w1),
                0xD9 => {
                    // G_GEOMETRYMODE (F3DEX2): w0's low 24 bits are the inverted
                    // clear mask = the KEEP mask, NOT a direct clear mask. The old
                    // `& !clear` form wiped G_CULL_BACK on every set-only command, so
                    // Epona/Link baked every tri double-sided -> cull-off -> back
                    // faces sorted over front ones (the "scrambled model" bug). Same
                    // fix dl.rs already has for the room mesh.
                    let keep = w0 & 0x00FF_FFFF;
                    let set = w1 & 0x00FF_FFFF;
                    self.geom_mode = (self.geom_mode & keep) | set;
                }
                0xFA => {
                    self.prim = [
                        (w1 >> 24) as u8,
                        (w1 >> 16) as u8,
                        (w1 >> 8) as u8,
                        w1 as u8,
                    ];
                }
                0xDE => {
                    if (w0 >> 16) & 0xFF == 0 {
                        self.walk(w1, depth + 1);
                    } else {
                        match self.segs.resolve(w1) {
                            Some(_) => a = w1,
                            None => return,
                        }
                    }
                }
                0xDF => return,
                _ => {}
            }
        }
    }

    fn op_tri(&mut self, w0: u32) {
        let a = (((w0 >> 16) & 0xFF) / 2) as usize;
        let b = (((w0 >> 8) & 0xFF) / 2) as usize;
        let c = ((w0 & 0xFF) / 2) as usize;
        self.emit_tri(a, b, c);
    }

    fn op_vtx(&mut self, w0: u32, w1: u32) {
        let n = ((w0 >> 12) & 0xFF) as usize;
        let end = ((w0 >> 1) & 0x7F) as usize;
        let v0 = end.saturating_sub(n);
        for i in 0..n {
            let slot = v0 + i;
            if slot >= 64 {
                break;
            }
            let addr = w1 + (i * 16) as u32;
            let (vtx, color, uv) = self.read_vertex(addr);
            let local = self.mesh.verts.len();
            if let Some(tag) = self.src_rigid {
                self.mesh.src.push(tag);
            } else if let Some(body) = &self.src_body {
                let (seg, off) = seg_split(addr);
                let tag = if seg == 8 { body.get(off as usize / 16).copied().unwrap_or(SRC_CONST) } else { SRC_CONST };
                self.mesh.src.push(tag);
            }
            self.mesh.verts.push(vtx);
            self.mesh.colors.push(color);
            self.mesh.uvs.push(uv);
            self.cache[slot] = Some(local);
        }
    }

    fn read_vertex(&self, addr: u32) -> (Vtx, Rgba, Uv) {
        let src = match self.segs.slice(addr, 16) {
            Some(s) => s,
            None => {
                return (
                    Vtx::default(),
                    Rgba {
                        r: 255,
                        g: 255,
                        b: 255,
                        a: 255,
                    },
                    Uv::default(),
                )
            }
        };
        // Position: transform by the limb's world matrix. For a NORMAL limb in
        // the bind pose this is a pure translation (reproducing the original
        // constant-offset add); in an animation frame it is the full rotate/
        // translate chain. The body passes identity (positions pre-baked).
        let raw = [be_s16(src, 0) as f32, be_s16(src, 2) as f32, be_s16(src, 4) as f32];
        let p = if self.src_rigid.is_some() { raw } else { self.mat.apply(raw) };
        let clamp =
            |v: f32| (round_f32(v) / MODEL_SCALE).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        let x = clamp(p[0]);
        let y = clamp(p[1]);
        let z = clamp(p[2]);

        // UV: S10.5 -> texture scale -> /32 -> +128 bias (affine, monotonic).
        let mut s = be_s16(src, 8) as i32;
        let mut t = be_s16(src, 10) as i32;
        if self.scale_s != 0xFFFF {
            s = (s * self.scale_s as i32) >> 16;
        }
        if self.scale_t != 0xFFFF {
            t = (t * self.scale_t as i32) >> 16;
        }
        let uv = Uv {
            u: (((s >> 5) + 128) & 0xFF) as u8,
            v: (((t >> 5) + 128) & 0xFF) as u8,
        };

        let color = if self.lit_normals && self.geom_mode & G_LIGHTING != 0 {
            // Real normal (limb-space -> model space through the limb matrix; the
            // animated body is pre-rotated in its segment-8 buffer under identity). A traced
            // rigid limb keeps it in the limb's space, as its positions: the runtime lights the
            // chunk under the limb's matrix.
            let raw = [s8(src, 12), s8(src, 13), s8(src, 14)];
            let n = if self.src_rigid.is_some() {
                Mat::from_translate([0.0, 0.0, 0.0]).rotate_normal(raw)
            } else {
                self.mat.rotate_normal(raw)
            };
            Rgba {
                r: n[0],
                g: n[1],
                b: n[2],
                a: src[15],
            }
        } else if self.geom_mode & G_LIGHTING != 0 {
            let dot = ((s8(src, 12) as i32 * LIGHT_DIR[0]
                + s8(src, 13) as i32 * LIGHT_DIR[1]
                + s8(src, 14) as i32 * LIGHT_DIR[2])
                / 127)
                .clamp(0, 127);
            Rgba {
                r: (100 + 180 * dot / 127).min(255) as u8,
                g: (100 + 170 * dot / 127).min(255) as u8,
                b: (110 + 150 * dot / 127).min(255) as u8,
                a: src[15],
            }
        } else {
            Rgba {
                r: src[12],
                g: src[13],
                b: src[14],
                a: src[15],
            }
        };
        (Vtx { x, y, z }, color, uv)
    }

    fn emit_tri(&mut self, a: usize, b: usize, c: usize) {
        let (la, lb, lc) = match (
            self.cache.get(a).copied().flatten(),
            self.cache.get(b).copied().flatten(),
            self.cache.get(c).copied().flatten(),
        ) {
            (Some(a), Some(b), Some(c)) => (a, b, c),
            _ => return,
        };
        let flat = self.cur_tex == NO_TEX || self.combine_class == 3;
        let mut flags = self.render_mode & 0x3;
        if flat {
            flags |= TRI_FLAT_COLOR;
            if self.combine_class == 3 && self.combine_uses_shade {
                flags |= TRI_FLAT_SHADED;
            }
        } else if !self.combine_uses_shade {
            flags |= TRI_NO_SHADE;
        }
        if self.lit_normals && self.geom_mode & G_LIGHTING != 0 {
            flags |= TRI_LIT;
        }
        // Double-sided exactly where the N64 draws both faces: the DL cleared
        // both F3DEX2 cull bits. (An earlier note here said Epona's DLs set no
        // G_CULL_BACK at all and forced every tri single-sided; that reading came
        // from testing the F3DEX 1.x bit values, which these DLs never touch.)
        if self.geom_mode & (G_CULL_FRONT | G_CULL_BACK) == 0 {
            flags |= TRI_DOUBLE_SIDED;
        }
        let tex_id = if flat {
            0
        } else {
            self.cur_tex
        };
        let prim = if !flat && self.combine_prim == 0 {
            [255; 3]
        } else if !flat && self.combine_prim == 2 {
            [self.prim[3]; 3]
        } else {
            [self.prim[0], self.prim[1], self.prim[2]]
        };
        // Winding: the baked skin (the horses, from `skin_to_prm` through the limb matrices) comes
        // out wound the other way round from the room and limb meshes that share this renderer:
        // with the runtime's back-face test 70 to 80 percent of a horse's tris were culled and
        // what was left was the far inside wall of the body. Swapping two vertices makes
        // the normal test (and the N64's own per-DL cull bits) cull what they should.
        self.mesh.tris.push(SkinTri {
            v: [la, lc, lb],
            tex_id,
            flags,
            prim,
        });
    }

    fn set_render_mode(&mut self, w1: u32) {
        let zmode = (w1 >> 10) & 0x3;
        let force_bl = (w1 >> 14) & 1;
        self.render_mode = if zmode == 3 {
            2
        } else if zmode == 2 || force_bl == 1 {
            1
        } else {
            0
        };
    }

    fn op_settile(&mut self, w0: u32, w1: u32) {
        if (w1 >> 24) & 0x7 != 0 {
            return;
        }
        self.t0_fmt = ((w0 >> 21) & 0x7) as u8;
        self.t0_siz = ((w0 >> 19) & 0x3) as u8;
        self.t0_cmt = ((w1 >> 18) & 0x3) as u8;
        self.t0_cms = ((w1 >> 8) & 0x3) as u8;
    }

    fn op_settilesize(&mut self, w0: u32, w1: u32) {
        if (w1 >> 24) & 0x7 != 0 {
            return;
        }
        let uls = (w0 >> 12) & 0xFFF;
        let ult = w0 & 0xFFF;
        let lrs = (w1 >> 12) & 0xFFF;
        let lrt = w1 & 0xFFF;
        let width = ((lrs >> 2).wrapping_sub(uls >> 2) + 1) as u16;
        let height = ((lrt >> 2).wrapping_sub(ult >> 2) + 1) as u16;
        if width == 0 || height == 0 {
            return;
        }
        let key = (self.timg_addr, width, height, self.tlut_addr);
        let id = if let Some(&id) = self.builder.tex_dedup.get(&key) {
            id
        } else {
            let id = self.builder.textures.len() as u8;
            self.builder.textures.push(TexInfo {
                timg_addr: self.timg_addr,
                fmt: self.t0_fmt,
                siz: self.t0_siz,
                width,
                height,
                tlut_addr: self.tlut_addr,
                wrap_s: self.t0_cms,
                wrap_t: self.t0_cmt,
                needs_alpha: false,
            no_prefilter: false,
                baked: None,
            });
            self.builder.tex_dedup.insert(key, id);
            id
        };
        self.cur_tex = id;
    }

    fn op_loadtlut(&mut self) {
        self.tlut_addr = self.timg_addr;
        for tex in &mut self.builder.textures {
            if tex.fmt == FMT_CI && tex.tlut_addr == 0 {
                tex.tlut_addr = self.tlut_addr;
            }
        }
    }
}

// ── Bounding sphere + 255-vertex split (mirrors dl.rs) ────────────────────────

fn finish_bounds(chunk: &mut Chunk) {
    if chunk.verts.is_empty() {
        return;
    }
    let mut mn = [i32::MAX; 3];
    let mut mx = [i32::MIN; 3];
    for v in &chunk.verts {
        let p = [v.x as i32, v.y as i32, v.z as i32];
        for i in 0..3 {
            mn[i] = mn[i].min(p[i]);
            mx[i] = mx[i].max(p[i]);
        }
    }
    let c = [
        (mn[0] + mx[0]) / 2,
        (mn[1] + mx[1]) / 2,
        (mn[2] + mx[2]) / 2,
    ];
    let mut max_d2 = 0i64;
    for v in &chunk.verts {
        let d = [
            v.x as i64 - c[0] as i64,
            v.y as i64 - c[1] as i64,
            v.z as i64 - c[2] as i64,
        ];
        max_d2 = max_d2.max(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
    }
    chunk.center = [c[0] as i16, c[1] as i16, c[2] as i16];
    chunk.radius = ((max_d2 as u64).isqrt() as i64 + 1).min(32767) as i16;
}

/// Split a chunk into >=1 chunks of at most 255 vertices, remapping indices and
/// recomputing bounds. The body limb (374 verts) needs this.
fn split_into_chunks(raw: SkinChunk, out: &mut Vec<Chunk>, mut srcs: Option<&mut Vec<Vec<u32>>>) {
    let mut sub = Chunk::default();
    let mut sub_src: Vec<u32> = Vec::new();
    let mut map: HashMap<usize, u8> = HashMap::new();
    for tri in &raw.tris {
        let vids = tri.v;
        let new_count = vids.iter().filter(|v| !map.contains_key(v)).count();
        if !sub.verts.is_empty() && sub.verts.len() + new_count > 255 {
            finish_bounds(&mut sub);
            out.push(std::mem::take(&mut sub));
            if let Some(s) = srcs.as_deref_mut() {
                s.push(std::mem::take(&mut sub_src));
            }
            map.clear();
        }
        let mut idx = [0u8; 3];
        for (k, &vi) in vids.iter().enumerate() {
            idx[k] = match map.get(&vi) {
                Some(&l) => l,
                None => {
                    let l = sub.verts.len() as u8;
                    sub.verts.push(raw.verts[vi as usize]);
                    sub.colors.push(raw.colors[vi as usize]);
                    sub.uvs.push(raw.uvs[vi as usize]);
                    sub_src.push(raw.src.get(vi).copied().unwrap_or(SRC_CONST));
                    map.insert(vi, l);
                    l
                }
            };
        }
        sub.tris.push(Tri {
            v0: idx[0],
            v1: idx[1],
            v2: idx[2],
            tex_id: tri.tex_id,
            flags: tri.flags,
            prim: tri.prim,
        });
    }
    if !sub.verts.is_empty() {
        finish_bounds(&mut sub);
        out.push(sub);
        if let Some(s) = srcs {
            s.push(sub_src);
        }
    }
}

#[cfg(test)]
mod wide_cache_tests {
    use super::*;

    #[test]
    fn overwritten_vertex_slots_survive_more_than_255_loads() {
        let mut bytes = vec![0u8; 262 * 16];
        for i in 0..262 {
            bytes[i * 16..i * 16 + 2].copy_from_slice(&(i as i16).to_be_bytes());
        }
        let mut segs = Segments::new();
        segs.set(8, bytes);
        let mut builder = MeshBuilder::new();
        let mut walker = DlWalker::new(&segs, &mut builder, false);
        let load = |walker: &mut DlWalker<'_, '_>, index: usize, slot: usize| {
            let w0 = (1u32 << 12) | (((slot + 1) as u32) << 1);
            walker.op_vtx(w0, 0x0800_0000 + (index * 16) as u32);
        };
        for slot in 0..3 {
            load(&mut walker, slot, slot);
        }
        walker.emit_tri(0, 1, 2);
        for index in 3..260 {
            load(&mut walker, index, 0);
            walker.emit_tri(0, 1, 2);
        }
        load(&mut walker, 260, 1);
        load(&mut walker, 261, 2);
        walker.emit_tri(0, 1, 2);
        walker.builder.push_chunk(std::mem::take(&mut walker.mesh));
        let chunks = walker.builder.finish();
        assert!(chunks.len() >= 2);
        assert!(chunks.iter().all(|c| c.verts.len() <= 255));
        assert_eq!(chunks.iter().map(|c| c.tris.len()).sum::<usize>(), 259);
        let last = chunks.last().unwrap();
        let tri = last.tris.last().unwrap();
        assert_eq!(last.verts[tri.v0 as usize].x, 259);
        assert_eq!(last.verts[tri.v1 as usize].x, 261);
        assert_eq!(last.verts[tri.v2 as usize].x, 260);
    }

    #[test]
    fn horse_combiner_modes_choose_flat_shaded_or_unshaded_texture() {
        let mut segs = Segments::new();
        segs.set(6, Vec::new());
        let mut builder = MeshBuilder::new();
        let mut walker = DlWalker::new(&segs, &mut builder, false);
        walker.cache[..3].copy_from_slice(&[Some(0), Some(1), Some(2)]);
        walker.cur_tex = 7;
        walker.prim = [80, 120, 160, 255];

        // Zelda's 14/frame and Ganon's 4/frame shade*prim faces do not sample
        // the loaded tile. Preserve their per-vertex shade in a flat primitive.
        let flat = (0xFC41_FFFF, 0xFFFF_FC38);
        walker.combine_class = classify_combine(flat.0, flat.1);
        walker.combine_uses_shade = combine_uses_shade(flat.0, flat.1);
        walker.combine_prim = combine_prim_use(flat.0, flat.1);
        walker.emit_tri(0, 1, 2);
        let tri = walker.mesh.tris.last().unwrap();
        assert_eq!(tri.tex_id, 0);
        assert_eq!(tri.flags & (TRI_FLAT_COLOR | TRI_FLAT_SHADED), TRI_FLAT_COLOR | TRI_FLAT_SHADED);
        assert_eq!(tri.prim, [80, 120, 160]);

        // Ganon's 4/frame texel*prim faces ignore SHADE despite sharing the
        // same vertex cache with lit faces.
        let unshaded = (0xFC11_FFFF, 0xFFFF_F638);
        walker.combine_class = classify_combine(unshaded.0, unshaded.1);
        walker.combine_uses_shade = combine_uses_shade(unshaded.0, unshaded.1);
        walker.combine_prim = combine_prim_use(unshaded.0, unshaded.1);
        walker.emit_tri(0, 1, 2);
        let tri = walker.mesh.tris.last().unwrap();
        assert_eq!(tri.tex_id, 7);
        assert_eq!(tri.flags & (TRI_FLAT_COLOR | TRI_NO_SHADE), TRI_NO_SHADE);
        assert_eq!(tri.prim, [80, 120, 160]);
    }

    #[test]
    fn title_average_texture_bake_skips_combiner_flat_faces() {
        let color = Rgba { r: 100, g: 120, b: 140, a: 255 };
        let mut chunk = Chunk::default();
        chunk.verts = vec![Vtx::default(); 3];
        chunk.colors = vec![color; 3];
        chunk.uvs = vec![Uv::default(); 3];
        chunk.tris.push(Tri {
            v0: 0, v1: 1, v2: 2, tex_id: 0,
            flags: TRI_FLAT_COLOR | TRI_FLAT_SHADED,
            prim: [255; 3],
        });
        chunk.tris.push(Tri {
            v0: 0, v1: 1, v2: 2, tex_id: 0, flags: 0, prim: [255; 3],
        });
        let tex = Ps1Texture {
            width: 1, height: 1, format: 1, wrap_s: 0, wrap_t: 0,
            pixels: vec![0], clut: vec![31], mips: Vec::new(),
        };
        let mut chunks = vec![chunk];
        bake_flat_colors(&mut chunks, &[tex]);
        let ch = &chunks[0];
        let flat = &ch.tris[0];
        let textured = &ch.tris[1];
        assert_eq!(ch.colors[flat.v0 as usize].r, color.r);
        assert_eq!(ch.colors[flat.v0 as usize].g, color.g);
        assert_eq!(ch.colors[flat.v0 as usize].b, color.b);
        assert_eq!(ch.colors[textured.v0 as usize].g, 0);
        assert_ne!(flat.v0, textured.v0);
    }

    #[test]
    fn average_texture_bake_keeps_the_normals_of_lit_faces() {
        let back = Rgba { r: 0, g: 0, b: -127i8 as u8, a: 255 };
        let mut chunk = Chunk::default();
        chunk.verts = vec![Vtx::default(); 3];
        chunk.colors = vec![back; 3];
        chunk.uvs = vec![Uv::default(); 3];
        chunk.tris.push(Tri { v0: 0, v1: 1, v2: 2, tex_id: 0, flags: TRI_LIT, prim: [255; 3] });
        chunk.tris.push(Tri { v0: 0, v1: 1, v2: 2, tex_id: 0, flags: 0, prim: [255; 3] });
        let tex = Ps1Texture {
            width: 1, height: 1, format: 1, wrap_s: 0, wrap_t: 0,
            pixels: vec![0], clut: vec![0x4210], mips: Vec::new(),
        };
        let mut chunks = vec![chunk];
        bake_flat_colors(&mut chunks, &[tex]);
        let ch = &chunks[0];
        assert_eq!(ch.colors[ch.tris[0].v0 as usize].b as i8, -127);
        assert_eq!(ch.colors[ch.tris[1].v0 as usize].b, (129u32 * 128 / 255) as u8);
    }
}
